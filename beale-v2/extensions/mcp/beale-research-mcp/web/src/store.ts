import { type Api, type ObjectValue, type Json, type Workspace, type Surface, type Finding, type WorkspaceForm, workspaceForm, array, object, result, workspace, surface, finding, str, num } from './contracts.js';

type RecordTab = 'surfaces' | 'findings';
export type Tab = RecordTab | 'guidance' | 'identity';
export class Explorer {
  workspaces: Workspace[] = [];
  selected: Workspace | null = null;
  workspaceLogo: number[] = [];
  private logos = new Map<string, number[]>();
  tab: Tab = 'surfaces';
  view: 'graph' | 'inventory' | 'ledger' | 'plot' = 'graph';
  tools = new Set<string>();
  surfaces: Surface[] = [];
  findings: Finding[] = [];
  detail: ObjectValue | null = null;
  detailId = '';
  history: Json[] = [];
  historyLoaded = false;
  historyMore = false;
  query = '';
  focusId = '';
  scope = 'not_out_of_scope';
  sort = 'recorded';
  guidanceView: 'rules' | 'agents' = 'rules';
  form: WorkspaceForm | null = null;
  draftName = '';
  draftGuidance = '';
  draftLogo: number[] = [];
  formSaving = false;
  message = '';
  loading = false;
  detailLoading = false;
  error = '';
  detailError = '';
  total = 0;
  more = false;
  private mapRevision = 0;
  private afterId = '';
  private offset = 0;
  private generation = 0;
  private detailGeneration = 0;
  private historyCursor = 0;
  constructor(private api: Api, private changed: () => void) {}
  async connect(): Promise<void> {
    this.error = '';
    try {
      this.workspaces = array(result(await this.api.call('beale_workspaces', {})).workspaces).map(workspace);
      if (this.selected && !this.workspaces.some(workspace => workspace.id === this.selected?.id)) await this.select('');
    }
    catch (error) { this.error = error instanceof Error ? error.message : 'Could not load workspaces.'; }
    this.changed();
  }
  async select(id: string): Promise<void> {
    const generation = ++this.generation;
    this.selected = this.workspaces.find(workspace => workspace.id === id) ?? null;
    this.workspaceLogo = this.logos.get(this.selected?.id ?? '') ?? [];
    if (this.tab === 'findings' && this.selected?.mode !== 'security') this.view = 'ledger';
    this.tools.clear(); this.resetRecords(); this.error = ''; this.loading = !!this.selected; this.changed();
    if (!this.selected) return;
    try {
      if (this.tab === 'guidance' || this.tab === 'identity') {
        const response = result(await this.api.call('beale_workspace_view', {workspace_id:this.selected.id}));
        if (generation === this.generation) this.applyForm(response);
        return;
      }
      void this.loadLogo(this.selected.id, generation);
      const response = result(await this.api.call('beale_tools', {workspace_id:this.selected.id}));
      if (generation !== this.generation) return;
      this.tools = new Set(array(response.tools).map(tool => str(object(tool).name)));
    } catch (error) {
      if (generation === this.generation) this.error = error instanceof Error ? error.message : 'Could not load workspace.';
    } finally { if (generation === this.generation) { this.loading = false; this.changed(); } }
    if (generation === this.generation && !this.error) await this.loadMore();
  }
  private async loadLogo(id: string, generation: number): Promise<void> {
    try {
      const form = workspaceForm(result(await this.api.call('beale_workspace_view', {workspace_id:id})));
      if (generation !== this.generation || form.workspaceId !== this.selected?.id) return;
      this.workspaceLogo = form.logo; this.logos.set(id, form.logo); this.changed();
    } catch { /* Optional identity decoration must not block research views. */ }
  }
  private resetRecords(): void {
    this.surfaces = []; this.findings = []; this.total = 0; this.more = false;
    this.afterId = ''; this.offset = 0; this.mapRevision = 0; this.query = ''; this.focusId = '';
    this.form = null; this.draftName = ''; this.draftGuidance = ''; this.draftLogo = []; this.message = ''; this.formSaving = false;
    this.closeDetail();
  }
  private tool(kind: RecordTab, operation: 'query' | 'get' | 'history'): string {
    const security = this.selected?.mode === 'security';
    return kind === 'surfaces' ? `${security ? 'surface' : 'research_map'}_${operation}`
      : `${security ? 'findings' : 'research_findings'}_${operation === 'get' ? 'read' : operation}`;
  }
  available(kind = this.tab): boolean { return kind === 'identity' || kind === 'guidance' || this.tools.has(this.tool(kind, 'query')); }
  async switchTab(tab: Tab): Promise<void> {
    if (tab === this.tab) return;
    this.tab = tab; this.view = tab === 'surfaces' ? 'graph' : 'ledger';
    if (this.selected) await this.select(this.selected.id); else this.changed();
  }
  async read(tool: string, args: ObjectValue, workspaceId = this.selected?.id): Promise<ObjectValue> {
    if (!workspaceId) throw new Error('Select a workspace first.');
    return result(await this.api.call('beale_read', {workspace_id:workspaceId, tool, arguments:args}));
  }
  async loadMore(): Promise<void> {
    if (this.loading || !this.selected || !this.available() || (this.tab !== 'surfaces' && this.tab !== 'findings')) return;
    const generation = this.generation, tab = this.tab, id = this.selected.id;
    this.loading = true; this.error = ''; this.changed();
    try {
      const args: ObjectValue = tab === 'surfaces' ? {limit:50, include_relationships:true} : {offset:this.offset};
      if (tab === 'surfaces' && this.afterId) { args.after_id = this.afterId; args.map_revision = this.mapRevision; }
      if (tab === 'findings' && this.selected.mode === 'security') args.limit = 50;
      const response = await this.read(this.tool(tab, 'query'), args, id);
      if (generation !== this.generation || tab !== this.tab) return;
      if (tab === 'surfaces') {
        const rows = array(response.surfaces).map(surface);
        this.surfaces = [...new Map([...this.surfaces, ...rows].map(row => [row.id, row])).values()];
        this.mapRevision = num(response.map_revision); this.afterId = str(response.next_after_id);
        this.more = !!this.afterId; this.total = num(response.total_active);
      } else {
        const rows = array(response.records).map(finding);
        this.findings = [...new Map([...this.findings, ...rows].map(row => [row.id, row])).values()];
        const next = response.next_offset;
        this.more = typeof next === 'number'; this.offset = num(next);
        this.total = num(response.total, this.findings.length);
      }
    } catch (error) {
      if (generation === this.generation) this.error = error instanceof Error ? error.message : 'Could not load records.';
    } finally { if (generation === this.generation) { this.loading = false; this.changed(); } }
  }
  async open(id: string): Promise<void> {
    if (!this.selected || (this.tab !== 'surfaces' && this.tab !== 'findings')) return;
    const generation = this.generation, detail = ++this.detailGeneration, workspace = this.selected.id;
    this.detailId = id; this.detail = null; this.history = []; this.historyLoaded = false; this.historyMore = false; this.historyCursor = 0; this.detailError = ''; this.detailLoading = true; this.changed();
    try {
      const response = await this.read(this.tool(this.tab, 'get'), {id}, workspace);
      if (generation === this.generation && detail === this.detailGeneration) this.detail = response;
    } catch (error) {
      if (generation === this.generation && detail === this.detailGeneration) this.detailError = error instanceof Error ? error.message : 'Could not load record.';
    } finally { if (generation === this.generation && detail === this.detailGeneration) { this.detailLoading = false; this.changed(); } }
  }
  async loadHistory(): Promise<void> {
    if (!this.detailId || this.detailLoading || (this.historyLoaded && !this.historyMore) || (this.tab !== 'surfaces' && this.tab !== 'findings')) return;
    const generation = this.generation, detail = this.detailGeneration;
    this.detailLoading = true; this.detailError = ''; this.changed();
    try {
      const args: ObjectValue = this.tab === 'surfaces' ? {id:this.detailId, limit:25, after_revision:this.historyCursor} : {id:this.detailId, offset:this.historyCursor};
      const response = await this.read(this.tool(this.tab, 'history'), args);
      if (generation !== this.generation || detail !== this.detailGeneration) return;
      const record = response.record && object(response.record);
      const rows = array(response.lineage ?? response.revisions ?? (record && record.history));
      this.history = [...new Map([...this.history,...rows].map(row => [num(object(row).number),row])).values()];
      const next = response.next_after_revision ?? response.next_offset ?? response.next_history_offset;
      this.historyLoaded = true;
      this.historyMore = typeof next === 'number' && next > this.historyCursor;
      this.historyCursor = num(next);
    } catch (error) { if (generation === this.generation && detail === this.detailGeneration) this.detailError = error instanceof Error ? error.message : 'Could not load history.'; }
    finally { if (generation === this.generation && detail === this.detailGeneration) { this.detailLoading = false; this.changed(); } }
  }
  closeDetail(): void { ++this.detailGeneration; this.detailId = ''; this.detail = null; this.history = []; this.historyLoaded = false; this.historyMore = false; this.historyCursor = 0; this.detailLoading = false; this.detailError = ''; }
  private applyForm(value: ObjectValue): void {
    const form = workspaceForm(value);
    if (form.workspaceId !== this.selected?.id) throw new Error('Workspace form does not match the selected workspace.');
    this.form = form;
    this.workspaceLogo = form.logo; this.logos.set(form.workspaceId, form.logo);
    this.draftName = this.form.name; this.draftGuidance = this.form.guidance; this.draftLogo = [...this.form.logo];
    if (this.selected?.id === this.form.workspaceId) {
      this.selected.name = this.form.name;
      this.workspaces = this.workspaces.map(workspace=>workspace.id === this.form?.workspaceId ? {...workspace,name:this.form.name} : workspace);
    }
  }
  dirty(): boolean {
    return !!this.form && (this.tab === 'identity' ? this.draftName.trim() !== this.form.name || JSON.stringify(this.draftLogo) !== JSON.stringify(this.form.logo)
      : this.tab === 'guidance' && this.draftGuidance.trimEnd() !== this.form.guidance.trimEnd());
  }
  async saveForm(section: 'identity' | 'guidance' | 'rules', rules?: string[]): Promise<void> {
    if (!this.form || !this.selected || this.formSaving) return;
    const generation = this.generation, id = this.selected.id;
    const values: ObjectValue = section === 'identity' ? {name:this.draftName,logo_rgba:this.draftLogo} : section === 'guidance' ? {guidance:this.draftGuidance} : {rules:rules ?? this.form.rules};
    this.formSaving = true; this.message = ''; this.error = ''; this.changed();
    try {
      const response = result(await this.api.call('beale_workspace_edit', {workspace_id:id,section,expected_revision:section === 'rules' ? this.form.rulesRevision : this.form.foundationRevision,...values}));
      if (generation === this.generation) { this.applyForm(response); this.message = section === 'identity' ? 'Identity saved.' : section === 'guidance' ? 'Guidance saved.' : 'Rules saved.'; }
    } catch (error) { if (generation === this.generation) this.error = error instanceof Error ? error.message : 'Could not save workspace.'; }
    finally { if (generation === this.generation) { this.formSaving = false; this.changed(); } }
  }
  async removeWorkspace(name: string): Promise<void> {
    if (!this.form || !this.selected || this.formSaving || name !== this.form.name) return;
    const generation = this.generation, id = this.selected.id;
    this.formSaving = true; this.error = ''; this.changed();
    try {
      result(await this.api.call('beale_workspace_remove', {workspace_id:id,name}));
      if (generation === this.generation) { this.logos.delete(id); await this.select(''); await this.connect(); }
    } catch (error) { if (generation === this.generation) this.error = error instanceof Error ? error.message : 'Could not remove workspace.'; }
    finally { if (generation === this.generation) { this.formSaving = false; this.changed(); } }
  }
  refresh(): Promise<void> { return this.select(this.selected?.id ?? ''); }
  dispose(): void { ++this.generation; ++this.detailGeneration; }
}
