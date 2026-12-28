class Component extends DCLogic {
  state = { agent: 0 };
  el = {};
  r = MC.refs(this, ['box', 'cv', 'p0', 'p1', 'p2', 'p3', 'p4', 'p5']);
  componentDidMount() { this.off = MC.join(this); this.line = new MC.Cord((fast) => this.paint(fast)); this.line.still = MC.quiet.matches; this.line.twang = (v) => MC.play('pluck', { v: v * .8 }); this.unfit = MC.fit([this.el.box], () => this.lay()); this.pluck = (e) => { if (e.pointerType === 'touch') return; const m = MC.local(this.el.box, e.clientX, e.clientY); this.line.pluck(m, this.was || m); this.was = m; }; this.el.box.addEventListener('pointermove', this.pluck); }
  componentWillUnmount() { this.off(); this.unfit(); this.line.stop(); }
  onSite() { this.line.dye(MC.SKINS[MC.tintOn('agents')]); }
  // Провод приходит справа и втыкается в выбранное гнездо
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
