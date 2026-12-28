import assert from 'node:assert/strict';
import test from 'node:test';
import { readFile, mkdtemp, cp, rm, stat } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { buildVersion } from '../scripts/identity.mjs';

const root=fileURLToPath(new URL('../',import.meta.url));
await new Promise((resolve,reject)=>{
  const child=spawn(process.execPath,[join(root,'scripts/build.mjs')],{stdio:'inherit'});
  child.on('error',reject);child.on('exit',code=>code===0?resolve():reject(new Error('Plugin build failed.')));
});

test('portable distribution contains shared assets and a local marketplace',async()=>{
  const plugin=join(root,'dist/plugin');
  const manifest=JSON.parse(await readFile(join(plugin,'plugin.json'),'utf8'));
  assert.equal(manifest.name,'beale-for-codex');
  const source=JSON.parse(await readFile(join(root,'plugin.json'),'utf8'));
  assert.ok(manifest.version.startsWith(source.version+'+build.'));
  assert.match(manifest.version,/\+build\.[a-f0-9]{16}$/);
  assert.equal(manifest.extensions['com.openai'].interface.displayName,'Beale');
  const mcp=JSON.parse(await readFile(join(plugin,'mcp.json'),'utf8'));
  assert.deepEqual(mcp.mcpServers.beale,{type:'stdio',command:'node',args:['${PLUGIN_ROOT}/mcp/server.mjs']});
  assert.ok(!mcp.mcpServers.beale.env);
  const market=JSON.parse(await readFile(join(root,'dist/.agents/plugins/marketplace.json'),'utf8'));
  assert.equal(market.plugins[0].name,manifest.name);
  assert.deepEqual(market.plugins[0].source,{source:'local',path:'./plugin'});
  assert.ok((await stat(join(plugin,'assets/icon.png'))).size>0);
  assert.match(await readFile(join(plugin,'skills/beale-research/SKILL.md'),'utf8'),/Never infer a tool call's workspace/);
  assert.match(await readFile(join(plugin,'THIRD_PARTY_NOTICES.txt'),'utf8'),/Apache License/);
  const html=await readFile(join(plugin,'ui/workspace.html'),'utf8');
  assert.match(html,/connect-src 'none'/);
  assert.ok(!html.includes('workspace-example'));
});

test('relocated packaged server initializes and serves the production UI without source dependencies',{timeout:15000},async t=>{
  const directory=await mkdtemp(join(tmpdir(),'beale-codex-package-example-'));
  await cp(join(root,'dist/plugin'),directory,{recursive:true});
  const child=spawn(process.execPath,[join(directory,'mcp/server.mjs')],{cwd:directory,env:{...process.env,BEALE_V2_HOME:join(directory,'no-host'),BEALE_V2_APP_SERVER_ADDR:'127.0.0.1:9'},stdio:['pipe','pipe','pipe']});
  t.after(async()=>{child.kill();await new Promise(resolve=>child.exitCode!==null?resolve():child.once('exit',resolve));await rm(directory,{recursive:true,force:true});});
  const lines=createInterface({input:child.stdout}), waits=new Map();
  lines.on('line',line=>{const result=JSON.parse(line);waits.get(result.id)?.(result);});
  const request=(id,method,params={})=>new Promise(resolve=>{waits.set(id,resolve);child.stdin.write(`${JSON.stringify({jsonrpc:'2.0',id,method,params})}\n`);});
  const initialized=await request(0,'initialize',{protocolVersion:'2025-11-25',capabilities:{},clientInfo:{name:'Example client',version:'1'}});
  assert.equal(initialized.result.protocolVersion,'2025-11-25');
  // Resource discovery is covered against a synthetic host in the bridge suite.
  // Reading the versioned resource itself must work without a live app-server.
  const html=await readFile(join(directory,'ui/workspace.html'),'utf8');
  const {createHash}=await import('node:crypto');
  const uri=`ui://beale/workspace-${createHash('sha256').update(html).digest('hex').slice(0,16)}.html`;
  const resource=await request(1,'resources/read',{uri});
  assert.equal(resource.result.contents[0].uri,uri);
  assert.equal(resource.result.contents[0].mimeType,'text/html;profile=mcp-app');
  assert.equal(resource.result.contents[0].text,await readFile(join(directory,'ui/workspace.html'),'utf8'));
  const opened=await request(2,'tools/call',{name:'beale_workspace_ui',arguments:{}});
  assert.deepEqual(opened.result.structuredContent,{ready:true});
});

test('package identity is stable for identical payloads and changes with UI, server, or metadata',()=>{
  const files=[['ui/workspace.html','Example UI'],['mcp/server.mjs','Example server'],['plugin.json','Example metadata']];
  const version=buildVersion('0.1.0',files);
  assert.equal(version,buildVersion('0.1.0',[...files].reverse()));
  for(const name of ['ui/workspace.html','mcp/server.mjs','plugin.json']) {
    assert.notEqual(version,buildVersion('0.1.0',files.map(([path,bytes])=>[path,bytes+(path===name?' updated':'')])));
  }
  assert.throws(()=>buildVersion('0.1.0+build.example',files));
});
