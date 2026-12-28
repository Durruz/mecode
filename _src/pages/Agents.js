class Component extends DCLogic {
  state = { claude: true, gpt: true, key: false, own: false, lvl: 1, x: false };
  el = {}; r = {};
  componentDidMount() { this.off = MC.join(this); }
  componentWillUnmount() { this.off(); }
  renderVals() {
    const s = this.state, en = MC.Site.lang === 'en', t = (ru, e) => (en ? e : ru), flip = (k) => () => { MC.play(s[k] ? 'off' : 'on', { i: { claude: 5, gpt: 6, key: 7, own: 8 }[k] }); this.setState({ [k]: !s[k] }); };
    const ok = { claude: s.claude, codex: s.gpt, free: s.gpt || s.key, api: s.key, open: s.key || s.own }, n = Object.values(ok).filter(Boolean).length;
    const lvl = s.lvl, step = (v) => { MC.play('slide', { n: v / 3 }); MC.play('lamp', { late: v === 3, gain: .6, wait: .05, i: v }); }, go = (v) => () => { if (v === lvl) return; step(v); this.setState({ lvl: v }); }, half = 'half', c = !s.x;
    // Четыре уровня доступа, как их понимают Claude Code и Codex
    const P = [
      ['yes', 'yes', 'yes', 'yes'], ['no', 'yes', 'yes', 'yes'], c ? [half, 'no', half, 'yes'] : [half, 'yes', 'yes', 'yes'], ['no', 'no', 'no', 'yes'],
    ].map((r) => r[lvl]);
    const notes = [
      t('Код, документы, история Git', 'Code, documents, Git history'),
      [t('Ничего не меняет', 'Changes nothing'), t('Только в папке проекта', 'Only in the project folder'), c ? t('Может выйти за папку', 'May go outside the folder') : t('Только в папке проекта', 'Only in the project folder'), t('В любом месте', 'Anywhere')][lvl],
      c ? [t('Только те, что вы разрешили в Claude Code', 'Only those you allowed in Claude Code'), t('Отклоняются', 'Declined'), t('Каждую оценивает Claude Code', 'Claude Code judges each one'), t('Любые', 'Any')][lvl] : [t('В песочнице без записи', 'In a sandbox without writing'), t('В песочнице проекта', 'In the project sandbox'), t('Выход за песочницу проверяется', 'Leaving the sandbox is reviewed'), t('Без песочницы', 'Without a sandbox')][lvl],
      lvl === 3 ? t('Включайте там, где доверяете', 'Use it where you trust the agent') : t('Есть ограничения', 'There are limits'),
    ];
    const names = [t('Читает файлы', 'Reads files'), t('Меняет файлы', 'Changes files'), t('Запускает команды', 'Runs commands'), t('Работает без ограничений', 'Works without limits')];
    return {
      ...MC.base(this), h: { claude: flip('claude'), gpt: flip('gpt'), key: flip('key'), own: flip('own') }, has: { claude: s.claude, gpt: s.gpt, key: s.key, own: s.own }, ok: Object.fromEntries(Object.entries(ok).map(([k, v]) => [k, v ? 1 : 0])),
      sum: n === 0 ? t('Включите хотя бы одно слева.', 'Switch on at least one on the left.') : n === 1 ? t('Начать можно и с одного. Второй пригодится, чтобы проверять первого.', 'One is enough to start. A second one is useful for checking the first.') : t('Двух уже хватит, чтобы один проверял другого.', 'Two are enough for one to check the other.'),
      lvl, slide: (e) => { const v = +e.target.value; step(v); this.setState({ lvl: v }); }, g0: go(0), g1: go(1), g2: go(2), g3: go(3), ...Object.fromEntries([0, 1, 2, 3].map((i) => ['e' + i, i === lvl ? 1 : 0])),
      isC: c, isX: s.x, setC: () => { this.setState({ x: false }); }, setX: () => { this.setState({ x: true }); },
      perm: names.map((name, i) => ({ name, note: notes[i], on: P[i] })), w: { who: t('Агент', 'Agent'), level: t('Уровень доступа', 'Access level') },
    };
  }
}
