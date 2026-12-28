class Component extends DCLogic {
  state = { a: 700, b: 4300, run: false, keep: 20, cur: null, msg: '', d: 0, c: 1, look: 0, snap: 3, open: false, net: 2 };
  el = {}; r = {};
  componentDidMount() { this.off = MC.join(this); }
  componentWillUnmount() { this.off(); cancelAnimationFrame(this.raf); }
  // Гонка ламп идёт в настоящем времени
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
