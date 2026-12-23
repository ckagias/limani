// Serves a build as GitHub Pages would, under /limani/.
//   npm run serve -- <port>     OUT_DIR picks the build
import { createServer } from 'node:http';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { extname, join, normalize } from 'node:path';
import { pathToFileURL } from 'node:url';

const types = {
  '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript', '.json': 'application/json', '.svg': 'image/svg+xml',
  '.png': 'image/png', '.jpg': 'image/jpeg', '.webp': 'image/webp', '.woff2': 'font/woff2', '.wasm': 'application/wasm',
};

/** Port 0 takes any free one. Resolves to the server and the address of the landing page. */
export async function serve(out, port = 0) {
  if (!existsSync(join(out, 'index.html'))) throw new Error(`No build in ${out}: run npm run build first`);
  const server = createServer((req, res) => {
    let path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    if (!path.startsWith('/limani/')) return res.writeHead(302, { location: '/limani/' }).end();
    path = path.slice('/limani'.length);
    if (path.endsWith('/')) path += 'index.html';
    const file = join(out, normalize(path));
    if (!existsSync(file) || statSync(file).isDirectory()) return res.writeHead(404).end('Not found');
    res.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream' }).end(readFileSync(file));
  });
  await new Promise((ok, fail) => server.once('error', fail).listen(port, '127.0.0.1', ok));
  return { server, root: `http://127.0.0.1:${server.address().port}/limani/` };
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { root } = await serve(process.env.OUT_DIR || 'dist', Number(process.argv[2]) || 4321);
  console.log(root);
}
