// Оживляет готовые страницы. HTML уже собран build.mjs, здесь к нему привязываются данные и действия.
// Разметка: data-b — живые атрибуты, data-e — события, data-r — ссылка на элемент, data-c и data-o — деталь со своей логикой и её настройки,
// <!--t имя-->текст<!--/t-->, <!--if имя-->…<!--/if--> или <template data-if>, <template data-for="s список">…<!--/for-->.
const LOGIC = {};
class DCLogic {
  constructor(props) { this.props = props || {}; this.state = {}; this.$q = []; }
  setState(p, cb) { this.$q.push([p, cb]); later(this); }
  forceUpdate() { this.$q.push([null]); later(this); }
}
const later = (c) => { if (c.$due || !c.$on) return; c.$due = true; queueMicrotask(() => { c.$due = false; if (c.$on) flush(c); }); };
const flush = (c) => {
  const q = c.$q, was = c.state; c.$q = []; for (const [p] of q) { const n = typeof p === 'function' ? p(c.state, c.props) : p; if (n) c.state = { ...c.state, ...n }; }
  c.$v = c.renderVals(); run(c.$b, c, null); for (const [, cb] of q) if (cb) cb.call(c); if (c.componentDidUpdate) c.componentDidUpdate(c.props, was);
};
const get = (path, c, loc) => { let o = loc && path[0] in loc ? loc : c.$v; for (const k of path) { if (o == null) return undefined; o = o[k]; } return o; };
// Строка с дырами: одна дыра отдаёт само значение, иначе склейка
const pattern = (s) => { const one = /^\{\{\s*([\w.$]+)\s*\}\}$/.exec(s); if (one) return { p: one[1].split('.') }; return { list: s.split(/\{\{\s*([\w.$]+)\s*\}\}/).map((x, i) => (i & 1 ? x.split('.') : x)) }; };
const value = (t, c, loc) => (t.p ? get(t.p, c, loc) : t.list.map((x) => (typeof x === 'string' ? x : get(x, c, loc) ?? '')).join(''));
const rules = (text) => { const now = {}; for (const r of String(text || '').split(';')) { const i = r.indexOf(':'); if (i > 0) now[r.slice(0, i).trim()] = r.slice(i + 1).trim(); } return now; };
const setStyle = (b, text) => { const now = rules(text); if (!b.was) b.was = rules(b.el.getAttribute('style')); for (const k in b.was) if (!(k in now)) b.el.style.removeProperty(k); for (const k in now) if (b.was[k] !== now[k]) b.el.style.setProperty(k, now[k]); b.was = now; };
const setAttr = (el, k, v) => { if (k === 'value') { if (String(v ?? '') !== el.value) el.value = v ?? ''; return; } const free = /^(aria|data)-/.test(k); if (v == null || v === false && !free) el.removeAttribute(k); else { v = v === true && !free ? '' : String(v); if (el.getAttribute(k) !== v) el.setAttribute(k, v); } };

const run = (binds, c, loc) => {
  for (const b of binds) {
    if (b.k === 't') { const v = get(b.p, c, loc), s = v == null || v === false || v === true ? '' : String(v); if (b.x.data !== s) b.x.data = s; }
    else if (b.k === 'a') { const v = value(b.t, c, loc); if (b.n === 'style') { if (v !== b.last) setStyle(b, v); } else if (v !== b.last || b.n === 'value') setAttr(b.el, b.n, v); b.last = v; }
    else if (b.k === 'r') { const f = get(b.p, c, loc); if (f !== b.f) { if (b.f) b.f(null); b.f = f; if (f) f(b.el); } }
    else if (b.k === 'e') b.loc = loc;
    else if (b.k === 'if') {
      const v = !!get(b.p, c, loc);
      if (v && !b.on) { if (!b.block) b.block = grow(b.tpl, c); run(b.block.b, c, loc); b.end.before(...b.block.nodes); b.on = true; kids(b.block); }
      else if (!v && b.on) { drop(b.block); const out = []; for (let n = b.start.nextSibling; n !== b.end; n = n.nextSibling) out.push(n); for (const n of out) n.remove(); b.block.nodes = out; b.on = false; if (b.tpl && b.block.kids.length) b.block = null; }
      else if (v) run(b.block.b, c, loc);
    } else if (b.k === 'for') {
      const list = get(b.p, c, loc) || [];
      while (b.items.length > list.length) { const q = b.items.pop(); drop(q); for (const n of q.nodes) n.remove(); }
      list.forEach((item, i) => { let q = b.items[i]; const at = { ...loc, [b.as]: item, $index: i }; if (q) return run(q.b, c, at); q = grow(b.tpl, c); run(q.b, c, at); b.end.before(...q.nodes); b.items.push(q); kids(q); });
    }
  }
};
// Блок из шаблона: копия узлов и их привязки
const grow = (tpl, c) => { const f = document.importNode(tpl.content, true), nodes = [...f.childNodes], q = { nodes, b: [], kids: [] }; scan(nodes, q, c); return q; };
const kids = (q) => { for (const k of q.kids) if (!k.c) k.c = mount(k.el, k.name, k.props); };
const drop = (q) => { for (const k of q.kids) if (k.c) { unmount(k.c); k.c = null; } for (const b of q.b) { if (b.k === 'r' && b.f) { b.f(null); b.f = null; } if (b.k === 'if' && b.on) drop(b.block); if (b.k === 'for') b.items.forEach(drop); } };

const scan = (nodes, q, c) => {
  for (let i = 0; i < nodes.length; i++) {
    const n = nodes[i];
    if (n.nodeType === 8) {
      const t = n.data;
      if (t.startsWith('t ')) { let x = nodes[i + 1]; if (!x || x.nodeType !== 3) { x = document.createTextNode(''); n.after(x); } q.b.push({ k: 't', p: t.slice(2).split('.'), x }); while (nodes[i] && !(nodes[i].nodeType === 8 && nodes[i].data === '/t')) i++; }
      else if (t.startsWith('if ')) { const j = close(nodes, i, 'if ', '/if'), block = { nodes: nodes.slice(i + 1, j), b: [], kids: [] }; scan(block.nodes, block, c); q.b.push({ k: 'if', p: t.slice(3).split('.'), start: n, end: nodes[j], block, on: true }); q.kids.push(...block.kids); i = j; }
    } else if (n.nodeType === 1) {
      if (n.localName === 'template' && n.dataset.if) { const end = document.createComment('/if'); n.after(end); q.b.push({ k: 'if', p: n.dataset.if.split('.'), start: n, end, tpl: n, on: false }); }
      else if (n.localName === 'template' && n.dataset.for) { const [as, p] = n.dataset.for.split(' '), j = close(nodes, i, 'for', '/for'); for (const x of nodes.slice(i + 1, j)) x.remove(); q.b.push({ k: 'for', as, p: p.split('.'), tpl: n, end: nodes[j], items: [] }); i = j; }
      else { element(n, q, c); if (n.dataset.c) { const el = n; q.kids.push({ el, name: el.dataset.c, props: JSON.parse(el.dataset.o || '{}') }); } else scan([...n.childNodes], q, c); }
    }
  }
};
const close = (nodes, i, open, end) => { let d = 0; for (let j = i; j < nodes.length; j++) { const n = nodes[j]; if (n.nodeType === 8) { if (n.data.startsWith(open)) d++; else if (n.data === end) { if (open === 'for') { if (!d--) return j; } else if (!--d) return j; } } else if (open === 'for' && j > i && n.nodeType === 1 && n.localName === 'template' && n.dataset.for) d++; } throw new Error('нет ' + end); };
const element = (el, q, c) => {
  const { b, e, r } = el.dataset;
  if (b) { for (const [n, s] of Object.entries(JSON.parse(b))) q.b.push({ k: 'a', el, n, t: pattern(s) }); el.removeAttribute('data-b'); }
  if (r) { q.b.push({ k: 'r', el, p: r.split('.') }); el.removeAttribute('data-r'); }
  if (e) { for (const x of e.split(' ')) { const [type, p] = x.split(':'), bind = { k: 'e', loc: null }, path = p.split('.'); q.b.push(bind); el.addEventListener(type, (ev) => { const f = c.$on && get(path, c, bind.loc); if (f) f(ev); }); } el.removeAttribute('data-e'); }
};
const mount = (el, name, props, saved) => {
  const c = new LOGIC[name](props), q = { nodes: [], b: [], kids: [] }; if (saved) Object.assign(c.state, saved); c.$name = name; c.$q = []; el.removeAttribute('data-c'); el.removeAttribute('data-o');
  element(el, q, c); scan([...el.childNodes], q, c); c.$b = q.b; c.$k = q.kids; c.$on = true; c.$v = c.renderVals(); run(c.$b, c, null);
  for (const k of q.kids) k.c = mount(k.el, k.name, k.props, mount.saved && mount.saved[k.name]); if (c.componentDidMount) c.componentDidMount(); return c;
};
const unmount = (c) => { if (!c.$on) return; for (const k of c.$k) if (k.c) unmount(k.c); if (c.componentWillUnmount) c.componentWillUnmount(); c.$on = false; };
