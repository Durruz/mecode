class Component extends DCLogic {
  state = { chat: true, note: true, site: false, view: 0, key: '', toy: 'full', sel: false, cut: false };
  el = {}; r = {};
  componentDidMount() { this.off = MC.join(this); }
  componentWillUnmount() { this.off(); }
  flip(k) { return () => { MC.play(this.state[k] ? 'off' : 'on', { i: { chat: 5, note: 7, site: 8 }[k] }); this.setState((s) => ({ [k]: !s[k] })); }; }
  see(view) { return () => { MC.play('zoom', { up: view > 0, wait: .05 }); this.setState({ view }); }; }
  press(key, next) { return () => { const [k, o] = { open: ['lang'], all: ['zoom', { up: false }], full: ['zoom', { up: true }], sel: ['deal'], del: ['out', { size: .3, gain: .7 }], undo: ['undo'] }[key]; MC.play(k, { ...o, wait: .06 }); this.setState((s) => ({ key, ...next(s) })); }; }
  renderVals() {
    const s = this.state, v = s.view, en = MC.Site.lang === 'en', cam = (x, y, k) => `scale(${k}) translate(${-x / 14.4}%, ${-y / 9}%)`, c = [[0, 0, 1], [485, 98, 1.6], [62, 104, 1.6], [144, 100, 1.25]][v];
    return {
      ...MC.base(this), inChat: s.chat, inNote: s.note, inSite: s.site, empty: !s.chat && !s.note && !s.site, tapChat: this.flip('chat'), tapNote: this.flip('note'), tapSite: this.flip('site'),
      ...Object.fromEntries([0, 1, 2, 3].flatMap((i) => [['v' + i, v === i], ['see' + i, this.see(i)]])), camBoard: v < 3 ? cam(...c) : cam(0, 0, 1), camTalk: cam(...(v === 3 ? c : [0, 0, 1])), boardOn: v < 3 ? 1 : 0, talkOn: v === 3 ? 1 : 0,
      k: { [s.key || 'none']: true }, toy: s.toy, sel: s.sel ? 1 : 0, cutOne: s.cut ? 1 : 0,
      kOpen: this.press('open', (q) => ({ toy: q.toy === 'list' ? 'full' : 'list', sel: false })), kAll: this.press('all', () => ({ toy: 'all' })), kFull: this.press('full', () => ({ toy: 'near' })), kSel: this.press('sel', (q) => ({ sel: true, toy: q.toy === 'list' ? 'full' : q.toy })), kDel: this.press('del', (q) => ({ cut: true, sel: false, toy: q.toy === 'list' ? 'full' : q.toy })), kUndo: this.press('undo', () => ({ cut: false, sel: false, toy: 'full' })),
      w: en ? { board: 'The Mecode canvas: a note with the plan, Claude and Codex chats connected by wires, and the project site', talk: 'A shared chat on the canvas: three cards are wired to it, Claude and Codex answer' } : { board: 'Доска Mecode: заметка с планом, чаты Claude и Codex, соединённые проводами, и сайт проекта', talk: 'Общий чат на доске: к нему подключены три окна, отвечают Claude и Codex' },
    };
  }
}
