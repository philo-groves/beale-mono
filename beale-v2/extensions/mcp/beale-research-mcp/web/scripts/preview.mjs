import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
const html = await readFile(new URL('../dist/ui/preview.html',import.meta.url));
const server = createServer((request,response) => {if (request.url !== '/' && request.url !== '/preview.html') {response.writeHead(404).end();return;}response.writeHead(200,{'content-type':'text/html; charset=utf-8'}).end(html);});
server.listen(Number(process.env.PORT ?? 43991),'127.0.0.1',() => process.stdout.write('Beale synthetic UI preview ready.\n'));
