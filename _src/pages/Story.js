// Четыре страницы со старыми адресами: Claude Code, Codex CLI, харнесс и устройство. У каждой своя сценка на первом экране
class Component extends DCLogic {
  state = { step: 4, on: true, at: 0, copied: false };
  el = {};
  r = MC.refs(this, ['box', 'from', 'to', 'word', 'back', 'front', 'layers', 'wires']);
  timers = [];
  componentDidMount() {
    this.off = MC.join(this); this.still = MC.quiet.matches; const { box, word, layers, from } = this.el; this.undo = [];
    if (layers) { this.undo.push(MC.fit([layers], () => this.wires())); return; }
    this.cord = new MC.Cord((fast) => this.paint(fast)); this.cord.still = this.still; this.undo.push(MC.fit([box, word || from], () => this.lay()));
    if (word) { this.undo.push(MC.harp(this.cord, box)); if (!this.still) this.when(() => this.wrap()); } else if (!this.still) { this.setState({ step: 0 }); this.undo.push(MC.seen(from, () => this.when(() => this.go()), .2)); }
  }
  componentWillUnmount() { this.off(); this.off = null; this.undo.forEach((f) => f()); this.timers.forEach(clearTimeout); cancelAnimationFrame(this.raf); if (this.cord) this.cord.stop(); }
  onSite() { if (this.cord) { const s = MC.SKINS[MC.tintOn(this.props.page)]; if (this.cord.skin !== s) this.cord.dye(s); } else this.wires(); }
  later(f, ms) { this.timers.push(setTimeout(f, ms)); }
  // Когда шрифты загружены и провод разложен
  when(f) { const go = () => (this.cord.p ? f() : this.later(go, 60)); (document.fonts ? document.fonts.ready : Promise.resolve()).then(() => this.off && go()); }

  lay() {
    const { box, word, from, to } = this.el; if (!box || !box.offsetWidth) return; const w = box.offsetWidth; this.cord.skin = MC.SKINS[MC.tintOn(this.props.page)];
    if (word) { // провод вокруг слова «модель» и есть харнесс
      const fs = parseFloat(getComputedStyle(word).fontSize), k = fs / 162, look = MC.wind(box, word, { R: fs * .6, t: 19 * k, pre: 40 * k, Rf: 14 * k, mid: MC.Site.lang === 'en' ? .53 : .57 }); if (!look) return;
      this.cord.place([-120, look.cy + 40], [-1, 0], [w + 120, look.cy + 20], [1, 0], { ...look, t: 19 * k, body: 50 * k, slack: 1.12, K: 260, heavy: .5, floor: box.offsetHeight }); return;
    }
    const a = MC.at(box, from), b = MC.at(box, to), k = w < 700 ? .74 : 1; this.cord.place([a[0] + 4, a[1]], [-1, 0], [b[0], b[1] - 3], [0, 1], { turns: Math.max(8, Math.round(Math.hypot(b[0] - a[0], b[1] - a[1]) / 17 / k)), R: 17 * k, t: 8.6 * k, body: 38 * k, sag: 24, K: 330, floor: box.offsetHeight });
  }
  paint(fast) {
    const { box, back, front } = this.el, c = this.cord; if (!box || !front) return; const lag = fast ? c.lag : 0, [g, d] = MC.sheet(front, box, lag), z = back ? MC.sheet(back, box, lag)[0] : null;
    if (c.grow && c.grow.time < 0 && c.grow.k <= 0) { c.grow = null; this.bare = true; } if (this.bare) return; const ring = MC.RINGS[this.props.page === 'codex' ? 'violet' : 'coral'];
    c.draw(g, d, [back ? null : ring, ring], fast, z);
  }

  // Харнесс наматывается на модель и сматывается обратно
  wrap() { const c = this.cord; this.bare = false; MC.play('wind', { n: c.look.marks.length, len: 1.5, gain: .8 }); c.sprout(1.5, () => c.pulse()); }
  flip = () => { const on = !this.state.on, c = this.cord; MC.play('lever', { on }); this.setState({ on }); if (!c.p) return; if (this.still) { this.bare = !on; c.wake(); return; } if (on) this.wrap(); else { c.head = null; c.grow = { k: 1, time: -.7 }; c.wake(); } };

  // Команда уходит из терминала в окно, агент проходит план
  go = () => {
    this.timers.forEach(clearTimeout); this.timers = []; if (this.el.layers) return this.travel(); if (this.still) return this.setState({ step: 4 });
    this.setState({ step: 0 }); MC.play('run', { len: 1, from: 0, to: .6, base: 1, gain: .7 }); this.cord.pulse(() => [1, 2, 3, 4].forEach((step, i) => this.later(() => { this.setState({ step }); MC.play(step === 4 ? 'ok' : 'lamp', { i: step + 2, gain: .7, pan: .5 }); }, 350 + i * 850)));
  };

  // Сообщение проходит слои программы до агента и возвращается
  travel() {
    if (this.still) { this.setState({ at: 7 }); return; } cancelAnimationFrame(this.raf); let was = 0, p = 0, last = -1; this.setState({ at: 1 }); MC.play('page', { page: 'news' });
    const step = (t) => { p += was ? Math.min(.05, (t - was) / 1000) / .85 : 0; was = t; const k = Math.min(6, Math.floor(p)); if (k !== last) { last = k; this.setState({ at: k + 1 }); MC.play(k === 6 ? 'ok' : 'lamp', { i: 3 + (k < 4 ? k : 6 - k), gain: .7, pan: .4 }); } this.head = p < 6 ? p : null; this.wires(); if (p < 6) this.raf = requestAnimationFrame(step); }; this.raf = requestAnimationFrame(step);
  }
  wires() {
    const { layers, wires } = this.el; if (!layers || !wires || !layers.offsetWidth) return; const [g, d] = MC.sheet(wires, layers), l = [...layers.querySelectorAll('.lplate')], h = this.head, now = MC.SKINS[MC.tintOn(this.props.page)].base, k = layers.offsetWidth < 460 ? .8 : 1;
    for (let i = 0; i < 3; i++) for (const back of [0, 1]) { const x = back ? .72 : .5, a = MC.at(layers, l[i], x, 1), b = MC.at(layers, l[i + 1], x, 0), p = [0, 1, 2, 3, 4].map((q) => [a[0], a[1] - 3 + (b[1] - a[1] + 6) * q / 4]), seg = back ? 5 - i : i, on = h != null && Math.floor(h) === seg, q = h - seg; MC.thread(g, p, { turns: 4.5, R: 13 * k, t: 6.4 * k, lean: .42, ramp: .12, color: now, dpr: d, head: on ? (back ? 1 - q : q) : null }); }
  }
  copy = () => { const say = () => { MC.play('ok', { pan: .4 }); this.setState({ copied: true }); this.later(() => this.setState({ copied: false }), 1800); }; if (navigator.clipboard) navigator.clipboard.writeText('cargo run --manifest-path desktop/Cargo.toml').then(say, () => {}); };

  renderVals() {
    const { step, on, at, copied } = this.state, en = MC.Site.lang === 'en', t = (ru, e) => (en ? e : ru), page = this.props.page;
    const plan = page === 'codex' ? [t('Посмотреть стартовый экран', 'Look at the start screen'), t('Нарисовать закат', 'Draw the sunset'), t('Поставить картинку на экран', 'Put the picture on the screen'), t('Проверить сборку', 'Check the build')] : [t('Найти, где считаются скидки', 'Find where discounts are calculated'), t('Исправить округление', 'Fix the rounding'), t('Добавить тесты на граничные суммы', 'Add tests for edge amounts'), t('Прогнать все тесты', 'Run all tests')];
    const lit = at ? [0, 1, 2, 3, 2, 1, 0][at - 1] : -1;
    return {
      ...MC.base(this), plan: plan.map((text, i) => ({ text, s: i < step ? 'ok' : i === step ? 'now' : 'wait' })), ready: step >= 4 ? 1 : 0, led: step >= 4 ? 'oklch(.76 .16 152)' : '#e8957a', go: this.go, on, off: !on, flip: this.flip,
      at: { a0: lit === 0 ? 1 : 0, a1: lit === 1 ? 1 : 0, a2: lit === 2 ? 1 : 0, a3: lit === 3 ? 1 : 0 },
      trail: [t('и проследить, как оно дойдёт до агента', 'and watch how it reaches the agent'), t('Вы пишете «@claude, проверь чек».', 'You write “@claude, check the receipt”.'), t('Сервер на этом же компьютере принимает его.', 'The server on the same computer takes it.'), t('Ядро ставит ход в очередь и собирает контекст.', 'The core queues the turn and collects the context.'), t('Агент работает в папке проекта.', 'The agent works in the project folder.'), t('Ядро записывает ответ в чат на диске.', 'The core saves the answer to the chat on disk.'), t('Сервер передаёт его окну.', 'The server passes it to the window.'), t('Ответ и изменения Git видны в чате.', 'The answer and Git changes are in the chat.')][at],
      shot: '/mecode/' + (en ? 'img/plan-en.webp' : MC.rel().soon ? 'plan-0.13.webp' : 'img/plan.webp'), copy: this.copy, copied, fresh: !copied, w: { go: t('Показать ещё раз', 'Show it again'), lever: t('С харнессом', 'With a harness') },
    };
  }
}
