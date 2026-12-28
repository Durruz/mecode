// Проверяет собранный сайт: node _src/tools/check.mjs. Ссылки, картинки, языковые пары, описания, данные для поиска
import fs from 'node:fs'; import path from 'node:path'; import { fileURLToPath } from 'node:url';
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..'), HOST = 'https://durruz.github.io', bad = [], out = new Set(), titles = new Map(), files = [];
const walk = (d) => { for (const f of fs.readdirSync(d, { withFileTypes: true })) if (!/^[._]/.test(f.name)) f.isDirectory() ? walk(path.join(d, f.name)) : f.name.endsWith('.html') && !f.name.startsWith('google') && files.push(path.join(d, f.name)); }; walk(ROOT);
const there = (u) => { const f = path.join(ROOT, decodeURIComponent(u.split(/[?#]/)[0]).replace(/^\/mecode\//, '')); return fs.existsSync(f) && (fs.statSync(f).isDirectory() ? fs.existsSync(path.join(f, 'index.html')) : true); };
const all = new Map(files.map((f) => ['/mecode/' + path.relative(ROOT, f).replace(/\\/g, '/').replace(/index\.html$/, ''), fs.readFileSync(f, 'utf8')]));
for (const [u, t] of all) {
  const say = (x) => bad.push(`${u}: ${x}`), one = (re) => (re.exec(t) || [])[1], lost = /404/.test(u), lang = u.startsWith('/mecode/en/') ? 'en' : 'ru';
  for (const m of t.matchAll(/(?:href|src)="([^"]+)"/g)) { const h = m[1].replace(/&amp;/g, '&'); if (h.startsWith('/mecode/')) { if (!there(h)) say('нет файла ' + h); } else if (/^https?:/.test(h)) { if (!h.startsWith(HOST)) out.add(h); } else if (!/^[#{]/.test(h)) say('странная ссылка ' + h); }
  const title = one(/<title>([^<]+)/), d = one(/name="description" content="([^"]+)/); if (titles.has(title)) say('заголовок повторяется: ' + title); titles.set(title, u); if (title.length > 72) say(`длинный заголовок, ${title.length}`); if (d.length > 185 || d.length < 40 && !lost) say(`описание ${d.length} знаков`);
  if (one(/<html lang="(\w+)/) !== lang) say('язык страницы'); if ((t.match(/<h1/g) || []).length !== 1) say('h1 не один'); if (/\{\{|undefined|NaN|\[\[|\]\]/.test(t.replace(/ data-b="[^"]*"/g, '').replace(/<script[\s\S]*?<\/script>/g, ''))) say('остались метки сборки');
  try { JSON.parse(one(/ld\+json">([\s\S]*?)<\/script>/)); } catch (e) { say('данные для поиска не читаются'); }
  if (!there((one(/og:image" content="([^"]+)/) || '').replace(HOST, ''))) say('нет картинки для ссылок');
  if (!lost) { if (one(/rel="canonical" href="([^"]+)/) !== HOST + u) say('canonical'); for (const l of ['ru', 'en']) { const h = one(new RegExp(`hreflang="${l}" href="([^"]+)`)), pair = h && all.get(h.replace(HOST, '')); if (!pair || !pair.includes(`hreflang="${lang}" href="${HOST + u}"`)) say('нет пары для языка ' + l); } }
}
const map = [...fs.readFileSync(path.join(ROOT, 'sitemap.xml'), 'utf8').matchAll(/<loc>([^<]+)/g)].map((m) => m[1].replace(HOST, '')); for (const u of all.keys()) if (!/404/.test(u) && !map.includes(u)) bad.push('нет в карте сайта: ' + u); for (const u of map) if (!all.has(u)) bad.push('лишнее в карте сайта: ' + u);
if (process.argv[2] === 'net') await Promise.all([...out].map(async (u) => { if (/fonts\.|issues\/new/.test(u)) return; try { const r = await fetch(u, { method: 'HEAD', redirect: 'follow', signal: AbortSignal.timeout(20000) }); if (r.status >= 400 && r.status !== 403 && r.status !== 405) bad.push(`внешняя ссылка ${r.status}: ${u}`); } catch (e) { bad.push(`внешняя ссылка не отвечает: ${u}`); } }));
console.log(bad.join('\n') || 'всё в порядке'); console.log(`страниц ${all.size}, внешних ссылок ${out.size}`); process.exitCode = bad.length ? 1 : 0;
