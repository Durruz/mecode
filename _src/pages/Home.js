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
    if (!this.cord.still) { this.setState({ step: 0 }); const go = () => { if (!this.cord.p) return this.later(go, 60); MC.play('wind', { n: this.cord.look.marks.length, len: 1.9 }); this.cord.sprout(1.9, () => { this.plugSound(); this.answer(); }); }; (document.fonts ? document.fonts.ready : Promise.resolve()).then(() => this.off && go()); }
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

  // Провод выходит из окна Claude, обвивает слово и приходит к Codex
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
    // Чем дальше тянут штекер, тем туже провод стягивает слово
    const tight = 1 - .2 * MC.clamp((far - 330) / 700); c.look.wide = tight < 1 ? (u) => c.look.wide0(u) * tight : c.look.wide0;
    c.draw(g, d, [MC.RINGS.coral, MC.RINGS.violet], fast, z);
    const m = c.look.body / 2 + 4; if (plug) plug.style.transform = `translate(${c.tip[0] - c.dir[0] * m}px, ${c.tip[1] - c.dir[1] * m}px) rotate(${Math.atan2(c.dir[0], -c.dir[1])}rad)`;
  }

  // Крупный провод вкручивается в плашки вместе с прокруткой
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

  // Штекер можно вынуть и воткнуть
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
      ...MC.base(this), sound: Site.sound, mute: !Site.sound, ear: () => MC.speak(!Site.sound), plugged, out: !plugged, near: near ? 1 : 0, lost, think: step >= 2 && step < 5, s1: step >= 1 && !lost, q0: q === 0, q1: q === 1, q2: q === 2, a0: done && q === 0, a1: done && q === 1, a2: done && q === 2, d0: q === 2, d1: q === 0, d2: q === 1,
      dot: step >= 5 || lost ? 'oklch(.76 .16 152)' : '#e8957a', grab: this.grab, drag: this.drag, drop: this.drop, plugKey: this.plugKey, toggle: this.toggle, send: this.send,
      spools: Object.keys(names).map((k, i) => ({ name: names[k], color: MC.css(MC.SKINS[k].base), on: k === now, pick: () => { MC.play('dye', { i: i + 2 }); Site.set({ tint: k }); } })),
      w: en ? { planet: 'The page Claude built: a planet with rings', send: 'Send to Codex', cord: 'Cord color', plug: plugged ? 'Unplug the cord' : 'Plug the cord in' } : { planet: 'Страница, которую сделал Claude: планета с кольцами', send: 'Отправить Codex', cord: 'Цвет провода', plug: plugged ? 'Вынуть провод' : 'Вставить провод' },
    };
  }
}
