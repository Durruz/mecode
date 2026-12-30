class Component extends DCLogic {
  state = { open: false, hop: '0', float: false };
  el = {};
  r = MC.refs(this, ['nav', 'plug']);
  componentDidMount() { this.page = this.props.page; this.off = MC.join(this); this.unfit = MC.fit([this.el.nav], () => this.seat()); this.seat(); this.y = 0;
    // Листают вверх — шапка возвращается поверх страницы
    this.roll = () => { const y = window.scrollY, up = y < this.y - 4, down = y > this.y + 4; if (up || down) this.y = y; const float = y > 420 && (up || this.state.float && !down); if (float !== this.state.float) this.setState({ float, open: false }); }; addEventListener('scroll', this.roll, { passive: true }); }
  componentDidUpdate() { this.seat(); if (this.page !== this.props.page) { this.page = this.props.page; if (this.state.open || this.state.float) this.setState({ open: false, float: false }); this.y = 0; } }
  componentWillUnmount() { this.off(); this.unfit(); clearTimeout(this.t); removeEventListener('scroll', this.roll); }
  // Штекер переезжает в гнездо открытой страницы
  seat() {
    const { nav, plug } = this.el, a = nav && nav.querySelector('[aria-current=page]'); if (!nav || !plug || !a || !a.offsetParent) return;
    const x = a.offsetLeft + a.offsetWidth / 2; if (x === this.x) return;
    const was = this.x; this.x = x; plug.style.setProperty('--x', x + 'px');
    if (was != null && !MC.quiet.matches && this.lang === MC.Site.lang) { this.setState({ hop: x > was ? '1' : '2' }); clearTimeout(this.t); this.t = setTimeout(() => this.setState({ hop: '0' }), 600); }
    this.lang = MC.Site.lang;
  }
  renderVals() {
    const page = this.props.page || 'home', { Site } = MC, en = Site.lang === 'en', open = this.state.open, b = MC.base(this), skin = MC.SKINS[MC.tintOn(page)].base, file = page === 'download';
    return {
      ...b, page, open, float: this.state.float ? 1 : 0, hop: this.state.hop, cord: MC.css(skin), sound: Site.sound, mute: !Site.sound, inkOpen: open ? 'color: #fafaf8; z-index: 2' : '',
      cur: { [page]: 'page' }, seated: ['board', 'modes', 'why', 'agents', 'news'].includes(page) ? 1 : 0,
      menu: () => { this.setState({ open: !open }); },
      get: file ? b.rel.url : MC.link('download'), // на самой странице «Скачать» кнопка отдаёт файл, а не ведёт сюда же
      other: MC.link(page, en ? 'ru' : 'en'), otherLang: en ? 'ru' : 'en', hush: () => MC.speak(!Site.sound),
      w: en ? { nav: 'Pages', lang: 'Русская версия', sound: Site.sound ? 'Turn off sound' : 'Turn on sound', menu: 'Menu', get: file ? `Mecode ${b.rel.v}, ${b.rel.mb}` : null } : { nav: 'Страницы', lang: 'English version', sound: Site.sound ? 'Выключить звук' : 'Включить звук', menu: 'Меню', get: file ? `Mecode ${b.rel.v}, ${b.rel.mb}` : null },
    };
  }
}
