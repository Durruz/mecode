class Component extends DCLogic {
  state = { d: 'none', hash: '', fname: '', want: '', hot: false, step: 0, look: 0, base: [1, 1, 0, 0, 0], ag: [0, 0], tools: [0, 1, 1, 0, 0, 0] };
  el = {};
  r = MC.refs(this, ['box', 'word', 'back', 'front', 'goal']);
  timers = [];
  componentDidMount() { this.off = MC.join(this); this.cord = new MC.Cord((fast) => this.paint(fast)); this.cord.still = MC.quiet.matches; this.unfit = MC.fit([this.el.box, this.el.word], () => this.lay()); this.mute = MC.harp(this.cord, this.el.box); if (!this.cord.still) { const go = () => (this.cord.p ? (MC.play('wind', { n: this.turns, len: 1.7, gain: .8 }), this.cord.sprout(1.7, () => { MC.play('in', { x: this.el.goal ? this.el.goal.getBoundingClientRect().right - 60 : null }); this.cord.pulse(); })) : this.timers.push(setTimeout(go, 60))); (document.fonts ? document.fonts.ready : Promise.resolve()).then(() => this.off && go()); } }
  componentDidUpdate() { if (this.lang !== MC.Site.lang) { this.lang = MC.Site.lang; this.lay(); } }
  componentWillUnmount() { this.off(); this.off = null; this.unfit(); this.mute(); this.cord.stop(); this.timers.forEach(clearTimeout); }
  onSite() { const s = MC.SKINS[MC.tintOn('download')]; if (this.cord.skin !== s) this.cord.dye(s); }
  // Провод входит слева, обвивает заголовок и втыкается в кнопку
  lay() {
    const { box, word, goal } = this.el; if (!box || !word || !box.offsetWidth) return; const w = box.offsetWidth, tall = w <= 860, fs = parseFloat(getComputedStyle(word).fontSize), k = fs / 162, b = MC.at(box, goal, .82, 0), en = MC.Site.lang === 'en';
    const look = MC.wind(box, word, { R: fs * .6, t: 19 * k, pre: 40 * k, Rf: 14 * k, mid: en ? .53 : .56 }); if (!look) return; this.turns = look.marks.length; this.cord.skin = MC.SKINS[MC.tintOn('download')];
    this.cord.place([-190, look.cy + 30], [-1, 0], [b[0], b[1] - 6], [0, 1], { ...look, t: 19 * k, body: Math.max(34, 52 * k), slack: 1.12, K: 260, heavy: .5, floor: box.offsetHeight - 20, run: 1.4 });
  }
  paint(fast) { const { box, back, front } = this.el; if (!box || !front) return; const lag = fast ? this.cord.lag : 0, [g, d] = MC.sheet(front, box, lag), [z] = MC.sheet(back, box, lag); this.cord.draw(g, d, [null, MC.RINGS.teal], fast, z); }
  spark = () => { const c = this.cord; if (!c.still && c.p && c.head == null && !c.grow) c.pulse(); };

  // SHA-256 считается в браузере, файл не покидает компьютер
  async sum(buf, fname) {
    this.setState({ d: 'busy', fname }); let hash = '';
    try { hash = [...new Uint8Array(await crypto.subtle.digest('SHA-256', buf))].map((x) => x.toString(16).padStart(2, '0')).join(''); } catch (e) { hash = this.slow(new Uint8Array(buf)); }
    this.timers.push(setTimeout(() => { this.judge(this.state.want, hash); this.setState({ d: 'done', hash }); }, MC.quiet.matches ? 0 : 500));
  }
  turn(e, lang) { MC.play('lang', { wait: .05 }); MC.swap(e.currentTarget.getBoundingClientRect(), location.origin + MC.link('download', lang)); }
  slow(m) { // запасной расчёт, если браузер не даёт встроенный
    const K = [], H = []; for (let n = 2; K.length < 64; n++) { let p = true; for (let q = 2; q * q <= n; q++) if (n % q === 0) { p = false; break; } if (p) { if (H.length < 8) H.push((n ** .5 % 1) * 2 ** 32 | 0); K.push((n ** (1 / 3) % 1) * 2 ** 32 | 0); } }
    const n = m.length, b = new Uint8Array(((n + 8 >> 6) + 1) * 64), v = new DataView(b.buffer), w = new Int32Array(64), R = (x, c) => x >>> c | x << 32 - c; b.set(m); b[n] = 128; v.setUint32(b.length - 8, Math.floor(n / 2 ** 29)); v.setUint32(b.length - 4, n * 8 >>> 0);
    for (let o = 0; o < b.length; o += 64) { let [a, B, c, d, e, f, g, h] = H; for (let i = 0; i < 64; i++) { if (i < 16) w[i] = v.getInt32(o + i * 4); else { const x = w[i - 15], y = w[i - 2]; w[i] = w[i - 16] + (R(x, 7) ^ R(x, 18) ^ x >>> 3) + w[i - 7] + (R(y, 17) ^ R(y, 19) ^ y >>> 10) | 0; } const t1 = h + (R(e, 6) ^ R(e, 11) ^ R(e, 25)) + (e & f ^ ~e & g) + K[i] + w[i] | 0, t2 = (R(a, 2) ^ R(a, 13) ^ R(a, 22)) + (a & B ^ a & c ^ B & c) | 0; h = g; g = f; f = e; e = d + t1 | 0; d = c; c = B; B = a; a = t1 + t2 | 0; } [a, B, c, d, e, f, g, h].forEach((x, i) => { H[i] = H[i] + x | 0; }); }
    return H.map((x) => (x >>> 0).toString(16).padStart(8, '0')).join('');
  }
  // Итог сверки слышно: совпало, не совпало или сравнивать пока не с чем
  verdict(want, hash) { const w = want.trim().toLowerCase().match(/[0-9a-f]{64}/), own = MC.Site.rel.sha; if (w) return w[0] === hash ? 'yes' : 'no'; return this.sample ? 'none' : own ? own === hash ? 'same' : 'other' : 'none'; }
  judge(want, hash) { const v = this.verdict(want, hash); MC.play({ yes: 'done', same: 'done', none: 'ok' }[v] || 'no', { pan: .3 }); }
  read = (f) => { if (!f) return; this.sample = false; MC.play('flip'); MC.play('data', { wait: .14 }); f.arrayBuffer().then((b) => this.sum(b, f.name)); };
  demo = () => { MC.play('data', { wait: .1 }); const t = 'Mecode'; this.sample = true; this.setState({ want: '' }); this.sum(new TextEncoder().encode(t).buffer, MC.Site.lang === 'en' ? 'example: the word “Mecode”' : 'пример: слово «Mecode»'); };

  renderVals() {
    const s = this.state, { Site } = MC, en = Site.lang === 'en', t = (ru, e) => (en ? e : ru), ids = ['lang', 'base', 'agents', 'look', 'tools', 'end'], id = ids[s.step];
    const T = [['Clay', '#262624', '#1f1e1d', '#30302e', '#faf9f5', '#e8957a', '#2a130a'], ['Orbit', '#12151f', '#0e111a', '#1c2030', '#f3f4fc', '#bbafff', '#171233'], ['Studio', '#13171b', '#101417', '#1b2126', '#eaf2ef', '#71debf', '#07251d'], ['Paper', '#faf9f5', '#eceadf', '#ffffff', '#212c27', '#286448', '#ffffff'], ['Focus', '#1a1614', '#141110', '#241e1b', '#f6efe8', '#f2a65f', '#2c1704'], ['Terminal', '#060a08', '#0b120e', '#0f1713', '#dbe9df', '#73c290', '#06210f']], th = T[s.look];
    const go = (step) => () => this.setState({ step }), names = [t('Язык', 'Language'), t('Основа', 'Basics'), t('Агенты', 'Agents'), t('Дизайн', 'Design'), t('Программы', 'Programs'), t('Итог', 'Summary')];
    const P = [['WebView2', t('Окно Mecode', 'The Mecode window')], [t('Git и Git Bash', 'Git and Git Bash'), t('Изменения файлов, команда агентов', 'File changes, agent team')], ['Node.js', t('Плагины для агентов', 'Plugins for agents')], ['Python', t('FreeHand и Code Mode', 'FreeHand and Code Mode')], ['uv', t('Плагины на Python', 'Python plugins')]];
    const set = (k, i, v) => this.setState((q) => ({ [k]: q[k].map((x, j) => (j === i ? v : x)) })), wait = (f, ms) => this.timers.push(setTimeout(f, MC.quiet.matches ? 0 : ms)), A = s.ag, ready = A.filter((x) => x === 4).length;
    const verdict = this.verdict(s.want, s.hash), ver = Site.rel.v;
    return {
      ...MC.base(this), spark: this.spark, d: { [s.d]: true }, fname: s.fname, hash: s.hash.replace(/(.{8})/g, '$1 ').trim(), want: s.want, typeHash: (e) => { const want = e.target.value; if (s.d === 'done' && want !== s.want) this.judge(want, s.hash); this.setState({ want }); }, pickFile: (e) => this.read(e.target.files[0]), demo: this.demo, again: () => this.setState({ d: 'none' }),
      hot: s.hot ? 1 : 0, over: (e) => { e.preventDefault(); if (!s.hot) this.setState({ hot: true }); }, leave: () => this.setState({ hot: false }), dropFile: (e) => { e.preventDefault(); this.setState({ hot: false }); this.read(e.dataTransfer.files[0]); },
      verdict: { yes: 'yes', same: 'yes', none: 'none' }[verdict] || 'no', verdictText: { same: t(`Совпадает с файлом из выпуска ${ver}.`, `It matches the file from release ${ver}.`), other: t(`Не совпадает с выпуском ${ver}. Если это другая версия, вставьте строку из её выпуска, иначе не запускайте файл.`, `It does not match release ${ver}. If this is another version, paste the line from its release, otherwise do not run the file.`), none: t('Это пример. Файл установщика страница сравнит с выпуском сама.', 'This is an example. The page compares an installer with the release by itself.'), yes: t('Совпадает. Файл тот самый.', 'They match. This is the right file.'), no: t('Не совпадает. Не запускайте этот файл.', 'They do not match. Do not run this file.') }[verdict],
      skinWiz: `--wp: ${th[1]}; --wn: ${th[2]}; --wr: ${th[3]}; --wt: ${th[4]}; --wa: ${th[5]}; --wi: ${th[6]}`, stepsL: names.map((name, i) => ({ name, mark: i < s.step ? '✓' : i + 1, on: i === s.step ? 1 : 0, go: go(i) })), p: { [id]: true }, first: s.step === 0, more: s.step < 5, prev: go(Math.max(0, s.step - 1)), fwd: go(Math.min(5, s.step + 1)),
      title: [t('На каком языке работать?', 'Which language do you prefer?'), t('Всё ли готово к работе?', 'Is everything ready?'), t('Кто будет работать?', 'Who will do the work?'), t('Как будет выглядеть Mecode?', 'How should Mecode look?'), t('Инструменты для работы', 'Tools for your work'), t('Готово', 'Done')][s.step],
      isRu: !en, isEn: en, ruOn: (e) => { if (en) this.turn(e, 'ru'); }, enOn: (e) => { if (!en) this.turn(e, 'en'); },
      progs: P.map(([name, what], i) => ({ name, what, s: ['no', 'yes', 'run'][s.base[i]], state: [t('нет', 'missing'), t('готово', 'ready'), t('ставится', 'installing')][s.base[i]] })), needs: s.base.includes(0) && !s.base.includes(2), install: () => { [2, 3, 4].forEach((i, n) => { wait(() => set('base', i, 2), n * 700); wait(() => { set('base', i, 1); MC.play('lamp', { i, gain: .8 }); }, n * 700 + 700); }); },
      ags: [['Claude Code', t('Агент Anthropic, работает с подпиской Claude', 'Anthropic’s agent, works with a Claude subscription')], ['Codex', t('Агент OpenAI, работает с подпиской ChatGPT', 'OpenAI’s agent, works with a ChatGPT subscription')]].map(([name, what], i) => ({ name, what, s: ['no', 'run', 'half', 'run', 'yes'][A[i]], label: [t('Установить', 'Install'), t('Ставится', 'Installing'), t('Войти', 'Sign in'), t('Жду браузер', 'Waiting'), t('Готово', 'Done')][A[i]], off: A[i] % 2 === 1 || A[i] === 4, act: () => { const v = A[i]; set('ag', i, v + 1); wait(() => { set('ag', i, v + 2); MC.play(v ? 'ok' : 'lamp', { base: 3 + i * 2 }); }, 1000); } })),
      looks: T.map((q, i) => ({ name: q[0], c: q[5], on: i === s.look, pick: () => { MC.play('note', { f: MC.sound && MC.sound.note(i + 3), gain: .6, wait: .03 }); this.setState({ look: i }); } })), tools: ['PowerShell 7', 'GitHub CLI', 'ripgrep', '7-Zip', 'Rustup', 'Go'].map((name, i) => ({ name, on: !!s.tools[i], flip: () => { MC.play(s.tools[i] ? 'off' : 'on', { i: i + 3, gain: .8 }); set('tools', i, s.tools[i] ? 0 : 1); } })),
      total: ready ? t(`Подключено агентов: ${ready}. Первая задача только читает файлы и ничего не меняет.`, `Agents connected: ${ready}. The first task only reads files and changes nothing.`) : t('Агентов пока нет. Вернитесь на шаг «Агенты» или подключите их позже.', 'No agents yet. Go back to the Agents step or connect them later.'),
    };
  }
}
