import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { readFile, mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium } from 'playwright-core';
import { previewApi } from '../src/fixtures.js';
import { object, array } from '../src/contracts.js';

// Isolated MCP Apps host for the compiled production view. No credentials,
// live Beale data, or existing browser profiles are used by this test.
const html = await readFile(join(process.cwd(),'dist/ui/workspace.html'));
const hostHtml = `<!doctype html><html><body style="margin:0"><iframe title="Beale" src="/app" style="border:0;width:100%;height:100vh"></iframe><script>
const frame=document.querySelector('iframe');
addEventListener('message',async event=>{
 if(event.source!==frame.contentWindow)return;
 const message=event.data;if(message?.id===undefined)return;
 let result;
 if(message.method==='ui/initialize')result={protocolVersion:message.params.protocolVersion,hostInfo:{name:'Example MCP Host',version:'1'},hostCapabilities:{serverTools:{},serverResources:{}},hostContext:{theme:'dark',displayMode:'fullscreen',styles:{variables:{'--color-background-primary':'#101010','--color-background-secondary':'#171717','--color-background-tertiary':'#242424','--color-text-primary':'#eeeeee','--color-text-secondary':'#999999','--color-border-primary':'#303030','--font-sans':'Arial, sans-serif'}}}};
 else if(message.method==='tools/call')result=await(await fetch('/rpc',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify(message.params)})).json();
 else result={};
 event.source.postMessage({jsonrpc:'2.0',id:message.id,result},'*');
});</script></body></html>`;
const calls: {workspace:string;tool:string}[] = [];
let graphScenario:'baseline'|'long-titles'|'large-map'='baseline';
const server = createServer(async (request,response) => {
  if (request.url === '/app') {response.writeHead(200,{'content-type':'text/html'}).end(html);return;}
  if (request.url === '/favicon.ico') {response.writeHead(204).end();return;}
  if (request.url === '/') {response.writeHead(200,{'content-type':'text/html'}).end(hostHtml);return;}
  if (request.url !== '/rpc') {response.writeHead(404).end();return;}
  const chunks=[];for await(const chunk of request)chunks.push(chunk);
  const rpc=object(JSON.parse(Buffer.concat(chunks).toString('utf8'))),args=object(rpc.arguments ?? {});
  calls.push({workspace:String(args.workspace_id ?? ''),tool:String(rpc.name)});
  const result = object(structuredClone(await previewApi.call(String(rpc.name),args)));
  if(rpc.name==='beale_read'&&(args.tool==='surface_query'||args.tool==='research_map_query')&&result.structuredContent){
    for(const row of array(object(result.structuredContent).surfaces)){
      const record=object(row),definition=object(record.definition);
      if(record.id==='S4')definition.scope='out_of_scope';
      if(record.id==='S2')definition.scope='unknown';
    }
  }
  if(graphScenario!=='baseline'&&rpc.name==='beale_read'&&args.tool==='surface_query'){
    const names=['Example Software research documentation covering supported services, source archives, versioned packages, ownership boundaries, and additional synthetic reference material','https://example.test/research/documentation/synthetic-component-with-an-extremely-long-unbroken-resource-name-and-additional-segments','ExampleComponent'.repeat(16)];
    const count=graphScenario==='large-map'?24:3;
    result.structuredContent={surfaces:Array.from({length:count},(_,index)=>({id:`S${index+1}`,definition:{name:names[index%names.length]??'Synthetic title',type_id:'documentation',scope:'in_scope'},relationships:[]})),total_active:count,map_revision:1,next_after_id:''};
  }
  if (args.workspace_id === 'workspace-archive' && object(args.arguments ?? {}).id === undefined && result.structuredContent) {
    const rows = array(object(result.structuredContent).surfaces);
    if (rows[0]) object(object(rows[0]).definition).name = '<img src=x onerror=alert(1)>';
  }
  response.writeHead(200,{'content-type':'application/json'}).end(JSON.stringify(result));
});
await new Promise<void>(resolve => server.listen(0,'127.0.0.1',resolve));
const address=server.address();assert.ok(address && typeof address !== 'string');
const browser = await chromium.launch({channel:process.platform === 'win32' ? 'msedge' : undefined,headless:true}).catch(async error => {
  await new Promise<void>(resolve=>server.close(()=>resolve()));
  throw error;
});
try {
  const page=await browser.newPage({viewport:{width:1280,height:900}}), errors:string[]=[];
  page.setDefaultTimeout(10000);
  page.on('pageerror',error=>errors.push(error.message));
  page.on('console',message=>{if(message.type()==='error') process.stderr.write(`${message.text().slice(0,500)}\n`);});
  await page.goto(`http://127.0.0.1:${address.port}/`);
  const app=page.frameLocator('iframe');
  try { await app.getByRole('combobox',{name:'Workspace',exact:true}).selectOption('workspace-example'); }
  catch(error) { process.stderr.write(`${await app.locator('body').innerText()}\n${errors.join('\n')}\n`); throw error; }
  await app.locator('.graph-title').filter({hasText:'Example repository'}).waitFor();
  // The title control follows only its selected label, including after rename.
  async function pickerWidth():Promise<number> {
    return app.locator('.workspace-picker').evaluate(picker=>{
      const control=picker as HTMLSelectElement,style=getComputedStyle(control);
      const label=document.createElement('span');label.textContent=control.selectedOptions[0]?.textContent??'';
      Object.assign(label.style,{position:'absolute',visibility:'hidden',whiteSpace:'nowrap',font:style.font,letterSpacing:style.letterSpacing});
      document.body.append(label);const natural=label.getBoundingClientRect().width+parseFloat(style.paddingLeft)+parseFloat(style.paddingRight);label.remove();
      const width=control.getBoundingClientRect().width;if(Math.abs(width-natural)>2)throw new Error(`Workspace picker width ${width} differs from selected label width ${natural}`);
      return width;
    });
  }
  const initialPickerWidth=await pickerWidth();
  await mkdir(join(process.cwd(),'.build/screenshots'),{recursive:true});
  assert.equal(await app.locator('.workspace-mark>.icon').count(),1);
  async function graphOverflow(vertical:boolean):Promise<void>{
    await page.waitForFunction(expected=>{
      const doc=document.querySelector('iframe')?.contentDocument,scroll=doc?.querySelector('.graph-scroll');if(!doc||!scroll)return false;
      const elements=[doc.documentElement,doc.body,...doc.querySelectorAll('.main,.content,.graph-scroll')];
      return elements.every(node=>node.scrollWidth<=node.clientWidth+1&&(node===scroll?((node.scrollHeight>node.clientHeight+1)===expected):node.scrollHeight<=node.clientHeight+1));
    },vertical);
  }
  await graphOverflow(false);
  // Hide only explicitly excluded records; unknown scope and legacy review metadata do not hide records.
  assert.equal(await app.locator('.graph-node[aria-label="Documentation"]').count(),0);
  assert.equal(await app.locator('.graph-node[aria-label="Authentication"]').count(),1);
  await app.getByRole('button',{name:'Filter records',exact:true}).click();
  const scope=app.getByRole('combobox',{name:'Surface scope',exact:true});
  assert.equal(await scope.inputValue(),'not_out_of_scope');
  assert.equal(await scope.locator('option[value="candidate"]').count(),0);
  await scope.selectOption('all');assert.equal(await app.locator('.graph-node[aria-label="Documentation"]').count(),1);
  await scope.selectOption('out_of_scope');assert.equal(await app.locator('.graph-node').count(),1);
  await scope.selectOption('not_out_of_scope');
  await app.getByRole('button',{name:'List',exact:true}).click();
  assert.equal(await app.getByRole('columnheader',{name:'Review',exact:true}).count(),0);
  assert.equal(await app.getByRole('cell',{name:'candidate',exact:true}).count(),0);
  assert.equal(await app.getByRole('cell',{name:'approved',exact:true}).count(),0);
  await app.getByRole('button',{name:'Graph',exact:true}).click();
  await app.locator('.graph-node[aria-label="Public API"] polygon').click();
  assert.equal(await app.locator('.graph-node[aria-label="Example endpoint"]').count(),1);
  assert.equal(await app.locator('.graph-node[aria-label="Documentation"]').count(),0);
  await app.getByRole('button',{name:'‹ Back',exact:true}).click();
  async function reloadGraph():Promise<void>{
    if(!await app.locator('.filter-popover').count())await app.getByRole('button',{name:'Filter records',exact:true}).click();
    await app.getByRole('button',{name:'Refresh workspace',exact:true}).click();
  }
  graphScenario='long-titles';await reloadGraph();
  await app.locator('.graph-title').filter({hasText:'ExampleComponent'}).waitFor();
  await graphOverflow(false);
  const titleBoxes=await app.locator('.graph-title').evaluateAll(titles=>titles.map(title=>({height:title.getBoundingClientRect().height,scroll:title.scrollHeight,clamp:getComputedStyle(title).webkitLineClamp,width:title.getBoundingClientRect().width,parent:title.parentElement?.getBoundingClientRect().width})));
  assert.ok(titleBoxes.every(box=>box.height===51&&box.scroll>51&&box.clamp==='3'&&box.width===box.parent));
  await page.screenshot({path:join(process.cwd(),'.build/screenshots/wrapped-titles.png')});
  graphScenario='large-map';await reloadGraph();await app.locator('.graph-title').filter({hasText:'S24'}).waitFor();await graphOverflow(true);
  for(const width of [540,360,1280]){await page.setViewportSize({width,height:900});await graphOverflow(true);}
  // A focused neighborhood fits again, including with a record detail panel.
  await app.locator('.graph-node polygon').first().click();await graphOverflow(false);
  await app.getByRole('button',{name:'Open record',exact:true}).click();await app.locator('.detail').waitFor();await graphOverflow(false);
  await app.getByRole('button',{name:'Close record',exact:true}).click();
  graphScenario='baseline';await reloadGraph();await app.locator('.graph-title').filter({hasText:'Example repository'}).waitFor();await graphOverflow(false);
  assert.equal(await app.locator('.brand,.tabs,.section-heading,.graph-card').count(),0);
  assert.equal(await app.locator('.workspace-toolbar').count(),1);
  assert.equal(await app.locator('body').evaluate(body=>getComputedStyle(body).backgroundColor),'rgb(16, 16, 16)');
  assert.ok((await app.locator('body').evaluate(body=>getComputedStyle(body).fontFamily)).includes('Arial'));
  await mkdir(join(process.cwd(),'.build/screenshots'),{recursive:true});
  await page.screenshot({path:join(process.cwd(),'.build/screenshots/surfaces.png')});
  await app.getByRole('button',{name:'List',exact:true}).click();
  assert.equal(await app.locator('tbody tr').count(),5);
  assert.ok((await app.locator('.view-footer').innerText()).includes('5 / 6'));
  await app.getByRole('button',{name:'Example repository',exact:true}).click();
  await app.getByRole('button',{name:'Revision history',exact:true}).click();
  await app.getByRole('heading',{name:'Revision 2',exact:true}).waitFor();
  await app.getByRole('button',{name:'Close record',exact:true}).click();
  await app.getByRole('button',{name:'Findings',exact:true}).click();
  await app.locator('.lane').first().waitFor();assert.equal(await app.locator('.lane').count(),4);
  assert.equal(await app.locator('.finding-card').first().evaluate(row=>getComputedStyle(row).backgroundColor),'rgba(0, 0, 0, 0)');
  await page.screenshot({path:join(process.cwd(),'.build/screenshots/findings-ledger.png')});
  await app.locator('.finding-card').first().click();
  await app.getByRole('button',{name:'Revision history',exact:true}).click();
  await app.getByRole('heading',{name:'Revision 2',exact:true}).waitFor();
  await app.getByRole('button',{name:'Close record',exact:true}).click();
  await app.getByRole('button',{name:'Plot',exact:true}).click();
  await app.locator('.plot').waitFor();assert.ok(await app.locator('.plot-point').count() > 0);
  assert.ok((await app.locator('.plot-wrap').innerText()).includes('Unrated · 1'));
  await page.screenshot({path:join(process.cwd(),'.build/screenshots/findings-plot.png')});
  const points=await app.locator('.plot-point').count();
  await app.getByRole('button',{name:'Show Candidate',exact:true}).click();
  assert.ok(await app.locator('.plot-point').count()<points);
  await app.getByRole('button',{name:'Show Candidate',exact:true}).click();
  await app.getByRole('button',{name:'Guidance',exact:true}).click();
  await app.locator('.rule-row').first().waitFor();
  await page.screenshot({path:join(process.cwd(),'.build/screenshots/guidance.png')});
  await app.getByRole('button',{name:'Add Rule',exact:true}).click();
  const addRule=app.getByRole('dialog',{name:'Add Rule',exact:true});
  await addRule.getByRole('textbox',{name:'Rule',exact:true}).fill('Keep synthetic observations separate from assumptions.');
  await addRule.getByRole('button',{name:'Add Rule',exact:true}).click();
  await app.getByRole('status').filter({hasText:'Rules saved.'}).waitFor();
  assert.equal(await app.locator('.rule-row').count(),3);
  await app.getByRole('button',{name:'AGENTS.md',exact:true}).click();
  await app.locator('#workspace-guidance').fill('Updated synthetic guidance.');
  await app.getByRole('button',{name:'Identity',exact:true}).click();
  await app.getByRole('dialog',{name:'Discard changes?',exact:true}).getByRole('button',{name:'Cancel',exact:true}).click();
  assert.equal(await app.locator('#workspace-guidance').inputValue(),'Updated synthetic guidance.');
  await app.getByRole('button',{name:'Save Changes',exact:true}).click();
  await app.getByRole('status').filter({hasText:'Guidance saved.'}).waitFor();
  await app.getByRole('button',{name:'Identity',exact:true}).click();
  await app.getByRole('button',{name:'Edit workspace name',exact:true}).waitFor();
  await page.screenshot({path:join(process.cwd(),'.build/screenshots/identity.png')});
  await app.getByRole('button',{name:'Edit workspace name',exact:true}).click();
  const rename=app.getByRole('dialog',{name:'Edit workspace name',exact:true});
  await rename.getByRole('textbox',{name:'Workspace name',exact:true}).fill('Example Software renamed');
  await rename.getByRole('button',{name:'Apply',exact:true}).click();
  await app.getByRole('button',{name:'Save Changes',exact:true}).click();
  await app.getByRole('status').filter({hasText:'Identity saved.'}).waitFor();
  assert.equal(await app.getByRole('combobox',{name:'Workspace',exact:true}).locator('option:checked').innerText(),'Example Software renamed');
  assert.ok(await pickerWidth()>initialPickerWidth,'Renaming to a longer label expands the selector');
  const logoPng=await page.evaluate(()=>{const canvas=document.createElement('canvas');canvas.width=64;canvas.height=64;const context=canvas.getContext('2d');if(context){context.fillStyle='#7aa9e6';context.fillRect(0,0,64,64);}return canvas.toDataURL('image/png').split(',')[1]??'';});
  await app.getByLabel('Workspace logo file',{exact:true}).setInputFiles({name:'example-logo.png',mimeType:'image/png',buffer:Buffer.from(logoPng,'base64')});
  await app.locator('.workspace-logo').waitFor();
  await app.getByRole('button',{name:'Save Changes',exact:true}).click();
  await app.getByRole('status').filter({hasText:'Identity saved.'}).waitFor();
  assert.equal(await app.getByRole('button',{name:'Remove',exact:true}).isEnabled(),true);
  await app.getByRole('button',{name:'Remove Workspace',exact:true}).click();
  const removal=app.getByRole('dialog',{name:'Remove Workspace',exact:true});
  await removal.getByRole('textbox',{name:'Confirm workspace name',exact:true}).fill('Wrong example name');
  assert.equal(await removal.getByRole('button',{name:'Remove Workspace',exact:true}).isEnabled(),false);
  await removal.getByRole('textbox',{name:'Confirm workspace name',exact:true}).fill('Example Software renamed');
  assert.equal(await removal.getByRole('button',{name:'Remove Workspace',exact:true}).isEnabled(),true);
  await removal.getByRole('button',{name:'Cancel',exact:true}).click();
  await app.getByRole('button',{name:'Surfaces',exact:true}).click();
  await app.locator('.workspace-mark>canvas').waitFor();
  await app.getByRole('combobox',{name:'Workspace',exact:true}).selectOption('workspace-archive');
  await app.locator('.workspace-mark>.icon').waitFor();
  await app.locator('.graph-title').filter({hasText:'<img src=x onerror=alert(1)>'}).waitFor();
  assert.equal(await app.locator('img').count(),0);
  assert.equal(await app.getByRole('button',{name:'Research Map',exact:true}).count(),1);
  await app.getByRole('button',{name:'Findings',exact:true}).click();
  await app.getByRole('button',{name:'Example source comparison',exact:true}).waitFor();
  assert.equal(await app.getByRole('button',{name:'Plot',exact:true}).count(),0);
  for(const width of [540,360]) {
    await page.setViewportSize({width,height:850});
    assert.equal(await app.locator('body').evaluate(body=>body.scrollWidth > window.innerWidth),false);
    await pickerWidth();
  }
  await page.setViewportSize({width:540,height:850});
  await page.screenshot({path:join(process.cwd(),'.build/screenshots/narrow.png')});
  assert.equal(await app.locator('body').evaluate(body=>body.scrollWidth > window.innerWidth),false);
  await page.evaluate(()=>{
    const frame=document.querySelector('iframe');
    frame?.contentWindow?.postMessage({jsonrpc:'2.0',method:'ui/notifications/host-context-changed',params:{theme:'light',styles:{variables:{'--color-background-primary':'#fcf8ef','--color-background-secondary':'#f5efe2','--color-background-tertiary':'#e9e0d0','--color-text-primary':'#312e28','--color-text-secondary':'#746b5f','--color-border-primary':'#d9cfbd','--font-sans':'Georgia, serif'}}}},'*');
  });
  await page.waitForFunction(()=>{const body=document.querySelector('iframe')?.contentDocument?.body;return body&&getComputedStyle(body).backgroundColor==='rgb(252, 248, 239)';});
  assert.ok((await app.locator('body').evaluate(body=>getComputedStyle(body).fontFamily)).includes('Georgia'));
  await page.screenshot({path:join(process.cwd(),'.build/screenshots/host-theme.png')});
  await page.setViewportSize({width:1280,height:900});
  await app.getByRole('combobox',{name:'Workspace',exact:true}).selectOption('workspace-example');
  await app.locator('.lane').first().waitFor();
  await app.getByRole('button',{name:'Plot',exact:true}).click();
  await app.locator('.plot-point').first().waitFor();
  assert.equal(await app.locator('.plot-point polygon').first().evaluate(marker=>getComputedStyle(marker).fill),'rgb(116, 107, 95)');
  await page.screenshot({path:join(process.cwd(),'.build/screenshots/host-theme-plot.png')});
  assert.ok(calls.filter(call=>call.tool==='beale_read').every(call=>call.workspace==='workspace-example'||call.workspace==='workspace-archive'));
  assert.deepEqual(errors,[]);
  process.stdout.write('Production MCP App handshake, graph/list, ledger/plot, history, workspace switching, Guidance/Identity edits, logo upload, removal confirmation, narrow layout, and live host themes passed.\n');
} finally {await browser.close();await new Promise<void>(resolve=>server.close(()=>resolve()));}
