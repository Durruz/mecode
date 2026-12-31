class Component extends DCLogic {
  el = {};
  r = MC.refs(this, ['line', 'cv', 'grip']);
  V = [['0.4', '12 декабря', 'December 12'], ['0.7', '15 декабря', 'December 15'], ['0.8', '16 декабря', 'December 16'], ['0.9', '18 декабря', 'December 18'], ['0.10', '22 декабря', 'December 22'], ['0.11', '22 декабря', 'December 22'], ['0.12', '23 декабря', 'December 23'], ['0.13', '27 декабря', 'December 27'], ['0.14', '', ''], ['0.14.2', '29 декабря', 'December 29'], ['0.15.1', '31 декабря', 'December 31'], ['0.15.2', '', '']];
  state = { i: this.last(), up: 'idle', part: 0 };
  // Последняя вышедшая версия: её и показываем первой
  last() { const v = MC.Site.rel.v; return Math.max(0, this.V.findLastIndex(([x]) => !MC.newer(x, v))); }
  when(i, en) { const [v, ru, e] = this.V[i], r = MC.Site.rel; if (ru) return en ? e : ru; if (MC.newer(v, r.v)) return en ? 'coming next' : 'готовится'; if (!r.date || i !== this.last()) return ''; return new Date(r.date + 'T12:00:00').toLocaleDateString(en ? 'en-US' : 'ru-RU', { day: 'numeric', month: 'long' }); }
  componentDidMount() { this.off = MC.join(this); this.at = this.state.i / (this.V.length - 1); this.unfit = MC.fit([this.el.line], () => this.draw()); }
  componentWillUnmount() { this.off(); this.unfit(); cancelAnimationFrame(this.raf); cancelAnimationFrame(this.uf); clearTimeout(this.ut); }
  // Вышла новая версия, а рукоятку ещё не трогали: встаём на неё
  onSite() { const i = this.last(); if (!this.moved && i !== this.state.i) { this.at = i / (this.V.length - 1); this.setState({ i }); } this.draw(); }
  // Рукоятка сжимает витки с одной стороны и растягивает с другой
  draw(fast) {
    const { line, cv, grip } = this.el; if (!line || !cv || !line.offsetWidth) return; const [g, d] = MC.sheet(cv, line, fast ? 27 : 0), w = line.offsetWidth, pad = parseFloat(getComputedStyle(line).paddingLeft), k = w < 700 ? .62 : 1, x = pad + (w - pad * 2) * this.at, y = line.offsetHeight / 2, N = w < 700 ? 13 : 24;
    const p = []; for (let i = 0; i <= 24; i++) p.push([-60 + (w + 120) * i / 24, y]); const u = (q) => (q + 60) / (w + 120), h = u(x);
    MC.coil(g, p, { turns: N * 2, R: 36 * k, t: 15 * k, per: 30, lead: 0, ramp: 0, angle: (q) => (q < h ? q / h * N : N + (q - h) / (1 - h) * N) * MC.TAU, dpr: d, fast, gloss: 1.2, shadow: [6, 18, 16, .4], skin: MC.SKINS[MC.tintOn('news')] });
    if (grip) grip.style.transform = `translate(${x}px, ${y}px) translate(-50%, -50%)`;
  }
  go(i) {
    this.moved = true; if (i === this.state.i) return; MC.play('slide', { n: i / (this.V.length - 1) }); MC.play('roll', { wait: .06, gain: .8 }); this.setState({ i }); cancelAnimationFrame(this.raf); const to = i / (this.V.length - 1); if (MC.quiet.matches) { this.at = to; this.draw(); return; }
    let v = 0, was = 0; const step = (t) => { const dt = was ? Math.min(.033, (t - was) / 1000) : .016; was = t; for (let s = 0; s < 4; s++) { v += ((to - this.at) * 260 - v * 20) * dt / 4; this.at += v * dt / 4; } const on = Math.abs(v) > .002 || Math.abs(to - this.at) > .0004; if (!on) this.at = to; MC.hum('stretch', this.at, on ? Math.min(1, Math.abs(v) * .7) : 0, { pan: this.at * 2 - 1 }); this.draw(on); if (on) this.raf = requestAnimationFrame(step); }; this.raf = requestAnimationFrame(step);
  }
  update = () => { let was = 0; const fast = MC.quiet.matches ? 20 : 1; this.setState({ up: 'load', part: 0 }); const step = (t) => { const dt = was ? Math.min(60, t - was) : 0; was = t; const part = Math.min(100, this.state.part + dt * .035 * fast); const a = this.state.part; if (Math.floor(part / 7) !== Math.floor(a / 7) && part < 62) MC.play('tick', { n: part / 70, gain: .8 }); if (a < 62 && part >= 62) MC.play('on', { i: 7 }); if (a < 82 && part >= 82) MC.play('pause'); this.setState({ part }); if (part < 100) this.uf = requestAnimationFrame(step); else { MC.play('boot'); this.ut = setTimeout(() => this.setState({ up: 'done' }), 350); } }; this.uf = requestAnimationFrame(step); };
  renderVals() {
    const { i, up, part } = this.state, en = MC.Site.lang === 'en', v = this.V[i][0], minor = +v.split('.')[1], two = minor > 9, t = (ru, e) => (en ? e : ru);
    return {
      ...MC.base(this), i, lastIndex: this.V.length - 1, now: v, date: this.when(i, en), slide: (e) => this.go(+e.target.value), marks: this.V.map((q, k) => ({ v: q[0], on: k === i ? 1 : 0, go: () => this.go(k) })), ...Object.fromEntries(this.V.map((_, k) => ['v' + k, k === i])), pic: i > 5 ? 1 : 0,
      tens: two ? '-1em' : '0em', tensW: two ? '.48em' : '0em', ones: -(minor % 10) + 'em', patch: v.split('.')[2] ? 1 : 0, patchNumber: v.split('.')[2] || '',
      up: { [up]: true }, upMenu: up !== 'idle', upNow: up === 'done' ? MC.Site.rel.v : MC.newer('0.13.1', MC.Site.rel.v) ? '0.12.1' : '0.13.0', upPart: part + '%', upText: part < 62 ? t('Скачиваю ' + MC.Site.rel.v, 'Downloading ' + MC.Site.rel.v) : part < 82 ? t('Проверяю подпись', 'Checking the signature') : t('Сохраняю черновики и перезапускаюсь', 'Saving drafts and restarting'), upOpen: () => { if (up === 'idle') { MC.play('lamp', { wait: .08 }); this.setState({ up: 'found' }); } }, upGo: this.update, upBack: () => { this.setState({ up: 'idle', part: 0 }); },
      w: en ? { version: 'Version', p6: 'Mecode 0.12: a picture drawn by Codex in the chat, Orbit design', p7: 'Mecode 0.13: the agent’s plan above the message field', p8: 'Mecode 0.14: the chat canvas', p9: 'Mecode 0.14.2: a team at work', p10: 'Four chats split a task, write code and tests, then review the result', p11: 'Mecode 0.15.2: the Changes tab with tests, a difference and a comment on a line' } : { version: 'Версия', p6: 'Mecode 0.12: картинка Codex прямо в чате, оформление Orbit', p7: 'Mecode 0.13: план агента над полем ввода', p8: 'Mecode 0.14: доска чатов', p9: 'Mecode 0.14.2: команда за работой', p10: 'Четыре чата делят задачу, пишут код и тесты, затем проверяют результат', p11: 'Mecode 0.15.2: вкладка «Изменения» с тестами, разницей и замечанием к строке' },
    };
  }
}
