//! Shared local MCP transport and MCP App packaging. No research storage lives here.
import { readFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { object, type ObjectValue, type Json, array, str } from './contracts.js';

export const UI_URI = 'ui://beale/workspace.html';
const UI_URI_PREFIX = 'ui://beale/workspace-';
export function uiResourceUri(html: string): string {
  return `${UI_URI_PREFIX}${createHash('sha256').update(html,'utf8').digest('hex').slice(0,16)}.html`;
}
export const UI_MIME = 'text/html;profile=mcp-app';
export const MAX_REQUEST = 1_048_576;
export const MAX_RESPONSE = 8_000_000;
const VERSION = '2025-11-25';

export function endpoint(address = '127.0.0.1:43831'): URL {
  const url = new URL(`http://${address}`);
  const host = url.hostname;
  if (!(host === '[::1]' || host === 'localhost' || /^127(?:\.\d{1,3}){3}$/.test(host)) || url.username || url.password || url.pathname !== '/' || url.search || url.hash || !url.port) throw new Error('Beale requires a loopback app-server address with a port.');
  url.pathname = '/mcp'; return url;
}
export class Backend {
  private initialized: Promise<void> | null = null;
  constructor(private env: NodeJS.ProcessEnv = process.env) {}
  private async post(message: ObjectValue): Promise<ObjectValue | null> {
    const home = this.env.BEALE_V2_HOME || join(homedir(), '.beale', 'v2');
    let token: string;
    try { token = (await readFile(join(home, 'app-server-control-token'), 'utf8')).trim(); }
    catch { throw new Error('Beale is not connected. Start the Beale app-server, then reconnect this plugin.'); }
    if (token.length < 12 || token.length > 4096 || /[\r\n]/.test(token)) throw new Error('The Beale control credential is invalid.');
    const response = await fetch(endpoint(this.env.BEALE_V2_APP_SERVER_ADDR), {
      method:'POST', headers:{authorization:`Bearer ${token}`,'content-type':'application/json',accept:'application/json, text/event-stream','mcp-protocol-version':VERSION},
      body:JSON.stringify(message), signal:AbortSignal.timeout(object(message.params ?? {}).name === 'beale_call' ? 1_230_000 : 30_000), redirect:'error',
    }).catch(() => { throw new Error('Could not reach the Beale app-server. Start it, then reconnect this plugin.'); });
    if (!response.ok) throw new Error('The Beale app-server rejected the connection. Check its address and host configuration.');
    if (response.status === 202) return null;
    const chunks: Uint8Array[] = []; let bytes = 0;
    if (!response.body) throw new Error('The Beale response was empty.');
    for await (const chunk of response.body) { bytes += chunk.byteLength; if (bytes > MAX_RESPONSE) { await response.body.cancel().catch(() => {}); throw new Error('The research response is too large. Query a smaller page.'); } chunks.push(chunk); }
    const parsed = object(JSON.parse(Buffer.concat(chunks).toString('utf8')));
    if (parsed.jsonrpc !== '2.0' || parsed.id !== message.id) throw new Error('Invalid Beale response.');
    return parsed;
  }
  async request(message: ObjectValue): Promise<ObjectValue> {
    if (!this.initialized) this.initialized = (async () => {
      const result = await this.post({jsonrpc:'2.0',id:'bridge-initialize',method:'initialize',params:{protocolVersion:VERSION,capabilities:{},clientInfo:{name:'beale-plugin-bridge',version:'0.1.0'}}});
      if (!result?.result) throw new Error('Beale MCP initialization failed.');
      await this.post({jsonrpc:'2.0',method:'notifications/initialized'});
    })().catch(error => { this.initialized = null; throw error; });
    await this.initialized;
    const response = await this.post(message);
    if (!response) throw new Error('The Beale response was empty.');
    return response;
  }
}

function uiTool(resourceUri: string): ObjectValue { return {
  name:'beale_workspace_ui',title:'Beale',description:'Explore Beale workspace surfaces and findings.',
  inputSchema:{type:'object',properties:{},additionalProperties:false},
  annotations:{readOnlyHint:true,openWorldHint:false},
  _meta:{ui:{resourceUri,visibility:['app']},'openai/ui':{entrypoints:[{type:'global'}]}},
}; }
export class PluginServer {
  readonly uiUri: string;
  constructor(private backend: Pick<Backend,'request'>, private html: string) {
    this.uiUri = uiResourceUri(html);
  }
  async handle(input: unknown): Promise<ObjectValue | null> {
    let message: ObjectValue;
    try { message = object(input); } catch { return error(null,-32600,'Invalid MCP request.'); }
    const id = message.id ?? null, method = str(message.method);
    if (message.jsonrpc !== '2.0' || !method || (id !== null && typeof id !== 'string' && (typeof id !== 'number' || !Number.isFinite(id)))) return error(null,-32600,'Invalid MCP request.');
    if (id === null) return null;
    let params: ObjectValue;
    try { params = object(message.params ?? {}); } catch { return error(id,-32602,'Invalid MCP parameters.'); }
    if (method === 'server/discover') return error(id,-32601,'Use MCP initialization.');
    if (method === 'initialize') return {jsonrpc:'2.0',id,result:{protocolVersion:params.protocolVersion === '2025-06-18' ? '2025-06-18' : VERSION,serverInfo:{name:'beale-research',version:'0.1.0'},capabilities:{tools:{listChanged:false},resources:{listChanged:false},extensions:{'io.modelcontextprotocol/ui':{mimeTypes:[UI_MIME]}}},instructions:'Use beale_workspaces to choose an explicit workspace ID, beale_tools to load its enabled schemas and guidance, then beale_read or beale_call. Never infer the workspace from a global sidebar selection or client working directory.'}};
    if (method === 'ping') return {jsonrpc:'2.0',id,result:{}};
    if (method === 'resources/read' && (params.uri === this.uiUri || params.uri === UI_URI)) return {jsonrpc:'2.0',id,result:{contents:[{uri:params.uri,mimeType:UI_MIME,text:this.html,_meta:{ui:{csp:{connectDomains:[],resourceDomains:[]}}}}]}};
    if (method === 'resources/read' && str(params.uri).startsWith(UI_URI_PREFIX)) return error(id,-32002,'This UI build is unavailable. Refresh the plugin catalog and reopen Beale.');
    if (method === 'tools/call' && params.name === 'beale_workspace_ui') {
      let args: ObjectValue;
      try { args = object(params.arguments ?? {}); } catch { return error(id,-32602,'Beale opens without arguments.'); }
      if (Object.keys(args).length) return error(id,-32602,'Beale opens without arguments.');
      return {jsonrpc:'2.0',id,result:{content:[],structuredContent:{ready:true}}};
    }
    try {
      const response = await this.backend.request(message);
      if (response.error) return response;
      const result = object(response.result ?? {});
      if (method === 'tools/list') result.tools = [...array(result.tools),uiTool(this.uiUri)];
      if (method === 'resources/list') result.resources = [...array(result.resources),{uri:this.uiUri,name:'Beale workspace',mimeType:UI_MIME}];
      return {...response,result};
    } catch {
      // Never echo filesystem, network, credential, or request diagnostics.
      return error(id,-32001,'Beale is unavailable. Start the app-server and reconnect the plugin. After an interrupted write, reread the record before retrying.');
    }
  }
}
export function error(id: Json, code: number, message: string): ObjectValue { return {jsonrpc:'2.0',id,error:{code,message}}; }

export async function serveStdio(server: PluginServer): Promise<void> {
  process.stdin.setEncoding('utf8'); let pending = '';
  const active = new Set<Promise<void>>();
  const output = async (value: ObjectValue | null) => { if (value) { const bytes = JSON.stringify(value); if (Buffer.byteLength(bytes) > MAX_RESPONSE) process.stdout.write(`${JSON.stringify(error(value.id ?? null,-32603,'Response exceeds the size limit.'))}\n`); else if (!process.stdout.write(`${bytes}\n`)) await new Promise<void>(resolve => process.stdout.once('drain',resolve)); } };
  for await (const chunk of process.stdin) {
    pending += String(chunk);
    if (Buffer.byteLength(pending) > MAX_REQUEST && !pending.includes('\n')) { await output(error(null,-32600,'Request exceeds the size limit.')); return; }
    let index: number;
    while ((index = pending.indexOf('\n')) !== -1) {
      const line = pending.slice(0,index); pending = pending.slice(index + 1);
      if (!line.trim()) continue;
      if (Buffer.byteLength(line) > MAX_REQUEST) { await output(error(null,-32600,'Request exceeds the size limit.')); continue; }
      let message: unknown;
      try { message = JSON.parse(line); } catch { await output(error(null,-32700,'Invalid JSON.')); continue; }
      // Bound concurrent requests while allowing sidebar reads during a verifier.
      if (active.size >= 8) await Promise.race(active);
      const task = (async () => {
        try { await output(await server.handle(message)); } catch { await output(error(null,-32602,'Invalid MCP request.')); }
      })();
      active.add(task); void task.finally(() => active.delete(task));
    }
  }
  await Promise.all(active);
}
