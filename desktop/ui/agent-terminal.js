"use strict";

// Provider output is untrusted text. It never goes to xterm, a shell, or innerHTML.
function consoleText(value) {
  return String(value || "")
    .replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\|$)/g, "")
    .replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, "")
    .replace(/\r\n?/g, "\n")
    .replace(/[\x00-\x08\x0b-\x1f\x7f\u202a-\u202e\u2066-\u2069]/g, "");
}

function shellStatus(row) {
  if (row.state === "running") return tr("Выполняется");
  if (row.state === "stopped") return tr("Остановлено");
  if (row.state === "unknown") return tr("Нет результата");
  if (row.code != null) return tr("Код ") + row.code;
  return row.state === "failed" ? tr("Ошибка") : tr("Завершено");
}

function commandBlock(row) {
  const block = node("section", "shell-entry");
  const head = node("div", "shell-head");
  const copy = node("button", "shell-copy", tr("Копировать"));
  copy.type = "button";
  copy.title = tr("Скопировать команду и вывод");
  copy.onclick = async () => {
    try {
      await navigator.clipboard.writeText(block.querySelector(".shell-cmd").textContent + "\n"
        + block.querySelector(".shell-output").textContent);
      copy.textContent = tr("Скопировано");
    } catch { copy.textContent = tr("Нет доступа"); }
    setTimeout(() => { copy.textContent = tr("Копировать"); }, 1600);
  };
  head.append(node("strong", "", names[row.agent] || row.agent), node("span", "shell-status"), copy);
  block.append(head, node("pre", "shell-cmd", consoleText(row.command)), node("pre", "shell-output"),
    node("div", "shell-note"));
  return block;
}

function updateCommandBlock(block, row) {
  block.dataset.state = row.state;
  const set = (selector, text) => {
    const element = block.querySelector(selector);
    if (element.textContent !== text) element.textContent = text;
    element.hidden = !text;
  };
  const output = consoleText(row.output);
  set(".shell-status", shellStatus(row));
  set(".shell-output", output);
  set(".shell-note", row.truncated ? tr("Показано начало вывода · лимит 32 КБ")
    : output || row.state === "running" ? "" : row.state === "unknown"
      ? tr("Агент не передал результат команды.") : tr("Без вывода"));
}

function watchAgentTerminal(host, roomId) {
  const log = node("div", "shell-log");
  log.tabIndex = 0;
  log.setAttribute("aria-label", tr("Команды и вывод агентов текущего чата"));
  const note = node("div", "shell-empty");
  const jump = node("button", "shell-jump", tr("↓ К последней команде"));
  jump.type = "button";
  jump.hidden = true;
  host.append(log, jump);
  log.append(note);
  const atBottom = () => log.scrollHeight - log.clientHeight - log.scrollTop < 36;
  log.addEventListener("scroll", () => { jump.hidden = atBottom(); }, {passive: true});
  jump.onclick = () => { log.scrollTop = log.scrollHeight; jump.hidden = true; };
  const blocks = new Map();
  let since = 0;
  const current = () => host.isConnected && activeId === roomId && panel === "terminal";
  async function poll() {
    if (!current()) return;
    if (document.hidden || !host.getClientRects().length || $("inspector-toggle").getAttribute("aria-expanded") !== "true") {
      setTimeout(poll, 650);
      return;
    }
    try {
      const result = await window.__TAURI__.core.invoke("agent_terminal_read", {roomId, since});
      if (!current()) return;
      const follow = atBottom();
      const ids = new Set(result.ids);
      for (const [id, block] of blocks) {
        if (!ids.has(id)) { block.remove(); blocks.delete(id); }
      }
      for (const row of result.changes) {
        let block = blocks.get(row.id);
        if (!block) {
          block = commandBlock(row);
          blocks.set(row.id, block);
          log.append(block);
        }
        updateCommandBlock(block, row);
      }
      since = result.revision;
      note.hidden = !!blocks.size;
      if (!blocks.size) note.textContent = tr("Здесь появятся команды агента и их вывод за текущий сеанс Mecode.");
      if (follow && result.changes.length) log.scrollTop = log.scrollHeight;
      jump.hidden = atBottom();
    } catch (error) {
      note.hidden = false;
      note.textContent = tr("Не удалось получить команды агента. ") + errorText(error);
    }
    if (current()) setTimeout(poll, rooms.get(roomId)?.busy?.length ? 250 : 1000);
  }
  void poll();
}
