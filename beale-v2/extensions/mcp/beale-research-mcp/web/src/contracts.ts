export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
export type ObjectValue = { [key: string]: Json };
export interface Api { call(name: string, args: ObjectValue): Promise<unknown> }
export interface Workspace { id: string; name: string; mode: string; mapLabel: string }
export interface Surface {
  id: string; name: string; type: string; description: string; locator: string;
  scope: string; revision: number;
  links: { target: string; label: string; type: string }[];
}
export interface Finding {
  id: string; title: string; summary: string; status: string; revision: number;
  impact: number | null; reachability: number | null; evidence: number; verified: boolean;
  surfaceCount: number; updated: number; applicability: string;
}
export interface WorkspaceForm {
  workspaceId: string; name: string; mode: string; directory: string; logo: number[];
  guidance: string; rules: string[]; foundationRevision: number; rulesRevision: number;
}
export function workspaceForm(value: ObjectValue): WorkspaceForm {
  return {workspaceId:str(value.workspace_id),name:str(value.name),mode:str(value.mode),directory:str(value.directory),
    logo:array(value.logo_rgba).map(byte=>num(byte)),guidance:str(value.guidance),rules:array(value.rules).map(value=>str(value)),
    foundationRevision:num(value.foundation_revision),rulesRevision:num(value.rules_revision)};
}
export function object(value: unknown): ObjectValue {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('Invalid research response.');
  return value as ObjectValue;
}
export function array(value: unknown): Json[] { return Array.isArray(value) ? value as Json[] : []; }
export function str(value: unknown, fallback = ''): string { return typeof value === 'string' ? value : fallback; }
export function num(value: unknown, fallback = 0): number { return typeof value === 'number' && Number.isFinite(value) ? value : fallback; }
export function result(value: unknown): ObjectValue {
  const rpc = object(value);
  const content = array(rpc.content);
  const text = content.map(item => str(object(item).text)).join('\n');
  if (rpc.isError) throw new Error(text || 'Research request failed.');
  if (rpc.structuredContent) return object(rpc.structuredContent);
  return object(JSON.parse(text));
}
export function workspace(value: Json): Workspace {
  const v = object(value);
  if (!str(v.id) || !str(v.name)) throw new Error('Invalid workspace catalog.');
  return { id: str(v.id), name: str(v.name), mode: str(v.mode), mapLabel: str(v.map_label, 'Research Map') };
}
export function surface(value: Json): Surface {
  const v = object(value), d = object(v.definition ?? {}), locator = object(d.locator ?? {});
  return { id: str(v.id), name: str(d.name) || str(locator.value) || str(v.id), type: str(d.type_id), description: str(d.description),
    locator: str(locator.value), scope: str(d.scope), revision: num(v.surface_revision),
    links: array(v.relationships).map(item => { const link = object(item); return {target:str(link.target_id), label:str(link.label), type:str(link.type_id)}; }) };
}
function score(value: unknown): number | null { return typeof value === 'number' && Number.isInteger(value) && value >= 0 && value <= 100 ? value : null; }
export function finding(value: Json): Finding {
  const v = object(value), assessment = v.assessment ? object(v.assessment) : null;
  return { id:str(v.id), title:str(v.title), summary:str(v.summary), revision:num(v.revision),
    status:str(v.status) || (assessment ? assessment.current === false ? 'stale' : str(assessment.outcome) : 'draft'),
    impact:score(v.impact_score), reachability:score(v.reachability_score), evidence:num(v.evidence_count, assessment ? array(assessment.evidence_refs).length : 0), verified:v.verified === true,
    surfaceCount:array(v.surface_ids ?? v.entity_ids).length,updated:num(v.updated_at_ms),applicability:str(v.applicability) };
}
export const stages = [
  {id:'candidate', label:'Candidate', color:'#a0a0a0'}, {id:'validated', label:'Validated', color:'#7aa9e6'},
  {id:'screened', label:'Screened', color:'#c6a976'}, {id:'reported', label:'Reported', color:'#77bf93'},
] as const;
export function rating(f: Finding): string {
  if (f.impact === null || f.reachability === null) return 'Unrated';
  const score = f.impact + f.reachability;
  return score > 175 ? 'Critical' : score > 140 ? 'High' : score > 100 ? 'Medium' : 'Low';
}
export function roots(records: Surface[]): Surface[] {
  const present = new Set(records.map(record => record.id));
  const children = new Set(records.flatMap(record => record.links.filter(link => link.type === 'contains' && link.target !== record.id && present.has(link.target)).map(link => link.target)));
  const found = records.filter(record => !children.has(record.id));
  return found.length ? found : records.slice(0, 1);
}
export function neighbors(records: Surface[], id: string): Surface[] {
  const selected = records.find(record => record.id === id);
  const ids = new Set(selected?.links.map(link => link.target));
  records.filter(record => record.links.some(link => link.target === id)).forEach(record => ids.add(record.id));
  return records.filter(record => record.id !== id && ids.has(record.id));
}
