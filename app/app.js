(() => {
'use strict';
const REL = {"v":"0.15.1","date":"2026-12-31","size":10852696,"sha":"17f1e3c1e605d6603271977b44d2c679ee2214e1f7ca7d81c2e02cd1462263c2"}, URLS = {"home":"","board":"board","modes":"modes","why":"why","agents":"agents","news":"news","download":"download","claude":"claude-code","codex":"codex","harness":"harness","about":"about","privacy":"privacy","lost":"404"};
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
const MC = window.MC = (() => {
const TAU = Math.PI * 2, W255 = [255, 255, 255], K0 = [0, 0, 0];
const mix = (a, b, k) => [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k];
const css = (c, al) => al == null ? `rgb(${c[0] | 0},${c[1] | 0},${c[2] | 0})` : `rgba(${c[0] | 0},${c[1] | 0},${c[2] | 0},${al})`;
const clamp = (x, a = 0, b = 1) => Math.max(a, Math.min(b, x));
const ease = (x) => { x = clamp(x); return x * x * (3 - 2 * x); };
const unit = (d) => { const l = Math.hypot(d[0], d[1]) || 1; return [d[0] / l, d[1] / l]; };
const RINGS = { teal: [64, 178, 192], amber: [226, 172, 66], violet: [164, 124, 226], coral: [232, 128, 98], green: [92, 190, 130], ivory: [236, 233, 222], graphite: [150, 158, 165] };
const rubber = (c, lit) => ({ rim: mix(c, K0, .34), deep: mix(c, K0, .72), base: mix(c, K0, .1), hi: mix(c, W255, .5), spec: [255, 255, 255], lit: lit || mix(c, W255, .72), edge: css(mix(c, K0, .8)) });
const SKINS = {
  graphite: { rim: [62, 70, 77], deep: [11, 13, 15], base: [40, 45, 50], hi: [128, 137, 145], spec: [240, 243, 245], lit: [58, 190, 204], edge: 'rgb(7,8,10)' },
  ivory: { rim: [176, 172, 160], deep: [104, 100, 90], base: [226, 222, 210], hi: [255, 254, 249], spec: [255, 255, 255], lit: [90, 206, 220], edge: 'rgb(84,80,71)' },
  amber: rubber([236, 172, 44]), teal: rubber([30, 160, 176]), violet: rubber([140, 98, 222]), coral: rubber([232, 98, 66]), green: rubber([48, 164, 104]),
};
const along = (p, u) => {
  const n = p.length - 1, f = Math.min(n - 1e-6, Math.max(0, u * n)), i = f | 0, k = f - i, q = 1 - k, r = [0, 0, 0, 0];
  const a = i ? p[i - 1] : [2 * p[0][0] - p[1][0], 2 * p[0][1] - p[1][1]], d = i + 2 <= n ? p[i + 2] : [2 * p[n][0] - p[n - 1][0], 2 * p[n][1] - p[n - 1][1]];
  for (const j of [0, 1]) {
    r[j] = (q * q * q * a[j] + (3 * k * k * k - 6 * k * k + 4) * p[i][j] + (-3 * k * k * k + 3 * k * k + 3 * k + 1) * p[i + 1][j] + k * k * k * d[j]) / 6;
    r[j + 2] = (-q * q * a[j] + (3 * k * k - 4 * k) * p[i][j] + (-3 * k * k + 2 * k + 1) * p[i + 1][j] + k * k * d[j]) / 2;
  }
  const l = Math.hypot(r[2], r[3]) || 1; r[2] /= l; r[3] /= l; return r;
};
const smooth = (k) => {
  const n = k.length, d = [], m = [];
  for (let i = 0; i < n - 1; i++) d.push((k[i + 1][1] - k[i][1]) / ((k[i + 1][0] - k[i][0]) || 1e-9));
  for (let i = 0; i < n; i++) { const a = d[i - 1], b = d[i]; m.push(a == null ? b : b == null ? a : a * b <= 0 ? 0 : 2 * a * b / (a + b)); }
  return (x) => {
    let i = 0; while (i < n - 2 && x > k[i + 1][0]) i++;
    const h = k[i + 1][0] - k[i][0] || 1e-9, t = clamp((x - k[i][0]) / h, x < k[0][0] ? -9 : 0, x > k[n - 1][0] ? 9 : 1), t2 = t * t, t3 = t2 * t;
    if (t < 0) return k[0][1] + m[0] * h * t; if (t > 1) return k[n - 1][1] + m[n - 1] * h * (t - 1);
    return (2 * t3 - 3 * t2 + 1) * k[i][1] + (t3 - 2 * t2 + t) * h * m[i] + (-2 * t3 + 3 * t2) * k[i + 1][1] + (t3 - t2) * h * m[i + 1];
  };
};
function helix(pts, o) {
  const { turns, R } = o, per = o.per || 34, M = Math.max(24, Math.round(turns * per * 1.06)), F = () => new Float32Array(M + 1);
  const lean = o.lean ?? .42, lead = o.lead ?? .03, ramp = o.ramp ?? Math.min(.16, 2 / turns), X = F(), Y = F(), Z = F(), P = F(), cs = Math.cos(o.skew || 0), sn = Math.sin(o.skew || 0);
  for (let i = 0; i <= M; i++) {
    const u = i / M, [x, y, tx, ty] = along(pts, u), nx = -ty * cs - tx * sn, ny = tx * cs - ty * sn, q = clamp((u - lead) / (1 - 2 * lead)), r = o.wide ? o.wide(u) : R;
    const e = ramp ? ease((u - lead) / ramp) * ease((1 - lead - u) / ramp) : 1, a = (o.angle ? o.angle(u) : q * turns * TAU) + (o.phase || 0), s = Math.sin(a) * r * e, c = Math.cos(a) * r * lean * e;
    X[i] = x + nx * s + tx * c; Y[i] = y + ny * s + ty * c; Z[i] = Math.cos(a) * e + (1 - e) * .6; P[i] = r;
  }
  return { X, Y, Z, P, M, per };
}
let shade = null;
function coil(g, pts, o) {
  const { t } = o, H = helix(pts, o), { X, Y, Z, P, per } = H, M0 = H.M, M = o.upto == null ? M0 : Math.max(4, Math.round(M0 * clamp(o.upto))), F = () => new Float32Array(M0 + 1);
  const NX = F(), NY = F(), Q = F(), O = F(), S1 = { ...SKINS.graphite, ...o.skin }, S2 = o.skin2 && { ...SKINS.graphite, ...o.skin2 }, wipe = o.wipe, gb = o.back || g;
  const S = S2 ? (i) => i / M0 < wipe ? S2 : S1 : () => S1;
  for (let i = 0; i <= M; i++) {
    const a = Math.max(0, i - 1), b = Math.min(M, i + 1), ex = X[b] - X[a], ey = Y[b] - Y[a], l = Math.hypot(ex, ey) || 1;
    NX[i] = -ey / l; NY[i] = ex / l;
    const bend = ((X[b] - X[i]) * (Y[i] - Y[a]) - (Y[b] - Y[i]) * (X[i] - X[a])) * -4 / (l * l * l || 1), nl = NX[i] * -.42 + NY[i] * -.78;
    const fold = bend * nl > 0 ? 1 - ease((Math.abs(bend) * t * .5 - .35) / .75) : 1, full = Math.hypot(nl, .46);
    O[i] = nl / full * t * .5 * fold; Q[i] = full * (1 - (1 - fold) * .85 * ease(Math.abs(nl) / .5));
  }
  for (const A of [O, Q]) for (let pass = 0; pass < 2; pass++) { const w = Math.max(1, Math.round(per / 20)), C = A.slice(); for (let i = 0; i <= M; i++) { let q = 0, n = 0; for (let j = Math.max(0, i - w); j <= Math.min(M, i + w); j++) { q += C[j]; n++; } A[i] = q / n; } }
  if (o.shadow) { // мягкая тень на стене: рисуется мелко и растягивается, размытию большего не нужно
    const [sx, sy, blur, al] = o.shadow, d = o.dpr || 1, cw = gb.canvas.width / d, ch = gb.canvas.height / d, q = clamp(5 / blur, .12, .5), far = cw + 900, sw = Math.max(1, Math.ceil(cw * q)), sh = Math.max(1, Math.ceil(ch * q));
    shade = shade || document.createElement('canvas'); if (shade.width !== sw || shade.height !== sh) { shade.width = sw; shade.height = sh; }
    const z = shade.getContext('2d'); z.setTransform(1, 0, 0, 1, 0, 0); z.clearRect(0, 0, sw, sh); z.setTransform(q, 0, 0, q, 0, 0); z.shadowColor = `rgba(20,24,28,${al})`; z.shadowBlur = blur * q; z.shadowOffsetX = (far + sx) * q; z.shadowOffsetY = sy * q; z.lineCap = z.lineJoin = 'round'; z.lineWidth = t * .9; z.strokeStyle = '#000';
    z.beginPath(); for (let i = 0; i <= M; i += o.fast ? 3 : 2) z.lineTo(X[i] - far, Y[i]); z.stroke(); gb.drawImage(shade, 0, 0, sw / q, sh / q);
  }
  for (const c of new Set([g, gb])) { c.lineJoin = 'round'; c.lineCap = 'butt'; }
  const heads = o.head == null ? null : [].concat(o.head), glow = (i) => { if (!heads) return 0; let s = 0; for (const h of heads) s += Math.exp(-(((i / M0 - h) / (o.spread || .045)) ** 2)); return Math.min(1, s); };
  const N = o.fast ? Math.max(4, Math.min(7, Math.round(t / 5))) : Math.max(7, Math.min(20, Math.round(t / 2.6)));
  let G = g;
  const line = (a, b, k, w, tone) => {
    const px = (i) => X[i] + NX[i] * O[i] * k, py = (i) => Y[i] + NY[i] * O[i] * k, x = px(a), y = py(a), dx = px(b) - x, dy = py(b) - y, len = dx * dx + dy * dy, n = Math.min(b - a, 5);
    if (len > 9) {
      const f = G.createLinearGradient(x, y, x + dx, y + dy); let last = 0;
      for (let j = 0; j <= n; j++) { const i = a + Math.round((b - a) * j / n); last = Math.max(last, Math.min(1, ((px(i) - x) * dx + (py(i) - y) * dy) / len)); f.addColorStop(last, tone(i)); }
      G.strokeStyle = f;
    } else G.strokeStyle = tone((a + b) >> 1);
    G.beginPath(); G.moveTo(x, y); for (let i = a + 1; i <= b; i++) G.lineTo(px(i), py(i)); G.lineWidth = t * w; G.stroke();
  };
  const near = (i) => .5 + Z[i] * .5, gloss = o.gloss || 1;
  const arc = (a, b, front) => {
    G = front ? g : gb;
    const big = P[(a + b) >> 1] > 80, turn = (big ? .38 : .9) * (o.fast ? big ? 2.3 : 1.7 : 1), m0 = (a + b) >> 1, seg = Math.hypot(X[m0] - X[Math.max(0, m0 - 1)], Y[m0] - Y[Math.max(0, m0 - 1)]) || 1, w = front ? Math.max(2, Math.min(9, Math.round(t * .34 / seg))) : 0, c = Math.max(0, a - w), d = Math.min(M, b + w), cuts = [c]; let sum = 0;
    for (let i = c + 1; i < d - 1; i++) { sum += Math.abs(NX[i] * NY[i - 1] - NY[i] * NX[i - 1]) / turn + Math.hypot(X[i] - X[i - 1], Y[i] - Y[i - 1]) / (P[i] * (big ? .55 : 1.2) * (o.fast ? big ? 2.8 : 1.9 : 1)); if (sum >= 1) { cuts.push(i); sum = 0; } }
    cuts.push(d);
    line(front ? Math.max(0, c + 1) : a, front ? Math.min(M, d - 1) : b, 0, 1.08, (i) => S(i).edge);
    const lay = (k, wide, tone) => { for (let q = 1; q < cuts.length; q++) line(cuts[q - 1], Math.min(d, cuts[q] + 1), k, wide, tone); };
    lay(0, .95, (i) => { const s = S(i); return css(mix(mix(s.deep, s.rim, .2 + near(i) * .6), s.lit, glow(i) * .8)); });
    for (let j = 0; j < N; j++) { // от тёмной сердцевины к широкому блику
      const v = j / (N - 1), p = v * v * (3 - 2 * v);
      lay(.08 + .56 * v, .86 - .7 * v, (i) => { const c = S(i), s = glow(i), q = mix(mix(c.deep, mix(c.deep, c.base, .15 + near(i) * .85), Math.min(1, .35 + v * 1.6)), c.hi, Math.min(1, gloss * p * Q[i] * (.2 + near(i) * .62))); return css(s > .004 ? mix(q, mix(c.lit, W255, p * .9), s) : q); });
    }
    if (!front) return;
    let e = a, h = b; while (e < h && Z[e] < .22) e++; while (h > e && Z[h] < .22) h--;
    if (h - e > 3) { G.lineCap = 'round'; line(e, h, .66, .085, (i) => css(S(i).spec, Math.min(.95, gloss * 1.7 * Math.max(0, (Z[i] - .22) / .78) ** 1.1 * Q[i] * Q[i]).toFixed(3))); G.lineCap = 'butt'; }
  };
  for (const front of [false, true]) for (let i = 0, a = -1; i <= M; i++) {
    if (i < M && (Z[i] + Z[i + 1] >= 0) === front) { if (a < 0) a = i; } else if (a >= 0) { arc(a, i, front); a = -1; }
  }
  const b = Math.max(0, M - 5); return { tip: [X[M], Y[M]], dir: unit([X[M] - X[b], Y[M] - Y[b]]), z: Z[M] };
}
function thread(g, pts, o) {
  const { X, Y, Z, M } = helix(pts, { per: 16, lead: .02, ...o }), c = o.color, t = o.t, run = (k, z0, w, col, dx = 0, dy = 0) => {
    g.beginPath(); let on = false;
    for (let i = 0; i <= M; i++) { const ok = k > 0 ? Z[i] >= z0 : Z[i] <= z0; if (ok) { on ? g.lineTo(X[i] + dx, Y[i] + dy) : g.moveTo(X[i] + dx, Y[i] + dy); on = true; } else on = false; }
    g.lineWidth = w; g.strokeStyle = col; g.stroke();
  };
  g.lineJoin = g.lineCap = 'round';
  g.save(); g.globalAlpha = .34; run(1, -9, t * 1.1, '#000', 3, 7); g.restore();
  run(-1, .12, t * 1.25, css(mix(c, K0, .82))); run(-1, .12, t * .8, css(mix(c, K0, .58)));
  run(1, 0, t * 1.3, css(mix(c, K0, .8))); run(1, -.02, t, css(mix(c, K0, .14))); run(1, .34, t * .3, css(mix(c, W255, .62)), -t * .12, -t * .2);
  if (o.head != null) for (const h of [].concat(o.head)) { // свет бежит по проводу
    const a = Math.max(0, Math.round((h - .07) * M)), b = Math.min(M, Math.round((h + .07) * M)); if (b <= a) continue;
    g.save(); g.shadowColor = css(mix(c, W255, .3)); g.shadowBlur = 16 * (o.dpr || 1); g.beginPath(); for (let i = a; i <= b; i++) g.lineTo(X[i], Y[i]); g.lineWidth = t * .9; g.strokeStyle = css(mix(c, W255, .82)); g.stroke(); g.restore();
  }
}
function jack(g, tip, dir, B, ring, out) {
  const W = B * .6, H = B * .8; g.save(); g.translate(tip[0], tip[1]); g.rotate(Math.atan2(dir[0], -dir[1]));
  const shade = (w, c) => { const q = g.createLinearGradient(-w / 2, 0, w / 2, 0); c.forEach(([k, v]) => q.addColorStop(k, css(v))); return q; };
  const dark = [[0, [9, 11, 12]], [.12, [36, 41, 46]], [.3, [104, 113, 121]], [.42, [58, 65, 71]], [.72, [24, 28, 31]], [.92, [12, 14, 15]], [1, [30, 34, 38]]];
  const tint = [[0, mix(ring, K0, .62)], [.14, mix(ring, K0, .2)], [.3, mix(ring, W255, .55)], [.45, ring], [.75, mix(ring, K0, .3)], [1, mix(ring, K0, .6)]];
  const steel = [[0, [92, 98, 103]], [.3, [250, 251, 252]], [.5, [186, 192, 197]], [.8, [108, 115, 120]], [1, [150, 156, 161]]];
  const box = (y, h, w, r, c) => { g.beginPath(); g.roundRect(-w / 2, y, w, h, r); g.fillStyle = Array.isArray(c) ? shade(w, c) : c; g.fill(); }, k = B / 54;
  for (let i = 3; i >= 0; i--) box(H + (2 + i * 5.4) * k, 4.6 * k, W * (.74 - i * .075), 2 * k, dark);
  box(H - 2, 24 * k, W * .4, 3 * k, '#0b0d0e');
  for (let i = 3; i >= 0; i--) box(H + (2 + i * 5.4) * k, 4.2 * k, W * (.74 - i * .075), 2 * k, dark);
  if (out) { const p = W * .3; box(-B * .44, B * .5, p, [p * .5, p * .5, 1, 1], steel); box(-B * .24, 3 * k, p, 0, '#15181b'); box(-B * .1, 3 * k, p, 0, '#15181b'); }
  g.save(); g.shadowColor = 'rgba(12,15,18,.4)'; g.shadowBlur = 16 * k; g.shadowOffsetY = 8 * k; box(0, H, W, [W * .2, W * .2, W * .3, W * .3], '#15181b'); g.restore();
  box(0, H, W, [W * .2, W * .2, W * .3, W * .3], dark);
  box(H * .2, H * .2, W, 0, tint);
  for (let i = 0; i < 4; i++) box(H * .54 + i * H * .085, 1.4 * k, W * .96, 0, 'rgba(0,0,0,.42)');
  g.restore();
}
class Cord {
  constructor(paint) { this.paint = paint; this.p = null; this.free = this.held = false; this.head = null; this.raf = 0; this.lag = 16; this.still = false; this.thud = this.twang = null; }
  place(a, da, b, db, look) {
    const first = !this.p, n = look.n || 26; Object.assign(this, { a, da, b, db, look, n });
    const pins = this.pins = new Map((look.pins || []).map(([i, x, y]) => [i, [x, y]])), [A, B] = [this.base(a, da), this.base(b, db)], stops = [[0, A], ...pins, [n, B]].sort((x, y) => x[0] - y[0]);
    this.g = 2300; this.seg = []; // длина каждого звена: между закреплёнными узлами провод провисает сам по себе
    for (let s = 1; s < stops.length; s++) {
      const [i, p] = stops[s - 1], [j, q] = stops[s], d = Math.hypot(q[0] - p[0], q[1] - p[1]), slack = pins.size ? (j - i > 1 ? look.slack || 1.12 : 1) * d : look.rest || look.turns * look.t * 1.05;
      for (let k = i; k < j; k++) this.seg[k] = slack / (j - i);
    }
    this.first = Math.min(...pins.keys(), n); this.last = Math.max(...pins.keys(), 0);
    const span = Math.hypot(B[0] - A[0], B[1] - A[1]), rest = this.seg.reduce((x, y) => x + y, 0), T = n * this.g * span / (8 * (look.sag || 60));
    this.K = look.K || Math.max(T / Math.max(110, span * 1.05 - rest), n * this.g / 760);
    if (this.free && !first) { this.wake(); return; }
    this.tip = b.slice(); this.dir = db.slice(); this.p = []; this.v = [];
    for (let s = 1; s < stops.length; s++) { const [i, p] = stops[s - 1], [j, q] = stops[s]; for (let k = i; k < j; k++) { const m = (k - i) / (j - i), dip = (look.sag || 0) * 4 * m * (1 - m) * .9 * (pins.size ? 0 : 1); this.p.push([p[0] + (q[0] - p[0]) * m, p[1] + (q[1] - p[1]) * m + dip]); this.v.push([0, 0]); } }
    this.p.push(B.slice()); this.v.push([0, 0]);
    for (let i = 0; i < 700; i++) this.step(1 / 60);
    this.wake();
  }
  base(tip, dir) { const l = this.look.body * .8 + 20 * this.look.body / 54; return [tip[0] - dir[0] * l, tip[1] - dir[1] * l]; }
  step(dt) {
    const { p, v, n, look, pins } = this, slim = this.free && !this.held && !this.fly ? .8 : 1, ks = this.K * n, sub = 6, h = dt / sub, loose = this.free && !this.held;
    const g = (this.free ? this.g * .45 : this.g) * (look.heavy ?? 1), a = this.base(this.a, this.da), da = [-this.da[0], -this.da[1]], stiff = look.stiff || 9000;
    for (let s = 0; s < sub; s++) {
      const b = loose ? null : this.base(this.tip, this.dir), db = [-this.dir[0], -this.dir[1]], f = p.map(() => [0, 0]);
      for (let i = 0; i < n; i++) {
        const rest = this.seg[i] * (i >= this.last ? slim : 1), dx = p[i + 1][0] - p[i][0], dy = p[i + 1][1] - p[i][1], l = Math.hypot(dx, dy) || .001;
        const q = ((v[i + 1][0] - v[i][0]) * dx + (v[i + 1][1] - v[i][1]) * dy) / l, P = (l - rest) * ks * (l < rest ? 2.4 : 1) + q * 8;
        f[i][0] += dx / l * P; f[i][1] += dy / l * P; f[i + 1][0] -= dx / l * P; f[i + 1][1] -= dy / l * P;
      }
      for (let i = 1; i < n; i++) { const k = 800 + stiff * (Math.exp(-i / 1.9) + (loose ? 0 : Math.exp(-(n - i) / 1.9))); for (const j of [0, 1]) { const m = ((p[i - 1][j] + p[i + 1][j]) / 2 - p[i][j]) * k; f[i][j] += m; f[i - 1][j] -= m / 2; f[i + 1][j] -= m / 2; } }
      const hold = (i, o, d, k) => { const x = p[i][0] - o[0], y = p[i][1] - o[1], q = Math.max(6, x * d[0] + y * d[1]); f[i][0] -= (x - d[0] * q) * k; f[i][1] -= (y - d[1] * q) * k; };
      hold(1, a, da, 9000); if (b) hold(n - 1, b, db, 9000);
      const damp = Math.exp(-(this.free ? 2.2 : 1.7) * h);
      for (let i = 1; i <= n; i++) {
        const pin = pins.get(i); if (pin) { p[i] = pin.slice(); v[i] = [0, 0]; continue; }
        const m = i === n ? 2.6 : 1;
        for (const j of [0, 1]) { v[i][j] = clamp((v[i][j] + (f[i][j] / m + (j ? g : 0)) * h) * damp, -4200, 4200); p[i][j] += v[i][j] * h; }
        if (p[i][1] > look.floor) { p[i][1] = look.floor; v[i][1] *= -.25; v[i][0] *= .92; }
        if (look.wall && loose && i > this.last) for (const s of [0, 1]) if (s ? p[i][0] > look.wall[1] : p[i][0] < look.wall[0]) { p[i][0] = look.wall[s]; v[i][0] *= -.3; }
      }
      if (loose && this.thud && !this.fell) { const y = v[n][1]; this.top = Math.max(this.top || 0, y); if (this.top > 320 && y < this.top * .25) { this.fell = true; this.thud(clamp(this.top / 1500, .3, 1)); } } // долетел до пола или повис на проводе
      p[0] = a.slice(); v[0] = [0, 0]; if (b) { p[n] = b; v[n] = [0, 0]; }
    }
    if (loose) { // штекер висит и смотрит туда, куда тянется провод
      const q = p[n], z = p[n - 2], d = unit([q[0] - z[0], q[1] - z[1]]), k = .16; this.dir = unit([this.dir[0] + (d[0] - this.dir[0]) * k, this.dir[1] + (d[1] - this.dir[1]) * k]);
      const L = look.body * .8 + 20 * look.body / 54; this.tip = [q[0] + this.dir[0] * L, q[1] + this.dir[1] * L];
    }
    let e = 0; for (const w of v) e += w[0] * w[0] + w[1] * w[1]; return e / n;
  }
  wake() { this.calm = 0; if (!this.raf) { this.last_t = 0; this.raf = requestAnimationFrame((t) => this.frame(t)); } }
  frame(t) {
    this.raf = 0; if (!this.p) return;
    const real = Math.min(.5, this.last_t ? (t - this.last_t) / 1000 : 1 / 60), dt = Math.min(1 / 30, real), f = this.fly; if (this.last_t) this.lag += (Math.min(200, t - this.last_t) - this.lag) * .15; this.last_t = t;
    if (f) { // летит в гнездо по дуге
      f.k = Math.min(1, f.k + real / f.time); const k = 1 - (1 - f.k) ** 3, w = Math.sin(Math.PI * k) * f.lift;
      this.tip = [f.from[0] + (this.b[0] - f.from[0]) * k + this.db[0] * -w, f.from[1] + (this.b[1] - f.from[1]) * k + this.db[1] * -w];
      this.dir = unit([f.dir[0] + (this.db[0] - f.dir[0]) * ease(k * 1.25) + .0001, f.dir[1] + (this.db[1] - f.dir[1]) * ease(k * 1.25)]);
      if (f.k === 1) { this.fly = null; this.free = this.held = false; this.tip = this.b.slice(); this.dir = this.db.slice(); if (f.done) f.done(); }
    }
    let e = 0; if (this.still) { for (let i = 0; i < 400; i++) this.step(1 / 60); e = 0; this.head = null; this.grow = null; this.wipe = null; } else e = this.step(dt);
    if (this.grow) { this.grow.k += real / this.grow.time; if (this.grow.k >= 1) { const q = this.grow.done; this.grow = null; if (q) q(); } }
    if (this.wipe) { this.wipe.k += real / .9; if (this.wipe.k >= 1.02) { this.skin = this.wipe.to; this.wipe = null; } }
    if (this.head != null) { this.head += real / (this.look.run || 1.05); if (this.head > 1.12) { this.head = null; const q = this.arrive; this.arrive = null; if (q) q(); } }
    if (this.jig) { for (const j of this.jig) j.t += real; this.jig = this.jig.filter((j) => j.t < 1.1); if (!this.jig.length) this.jig = null; }
    this.calm = e < 6 && !this.jig && !this.held && !this.fly && !this.grow && !this.wipe && this.head == null ? this.calm + 1 : 0;
    this.paint(this.calm < 24); // в движении рисуем проще, в покое в полном качестве
    if (this.calm < 24) this.raf = requestAnimationFrame((q) => this.frame(q)); else this.last_t = 0;
  }
  pulse(done) { this.arrive = done || null; this.head = -.08; this.wake(); }
  sprout(time, done) { this.grow = { k: 0, time, done }; this.wake(); }
  dye(skin) { if (!this.p || this.still) this.skin = skin; else this.wipe = { k: 0, to: skin }; if (this.p) this.wake(); }
  aim(b) { this.b = b; this.plugIn(.75, 120); }
  release(held) { this.fell = false; this.top = 0; this.head = this.arrive = this.fly = null; this.free = true; this.held = held; this.wake(); }
  plugIn(time, lift, done) { this.free = this.held = true; this.fly = { k: 0, time: this.still ? .001 : time, lift, from: this.tip.slice(), dir: this.dir.slice(), done }; this.wake(); }
  pluck(m, was) {
    const dx = m[0] - was[0], dy = m[1] - was[1]; if (!this.p || this.held || this.still || this.grow || Math.abs(dx) + Math.abs(dy) > 160) return;
    let hit = false; this.p.forEach((q, i) => { const s = Math.hypot(q[0] - m[0], q[1] - m[1]); if (i && s < 58 && !this.pins.has(i)) { const k = (1 - s / 58) * 16; this.v[i][0] += dx * k * .5; this.v[i][1] += dy * k; hit = true; } }); if (hit) { const v = Math.hypot(dx, dy); if (this.twang && v > 7) this.twang(clamp(v / 60, .15, 1)); this.wake(); }
  }
  quiver(k, v) { const m = this.look && this.look.marks; if (!m || this.still) return; this.jig = [...(this.jig || []).filter((j) => j.k !== k), { k, u: m[k], a: v, t: 0, w: Math.max(.012, (m[m.length - 1] - m[0]) / m.length * .62) }].slice(-5); this.wake(); }
  stop() { cancelAnimationFrame(this.raf); this.raf = 0; this.p = null; this.grow = this.wipe = this.fly = null; }
  draw(g, dpr, rings, fast, back) {
    const { grow, wipe, jig } = this, w = grow ? ease(grow.k) : null; let look = this.look;
    if (jig) { const base = look.angle; look = { ...look, angle: (u) => { let a = base(u); for (const j of jig) a += j.a * .55 * Math.exp(-4.4 * j.t) * Math.sin(j.t * 58) * Math.exp(-(((u - j.u) / j.w) ** 2)); return a; } }; }
    const end = coil(g, this.p, { ...look, gloss: look.gloss || 1.25, dpr, fast, back, shadow: look.shadow === null ? null : look.shadow || [8, 22, 20, .42], head: this.head, skin: this.skin, skin2: wipe && wipe.to, wipe: wipe && wipe.k, upto: grow ? w : null });
    if (rings[0]) jack(back || g, this.a, this.da, look.body, rings[0], false);
    if (grow && w < .985) jack(end.z < -.1 && back ? back : g, [end.tip[0] + end.dir[0] * look.body, end.tip[1] + end.dir[1] * look.body], end.dir, look.body, rings[1], true);
    else jack(g, this.tip, this.dir, look.body, rings[1], this.free);
  }
}
const local = (box, x, y) => { const h = box.getBoundingClientRect(), k = h.width / box.offsetWidth || 1; return [(x - h.left) / k, (y - h.top) / k]; };
const at = (box, el, kx = .5, ky = .5) => { const q = el.getBoundingClientRect(); return local(box, q.left + q.width * kx, q.top + q.height * ky); };
const sheet = (cv, box, lag = 0) => {
  const d = lag > 34 ? .75 : lag > 26 ? 1 : Math.min(2, window.devicePixelRatio || 1), W = Math.round(box.offsetWidth * d), H = Math.round(box.offsetHeight * d), g = cv.getContext('2d');
  if (cv.width !== W || cv.height !== H) { cv.width = W; cv.height = H; }
  g.setTransform(1, 0, 0, 1, 0, 0); g.clearRect(0, 0, W, H); g.setTransform(d, 0, 0, d, 0, 0); return [g, d];
};
const gaps = (box, el, t = 0) => {
  const walk = document.createTreeWalker(el, 4), out = []; let node, last = null;
  while ((node = walk.nextNode())) {
    const ls = parseFloat(getComputedStyle(node.parentElement).letterSpacing) || 0;
    for (let i = 0; i < node.length; i++) {
      if (/\s/.test(node.data[i])) continue;
      const r = document.createRange(); r.setStart(node, i); r.setEnd(node, i + 1); const q = r.getBoundingClientRect(); if (!q.width) continue;
      const a = local(box, q.left, q.top)[0], b = local(box, q.right, q.top)[0] - ls; out.push(last == null ? a - t * .25 : (last + a) / 2); last = b;
    }
  }
  if (last != null) out.push(last + t * .25);
  const em = parseFloat(getComputedStyle(el).fontSize) * .4; return out.filter((x, i) => i < 2 || i === out.length - 1 || x - out[i - 1] > em);
};
const wind = (box, word, o) => {
  const g = gaps(box, word, o.t), L = g.length - 1, R = o.R, lean = o.lean ?? .3, back = R * lean, T = o.T ?? .5, Rf = o.Rf ?? 14, pre = o.pre ?? 40;
  if (L < 1) return null;
  const cy = at(box, word, .5, o.mid ?? .5)[1], nE = o.ends || 5, nW = Math.max(12, 2 * L), n = nW + nE * 2, x0 = g[0] - back - pre, x1 = g[L] - back + pre, pins = [];
  for (let i = 0; i <= nW; i++) pins.push([nE + i, x0 + (x1 - x0) * i / nW, cy]);
  const at_u = (x) => (nE + (x - x0) / (x1 - x0) * nW) / n, a = at_u(g[0] - back), b = at_u(g[L] - back);
  return { n, pins, marks: g.map((x) => at_u(x - back)), strands: g, R, lean, turns: L + 2 * T, per: 58, lead: 0, ramp: .03, x0, x1, cy,
    angle: smooth([[0, -T * TAU], ...g.map((x, i) => [at_u(x - back), i * TAU]), [1, (L + T) * TAU]]), wide: smooth([[0, Rf], [a - pre * .9 / (x1 - x0) * nW / n, R * .62], [a, R], [b, R], [b + pre * .9 / (x1 - x0) * nW / n, R * .62], [1, Rf]]) };
};
const harp = (cord, box) => {
  let px = null;
  const pick = (k, v, e) => { play('string', { i: k, v, x: e.clientX }); cord.quiver(k, v); };
  const touch = (e) => {
    const L = cord.look; if (!L || !L.strands || !cord.p || cord.grow || cord.held) { px = null; return; } const m = local(box, e.clientX, e.clientY), near = Math.abs(m[1] - L.cy) < L.R * 1.08;
    if (e.type === 'pointerdown') { if (near && !e.target.closest('button,a')) L.strands.forEach((x, k) => { if (Math.abs(x - m[0]) < L.t * 1.3) pick(k, .8, e); }); return; }
    if (e.pointerType === 'touch') return; if (near && px != null && Math.abs(m[0] - px) < 420) L.strands.forEach((x, k) => { if ((x - px) * (x - m[0]) < 0) pick(k, clamp(Math.abs(m[0] - px) / 45, .25, 1), e); }); px = near ? m[0] : null;
  };
  box.addEventListener('pointermove', touch); box.addEventListener('pointerdown', touch); return () => { box.removeEventListener('pointermove', touch); box.removeEventListener('pointerdown', touch); };
};
const KEY = 'mecode', subs = new Set(), quiet = matchMedia('(prefers-reduced-motion: reduce)');
const Site = {
  lang: document.documentElement.lang === 'en' ? 'en' : 'ru', tint: 'auto', sound: false, vol: .7, rel: REL,
  on(f) { subs.add(f); return () => subs.delete(f); },
  tell() { for (const f of [...subs]) f(); },
  set(patch, keep = true) {
    Object.assign(Site, patch);
    if (keep) try { localStorage.setItem(KEY, JSON.stringify({ tint: Site.tint, sound: Site.sound, vol: Site.vol })); } catch (e) {}
    Site.tell();
  },
  unfold(e, change, ready) {
    const go = () => new Promise((ok) => { change(); let n = 0; const wait = () => (!ready || ready() || n++ > 60 ? ok() : setTimeout(wait, 16)); setTimeout(wait, 0); });
    const box = e && e.currentTarget && e.currentTarget.getBoundingClientRect ? e.currentTarget.getBoundingClientRect() : null;
    if (!document.startViewTransition || quiet.matches) return go();
    const x = box ? box.left + box.width / 2 : innerWidth / 2, y = box ? box.top + box.height / 2 : 0, r = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y));
    let v; try { v = document.startViewTransition(go); } catch (err) { return go(); }
    v.ready.then(() => document.documentElement.animate({ clipPath: [`circle(0px at ${x}px ${y}px)`, `circle(${r}px at ${x}px ${y}px)`] }, { duration: 640, easing: 'cubic-bezier(.35,.6,.1,1)', pseudoElement: '::view-transition-new(root)' })).catch(() => {});
    return v.updateCallbackDone;
  },
};
try { const s = JSON.parse(localStorage.getItem(KEY) || '{}'); if (SKINS[s.tint] || s.tint === 'auto') Site.tint = s.tint; Site.sound = s.sound === true; if (s.vol >= 0 && s.vol <= 1) Site.vol = s.vol; } catch (e) {}
addEventListener('storage', (e) => { if (e.key !== KEY || !e.newValue) return; try { const s = JSON.parse(e.newValue); Site.set({ tint: s.tint, sound: s.sound, vol: s.vol ?? Site.vol }, false); } catch (err) {} });
let wait = null; const ears = () => (wait = wait || new Promise((ok) => { const s = document.createElement('script'); s.src = '/mecode/app/sound.js?v=932c72d2'; s.onload = ok; s.onerror = ok; document.head.append(s); }));
const play = (kind, o) => { const q = MC.sound; if (q) q.play(kind, o); else if (Site.sound) ears(); };
const speak = (on) => { if (!on) play('off'); Site.set({ sound: on, vol: on && !Site.vol ? .7 : Site.vol }); if (on) ears().then(() => Site.sound && play('hello', { pan: 0 })); };
const hum = (kind, x, v, o) => { const q = MC.sound; if (q) q.hold(kind, x, v, o); };
const OWN = { home: 'ivory', board: 'amber', modes: 'graphite', why: 'coral', agents: 'ivory', news: 'graphite', download: 'ivory', lost: 'coral', dark: 'amber', paper: 'coral', teal: 'ivory', amber: 'graphite', violet: 'graphite', coral: 'ivory', green: 'graphite' };
const CLASH = { home: 'teal', board: 'graphite', lost: 'graphite', dark: 'graphite', modes: 'violet', violet: 'violet', agents: 'coral', coral: 'coral', news: 'green', green: 'green', download: 'amber', amber: 'amber', teal: 'teal' };
const LOOK = { claude: 'agents', codex: 'modes', harness: 'home', about: 'news', privacy: 'why' };
const tintOn = (page) => { const ground = LOOK[page] || page; return Site.tint === 'auto' || CLASH[ground] === Site.tint ? OWN[ground] || 'graphite' : Site.tint; };
const join = (c) => { return Site.on(() => { if (c.onSite) c.onSite(); c.forceUpdate(); }); };
const refs = (c, names) => Object.fromEntries(names.map((k) => [k, (e) => { c.el[k] = e; }]));
const newer = (a, b) => { const x = String(a).split('.'), y = String(b).split('.'); for (let i = 0; i < 3; i++) if ((+x[i] || 0) !== (+y[i] || 0)) return (+x[i] || 0) > (+y[i] || 0); return false; };
const rel = () => { const r = Site.rel, en = Site.lang === 'en', mb = (r.size / 1e6).toFixed(1), file = `Mecode_${r.v}_x64-setup.exe`; return { v: r.v, mb: en ? `${mb} MB` : `${mb.replace('.', ',')} МБ`, file, url: `https://github.com/Durruz/mecode/releases/download/v${r.v}/${file}`, soon: newer('0.14.0', r.v), out: !newer('0.14.0', r.v), linux: !newer('0.15.1', r.v), x86: `https://github.com/Durruz/mecode/releases/download/v${r.v}/Mecode_${r.v}_x86_64.AppImage`, arm: `https://github.com/Durruz/mecode/releases/download/v${r.v}/Mecode_${r.v}_aarch64.AppImage`, plain: newer('0.14.1', r.v), cards: !newer('0.14.1', r.v), next: !newer('0.14.0', r.v) && newer('0.14.1', r.v) }; };
const base = (c) => ({ l: Site.lang, solo: false, r: c.r, rel: rel() });
const link = (page, lang = Site.lang) => '/mecode/' + (lang === 'en' ? 'en/' : '') + (URLS[page] && page !== 'lost' ? URLS[page] + '/' : '');
const seen = (el, f, part = .5) => { if (!el) return () => {}; const o = new IntersectionObserver((l) => { for (const q of l) if (q.isIntersecting) { o.disconnect(); f(); } }, { threshold: part }); o.observe(el); return () => o.disconnect(); };
const type = new Promise((ok) => { if (!document.fonts) return ok(); setTimeout(ok, 1600); document.fonts.load("800 40px 'SN Pro'", 'Aя').then(ok, ok); });
const fit = (els, f) => { const o = new ResizeObserver(() => f()); for (const e of els) if (e) o.observe(e); let on = true; const late = () => on && f(); type.then(late); if (document.fonts) document.fonts.addEventListener('loadingdone', late); return () => { on = false; o.disconnect(); if (document.fonts) document.fonts.removeEventListener('loadingdone', late); }; };
return { mix, css, clamp, ease, unit, along, smooth, helix, coil, thread, jack, Cord, RINGS, SKINS, local, at, sheet, gaps, wind, harp, Site, play, hum, speak, quiet, join, refs, base, link, rel, newer, ears, seen, type, fit, tintOn, TAU };
})();
LOGIC.Home = (() => {
class Component extends DCLogic {
  state = { plugged: true, near: false, step: 5, lost: false, q: 0 };
  el = {};
  r = MC.refs(this, ['hero', 'word', 'back', 'front', 'sockA', 'sockB', 'plug', 'check', 'checkCanvas']);
  timers = [];
  componentDidMount() {
    this.off = MC.join(this); this.cord = new MC.Cord((fast) => this.draw(fast)); this.cord.thud = (v) => MC.play('drop', { v, x: this.tipX() }); this.cord.twang = (v) => MC.play('pluck', { v }); this.calm(); MC.quiet.addEventListener('change', this.calm);
    this.unfit = [MC.harp(this.cord, this.el.hero), MC.fit([this.el.hero, this.el.word], () => this.lay()), MC.fit([this.el.check], () => this.big())];
    this.pluck = (e) => { if (e.pointerType === 'touch') return; const m = this.mouse(e); this.cord.pluck(m, this.was || m); this.was = m; };
    this.el.hero.addEventListener('pointermove', this.pluck);
    this.roll = () => { if (!this.rolling) this.rolling = requestAnimationFrame(() => { this.rolling = 0; this.big(true); }); }; addEventListener('scroll', this.roll, { passive: true });
    if (!this.cord.still) { this.setState({ step: 0 }); const go = () => { if (!this.cord.p) return this.later(go, 60); MC.play('wind', { n: this.cord.look.marks.length, len: 1.9 }); this.cord.sprout(1.9, () => { this.plugSound(); this.answer(); }); }; MC.type.then(() => this.off && go()); }
  }
  componentDidUpdate() { if (this.lang !== MC.Site.lang) { this.lang = MC.Site.lang; this.lay(); } }
  componentWillUnmount() {
    this.off(); this.off = null; this.unfit.forEach((f) => f()); this.cord.stop(); this.timers.forEach(clearTimeout); cancelAnimationFrame(this.rolling); clearTimeout(this.rest);
    MC.quiet.removeEventListener('change', this.calm); removeEventListener('scroll', this.roll); this.el.hero && this.el.hero.removeEventListener('pointermove', this.pluck);
  }
  calm = () => { this.cord.still = MC.quiet.matches; };
  onSite() { const s = MC.SKINS[MC.tintOn('home')]; if (this.cord.skin !== s) this.cord.dye(s); this.big(); }
  later(f, ms) { this.timers.push(setTimeout(f, ms)); }
  mouse(e) { return MC.local(this.el.hero, e.clientX, e.clientY); }
  lay() {
    const { hero, word, sockA, sockB } = this.el; if (!hero || !word || !hero.offsetWidth) return;
    const w = hero.offsetWidth, tall = w <= 680, a = MC.at(hero, sockA), b = MC.at(hero, sockB), en = MC.Site.lang === 'en', fs = parseFloat(getComputedStyle(word).fontSize) * (en ? tall ? 1.24 : 1.16 : 1), k = fs / 162;
    const look = MC.wind(hero, word, { R: fs * .6, t: 19 * k, pre: 40 * k, Rf: 14 * k, mid: en ? .55 : .57 }); if (!look) return;
    this.cord.skin = MC.SKINS[MC.tintOn('home')];
    this.cord.place([a[0], a[1] + 5], [0, -1], [b[0], b[1] + (tall ? -5 : 5)], [0, tall ? 1 : -1], { ...look, t: 19 * k, body: Math.max(32, 50 * k), slack: 1.06, K: 260, heavy: .3, floor: hero.offsetHeight - 26, run: 1.5, wall: [60, w - 60], wide0: look.wide });
  }
  draw(fast) {
    const { hero, back, front, plug } = this.el, c = this.cord; if (!hero || !back || !front) return;
    const [g, d] = MC.sheet(front, hero, fast ? c.lag : 0), [z] = MC.sheet(back, hero, fast ? c.lag : 0), n = c.n, p = c.p, far = Math.hypot(p[n][0] - p[c.last][0], p[n][1] - p[c.last][1]);
    const tight = 1 - .2 * MC.clamp((far - 330) / 700); c.look.wide = tight < 1 ? (u) => c.look.wide0(u) * tight : c.look.wide0;
    c.draw(g, d, [MC.RINGS.coral, MC.RINGS.violet], fast, z);
    const m = c.look.body / 2 + 4; if (plug) plug.style.transform = `translate(${c.tip[0] - c.dir[0] * m}px, ${c.tip[1] - c.dir[1] * m}px) rotate(${Math.atan2(c.dir[0], -c.dir[1])}rad)`;
  }
  big(live) {
    const { check, checkCanvas: cv } = this.el; if (!check || !cv || !check.offsetWidth) return;
    const box = check.getBoundingClientRect(), on = box.bottom > -80 && box.top < innerHeight + 80; if (live && (!on || MC.quiet.matches)) return;
    const w = check.offsetWidth, h = check.offsetHeight, tall = w <= 680, now = performance.now(), gap = live && this.was2 ? now - this.was2 : 0; this.was2 = live ? now : 0; if (gap && gap < 200) this.drag2 = (this.drag2 || 16) + (gap - (this.drag2 || 16)) * .2;
    const [g, d] = MC.sheet(cv, check, live ? Math.max(27, this.drag2 || 0) : 0), u = Math.min(w / 1440, h / 860), R = tall ? 56 : 168 * u, pitch = tall ? 104 : 240 * u, p = [];
    if (tall) { p.push([w + 230, 170], [w + 130, 180], [w + 40, 210], [w * .87, 282]); for (let y = 370; y < h + 260; y += 96) p.push([w * .855, y]); }
    else for (let k = -3; k * pitch < w + pitch * 3; k++) p.push([k * pitch, h * .48 + (w / 2 / pitch - k) * 13 * u]);
    const long = p.reduce((s, q, k) => s + (k ? Math.hypot(q[0] - p[k - 1][0], q[1] - p[k - 1][1]) : 0), 0), move = MC.quiet.matches ? 0 : MC.clamp((innerHeight - box.top) / (innerHeight + box.height), 0, 1) - .5;
    const notch = Math.floor(move * 1.6 * 7); if (live && this.notch != null && notch !== this.notch) MC.play('turn', { pan: move * 1.4 }); this.notch = notch;
    MC.coil(g, p, { turns: Math.round(long / pitch), R, t: R * .42, per: live ? 42 : 60, lead: 0, ramp: 0, skew: tall ? .16 : -.24, phase: (tall ? 0 : .4) - move * MC.TAU * 1.6, dpr: d, gloss: 1.1, shadow: tall ? [8, 18, 22, .4] : [22 * u, 46 * u, 40, .42], fast: live, skin: MC.SKINS.graphite });
    if (live) { clearTimeout(this.rest); this.rest = setTimeout(() => this.big(), 160); }
  }
  away(p) { return Math.hypot(p[0] - this.cord.b[0], p[1] - this.cord.b[1]); }
  grab = (e) => { e.preventDefault(); if (this.cord.grow) return; e.currentTarget.setPointerCapture(e.pointerId); e.currentTarget.focus({ preventScroll: true }); const m = this.mouse(e), t = this.cord.tip; this.from = m; this.moved = false; this.off2 = [t[0] - m[0], t[1] - m[1]]; this.pressed = true; };
  drag = (e) => {
    if (!this.pressed) return; const m = this.mouse(e), c = this.cord;
    if (!this.moved && Math.hypot(m[0] - this.from[0], m[1] - this.from[1]) < 6) return;
    if (!this.moved) { this.moved = true; this.pull(true); }
    c.tip = [m[0] + this.off2[0], m[1] + this.off2[1]]; const w = this.wasDrag || m; MC.hum('stretch', Math.hypot(c.tip[0] - c.p[c.last][0], c.tip[1] - c.p[c.last][1]) / 900, Math.hypot(m[0] - w[0], m[1] - w[1]) / 26); this.wasDrag = m; const s = this.away(c.tip), z = c.p[c.n - 3], q = c.base(c.tip, c.dir), want = s < 150 ? c.db : MC.unit([q[0] - z[0], q[1] - z[1]]);
    c.dir = MC.unit([c.dir[0] + (want[0] - c.dir[0]) * .2, c.dir[1] + (want[1] - c.dir[1]) * .2]); c.wake(); if ((s < 96) !== this.state.near) this.setState({ near: s < 96 });
  };
  drop = () => { if (!this.pressed) return; this.pressed = false; if (!this.moved) return this.toggle(); this.cord.held = false; if (this.away(this.cord.tip) < 96) this.plugIn(.16, 0); else this.cord.wake(); };
  plugKey = (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); this.toggle(); } };
  tipX() { const h = this.el.hero.getBoundingClientRect(); return h.left + this.cord.tip[0] * h.width / (this.el.hero.offsetWidth || 1); }
  plugSound() { MC.play('in', { x: this.tipX() }); }
  hold() { this.timers.forEach(clearTimeout); this.timers = []; }
  pull(held) { this.hold(); MC.play('out'); this.cord.release(held); this.setState({ plugged: false, step: 5, lost: false }); }
  plugIn(time, lift) { this.cord.plugIn(time, lift, () => { this.plugSound(); this.setState({ plugged: true, near: false }); for (const q of this.cord.v) q[1] += 90; }); }
  toggle = () => { if (this.cord.grow || this.cord.fly) return; if (this.state.plugged) { this.pull(false); this.cord.v[this.cord.n] = [160, 220]; } else this.plugIn(.6, 60); };
  answer() { const k = this.cord.still ? 0 : 1; [1, 2, 3].forEach((s, i) => this.later(() => { this.setState({ step: [1, 2, 5][i] }); if (i === 2) MC.play('ok', { pan: .6 }); }, [0, 380, 1250][i] * k)); if (k) for (const t of [470, 590, 680, 830, 930, 1080]) this.later(() => MC.play('type', { i: 1, pan: .6 }), t); }
  send = () => {
    if (this.cord.grow) return; this.hold(); const q = (this.state.q + 1) % 3, k = this.cord.still ? 0 : 1; this.setState({ q, step: 0, lost: false });
    if (!this.state.plugged) this.later(() => { MC.play('no', { pan: .6 }); this.setState({ lost: true }); }, 650 * k); else if (k) { const len = 1.2 * this.cord.look.run; MC.play('run', { len, at: this.cord.look.marks.map((u) => (u + .08) / 1.2), from: -.7, to: .7 }); this.cord.pulse(() => this.answer()); } else this.answer();
  };
  renderVals() {
    const { Site } = MC, en = Site.lang === 'en', { plugged, near, step, lost, q } = this.state, done = step >= 5 && !lost, now = MC.tintOn('home');
    const names = en ? { ivory: 'Ivory cord', graphite: 'Black cord', amber: 'Yellow cord', violet: 'Violet cord', coral: 'Coral cord' } : { ivory: 'Белый провод', graphite: 'Чёрный провод', amber: 'Жёлтый провод', violet: 'Сиреневый провод', coral: 'Коралловый провод' };
    return {
      ...MC.base(this), sound: Site.sound, mute: !Site.sound, ear: () => MC.speak(!Site.sound), plugged, out: !plugged, out01: plugged ? 0 : 1, near: near ? 1 : 0, lost, think: step >= 2 && step < 5, s1: step >= 1 && !lost, q0: q === 0, q1: q === 1, q2: q === 2, a0: done && q === 0, a1: done && q === 1, a2: done && q === 2, d0: q === 2, d1: q === 0, d2: q === 1,
      dot: step >= 5 || lost ? 'oklch(.76 .16 152)' : '#e8957a', grab: this.grab, drag: this.drag, drop: this.drop, plugKey: this.plugKey, toggle: this.toggle, send: this.send,
      spools: Object.keys(names).map((k, i) => ({ name: names[k], color: MC.css(MC.SKINS[k].base), on: k === now, pick: () => { MC.play('dye', { i: i + 2 }); Site.set({ tint: k }); } })),
      w: en ? { planet: 'The page Claude built: a planet with rings', send: 'Send to Codex', cord: 'Cord color', plug: plugged ? 'Unplug the cord' : 'Plug the cord in' } : { planet: 'Страница, которую сделал Claude: планета с кольцами', send: 'Отправить Codex', cord: 'Цвет провода', plug: plugged ? 'Вынуть провод' : 'Вставить провод' },
    };
  }
}

return Component;
})();
LOGIC.Board = (() => {
class Component extends DCLogic {
  state = { chat: true, note: true, site: false, view: 0, key: '', toy: 'full', sel: false, cut: false };
  el = {}; r = {};
  componentDidMount() { this.off = MC.join(this); }
  componentWillUnmount() { this.off(); }
  flip(k) { return () => { MC.play(this.state[k] ? 'off' : 'on', { i: { chat: 5, note: 7, site: 8 }[k] }); this.setState((s) => ({ [k]: !s[k] })); }; }
  see(view) { return () => { MC.play('zoom', { up: view > 0, wait: .05 }); this.setState({ view }); }; }
  press(key, next) { return () => { const [k, o] = { open: ['lang'], all: ['zoom', { up: false }], full: ['zoom', { up: true }], sel: ['deal'], del: ['out', { size: .3, gain: .7 }], undo: ['undo'] }[key]; MC.play(k, { ...o, wait: .06 }); this.setState((s) => ({ key, ...next(s) })); }; }
  renderVals() {
    const s = this.state, v = s.view, en = MC.Site.lang === 'en', cam = (x, y, k) => `scale(${k}) translate(${-x / 14.4}%, ${-y / 9}%)`, c = [[0, 0, 1], [485, 98, 1.6], [62, 104, 1.6], [144, 100, 1.25]][v];
    return {
      ...MC.base(this), inChat: s.chat, inNote: s.note, inSite: s.site, empty: !s.chat && !s.note && !s.site, tapChat: this.flip('chat'), tapNote: this.flip('note'), tapSite: this.flip('site'),
      ...Object.fromEntries([0, 1, 2, 3].flatMap((i) => [['v' + i, v === i], ['see' + i, this.see(i)]])), camBoard: v < 3 ? cam(...c) : cam(0, 0, 1), camTalk: cam(...(v === 3 ? c : [0, 0, 1])), boardOn: v < 3 ? 1 : 0, talkOn: v === 3 ? 1 : 0,
      k: { [s.key || 'none']: true }, toy: s.toy, sel: s.sel ? 1 : 0, cutOne: s.cut ? 1 : 0,
      kOpen: this.press('open', (q) => ({ toy: q.toy === 'list' ? 'full' : 'list', sel: false })), kAll: this.press('all', () => ({ toy: 'all' })), kFull: this.press('full', () => ({ toy: 'near' })), kSel: this.press('sel', (q) => ({ sel: true, toy: q.toy === 'list' ? 'full' : q.toy })), kDel: this.press('del', (q) => ({ cut: true, sel: false, toy: q.toy === 'list' ? 'full' : q.toy })), kUndo: this.press('undo', () => ({ cut: false, sel: false, toy: 'full' })),
      w: en ? { board: 'The Mecode canvas: a note with the plan, Claude and Codex chats connected by wires, and the project site', talk: 'A shared chat on the canvas: three cards are wired to it, Claude and Codex answer' } : { board: 'Доска Mecode: заметка с планом, чаты Claude и Codex, соединённые проводами, и сайт проекта', talk: 'Общий чат на доске: к нему подключены три окна, отвечают Claude и Codex' },
    };
  }
}

return Component;
})();
LOGIC.Modes = (() => {
class Component extends DCLogic {
  state = { mode: 'pair', who: { pair: [0, 1], team: [0, 1, 2, 0], auto: [0] }, on: false, i: -1, sec: 0, paused: false, log: [], end: false, moved: false };
  el = { cards: [] };
  r = MC.refs(this, ['strip', 'cv']);
  A = [['Claude', '#e08767', 'C'], ['Codex', '#9db0f4', 'Cx'], ['DeepSeek', '#46b6c4', 'D']];
  heads = [];
  componentDidMount() { this.off = MC.join(this); this.lang = MC.Site.lang; this.unfit = MC.fit([this.el.strip], () => this.draw()); if (!MC.quiet.matches) this.first = MC.seen(this.el.strip, () => { this.auto = setTimeout(() => { if (!this.state.on && !this.state.end && !this.touched) this.start(); }, 1500); }, .8); }
  componentDidUpdate() { this.draw(); }
  componentWillUnmount() { this.off(); this.unfit(); if (this.first) this.first(); clearTimeout(this.auto); cancelAnimationFrame(this.raf); cancelAnimationFrame(this.lit); }
  onSite() { if (this.lang !== MC.Site.lang) { this.lang = MC.Site.lang; if (this.state.on || this.state.end) this.stop(); } }
  crew() { const { mode, who } = this.state, w = who[mode]; return mode === 'pair' ? [w[0], w[1], w[0]] : mode === 'team' ? w : [w[0]]; }
  links() { return { pair: [[0, 1], [1, 2]], team: [[0, 1], [0, 2], [1, 3], [2, 3]], auto: [[0, 1]] }[this.state.mode]; }
  script() {
    const en = MC.Site.lang === 'en', n = this.crew().map((k) => this.A[k][0]), t = (ru, e) => (en ? e : ru), m = this.state.mode;
    if (m === 'pair') return [
      { ms: 1500, now: [0], head: t(`${n[0]} выполняет задачу`, `${n[0]} is working on the task`), sub: { 0: t('Читает cart.py', 'Reading cart.py') } },
      { ms: 1500, now: [0], head: t(`${n[0]} выполняет задачу`, `${n[0]} is working on the task`), sub: { 0: t('Правит cart.py', 'Editing cart.py') }, log: [0, t('Сумма округлялась дважды. Оставил одно округление, в конце.', 'The total was rounded twice. I kept one rounding, at the end.')] },
      { ms: 1500, go: [[0, 1]], now: [1], done: [0], head: t(`${n[1]} проверяет работу ${n[0]}`, `${n[1]} is reviewing ${n[0]}’s work`), sub: { 0: t('сделал', 'did it'), 1: t('Читает правки', 'Reading changes') }, badge: { 1: '1/2' } },
      { ms: 1300, now: [1], done: [0], head: t(`${n[1]} проверяет работу ${n[0]}`, `${n[1]} is reviewing ${n[0]}’s work`), sub: { 0: t('сделал', 'did it'), 1: t('1 замечание', '1 finding') }, badge: { 1: '1/2' }, log: [1, t('Нет теста на скидку 100 %.', 'There is no test for a 100% discount.')] },
      { ms: 1700, go: [[1, 2]], now: [2], done: [0, 1], head: t(`${n[0]} исправляет замечание`, `${n[0]} is fixing the finding`), sub: { 0: t('сделал', 'did it'), 1: t('1 замечание', '1 finding'), 2: t('Правит test_cart.py', 'Editing test_cart.py') }, log: [0, t('Добавил тест, он проходит.', 'Added the test, it passes.')] },
      { ms: 1400, go: [[2, 1]], now: [1], done: [0, 2], head: t(`${n[1]} проверяет ещё раз`, `${n[1]} is reviewing once more`), sub: { 0: t('сделал', 'did it'), 1: t('Сверяет', 'Comparing'), 2: t('исправил', 'fixed it') }, badge: { 1: '2/2' } },
    ];
    if (m === 'team') return [
      { ms: 1800, now: [0], head: t(`${n[0]} делит задачу на части`, `${n[0]} is splitting the task`), sub: { 0: t('Читает проект', 'Reading the project') } },
      { gate: true, done: [0], head: t('План готов, посмотрите его', 'The plan is ready, take a look'), sub: { 0: t('разделил задачу', 'split the task') } },
      { ms: 2300, go: [[0, 1], [0, 2]], now: [1, 2], done: [0], head: t(`${n[1]} и ${n[2]} делают свои части`, `${n[1]} and ${n[2]} are working on their parts`), sub: { 0: t('разделил задачу', 'split the task'), 1: t('Правит cart.js', 'Editing cart.js'), 2: t('Правит promo.js', 'Editing promo.js') }, log: [1, t('Корзина готова: товары, количество, сумма.', 'The cart is ready: products, amounts, total.')] },
      { ms: 1100, now: [2], done: [0, 1], head: t(`${n[2]} заканчивает свою часть`, `${n[2]} is finishing its part`), sub: { 0: t('разделил задачу', 'split the task'), 1: t('готово', 'done'), 2: t('Правит promo.js', 'Editing promo.js') }, log: [2, t('Промокод считается от суммы корзины.', 'The promo code applies to the cart total.')] },
      { ms: 1800, go: [[1, 3], [2, 3]], now: [3], done: [0, 1, 2], head: t(`${n[3]} сверяет части вместе`, `${n[3]} is checking the parts together`), sub: { 0: t('разделил задачу', 'split the task'), 1: t('готово', 'done'), 2: t('готово', 'done'), 3: t('Читает обе части', 'Reading both parts') }, log: [3, t('Части подходят друг к другу.', 'The parts fit together.')] },
    ];
    const step = (i, ms, sub, text) => ({ ms, now: [0], far: i / 4, head: t(`${n[0]} выполняет шаг ${i}`, `${n[0]} is on step ${i}`), sub: { 0: sub }, badge: { 0: t(`шаг ${i}`, `step ${i}`) }, log: [0, text] });
    return [step(1, 1500, t('Запускает тесты', 'Running tests'), t('Шаг 1. Запустил тесты, 3 из 24 падают.', 'Step 1. Ran the tests, 3 of 24 fail.')), step(2, 1600, t('Правит cart.js', 'Editing cart.js'), t('Шаг 2. Исправил сумму корзины.', 'Step 2. Fixed the cart total.')), step(3, 1600, t('Правит promo.js', 'Editing promo.js'), t('Шаг 3. Исправил срок промокода.', 'Step 3. Fixed the promo code expiry.')), step(4, 1500, t('Запускает тесты', 'Running tests'), t('Шаг 4. Запустил тесты ещё раз, проходят все 24.', 'Step 4. Ran the tests again, all 24 pass.'))];
  }
  start = () => { this.touched = true; cancelAnimationFrame(this.raf); this.t0 = 0; this.left = 0; this.setState({ on: true, i: -1, sec: 0, paused: false, log: [], end: false, moved: false }, () => { this.next(); this.raf = requestAnimationFrame(this.tick); }); };
  next = () => {
    const s = this.script(), i = this.state.i + 1, q = s[i];
    if (!q) { MC.play('done', { pan: 0 }); this.setState({ on: false, end: true, i }); return; }
    this.left = q.gate ? Infinity : q.ms; if (q.gate) MC.play('ask', { pan: 0 });
    if (q.log && q.sub && Object.values(q.sub).some((x) => /замечание|finding/.test(x)) && q.now.includes(1) && s.length === 6) MC.play('flag', { pan: 0 });
    const log = q.log ? [...this.state.log, q.log].slice(-3) : this.state.log; this.setState({ i, log }); if (q.go || q.far) this.shine(q.go || [[0, 1]], q.far);
  };
  tick = (t) => {
    if (!this.state.on) return; const dt = this.t0 ? Math.min(60, t - this.t0) : 0; this.t0 = t;
    if (!this.state.paused && this.left !== Infinity) { this.left -= MC.quiet.matches ? dt * 4 : dt; this.sum = (this.sum || 0) + dt; if (Math.floor((this.sum) / 1000) !== this.state.sec) this.setState({ sec: Math.floor(this.sum / 1000) }); if (this.left <= 0) this.next(); else this.tap(t); }
    this.raf = requestAnimationFrame(this.tick);
  };
  tap(t) { const q = this.script()[this.state.i]; if (!q || !q.now || t < (this.tapAt || 0)) return; const k = q.now[Math.random() * q.now.length | 0], e = this.el.cards[k], b = e && e.getBoundingClientRect(); this.tapAt = t + 62 + Math.random() * 130 + (Math.random() < .12 ? 260 : 0); MC.play('type', { i: this.crew()[k], pan: b ? (b.left + b.width / 2) / innerWidth * 2 - 1 : 0 }); }
  pause = () => { MC.play(this.state.paused ? 'resume' : 'pause', { wait: .03 }); this.setState((s) => ({ paused: !s.paused })); };
  stop = () => { MC.play('pause', { wait: .03 }); cancelAnimationFrame(this.raf); this.setState({ on: false, i: -1, end: false, log: [], sec: 0, paused: false }); };
  pick(mode) { return () => { this.touched = true; if (mode === this.state.mode) return; MC.play('note', { f: MC.sound && MC.sound.note({ pair: 3, team: 5, auto: 7 }[mode]), gain: .7, wait: .05 }); cancelAnimationFrame(this.raf); this.sum = 0; this.setState({ mode, on: false, i: -1, end: false, log: [], sec: 0, paused: false, moved: false }); }; }
  swap(k) { return () => { this.touched = true; this.setState((s) => { const w = s.who[s.mode].slice(), j = s.mode === 'pair' && k === 2 ? 0 : k; w[j] = (w[j] + 1) % 3; MC.play('note', { f: MC.sound && MC.sound.note(w[j] * 3), gain: .7, wait: .03 }); return { who: { ...s.who, [s.mode]: w }, end: false, i: -1, log: [], sec: 0 }; }); }; }
  shine(list, far) { const crew = this.crew(), spot = (k) => { const e = this.el.cards[k], b = e && e.getBoundingClientRect(); return b ? (b.left + b.width / 2) / innerWidth * 2 - 1 : 0; };
    list.forEach(([a, b], i) => MC.play('run', { i, len: far ? .5 : .9, at: far ? [0, .5] : [0, .3, .6, .9], up: far ? 2 : 1, base: far ? Math.round(far * 4) : crew[a] * 3, from: spot(a), to: spot(b), gain: .75 })); this.heads = list.map(([a, b]) => ({ a, b, h: far ? far - .28 : -.08, to: far || 1.1 })); if (MC.quiet.matches) { this.heads = []; return; } cancelAnimationFrame(this.lit); let was = 0; const go = (t) => { const dt = was ? Math.min(.05, (t - was) / 1000) : 0; was = t; let on = false; for (const q of this.heads) if (q.h < q.to) { q.h += dt / (far ? 1.6 : .75); on = true; } if (!on) this.heads = []; this.draw(); if (on) this.lit = requestAnimationFrame(go); }; this.lit = requestAnimationFrame(go); }
  draw() {
    const { strip, cv, cards } = this.el; if (!strip || !cv || !strip.offsetWidth) return; const [g, d] = MC.sheet(cv, strip), crew = this.crew(), list = cards.filter(Boolean); if (strip.offsetWidth < 620) return;
    const at = list.map((e) => MC.at(strip, e, .5, 0)); for (const [a, b] of this.links()) {
      const A = at[a], B = at[b]; if (!A || !B) continue; const far = Math.abs(B[0] - A[0]), h = Math.min(46, 16 + far * .1), n = 14, p = []; for (let i = 0; i <= n; i++) { const k = i / n, q = Math.sin(Math.PI * k) ** .8; p.push([A[0] + (B[0] - A[0]) * (k * .8 + .2 * k * k * (3 - 2 * k)), A[1] - h * q]); }
      const rgb = (c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16)), q = this.heads.find((x) => x.a === a && x.b === b), z = this.heads.find((x) => x.a === b && x.b === a);
      MC.thread(g, p, { turns: Math.round(far / 13), R: 6, t: 3.8, lean: .4, color: rgb(this.A[crew[a]][1]), head: q ? q.h : z ? 1 - z.h : null, dpr: d, ramp: .05 });
      for (const [q2, c] of [[A, crew[a]], [B, crew[b] ?? crew[a]]]) { g.beginPath(); g.arc(q2[0], q2[1], 5, 0, 7); g.fillStyle = this.A[c][1]; g.fill(); }
    }
  }
  renderVals() {
    const s = this.state, en = MC.Site.lang === 'en', t = (ru, e) => (en ? e : ru), m = s.mode, crew = this.crew(), q = s.i >= 0 ? this.script()[s.i] || {} : {}, end = s.end, calm = s.i < 0 && !end;
    const idle = { pair: [t('делает', 'does it'), t('проверяет', 'reviews'), t('исправляет', 'fixes')], team: [t('делит задачу', 'splits the task'), t('делает часть', 'does a part'), t('делает часть', 'does a part'), t('сверяет итог', 'checks the result')], auto: [t('идёт к цели', 'works towards it')] }[m];
    const ended = { pair: [t('сделал', 'did it'), t('проверил', 'reviewed it'), t('исправил', 'fixed it')], team: [t('разделил задачу', 'split the task'), t('готово', 'done'), t('готово', 'done'), t('сверил', 'checked')], auto: [t('4 шага', '4 steps')] }[m];
    const refs = (k) => (this.cr = this.cr || {})[k] = this.cr[k] || ((e) => { this.el.cards[k] = e; });
    const cards = crew.map((a, k) => { const now = !end && (q.now || []).includes(k), done = end || (q.done || []).includes(k); return { ref: refs(k), name: this.A[a][0], mark: this.A[a][2], color: this.A[a][1], now, done, state: now ? 'now' : done ? 'done' : calm ? 'set' : 'wait', sub: end ? ended[k] : q.sub && q.sub[k] || idle[k], badge: !end && q.badge && q.badge[k] || '', locked: s.on, swap: this.swap(k), tip: t('Сменить агента', 'Change the agent') }; });
    if (m === 'auto') cards.push({ ref: refs(1), name: t('Цель', 'Goal'), mark: '⚑', color: '#6fcf9f', now: false, done: end, state: end ? 'done' : 'wait', sub: t('Все тесты проходят', 'All tests pass'), badge: '', locked: true, swap: null, tip: '' });
    this.el.cards.length = cards.length; const n = crew.map((k) => this.A[k][0]);
    return {
      ...MC.base(this), mode: m, is: { [m]: true }, toPair: this.pick('pair'), toTeam: this.pick('team'), toAuto: this.pick('auto'), cards, count: cards.length,
      head: end ? { pair: t('Готово и проверено', 'Done and reviewed'), team: s.moved ? t('Правки в проекте', 'The changes are in the project') : t('Команда закончила', 'The team finished'), auto: t('Цель достигнута', 'Goal reached') }[m] : q.head || t('Кто что делает', 'Who does what'), clock: s.on || end ? s.sec + t(' с', ' s') : '',
      ready: calm && !s.on, approve: s.on && !!q.gate, running: s.on && !q.gate, paused: s.paused, live: !s.paused, over: end, tipOn: calm, log: s.log.map(([k, text]) => ({ who: n[k], color: this.A[crew[k]][1], text })), w1name: n[1], w2name: n[2],
      limit: { pair: t('не больше двух проверок', 'no more than two reviews'), team: t('16 ответов на всю команду', '16 replies for the whole team'), auto: t('2 часа и 50 шагов', '2 hours and 50 steps') }[m],
      finT: { pair: t('Копейка больше не теряется', 'The cent is no longer lost'), team: s.moved ? t('Перенесено в проект', 'Moved to the project') : t('Корзина и промокод готовы', 'The cart and the promo code are ready'), auto: t('Проходят все 24 теста', 'All 24 tests pass') }[m],
      finS: { pair: t(`${n[0]} сделал, ${n[1]} проверил, 2 проверки. Файлы: cart.py, test_cart.py`, `${n[0]} did it, ${n[1]} reviewed it, 2 reviews. Files: cart.py, test_cart.py`), team: s.moved ? t('Изменены cart.js и promo.js', 'Changed cart.js and promo.js') : t('Файлы проекта ещё не тронуты. Посмотрите правки и решите.', 'The project files are not touched yet. Look at the changes and decide.'), auto: t('Проверено командой npm test. Сделано 4 шага из 50.', 'Checked with npm test. 4 steps of 50 done.') }[m],
      canMove: end && m === 'team' && !s.moved, moved: s.moved, moveIn: () => { MC.play('drawer', { open: false, wait: .04 }); MC.play('ok', { wait: .34 }); this.setState({ moved: true }); }, moveOut: () => { MC.play('undo', { wait: .04 }); this.setState({ moved: false }); },
      start: () => { this.sum = 0; this.start(); }, next: this.next, pause: this.pause, stop: this.stop,
      w: en ? { mode: 'Mode', team: 'A team at work in Mecode: Claude split the task, Codex and DeepSeek are doing their parts' } : { mode: 'Режим', team: 'Команда агентов за работой в Mecode: Claude разделил задачу, Codex и DeepSeek делают свои части' },
    };
  }
}

return Component;
})();
LOGIC.Why = (() => {
class Component extends DCLogic {
  state = { on: false };
  el = {};
  r = MC.refs(this, ['desk', 'cv']);
  componentDidMount() { this.off = MC.join(this); this.k = this.state.on ? 1 : 0; this.unfit = MC.fit([this.el.desk], () => this.draw()); this.unsee = MC.seen(this.el.desk, () => {}); }
  componentWillUnmount() { this.off(); this.unfit(); this.unsee(); cancelAnimationFrame(this.raf); }
  flip = () => {
    const on = !this.state.on; MC.play('lever', { on }); if (on) [-.8, -.55, -.2, .1, .7].forEach((pan, i) => MC.play('set', { i, pan, v: .75, wait: .34 + i * .07 })); else MC.play('deal', { wait: .16 }); this.setState({ on }); cancelAnimationFrame(this.raf); if (MC.quiet.matches) { this.k = on ? 1 : 0; setTimeout(() => this.draw(), 30); return; }
    let was = 0, wait = on ? .5 : 0, run = false; const go = (t) => { const dt = was ? Math.min(.05, (t - was) / 1000) : 0; was = t; if (wait > 0) wait -= dt; else this.k = MC.clamp(this.k + (on ? dt / .7 : -dt / .25)); if (on && this.k === 1 && !run) { run = true; this.h = -.08; MC.play('run', { len: 1.05, base: 2 }); MC.play('ok', { wait: 1.1, pan: .5 }); } if (this.h != null) { this.h += dt / .9; if (this.h > 1.1) this.h = null; } this.draw(); if (wait > 0 || this.h != null || (on ? this.k < 1 : this.k > 0)) this.raf = requestAnimationFrame(go); }; this.raf = requestAnimationFrame(go);
  };
  draw() {
    const { desk, cv } = this.el; if (!desk || !cv || !desk.offsetWidth) return; const [g, d] = MC.sheet(cv, desk); if (!this.k) return; const q = (n) => desk.querySelector('.d' + n), up = (e, k = .5) => MC.at(desk, e, k, 0);
    for (const [a, b, c] of [[4, 1, [226, 172, 66]], [1, 2, [232, 128, 98]], [3, 2, [150, 160, 168]]]) { const A = up(q(a)), B = up(q(b)), n = 14, h = 26 + Math.abs(B[0] - A[0]) * .075, low = Math.min(A[1], B[1]), p = []; for (let i = 0; i <= n; i++) { const k = i / n * this.k, s = Math.sin(Math.PI * k) ** .8; p.push([A[0] + (B[0] - A[0]) * k, (A[1] + (B[1] - A[1]) * k) * (1 - s) + (low - h) * s]); } const len = p.reduce((s, x, i) => s + (i ? Math.hypot(x[0] - p[i - 1][0], x[1] - p[i - 1][1]) : 0), 0); if (len > 14) MC.thread(g, p, { turns: Math.max(3, Math.round(len / 15)), R: 7, t: 4.4, lean: .4, color: c, dpr: d, head: this.h, ramp: .05 }); }
  }
  renderVals() {
    const { on } = this.state, en = MC.Site.lang === 'en';
    const chain = en ? ['Select', '*Ctrl C', '*Alt Tab', '*Ctrl V', 'Add a question', '*Enter', 'Select the findings', '*Ctrl C', '*Alt Tab'] : ['Выделить', '*Ctrl C', '*Alt Tab', '*Ctrl V', 'Дописать вопрос', '*Enter', 'Выделить замечания', '*Ctrl C', '*Alt Tab'];
    return { ...MC.base(this), on, off: !on, on01: on ? 1 : 0, flip: this.flip, chain: chain.map((c) => ({ text: c.replace('*', ''), cls: c[0] === '*' ? 'kk' : 'k' })), w: { lever: en ? 'With Mecode' : 'С Mecode' } };
  }
}

return Component;
})();
LOGIC.Agents = (() => {
class Component extends DCLogic {
  state = { claude: true, gpt: true, key: false, own: false, lvl: 1, x: false };
  el = {}; r = {};
  componentDidMount() { this.off = MC.join(this); }
  componentWillUnmount() { this.off(); }
  renderVals() {
    const s = this.state, en = MC.Site.lang === 'en', t = (ru, e) => (en ? e : ru), flip = (k) => () => { MC.play(s[k] ? 'off' : 'on', { i: { claude: 5, gpt: 6, key: 7, own: 8 }[k] }); this.setState({ [k]: !s[k] }); };
    const ok = { claude: s.claude, codex: s.gpt, free: s.gpt || s.key, api: s.key, open: s.key || s.own }, n = Object.values(ok).filter(Boolean).length;
    const lvl = s.lvl, step = (v) => { MC.play('slide', { n: v / 3 }); MC.play('lamp', { late: v === 3, gain: .6, wait: .05, i: v }); }, go = (v) => () => { if (v === lvl) return; step(v); this.setState({ lvl: v }); }, half = 'half', c = !s.x;
    const P = [
      ['yes', 'yes', 'yes', 'yes'], ['no', 'yes', 'yes', 'yes'], c ? [half, 'no', half, 'yes'] : [half, 'yes', 'yes', 'yes'], ['no', 'no', 'no', 'yes'],
    ].map((r) => r[lvl]);
    const notes = [
      t('Код, документы, история Git', 'Code, documents, Git history'),
      [t('Ничего не меняет', 'Changes nothing'), t('Только в папке проекта', 'Only in the project folder'), c ? t('Может выйти за папку', 'May go outside the folder') : t('Только в папке проекта', 'Only in the project folder'), t('В любом месте', 'Anywhere')][lvl],
      c ? [t('Только те, что вы разрешили в Claude Code', 'Only those you allowed in Claude Code'), t('Отклоняются', 'Declined'), t('Каждую оценивает Claude Code', 'Claude Code judges each one'), t('Любые', 'Any')][lvl] : [t('В песочнице без записи', 'In a sandbox without writing'), t('В песочнице проекта', 'In the project sandbox'), t('Выход за песочницу проверяется', 'Leaving the sandbox is reviewed'), t('Без песочницы', 'Without a sandbox')][lvl],
      lvl === 3 ? t('Включайте там, где доверяете', 'Use it where you trust the agent') : t('Есть ограничения', 'There are limits'),
    ];
    const names = [t('Читает файлы', 'Reads files'), t('Меняет файлы', 'Changes files'), t('Запускает команды', 'Runs commands'), t('Работает без ограничений', 'Works without limits')];
    return {
      ...MC.base(this), h: { claude: flip('claude'), gpt: flip('gpt'), key: flip('key'), own: flip('own') }, has: { claude: s.claude, gpt: s.gpt, key: s.key, own: s.own }, ok: Object.fromEntries(Object.entries(ok).map(([k, v]) => [k, v ? 1 : 0])),
      sum: n === 0 ? t('Включите хотя бы одно слева.', 'Switch on at least one on the left.') : n === 1 ? t('Начать можно и с одного. Второй пригодится, чтобы проверять первого.', 'One is enough to start. A second one is useful for checking the first.') : t('Двух уже хватит, чтобы один проверял другого.', 'Two are enough for one to check the other.'),
      lvl, slide: (e) => { const v = +e.target.value; step(v); this.setState({ lvl: v }); }, g0: go(0), g1: go(1), g2: go(2), g3: go(3), ...Object.fromEntries([0, 1, 2, 3].map((i) => ['e' + i, i === lvl ? 1 : 0])),
      isC: c, isX: s.x, setC: () => { this.setState({ x: false }); }, setX: () => { this.setState({ x: true }); },
      perm: names.map((name, i) => ({ name, note: notes[i], on: P[i] })), w: { who: t('Агент', 'Agent'), level: t('Уровень доступа', 'Access level') },
    };
  }
}

return Component;
})();
LOGIC.News = (() => {
class Component extends DCLogic {
  el = {};
  r = MC.refs(this, ['line', 'cv', 'grip']);
  V = [['0.4', '12 декабря', 'December 12'], ['0.7', '15 декабря', 'December 15'], ['0.8', '16 декабря', 'December 16'], ['0.9', '18 декабря', 'December 18'], ['0.10', '22 декабря', 'December 22'], ['0.11', '22 декабря', 'December 22'], ['0.12', '23 декабря', 'December 23'], ['0.13', '27 декабря', 'December 27'], ['0.14', '', ''], ['0.14.2', '29 декабря', 'December 29'], ['0.15.1', '31 декабря', 'December 31'], ['0.15.2', '', '']];
  state = { i: this.last(), up: 'idle', part: 0 };
  last() { const v = MC.Site.rel.v; return Math.max(0, this.V.findLastIndex(([x]) => !MC.newer(x, v))); }
  when(i, en) { const [v, ru, e] = this.V[i], r = MC.Site.rel; if (ru) return en ? e : ru; if (MC.newer(v, r.v)) return en ? 'coming next' : 'готовится'; if (!r.date || i !== this.last()) return ''; return new Date(r.date + 'T12:00:00').toLocaleDateString(en ? 'en-US' : 'ru-RU', { day: 'numeric', month: 'long' }); }
  componentDidMount() { this.off = MC.join(this); this.at = this.state.i / (this.V.length - 1); this.unfit = MC.fit([this.el.line], () => this.draw()); }
  componentWillUnmount() { this.off(); this.unfit(); cancelAnimationFrame(this.raf); cancelAnimationFrame(this.uf); clearTimeout(this.ut); }
  onSite() { const i = this.last(); if (!this.moved && i !== this.state.i) { this.at = i / (this.V.length - 1); this.setState({ i }); } this.draw(); }
  draw(fast) {
    const { line, cv, grip } = this.el; if (!line || !cv || !line.offsetWidth) return; const [g, d] = MC.sheet(cv, line, fast ? 27 : 0), w = line.offsetWidth, pad = parseFloat(getComputedStyle(line).paddingLeft), k = w < 700 ? .62 : 1, x = pad + (w - pad * 2) * this.at, y = line.offsetHeight / 2, N = w < 700 ? 13 : 24;
    const p = []; for (let i = 0; i <= 24; i++) p.push([-60 + (w + 120) * i / 24, y]); const u = (q) => (q + 60) / (w + 120), h = u(x);
    MC.coil(g, p, { turns: N * 2, R: 36 * k, t: 15 * k, per: 30, lead: 0, ramp: 0, angle: (q) => (q < h ? q / h * N : N + (q - h) / (1 - h) * N) * MC.TAU, dpr: d, fast, gloss: 1.2, shadow: [6, 18, 16, .4], skin: MC.SKINS[MC.tintOn('news')] });
    if (grip) grip.style.transform = `translate(${x}px, ${y}px) translate(-50%, -50%)`;
  }
  go(i) {
    this.moved = true; if (i === this.state.i) return; MC.play('slide', { n: i / (this.V.length - 1) }); MC.play('roll', { wait: .06, gain: .8 }); this.setState({ i }); cancelAnimationFrame(this.raf); const to = i / (this.V.length - 1); if (MC.quiet.matches) { this.at = to; this.draw(); return; }
    let v = 0, was = 0; const step = (t) => { const dt = was ? Math.min(.033, (t - was) / 1000) : .016; was = t; for (let s = 0; s < 4; s++) { v += ((to - this.at) * 260 - v * 20) * dt / 4; this.at += v * dt / 4; } const on = Math.abs(v) > .002 || Math.abs(to - this.at) > .0004; if (!on) this.at = to; MC.hum('stretch', this.at, on ? Math.min(1, Math.abs(v) * .7) : 0, { pan: this.at * 2 - 1 }); this.draw(on); if (on) this.raf = requestAnimationFrame(step); }; this.raf = requestAnimationFrame(step);
  }
  update = () => { let was = 0; const fast = MC.quiet.matches ? 20 : 1; this.setState({ up: 'load', part: 0 }); const step = (t) => { const dt = was ? Math.min(60, t - was) : 0; was = t; const part = Math.min(100, this.state.part + dt * .035 * fast); const a = this.state.part; if (Math.floor(part / 7) !== Math.floor(a / 7) && part < 62) MC.play('tick', { n: part / 70, gain: .8 }); if (a < 62 && part >= 62) MC.play('on', { i: 7 }); if (a < 82 && part >= 82) MC.play('pause'); this.setState({ part }); if (part < 100) this.uf = requestAnimationFrame(step); else { MC.play('boot'); this.ut = setTimeout(() => this.setState({ up: 'done' }), 350); } }; this.uf = requestAnimationFrame(step); };
  renderVals() {
    const { i, up, part } = this.state, en = MC.Site.lang === 'en', v = this.V[i][0], minor = +v.split('.')[1], two = minor > 9, t = (ru, e) => (en ? e : ru);
    return {
      ...MC.base(this), i, lastIndex: this.V.length - 1, now: v, date: this.when(i, en), slide: (e) => this.go(+e.target.value), marks: this.V.map((q, k) => ({ v: q[0], on: k === i ? 1 : 0, go: () => this.go(k) })), ...Object.fromEntries(this.V.map((_, k) => ['v' + k, k === i])), pic: i > 5 ? 1 : 0,
      tens: two ? '-1em' : '0em', tensW: two ? '.48em' : '0em', ones: -(minor % 10) + 'em', patch: v.split('.')[2] ? 1 : 0, patchNumber: v.split('.')[2] || '',
      up: { [up]: true }, upMenu: up !== 'idle', upNow: up === 'done' ? MC.Site.rel.v : MC.newer('0.13.1', MC.Site.rel.v) ? '0.12.1' : '0.13.0', upPart: part + '%', upText: part < 62 ? t('Скачиваю ' + MC.Site.rel.v, 'Downloading ' + MC.Site.rel.v) : part < 82 ? t('Проверяю подпись', 'Checking the signature') : t('Сохраняю черновики и перезапускаюсь', 'Saving drafts and restarting'), upOpen: () => { if (up === 'idle') { MC.play('lamp', { wait: .08 }); this.setState({ up: 'found' }); } }, upGo: this.update, upBack: () => { this.setState({ up: 'idle', part: 0 }); },
      w: en ? { version: 'Version', p6: 'Mecode 0.12: a picture drawn by Codex in the chat, Orbit design', p7: 'Mecode 0.13: the agent’s plan above the message field', p8: 'Mecode 0.14: the chat canvas', p9: 'Mecode 0.14.2: a team at work', p10: 'Four chats split a task, write code and tests, then review the result', p11: 'Mecode 0.15.2: the Changes tab with tests, a difference and a comment on a line' } : { version: 'Версия', p6: 'Mecode 0.12: картинка Codex прямо в чате, оформление Orbit', p7: 'Mecode 0.13: план агента над полем ввода', p8: 'Mecode 0.14: доска чатов', p9: 'Mecode 0.14.2: команда за работой', p10: 'Четыре чата делят задачу, пишут код и тесты, затем проверяют результат', p11: 'Mecode 0.15.2: вкладка «Изменения» с тестами, разницей и замечанием к строке' },
    };
  }
}

return Component;
})();
LOGIC.Download = (() => {
class Component extends DCLogic {
  state = { d: 'none', hash: '', fname: '', want: '', hot: false, step: 0, look: 0, base: [1, 1, 0, 0, 0], ag: [0, 0], tools: [0, 1, 1, 0, 0, 0] };
  el = {};
  r = MC.refs(this, ['box', 'word', 'back', 'front', 'goal']);
  timers = [];
  componentDidMount() { this.off = MC.join(this); this.cord = new MC.Cord((fast) => this.paint(fast)); this.cord.still = MC.quiet.matches; this.unfit = MC.fit([this.el.box, this.el.word], () => this.lay()); this.mute = MC.harp(this.cord, this.el.box); if (!this.cord.still) { const go = () => (this.cord.p ? (MC.play('wind', { n: this.turns, len: 1.7, gain: .8 }), this.cord.sprout(1.7, () => { MC.play('in', { x: this.el.goal ? this.el.goal.getBoundingClientRect().right - 60 : null }); this.cord.pulse(); })) : this.timers.push(setTimeout(go, 60))); MC.type.then(() => this.off && go()); } }
  componentDidUpdate() { if (this.lang !== MC.Site.lang) { this.lang = MC.Site.lang; this.lay(); } }
  componentWillUnmount() { this.off(); this.off = null; this.unfit(); this.mute(); this.cord.stop(); this.timers.forEach(clearTimeout); }
  onSite() { const s = MC.SKINS[MC.tintOn('download')]; if (this.cord.skin !== s) this.cord.dye(s); }
  lay() {
    const { box, word, goal } = this.el; if (!box || !word || !box.offsetWidth) return; const w = box.offsetWidth, tall = w <= 860, fs = parseFloat(getComputedStyle(word).fontSize), k = fs / 162, b = MC.at(box, goal, .82, 0), en = MC.Site.lang === 'en';
    const look = MC.wind(box, word, { R: fs * .6, t: 19 * k, pre: 40 * k, Rf: 14 * k, mid: en ? .53 : .56 }); if (!look) return; this.turns = look.marks.length; this.cord.skin = MC.SKINS[MC.tintOn('download')];
    this.cord.place([-190, look.cy + 30], [-1, 0], [b[0], b[1] - 6], [0, 1], { ...look, t: 19 * k, body: Math.max(34, 52 * k), slack: 1.12, K: 260, heavy: .5, floor: box.offsetHeight - 20, run: 1.4 });
  }
  paint(fast) { const { box, back, front } = this.el; if (!box || !front) return; const lag = fast ? this.cord.lag : 0, [g, d] = MC.sheet(front, box, lag), [z] = MC.sheet(back, box, lag); this.cord.draw(g, d, [null, MC.RINGS.teal], fast, z); }
  spark = () => { const c = this.cord; if (!c.still && c.p && c.head == null && !c.grow) c.pulse(); };
  async sum(buf, fname) {
    this.setState({ d: 'busy', fname }); let hash = '';
    try { hash = [...new Uint8Array(await crypto.subtle.digest('SHA-256', buf))].map((x) => x.toString(16).padStart(2, '0')).join(''); } catch (e) { hash = this.slow(new Uint8Array(buf)); }
    this.timers.push(setTimeout(() => { this.judge(this.state.want, hash); this.setState({ d: 'done', hash }); }, MC.quiet.matches ? 0 : 500));
  }
  turn(e, lang) { MC.play('lang', { wait: .05 }); MC.swap(e.currentTarget.getBoundingClientRect(), location.origin + MC.link('download', lang)); }
  slow(m) { // запасной расчёт, если браузер не даёт встроенный
    const K = [], H = []; for (let n = 2; K.length < 64; n++) { let p = true; for (let q = 2; q * q <= n; q++) if (n % q === 0) { p = false; break; } if (p) { if (H.length < 8) H.push((n ** .5 % 1) * 2 ** 32 | 0); K.push((n ** (1 / 3) % 1) * 2 ** 32 | 0); } }
    const n = m.length, b = new Uint8Array(((n + 8 >> 6) + 1) * 64), v = new DataView(b.buffer), w = new Int32Array(64), R = (x, c) => x >>> c | x << 32 - c; b.set(m); b[n] = 128; v.setUint32(b.length - 8, Math.floor(n / 2 ** 29)); v.setUint32(b.length - 4, n * 8 >>> 0);
    for (let o = 0; o < b.length; o += 64) { let [a, B, c, d, e, f, g, h] = H; for (let i = 0; i < 64; i++) { if (i < 16) w[i] = v.getInt32(o + i * 4); else { const x = w[i - 15], y = w[i - 2]; w[i] = w[i - 16] + (R(x, 7) ^ R(x, 18) ^ x >>> 3) + w[i - 7] + (R(y, 17) ^ R(y, 19) ^ y >>> 10) | 0; } const t1 = h + (R(e, 6) ^ R(e, 11) ^ R(e, 25)) + (e & f ^ ~e & g) + K[i] + w[i] | 0, t2 = (R(a, 2) ^ R(a, 13) ^ R(a, 22)) + (a & B ^ a & c ^ B & c) | 0; h = g; g = f; f = e; e = d + t1 | 0; d = c; c = B; B = a; a = t1 + t2 | 0; } [a, B, c, d, e, f, g, h].forEach((x, i) => { H[i] = H[i] + x | 0; }); }
    return H.map((x) => (x >>> 0).toString(16).padStart(8, '0')).join('');
  }
  verdict(want, hash) { const w = want.trim().toLowerCase().match(/[0-9a-f]{64}/), own = MC.Site.rel.sha; if (w) return w[0] === hash ? 'yes' : 'no'; return this.sample ? 'none' : own ? own === hash ? 'same' : 'other' : 'none'; }
  judge(want, hash) { const v = this.verdict(want, hash); MC.play({ yes: 'done', same: 'done', none: 'ok' }[v] || 'no', { pan: .3 }); }
  read = (f) => { if (!f) return; this.sample = false; MC.play('flip'); MC.play('data', { wait: .14 }); f.arrayBuffer().then((b) => this.sum(b, f.name)); };
  demo = () => { MC.play('data', { wait: .1 }); const t = 'Mecode'; this.sample = true; this.setState({ want: '' }); this.sum(new TextEncoder().encode(t).buffer, MC.Site.lang === 'en' ? 'example: the word “Mecode”' : 'пример: слово «Mecode»'); };

  renderVals() {
    const s = this.state, { Site } = MC, en = Site.lang === 'en', t = (ru, e) => (en ? e : ru), ids = ['lang', 'base', 'agents', 'look', 'tools', 'end'], id = ids[s.step];
    const T = [['Clay', '#262624', '#1f1e1d', '#30302e', '#faf9f5', '#e8957a', '#2a130a'], ['Orbit', '#12151f', '#0e111a', '#1c2030', '#f3f4fc', '#bbafff', '#171233'], ['Studio', '#13171b', '#101417', '#1b2126', '#eaf2ef', '#71debf', '#07251d'], ['Paper', '#faf9f5', '#eceadf', '#ffffff', '#212c27', '#286448', '#ffffff'], ['Focus', '#1a1614', '#141110', '#241e1b', '#f6efe8', '#f2a65f', '#2c1704'], ['Terminal', '#060a08', '#0b120e', '#0f1713', '#dbe9df', '#73c290', '#06210f']], th = T[s.look];
    const go = (step) => () => this.setState({ step }), names = [t('Язык', 'Language'), t('Основа', 'Basics'), t('Агенты', 'Agents'), t('Дизайн', 'Design'), t('Программы', 'Programs'), t('Итог', 'Summary')];
    const P = [['WebView2', t('Окно Mecode', 'The Mecode window')], [t('Git и Git Bash', 'Git and Git Bash'), t('Изменения файлов, команда агентов', 'File changes, agent team')], ['Node.js', t('Плагины для агентов', 'Plugins for agents')], ['Python', t('FreeHand и Code Mode', 'FreeHand and Code Mode')], ['uv', t('Плагины на Python', 'Python plugins')]];
    const set = (k, i, v) => this.setState((q) => ({ [k]: q[k].map((x, j) => (j === i ? v : x)) })), wait = (f, ms) => this.timers.push(setTimeout(f, MC.quiet.matches ? 0 : ms)), A = s.ag, ready = A.filter((x) => x === 4).length;
    const verdict = this.verdict(s.want, s.hash), ver = Site.rel.v;
    return {
      ...MC.base(this), spark: this.spark, d: { [s.d]: true }, fname: s.fname, hash: s.hash.replace(/(.{8})/g, '$1 ').trim(), want: s.want, typeHash: (e) => { const want = e.target.value; if (s.d === 'done' && want !== s.want) this.judge(want, s.hash); this.setState({ want }); }, pickFile: (e) => this.read(e.target.files[0]), demo: this.demo, again: () => this.setState({ d: 'none' }),
      hot: s.hot ? 1 : 0, over: (e) => { e.preventDefault(); if (!s.hot) this.setState({ hot: true }); }, leave: () => this.setState({ hot: false }), dropFile: (e) => { e.preventDefault(); this.setState({ hot: false }); this.read(e.dataTransfer.files[0]); },
      verdict: { yes: 'yes', same: 'yes', none: 'none' }[verdict] || 'no', verdictText: { same: t(`Совпадает с файлом из выпуска ${ver}.`, `It matches the file from release ${ver}.`), other: t(`Не совпадает с выпуском ${ver}. Если это другая версия, вставьте строку из её выпуска, иначе не запускайте файл.`, `It does not match release ${ver}. If this is another version, paste the line from its release, otherwise do not run the file.`), none: t('Это пример. Файл установщика страница сравнит с выпуском сама.', 'This is an example. The page compares an installer with the release by itself.'), yes: t('Совпадает. Файл тот самый.', 'They match. This is the right file.'), no: t('Не совпадает. Не запускайте этот файл.', 'They do not match. Do not run this file.') }[verdict],
      skinWiz: `--wp: ${th[1]}; --wn: ${th[2]}; --wr: ${th[3]}; --wt: ${th[4]}; --wa: ${th[5]}; --wi: ${th[6]}`, stepsL: names.map((name, i) => ({ name, mark: i < s.step ? '✓' : i + 1, on: i === s.step ? 1 : 0, go: go(i) })), p: { [id]: true }, first: s.step === 0, more: s.step < 5, prev: go(Math.max(0, s.step - 1)), fwd: go(Math.min(5, s.step + 1)),
      title: [t('На каком языке работать?', 'Which language do you prefer?'), t('Всё ли готово к работе?', 'Is everything ready?'), t('Кто будет работать?', 'Who will do the work?'), t('Как будет выглядеть Mecode?', 'How should Mecode look?'), t('Инструменты для работы', 'Tools for your work'), t('Готово', 'Done')][s.step],
      isRu: !en, isEn: en, ruOn: (e) => { if (en) this.turn(e, 'ru'); }, enOn: (e) => { if (!en) this.turn(e, 'en'); },
      progs: P.map(([name, what], i) => ({ name, what, s: ['no', 'yes', 'run'][s.base[i]], state: [t('нет', 'missing'), t('готово', 'ready'), t('ставится', 'installing')][s.base[i]] })), needs: s.base.includes(0) && !s.base.includes(2), install: () => { [2, 3, 4].forEach((i, n) => { wait(() => set('base', i, 2), n * 700); wait(() => { set('base', i, 1); MC.play('lamp', { i, gain: .8 }); }, n * 700 + 700); }); },
      ags: [['Claude Code', t('Агент Anthropic, работает с подпиской Claude', 'Anthropic’s agent, works with a Claude subscription')], ['Codex', t('Агент OpenAI, работает с подпиской ChatGPT', 'OpenAI’s agent, works with a ChatGPT subscription')]].map(([name, what], i) => ({ name, what, s: ['no', 'run', 'half', 'run', 'yes'][A[i]], label: [t('Установить', 'Install'), t('Ставится', 'Installing'), t('Войти', 'Sign in'), t('Жду браузер', 'Waiting'), t('Готово', 'Done')][A[i]], off: A[i] % 2 === 1 || A[i] === 4, act: () => { const v = A[i]; set('ag', i, v + 1); wait(() => { set('ag', i, v + 2); MC.play(v ? 'ok' : 'lamp', { base: 3 + i * 2 }); }, 1000); } })),
      looks: T.map((q, i) => ({ name: q[0], c: q[5], on: i === s.look, pick: () => { MC.play('note', { f: MC.sound && MC.sound.note(i + 3), gain: .6, wait: .03 }); this.setState({ look: i }); } })), tools: ['PowerShell 7', 'GitHub CLI', 'ripgrep', '7-Zip', 'Rustup', 'Go'].map((name, i) => ({ name, on: !!s.tools[i], flip: () => { MC.play(s.tools[i] ? 'off' : 'on', { i: i + 3, gain: .8 }); set('tools', i, s.tools[i] ? 0 : 1); } })),
      total: ready ? t(`Подключено агентов: ${ready}. Первая задача только читает файлы и ничего не меняет.`, `Agents connected: ${ready}. The first task only reads files and changes nothing.`) : t('Агентов пока нет. Вернитесь на шаг «Агенты» или подключите их позже.', 'No agents yet. Go back to the Agents step or connect them later.'),
    };
  }
}

return Component;
})();
LOGIC.Story = (() => {
class Component extends DCLogic {
  state = { step: 4, on: true, at: 0, copied: false };
  el = {};
  r = MC.refs(this, ['box', 'from', 'to', 'word', 'back', 'front', 'layers', 'wires']);
  timers = [];
  componentDidMount() {
    this.off = MC.join(this); this.still = MC.quiet.matches; const { box, word, layers, from } = this.el; this.undo = [];
    if (layers) { this.undo.push(MC.fit([layers], () => this.wires())); return; }
    this.cord = new MC.Cord((fast) => this.paint(fast)); this.cord.still = this.still; this.undo.push(MC.fit([box, word || from], () => this.lay()));
    if (word) { this.undo.push(MC.harp(this.cord, box)); if (!this.still) this.when(() => this.wrap()); } else if (!this.still) { this.setState({ step: 0 }); this.undo.push(MC.seen(from, () => this.when(() => this.go()), .2)); }
  }
  componentWillUnmount() { this.off(); this.off = null; this.undo.forEach((f) => f()); this.timers.forEach(clearTimeout); cancelAnimationFrame(this.raf); if (this.cord) this.cord.stop(); }
  onSite() { if (this.cord) { const s = MC.SKINS[MC.tintOn(this.props.page)]; if (this.cord.skin !== s) this.cord.dye(s); } else this.wires(); }
  later(f, ms) { this.timers.push(setTimeout(f, ms)); }
  when(f) { const go = () => (this.cord.p ? f() : this.later(go, 60)); MC.type.then(() => this.off && go()); }

  lay() {
    const { box, word, from, to } = this.el; if (!box || !box.offsetWidth) return; const w = box.offsetWidth; this.cord.skin = MC.SKINS[MC.tintOn(this.props.page)];
    if (word) { // провод вокруг слова «модель» и есть харнесс
      const fs = parseFloat(getComputedStyle(word).fontSize), k = fs / 162, look = MC.wind(box, word, { R: fs * .6, t: 19 * k, pre: 40 * k, Rf: 14 * k, mid: MC.Site.lang === 'en' ? .53 : .57 }); if (!look) return;
      this.cord.place([-120, look.cy + 40], [-1, 0], [w + 120, look.cy + 20], [1, 0], { ...look, t: 19 * k, body: 50 * k, slack: 1.12, K: 260, heavy: .5, floor: box.offsetHeight }); return;
    }
    const a = MC.at(box, from), b = MC.at(box, to), k = w < 700 ? .74 : 1; this.cord.place([a[0] + 4, a[1]], [-1, 0], [b[0], b[1] - 3], [0, 1], { turns: Math.max(8, Math.round(Math.hypot(b[0] - a[0], b[1] - a[1]) / 17 / k)), R: 17 * k, t: 8.6 * k, body: 38 * k, sag: 24, K: 330, floor: box.offsetHeight });
  }
  paint(fast) {
    const { box, back, front } = this.el, c = this.cord; if (!box || !front) return; const lag = fast ? c.lag : 0, [g, d] = MC.sheet(front, box, lag), z = back ? MC.sheet(back, box, lag)[0] : null;
    if (c.grow && c.grow.time < 0 && c.grow.k <= 0) { c.grow = null; this.bare = true; } if (this.bare) return; const ring = MC.RINGS[this.props.page === 'codex' ? 'violet' : 'coral'];
    c.draw(g, d, [back ? null : ring, ring], fast, z);
  }
  wrap() { const c = this.cord; this.bare = false; MC.play('wind', { n: c.look.marks.length, len: 1.5, gain: .8 }); c.sprout(1.5, () => c.pulse()); }
  flip = () => { const on = !this.state.on, c = this.cord; MC.play('lever', { on }); this.setState({ on }); if (!c.p) return; if (this.still) { this.bare = !on; c.wake(); return; } if (on) this.wrap(); else { c.head = null; c.grow = { k: 1, time: -.7 }; c.wake(); } };
  go = () => {
    this.timers.forEach(clearTimeout); this.timers = []; if (this.el.layers) return this.travel(); if (this.still) return this.setState({ step: 4 });
    this.setState({ step: 0 }); MC.play('run', { len: 1, from: 0, to: .6, base: 1, gain: .7 }); this.cord.pulse(() => [1, 2, 3, 4].forEach((step, i) => this.later(() => { this.setState({ step }); MC.play(step === 4 ? 'ok' : 'lamp', { i: step + 2, gain: .7, pan: .5 }); }, 350 + i * 850)));
  };
  travel() {
    if (this.still) { this.setState({ at: 7 }); return; } cancelAnimationFrame(this.raf); let was = 0, p = 0, last = -1; this.setState({ at: 1 }); MC.play('page', { page: 'news' });
    const step = (t) => { p += was ? Math.min(.05, (t - was) / 1000) / .85 : 0; was = t; const k = Math.min(6, Math.floor(p)); if (k !== last) { last = k; this.setState({ at: k + 1 }); MC.play(k === 6 ? 'ok' : 'lamp', { i: 3 + (k < 4 ? k : 6 - k), gain: .7, pan: .4 }); } this.head = p < 6 ? p : null; this.wires(); if (p < 6) this.raf = requestAnimationFrame(step); }; this.raf = requestAnimationFrame(step);
  }
  wires() {
    const { layers, wires } = this.el; if (!layers || !wires || !layers.offsetWidth) return; const [g, d] = MC.sheet(wires, layers), l = [...layers.querySelectorAll('.lplate')], h = this.head, now = MC.SKINS[MC.tintOn(this.props.page)].base, k = layers.offsetWidth < 460 ? .8 : 1;
    for (let i = 0; i < 3; i++) for (const back of [0, 1]) { const x = back ? .72 : .5, a = MC.at(layers, l[i], x, 1), b = MC.at(layers, l[i + 1], x, 0), p = [0, 1, 2, 3, 4].map((q) => [a[0], a[1] - 3 + (b[1] - a[1] + 6) * q / 4]), seg = back ? 5 - i : i, on = h != null && Math.floor(h) === seg, q = h - seg; MC.thread(g, p, { turns: 4.5, R: 13 * k, t: 6.4 * k, lean: .42, ramp: .12, color: now, dpr: d, head: on ? (back ? 1 - q : q) : null }); }
  }
  copy = () => { const say = () => { MC.play('ok', { pan: .4 }); this.setState({ copied: true }); this.later(() => this.setState({ copied: false }), 1800); }; if (navigator.clipboard) navigator.clipboard.writeText('cargo run --manifest-path desktop/Cargo.toml').then(say, () => {}); };

  renderVals() {
    const { step, on, at, copied } = this.state, en = MC.Site.lang === 'en', t = (ru, e) => (en ? e : ru), page = this.props.page;
    const plan = page === 'codex' ? [t('Посмотреть стартовый экран', 'Look at the start screen'), t('Нарисовать закат', 'Draw the sunset'), t('Поставить картинку на экран', 'Put the picture on the screen'), t('Проверить сборку', 'Check the build')] : [t('Найти, где считаются скидки', 'Find where discounts are calculated'), t('Исправить округление', 'Fix the rounding'), t('Добавить тесты на граничные суммы', 'Add tests for edge amounts'), t('Прогнать все тесты', 'Run all tests')];
    const lit = at ? [0, 1, 2, 3, 2, 1, 0][at - 1] : -1;
    return {
      ...MC.base(this), plan: plan.map((text, i) => ({ text, s: i < step ? 'ok' : i === step ? 'now' : 'wait' })), ready: step >= 4 ? 1 : 0, led: step >= 4 ? 'oklch(.76 .16 152)' : '#e8957a', go: this.go, on, off: !on, flip: this.flip,
      at: { a0: lit === 0 ? 1 : 0, a1: lit === 1 ? 1 : 0, a2: lit === 2 ? 1 : 0, a3: lit === 3 ? 1 : 0 },
      trail: [t('и проследить, как оно дойдёт до агента', 'and watch how it reaches the agent'), t('Вы пишете «@claude, проверь чек».', 'You write “@claude, check the receipt”.'), t('Сервер на этом же компьютере принимает его.', 'The server on the same computer takes it.'), t('Ядро ставит ход в очередь и собирает контекст.', 'The core queues the turn and collects the context.'), t('Агент работает в папке проекта.', 'The agent works in the project folder.'), t('Ядро записывает ответ в чат на диске.', 'The core saves the answer to the chat on disk.'), t('Сервер передаёт его окну.', 'The server passes it to the window.'), t('Ответ и изменения Git видны в чате.', 'The answer and Git changes are in the chat.')][at],
      shot: '/mecode/' + (en ? 'img/plan-en.webp' : MC.rel().soon ? 'plan-0.13.webp' : 'img/plan.webp'), copy: this.copy, copied, fresh: !copied, w: { go: t('Показать ещё раз', 'Show it again'), lever: t('С харнессом', 'With a harness') },
    };
  }
}

return Component;
})();
LOGIC.Privacy = (() => {
class Component extends DCLogic {
  el = {};
  r = MC.refs(this, ['box']);
  componentDidMount() { this.off = MC.join(this); }
  componentWillUnmount() { this.off(); }
  renderVals() { return MC.base(this); }
}

return Component;
})();
LOGIC.Lost = (() => {
class Component extends DCLogic {
  state = { near: false };
  el = {};
  r = MC.refs(this, ['box', 'word', 'back', 'front', 'home', 'sock', 'plug']);
  componentDidMount() { this.off = MC.join(this); this.cord = new MC.Cord((fast) => this.paint(fast)); this.cord.still = MC.quiet.matches; this.cord.thud = (v) => MC.play('drop', { v, pan: .7 }); MC.play('lost', { wait: .55, pan: 0 }); this.unfit = MC.fit([this.el.box, this.el.word], () => this.lay()); this.mute = MC.harp(this.cord, this.el.box); }
  componentWillUnmount() { MC.hum('dial', 0, 0); this.off(); this.unfit(); this.mute(); this.cord.stop(); }
  onSite() { this.cord.dye(MC.SKINS[MC.tintOn('lost')]); }
  lay() {
    const { box, word, sock } = this.el; if (!box || !box.offsetWidth) return; const fs = parseFloat(getComputedStyle(word).fontSize), k = fs / 330, b = MC.at(box, sock), look = MC.wind(box, word, { R: fs * .52, t: 30 * k, pre: 90 * k, Rf: 20 * k, mid: .5, lean: .24 }); if (!look) return;
    this.cord.skin = MC.SKINS[MC.tintOn('lost')]; const first = !this.cord.p; this.cord.place([-90, look.cy - 60], MC.unit([-1, -.2]), [b[0], b[1] + 4], [0, -1], { ...look, t: 30 * k, body: Math.max(40, 62 * k), slack: 1.1, K: 240, heavy: .8, floor: box.offsetHeight - 34, wall: [70, box.offsetWidth - 110] });
    if (first) { this.cord.release(false); if (this.cord.still) this.cord.wake(); }
  }
  paint(fast) { const { box, back, front, plug } = this.el, c = this.cord; if (!box || !front) return; const lag = fast ? c.lag : 0, [g, d] = MC.sheet(front, box, lag), [z] = MC.sheet(back, box, lag); c.draw(g, d, [null, MC.RINGS.coral], fast, z); const m = c.look.body / 2 + 4; if (plug) plug.style.transform = `translate(${c.tip[0] - c.dir[0] * m}px, ${c.tip[1] - c.dir[1] * m}px) rotate(${Math.atan2(c.dir[0], -c.dir[1])}rad)`; }
  point(e) { return MC.local(this.el.box, e.clientX, e.clientY); }
  gap(p) { return Math.hypot(p[0] - this.cord.b[0], p[1] - this.cord.b[1]); }
  grab = (e) => { e.preventDefault(); e.currentTarget.setPointerCapture(e.pointerId); const m = this.point(e), t = this.cord.tip; this.d = [t[0] - m[0], t[1] - m[1]]; this.from = m; MC.play('out'); MC.hum('dial', 0, 1, { keep: 60000 }); this.cord.release(true); };
  drag = (e) => { if (!this.d) return; const m = this.point(e), c = this.cord, far = this.gap(c.tip); c.tip = [m[0] + this.d[0], m[1] + this.d[1]]; const w = this.was || m; MC.hum('stretch', far / 900, Math.hypot(m[0] - w[0], m[1] - w[1]) / 26); this.was = m; const z = c.p[c.n - 3], q = c.base(c.tip, c.dir), want = far < 150 ? c.db : MC.unit([q[0] - z[0], q[1] - z[1]]); c.dir = MC.unit([c.dir[0] + (want[0] - c.dir[0]) * .2, c.dir[1] + (want[1] - c.dir[1]) * .2]); c.wake(); if ((far < 100) !== this.state.near) this.setState({ near: far < 100 }); };
  drop = (e) => { if (!this.d) return; const m = this.point(e), tap = Math.hypot(m[0] - this.from[0], m[1] - this.from[1]) < 6; this.d = this.was = null; MC.hum('dial', 0, 0); this.cord.held = false; if (tap || this.gap(this.cord.tip) < 100) this.leave(); else this.cord.wake(); };
  key = (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); this.leave(); } };
  leave() { this.cord.plugIn(.5, 40, () => { MC.play('in'); MC.play('run', { len: 1.2, base: 0, gain: .8, wait: .12 }); this.setState({ near: false }); const go = () => this.el.home && this.el.home.click(); if (this.cord.still) go(); else this.cord.pulse(go); }); }
  renderVals() { const en = MC.Site.lang === 'en'; return { ...MC.base(this), near: this.state.near ? 1 : 0, grab: this.grab, drag: this.drag, drop: this.drop, key: this.key, w: { plug: en ? 'Plug the cord into the Go home button' : 'Воткнуть провод в кнопку «На главную»' } }; }
}

return Component;
})();
LOGIC.Top = (() => {
class Component extends DCLogic {
  state = { open: false, hop: '0', float: false };
  el = {};
  r = MC.refs(this, ['nav', 'plug']);
  componentDidMount() { this.page = this.props.page; this.off = MC.join(this); this.unfit = MC.fit([this.el.nav], () => this.seat()); this.seat(); this.y = 0;
    this.roll = () => { const y = window.scrollY, up = y < this.y - 4, down = y > this.y + 4; if (up || down) this.y = y; const float = y > 420 && (up || this.state.float && !down); if (float !== this.state.float) this.setState({ float, open: false }); }; addEventListener('scroll', this.roll, { passive: true }); }
  componentDidUpdate() { this.seat(); if (this.page !== this.props.page) { this.page = this.props.page; if (this.state.open || this.state.float) this.setState({ open: false, float: false }); this.y = 0; } }
  componentWillUnmount() { this.off(); this.unfit(); clearTimeout(this.t); removeEventListener('scroll', this.roll); }
  seat() {
    const { nav, plug } = this.el, a = nav && nav.querySelector('[aria-current=page]'); if (!nav || !plug || !a || !a.offsetParent) return;
    const x = a.offsetLeft + a.offsetWidth / 2; if (x === this.x) return;
    const was = this.x; this.x = x; plug.style.setProperty('--x', x + 'px');
    if (was != null && !MC.quiet.matches && this.lang === MC.Site.lang) { this.setState({ hop: x > was ? '1' : '2' }); clearTimeout(this.t); this.t = setTimeout(() => this.setState({ hop: '0' }), 600); }
    this.lang = MC.Site.lang;
  }
  renderVals() {
    const page = this.props.page || 'home', { Site } = MC, en = Site.lang === 'en', open = this.state.open, b = MC.base(this), skin = MC.SKINS[MC.tintOn(page)].base, file = page === 'download';
    return {
      ...b, page, open, float: this.state.float ? 1 : 0, hop: this.state.hop, cord: MC.css(skin), sound: Site.sound, mute: !Site.sound, inkOpen: open ? 'color: #fafaf8; z-index: 2' : '',
      cur: { [page]: 'page' }, seated: ['board', 'modes', 'why', 'agents', 'news'].includes(page) ? 1 : 0,
      menu: () => { this.setState({ open: !open }); },
      get: file ? b.rel.url : MC.link('download'), // на самой странице «Скачать» кнопка отдаёт файл, а не ведёт сюда же
      other: MC.link(page, en ? 'ru' : 'en'), otherLang: en ? 'ru' : 'en', hush: () => MC.speak(!Site.sound),
      w: en ? { nav: 'Pages', lang: 'Русская версия', sound: Site.sound ? 'Turn off sound' : 'Turn on sound', menu: 'Menu', get: file ? `Mecode ${b.rel.v}, ${b.rel.mb}` : null } : { nav: 'Страницы', lang: 'English version', sound: Site.sound ? 'Выключить звук' : 'Включить звук', menu: 'Меню', get: file ? `Mecode ${b.rel.v}, ${b.rel.mb}` : null },
    };
  }
}

return Component;
})();
LOGIC.Foot = (() => {
class Component extends DCLogic {
  el = {};
  r = MC.refs(this, ['start', 'startCanvas', 'goal', 'next', 'nextCanvas', 'hole']);
  componentDidMount() {
    this.off = MC.join(this); this.undo = [];
    this.tail = new MC.Cord((fast) => this.paint(this.tail, 'startCanvas', 'start', 'amber', fast)); this.pull = new MC.Cord((fast) => this.paint(this.pull, 'nextCanvas', 'next', this.ground(), fast));
    this.wire();
  }
  componentDidUpdate(was) { if ((was.page || 'home') !== (this.props.page || 'home')) this.wire(); }
  componentWillUnmount() { this.off(); this.undo.forEach((f) => f()); this.tail.stop(); this.pull.stop(); }
  onSite() { this.tail.dye(MC.SKINS[MC.tintOn('amber')]); this.pull.dye(MC.SKINS[MC.tintOn(this.ground())]); }
  ground() { const n = this.after(); return { why: 'paper', codex: 'modes', harness: 'home', about: 'news' }[n] || n; }
  after() { return { board: 'modes', modes: 'why', why: 'agents', agents: 'news', news: 'download', download: 'board', lost: 'board', claude: 'codex', codex: 'harness', harness: 'about', about: 'download', privacy: 'download' }[this.props.page] || null; }
  wire() {
    this.undo.forEach((f) => f()); this.undo = []; this.tail.stop(); this.pull.stop();
    const { start, goal, next } = this.el; for (const c of [this.tail, this.pull]) { c.still = MC.quiet.matches; c.skin = null; }
    if (start) { this.undo.push(MC.fit([start, goal], () => this.layStart())); this.undo.push(MC.seen(goal, () => this.arrive(), .6)); }
    if (next) this.undo.push(MC.fit([next], () => this.layNext()));
  }
  layStart() {
    const { start, goal } = this.el; if (!start || !goal || !start.offsetWidth) return;
    const w = start.offsetWidth, h = start.offsetHeight, tall = w <= 860, b = MC.at(start, goal, tall ? .5 : 0, tall ? 0 : .5); this.tail.skin = MC.SKINS[MC.tintOn('amber')];
    if (tall) this.tail.place([w + 90, b[1] - 176], MC.unit([1, -.2]), [b[0], b[1] - 6], [0, 1], { turns: 13, R: 24, t: 12, body: 44, sag: 30, K: 330, floor: h });
    else this.tail.place([-120, b[1] - 62], MC.unit([-1, -.2]), [b[0] - 6, b[1]], [1, 0], { turns: Math.max(9, b[0] / 35), R: 34, t: 16.5, body: 56, sag: 46, floor: h });
    if (!this.came && !this.tail.still && start.getBoundingClientRect().top > innerHeight * .7) { this.tail.free = true; this.tail.held = true; this.tail.tip = tall ? [b[0] + 60, b[1] - 90] : [b[0] - 190, b[1] + 26]; this.tail.wake(); }
  }
  arrive() { this.came = true; if (this.tail.p && this.tail.free) this.tail.plugIn(.7, 26, () => { MC.play('in', { x: this.el.goal ? this.el.goal.getBoundingClientRect().left : null, gain: .85 }); this.spark(); }); }
  spark = () => { const c = this.tail; if (!c.still && c.p && c.head == null && !c.free) { MC.play('run', { len: 1.25, from: -1, to: .4, base: 2, gain: .55 }); c.pulse(); } };
  layNext() {
    const { next, hole } = this.el; if (!next || !next.offsetWidth) return;
    const w = next.offsetWidth, h = next.offsetHeight, q = MC.at(next, hole), k = w < 700 ? .72 : 1; this.home = q; this.pull.skin = MC.SKINS[MC.tintOn(this.ground())];
    this.pull.place([q[0] - 30, -90], [0, -1], [q[0], q[1] - (w < 700 ? 40 : 74) - 8 * k], [0, 1], { turns: 9, R: 24 * k, t: 13 * k, body: 50 * k, sag: 40, K: 420, floor: h + 200 });
  }
  dip(d) { const c = this.pull; if (!c.p || !this.home) return; c.b = [this.home[0], this.home[1] - d]; c.plugIn(.32, 0); }
  lean = (e) => { if (this.near) return; this.near = true; if (this.loud = !e || e.type === 'focus' || !!(e.movementX || e.movementY)) MC.play('in', { size: .5, gain: .5 }); this.dip(4); };
  away = () => { if (this.near && this.loud) MC.play('out', { size: .4, gain: .4 }); this.near = false; this.dip(this.el.next && this.el.next.offsetWidth < 700 ? 46 : 82); };
  paint(c, cv, box, ground, fast) { const e = this.el[cv], b = this.el[box]; if (!e || !b || !c.p) return; const [g, d] = MC.sheet(e, b, fast ? c.lag : 0); c.draw(g, d, [null, MC.RINGS.teal], fast); }
  renderVals() {
    const { Site } = MC, page = this.props.page || 'home', en = Site.lang === 'en', n = this.after(), b = MC.base(this), now = MC.tintOn(page);
    const names = en ? { ivory: 'Ivory', graphite: 'Graphite', amber: 'Amber', teal: 'Teal', violet: 'Violet', coral: 'Coral' } : { ivory: 'Белый', graphite: 'Чёрный', amber: 'Жёлтый', teal: 'Бирюзовый', violet: 'Сиреневый', coral: 'Коралловый' };
    return {
      ...b, page, finale: !n, band: !!n, n: { [n]: true }, nextHref: n ? MC.link(n) : '',
      nextColor: n ? { board: '#262c30', modes: 'var(--violet)', why: '#fafaf8', agents: 'var(--coral)', news: 'var(--green)', download: 'var(--amber)', codex: 'var(--violet)', harness: 'var(--teal)', about: 'var(--green)' }[n] : '', nextInk: n === 'board' ? '#fafaf8' : '#14171a',
      sound: Site.sound, ear: () => MC.speak(!Site.sound), vol: Site.sound ? Math.round(Site.vol * 100) : 0,
      loud: (e) => { const v = +e.target.value / 100; if (v && !Site.sound) { Site.set({ sound: true, vol: v }); MC.play('on', { i: 5 }); } else if (!v) { MC.play('off'); Site.set({ sound: false }); } else { Site.set({ vol: v }); MC.play('tick', { n: v }); } },
      spark: this.spark, lean: this.lean, away: this.away,
      spools: Object.keys(names).map((k, i) => ({ name: names[k], color: MC.css(MC.SKINS[k].base), on: k === now, pick: () => { MC.play('dye', { i: i + 2 }); Site.set({ tint: k }); } })),
      w: en ? { more: 'More', loud: 'Volume', cord: 'Cord color', pages: 'Pages', project: 'Project', guideHref: 'https://github.com/Durruz/mecode/blob/main/docs/en/USER-GUIDE.md' } : { more: 'Подробнее', loud: 'Громкость', cord: 'Цвет провода', pages: 'Страницы', project: 'Проект', guideHref: 'https://github.com/Durruz/mecode/blob/main/docs/USER-GUIDE.md' },
    };
  }
}

return Component;
})();
LOGIC.Playground = (() => {
class Component extends DCLogic {
  state = { wires: ['note>claude', 'claude>codex'], z: 1, step: 0, got: {}, fresh: {}, toast: '', hint: true, talk: false, t: 0, mini: false, wide: true, back: 0, hot: '' };
  el = {};
  r = MC.refs(this, ['stage', 'plane', 'cv', 'note', 'site', 'claude', 'codex', 'talk']);
  c = { note: [0, 0, 236], site: [0, 0, 236], claude: [0, 0, 356], codex: [0, 0, 368], talk: [0, 0, 340] };
  view = { z: 1, x: 0, y: 0 }; w = new Map(); pillEl = {}; past = []; seen = new Set(); timers = [];
  tone = { note: [226, 172, 66], site: [150, 160, 168], claude: [64, 178, 192], codex: [160, 118, 226], talk: [92, 190, 130] };
  componentDidMount() { this.off = MC.join(this); this.unfit = MC.fit([this.el.stage], () => this.lay()); this.lay(); }
  componentDidUpdate() { this.sync(); if (this.state.talk && this.fresh) { this.fresh = false; this.lay(true); } }
  componentWillUnmount() { this.off(); this.unfit(); cancelAnimationFrame(this.raf); this.raf = -1; this.timers.forEach(clearTimeout); clearTimeout(this.tt); }
  later(f, ms) { this.timers.push(setTimeout(f, MC.quiet.matches ? 0 : ms)); }
  plan() {
    const W = this.el.stage.offsetWidth, talk = this.state.talk, mini = W < 680;
    if (mini) { const s = (W - 16) / 3; return { mini, z: 1, x: 0, y: 0, note: [0, 24, s], claude: [s + 8, 24, s], site: [2 * (s + 8), 24, s], codex: [0, 236, W], talk: [0, 236, W] }; }
    const z = (W >= 1200 ? 1 : W >= 1000 ? .88 : W >= 820 ? .76 : .64) * (talk ? .8 : 1), V = W / z, a = 236, b = 356, d = 368, t = 340, free = (V - a - b - d - (talk ? t : 0)) / (talk ? 3 : 2);
    const drop = talk ? (this.el.stage.offsetHeight * (1 - z)) * .42 : 0;
    return { mini, z, x: 0, y: drop, note: [0, 116, a], site: [MC.clamp(free - 30, 0, 150), 366, a], claude: [a + free, 150, b], codex: [a + b + free * 2, 116, d], talk: [a + b + d + free * 3, 190, t] };
  }
  lay(soft) {
    const s = this.el.stage; if (!s || !s.offsetWidth) return; const W = s.offsetWidth; if (!soft && this.W === W) return this.wake(); this.W = W;
    const p = this.plan(); this.goal = p; this.setState({ mini: p.mini, wide: !p.mini, z: p.z });
    if (soft && !MC.quiet.matches && this.ready) this.glide(p); else { for (const k in this.c) this.c[k] = p[k].slice(); this.view = { z: p.z, x: p.x, y: p.y }; }
    this.ready = true; this.sync(); this.wake();
  }
  glide(p) { this.move_ = { k: 0, a: JSON.parse(JSON.stringify({ c: this.c, v: this.view })), b: p }; this.wake(); }
  sync() {
    for (const k of this.state.wires) if (!this.w.has(k)) { const [f, t] = k.split('>'), a = this.at(f), n = 14, from = this.last && this.last.f === f ? this.last.p : null; this.last = null; this.w.set(k, { f, t, set: !this.shown, p: from || Array.from({ length: n + 1 }, () => a.slice()), v: Array.from({ length: n + 1 }, () => [0, 0]), head: null }); this.wake(); }
    for (const k of [...this.w.keys()]) if (k !== 'hand' && !this.state.wires.includes(k)) { this.w.delete(k); this.wake(); }
  }
  at(id) { const c = this.c[id], v = this.view, low = this.state.mini && id !== 'codex' && id !== 'talk' ? 112 : 0; return [(c[0] + c[2] / 2) * v.z + v.x, (c[1] + low) * v.z + v.y]; }
  wake() { this.calm = 0; if (!this.raf) { this.t0 = 0; this.raf = requestAnimationFrame((t) => this.tick(t)); } }
  tick(t) {
    this.raf = 0; const { stage, cv, plane } = this.el; if (!stage || !cv) return;
    const dt = Math.min(.034, this.t0 ? (t - this.t0) / 1000 : .016); this.t0 = t; const m = this.move_, still = MC.quiet.matches; let e = 0;
    if (m) { m.k = Math.min(1, m.k + dt / .62); const k = 1 - (1 - m.k) ** 3; for (const id in this.c) this.c[id] = this.c[id].map((_, i) => m.a.c[id][i] + (m.b[id][i] - m.a.c[id][i]) * k); this.view = { z: m.a.v.z + (m.b.z - m.a.v.z) * k, x: m.a.v.x + (m.b.x - m.a.v.x) * k, y: m.a.v.y + (m.b.y - m.a.v.y) * k }; e = 99; if (m.k === 1) this.move_ = null; }
    plane.style.transform = `translate(${this.view.x}px, ${this.view.y}px) scale(${this.view.z})`;
    for (const id in this.c) { const q = this.el[id]; if (q) { q.style.transform = `translate(${this.c[id][0]}px, ${this.c[id][1]}px)`; q.style.width = this.c[id][2] + 'px'; } }
    const [g, d] = MC.sheet(cv, stage), z = Math.max(.62, this.view.z);
    for (const [key, w] of this.w) {
      const A = this.at(w.f), B = key === 'hand' ? this.hand : this.at(w.t), n = w.p.length - 1, far = Math.hypot(B[0] - A[0], B[1] - A[1]), h = key === 'hand' ? Math.min(70, far * .24) : MC.clamp(34 + far * .15, 40, 104) * (this.state.mini ? .72 : 1), low = Math.min(A[1], B[1]);
      const mini = this.state.mini, over = mini && key !== 'hand' && (w.t === 'codex' || w.t === 'talk');
      const spot = (i) => { const k = i / n, q = Math.sin(Math.PI * k) ** .8; if (over) return [A[0] + (B[0] - A[0]) * k * k * (3 - 2 * k), A[1] + (B[1] - A[1]) * k]; if (mini) return [A[0] + (B[0] - A[0]) * k, A[1] + (B[1] - A[1]) * k + 34 * q]; return [A[0] + (B[0] - A[0]) * (k * .8 + .2 * (k * k * (3 - 2 * k))), (A[1] + (B[1] - A[1]) * k) * (1 - q) + (low - h) * q]; };
      if (w.set) { for (let i = 0; i <= n; i++) w.p[i] = spot(i); w.set = false; }
      for (let s = 0; s < (still ? 1 : 3); s++) for (let i = 0; i <= n; i++) {
        const o = spot(i), p = w.p[i], v = w.v[i]; if (!i || i === n || still) { w.p[i] = i ? i === n ? B.slice() : o : A.slice(); continue; }
        for (const j of [0, 1]) { v[j] += ((o[j] - p[j]) * 210 + ((w.p[i - 1][j] + w.p[i + 1][j]) / 2 - p[j]) * 520) * dt / 3; v[j] *= Math.exp(-7.5 * dt / 3); p[j] += v[j] * dt / 3; } e = Math.max(e, Math.abs(v[0]) + Math.abs(v[1]));
      }
      if (w.head != null) { w.head += dt / .8; e = 99; if (w.head > 1.1) { w.head = null; const q = w.done; w.done = null; if (q) q(); } }
      const len = w.p.reduce((s, q, i) => s + (i ? Math.hypot(q[0] - w.p[i - 1][0], q[1] - w.p[i - 1][1]) : 0), 0);
      MC.thread(g, w.p, { turns: Math.max(4, Math.round(len / (15 * z))), R: 7.4 * z, t: 4.6 * z, lean: .4, color: this.tone[w.f], head: w.head, dpr: d, ramp: .05 });
      const c = MC.css(this.tone[w.f]); for (const q of [A, B]) { g.beginPath(); g.arc(q[0], q[1], 6 * z, 0, 7); g.fillStyle = '#101214'; g.fill(); g.beginPath(); g.arc(q[0], q[1], 4 * z, 0, 7); g.fillStyle = c; g.fill(); }
      if (key === 'hand') { const u = MC.unit([B[0] - w.p[n - 2][0], B[1] - w.p[n - 2][1]]); MC.jack(g, [B[0] + u[0] * 14, B[1] + u[1] * 14], u, 25, this.tone[w.f], true); }
      const pill = this.pillEl[key]; if (pill) { const q = w.p[n >> 1]; pill.style.transform = `translate(${q[0]}px, ${q[1]}px) translate(-50%, -50%)`; }
    }
    this.shown = true; this.calm = e < 1.2 && !this.w.has('hand') && !this.held ? this.calm + 1 : 0; if (this.calm < 12) this.raf = requestAnimationFrame((q) => this.tick(q));
  }
  save() { this.past.push({ c: JSON.parse(JSON.stringify(this.c)), v: { ...this.view }, wires: this.state.wires.slice(), talk: this.state.talk }); if (this.past.length > 30) this.past.shift(); this.setState({ back: this.past.length }); }
  undo = () => { const s = this.past.pop(); if (!s) return; MC.play('undo', { wait: .03 }); this.setState({ wires: s.wires, talk: s.talk, back: this.past.length, z: s.v.z }); const p = { ...s.v }; for (const k in s.c) p[k] = s.c[k]; if (MC.quiet.matches) { this.c = s.c; this.view = s.v; this.wake(); } else this.glide(p); };
  tidy = () => { MC.play('deal', { wait: .05 }); this.save(); this.lay(true); };
  zoom(k) { const s = this.el.stage, v = this.view, z = MC.clamp(Math.round(v.z * k * 100) / 100, .4, 1.25), cx = s.offsetWidth / 2, cy = s.offsetHeight / 2, r = z / v.z; MC.play('zoom', { up: k > 1 }); this.setState({ z }); const p = { z, x: cx - (cx - v.x) * r, y: cy - (cy - v.y) * r }; for (const id in this.c) p[id] = this.c[id].slice(); if (MC.quiet.matches) { this.view = { z: p.z, x: p.x, y: p.y }; this.wake(); } else this.glide(p); }
  say(toast) { MC.play('deny'); clearTimeout(this.tt); this.setState({ toast }); this.tt = setTimeout(() => this.setState({ toast: '' }), 3600); }
  link(f, t) {
    const en = MC.Site.lang === 'en', key = f + '>' + t;
    if (t === 'note' || t === 'site') { this.say(en ? 'A wire has to lead to a chat: notes and sites take no requests.' : 'Провод ведёт в чат: заметка и сайт запросов не получают.'); return; }
    if (this.state.wires.includes(key)) { this.say(en ? 'This wire already exists.' : 'Такой провод уже есть.'); return; }
    this.save(); MC.play('in', { size: .35 }); this.setState((s) => ({ wires: [...s.wires, key], hint: false }));
  }
  cut(key) { return () => { this.save(); MC.play('cut'); this.setState((s) => ({ wires: s.wires.filter((k) => k !== key) })); }; }
  tapPort = (e) => { if (e.detail) return; const f = e.currentTarget.dataset.from, t = f === 'codex' ? 'claude' : 'codex', key = f + '>' + t; if (this.state.wires.includes(key)) this.cut(key)(); else this.link(f, t); };
  point(e) { return MC.local(this.el.stage, e.clientX, e.clientY); }
  take = (e) => { if (e.button || this.state.mini) return; e.stopPropagation(); const id = e.currentTarget.dataset.card; MC.play('lift'); this.save(); this.el.stage.setPointerCapture(e.pointerId); this.held = { id, from: this.point(e), was: this.c[id].slice() }; this.move_ = null; for (const k in this.c) if (this.el[k]) this.el[k].style.zIndex = k === id ? 2 : 1; };
  pull = (e) => { if (e.button) return; e.preventDefault(); e.stopPropagation(); const f = e.currentTarget.dataset.from; this.el.stage.setPointerCapture(e.pointerId); this.hand = this.point(e); this.handAt = this.hand; const a = this.at(f); this.w.set('hand', { f, t: null, p: Array.from({ length: 15 }, () => a.slice()), v: Array.from({ length: 15 }, () => [0, 0]), head: null }); MC.play('out', { size: .3, gain: .8 }); this.wake(); };
  panDown = (e) => { if (e.button || e.pointerType === 'touch' || this.state.mini || e.target.closest('button, .bcard')) return; this.el.stage.setPointerCapture(e.pointerId); this.pan = { from: this.point(e), x: this.view.x, y: this.view.y }; this.move_ = null; };
  under(e) { for (const id of ['talk', 'codex', 'claude', 'site', 'note']) { const q = this.el[id]; if (!q) continue; const b = q.getBoundingClientRect(); if (e.clientX >= b.left && e.clientX <= b.right && e.clientY >= b.top - 18 && e.clientY <= b.bottom) return id; } return ''; }
  move = (e) => {
    const m = this.point(e);
    if (this.w.has('hand')) { const w = this.hand; this.hand = m; MC.hum('stretch', .35 + Math.hypot(m[0] - this.handAt[0], m[1] - this.handAt[1]) / 1400, Math.hypot(m[0] - w[0], m[1] - w[1]) / 34); const id = this.under(e), f = this.w.get('hand').f, hot = id && id !== f && (id === 'claude' || id === 'codex') ? id : ''; if (hot !== this.state.hot) this.setState({ hot }); this.wake(); }
    else if (this.held) { const h = this.held, z = this.view.z, W = this.el.stage.offsetWidth / z, H = this.el.stage.offsetHeight / z; this.c[h.id] = [MC.clamp(h.was[0] + (m[0] - h.from[0]) / z, -h.was[2] * .5, W - h.was[2] * .5), MC.clamp(h.was[1] + (m[1] - h.from[1]) / z, 20, H - 90), h.was[2]]; this.wake(); }
    else if (this.pan) { this.view.x = this.pan.x + m[0] - this.pan.from[0]; this.view.y = this.pan.y + m[1] - this.pan.from[1]; this.wake(); }
  };
  up = (e) => {
    if (this.w.has('hand')) {
      const f = this.w.get('hand').f, id = this.under(e), tap = Math.hypot(this.hand[0] - this.handAt[0], this.hand[1] - this.handAt[1]) < 6; this.last = this.w.get('hand'); this.w.delete('hand'); this.setState({ hot: '' });
      if (tap) { const t = f === 'codex' ? 'claude' : 'codex', key = f + '>' + t; if (this.state.wires.includes(key)) this.cut(key)(); else this.link(f, t); } else if (id && id !== f) this.link(f, id); else MC.play('pluck', { v: .6 }); this.wake();
    }
    if (this.held) MC.play('set', { v: .7 }); this.held = this.pan = null;
  };
  run(keys, done) { const list = keys.map((k) => this.w.get(k)).filter(Boolean); if (!list.length || MC.quiet.matches) return done(); let n = list.length; const wide = this.el.stage.offsetWidth; keys.forEach((k, i) => { const w = this.w.get(k); if (w) MC.play('run', { i, len: .95, at: [0, .3, .6], base: { note: 0, claude: 2, site: 4, codex: 1, talk: 3 }[w.f], from: this.at(w.f)[0] / wide * 2 - 1, to: this.at(w.t)[0] / wide * 2 - 1, gain: .85, wait: i * .04 }); }); for (const w of list) { w.head = -.08; w.done = () => { if (!--n) done(); }; } this.wake(); }
  send = () => {
    this.timers.forEach(clearTimeout); this.timers = [];
    const into = this.state.wires.filter((k) => k.endsWith('>codex')), got = Object.fromEntries(into.map((k) => [k.split('>')[0], true])), news = Object.keys(got).filter((k) => !this.seen.has(k));
    this.setState({ step: 1, got: {}, fresh: {}, kind: '' });
    if (!into.length) { this.later(() => MC.play('no'), 690); this.later(() => this.setState({ step: 4, kind: 'none' }), 700); return; }
    if (!news.length) { this.later(() => MC.play('deny'), 690); this.later(() => this.setState({ step: 4, kind: 'same' }), 700); return; }
    this.run(news.map((k) => k + '>codex'), () => { const f = Object.fromEntries(news.map((k) => [k, true])); this.setState({ step: 2, got: f }); if (!MC.quiet.matches) for (const t of [120, 230, 350, 520, 610, 740, 900, 1010]) this.later(() => MC.play('type', { i: 1, pan: .6 }), t); this.later(() => { news.forEach((k) => this.seen.add(k)); this.setState({ step: 4, kind: 'yes', fresh: f }); MC.play('ok', { pan: .6, base: 4 + news.length }); }, 1300); });
  };
  discuss = () => {
    this.save(); this.timers.forEach(clearTimeout); this.timers = [];
    if (this.state.talk) { MC.play('out', { size: .5, wait: .04 }); this.setState((s) => ({ talk: false, t: 0, wires: s.wires.filter((k) => !k.includes('talk')) }), () => this.lay(true)); return; }
    [0, 1, 2].forEach((i) => MC.play('in', { i, size: .3, wait: .05 + i * .1, pan: -.6 + i * .5, gain: .8 })); this.fresh = true; this.setState((s) => ({ talk: true, t: 0, wires: [...s.wires, 'note>talk', 'claude>talk', 'codex>talk'] }));
    this.later(() => this.run(['note>talk', 'claude>talk', 'codex>talk'], () => { this.later(() => { this.setState({ t: 1 }); MC.play('ok', { base: 0, gain: .8 }); }, 500); this.later(() => { this.setState({ t: 2 }); MC.play('ok', { base: 3 }); }, 1400); }), 900);
  };
  renderVals() {
    const s = this.state, en = MC.Site.lang === 'en', yes = s.step === 4 && s.kind === 'yes', what = en ? { note: 'note text', site: 'site address', claude: 'last answer', codex: 'last answer', talk: 'last answer' } : { note: 'текст заметки', site: 'адрес сайта', claude: 'последний ответ', codex: 'последний ответ', talk: 'последний ответ' };
    const cards = en ? { note: 'Page plan', site: 'site', claude: '3D planet', codex: 'Review', talk: 'Discussion' } : { note: 'План страницы', site: 'сайт', claude: '3D‑планета', codex: 'Проверка', talk: 'Обсуждение' };
    const crowd = s.mini;
    return {
      ...MC.base(this), box: this.props.inside ? '' : 'padding: 24px var(--pad) 40px; background: var(--dark)', far: s.z < .66 && !s.mini ? 1 : 0, mini: s.mini ? 1 : 0, wide: s.wide, hint: s.hint && !s.mini && !s.talk, talk: s.talk, toast: s.toast, percent: Math.round(s.z * 100) + ' %', noUndo: !s.back,
      idle: s.step === 0, asked: s.step > 0, g1: s.step >= 2 && Object.keys(s.got).length > 0, gClaude: s.got.claude, gNote: s.got.note, gSite: s.got.site, think: s.step === 2, nClaude: yes && s.fresh.claude, nNote: yes && s.fresh.note, nSite: yes && s.fresh.site, nothing: s.step === 4 && s.kind === 'none', same: s.step === 4 && s.kind === 'same',
      t1: s.t >= 1, t2: s.t >= 2, dot: s.step === 1 || s.step === 2 ? '#e8957a' : 'oklch(.76 .16 152)', hotClaude: s.hot === 'claude' ? 1 : 0, hotCodex: s.hot === 'codex' ? 1 : 0,
      pills: (s.talk ? [] : s.wires).map((k) => { const [f, t] = k.split('>'); return { ref: this.pillRef(k), cut: this.cut(k), what: crowd ? '' : what[f], color: MC.css(this.tone[f]), label: en ? `Remove the wire from “${cards[f]}” to “${cards[t]}”` : `Убрать провод от «${cards[f]}» к «${cards[t]}»` }; }),
      take: this.take, pull: this.pull, tapPort: this.tapPort, panDown: this.panDown, move: this.move, up: this.up, send: this.send, discuss: this.discuss, tidy: this.tidy, undo: this.undo, less: () => this.zoom(1 / 1.22), more: () => this.zoom(1.22),
      w: en ? { tools: 'Canvas toolbar', less: 'Zoom out', more: 'Zoom in', send: 'Send to Codex', planet: 'Project site with a planet', pNote: 'Wire the note to the review chat', pSite: 'Wire the site to the review chat', pClaude: 'Wire Claude’s chat to the review chat', pCodex: 'Wire the review chat to Claude’s chat', pTalk: 'Wire the discussion to the review chat' }
        : { tools: 'Панель доски', less: 'Мельче', more: 'Крупнее', send: 'Отправить Codex', planet: 'Сайт проекта с планетой', pNote: 'Соединить заметку с проверкой', pSite: 'Соединить сайт с проверкой', pClaude: 'Соединить чат Claude с проверкой', pCodex: 'Соединить проверку с чатом Claude', pTalk: 'Соединить обсуждение с проверкой' },
    };
  }
  pillRef(k) { this.pr = this.pr || {}; return this.pr[k] = this.pr[k] || ((e) => { if (e) { this.pillEl[k] = e; this.wake(); } else delete this.pillEl[k]; }); }
}

return Component;
})();
LOGIC.Rack = (() => {
class Component extends DCLogic {
  state = { a: 700, b: 4300, run: false, keep: 20, cur: null, msg: '', d: 0, c: 1, look: 0, snap: 3, open: false, net: 2 };
  el = {}; r = {};
  componentDidMount() { this.off = MC.join(this); }
  componentWillUnmount() { this.off(); cancelAnimationFrame(this.raf); }
  race = () => {
    cancelAnimationFrame(this.raf); if (MC.quiet.matches) { this.setState({ a: 700, b: 4300, run: false }); return; }
    const t0 = performance.now(); let ding = false, beat = 0; this.setState({ a: 0, b: 0, run: true });
    const go = () => { const t = performance.now() - t0, a = Math.min(700, t), b = Math.min(4300, t); if (a >= 700 && !ding) { ding = true; MC.play('lamp', { pan: -.4 }); } const q = Math.floor(t / 420); if (t < 4300 && q !== beat) { beat = q; MC.play('clock', { i: q % 2, pan: -.4 }); } if (b >= 4300) MC.play('lamp', { late: true, i: 9, pan: -.4 }); this.setState({ a, b, run: b < 4300 }); if (b < 4300) this.raf = requestAnimationFrame(go); }; this.raf = requestAnimationFrame(go);
  };
  renderVals() {
    const s = this.state, en = MC.Site.lang === 'en', num = (x, n = 1) => { const q = x.toFixed(n); return en ? q : q.replace('.', ','); }, second = s.keep >= 35, who = ['Claude', 'Codex', 'DeepSeek'];
    const T = [['Clay', '#262624', '#1f1e1d', '#30302e', '#faf9f5', '#b4b2a7', '#e8957a', '#3a3936'], ['Mecode', '#0a0a0e', '#0e0e12', '#17171d', '#eeeef2', '#8888a0', '#6688ee', '#23232d'], ['Orbit', '#12151f', '#0e111a', '#1c2030', '#f3f4fc', '#a4acc3', '#bbafff', '#292e40'], ['Studio', '#13171b', '#101417', '#1b2126', '#eaf2ef', '#9aafa9', '#71debf', '#2a3338'], ['Paper', '#faf9f5', '#f3f2eb', '#fffefa', '#212c27', '#647069', '#286448', '#e1e0d7'], ['Focus', '#1a1614', '#141110', '#241e1b', '#f6efe8', '#b3a294', '#f2a65f', '#3a2f28'], ['Terminal', '#060a08', '#050807', '#0d1310', '#dbe9df', '#8ca896', '#73c290', '#1c2a21']];
    const t = T[s.look], M = [5, 20, 50, 100, 300, 1000][s.net], sec = MC.Site.rel.size / 1e6 * 8 / M, slide = (k, max) => (e) => { const v = +e.target.value; if (k === 'snap' && v < s.snap) MC.play('undo'); MC.play('slide', { n: v / max }); this.setState({ [k]: v }); };
    return {
      ...MC.base(this), full: this.props.full ?? !this.props.inside, box: this.props.inside ? '' : 'padding: 44px var(--pad)',
      race: this.race, msA: num(s.a / 1000) + (en ? ' s' : ' с'), msB: num(s.b / 1000) + (en ? ' s' : ' с'), lampA: s.a >= 700 ? 'yes' : 'no', lampB: s.b >= 4300 ? 'late' : s.b >= 1200 ? 'maybe' : 'no',
      keep: s.keep, turn: (e) => { const keep = +e.target.value; MC.play('tick', { n: keep / 60 }); if (keep >= 35 !== second) MC.play(keep >= 35 ? 'on' : 'off', { i: 8, wait: .03 }); this.setState({ keep }); }, knobTurn: s.keep / 60 * 270 - 135 + 'deg', leftW: '35%', keepW: s.keep + '%', acc1: second ? 0 : 1, acc2: second ? 1 : 0,
      money: ['₽', '$', '€', '₸'][s.cur ?? (en ? 1 : 0)], price: () => { MC.play('flip'); this.setState({ cur: ((s.cur ?? (en ? 1 : 0)) + 1) % 4 }); },
      msgNone: !s.msg, msgLate: s.msg === 'late', msgNow: s.msg === 'now', sayLate: () => { MC.play('bead', { wait: .06, now: false }); this.setState({ msg: 'late' }); }, sayNow: () => { MC.play('bead', { wait: .06, now: true }); this.setState({ msg: 'now' }); },
      reelA: -s.d * 56 + 'px', reelB: -s.c * 56 + 'px', doNext: () => { MC.play('drum'); this.setState({ d: (s.d + 1) % 3 }); }, checkNext: () => { MC.play('drum'); this.setState({ c: (s.c + 1) % 3 }); },
      duo: s.d === s.c ? en ? `${who[s.d]} does it and reviews it with a fresh eye` : `${who[s.d]} сделает и сам проверит вторым чатом` : en ? `${who[s.d]} does the work, ${who[s.c]} reviews it` : `${who[s.d]} сделает, ${who[s.c]} проверит`,
      th: { page: t[1], panel: t[2], raised: t[3], text: t[4], muted: t[5], accent: t[6], line: t[7] }, looks: T.map((q, i) => ({ name: q[0], on: i === s.look, pick: () => { MC.play('note', { f: MC.sound && MC.sound.note(i + 2), gain: .6, wait: .03 }); this.setState({ look: i }); } })),
      snap: s.snap, v1: s.snap === 1, v2: s.snap === 2, v3: s.snap === 3, rewind: slide('snap', 3), opened: s.open, opened01: s.open ? 1 : 0, open: () => { MC.play('drawer', { open: !s.open }); this.setState({ open: !s.open }); },
      net: s.net, speed: slide('net', 5), mbit: en ? `At ${M} Mbps` : `При ${M} Мбит/с`, secs: sec >= 10 ? Math.round(sec) + (en ? ' s' : ' с') : num(sec) + (en ? ' s' : ' с'),
      w: en ? { keep: 'Limit to keep in reserve, percent', price: 'Change the currency', doer: 'Change who does the work', checker: 'Change who reviews', look: 'Mecode design', snap: 'File version', net: 'Internet speed' } : { keep: 'Сколько лимита оставить, процентов', price: 'Сменить валюту', doer: 'Сменить, кто делает', checker: 'Сменить, кто проверяет', look: 'Оформление Mecode', snap: 'Версия файлов', net: 'Скорость интернета' },
    };
  }
}

return Component;
})();
LOGIC.Panel = (() => {
class Component extends DCLogic {
  state = { agent: 0 };
  el = {};
  r = MC.refs(this, ['box', 'cv', 'p0', 'p1', 'p2', 'p3', 'p4', 'p5']);
  componentDidMount() { this.off = MC.join(this); this.line = new MC.Cord((fast) => this.paint(fast)); this.line.still = MC.quiet.matches; this.line.twang = (v) => MC.play('pluck', { v: v * .8 }); this.unfit = MC.fit([this.el.box], () => this.lay()); this.pluck = (e) => { if (e.pointerType === 'touch') return; const m = MC.local(this.el.box, e.clientX, e.clientY); this.line.pluck(m, this.was || m); this.was = m; }; this.el.box.addEventListener('pointermove', this.pluck); }
  componentWillUnmount() { this.off(); this.unfit(); this.line.stop(); }
  onSite() { this.line.dye(MC.SKINS[MC.tintOn('agents')]); }
  lay() {
    const { box } = this.el, p = this.el['p' + this.state.agent]; if (!box || !box.offsetWidth || !p) return; const w = box.offsetWidth; if (w <= 860) { this.line.stop(); return; }
    const b = MC.at(box, p), top = b[1] - 250; this.line.skin = MC.SKINS[MC.tintOn('agents')]; this.line.place([w + 120, Math.max(40, top)], MC.unit([1, -.3]), [b[0], b[1] - 5], [0, 1], { turns: 26, R: 25, t: 12, body: 46, sag: 60, K: 185, floor: box.offsetHeight + 400 });
  }
  paint(fast) { const { cv, box } = this.el; if (!cv || !this.line.p) return; const [g, d] = MC.sheet(cv, box, fast ? this.line.lag : 0); this.line.draw(g, d, [null, MC.RINGS.teal], fast); }
  choose(agent) { return () => { if (agent === this.state.agent) return; MC.play('out', { size: .6, x: this.el['p' + this.state.agent].getBoundingClientRect().left }); this.setState({ agent }); if (!this.line.p) return; const b = MC.at(this.el.box, this.el['p' + agent]); this.line.b = [b[0], b[1] - 5]; this.line.plugIn(.75, 120, () => { MC.play('in', { size: .6, x: this.el['p' + agent] ? this.el['p' + agent].getBoundingClientRect().left : null }); MC.play('note', { f: MC.sound && MC.sound.note(agent + 3), wait: .16, gain: .7 }); this.line.pulse(); }); }; }
  renderVals() {
    const { agent } = this.state, six = [0, 1, 2, 3, 4, 5], main = !!this.props.main, en = MC.Site.lang === 'en';
    return { ...MC.base(this), main, part: !main, main01: main ? 1 : 0, w: { agents: en ? 'Agents' : 'Агенты' }, ...Object.fromEntries(six.flatMap((i) => [['a' + i, agent === i], ['plug' + i, this.choose(i)]])) };
  }
}

return Component;
})();
const { Site } = MC, root = document.querySelector('.site'), store = new Map(), parts = {};
const here = () => root.dataset.k, tongue = () => root.dataset.l;
const load = (href) => { const k = href.split('#')[0]; if (!store.has(k)) store.set(k, fetch(k).then((r) => (r.ok || /404/.test(k) ? r.text() : null)).then((t) => t && new DOMParser().parseFromString(t, 'text/html')).catch(() => null).then((d) => { if (!d) store.delete(k); return d; })); return store.get(k); };
const inside = (a) => a && a.origin === location.origin && a.pathname.startsWith('/mecode/') && !/\.\w+$/.test(a.pathname) && !a.target && !a.hasAttribute('download');

const raise = (saved) => { mount.saved = saved || null; const kids = [...root.children]; if (!parts.top) parts.top = start(kids[0]); parts.main = start(root.querySelector('main').firstElementChild); parts.foot = start(root.lastElementChild); mount.saved = null; };
const start = (el) => { const name = el.dataset.c; return mount(el, name, JSON.parse(el.dataset.o || '{}'), mount.saved && mount.saved[name]); };
const KEEP = { Home: ['q'], Board: ['chat', 'note', 'site', 'view'], Modes: ['mode', 'who'], Why: ['on'], Agents: ['claude', 'gpt', 'key', 'own', 'lvl', 'x'], Panel: ['agent'], News: ['i'], Rack: ['keep', 'cur', 'msg', 'd', 'c', 'look', 'snap', 'open', 'net'], Download: ['step', 'look', 'base', 'ag', 'tools'] };
const pack = (c, out = {}) => { if (KEEP[c.$name]) out[c.$name] = Object.fromEntries(KEEP[c.$name].map((k) => [k, c.state[k]])); for (const k of c.$k) if (k.c) pack(k.c, out); return out; };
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
if (here() === 'lost' && tongue() === 'ru' && location.pathname.startsWith('/mecode/en/')) load('/mecode/en/404.html').then((d) => { if (d) { const q = document.importNode(d.querySelector('.site'), true); root.replaceChildren(...q.childNodes); for (const k of ['l', 'p', 'k']) root.dataset[k] = q.dataset[k]; document.documentElement.lang = Site.lang = root.dataset.l; document.title = d.title; } boot(); }); else boot();

function boot() {
  take(kept().r); raise(); if (history.state && history.state.y) window.scrollTo(0, history.state.y); else if (location.hash) { const t = document.getElementById(location.hash.slice(1)); if (t) t.scrollIntoView(); }
  if (Site.sound) MC.ears(); fresh();
}
function kept() { try { return JSON.parse(localStorage.getItem('mecode-release') || 'null') || {}; } catch (e) { return {}; } }
function take(r, tell) { if (!r || !r.v || !r.size || MC.newer(REL.v, r.v) || (r.v === Site.rel.v && r.sha === Site.rel.sha)) return; if (tell) Site.set({ rel: r }, false); else Site.rel = r; }
async function fresh() {
  const s = kept(), keep = (r) => { try { localStorage.setItem('mecode-release', JSON.stringify({ t: Date.now(), r })); } catch (e) {} }; if (Date.now() - s.t < 36e5) return; keep(s.r);
  try {
    const d = await fetch('https://api.github.com/repos/Durruz/mecode/releases/latest', { headers: { accept: 'application/vnd.github+json' } }).then((x) => (x.ok ? x.json() : null)), a = d && (d.assets || []).find((x) => /x64-setup\.exe$/.test(x.name)); if (!a) return;
    const r = { v: d.tag_name.replace(/^v/, ''), date: (d.published_at || '').slice(0, 10), size: a.size, sha: (a.digest || '').replace('sha256:', '') }; keep(r); take(r, true);
  } catch (e) {}
}
})();
