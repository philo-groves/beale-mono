import assert from 'node:assert/strict';
import test from 'node:test';
import { Explorer } from '../src/store.js';
import { type Json, type ObjectValue, finding, rating, surface, roots } from '../src/contracts.js';
const result = (value: ObjectValue) => ({structuredContent:value,isError:false});
const catalog = result({workspaces:[{id:'workspace-example',name:'Example Software',mode:'security',map_label:'Surfaces'},{id:'workspace-other',name:'Example Archive',mode:'history',map_label:'Research Map'}]});

test('workspace changes discard delayed results and never reuse a mutable global target',async () => {
  let resolveOld: (value: unknown) => void = () => {};
  const old = new Promise(resolve => { resolveOld = resolve; });
  const calls: ObjectValue[] = [];
  const state = new Explorer({call:async (name,args) => {
    calls.push({name,...args});
    if (name === 'beale_workspaces') return catalog;
    if (name === 'beale_workspace_view') return result({workspace_id:args.workspace_id??'',logo_rgba:[]});
    if (name === 'beale_tools') return result({tools:[{name:args.workspace_id === 'workspace-example' ? 'surface_query' : 'research_map_query'}]});
    if (args.workspace_id === 'workspace-example') return old;
    return result({surfaces:[{id:'S1',definition:{name:'Other workspace source'}}],map_revision:2,next_after_id:'',total_active:1});
  }},() => {});
  await state.connect();
  const pending = state.select('workspace-example');
  await new Promise(resolve => setTimeout(resolve,0));
  await state.select('workspace-other');
  resolveOld(result({surfaces:[{id:'S1',definition:{name:'Stale private observation'}}],map_revision:1,next_after_id:'',total_active:1}));
  await pending;
  assert.equal(state.selected?.id,'workspace-other');
  assert.equal(state.surfaces[0]?.name,'Other workspace source');
  assert.equal(state.loading,false);
  assert.ok(calls.filter(call => call.name === 'beale_read').every(call => typeof call.workspace_id === 'string'));
});

test('surface pagination retains the exact revision and current workspace',async () => {
  const pages: ObjectValue[] = [];
  const state = new Explorer({call:async (name,args) => {
    if (name === 'beale_workspaces') return catalog;
    if (name === 'beale_workspace_view') return result({workspace_id:args.workspace_id??'',logo_rgba:[]});
    if (name === 'beale_tools') return result({tools:[{name:'surface_query'}]});
    pages.push(args);
    return result({surfaces:[{id:pages.length === 1 ? 'S1' : 'S2',definition:{name:'Example'}}],map_revision:17,next_after_id:pages.length === 1 ? 'S1' : '',total_active:2});
  }},() => {});
  await state.connect(); await state.select('workspace-example'); await state.loadMore();
  assert.deepEqual(pages[1],{workspace_id:'workspace-example',tool:'surface_query',arguments:{limit:50,include_relationships:true,after_id:'S1',map_revision:17}});
  assert.equal(state.surfaces.length,2); assert.equal(state.more,false);
});

test('missing scores remain unrated and only recorded containment creates roots',() => {
  const record = finding({id:'F1',title:'Example',impact_score:null,reachability_score:90});
  assert.equal(record.impact,null); assert.equal(rating(record),'Unrated');
  assert.equal(rating(finding({impact_score:90,reachability_score:90})),'Critical');
  const input: Json[] = [{id:'S1',definition:{name:'Root'},relationships:[{target_id:'S2',type_id:'contains'}]},{id:'S2',definition:{name:'Child'}}];
  assert.deepEqual(roots(input.map(surface)).map(row => row.id),['S1']);
});

test('history follows each canonical cursor',async () => {
  for (const [id,tab,tool] of [['workspace-example','surfaces','surface_history'],['workspace-example','findings','findings_history'],['workspace-other','findings','research_findings_history']] as const) {
    const historyCalls: ObjectValue[] = [];
    let finish: (value: unknown) => void = () => {};
    const pending = new Promise(resolve => {finish=resolve;});
    const state = new Explorer({call:async(name,args)=>{
      if (name==='beale_workspaces') return catalog;
      if (name==='beale_tools') return result({tools:[{name:tab==='surfaces'?'surface_query':id==='workspace-example'?'findings_query':'research_findings_query'}]});
      if (args.tool===tool) {
        const rows=[{number:historyCalls.length+1,reason:'Synthetic revision'}];
        historyCalls.push(args);
        const next=historyCalls.length===1?1:null;
        return result(tab==='surfaces'?{lineage:rows,next_after_revision:next??0}:id==='workspace-example'?{record:{history:rows},next_history_offset:next}:{revisions:rows,next_offset:next});
      }
      if (String(args.tool).endsWith('_get')||String(args.tool).endsWith('_read')) return pending;
      return result({surfaces:[],records:[]});
    }},()=>{});
    await state.connect();state.tab=tab;await state.select(id);
    const loading=state.open('record-example');finish(result({record:{title:'Example'}}));await loading;
    await state.loadHistory();await state.loadHistory();await state.loadHistory();
    assert.equal(state.history.length,2);assert.equal(historyCalls.length,2);assert.equal(state.historyMore,false);
    assert.deepEqual(historyCalls[1],{workspace_id:id,tool,arguments:tab==='surfaces'?{id:'record-example',limit:25,after_revision:1}:{id:'record-example',offset:1}});
  }
});

test('switching a Security plot to a domain workspace resets the view',async()=>{
  const state=new Explorer({call:async(name)=>name==='beale_workspaces'?catalog:result({tools:[]})},()=>{});
  await state.connect();state.tab='findings';state.view='plot';await state.select('workspace-other');
  assert.equal(state.view,'ledger');
});

const form = (id:string,name:string) => ({workspace_id:id,name,mode:'security',directory:'/example/research/workspace',logo_rgba:[],guidance:'Synthetic guidance.',rules:['Inspect synthetic fixtures only.'],foundation_revision:4,rules_revision:7});

test('optional header logos follow workspace selection and saved identity without stale responses',async()=>{
  let finish:(value:unknown)=>void=()=>{};
  const pending=new Promise(resolve=>{finish=resolve;});
  const logo=Array<number>(64*64*4).fill(180);
  const state=new Explorer({call:async(name,args)=>{
    if(name==='beale_workspaces')return catalog;
    if(name==='beale_workspace_view')return args.workspace_id==='workspace-example'?pending:result(form('workspace-other','Example Archive'));
    if(name==='beale_workspace_edit')return result({...form('workspace-other','Example Archive'),logo_rgba:logo});
    return result({tools:[]});
  }},()=>{});
  await state.connect();await state.select('workspace-example');await state.select('workspace-other');
  finish(result({...form('workspace-example','Example Software'),logo_rgba:logo}));
  await new Promise(resolve=>setTimeout(resolve,0));assert.deepEqual(state.workspaceLogo,[]);
  await state.switchTab('identity');state.draftLogo=logo;await state.saveForm('identity');
  assert.deepEqual(state.workspaceLogo,logo);
  await state.select('');assert.deepEqual(state.workspaceLogo,[]);
});

test('operator forms use app-only operations, retain drafts on conflicts, and bind the correct revision',async()=>{
  const calls:ObjectValue[]=[];
  const state=new Explorer({call:async(name,args)=>{
    calls.push({operation:name,...args});
    if(name==='beale_workspaces')return catalog;
    if(name==='beale_workspace_view')return result(form('workspace-example','Example Software'));
    return {isError:true,content:[{type:'text',text:'Workspace changed; reload the form.'}]};
  }},()=>{});
  await state.connect();state.tab='identity';await state.select('workspace-example');
  assert.equal(state.form?.foundationRevision,4);state.draftName='Example renamed';await state.saveForm('identity');
  assert.ok(state.dirty());assert.equal(state.draftName,'Example renamed');assert.ok(state.error.includes('Workspace changed'));
  assert.deepEqual(calls.at(-1),{operation:'beale_workspace_edit',name:'Example renamed',workspace_id:'workspace-example',section:'identity',expected_revision:4,logo_rgba:[]});
  await state.saveForm('rules',['Synthetic replacement rule.']);
  assert.equal(calls.at(-1)?.expected_revision,7);
  assert.ok(!calls.some(call=>call.operation==='beale_tools'||call.operation==='beale_call'||call.operation==='beale_read'));
});

test('workspace switching discards delayed operator form responses and save results',async()=>{
  let finishRead:(value:unknown)=>void=()=>{},finishSave:(value:unknown)=>void=()=>{};
  const read=new Promise(resolve=>{finishRead=resolve;}),save=new Promise(resolve=>{finishSave=resolve;});
  let deferRead=true;
  const state=new Explorer({call:async(name,args)=>{
    if(name==='beale_workspaces')return catalog;
    if(name==='beale_workspace_edit')return save;
    return args.workspace_id==='workspace-example'&&deferRead?read:result(form(String(args.workspace_id),args.workspace_id==='workspace-example'?'Example Software':'Example Archive'));
  }},()=>{});
  await state.connect();state.tab='identity';const pending=state.select('workspace-example');await state.select('workspace-other');
  finishRead(result(form('workspace-example','Stale example')));await pending;assert.equal(state.form?.name,'Example Archive');
  deferRead=false;await state.select('workspace-example');state.draftName='Old workspace edit';const saving=state.saveForm('identity');
  await state.select('workspace-other');finishSave(result(form('workspace-example','Old workspace edit')));await saving;
  assert.equal(state.form?.name,'Example Archive');assert.equal(state.formSaving,false);
});
