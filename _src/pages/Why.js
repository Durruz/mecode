class Component extends DCLogic {
  state = { on: false };
  el = {};
  r = MC.refs(this, ['desk', 'cv']);
  componentDidMount() { this.off = MC.join(this); this.k = this.state.on ? 1 : 0; this.unfit = MC.fit([this.el.desk], () => this.draw()); this.unsee = MC.seen(this.el.desk, () => {}); }
  componentWillUnmount() { this.off(); this.unfit(); this.unsee(); cancelAnimationFrame(this.raf); }
  // Рычаг собирает разбросанные окна в доску, провода дотягиваются следом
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
