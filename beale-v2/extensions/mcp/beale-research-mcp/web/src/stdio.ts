import { readFile } from 'node:fs/promises';
import { Backend, PluginServer, serveStdio } from './bridge.js';

try {
  const html = await readFile(new URL('../ui/workspace.html', import.meta.url), 'utf8');
  await serveStdio(new PluginServer(new Backend(), html));
} catch {
  process.stderr.write('Beale plugin could not start. Rebuild or reinstall the plugin package.\n');
  process.exitCode = 1;
}
