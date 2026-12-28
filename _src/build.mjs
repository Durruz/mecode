// Собирает сайт: node _src/build.mjs
// Страницы лежат в _src/pages: разметка Имя.html и логика Имя.js. [[русский||english]] — два языка одного места.
// На выходе готовые HTML для каждого языка, app/app.js, app/app.css и app/sound.js.
// node _src/build.mjs fresh — сначала узнать последний выпуск на GitHub и записать его в release.json
import fs from 'node:fs'; import path from 'node:path'; import vm from 'node:vm'; import { createHash } from 'node:crypto'; import { fileURLToPath } from 'node:url';
const SRC = path.dirname(fileURLToPath(import.meta.url)), OUT = path.dirname(SRC), BASE = '/mecode/', HOST = 'https://durruz.github.io';
const rd = (f) => fs.readFileSync(path.join(SRC, f), 'utf8').replace(/\r\n/g, '\n'), wr = (f, t) => { const p = path.join(OUT, f); fs.mkdirSync(path.dirname(p), { recursive: true }); fs.writeFileSync(p, t); };
if (process.argv[2] === 'fresh') {
  const d = await (await fetch('https://api.github.com/repos/Durruz/mecode/releases/latest')).json(), a = (d.assets || []).find((x) => /x64-setup\.exe$/.test(x.name)); if (!a) throw new Error('GitHub не отдал выпуск: ' + (d.message || 'нет установщика'));
  fs.writeFileSync(path.join(SRC, 'release.json'), JSON.stringify({ v: d.tag_name.replace(/^v/, ''), date: d.published_at.slice(0, 10), size: a.size, sha: a.digest.replace('sha256:', '') }, null, 2) + '\n');
}
const { PAGES, LINKS } = await import('./pages.mjs'), REL = JSON.parse(rd('release.json')), esc = (s) => String(s).replace(/&(?!#?\w+;)/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;'), quo = (s) => esc(s).replace(/"/g, '&quot;');
const url = (page, lang) => BASE + (lang === 'en' ? 'en/' : '') + (PAGES[page].path ? PAGES[page].path + '/' : '');

// ---------- Разбор разметки ----------
const FIXED = /^(solo|main|part|full|finale|band)$/; // эти условия решаются при сборке и на странице не меняются
const VOID = new Set(['img', 'br', 'input', 'hr']), BLOCK = /^(div|p|ul|ol|li|table|h[1-6]|section|pre|figure|details|article|dc-import)$/; // такое браузер вынес бы из абзаца
const parse = (src) => {
  const root = { kids: [] }, st = [root], re = /<!--[\s\S]*?-->|<\/([\w-]+)\s*>|<([a-zA-Z][\w-]*)((?:\s+[\w:@.-]+(?:="[^"]*")?)*)\s*>|[^<]+/g; let m;
  while ((m = re.exec(src))) {
    const top = st[st.length - 1]; if (m[0].startsWith('<!--')) continue;
    if (m[1]) { if (top.tag !== m[1]) throw new Error(`закрыт ${m[1]}, а открыт ${top.tag}`); st.pop(); continue; }
    if (m[2]) { const open = st.map((x) => x.tag), inP = open.lastIndexOf('p'); if (inP > -1 && BLOCK.test(m[2])) throw new Error(`${m[2]} внутри p: ${src.slice(m.index - 80, m.index + 60)}`); if (/^(a|button)$/.test(m[2]) && open.some((x) => x === 'a' || x === 'button')) throw new Error(`${m[2]} внутри ссылки или кнопки: ${src.slice(m.index - 80, m.index + 60)}`);
      const el = { tag: m[2], at: {}, kids: [] }; for (const a of m[3].matchAll(/([\w:@.-]+)(?:="([^"]*)")?/g)) el.at[a[1]] = a[2] ?? ''; top.kids.push(el); if (!VOID.has(m[2])) st.push(el); continue; }
    m[0].split(/(\{\{\s*[\w.$]+\s*\}\})/).forEach((t) => { if (t) top.kids.push(t.startsWith('{{') ? { hole: t.slice(2, -2).trim() } : { text: t }); });
  }
  if (st.length > 1) throw new Error('не закрыт ' + st[st.length - 1].tag); return root.kids;
};
const cache = {};
const source = (name, lang) => cache[name + lang] ??= parse(rd(`pages/${name}.html`).replace(/^<!--[\s\S]*?-->\s*/, '').replace(/\[\[([\s\S]*?)\|\|([\s\S]*?)\]\]/g, (_, a, b) => (lang === 'en' ? b : a)).replace(/@@([\w-]+)@@/g, (_, k) => `${BASE}img/${k}.webp`)).filter((n) => n.tag || (n.text && n.text.trim()));

// ---------- Логика страниц в песочнице без браузера ----------
const logic = Object.keys(PAGES).map((k) => PAGES[k].view).concat(['Top', 'Foot', 'Playground', 'Rack', 'Panel']).filter((v, i, a) => a.indexOf(v) === i);
const code = (name) => `LOGIC.${name} = (() => {\n${rd(`pages/${name}.js`)}\nreturn Component;\n})();\n`;
const common = `const REL = ${JSON.stringify(REL)}, URLS = ${JSON.stringify(Object.fromEntries(Object.entries(PAGES).map(([k, p]) => [k, p.path])))};\n`;
const world = (lang) => {
  const none = () => {}, doc = { documentElement: { lang, dataset: {}, style: {} }, addEventListener: none, querySelectorAll: () => [], querySelector: () => null, createElement: () => ({}) };
  const box = vm.createContext({ console, document: doc, matchMedia: () => ({ matches: false, addEventListener: none }), localStorage: { getItem: () => null, setItem: none }, addEventListener: none, queueMicrotask: none, innerWidth: 1440, performance, setTimeout: none, URL, location: { pathname: BASE, origin: HOST } }); box.window = box; box.globalThis = box;
  vm.runInContext(common + rd('run.js') + rd('site.js') + logic.map(code).join('') + '\nthis.LOGIC = LOGIC;', box); return box;
};

// ---------- Готовый HTML с метками для run.js ----------
const HOLE = /\{\{\s*([\w.$]+)\s*\}\}/, look = (p, sc) => { if (p === 'true') return true; if (p === 'false') return false; let o = sc.loc && p.split('.')[0] in sc.loc ? sc.loc : sc.v; for (const k of p.split('.')) { if (o == null) return undefined; o = o[k]; } return o; };
const fill = (s, sc) => { const one = /^\{\{\s*([\w.$]+)\s*\}\}$/.exec(s); return one ? look(one[1], sc) : s.replace(/\{\{\s*([\w.$]+)\s*\}\}/g, (_, p) => look(p, sc) ?? ''); };
const render = (nodes, sc) => nodes.map((n) => {
  if (n.text != null) return sc.pre ? n.text : n.text.replace(/\s*\n\s*/g, '\n');
  if (n.hole) { const v = look(n.hole, sc); return `<!--t ${n.hole}-->${v == null || typeof v === 'boolean' ? '' : esc(v)}<!--/t-->`; }
  const { tag, at } = n;
  if (tag === 'sc-if') { const p = HOLE.exec(at.value)[1]; const on = !!look(p, sc), body = render(n.kids, sc); if (FIXED.test(p) || (sc.name === 'Foot' && p.startsWith('n.'))) return on ? body : ''; return on ? `<!--if ${p}-->${body}<!--/if-->` : `<template data-if="${p}">${body}</template>`; }
  if (tag === 'sc-for') { const p = HOLE.exec(at.list)[1], as = at.as, list = look(p, sc) || []; return `<template data-for="${as} ${p}">${render(n.kids, { ...sc, loc: { ...sc.loc, [as]: {} } })}</template>${list.map((x) => render(n.kids, { ...sc, loc: { ...sc.loc, [as]: x } }).replace(/ data-[ber]="[^"]*"/g, '')).join('')}<!--/for-->`; }
  if (tag === 'dc-import') { const props = {}; for (const [k, v] of Object.entries(at)) if (!/^(name|hint-size)$/.test(k)) props[k] = fill(v, sc); return part(at.name, props, sc.lang); }
  if (at.lang && at.lang !== sc.lang) return '';
  return tagHtml(n, sc);
}).join('');
const tagHtml = (n, sc, extra = '') => {
  const b = {}, e = []; let r = '', s = '';
  for (let [k, v] of Object.entries(n.at)) {
    if (/^on[A-Z]/.test(k)) { const p = HOLE.exec(v)[1]; if (/^to\.|^nextGo$/.test(p)) continue; e.push(k.slice(2).toLowerCase() + ':' + p); continue; } // переходы ведёт общий обработчик ссылок
    if (k === 'ref') { r = HOLE.exec(v)[1]; continue; }
    if (k === 'lang' || (k === 'data-p' && extra)) continue; if (/^\{\{\s*(shell|l|box)\s*\}\}$/.test(v) && /^(class|data-l|style)$/.test(k)) continue;
    if (k === 'href') { const m = /^(\w+)\.dc\.html$/.exec(v); if (m) v = url(LINKS[m[1]], sc.lang); }
    if (HOLE.test(v)) { b[k] = v; const x = fill(v, sc), free = /^(aria|data)-/.test(k); if (x == null || (x === false && !free)) continue; v = x === true && !free ? '' : String(x); }
    s += v === '' && !/^(alt|value|class|data-|aria-)/.test(k) ? ` ${k}` : ` ${k}="${quo(v)}"`;
  }
  if (Object.keys(b).length) s += ` data-b="${quo(JSON.stringify(b))}"`; if (e.length) s += ` data-e="${e.join(' ')}"`; if (r) s += ` data-r="${r}"`;
  return `<${n.tag}${s}${extra}>` + (VOID.has(n.tag) ? '' : render(n.kids, { ...sc, pre: sc.pre || n.tag === 'pre' }) + `</${n.tag}>`);
};
let box = null;
const part = (name, props, lang) => { const view = LOGICOF[name] || name, c = new box.LOGIC[view](props); return tagHtml(source(name, lang)[0], { v: c.renderVals(), lang, name }, ` data-c="${view}"${Object.keys(props).length ? ` data-o="${quo(JSON.stringify(props))}"` : ''}`); };
const LOGICOF = Object.fromEntries(Object.values(PAGES).filter((p) => p.src).map((p) => [p.src, p.view]));

// ---------- Сборка ----------
const app = `(() => {\n'use strict';\n${common}${rd('run.js')}${rd('site.js')}${logic.map(code).join('')}${rd('go.js')}})();\n`.replace(/^\s*\/\/.*\n/gm, ''), css = rd('site.css').replace(/\/\*[\s\S]*?\*\/\s*/g, ''), sound = rd('sound.js').replace(/^\s*\/\/.*\n/gm, ''), hash = (t) => createHash('sha256').update(t).digest('hex').slice(0, 8);
const V = { app: hash(app + sound), css: hash(css) }; new vm.Script(app); new vm.Script(sound);
wr('app/app.js', app.replace(/__SOUND__/g, `${BASE}app/sound.js?v=${V.app}`)); wr('app/app.css', css); wr('app/sound.js', sound);
const today = new Date().toISOString().slice(0, 10), map = [];
for (const lang of ['ru', 'en']) {
  box = world(lang);
  for (const [k, p] of Object.entries(PAGES)) {
    const t = p[lang], here = HOST + (k === 'lost' ? BASE + (lang === 'en' ? 'en/404.html' : '404.html') : url(k, lang)), other = (l) => HOST + url(k, l), img = `${HOST}${BASE}img/og-${lang}.jpg`, lost = k === 'lost';
    const ld = { '@context': 'https://schema.org', ...(k === 'home' ? { '@type': 'SoftwareApplication', name: 'Mecode', alternateName: 'MeCode', description: t.d, operatingSystem: 'Windows 10, Windows 11', applicationCategory: 'DeveloperApplication', softwareVersion: REL.v, downloadUrl: 'https://github.com/Durruz/mecode/releases/latest', offers: { '@type': 'Offer', price: '0', priceCurrency: lang === 'en' ? 'USD' : 'RUB' }, license: 'https://github.com/Durruz/mecode/blob/main/LICENSE' } : { '@type': 'WebPage', name: t.t, description: t.d, inLanguage: lang, about: { '@type': 'SoftwareApplication', name: 'Mecode', url: HOST + BASE, sameAs: 'https://github.com/Durruz/mecode' } }), url: here, author: { '@type': 'Person', name: 'Durruz', url: 'https://github.com/Durruz' }, ...(k === 'home' ? { sameAs: 'https://github.com/Durruz/mecode' } : {}) };
    const html = `<!doctype html>
<html lang="${lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${esc(t.t)}</title>
<meta name="description" content="${quo(t.d)}">
${lost ? '<meta name="robots" content="noindex">' : `<link rel="canonical" href="${here}">
<link rel="alternate" hreflang="ru" href="${other('ru')}">
<link rel="alternate" hreflang="en" href="${other('en')}">
<link rel="alternate" hreflang="x-default" href="${other('ru')}">`}
<link rel="icon" href="${BASE}mecode.ico">
<link rel="apple-touch-icon" href="${BASE}apple-touch-icon.png">
<meta name="theme-color" content="${p.color}">
<meta property="og:type" content="website">
<meta property="og:site_name" content="Mecode">
<meta property="og:locale" content="${lang === 'en' ? 'en_US' : 'ru_RU'}">
<meta property="og:title" content="${quo(t.t)}">
<meta property="og:description" content="${quo(t.d)}">
<meta property="og:url" content="${here}">
<meta property="og:image" content="${img}">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta name="twitter:card" content="summary_large_image">
${k === 'home' && lang === 'ru' ? '<meta name="google-site-verification" content="BSXI2BCbhEhupqZ1g-jPK4iSvvh0ZLiTibmZjQtclmM">\n' : ''}<script type="application/ld+json">${JSON.stringify(ld).replace(/</g, '\\u003c')}</script>
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link rel="stylesheet" media="print" href="https://fonts.googleapis.com/css2?family=SN+Pro:wght@400;500;600;700;800&amp;family=Cascadia+Mono:wght@400;600&amp;display=swap" onload="this.media='all'">
<noscript><link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=SN+Pro:wght@400;500;600;700;800&amp;family=Cascadia+Mono:wght@400;600&amp;display=swap"></noscript>
<link rel="stylesheet" href="${BASE}app/app.css?v=${V.css}">
<script src="${BASE}app/app.js?v=${V.app}" defer></script>
</head>
<body>
<a class="skip" href="#main">${lang === 'en' ? 'Skip to content' : 'К содержанию'}</a>
<div class="site" data-l="${lang}" data-p="${p.look || k}" data-k="${k}">
${part('Top', { inside: true, page: k }, lang)}
<main id="main" tabindex="-1">
${part(p.src || p.view, { inside: true, page: k }, lang)}
</main>
${part('Foot', { inside: true, page: k }, lang)}
</div>
</body>
</html>
`;
    wr(lost ? (lang === 'en' ? 'en/404.html' : '404.html') : `${lang === 'en' ? 'en/' : ''}${p.path ? p.path + '/' : ''}index.html`, html);
    if (!lost) map.push(`<url><loc>${here}</loc><lastmod>${today}</lastmod><xhtml:link rel="alternate" hreflang="ru" href="${other('ru')}"/><xhtml:link rel="alternate" hreflang="en" href="${other('en')}"/></url>`);
  }
}
wr('sitemap.xml', `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">\n${map.join('\n')}\n</urlset>\n`);
console.log(`страниц ${map.length + 2}, app.js ${(app.length / 1024).toFixed(0)} КБ, app.css ${(css.length / 1024).toFixed(0)} КБ`);
