// ---------- Переходы, языки и выпуск ----------
const { Site } = MC, root = document.querySelector('.site'), store = new Map(), parts = {};
const here = () => root.dataset.k, tongue = () => root.dataset.l;
// Страница заранее скачивается при наведении, поэтому открывается сразу
const load = (href) => { const k = href.split('#')[0]; if (!store.has(k)) store.set(k, fetch(k).then((r) => (r.ok || /404/.test(k) ? r.text() : null)).then((t) => t && new DOMParser().parseFromString(t, 'text/html')).catch(() => null).then((d) => { if (!d) store.delete(k); return d; })); return store.get(k); };
const inside = (a) => a && a.origin === location.origin && a.pathname.startsWith('/mecode/') && !/\.\w+$/.test(a.pathname) && !a.target && !a.hasAttribute('download');

const raise = (saved) => { mount.saved = saved || null; const kids = [...root.children]; if (!parts.top) parts.top = start(kids[0]); parts.main = start(root.querySelector('main').firstElementChild); parts.foot = start(root.lastElementChild); mount.saved = null; };
const start = (el) => { const name = el.dataset.c; return mount(el, name, JSON.parse(el.dataset.o || '{}'), mount.saved && mount.saved[name]); };
// При смене языка то, что посетитель накрутил, остаётся как было
const KEEP = { Home: ['q'], Board: ['chat', 'note', 'site', 'view'], Modes: ['mode', 'who'], Why: ['on'], Agents: ['claude', 'gpt', 'key', 'own', 'lvl', 'x'], Panel: ['agent'], News: ['i'], Rack: ['keep', 'cur', 'msg', 'd', 'c', 'look', 'snap', 'open', 'net'], Download: ['step', 'look', 'base', 'ag', 'tools'] };
const pack = (c, out = {}) => { if (KEEP[c.$name]) out[c.$name] = Object.fromEntries(KEEP[c.$name].map((k) => [k, c.state[k]])); for (const k of c.$k) if (k.c) pack(k.c, out); return out; };
// Где читали: номер раздела и сдвиг внутри него
const place = () => { const l = [...root.querySelectorAll('main section, .next, .foot')], y = innerHeight * .3; let i = l.findIndex((s) => s.getBoundingClientRect().bottom > y); if (i < 0) i = l.length - 1; const b = l[i].getBoundingClientRect(); return { i, k: (y - b.top) / (b.height || 1) }; };
const back = (p) => { const l = [...root.querySelectorAll('main section, .next, .foot')], s = l[Math.min(p.i, l.length - 1)], b = s.getBoundingClientRect(); window.scrollTo(0, scrollY + b.top + b.height * p.k - innerHeight * .3); };

const swap = async (from, href, o = {}) => {
  const doc = await load(href), next = doc && doc.querySelector('.site'), code = (d) => (d.querySelector('script[src*="app.js"]') || {}).src;
  if (!next || code(doc) !== code(document)) { location.href = href; return; } // сайт обновился, пока его читали: открываем страницу целиком
  const copy = document.importNode(next, true), lang = copy.dataset.l !== tongue(), spot = lang && scrollY > 60 ? place() : null, saved = lang ? pack(parts.main) : null, kept = parts.top;
  const change = () => {
    unmount(parts.main); unmount(parts.foot); const kids = [...copy.children]; if (lang) { unmount(parts.top); parts.top = null; root.children[0].replaceWith(kids[0]); }
    root.querySelector('main').replaceWith(kids[1]); root.lastElementChild.replaceWith(kids[2]); for (const k of ['l', 'p', 'k']) root.dataset[k] = copy.dataset[k];
    document.documentElement.lang = copy.dataset.l; document.title = doc.title; for (const q of ['meta[name=description]', 'link[rel=canonical]', 'meta[name=theme-color]', 'link[hreflang=ru]', 'link[hreflang=en]', 'link[hreflang=x-default]', 'meta[name=robots]']) { const a = document.head.querySelector(q), b = doc.head.querySelector(q); if (a && b) a.replaceWith(document.importNode(b)); else if (a) a.remove(); else if (b) document.head.append(document.importNode(b)); }
    Site.lang = copy.dataset.l; if (!lang) { kept.props = { ...kept.props, page: copy.dataset.k }; kept.forceUpdate(); }
    raise(saved); if (o.y != null) window.scrollTo(0, o.y); else if (spot) back(spot); else window.scrollTo(0, 0);
  };
  if (!o.pop) { history.replaceState({ y: scrollY }, ''); history.pushState({ y: 0 }, '', href); }
  try { await Site.unfold(from ? { currentTarget: { getBoundingClientRect: () => from } } : null, change); } catch (e) { if (root.dataset.k !== copy.dataset.k || root.dataset.l !== copy.dataset.l) location.reload(); }
  if (!lang) root.querySelector('main').focus({ preventScroll: true });
};
let busy = false;
document.addEventListener('click', async (e) => {
  const a = e.target.closest && e.target.closest('a[href]'); if (!inside(a) || e.defaultPrevented || e.button || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
  if (a.pathname === location.pathname) { if (parts.top.state.open) parts.top.setState({ open: false }); if (!a.hash) { e.preventDefault(); window.scrollTo({ top: 0, behavior: MC.quiet.matches ? 'auto' : 'smooth' }); } return; }
  e.preventDefault(); if (busy) return; busy = true; const box = a.getBoundingClientRect();
  if (a.matches('.rocker')) { MC.play('rocker', { up: a.hreflang === 'en' }); MC.play('lang', { wait: .07 }); } else { const k = Object.keys(URLS).find((x) => MC.link(x, tongue()) === a.pathname); MC.play('in', { size: .45, gain: .8 }); MC.play('page', { page: k, wait: .04 }); }
  try { await swap(box, a.href); } finally { busy = false; }
});
for (const t of ['pointerover', 'touchstart', 'focusin']) document.addEventListener(t, (e) => { const a = e.target.closest && e.target.closest('a[href]'); if (inside(a) && a.pathname !== location.pathname) load(a.href); }, { passive: true });
history.scrollRestoration = 'manual'; addEventListener('pagehide', () => history.replaceState({ y: scrollY }, ''));
addEventListener('popstate', (e) => { if (location.hash && location.pathname === lastPath) return; lastPath = location.pathname; swap(null, location.href, { pop: true, y: (e.state && e.state.y) || 0 }); });
let lastPath = location.pathname; document.addEventListener('click', () => setTimeout(() => { lastPath = location.pathname; }, 0));
MC.swap = swap; // мастер на странице «Скачать» переключает язык тем же способом

// Неизвестный адрес внутри /en/ открывает английскую версию страницы 404
if (here() === 'lost' && tongue() === 'ru' && location.pathname.startsWith('/mecode/en/')) load('/mecode/en/404.html').then((d) => { if (d) { const q = document.importNode(d.querySelector('.site'), true); root.replaceChildren(...q.childNodes); for (const k of ['l', 'p', 'k']) root.dataset[k] = q.dataset[k]; document.documentElement.lang = Site.lang = root.dataset.l; document.title = d.title; } boot(); }); else boot();

function boot() {
  take(kept().r); raise(); if (history.state && history.state.y) window.scrollTo(0, history.state.y); else if (location.hash) { const t = document.getElementById(location.hash.slice(1)); if (t) t.scrollIntoView(); }
  if (Site.sound) MC.ears(); fresh();
}
// Свежий выпуск: раз в час спрашиваем GitHub и сами меняем версию, размер и контрольную сумму
function kept() { try { return JSON.parse(localStorage.getItem('mecode-release') || 'null') || {}; } catch (e) { return {}; } }
function take(r, tell) { if (!r || !r.v || !r.size || MC.newer(REL.v, r.v) || (r.v === Site.rel.v && r.sha === Site.rel.sha)) return; if (tell) Site.set({ rel: r }, false); else Site.rel = r; }
async function fresh() {
  const s = kept(), keep = (r) => { try { localStorage.setItem('mecode-release', JSON.stringify({ t: Date.now(), r })); } catch (e) {} }; if (Date.now() - s.t < 36e5) return; keep(s.r);
  try {
    const d = await fetch('https://api.github.com/repos/Durruz/mecode/releases/latest', { headers: { accept: 'application/vnd.github+json' } }).then((x) => (x.ok ? x.json() : null)), a = d && (d.assets || []).find((x) => /x64-setup\.exe$/.test(x.name)); if (!a) return;
    const r = { v: d.tag_name.replace(/^v/, ''), date: (d.published_at || '').slice(0, 10), size: a.size, sha: (a.digest || '').replace('sha256:', '') }; keep(r); take(r, true);
  } catch (e) {}
}
