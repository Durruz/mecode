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
  // Подвал один на все страницы: при переходе меняется только верхняя полоса
  wire() {
    this.undo.forEach((f) => f()); this.undo = []; this.tail.stop(); this.pull.stop();
    const { start, goal, next } = this.el; for (const c of [this.tail, this.pull]) { c.still = MC.quiet.matches; c.skin = null; }
    if (start) { this.undo.push(MC.fit([start, goal], () => this.layStart())); this.undo.push(MC.seen(goal, () => this.arrive(), .6)); }
    if (next) this.undo.push(MC.fit([next], () => this.layNext()));
  }
  // Последний провод сам втыкается в кнопку, когда до неё долистали
  layStart() {
    const { start, goal } = this.el; if (!start || !goal || !start.offsetWidth) return;
    const w = start.offsetWidth, h = start.offsetHeight, tall = w <= 860, b = MC.at(start, goal, tall ? .5 : 0, tall ? 0 : .5); this.tail.skin = MC.SKINS[MC.tintOn('amber')];
    if (tall) this.tail.place([w + 90, b[1] - 176], MC.unit([1, -.2]), [b[0], b[1] - 6], [0, 1], { turns: 13, R: 24, t: 12, body: 44, sag: 30, K: 330, floor: h });
    else this.tail.place([-120, b[1] - 62], MC.unit([-1, -.2]), [b[0] - 6, b[1]], [1, 0], { turns: Math.max(9, b[0] / 35), R: 34, t: 16.5, body: 56, sag: 46, floor: h });
    if (!this.came && !this.tail.still && start.getBoundingClientRect().top > innerHeight * .7) { this.tail.free = true; this.tail.held = true; this.tail.tip = tall ? [b[0] + 60, b[1] - 90] : [b[0] - 190, b[1] + 26]; this.tail.wake(); }
  }
  arrive() { this.came = true; if (this.tail.p && this.tail.free) this.tail.plugIn(.7, 26, () => { MC.play('in', { x: this.el.goal ? this.el.goal.getBoundingClientRect().left : null, gain: .85 }); this.spark(); }); }
  spark = () => { const c = this.tail; if (!c.still && c.p && c.head == null && !c.free) { MC.play('run', { len: 1.25, from: -1, to: .4, base: 2, gain: .55 }); c.pulse(); } };
  // Полоса «Дальше»: при наведении штекер входит в гнездо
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
