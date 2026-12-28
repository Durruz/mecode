// Звуки сайта. Записей нет: каждый звук собирается на месте из ударов, трения и нот.
// Материалы: пластик клавиш, металл гнезда, войлок доски, резина провода. Ноты — пентатоника ре мажор, у каждой страницы своя.
MC.sound = (() => {
const { Site, clamp } = MC, rnd = (a, b) => a + Math.random() * (b - a), near = (x, k = .035) => x * (1 + rnd(-k, k));
const HZ = { D3: 146.83, A3: 220, D4: 293.66, E4: 329.63, F4: 369.99, A4: 440, B4: 493.88, D5: 587.33, E5: 659.26, F5: 739.99, A5: 880, B5: 987.77, D6: 1174.66 };
const SCALE = [HZ.D4, HZ.E4, HZ.F4, HZ.A4, HZ.B4, HZ.D5, HZ.E5, HZ.F5, HZ.A5, HZ.B5, HZ.D6], note = (i) => SCALE[clamp(Math.round(i), 0, SCALE.length - 1)];
const PAGE = { home: HZ.D4, board: HZ.E4, modes: HZ.F4, why: HZ.A4, agents: HZ.B4, news: HZ.D5, download: HZ.E5, lost: 277.18 };

// ---------- Общий тракт: комната, ограничитель, громкость ----------
const fill = (ctx, sec, f) => { const n = Math.ceil(ctx.sampleRate * sec), b = ctx.createBuffer(2, n, ctx.sampleRate); for (const c of [0, 1]) f(b.getChannelData(c), n, ctx.sampleRate); return b; };
const build = (ctx, dest) => {
  const inp = ctx.createGain(), send = ctx.createGain(), room = ctx.createConvolver(), wet = ctx.createGain(), comp = ctx.createDynamicsCompressor(), vol = ctx.createGain(), low = ctx.createBiquadFilter();
  comp.threshold.value = -15; comp.knee.value = 12; comp.ratio.value = 5; comp.attack.value = .002; comp.release.value = .13;
  // Короткий отклик небольшой комнаты: звуки сидят в одном месте
  room.buffer = fill(ctx, .42, (d, n, r) => { let y = 0; for (let i = 0; i < n; i++) { const t = i / r, k = .22 + .5 * Math.exp(-t * 14); y += ((Math.random() * 2 - 1) - y) * k; d[i] = t < .006 ? 0 : y * Math.exp(-t * 15) * (t < .03 ? 1.6 : 1); } });
  low.type = 'highpass'; low.frequency.value = 45; wet.gain.value = .5; vol.gain.value = 1;
  inp.connect(low); low.connect(comp); send.connect(room); room.connect(wet); wet.connect(comp); comp.connect(vol);
  // Мягкий потолок: даже если всё нажать разом, звук не захрипит
  const half = ctx.createGain(), roof = ctx.createWaveShaper(), curve = new Float32Array(2049); for (let i = 0; i < 2049; i++) { const x = (i / 1024 - 1) * 2, m = Math.abs(x); curve[i] = Math.sign(x) * (m < .7 ? m : .7 + .25 * Math.tanh((m - .7) / .25)); } half.gain.value = .5; roof.curve = curve; roof.oversample = '2x'; vol.connect(half); half.connect(roof); roof.connect(dest);
  const white = fill(ctx, 1.6, (d, n) => { for (let i = 0; i < n; i++) d[i] = Math.random() * 2 - 1; });
  const pink = fill(ctx, 1.6, (d, n) => { let a = 0, b = 0, c = 0; for (let i = 0; i < n; i++) { const w = Math.random() * 2 - 1; a = .99765 * a + w * .099; b = .963 * b + w * .2965; c = .57 * c + w * 1.0527; d[i] = (a + b + c + w * .1848) * .19; } });
  return { ctx, inp, send, vol, white, pink };
};

// ---------- Голос: набор приёмов, из которых собран любой звук ----------
const voice = (B, t0, o) => {
  const { ctx } = B, out = ctx.createGain(), pan = ctx.createStereoPanner(), send = ctx.createGain(); let end = t0, last = null;
  out.gain.value = o.gain ?? 1; pan.pan.value = clamp(o.pan ?? 0, -1, 1) * .7; send.gain.value = o.room ?? .3; out.connect(pan); pan.connect(B.inp); pan.connect(send); send.connect(B.send);
  const keep = (src, t, d) => { src.start(t); src.stop(t + d + .02); if (t + d > end) { end = t + d; last = src; } };
  // Огибающая: быстрый вход без щелчка, спад по экспоненте
  const env = (t, a, d, g) => { const e = ctx.createGain(); e.gain.setValueAtTime(.00001, t); e.gain.linearRampToValueAtTime(Math.max(.00002, g), t + a); e.gain.exponentialRampToValueAtTime(.00004, t + a + d); e.connect(out); return e; };
  const K = {
    o, ctx, pan,
    tone(dt, d, f, g, x = {}) {
      const t = t0 + dt, s = ctx.createOscillator(), a = x.a ?? .002; s.type = x.type || 'sine'; s.frequency.setValueAtTime(f, t); if (x.to) s.frequency.exponentialRampToValueAtTime(x.to, t + (x.in ?? d));
      if (x.vib) { const v = ctx.createOscillator(), q = ctx.createGain(); v.frequency.value = x.vib[0]; q.gain.setValueAtTime(f * x.vib[1], t); q.gain.exponentialRampToValueAtTime(f * .0004, t + d); v.connect(q); q.connect(s.frequency); keep(v, t, a + d); }
      let n = s; if (x.lp) { n = ctx.createBiquadFilter(); n.type = 'lowpass'; n.frequency.value = x.lp; n.Q.value = .4; s.connect(n); } n.connect(env(t, a, d, g)); keep(s, t, a + d);
    },
    hiss(dt, d, f, g, x = {}) {
      const t = t0 + dt, s = ctx.createBufferSource(), q = ctx.createBiquadFilter(), a = x.a ?? .001; s.buffer = x.pink ? B.pink : B.white; s.loop = true; q.type = x.type || 'bandpass'; q.frequency.setValueAtTime(f, t); q.Q.value = x.q ?? 1; if (x.to) q.frequency.exponentialRampToValueAtTime(x.to, t + a + d);
      s.connect(q); q.connect(env(t, a, d, g)); s.start(t, rnd(0, 1.2)); s.stop(t + a + d + .02); if (t + a + d > end) { end = t + a + d; last = s; }
    },
    // Удар: собственные частоты предмета, каждая гаснет в своём темпе
    hit(dt, modes, g) { for (const [f, k, d] of modes) K.tone(dt, d, near(f, .02), g * k, { a: .0008 }); },
    // Клавиши и ручки. size: 0 — крошечная защёлка, 1 — большая клавиша
    plastic(dt, size, g) { const f = near(620 - 390 * size, .05), d = .7 + size * .8; K.hit(dt, [[f, .7, .046 * d], [f * 2.32, .46, .028 * d], [f * 4.25, .27, .016 * d], [2750, .24, .009], [4300, .13, .006]], g); K.hiss(dt, .0035, 4600, g * 1.5, { q: .55, a: .0005 }); K.hiss(dt + .001, .009 + size * .006, 1900, g * .6, { q: .8, a: .0006 }); },
    metal(dt, g, f = 2150) { K.hit(dt, [[f, .34, .085], [f * 1.59, .28, .06], [f * 2.42, .18, .038], [f * 3.4, .1, .022]], g); K.hiss(dt, .005, 5600, g * .9, { q: .7, a: .0005 }); },
    felt(dt, size, g) { K.tone(dt, .07 + size * .05, near(330 - 110 * size), g * .7, { to: 165 - 35 * size, a: .003 }); K.hiss(dt, .03 + size * .03, 700, g * .8, { pink: true, q: .5, a: .002 }); K.hiss(dt, .014, 1700, g * .28, { q: .6, a: .002 }); },
    // Нота: мягкая пластинка, как у калимбы
    bell(dt, f, g, d = .6) { K.tone(dt, d, f * .9988, g * .6, { a: .003 }); K.tone(dt, d * .92, f * 1.0012, g * .5, { a: .004 }); K.tone(dt, d * .5, f * 2.004, g * .16, { a: .002 }); K.tone(dt, .075, f * 3.93, g * .2, { a: .001 }); K.tone(dt, .03, f * 6.8, g * .06, { a: .0008 }); K.hiss(dt, .006, 2400, g * .4, { q: .8 }); },
    // Витки стучат друг о друга всё чаще и тише
    flutter(dt, n, g, f = 1) { let t = dt, step = .03; for (let i = 0; i < n; i++) { K.plastic(t, rnd(-.35, .1) / f, g * .8 ** i); t += step * rnd(.85, 1.15); step *= .87; } return t; },
    // Храповик: щелчки замедляются
    reel(dt, n, first, k, g, size = 0) { let t = dt, step = first; for (let i = 0; i < n; i++) { K.plastic(t, size, g * (.75 + .25 * i / n)); t += step; step *= k; } return t; },
    move(from, to, len) { pan.pan.setValueAtTime(clamp(from, -1, 1) * .7, t0); pan.pan.linearRampToValueAtTime(clamp(to, -1, 1) * .7, t0 + len); },
  };
  return { K, fade: (t) => { out.gain.cancelScheduledValues(t); out.gain.setTargetAtTime(0, t, .05); }, done: () => { if (last) last.onended = () => { try { out.disconnect(); pan.disconnect(); send.disconnect(); } catch (e) {} }; return end - t0; } };
};

// ---------- Сами звуки ----------
const S = {
  // Провод
  in: (k) => { const z = k.o.size ?? 1; k.hiss(0, .05, 2300, .13, { to: 4700, q: 1.3, a: .016 }); k.plastic(.058, .35 + .35 * z, .62); k.metal(.06, .5); k.tone(.06, .1 + .05 * z, 235, .5, { to: 128, a: .002 }); k.tone(.085, .42, HZ.D4, .055, { a: .05 }); k.tone(.085, .42, HZ.A4, .04, { a: .05 }); },
  out: (k) => { const z = k.o.size ?? 1; k.metal(0, .22, 2500); k.tone(.004, .06, 165, .5, { to: 370, a: .002 }); k.plastic(.012, .25 + .2 * z, .4); k.hiss(.004, .05, 3600, .12, { to: 1500, q: 1.1 }); k.flutter(.06, 2 + 2 * z, .05); },
  pluck: (k) => { const v = k.o.v ?? .5; k.tone(0, .15, near(205), .3 * v, { to: 150, a: .004 }); k.flutter(.012, 4 + Math.round(v * 5), .2 * v); k.tone(.01, .3, near(294), .06 * v, { type: 'triangle', lp: 900, vib: [15, .035], a: .012 }); },
  string: (k) => { const f = note(k.o.i ?? 0), v = k.o.v ?? .6; k.tone(0, .55, f, .1 + .12 * v, { type: 'triangle', lp: 800 + 1500 * v, vib: [7.5, .011] }); k.tone(0, .2, f * 2.006, .06 * v, { a: .001 }); k.plastic(0, -.2, .22 * v); k.flutter(.02, 3, .05 * v); },
  drop: (k) => { const v = k.o.v ?? 1; k.felt(0, .9, .8 * v); k.plastic(.004, .5, .4 * v); let t = .1; for (let i = 0; i < 3; i++) { k.felt(t, .5, .32 * v * .55 ** i); k.plastic(t + .003, .2, .2 * v * .55 ** i); t += .075 * .8 ** i; } },
  wind: (k) => { const { n = 8, len = 1.9 } = k.o; k.move(-.9, .9, len); for (let i = 0; i < n; i++) { const t = len * (.12 + .8 * i / n), d = len * .8 / n; k.hiss(t, d * .75, 620, .13, { to: 1500, q: 1.6, a: d * .45, pink: true }); k.plastic(t + d * .55, .1, .16); k.tone(t + d * .5, .16, note(i * 10 / n) / 2, .045, { a: .02 }); } },
  run: (k) => { const { len = 1.2, from = -.8, to = .8, base = 0 } = k.o, at = k.o.at || [0, .2, .4, .6, .8]; k.move(from, to, len); k.hiss(0, len * .55, 1100, .05, { to: 3600, q: 2.2, a: len * .4 }); at.forEach((q, i) => k.bell(q * len, note(base + i * (k.o.up ?? 1)), .15 + .05 * i / at.length, .34)); },
  dye: (k) => { const t = k.reel(0, 9, .024, 1.17, .2, .05); k.bell(t - .02, note(k.o.i ?? 4), .2, .5); },
  cut: (k) => { k.metal(0, .34, 3100); k.metal(.034, .42, 2700); k.plastic(.036, .1, .3); k.tone(.045, .1, 780, .1, { to: 260, type: 'triangle', lp: 1500 }); k.flutter(.07, 5, .09); },
  // Клавиши и ручки
  key: (k) => { const z = k.o.size ?? .8; k.plastic(0, z, .8); k.tone(0, .055, 215, .42, { to: 140, a: .0015 }); },
  keyup: (k) => { const z = k.o.size ?? .8; k.plastic(0, z * .5, .3); k.hiss(0, .012, 3200, .07, { q: .8 }); },
  cap: (k) => { k.plastic(0, .42, .5); k.tone(0, .035, 260, .2, { to: 190 }); },
  capup: (k) => k.plastic(0, .08, .17),
  puck: (k) => { k.felt(0, 1, .95); k.plastic(.002, 1.15, .75); k.tone(.004, .09, 190, .5, { to: 112 }); k.metal(.012, .07, 1300); },
  puckup: (k) => { k.plastic(0, .55, .42); k.tone(0, .05, 170, .22, { to: 240 }); },
  tick: (k) => { const n = k.o.n ?? .5, f = near(900 * 2 ** (n * 1.1), .015); k.hit(0, [[f, .5, .014], [f * 2.7, .2, .008]], .7); k.hiss(0, .003, 3800, .2, { q: .7 }); },
  slide: (k) => { const n = k.o.n ?? .5; k.hiss(0, .06, 760 + 900 * n, .1, { q: 1.2, pink: true, a: .012 }); k.plastic(.012, .28 - .3 * n, .36); },
  on: (k) => { k.plastic(0, .5, .55); k.plastic(.017, .28, .5); k.tone(.02, .22, note(k.o.i ?? 8), .07, { a: .008 }); },
  off: (k) => { k.plastic(0, .3, .45); k.plastic(.02, .72, .55); k.tone(.02, .07, 210, .2, { to: 140 }); },
  rocker: (k) => { const up = k.o.up; k.plastic(0, .32, .42); k.metal(.012, .08, 1900); k.plastic(.026, up ? .38 : .66, .78); k.tone(.027, .06, up ? 270 : 205, .3, { to: 150 }); k.bell(.07, up ? HZ.A5 : HZ.F5, .07, .35); },
  lever: (k) => { const on = k.o.on; k.hiss(0, .07, 900, .12, { to: 1700, q: 1.4, a: .03 }); k.felt(.075, 1, 1); k.plastic(.077, 1.05, .8); k.hit(.08, [[610, .2, .2], [1175, .12, .15], [1890, .07, .1]], .9); k.flutter(.13, 3, .06); k.tone(.09, .12, on ? 230 : 180, .3, { to: on ? 300 : 120 }); },
  drum: (k) => { const t = k.reel(0, 7, .03, 1.24, .26, .12); k.plastic(t - .03, .8, .6); k.tone(t - .03, .05, 220, .26, { to: 150 }); },
  roll: (k) => { const t = k.reel(0, 5, .034, 1.22, .2, .02); k.plastic(t - .03, .45, .34); },
  flip: (k) => { [0, .034, .06].forEach((t, i) => k.hiss(t, .03, 3300 - i * 500, .2 - i * .04, { q: .7, a: .006 })); k.tone(.07, .1, 620, .06, { to: 540, type: 'triangle', lp: 1600 }); },
  drawer: (k) => { const go = k.o.open; k.hiss(0, .24, go ? 330 : 520, .3, { to: go ? 620 : 300, q: .9, pink: true, a: .05 }); k.reel(.02, 9, .024, go ? 1.05 : .97, .1, -.1); k.plastic(.25, .95, .6); k.hit(.25, [[430, .3, .16], [890, .16, .12], [1660, .07, .08]], .8); },
  bead: (k) => { const f = k.o.now ? 1050 : 760; k.hit(0, [[f, .5, .05], [f * 2.76, .2, .025]], .6); k.hit(.075, [[f * .97, .5, .04], [f * 2.7, .16, .02]], .3); k.hit(.125, [[f * .96, .4, .03]], .16); k.bell(.02, k.o.now ? HZ.A5 : HZ.D5, .09, .4); },
  // Линия: ноты и сигналы
  ok: (k) => { const b = k.o.base ?? 5; k.bell(0, note(b), .2, .5); k.bell(.1, note(b + 3), .22, .8); },
  ask: (k) => { k.bell(0, HZ.A4, .18, .45); k.bell(.13, HZ.E5, .2, .9); k.bell(.13, HZ.B5, .05, .7); },
  flag: (k) => { k.bell(0, HZ.F5, .17, .35); k.bell(.11, HZ.D5, .18, .6); },
  done: (k) => { [HZ.D4, HZ.A4, HZ.D5, HZ.F5, HZ.A5].forEach((f, i) => k.bell(i * .06, f, .17 - i * .012, 1.1)); k.tone(0, 1, HZ.D3, .07, { a: .04, type: 'triangle', lp: 500 }); },
  no: (k) => { [0, .19].forEach((t) => { k.tone(t, .12, 425, .16, { a: .008, lp: 1000 }); k.tone(t, .1, 212, .12, { a: .008 }); }); },
  deny: (k) => { k.plastic(0, .7, .5); k.plastic(.075, .9, .5); k.tone(0, .06, 235, .24, { to: 200 }); k.tone(.075, .09, 196, .28, { to: 150 }); },
  lamp: (k) => { k.plastic(0, -.1, .22); const f = k.o.late ? HZ.D5 : HZ.D6; k.tone(.004, .55, f, .12, { a: .004 }); k.tone(.004, .3, f * 2, .03, { a: .003 }); },
  hello: (k) => { S.in({ ...k, o: { size: 1 } }); [HZ.D4, HZ.A4, HZ.D5].forEach((f, i) => { k.bell(.13 + i * .13, f, .2, 1.1); k.flutter(.135 + i * .13, 4, .05); }); k.tone(.13, 1.2, HZ.D3, .07, { a: .06, type: 'triangle', lp: 460 }); },
  note: (k) => k.bell(0, k.o.f || HZ.D4, .2, .7),
  dtmf: (k) => { const F = [[697, 1209], [697, 1336], [770, 1209], [770, 1336], [852, 1209], [852, 1336], [941, 1336], [941, 1209]][k.o.i ?? 0]; for (const f of F) k.tone(0, .09, f / 2, .07, { a: .006, lp: 1400 }); },
  lost: (k) => { k.hiss(0, .9, 1700, .02, { q: .5, a: .05 }); [475, 700, 900].forEach((f, i) => k.tone(.05 + i * .27, .22, f, .1, { a: .012, lp: 1500 })); },
  data: (k) => { let t = 0; for (let i = 0; i < 13; i++) { const d = rnd(.016, .034); k.tone(t, d, [980, 1180, 1650, 1850][Math.random() * 4 | 0] / 2, .1, { a: .003, lp: 1700, type: 'triangle' }); t += d + .006; } },
  boot: (k) => { k.tone(0, .4, HZ.D3, .16, { to: HZ.D4, a: .05, type: 'triangle', lp: 700 }); k.bell(.32, HZ.A4, .14, .7); k.bell(.42, HZ.D5, .16, .9); },
  pause: (k) => { k.tone(0, .28, HZ.A4, .16, { to: 150, a: .004, type: 'triangle', lp: 1200 }); k.plastic(0, .6, .45); },
  resume: (k) => { k.tone(0, .2, 165, .14, { to: HZ.A4, a: .01, type: 'triangle', lp: 1200 }); k.plastic(0, .4, .4); },
  // Доска и страницы
  lift: (k) => { k.hiss(0, .045, 900, .16, { pink: true, q: .6, a: .008 }); k.tone(0, .05, 215, .18, { to: 290, a: .005 }); },
  set: (k) => { const v = k.o.v ?? .7; k.felt(0, .55, .85 * v); k.plastic(.003, .3, .22 * v); },
  deal: (k) => { [-.7, -.25, .2, .65].forEach((p, i) => { k.pan.pan.setValueAtTime(p * .7, k.ctx.currentTime + i * .075); k.felt(i * .075, .4, .5); k.hiss(i * .075, .03, 1900, .06, { q: .8, a: .006 }); }); },
  zoom: (k) => { const up = k.o.up; k.tone(0, .13, up ? 330 : 495, .13, { to: up ? 495 : 330, a: .008, type: 'triangle', lp: 1300 }); k.hiss(0, .11, up ? 700 : 1500, .07, { to: up ? 1700 : 600, q: 1.2, a: .02 }); },
  undo: (k) => { k.hiss(0, .13, 2600, .12, { to: 640, q: 1.4, a: .03 }); k.plastic(.05, .1, .26); k.plastic(.11, .45, .36); },
  page: (k) => { const f = PAGE[k.o.page] || HZ.D4; k.move(k.o.pan ?? 0, 0, .5); k.hiss(0, .34, 300, .3, { to: 1900, q: .8, a: .2, pink: true }); k.hiss(.16, .34, 1900, .07, { to: 700, q: .9, a: .08 }); k.bell(.2, f, .2, .9); k.bell(.27, f * 1.5, .09, .8); },
  lang: (k) => { k.hiss(0, .3, 420, .2, { to: 1700, q: .8, a: .16, pink: true }); },
  // Тихая жизнь: работа агента, часы, крупный провод, касание гнезда
  type: (k) => { const f = [.05, -.35, -.75][k.o.i ?? 0]; k.plastic(0, f, .3); },
  clock: (k) => k.hit(0, [[k.o.i ? 1260 : 1560, .4, .02], [k.o.i ? 3300 : 4100, .1, .01]], .5),
  turn: (k) => { k.plastic(0, .75, .42); k.felt(0, .3, .3); },
  hint: (k) => k.metal(0, .16, 2350),
};
// Выравнивание громкости: подобрано по замерам, чтобы ничего не выпирало
const LEVEL = { out: 2.048, pluck: 0.946, string: 1.062, drop: 0.778, wind: 0.739, run: 0.456, dye: 0.477, cut: 0.797, key: 1.264, keyup: 1.24, cap: 1.434, capup: 1.527, puck: 2.386, puckup: 1.449, slide: 0.948, on: 0.974, off: 0.845, rocker: 0.582, lever: 0.857, drum: 0.717, roll: 0.496, flip: 1.573, drawer: 0.545, bead: 0.759, ok: 0.472, ask: 0.474, flag: 0.514, done: 0.465, no: 1.386, deny: 0.689, lamp: 0.826, hello: 0.497, note: 1.531, dtmf: 3.036, lost: 0.642, data: 0.702, boot: 0.592, pause: 1.321, resume: 1.734, lift: 2.66, set: 1.419, deal: 0.394, zoom: 1.813, undo: 0.441, page: 0.584, lang: 1.139, type: 0.794, clock: 1.89, turn: 0.596, hint: 0.835, stretch: 0.679, dial: 0.452, in: 1.233 };
// Как часто звук может повторяться, мс
const REST = { string: 60, tick: 26, slide: 45, pluck: 110, turn: 70, hint: 60, type: 34, set: 60, lift: 80, wind: 500, run: 90, in: 60, page: 300, lang: 300, ok: 120, drop: 260, key: 30, keyup: 30, cap: 30, capup: 30 };

// ---------- Протяжные звуки: натяжение провода и гудок ----------
const LOOP = {
  // Витки скрипят прилипая и срываясь: редкие импульсы через резонанс
  stretch: (B, out) => { const { ctx } = B, s = ctx.createOscillator(), f = ctx.createBiquadFilter(), g = ctx.createGain(), n = ctx.createBufferSource(), q = ctx.createBiquadFilter(), h = ctx.createGain(); s.type = 'sawtooth'; s.frequency.value = 24; f.type = 'bandpass'; f.Q.value = 5; f.frequency.value = 700; g.gain.value = 0; n.buffer = B.pink; n.loop = true; q.type = 'bandpass'; q.Q.value = 1.1; q.frequency.value = 600; h.gain.value = 0; s.connect(f).connect(g).connect(out); n.connect(q).connect(h).connect(out); s.start(); n.start(); return { nodes: [s, n], set: (x, v, t) => { s.frequency.setTargetAtTime(20 + 46 * x, t, .04); f.frequency.setTargetAtTime(520 + 900 * x, t, .04); g.gain.setTargetAtTime(.17 * v * (.35 + x), t, .03); q.frequency.setTargetAtTime(480 + 1100 * x, t, .04); h.gain.setTargetAtTime(.2 * v, t, .03); } }; },
  // Длинный гудок свободной линии
  dial: (B, out) => { const { ctx } = B, a = ctx.createOscillator(), b = ctx.createOscillator(), f = ctx.createBiquadFilter(), g = ctx.createGain(); a.frequency.value = 425; b.frequency.value = 212.5; f.type = 'lowpass'; f.frequency.value = 900; g.gain.value = 0; const h = ctx.createGain(); h.gain.value = .35; a.connect(f); b.connect(h).connect(f); f.connect(g).connect(out); a.start(); b.start(); return { nodes: [a, b], set: (x, v, t) => g.gain.setTargetAtTime(.075 * v, t, .05) }; },
};

// Динамик в шапке вздрагивает вместе со звуком, кроме совсем тихих
const QUIET = new Set(['type', 'clock', 'turn', 'hint', 'keyup', 'capup', 'puckup']); let shook = 0;
const shake = (now) => { if (now - shook < 120 || MC.quiet.matches) return; shook = now; for (const e of document.querySelectorAll('.ear svg, .earbig svg')) e.animate([{ scale: 1.22 }, { scale: 1 }], { duration: 190, easing: 'cubic-bezier(.2,.8,.2,1)' }); };

// ---------- Живой звук ----------
const LONG = new Set(['wind', 'run', 'data', 'lost']); let far = []; // долгие звуки замолкают, когда уходят со страницы
let ac = null, bus = null, X = .5, live = new Map(); const was = {}, ears = new Set(), log = [];
const allowed = () => !navigator.userActivation || navigator.userActivation.hasBeenActive;
const wake = () => { if (!ac) { const C = window.AudioContext || window.webkitAudioContext; if (!C || !allowed()) return null; ac = new C({ latencyHint: 'interactive' }); bus = build(ac, ac.destination); bus.vol.gain.value = Site.vol; } if (ac.state === 'suspended') ac.resume(); return bus; };
const side = (o) => (o.pan != null ? o.pan : ((o.x != null ? o.x / innerWidth : X) * 2 - 1));
const play = (kind, o = {}) => {
  if (!S[kind] || !Site.sound && !o.force || document.hidden) return; const now = performance.now(), key = kind + (o.i ?? ''); if (now - (was[key] || -1e9) < (REST[kind] || 40)) return; was[key] = now;
  try { const B = wake(); if (!B) return; const v = voice(B, ac.currentTime + .004 + (o.wait || 0), { ...o, pan: side(o), gain: (LEVEL[kind] ?? 1) * (o.gain ?? 1) }); S[kind](v.K); const len = v.done(); if (kind === 'page') { for (const q of far) q.fade(ac.currentTime); far = []; } else if (LONG.has(kind)) { far.push(v); setTimeout(() => { far = far.filter((q) => q !== v); }, len * 1000 + 200); } log.push([kind, Math.round(now)]); if (log.length > 400) log.shift(); if (!QUIET.has(kind)) shake(now); for (const f of ears) f(kind); } catch (e) {}
};
// Протяжный звук: set(высота 0..1, сила 0..1), сам затихает, если его не трогать
const hold = (kind, x, v, o = {}) => {
  if (!Site.sound && !o.force || !v && !live.has(kind)) return; const B = wake(); if (!B) return; let q = live.get(kind);
  try { if (!q) { const p = ac.createStereoPanner(), out = ac.createGain(); out.gain.value = LEVEL[kind] ?? 1; out.connect(p).connect(B.inp); q = { ...LOOP[kind](B, out), p }; live.set(kind, q); log.push([kind, Math.round(performance.now())]); } q.p.pan.setTargetAtTime(clamp(side(o), -1, 1) * .7, ac.currentTime, .05); q.set(clamp(x), clamp(v), ac.currentTime); clearTimeout(q.off); q.off = setTimeout(() => letgo(kind), o.keep ?? 160); } catch (e) {}
};
const letgo = (kind) => { const q = live.get(kind); if (!q || !ac) return; live.delete(kind); clearTimeout(q.off); q.set(0, 0, ac.currentTime); setTimeout(() => { q.nodes.forEach((n) => { try { n.stop(); } catch (e) {} }); try { q.p.disconnect(); } catch (e) {} }, 400); };
// Тот же звук без колонок: для замеров и картинки волны на пульте
const render = async (kind, o = {}, sec = 1.8, rate = 44100) => {
  const ctx = new OfflineAudioContext(2, Math.ceil(sec * rate), rate), B = build(ctx, ctx.destination); B.vol.gain.value = o.vol ?? .7;
  if (LOOP[kind]) { const out = ctx.createGain(); out.gain.value = LEVEL[kind] ?? 1; out.connect(B.inp); const q = LOOP[kind](B, out); for (let i = 0; i < 24; i++) q.set(i / 24, i < 20 ? .8 : 0, i * sec / 26); }
  else for (const [k, q, t] of Array.isArray(kind) ? kind : [[kind, o, 0]]) { const v = voice(B, .01 + t, { pan: 0, ...q, gain: (LEVEL[k] ?? 1) * (q.gain ?? 1) }); S[k](v.K); v.done(); }
  return ctx.startRendering();
};

// ---------- Нажатие и отпускание: у каждой кнопки свой размер ----------
const OWN = '.port,.pill,.pt,.spool,.grab,.next,.nav a,.logo,.row,.tag,.drum button,.drawer,.ear,.earbig,.tap,.lever,.rocker,.pad,input,a.link,[data-snd=none]';
const press = (e) => { const b = e.target.closest && e.target.closest('button,summary,a.btn,label.btn,[data-snd]'); if (!b || b.disabled || b.closest(OWN)) return null; if (b.matches('.puck')) return ['puck', 'puckup', 1]; if (b.matches('.btn,.key,.go,.sel3 button')) return ['key', 'keyup', b.offsetWidth > 260 ? 1 : b.matches('.sm') ? .6 : .8]; return ['cap', 'capup', .4]; };
let down = null;
addEventListener('pointermove', (e) => { X = e.clientX / innerWidth; }, { passive: true, capture: true });
addEventListener('pointerdown', (e) => { X = e.clientX / innerWidth; if (e.button) return; down = press(e); if (down) play(down[0], { size: down[2] }); }, { passive: true, capture: true });
const up = () => { if (down) { play(down[1], { size: down[2] }); down = null; } }; addEventListener('pointerup', up, { passive: true, capture: true }); addEventListener('pointercancel', () => { down = null; }, { passive: true, capture: true });
addEventListener('click', (e) => { if (e.detail) return; const b = e.target.getBoundingClientRect && e.target.getBoundingClientRect(); if (b && b.width) X = (b.left + b.width / 2) / innerWidth; const p = press(e); if (p) { play(p[0], { size: p[2] }); play(p[1], { size: p[2], wait: .07 }); } }, { capture: true });
let over = null; addEventListener('pointerover', (e) => { if (e.pointerType !== 'mouse') return; const a = e.target.closest && e.target.closest('.nav a'); if (a && a !== over && performance.now() - (was.page || -1e9) > 1300) play('hint'); over = a; }, { passive: true, capture: true });
document.addEventListener('visibilitychange', () => { if (!ac) return; if (document.hidden) { for (const k of [...live.keys()]) letgo(k); ac.suspend(); } else if (Site.sound) ac.resume(); });
Site.on(() => { if (bus) bus.vol.gain.setTargetAtTime(Site.vol, ac.currentTime, .02); if (!Site.sound) for (const k of [...live.keys()]) letgo(k); });

return { play, hold, letgo, render, log, ears, kinds: Object.keys(S), loops: Object.keys(LOOP), PAGE, note, LEVEL };
})();
