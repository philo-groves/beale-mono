export function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = '', text = ''): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag); node.className = cls; node.textContent = text; return node;
}
export function svg(tag: string, attrs: Record<string, string | number> = {}): SVGElement {
  const node = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const [key,value] of Object.entries(attrs)) node.setAttribute(key,String(value));
  return node;
}
export type Glyph = 'findings' | 'surfaces' | 'guidance' | 'identity' | 'ledger' | 'plot' | 'list' | 'folder' | 'refresh' | 'filter' | 'plus' | 'edit' | 'trash' | 'evidence' | 'close';
const paths: Record<Glyph,string> = {
  findings:'M8 5H5v16h14V5h-3M8 3h8v4H8zM8 12h8M8 16h8',
  surfaces:'M12 3v5M5 14V8h14v6M3 15h4v5H3zM10 15h4v5h-4zM17 15h4v5h-4zM10 3h4v5h-4z',
  guidance:'M12 3 4 6v6c0 5 8 9 8 9s8-4 8-9V6zM8 12l3 3 5-6',
  identity:'M12 3 9 5 5 5 3 9 5 12 3 15 5 19 9 19 12 21 15 19 19 19 21 15 19 12 21 9 19 5 15 5zM15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0',
  ledger:'M8 6h13M8 12h13M8 18h13M3 6h1M3 12h1M3 18h1',
  plot:'M4 3v17h17M7 15l5-6 4 3 5-8',list:'M8 6h13M8 12h13M8 18h13M3 6h1M3 12h1M3 18h1',
  folder:'M3 7V4h6l3 3h9v13H3z',refresh:'M20 7v5h-5M20 12a8 8 0 1 0-2 6',filter:'M3 4h18l-7 8v7l-4 2v-9z',
  plus:'M12 5v14M5 12h14',edit:'m15 4 5 5M3 21l5-1L21 7l-5-5L3 15z',trash:'M3 6h18M9 6V3h6v3M6 6l1 15h10l1-15M10 10v7M14 10v7',
  evidence:'m8 15 8-8a3 3 0 0 1 4 4L9 22a5 5 0 0 1-7-7L14 3M5 18 17 6',close:'M5 5l14 14M19 5 5 19',
};
export function icon(glyph: Glyph): SVGElement {
  const node=svg('svg',{viewBox:'0 0 24 24',class:'icon','aria-hidden':'true',fill:'none',stroke:'currentColor','stroke-width':1.6,'stroke-linecap':'round','stroke-linejoin':'round'});
  node.append(svg('path',{d:paths[glyph]})); return node;
}
export function button(label: string, action: () => void, cls = '', glyph?: Glyph): HTMLButtonElement {
  const node=el('button',cls);node.type='button';node.onclick=action;
  if(glyph)node.append(icon(glyph));if(label)node.append(el('span','button-label',label));return node;
}
export function iconButton(label: string, action: () => void, glyph: Glyph): HTMLButtonElement {
  const node=button('',action,'icon-button',glyph);node.setAttribute('aria-label',label);node.title=label;return node;
}
export function stageMarker(color: string): SVGElement {
  const node=svg('svg',{viewBox:'0 0 24 24',width:12,height:12,class:'hex-dot','aria-hidden':'true',focusable:'false',fill:'currentColor'});
  node.style.color=color;
  // Same pointed hexagon geometry as Desktop's HEXAGON_FILLED icon.
  node.append(svg('path',{d:'M12 0 22.392 6v12L12 24 1.608 18V6Z'}));return node;
}
export function hex(x: number,y: number,r: number): string {
  return Array.from({length:6},(_,i)=>{const angle=(i*60-90)*Math.PI/180;return `${x+r*Math.cos(angle)},${y+r*Math.sin(angle)}`;}).join(' ');
}
