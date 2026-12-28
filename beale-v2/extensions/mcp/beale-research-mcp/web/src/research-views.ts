import { type Finding,type Surface,neighbors,roots,rating,stages } from './contracts.js';
import { Explorer } from './store.js';
import { el,svg,button,iconButton,icon,hex,stageMarker } from './elements.js';

const color=(status:string):string=>stages.some(stage=>stage.id===status)?`var(--stage-${status})`:'var(--muted)';
const date=(ms:number):string=>ms?new Intl.DateTimeFormat(undefined,{month:'short',day:'numeric',year:'numeric'}).format(ms):'';

export class ResearchViews {
  showFilters=false;
  plotPair='';
  hiddenStages=new Set<string>();
  size={width:window.innerWidth,height:window.innerHeight};
  private graphViewport={width:window.innerWidth,height:window.innerHeight-94};
  private graphObserver:ResizeObserver|null=null;
  private graphFrame=0;
  constructor(private state:Explorer,private render:()=>void) {}
  observeGraphViewport(target:HTMLElement|null):void {
    this.graphObserver?.disconnect();
    if(!target)return;
    this.graphObserver=new ResizeObserver(()=>{
      if(!target.isConnected)return;
      const width=target.clientWidth,height=target.clientHeight;
      if(width===this.graphViewport.width&&height===this.graphViewport.height)return;
      this.graphViewport={width,height};cancelAnimationFrame(this.graphFrame);this.graphFrame=requestAnimationFrame(this.render);
    });this.graphObserver.observe(target);
  }
  dispose():void {this.graphObserver?.disconnect();cancelAnimationFrame(this.graphFrame);}
  reset():void {this.plotPair='';this.showFilters=false;this.hiddenStages.clear();}
  filters():HTMLElement {
    const bar=el('div','filter-popover'),search=el('input');search.type='search';search.placeholder='Filter loaded records';search.setAttribute('aria-label','Filter loaded records');search.dataset.focus='search';search.value=this.state.query;
    search.oninput=()=>{this.state.query=search.value;this.render();};bar.append(search);
    if(this.state.tab==='surfaces') {
      const scope=el('select');scope.setAttribute('aria-label','Surface scope');
      for(const [value,label] of [['not_out_of_scope','Hide out of scope'],['all','All scopes'],['in_scope','In scope'],['out_of_scope','Out of scope']]){const option=el('option','',label);option.value=value??'';scope.append(option);}
      scope.value=this.state.scope;scope.onchange=()=>{this.state.scope=scope.value;this.render();};bar.append(scope);
    }
    bar.append(iconButton('Refresh workspace',()=>{void this.state.connect().then(()=>this.state.refresh());},'refresh'));return bar;
  }
  private footer(count:string):HTMLElement {
    const foot=el('div','view-footer');foot.append(el('span','small',count),iconButton('Filter records',()=>{this.showFilters=!this.showFilters;this.render();},'filter'));return foot;
  }
  private surfaces():Surface[] {
    const state=this.state,query=state.query.toLowerCase();
    return state.surfaces.filter(record=>(!query||`${record.id} ${record.name} ${record.type} ${record.locator} ${record.description}`.toLowerCase().includes(query))&&(state.scope==='all'||(state.scope==='not_out_of_scope'&&record.scope!=='out_of_scope')||state.scope===record.scope));
  }
  inventory():HTMLElement {
    const state=this.state,records=this.surfaces(),wrap=el('div','inventory'),table=el('table'),head=el('thead'),tr=el('tr');
    for(const label of ['Entity','Type','Scope','Revision'])tr.append(el('th','',label));head.append(tr);table.append(head);
    const body=el('tbody');for(const record of records) {
      const row=el('tr'),name=el('td');name.append(button(record.name,()=>{void state.open(record.id);},'text-button'),el('div','muted small',`${record.id} · ${record.locator}`));
      row.append(name,el('td','muted',record.type),el('td',record.scope==='out_of_scope'?'danger':'',record.scope.replaceAll('_',' ')),el('td','muted',String(record.revision)));body.append(row);
    }
    table.append(body);const scroll=el('div','table-scroll');scroll.append(table);wrap.append(scroll,this.footer(`${records.length} / ${state.total} entities`));return wrap;
  }
  graph():HTMLElement {
    const state=this.state,records=this.surfaces(),wrap=el('div','surface-graph');
    const selected=records.find(record=>record.id===state.focusId),centers=selected?[selected]:roots(records);
    const width=Math.max(1,this.graphViewport.width),height=this.graphViewport.height;
    const columns=Math.min(Math.max(1,Math.floor(width/360)),Math.max(1,centers.length));
    const cellWidth=Math.min(360,width),worldHeight=Math.ceil(centers.length/columns)*280;
    const available=Math.max(0,height-102),offsetX=Math.max(0,(width-columns*cellWidth)/2),offsetY=30+Math.max(0,(available-worldHeight)/2);
    const sceneHeight=102+Math.max(worldHeight,available),scene=svg('svg',{width:'100%',height:sceneHeight,viewBox:`0 0 ${width} ${sceneHeight}`,class:'graph-scene',role:'img','aria-label':'Recorded workspace relationships'});
    const points=new Map<string,{record:Surface;x:number;y:number;root:boolean}>();
    centers.forEach((record,index)=>{
      const x=(index%columns+.5)*cellWidth+offsetX,y=Math.floor(index/columns)*280+170+offsetY;
      points.set(record.id,{record,x,y,root:true});
      const children=selected?neighbors(records,record.id):record.links.filter(link=>link.type==='contains').flatMap(link=>records.find(row=>row.id===link.target)??[]);
      children.forEach((child,position)=>{const angle=position*2.3999631-Math.PI/2,radius=Math.min(95,55+28*Math.floor(position/8));if(!points.has(child.id))points.set(child.id,{record:child,x:x+radius*Math.cos(angle),y:y+radius*Math.sin(angle),root:false});});
    });
    for(const from of points.values())for(const link of from.record.links){const to=points.get(link.target);if(!to||to===from)continue;const line=svg('line',{x1:from.x,y1:from.y,x2:to.x,y2:to.y,stroke:'var(--graph-line)','stroke-width':1});const title=svg('title');title.textContent=`${from.record.name} → ${to.record.name} · ${link.label}`;line.append(title);scene.append(line);}
    for(const {record,x,y,root} of points.values()) {
      const g=svg('g',{class:'graph-node',role:'button',tabindex:0,'aria-label':record.name}),title=svg('title');title.textContent=`${record.id} · ${record.name}\n${record.locator}`;
      g.append(title,svg('polygon',{points:hex(x,y,root?9:7),fill:record.scope==='out_of_scope'?'var(--danger)':'var(--graph-node)'}));
      if(root){const titleWidth=Math.max(1,Math.min(300,cellWidth-32)),label=svg('foreignObject',{x:x-titleWidth/2,y:y-141,width:titleWidth,height:51}),text=el('div','graph-title',record.name);text.append(el('span','muted',` ${record.id}`));label.append(text);g.append(label);}
      const open=()=>{if(state.focusId===record.id)void state.open(record.id);else{state.focusId=record.id;this.render();}};
      g.addEventListener('click',open);g.addEventListener('keydown',event=>{if(event instanceof KeyboardEvent&&(event.key==='Enter'||event.key===' ')){event.preventDefault();open();}});scene.append(g);
    }
    const scroll=el('div','graph-scroll');scroll.append(scene);wrap.append(scroll);
    if(selected){const trail=el('div','breadcrumbs');trail.append(button('‹ Back',()=>{state.focusId='';this.render();},'form-button'),button('Open record',()=>{void state.open(selected.id);},'form-button'));wrap.append(trail);}
    if(!centers.length)wrap.append(el('p','notice graph-empty',state.surfaces.length?'No items match the filter.':'No entities recorded yet.'));
    wrap.append(this.footer(`${records.length} / ${state.total} ${state.selected?.mode==='security'?'surfaces':'entities'}`));return wrap;
  }
  private findings():Finding[] {
    const query=this.state.query.toLowerCase();return this.state.findings.filter(record=>!query||`${record.id} ${record.title} ${record.summary} ${record.status}`.toLowerCase().includes(query));
  }
  private findingRow(record:Finding):HTMLElement {
    const card=button('',()=>{void this.state.open(record.id);},'finding-card'),head=el('div','finding-meta');
    head.append(el('span',`rating rating-${rating(record).toLowerCase()}`,rating(record)==='Unrated'?'Unscored':rating(record)));
    if(record.impact!==null&&record.reachability!==null)head.append(el('span','small muted',`${record.impact} Impact`),el('span','small muted',`${record.reachability} Reach`));
    head.append(el('span','finding-id small',record.id));card.append(head,el('h3','',record.title),el('p','muted',record.summary));
    const foot=el('div','finding-footer small muted'),surfaces=el('span','metadata-item'),evidence=el('span',`metadata-item ${record.evidence===0&&record.status!=='candidate'?'warning':''}`);
    surfaces.append(icon('surfaces'),document.createTextNode(String(record.surfaceCount)));surfaces.title=`${record.surfaceCount} surfaces`;
    evidence.append(icon('evidence'),document.createTextNode(record.evidence?String(record.evidence):'None'));evidence.title=`${record.evidence} supporting evidence references`;
    foot.append(surfaces,evidence,el('span','finding-date',date(record.updated)));card.append(foot);
    if(record.applicability==='needs_review'||record.applicability==='unavailable')card.append(el('p','small warning',record.applicability==='needs_review'?'Needs review: referenced research changed':'References unavailable'));
    return card;
  }
  private rejected():HTMLElement {
    const records=this.findings().filter(record=>record.status==='rejected'),section=el('details','rejected');section.append(el('summary','muted',`Rejected · ${records.length}`));records.forEach(record=>section.append(this.findingRow(record)));return section;
  }
  ledger():HTMLElement {
    const state=this.state,wrap=el('div','ledger');
    if(state.selected?.mode!=='security') {
      const table=el('table'),head=el('thead'),row=el('tr'),body=el('tbody');for(const name of ['Finding','Assessment','Evidence','Revision'])row.append(el('th','',name));head.append(row);table.append(head);
      for(const record of this.findings()){const tr=el('tr'),title=el('td');title.append(button(record.title,()=>{void state.open(record.id);},'text-button'),el('p','muted small',`${record.id} · ${record.summary}`));tr.append(title,el('td','',record.status.replaceAll('_',' ')),el('td','muted',String(record.evidence)),el('td','muted',String(record.revision)));body.append(tr);}table.append(body);const scroll=el('div','table-scroll');scroll.append(table);wrap.append(scroll);
    } else {
      const lanes=el('div','lanes');for(const stage of stages){const records=this.findings().filter(record=>record.status===stage.id),lane=el('section','lane'),heading=el('div','lane-heading'),dot=stageMarker(color(stage.id));heading.append(dot,el('h2','',stage.label),el('span','muted small',String(records.length)));lane.append(heading);const list=el('div','lane-records');if(!records.length)list.append(el('p','lane-empty muted','No findings in this stage'));records.forEach(record=>list.append(this.findingRow(record)));lane.append(list);lanes.append(lane);}wrap.append(lanes);if(this.findings().some(record=>record.status==='rejected'))wrap.append(this.rejected());
    }
    wrap.append(this.footer(`${state.findings.length} findings`));return wrap;
  }
  plot():HTMLElement {
    const state=this.state,wrap=el('div','plot-wrap'),records=this.findings().filter(record=>record.status!=='rejected'&&!this.hiddenStages.has(record.status));
    const detailWidth=state.detailId&&this.size.width>800?350:0;
    const width=Math.max(300,this.size.width-48-detailWidth),height=Math.max(380,this.size.height-218);
    const left=52,right=width-30,top=65,bottom=height-60,middleX=(left+right)/2,middleY=(top+bottom)/2;
    const chart=svg('svg',{viewBox:`0 0 ${width} ${height}`,class:'plot',role:'img','aria-label':'Findings by reachability and impact'});
    const text=(x:number,y:number,label:string,cls='chart-label',fill='var(--muted)',anchor='start')=>{const node=svg('text',{x,y,class:cls,fill,'text-anchor':anchor});node.textContent=label;chart.append(node);};
    chart.append(svg('line',{x1:middleX,y1:top,x2:middleX,y2:bottom,stroke:'var(--line)'}),svg('line',{x1:left,y1:middleY,x2:right,y2:middleY,stroke:'var(--line)'}),svg('path',{d:`M${middleX-3} ${top+6}l3-6 3 6M${right-6} ${middleY-3}l6 3-6 3`,fill:'var(--muted)'}));
    for(const n of [0,25,50,75,100]){text(26,bottom-n/100*(bottom-top)+4,String(n),'chart-tick','var(--muted)','middle');text(left+n/100*(right-left),bottom+20,String(n),'chart-tick','var(--muted)','middle');}
    text(left,30,'Impact ↑','chart-title','var(--text)');text(right,bottom+48,'Reach →','chart-title','var(--text)','end');text(left,bottom+48,'Scores · 0–100');
    for(const [x,y,a,b] of [[left+12,top+22,'Higher impact','Lower reachability'],[middleX+12,top+22,'Higher impact','Higher reachability'],[left+12,middleY+22,'Lower impact','Lower reachability'],[middleX+12,middleY+22,'Lower impact','Higher reachability']] as const){text(x,y,a);text(x,y+12,b);}
    const groups=new Map<string,Finding[]>();for(const record of records){if(record.impact===null||record.reachability===null)continue;const key=`${record.impact}/${record.reachability}`;groups.set(key,[...(groups.get(key)??[]),record]);}
    let rated=0;for(const [key,group] of groups){const first=group[0];if(!first||first.impact===null||first.reachability===null)continue;rated+=group.length;
      const x=left+first.reachability/100*(right-left),y=bottom-first.impact/100*(bottom-top),g=svg('g',{class:'plot-point',tabindex:0,role:'button','aria-label':`${group.length} findings: impact ${first.impact}, reachability ${first.reachability}`});
      const title=svg('title');title.textContent=group.map(record=>`${record.id}: ${record.title} · ${record.impact} Impact · ${record.reachability} Reach`).join('\n');g.append(title,svg('polygon',{points:hex(x,y,group.length>1?10:6),fill:color(first.status)}));
      const label=svg('text',{x:group.length>1?x:x+(x>right-28?-20:18),y:y+3,'text-anchor':group.length>1?'middle':'start',fill:group.length>1?'var(--bg)':color(first.status),class:'chart-tick'});label.textContent=group.length>1?String(group.length):first.id;g.append(label);
      const open=()=>{this.plotPair=key;this.render();if(group.length===1)void state.open(first.id);};g.addEventListener('click',open);g.addEventListener('keydown',event=>{if(event instanceof KeyboardEvent&&(event.key==='Enter'||event.key===' ')){event.preventDefault();open();}});chart.append(g);
    }
    text(right,30,`${rated} rated`,'chart-label','var(--muted)','end');wrap.append(chart);
    const legend=el('div','legend');for(const stage of stages){const toggle=button('',()=>{if(this.hiddenStages.has(stage.id))this.hiddenStages.delete(stage.id);else this.hiddenStages.add(stage.id);this.plotPair='';this.render();},this.hiddenStages.has(stage.id)?'legend-toggle muted':'legend-toggle');toggle.setAttribute('aria-label',`Show ${stage.label}`);toggle.setAttribute('aria-pressed',String(!this.hiddenStages.has(stage.id)));const dot=stageMarker(color(stage.id));toggle.append(dot,el('span','',stage.label),el('span','small',String(records.filter(record=>record.status===stage.id&&record.impact!==null&&record.reachability!==null).length)));legend.append(toggle);}wrap.append(legend);
    const chosen=groups.get(this.plotPair);if(chosen&&chosen.length>1){const list=el('div','plot-selection');chosen.forEach(record=>list.append(this.findingRow(record)));wrap.append(list);}
    const unrated=records.filter(record=>record.impact===null||record.reachability===null);if(unrated.length){const section=el('details','unrated');section.append(el('summary','',`Unrated · ${unrated.length}`),el('p','small muted','Missing one or both scores'));unrated.forEach(record=>section.append(this.findingRow(record)));wrap.append(section);}
    if(this.findings().some(record=>record.status==='rejected'))wrap.append(this.rejected());wrap.append(this.footer(`${records.length} findings`));return wrap;
  }
}
