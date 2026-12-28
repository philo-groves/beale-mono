import { readFile, writeFile, mkdir, cp, copyFile, rm, readdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';
import { buildShared, root as shared } from '../../../extensions/mcp/beale-research-mcp/web/scripts/build.mjs';
import { buildVersion } from './identity.mjs';
const root = fileURLToPath(new URL('../',import.meta.url));
await buildShared();
const marketplace = join(root,'dist'), plugin = join(marketplace,'plugin');
await mkdir(join(plugin,'assets'),{recursive:true});
for (const file of ['plugin.json','mcp.json']) await copyFile(join(root,file),join(plugin,file));
for (const directory of ['skills']) await cp(join(root,directory),join(plugin,directory),{recursive:true});
for (const directory of ['mcp','ui']) await mkdir(join(plugin,directory),{recursive:true});
await copyFile(join(shared,'dist/mcp/server.mjs'),join(plugin,'mcp/server.mjs'));
await copyFile(join(shared,'dist/ui/workspace.html'),join(plugin,'ui/workspace.html'));
await copyFile(join(shared,'dist/THIRD_PARTY_NOTICES.txt'),join(plugin,'THIRD_PARTY_NOTICES.txt'));
await copyFile(join(root,'../../apps/beale-desktop-app/assets/app-icon.png'),join(plugin,'assets/icon.png'));
await mkdir(join(marketplace,'.agents/plugins'),{recursive:true});
await writeFile(join(marketplace,'.agents/plugins/marketplace.json'),JSON.stringify({name:'beale-v2',interface:{displayName:'Beale V2'},plugins:[{name:'beale-for-codex',source:{source:'local',path:'./plugin'},policy:{installation:'AVAILABLE',authentication:'ON_USE'},category:'Developer Tools'}]},null,2)+'\n');
// Remove the previous generated catalog location; Codex discovers the nested path.
await rm(join(marketplace,'marketplace.json'),{force:true});
const manifest = JSON.parse(await readFile(join(plugin,'plugin.json'),'utf8'));
if (manifest.name !== 'beale-for-codex') throw new Error('Unexpected plugin identity.');
async function packageFiles(directory, prefix = '') {
  const files = [];
  for (const entry of await readdir(directory,{withFileTypes:true})) {
    const relative = prefix + entry.name;
    if (entry.isDirectory()) files.push(...await packageFiles(join(directory,entry.name),relative+'/'));
    else if (entry.isFile()) files.push([relative,await readFile(join(directory,entry.name))]);
    else throw new Error('Unexpected non-file plugin build artifact.');
  }
  return files;
}
manifest.version = buildVersion(manifest.version,await packageFiles(plugin));
await writeFile(join(plugin,'plugin.json'),JSON.stringify(manifest,null,2)+'\n');
process.stdout.write(`Built Beale for Codex ${manifest.version} in dist/plugin.\n`);
