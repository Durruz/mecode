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

  // Где лежат окна: в широком блоке как в программе, на телефоне сводки сверху и чат под ними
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
  // Провода с прежними именами живут дальше, новые появляются из точки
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

  // Действия с доской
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

  // Отправить вопрос: по каждому проводу бежит свет, агент получает только новое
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
