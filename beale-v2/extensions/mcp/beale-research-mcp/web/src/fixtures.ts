import { type Api, type Json, type ObjectValue } from './contracts.js';

const relation = (target_id: string) => ({target_id,label:'Contains',type_id:'contains'});
const surfaces: ObjectValue[] = [
  ['S1','Example repository','repository','https://github.com/example-org/example-repository',[relation('S2'),relation('S3'),relation('S4')]],
  ['S2','Authentication','code.module','src/auth',[relation('S5')]],
  ['S3','Public API','service','https://api.example.test',[relation('S6')]],
  ['S4','Documentation','documentation','https://example.test/docs',[]],
  ['S5','Session handler','code.file','src/auth/session.ts',[]],
  ['S6','Example endpoint','api.endpoint','https://api.example.test/items',[]],
].map(([id,name,type,locator,links]) => ({id:id as string,surface_revision:1,definition:{name:name as string,type_id:type as string,locator:{kind:'freeform',value:locator as string},description:'Synthetic research record for visual review.',scope:'in_scope',scope_state:id === 'S6' ? 'candidate' : 'approved'},relationships:links as Json}));
const findings: ObjectValue[] = [
  ['F1','Example boundary mismatch','candidate',75,70,0], ['F2','Input ownership question','candidate',55,65,1],
  ['F3','Example source observation','candidate',null,null,0], ['F4','Synthetic validation result','validated',80,70,3],
  ['F5','Example authorization check','validated',60,85,2], ['F6','Reviewed example consequence','screened',90,90,5],
  ['F7','Synthetic report prepared','reported',85,80,6], ['F8','Example counter-evidence','rejected',30,20,2],
].map(([id,title,status,impact,reach,evidence]) => ({id:id as string,title:title as string,status:status as string,impact_score:impact as Json,reachability_score:reach as Json,evidence_count:evidence as number,revision:2,verified:status === 'validated',summary:'Synthetic fixture only. No real target or vulnerability is represented.'}));
export const previewApi: Api = {call:async (name,args) => {
  let value: ObjectValue;
  if (name === 'beale_workspaces') value = {workspaces:[{id:'workspace-example',name:'Example Software',mode:'security',map_label:'Surfaces'},{id:'workspace-archive',name:'Example Archive',mode:'history',map_label:'Research Map'}]};
  else if (name === 'beale_tools') value = {tools:(args.workspace_id === 'workspace-example' ? ['surface_query','surface_get','surface_history','findings_query','findings_read','findings_history'] : ['research_map_query','research_map_get','research_map_history','research_findings_query','research_findings_read','research_findings_history']).map(name => ({name}))};
  else if (name === 'beale_workspace_view') value = structuredClone(forms[args.workspace_id as string] ?? {});
  else if (name === 'beale_workspace_edit') {
    const form = forms[args.workspace_id as string]; if (!form) throw new Error('Missing synthetic workspace.');
    if (args.section === 'rules') { form.rules = args.rules ?? []; form.rules_revision = Number(form.rules_revision) + 1; }
    else { if (args.section === 'identity') { form.name = args.name ?? form.name ?? ''; if(args.logo_rgba) form.logo_rgba=args.logo_rgba; } else form.guidance = args.guidance ?? ''; form.foundation_revision = Number(form.foundation_revision) + 1; }
    value = structuredClone(form);
  }
  else if (name === 'beale_workspace_remove') value = {removed:true};
  else if (name === 'beale_read') {
    const tool = args.tool as string, input = args.arguments as ObjectValue;
    if (tool.endsWith('_query')) value = tool.includes('map') || tool.startsWith('surface') ? {surfaces,total_active:6,map_revision:1,next_after_id:''} : args.workspace_id === 'workspace-example' ? {records:findings,total:8,next_offset:null} : {records:[{id:'R1',title:'Example source comparison',summary:'Synthetic archival records have an unresolved discrepancy.',revision:2,assessment:{outcome:'inconclusive',current:true,evidence_refs:[{kind:'document',reference:'example-source'}]}}],next_offset:null};
    else if (tool.endsWith('_history')) {
      const revisions = [{number:2,reason:'Clarified the synthetic observation',session_id:'mcp-external'},{number:1,reason:'Recorded the example candidate',session_id:'mcp-external'}];
      value = tool.startsWith('surface') || tool.startsWith('research_map') ? {lineage:revisions,next_after_revision:0} : tool.startsWith('findings') ? {record:{history:revisions},next_history_offset:null} : {revisions,next_offset:null};
    }
    else value = tool.includes('map') || tool.startsWith('surface') ? {surface:surfaces.find(row => row.id === input.id) ?? {},surface_revision:1} : {record:{...(findings.find(row => row.id === input.id) ?? {id:'R1',title:'Example source comparison'}),evidence_refs:[{kind:'document',reference:'https://example.test/source',note:'Synthetic evidence fixture'}]}};
  } else throw new Error('Unknown synthetic preview operation.');
  return {structuredContent:value,isError:false};
}};

const forms: Record<string,ObjectValue> = Object.fromEntries([
  ['workspace-example','Example Software','security'],['workspace-archive','Example Archive','history'],
].map(([id,name,mode])=>[id,{workspace_id:id??'',name:name??'',mode:mode??'',directory:'/example/research/workspace',logo_rgba:[],guidance:'Investigate synthetic examples within the recorded scope. Preserve observations and evidence.',foundation_revision:1,rules_revision:1,rules:['Inspect example.test and local synthetic fixtures only.','Production user data and third-party services are out of scope.']}]));
