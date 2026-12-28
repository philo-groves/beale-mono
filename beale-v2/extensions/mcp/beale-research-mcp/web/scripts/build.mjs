import { build } from 'esbuild';
import { readFile, writeFile, mkdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { resolve, join } from 'node:path';
export const root = fileURLToPath(new URL('../', import.meta.url));

function html(js, css, title) {
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; connect-src 'none'; base-uri 'none'; form-action 'none'"><title>${title}</title><style>${css}</style></head><body><div id="app"><p id="connection" class="notice">Connecting to Beale…</p></div><script type="module">${js.replace(/<\/script/gi, '<\\/script')}</script></body></html>`;
}
export async function buildShared() {
  await mkdir(join(root,'dist/ui'),{recursive:true}); await mkdir(join(root,'dist/mcp'),{recursive:true});
  const css = await readFile(join(root,'src/styles.css'),'utf8');
  for (const [entry,filename,title] of [['main.ts','workspace.html','Beale'],['preview.ts','preview.html','Beale · Synthetic preview']]) {
    const result = await build({entryPoints:[join(root,'src',entry)],bundle:true,platform:'browser',format:'esm',target:'es2022',minify:true,legalComments:'inline',write:false});
    await writeFile(join(root,'dist/ui',filename),html(result.outputFiles[0].text,css,title));
  }
  await build({entryPoints:[join(root,'src/stdio.ts')],outfile:join(root,'dist/mcp/server.mjs'),bundle:true,platform:'node',format:'esm',target:'node22',legalComments:'inline'});
  const notices = await readFile(join(root,'node_modules/@modelcontextprotocol/ext-apps/LICENSE'),'utf8');
  await writeFile(join(root,'dist/THIRD_PARTY_NOTICES.txt'),`MCP Apps SDK (@modelcontextprotocol/ext-apps 1.7.5)\nhttps://github.com/modelcontextprotocol/ext-apps\n\n${notices}\n\nAdditional license notices are retained in the bundled browser script.\n`);
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await buildShared();
