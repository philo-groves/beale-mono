import assert from 'node:assert/strict';
import test from 'node:test';
import { createServer } from 'node:http';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { Backend, PluginServer, endpoint, UI_URI, UI_MIME } from '../src/bridge.js';
import { type ObjectValue, object, array } from '../src/contracts.js';

test('global entrypoint opens with empty arguments and serves a network-free MCP App',async () => {
  const backend = {request:async (message:ObjectValue) => ({jsonrpc:'2.0',id:message.id ?? null,result:{tools:[]}})};
  const server = new PluginServer(backend,'<html>Example UI</html>');
  const listed = object((await server.handle({jsonrpc:'2.0',id:1,method:'tools/list'}))?.result);
  const tool = object(array(listed.tools)[0]);
  assert.deepEqual(object(object(tool._meta)['openai/ui']).entrypoints,[{type:'global'}]);
  assert.equal(object(object(tool._meta).ui).resourceUri,server.uiUri);
  assert.match(server.uiUri,/^ui:\/\/beale\/workspace-[a-f0-9]{16}\.html$/);
  const resource = object((await server.handle({jsonrpc:'2.0',id:2,method:'resources/read',params:{uri:server.uiUri}}))?.result);
  const content = object(array(resource.contents)[0]); assert.equal(content.mimeType,UI_MIME);
  assert.deepEqual(object(object(content._meta).ui).csp,{connectDomains:[],resourceDomains:[]});
  const opened = await server.handle({jsonrpc:'2.0',id:3,method:'tools/call',params:{name:'beale_workspace_ui',arguments:{}}});
  assert.equal(object(object(opened?.result).structuredContent).ready,true);
});

test('UI cache identity changes with bytes and discovery always points at the served build',async()=>{
  const backend={request:async(message:ObjectValue)=>({jsonrpc:'2.0',id:message.id??null,result:{tools:[],resources:[]}})};
  const old=new PluginServer(backend,'<html>Example old layout</html>');
  const current=new PluginServer(backend,'<html>Example new layout</html>');
  assert.notEqual(old.uiUri,current.uiUri);
  assert.equal(current.uiUri,new PluginServer(backend,'<html>Example new layout</html>').uiUri);
  const listed=object((await current.handle({jsonrpc:'2.0',id:1,method:'resources/list'}))?.result);
  assert.equal(object(array(listed.resources)[0]).uri,current.uiUri);
  const read=object((await current.handle({jsonrpc:'2.0',id:2,method:'resources/read',params:{uri:current.uiUri}}))?.result);
  assert.equal(object(array(read.contents)[0]).uri,current.uiUri);
  assert.equal(object(array(read.contents)[0]).text,'<html>Example new layout</html>');
  const stale=await current.handle({jsonrpc:'2.0',id:3,method:'resources/read',params:{uri:old.uiUri}});
  assert.equal(object(stale?.error).code,-32002);
  const legacy=object((await current.handle({jsonrpc:'2.0',id:4,method:'resources/read',params:{uri:UI_URI}}))?.result);
  assert.equal(object(array(legacy.contents)[0]).text,'<html>Example new layout</html>');
});

test('stdio bridge keeps credentials private, permits parallel reads, and never retries failed operations',{timeout:15000},async t => {
  const home = await mkdtemp(join(tmpdir(),'beale-plugin-example-'));
  const credential = 'synthetic-control-credential-example';
  await writeFile(join(home,'app-server-control-token'),credential);
  const requests: ObjectValue[] = [];
  let finishWrite: () => void = () => {}, startedWrite: () => void = () => {};
  const writing = new Promise<void>(resolve => {startedWrite=resolve;});
  const release = new Promise<void>(resolve => {finishWrite=resolve;});
  const host = createServer(async (req,res) => {
    assert.equal(req.url,'/mcp'); assert.equal(req.headers.authorization,`Bearer ${credential}`);
    const chunks = []; for await (const chunk of req) chunks.push(chunk);
    const message = object(JSON.parse(Buffer.concat(chunks).toString('utf8'))); requests.push(message);
    if (!message.id) {res.writeHead(202).end();return;}
    if (message.method === 'initialize') {res.setHeader('content-type','application/json');res.end(JSON.stringify({jsonrpc:'2.0',id:message.id,result:{protocolVersion:'2025-11-25'}}));return;}
    const params = object(message.params ?? {});
    if (params.name === 'beale_call') {startedWrite();await release;res.writeHead(500).end();return;}
    res.setHeader('content-type','application/json');res.end(JSON.stringify({jsonrpc:'2.0',id:message.id,result:{content:[{type:'text',text:'Synthetic result'}],isError:false}}));
  });
  await new Promise<void>(resolve => host.listen(0,'127.0.0.1',resolve));
  const address = host.address(); assert.ok(address && typeof address !== 'string');
  const child = spawn(process.execPath,[join(process.cwd(),'dist/mcp/server.mjs')],{env:{...process.env,BEALE_V2_HOME:home,BEALE_V2_APP_SERVER_ADDR:`127.0.0.1:${address.port}`},stdio:['pipe','pipe','pipe']});
  t.after(async () => {finishWrite();child.kill(); await new Promise<void>(resolve => host.close(() => resolve())); await rm(home,{recursive:true,force:true});});
  const lines = createInterface({input:child.stdout}), responses: ObjectValue[] = [];
  const waits = new Map<number,(response:ObjectValue)=>void>();
  lines.on('line',line => {const response=object(JSON.parse(line));responses.push(response);waits.get(Number(response.id))?.(response);});
  const request = (id:number,method:string,params:ObjectValue = {}) => new Promise<ObjectValue>(resolve => {waits.set(id,resolve);child.stdin.write(`${JSON.stringify({jsonrpc:'2.0',id,method,params})}\n`);});
  const initialized = await request(1,'initialize',{protocolVersion:'2025-11-25'});
  assert.equal(object(initialized.result).protocolVersion,'2025-11-25');
  const read = await request(2,'tools/call',{name:'beale_read',arguments:{workspace_id:'workspace-example',tool:'surface_query',arguments:{}}});
  assert.equal(object(read.result).isError,false);
  const write = request(3,'tools/call',{name:'beale_call',arguments:{workspace_id:'workspace-example',tool:'findings_create',arguments:{}}});
  await writing;
  const parallel = await request(4,'tools/call',{name:'beale_read',arguments:{workspace_id:'workspace-example',tool:'surface_query',arguments:{}}});
  assert.equal(object(parallel.result).isError,false);
  assert.ok(!responses.some(response=>response.id===3));
  finishWrite(); const failed = await write;
  assert.ok(failed.error); assert.equal(requests.filter(row => object(row.params ?? {}).name === 'beale_call').length,1);
  assert.ok(!JSON.stringify(responses).includes(credential)); assert.ok(!JSON.stringify(responses).includes(home));
});

test('only loopback endpoints are accepted',() => {
  assert.equal(endpoint('127.0.0.1:43831').pathname,'/mcp');
  for (const input of ['example.test:443','127.0.0.1:43831/other','user:secret@127.0.0.1:43831','127.0.0.1:43831?token=example']) assert.throws(() => endpoint(input));
});
