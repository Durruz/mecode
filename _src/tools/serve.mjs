// Показывает собранный сайт на этом компьютере так же, как GitHub Pages: node _src/tools/serve.mjs, затем http://127.0.0.1:8741/mecode/
import http from 'node:http'; import fs from 'node:fs'; import path from 'node:path'; import { fileURLToPath } from 'node:url';
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..'), PORT = +process.argv[2] || 8741, T = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8', '.webp': 'image/webp', '.png': 'image/png', '.jpg': 'image/jpeg', '.ico': 'image/x-icon', '.xml': 'application/xml', '.txt': 'text/plain; charset=utf-8' };
http.createServer((q, s) => {
  const u = decodeURIComponent(new URL(q.url, 'http://x').pathname), give = (code, f) => { s.writeHead(code, { 'content-type': T[path.extname(f)] || 'application/octet-stream', 'cache-control': 'no-store' }); fs.createReadStream(f).pipe(s); };
  if (!u.startsWith('/mecode/')) { s.writeHead(302, { location: '/mecode/' }); return s.end(); }
  let f = path.join(ROOT, u.slice(8)); const inside = f === ROOT || f.startsWith(ROOT + path.sep), hidden = /[\\/][_.]/.test(f.slice(ROOT.length));
  if (inside && !hidden && fs.existsSync(f) && fs.statSync(f).isDirectory()) { if (!u.endsWith('/')) { s.writeHead(301, { location: u + '/' }); return s.end(); } f = path.join(f, 'index.html'); }
  inside && !hidden && fs.existsSync(f) ? give(200, f) : give(404, path.join(ROOT, '404.html'));
}).listen(PORT, '127.0.0.1', () => console.log(`http://127.0.0.1:${PORT}/mecode/`));
