"use strict";

// Only the active session may publish results, including late search responses.
function createProjectIndex(invoke, update, visible) {
  let current = null;
  let reset = Promise.resolve();
  function select(id, symbols = false) {
    clearTimeout(current?.timer);
    clearTimeout(current?.debounce);
    const session = id ? { id, symbols, message: 'Сканирование…', mode: 'symbols', term: '', hits: [], revision: 0 } : null;
    current = session;
    reset = reset.catch(() => {}).then(() => invoke('project_index_reset'));
    reset.then(token => {
      if (session && current === session) {
        session.token = token;
        void scan(session);
      }
    }).catch(() => failed(session));
    update();
  }
  function failed(session) {
    if (!session || session !== current) return;
    session.message = 'Индекс недоступен. Проверьте папку и .gitignore.';
    session.failed = true;
    update();
  }
  function search(term, mode = current?.mode, submit = false) {
    const session = current;
    if (!session?.symbols || !session.ready) return;
    clearTimeout(session.debounce);
    const revision = ++session.revision;
    session.mode = mode;
    const text = mode === 'text';
    const query = text ? submit && Boolean(term.trim()) : mode !== 'symbols' || Boolean(term.trim());
    session.term = term;
    session.hits = [];
    session.note = query ? 'Поиск…' : text ? 'Enter — искать в исходниках локально, с учётом регистра.' : '';
    update();
    if (!query) return;
    session.debounce = setTimeout(async () => {
      try {
        const response = text ? await invoke('project_index_text', {token:session.token,term}) :
          await invoke('project_index_search', { token: session.token, term, mode });
        const hits = text ? response.hits : response;
        if (session !== current || revision !== session.revision) return;
        session.hits = hits;
        session.note = hits.length === 30 ? 'Первые 30 результатов' : hits.length ? '' : 'Совпадений нет';
        if (text) {
          if (response.limited) session.note = `Достигнут лимит поиска · Строк: ${hits.length}`;
          if (response.skipped) session.note += ` Пропущено файлов: ${response.skipped}`;
        }
      } catch {
        if (session !== current || revision !== session.revision) return;
        session.note = 'Поиск недоступен';
      }
      update();
    }, 180);
  }
  async function scan(session) {
    if (session !== current) return;
    const {token, symbols, id: projectId} = session;
    try {
      if (visible() && (!session.ready || await invoke('project_index_pending', {token}))) {
        if (session !== current) return;
        const result = await invoke('project_index_scan', {projectId, token, symbols});
        if (session !== current) return;
        const total = result.languages.reduce((n, [, count]) => n + count, 0);
        const summary = result.languages.map(([lang, count]) => `${lang}: ${count}`).join(' · ');
        session.message = total ? `Файлов: ${total} · ${summary}` : 'Поддерживаемых исходников пока нет.';
        if (symbols) session.message += ` · Символов: ${result.symbols}`;
        if (result.skipped) session.message += ` · Пропущено при разборе: ${result.skipped}`;
        session.ready = true;
        session.watching = result.watching;
        if (session.mode !== 'text' && (session.term || session.mode !== 'symbols')) search(session.term);
        else update();
      }
    } catch { failed(session); return; }
    if (session === current) session.timer = setTimeout(() => scan(session), session.watching ? 2000 : 30000);
  }
  return {
    get current() { return current; },
    toggle(id) { select(current?.id === id && !current.failed ? null : id); },
    analyze(id) { select(id, true); }, search,
    async clear(projectId) {
      select(null);
      await reset;
      await invoke('project_index_clear', {projectId});
    },
    stop() { if (current) select(null); }
  };
}
