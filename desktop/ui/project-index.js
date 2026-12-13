"use strict";

// One session per window. Serialize resets, but never queue a scan behind a stale scan.
function createProjectIndex(invoke, update, visible) {
  let current = null;
  let reset = Promise.resolve();
  function select(id) {
    clearTimeout(current?.timer);
    const session = id ? { id, message: 'Сканирование…' } : null;
    current = session;
    reset = reset.catch(() => {}).then(() => invoke('project_index_reset'));
    reset.then(token => {
      if (session && current === session) void scan(session, token);
    }).catch(() => failed(session));
    update();
  }
  function failed(session) {
    if (!session || session !== current) return;
    session.message = 'Индекс недоступен. Проверьте папку и .gitignore.';
    session.failed = true;
    update();
  }
  async function scan(session, token) {
    if (session !== current) return;
    if (visible()) {
      try {
        const result = await invoke('project_index_scan', { projectId: session.id, token });
        if (session !== current) return;
        const total = result.languages.reduce((n, [, count]) => n + count, 0);
        const summary = result.languages.map(([lang, count]) => `${lang}: ${count}`).join(' · ');
        session.message = total ? `Файлов: ${total} · ${summary}` : 'Поддерживаемых исходников пока нет.';
        update();
      } catch { failed(session); return; }
    }
    if (session === current) session.timer = setTimeout(() => scan(session, token), 30000);
  }
  return {
    get current() { return current; },
    toggle(id) { select(current?.id === id && !current.failed ? null : id); },
    stop() { if (current) select(null); }
  };
}
