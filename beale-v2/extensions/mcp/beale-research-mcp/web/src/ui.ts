import { type Api,object,str,num } from './contracts.js';
import { Explorer,type Tab } from './store.js';
import { el,button,iconButton,icon,type Glyph } from './elements.js';
import { ResearchViews } from './research-views.js';
import { confirmDialog,guidance,identity,ruleDialog } from './forms.js';

export function startExplorer(api:Api):Explorer {
  const mount=document.getElementById('app');if(!mount)throw new Error('Workspace UI is missing its mount.');
  const state=new Explorer(api,render),views=new ResearchViews(state,render);
  let resizeFrame=0;
  const observer=new ResizeObserver(entries=>{
    const box=entries[0]?.contentRect;if(!box)return;
    if(Math.abs(views.size.width-box.width)<1&&Math.abs(views.size.height-box.height)<1)return;
    views.size={width:box.width,height:box.height};cancelAnimationFrame(resizeFrame);resizeFrame=requestAnimationFrame(render);
  });observer.observe(mount);
  const dispose=state.dispose.bind(state);state.dispose=()=>{observer.disconnect();cancelAnimationFrame(resizeFrame);views.dispose();dispose();};
  function navigate(action:()=>void):void {
    if(state.formSaving)return;
    if(state.dirty()){confirmDialog('Discard changes?','Your unsaved workspace changes will be discarded.','Discard changes',action);return;}
    action();
  }
  function switchTab(tab:Tab):void {if(tab!==state.tab)navigate(()=>{views.reset();void state.switchTab(tab);});}
  function group(choices:{id:string;label:string;glyph:Glyph;action:()=>void}[],selected:string,cls=''):HTMLElement {
    const node=el('div',`segmented ${cls}`);node.setAttribute('role','group');
    for(const choice of choices){const control=button(choice.label,choice.action,choice.id===selected?'selected':'',choice.glyph);control.setAttribute('aria-label',choice.label);control.setAttribute('aria-pressed',String(choice.id===selected));control.title=choice.label;control.disabled=state.formSaving;node.append(control);}
    return node;
  }
  function header():HTMLElement {
    const bar=el('header','workspace-toolbar'),picker=el('select','workspace-picker');picker.setAttribute('aria-label','Workspace');picker.disabled=state.formSaving;
    const placeholder=el('option','','Select a workspace');placeholder.value='';picker.append(placeholder);
    for(const workspace of state.workspaces){const option=el('option','',workspace.name);option.value=workspace.id;picker.append(option);}
    picker.value=state.selected?.id??'';picker.onchange=()=>{const id=picker.value;picker.value=state.selected?.id??'';navigate(()=>{views.reset();void state.select(id);});};
    // Size the native select from the current label, independent of other options.
    const pickerWrap=el('div','workspace-picker-wrap'),pickerLabel=el('span','workspace-picker-label',picker.selectedOptions[0]?.textContent??'Select a workspace');pickerLabel.setAttribute('aria-hidden','true');pickerWrap.append(pickerLabel,picker);
    const workspaceControl=el('div','workspace-picker-control'),mark=el('span','workspace-mark');mark.setAttribute('aria-hidden','true');
    if(state.workspaceLogo.length===64*64*4){const canvas=el('canvas');canvas.width=64;canvas.height=64;canvas.getContext('2d')?.putImageData(new ImageData(new Uint8ClampedArray(state.workspaceLogo),64,64),0,0);mark.append(canvas);}else mark.append(icon('folder'));
    workspaceControl.append(mark,pickerWrap);bar.append(workspaceControl);
    if(state.tab==='surfaces')bar.append(group([{id:'graph',label:'Graph',glyph:'surfaces',action:()=>{state.view='graph';render();}},{id:'inventory',label:'List',glyph:'list',action:()=>{state.view='inventory';render();}}],state.view));
    else if(state.tab==='findings')bar.append(group((state.selected?.mode==='security'||!state.selected)?[
      {id:'ledger',label:'Ledger',glyph:'ledger',action:()=>{state.view='ledger';render();}},
      {id:'plot',label:'Plot',glyph:'plot',action:()=>{state.view='plot';render();}},
    ]:[{id:'ledger',label:'Ledger',glyph:'ledger',action:()=>{state.view='ledger';render();}}],state.view));
    else if(state.tab==='guidance')bar.append(group([
      {id:'rules',label:'Rules',glyph:'guidance',action:()=>navigate(()=>{state.guidanceView='rules';render();})},
      {id:'agents',label:'AGENTS.md',glyph:'evidence',action:()=>{state.guidanceView='agents';render();}},
    ],state.guidanceView));
    if(state.selected&&state.tab==='guidance'&&state.guidanceView==='rules'){
      const add=button('Add Rule',()=>ruleDialog(state),'form-button add-button','plus');add.disabled=state.loading||state.formSaving||!state.form;bar.append(add);
    }
    bar.append(el('div','toolbar-spacer'));
    const nav=group([
      {id:'findings',label:'Findings',glyph:'findings',action:()=>switchTab('findings')},
      {id:'surfaces',label:state.selected?.mapLabel??'Surfaces',glyph:'surfaces',action:()=>switchTab('surfaces')},
      {id:'guidance',label:'Guidance',glyph:'guidance',action:()=>switchTab('guidance')},
      {id:'identity',label:'Identity',glyph:'identity',action:()=>switchTab('identity')},
    ],state.tab,'view-switcher');nav.setAttribute('aria-label','Workspace views');bar.append(nav);return bar;
  }
  function render():void {
    if(!mount)return;
    const active=document.activeElement instanceof HTMLInputElement?document.activeElement:null,focus=active?.dataset.focus,caret=active?.selectionStart;
    mount.replaceChildren(header());
    const main=el('main',state.detailId?'main with-detail':'main'),content=el('section',state.tab==='surfaces'&&state.view==='graph'?'content graph-content':'content');
    if(!state.selected){const welcome=el('div','welcome');welcome.append(icon('folder'),el('h1','','Choose a workspace'),el('p','muted','Select a Beale workspace to view its research.'));if(state.error)welcome.append(el('p','error',friendlyError(state.error)));content.append(welcome);}
    else {
      if(state.error){const error=el('div','notice error');error.append(el('p','',friendlyError(state.error)),button('Reload workspace',()=>navigate(()=>{void state.refresh();}),'form-button'));content.append(error);}
      if(state.message){const message=el('p','notice success',state.message);message.setAttribute('role','status');content.append(message);}
      if(state.loading&&!(state.surfaces.length||state.findings.length||state.form))content.append(el('p','notice','Loading workspace…'));
      else if(state.tab==='guidance'||state.tab==='identity'){if(state.form)content.append(state.tab==='guidance'?guidance(state):identity(state,render));}
      else if(!state.available()&&!state.error)content.append(el('p','notice',`${state.tab==='surfaces'?state.selected.mapLabel:'Findings'} is not enabled for this workspace.`));
      else if(state.tab==='surfaces')content.append(state.view==='inventory'?views.inventory():views.graph());
      else content.append(state.view==='plot'&&state.selected.mode==='security'?views.plot():views.ledger());
      if(state.more){const more=button(state.loading?'Loading…':'Load more',()=>{void state.loadMore();},'form-button load-more');more.disabled=state.loading;content.append(more);}
      if(views.showFilters&&(state.tab==='surfaces'||state.tab==='findings'))content.append(views.filters());
    }
    main.append(content);if(state.detailId)main.append(detail());mount.append(main);
    views.observeGraphViewport(mount.querySelector('.graph-scroll'));
    mount.querySelectorAll<HTMLElement>('.fade').forEach(node=>node.classList.toggle('truncated',node.scrollWidth>node.clientWidth));
    if(focus){const input=mount.querySelector<HTMLInputElement>(`[data-focus="${focus}"]`);input?.focus();if(caret!==null&&caret!==undefined)input?.setSelectionRange(caret,caret);}
  }
  function detail():HTMLElement {
    const panel=el('aside','detail');panel.setAttribute('aria-label','Research record detail');const head=el('div','detail-heading');head.append(el('span','muted small',state.detailId),iconButton('Close record',()=>{state.closeDetail();render();},'close'));panel.append(head);
    if(state.detailError)panel.append(el('p','error',friendlyError(state.detailError)));
    if(!state.detail){panel.append(el('p','muted',state.detailLoading?'Loading record…':'Record unavailable.'));return panel;}
    const record=object(state.detail.surface??state.detail.record??state.detail),definition=record.definition?object(record.definition):null;
    panel.append(el('h2','',str(record.title)||(definition&&str(definition.name))||state.detailId));
    if(definition){panel.append(el('p','muted small',`${str(definition.type_id)} · ${str(definition.scope).replaceAll('_',' ')}`),el('p','detail-copy',str(definition.description)));if(definition.locator)panel.append(el('code','locator',str(object(definition.locator).value)));}else panel.append(el('p','detail-copy',str(record.summary)));
    const full=el('details','record-fields');full.append(el('summary','','Evidence and full record'),el('pre','',JSON.stringify(record,null,2)));panel.append(full);
    const history=button(state.detailLoading?'Loading history…':state.historyLoaded?state.historyMore?'Load more revisions':'History loaded':'Revision history',()=>{void state.loadHistory();},'form-button');history.disabled=state.detailLoading||(state.historyLoaded&&!state.historyMore);panel.append(history);
    for(const revision of state.history){const value=object(revision),card=el('div','history-card');card.append(el('h3','',`Revision ${num(value.number)}`),el('p','muted small',str(value.reason)||str(value.action)),el('p','muted small',str(value.session_id)||str(value.actor)));const changes=el('details','record-fields');changes.append(el('summary','','Recorded changes'),el('pre','',JSON.stringify(value,null,2)));card.append(changes);panel.append(card);}
    return panel;
  }
  render();void state.connect();return state;
}
function friendlyError(message:string):string {
  if(/snapshot|map.*changed/i.test(message))return 'The research map changed. Refresh to load its current records.';
  if(/unknown global.*tool|method not found/i.test(message))return 'This view requires the updated Beale app-server. Rebuild and restart it, then reopen Beale.';
  return message;
}
