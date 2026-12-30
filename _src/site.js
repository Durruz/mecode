// Общие детали сайта Mecode: провод, язык, цвет провода, звук и переходы между страницами
const MC = window.MC = (() => {
const TAU = Math.PI * 2, W255 = [255, 255, 255], K0 = [0, 0, 0];
const mix = (a, b, k) => [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k];
const css = (c, al) => al == null ? `rgb(${c[0] | 0},${c[1] | 0},${c[2] | 0})` : `rgba(${c[0] | 0},${c[1] | 0},${c[2] | 0},${al})`;
const clamp = (x, a = 0, b = 1) => Math.max(a, Math.min(b, x));
const ease = (x) => { x = clamp(x); return x * x * (3 - 2 * x); };
const unit = (d) => { const l = Math.hypot(d[0], d[1]) || 1; return [d[0] / l, d[1] / l]; };
const RINGS = { teal: [64, 178, 192], amber: [226, 172, 66], violet: [164, 124, 226], coral: [232, 128, 98], green: [92, 190, 130], ivory: [236, 233, 222], graphite: [150, 158, 165] };

// Резина провода: графит и цветные варианты
const rubber = (c, lit) => ({ rim: mix(c, K0, .34), deep: mix(c, K0, .72), base: mix(c, K0, .1), hi: mix(c, W255, .5), spec: [255, 255, 255], lit: lit || mix(c, W255, .72), edge: css(mix(c, K0, .8)) });
const SKINS = {
  graphite: { rim: [62, 70, 77], deep: [11, 13, 15], base: [40, 45, 50], hi: [128, 137, 145], spec: [240, 243, 245], lit: [58, 190, 204], edge: 'rgb(7,8,10)' },
  ivory: { rim: [176, 172, 160], deep: [104, 100, 90], base: [226, 222, 210], hi: [255, 254, 249], spec: [255, 255, 255], lit: [90, 206, 220], edge: 'rgb(84,80,71)' },
  amber: rubber([236, 172, 44]), teal: rubber([30, 160, 176]), violet: rubber([140, 98, 222]), coral: rubber([232, 98, 66]), green: rubber([48, 164, 104]),
};

// Гладкая кривая через узлы провода: точка и направление
const along = (p, u) => {
  const n = p.length - 1, f = Math.min(n - 1e-6, Math.max(0, u * n)), i = f | 0, k = f - i, q = 1 - k, r = [0, 0, 0, 0];
  const a = i ? p[i - 1] : [2 * p[0][0] - p[1][0], 2 * p[0][1] - p[1][1]], d = i + 2 <= n ? p[i + 2] : [2 * p[n][0] - p[n - 1][0], 2 * p[n][1] - p[n - 1][1]];
  for (const j of [0, 1]) {
    r[j] = (q * q * q * a[j] + (3 * k * k * k - 6 * k * k + 4) * p[i][j] + (-3 * k * k * k + 3 * k * k + 3 * k + 1) * p[i + 1][j] + k * k * k * d[j]) / 6;
    r[j + 2] = (-q * q * a[j] + (3 * k * k - 4 * k) * p[i][j] + (-3 * k * k + 2 * k + 1) * p[i + 1][j] + k * k * d[j]) / 2;
  }
  const l = Math.hypot(r[2], r[3]) || 1; r[2] /= l; r[3] /= l; return r;
};
// Плавная монотонная кривая через точки [x, y]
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

// Точки витка вокруг кривой: X, Y и глубина Z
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
// Витой провод: сначала задние половины витков, потом передние. o.back — холст за буквами
function coil(g, pts, o) {
  const { t } = o, H = helix(pts, o), { X, Y, Z, P, per } = H, M0 = H.M, M = o.upto == null ? M0 : Math.max(4, Math.round(M0 * clamp(o.upto))), F = () => new Float32Array(M0 + 1);
  const NX = F(), NY = F(), Q = F(), O = F(), S1 = { ...SKINS.graphite, ...o.skin }, S2 = o.skin2 && { ...SKINS.graphite, ...o.skin2 }, wipe = o.wipe, gb = o.back || g;
  const S = S2 ? (i) => i / M0 < wipe ? S2 : S1 : () => S1;
  for (let i = 0; i <= M; i++) {
    const a = Math.max(0, i - 1), b = Math.min(M, i + 1), ex = X[b] - X[a], ey = Y[b] - Y[a], l = Math.hypot(ex, ey) || 1;
    NX[i] = -ey / l; NY[i] = ex / l;
    // На крутом сгибе внутренняя сторона сложена: блик там гаснет и не вылезает за край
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
  // Штрих вдоль витка: сдвинут к свету, цвет меняется по длине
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
// Тонкий провод для доски: тот же виток, но в несколько штрихов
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
// Штекер: контакт, корпус с цветным кольцом, гибкий хвостовик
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

// Пружинная модель провода со штекером на конце: воткнут, в руке, летит или висит.
// look.pins — узлы, которые держит слово: [номер, x, y]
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
      // У штекера провод выходит по его оси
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
  // Свет бежит по проводу, в конце зовёт done
  pulse(done) { this.arrive = done || null; this.head = -.08; this.wake(); }
  // Провод вырастает от первого гнезда до второго
  sprout(time, done) { this.grow = { k: 0, time, done }; this.wake(); }
  // Новый цвет перекрашивает провод по длине
  dye(skin) { if (!this.p || this.still) this.skin = skin; else this.wipe = { k: 0, to: skin }; if (this.p) this.wake(); }
  // Перевести штекер в другое гнездо
  aim(b) { this.b = b; this.plugIn(.75, 120); }
  release(held) { this.fell = false; this.top = 0; this.head = this.arrive = this.fly = null; this.free = true; this.held = held; this.wake(); }
  plugIn(time, lift, done) { this.free = this.held = true; this.fly = { k: 0, time: this.still ? .001 : time, lift, from: this.tip.slice(), dir: this.dir.slice(), done }; this.wake(); }
  pluck(m, was) {
    const dx = m[0] - was[0], dy = m[1] - was[1]; if (!this.p || this.held || this.still || this.grow || Math.abs(dx) + Math.abs(dy) > 160) return;
    let hit = false; this.p.forEach((q, i) => { const s = Math.hypot(q[0] - m[0], q[1] - m[1]); if (i && s < 58 && !this.pins.has(i)) { const k = (1 - s / 58) * 16; this.v[i][0] += dx * k * .5; this.v[i][1] += dy * k; hit = true; } }); if (hit) { const v = Math.hypot(dx, dy); if (this.twang && v > 7) this.twang(clamp(v / 60, .15, 1)); this.wake(); }
  }
  // Виток вокруг слова дрожит, как струна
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

// Координаты внутри блока, даже если холст показан в другом масштабе
const local = (box, x, y) => { const h = box.getBoundingClientRect(), k = h.width / box.offsetWidth || 1; return [(x - h.left) / k, (y - h.top) / k]; };
const at = (box, el, kx = .5, ky = .5) => { const q = el.getBoundingClientRect(); return local(box, q.left + q.width * kx, q.top + q.height * ky); };
// Чистый лист; если машина не успевает, движение рисуется в обычном разрешении
const sheet = (cv, box, lag = 0) => {
  const d = lag > 34 ? .75 : lag > 26 ? 1 : Math.min(2, window.devicePixelRatio || 1), W = Math.round(box.offsetWidth * d), H = Math.round(box.offsetHeight * d), g = cv.getContext('2d');
  if (cv.width !== W || cv.height !== H) { cv.width = W; cv.height = H; }
  g.setTransform(1, 0, 0, 1, 0, 0); g.clearRect(0, 0, W, H); g.setTransform(d, 0, 0, d, 0, 0); return [g, d];
};
// Просветы между буквами слова: в них ложатся передние витки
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
// Провод обвивает слово: середину держат буквы, концы свободны
const wind = (box, word, o) => {
  const g = gaps(box, word, o.t), L = g.length - 1, R = o.R, lean = o.lean ?? .3, back = R * lean, T = o.T ?? .5, Rf = o.Rf ?? 14, pre = o.pre ?? 40;
  if (L < 1) return null;
  const cy = at(box, word, .5, o.mid ?? .5)[1], nE = o.ends || 5, nW = Math.max(12, 2 * L), n = nW + nE * 2, x0 = g[0] - back - pre, x1 = g[L] - back + pre, pins = [];
  for (let i = 0; i <= nW; i++) pins.push([nE + i, x0 + (x1 - x0) * i / nW, cy]);
  const at_u = (x) => (nE + (x - x0) / (x1 - x0) * nW) / n, a = at_u(g[0] - back), b = at_u(g[L] - back);
  return { n, pins, marks: g.map((x) => at_u(x - back)), strands: g, R, lean, turns: L + 2 * T, per: 58, lead: 0, ramp: .03, x0, x1, cy,
    angle: smooth([[0, -T * TAU], ...g.map((x, i) => [at_u(x - back), i * TAU]), [1, (L + T) * TAU]]), wide: smooth([[0, Rf], [a - pre * .9 / (x1 - x0) * nW / n, R * .62], [a, R], [b, R], [b + pre * .9 / (x1 - x0) * nW / n, R * .62], [1, Rf]]) };
};

// Витки вокруг слова — струны: курсор задевает виток, он дрожит и звучит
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

// ---------- Язык, цвет провода, звук: общие для всех страниц ----------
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
  // Новый вид раскрывается кругом из места нажатия, как доска в самой программе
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
// Звуки живут в sound.js: он грузится, только когда звук включён
let wait = null; const ears = () => (wait = wait || new Promise((ok) => { const s = document.createElement('script'); s.src = '__SOUND__'; s.onload = ok; s.onerror = ok; document.head.append(s); }));
const play = (kind, o) => { const q = MC.sound; if (q) q.play(kind, o); else if (Site.sound) ears(); };
// Включить или выключить звук: включённый здоровается
const speak = (on) => { if (!on) play('off'); Site.set({ sound: on, vol: on && !Site.vol ? .7 : Site.vol }); if (on) ears().then(() => Site.sound && play('hello', { pan: 0 })); };
const hum = (kind, x, v, o) => { const q = MC.sound; if (q) q.hold(kind, x, v, o); };

// Какой провод виден на этом фоне: выбранный посетителем, а если он сливается, то запасной
const OWN = { home: 'ivory', board: 'amber', modes: 'graphite', why: 'coral', agents: 'ivory', news: 'graphite', download: 'ivory', lost: 'coral', dark: 'amber', paper: 'coral', teal: 'ivory', amber: 'graphite', violet: 'graphite', coral: 'ivory', green: 'graphite' };
const CLASH = { home: 'teal', board: 'graphite', lost: 'graphite', dark: 'graphite', modes: 'violet', violet: 'violet', agents: 'coral', coral: 'coral', news: 'green', green: 'green', download: 'amber', amber: 'amber', teal: 'teal' };
// Страницы со старыми адресами берут цвет у соседей
const LOOK = { claude: 'agents', codex: 'modes', harness: 'home', about: 'news', privacy: 'why' };
const tintOn = (page) => { const ground = LOOK[page] || page; return Site.tint === 'auto' || CLASH[ground] === Site.tint ? OWN[ground] || 'graphite' : Site.tint; };

// Мелочи, общие для всех страниц
const join = (c) => { return Site.on(() => { if (c.onSite) c.onSite(); c.forceUpdate(); }); };
const refs = (c, names) => Object.fromEntries(names.map((k) => [k, (e) => { c.el[k] = e; }]));
// Выпуск: числа собраны вместе со страницей, свежие приходят с GitHub.
// soon — доски ещё нет (до 0.14.0), plain — режимы ещё без карточек (до 0.14.1); с выходом версии пометки на сайте исчезают сами
const newer = (a, b) => { const x = String(a).split('.'), y = String(b).split('.'); for (let i = 0; i < 3; i++) if ((+x[i] || 0) !== (+y[i] || 0)) return (+x[i] || 0) > (+y[i] || 0); return false; };
const rel = () => { const r = Site.rel, en = Site.lang === 'en', mb = (r.size / 1e6).toFixed(1), file = `Mecode_${r.v}_x64-setup.exe`; return { v: r.v, mb: en ? `${mb} MB` : `${mb.replace('.', ',')} МБ`, file, url: `https://github.com/Durruz/mecode/releases/download/v${r.v}/${file}`, soon: newer('0.14.0', r.v), out: !newer('0.14.0', r.v), linux: !newer('0.15.1', r.v), x86: `https://github.com/Durruz/mecode/releases/download/v${r.v}/Mecode_${r.v}_x86_64.AppImage`, arm: `https://github.com/Durruz/mecode/releases/download/v${r.v}/Mecode_${r.v}_aarch64.AppImage`, plain: newer('0.14.1', r.v), cards: !newer('0.14.1', r.v), next: !newer('0.14.0', r.v) && newer('0.14.1', r.v) }; };
const base = (c) => ({ l: Site.lang, solo: false, r: c.r, rel: rel() });
// Адрес страницы на нужном языке
const link = (page, lang = Site.lang) => '/mecode/' + (lang === 'en' ? 'en/' : '') + (URLS[page] && page !== 'lost' ? URLS[page] + '/' : '');
// Позвать, когда блок показался на экране
const seen = (el, f, part = .5) => { if (!el) return () => {}; const o = new IntersectionObserver((l) => { for (const q of l) if (q.isIntersecting) { o.disconnect(); f(); } }, { threshold: part }); o.observe(el); return () => o.disconnect(); };
// Провода ждут шрифт недолго, чтобы сразу лечь по буквам
const type = new Promise((ok) => { if (!document.fonts) return ok(); setTimeout(ok, 1600); document.fonts.load("800 40px 'SN Pro'", 'Aя').then(ok, ok); });
// Пересчитать расположение, когда меняется размер или догрузились шрифты
const fit = (els, f) => { const o = new ResizeObserver(() => f()); for (const e of els) if (e) o.observe(e); let on = true; const late = () => on && f(); type.then(late); if (document.fonts) document.fonts.addEventListener('loadingdone', late); return () => { on = false; o.disconnect(); if (document.fonts) document.fonts.removeEventListener('loadingdone', late); }; };
return { mix, css, clamp, ease, unit, along, smooth, helix, coil, thread, jack, Cord, RINGS, SKINS, local, at, sheet, gaps, wind, harp, Site, play, hum, speak, quiet, join, refs, base, link, rel, newer, ears, seen, type, fit, tintOn, TAU };
})();
