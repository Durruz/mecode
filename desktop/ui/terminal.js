"use strict";
// Встроенный терминал: xterm.js поверх оболочки, которую запускает приложение (команды terminal_*).

const terminalSessions = new Map();
let terminalMode = "agent";

function terminalSupported() {
  return Boolean(window.__TAURI__?.core?.invoke && window.Terminal && window.FitAddon);
}

function terminalTheme() {
  const css = getComputedStyle(document.documentElement);
  const read = (name, fallback) => css.getPropertyValue(name).trim() || fallback;
  return {
    background: read("--page", "#161819"),
    foreground: read("--text", "#f0f2ef"),
    cursor: read("--accent", "#9ed5be"),
    selectionBackground: read("--selected-border", "#465e53")
  };
}

function terminalToast(host, text) {
  const note = node("div", "terminal-toast", text);
  host.append(note);
  setTimeout(() => note.remove(), 1400);
}

async function terminalStart(session, room) {
  const { term, fit } = session;
  session.exited = false;
  const invoke = window.__TAURI__.core.invoke;
  let id;
  try {
    fit.fit();
    id = await invoke("terminal_open", { cwd: room.workspace, rows: term.rows, cols: term.cols });
    if (session.disposed) return;
    session.id = id;
    while (!session.disposed) {
      const result = await invoke("terminal_read", { id });
      if (session.disposed) return;
      if (result.data) term.write(result.data);
      if (result.exited) break;
      await new Promise(resolve => setTimeout(resolve, 40));
    }
  } catch (error) {
    if (!session.disposed) term.write(`\r\n${error}\r\n`);
  } finally {
    session.id = 0;
    if (id) await invoke("terminal_close", { id }).catch(() => {});
    if (!session.disposed) {
      session.exited = true;
      term.write(tr("\r\n[Нажмите Enter, чтобы запустить терминал заново]\r\n"));
    }
  }
}

function terminalEnsure(room) {
  let session = terminalSessions.get(room.id);
  if (session) return session;
  const host = node("div", "terminal-host");
  const term = new window.Terminal({
    fontFamily: 'Consolas, "Cascadia Mono", monospace',
    fontSize: settingsPreferences.terminalFontSize,
    cursorBlink: true,
    scrollback: 5000,
    theme: terminalTheme(),
    allowProposedApi: true
  });
  const fit = new window.FitAddon.FitAddon();
  term.loadAddon(fit);
  session = { roomId: room.id, host, term, fit, id: 0, exited: false, opened: false, started: false };
  terminalSessions.set(room.id, session);
  term.onData((data) => {
    if (session.exited) {
      if (data === "\r") void terminalStart(session, rooms.get(room.id) || room);
      return;
    }
    if (session.id) window.__TAURI__.core.invoke("terminal_write", { id: session.id, data }).catch(() => {});
  });
  term.onSelectionChange(() => {
    if (!settingsPreferences.copyOnSelect || !term.hasSelection()) return;
    navigator.clipboard?.writeText(term.getSelection()).then(() => terminalToast(host, tr("Скопировано"))).catch(() => {});
  });
  let resizeTimer = 0;
  session.observer = new ResizeObserver(() => {
    if (!host.isConnected || !host.clientWidth) return;
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => {
      try {
        session.fit.fit();
        if (session.id) window.__TAURI__.core.invoke("terminal_resize", { id: session.id, rows: term.rows, cols: term.cols }).catch(() => {});
      } catch {
        // Панель скрыта: размер подберётся при показе.
      }
    }, 60);
  });
  session.observer.observe(host);
  return session;
}

function renderTerminalPanel(content, room) {
  if (!room) {
    content.replaceChildren(node("p", "empty-panel", tr("Выберите чат, чтобы открыть терминал в его папке.")));
    return;
  }
  if (!terminalSupported()) {
    content.replaceChildren(node("p", "empty-panel", tr("Терминал доступен в приложении Mecode.")));
    return;
  }
  const current = content.querySelector(".terminal-modes");
  if (current?.dataset.room === room.id && current.dataset.mode === terminalMode) return;
  const modes = node("div", "terminal-modes");
  modes.dataset.room = room.id;
  modes.dataset.mode = terminalMode;
  for (const [mode, title] of [["agent", tr("Агент")], ["manual", tr("Мой терминал")]]) {
    const button = node("button", "", title);
    button.type = "button";
    button.setAttribute("aria-pressed", String(terminalMode === mode));
    button.onclick = () => {
      terminalMode = mode;
      renderTerminalPanel(content, room);
      if (mode === "manual") requestAnimationFrame(focusTerminal);
    };
    modes.append(button);
  }
  if (terminalMode === "agent") {
    const host = node("div", "agent-console");
    content.replaceChildren(modes, host);
    watchAgentTerminal(host, room.id);
    return;
  }
  const session = terminalEnsure(room);
  content.replaceChildren(modes,terminalSetupBar(session),session.host);
  requestAnimationFrame(() => {
    if (session.disposed || !session.host.isConnected) return;
    if (!session.opened) {
      session.term.open(session.host);
      session.opened = true;
    }
    if (!session.started) {
      session.started = true;
      void terminalStart(session, room);
    } else {
      try { session.fit.fit(); } catch { /* панель ещё не видна */ }
    }
  });
}

function focusTerminal() {
  const session = terminalSessions.get(toolRoom());
  if (session?.opened && session.host.isConnected) session.term.focus();
}

function closeTerminalFor(roomId) {
  const session = terminalSessions.get(roomId);
  if (!session) return;
  session.disposed = true;
  session.observer.disconnect();
  session.term.dispose();
  terminalSessions.delete(roomId);
}

function refreshTerminalAppearance() {
  for (const session of terminalSessions.values()) {
    session.term.options.fontSize = settingsPreferences.terminalFontSize;
    session.term.options.theme = terminalTheme();
    try { session.fit.fit(); } catch { /* скрыт */ }
  }
}

function openTerminalPanel(mode = "manual", trigger = $("inspector-toggle")) {
  terminalMode = mode;
  const inspector = $("inspector");
  setPanelVisibility(inspector, true, trigger);
  selectPanel("terminal");
  setTimeout(focusTerminal, 120);
}
