import { build } from 'esbuild';
import { join } from 'node:path';
import { spawn } from 'node:child_process';
import { root, buildShared } from './build.mjs';
await buildShared();
await build({entryPoints:[join(root,'tests/workspace.browser.ts')],outfile:join(root,'.build/browser.mjs'),bundle:true,platform:'node',format:'esm',target:'node22',packages:'external'});
const child = spawn(process.execPath,[join(root,'.build/browser.mjs')],{stdio:'inherit',cwd:root});
child.on('exit',code => {process.exitCode = code ?? 1;});
