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
  // Штекер вошёл: свет добегает до кнопки, и она срабатывает
  leave() { this.cord.plugIn(.5, 40, () => { MC.play('in'); MC.play('run', { len: 1.2, base: 0, gain: .8, wait: .12 }); this.setState({ near: false }); const go = () => this.el.home && this.el.home.click(); if (this.cord.still) go(); else this.cord.pulse(go); }); }
  renderVals() { const en = MC.Site.lang === 'en'; return { ...MC.base(this), near: this.state.near ? 1 : 0, grab: this.grab, drag: this.drag, drop: this.drop, key: this.key, w: { plug: en ? 'Plug the cord into the Go home button' : 'Воткнуть провод в кнопку «На главную»' } }; }
}
