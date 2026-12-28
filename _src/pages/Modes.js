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
  // Кто стоит на карточках
  crew() { const { mode, who } = this.state, w = who[mode]; return mode === 'pair' ? [w[0], w[1], w[0]] : mode === 'team' ? w : [w[0]]; }
  links() { return { pair: [[0, 1], [1, 2]], team: [[0, 1], [0, 2], [1, 3], [2, 3]], auto: [[0, 1]] }[this.state.mode]; }
  // Сценарий: что происходит на каждом шаге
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
  // Пока агент занят, слышно, как он печатает: у каждого свой голос
  tap(t) { const q = this.script()[this.state.i]; if (!q || !q.now || t < (this.tapAt || 0)) return; const k = q.now[Math.random() * q.now.length | 0], e = this.el.cards[k], b = e && e.getBoundingClientRect(); this.tapAt = t + 62 + Math.random() * 130 + (Math.random() < .12 ? 260 : 0); MC.play('type', { i: this.crew()[k], pan: b ? (b.left + b.width / 2) / innerWidth * 2 - 1 : 0 }); }
  pause = () => { MC.play(this.state.paused ? 'resume' : 'pause', { wait: .03 }); this.setState((s) => ({ paused: !s.paused })); };
  stop = () => { MC.play('pause', { wait: .03 }); cancelAnimationFrame(this.raf); this.setState({ on: false, i: -1, end: false, log: [], sec: 0, paused: false }); };
  pick(mode) { return () => { this.touched = true; if (mode === this.state.mode) return; MC.play('note', { f: MC.sound && MC.sound.note({ pair: 3, team: 5, auto: 7 }[mode]), gain: .7, wait: .05 }); cancelAnimationFrame(this.raf); this.sum = 0; this.setState({ mode, on: false, i: -1, end: false, log: [], sec: 0, paused: false, moved: false }); }; }
  swap(k) { return () => { this.touched = true; this.setState((s) => { const w = s.who[s.mode].slice(), j = s.mode === 'pair' && k === 2 ? 0 : k; w[j] = (w[j] + 1) % 3; MC.play('note', { f: MC.sound && MC.sound.note(w[j] * 3), gain: .7, wait: .03 }); return { who: { ...s.who, [s.mode]: w }, end: false, i: -1, log: [], sec: 0 }; }); }; }
  // Провода над карточками, свет бежит при передаче работы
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
