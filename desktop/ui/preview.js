"use strict";
// P2: локальный предпросмотр приложения. Процесс запускается только явной
// командой и живёт отдельно от панели: закрытие панели его не останавливает.

const previewCommands = new Map();
let previewPolling = null;

function previewStatusText(status) {
  if (!status) return "Не запущен";
  if (status.running) return "Работает";
  if (status.exit_code != null) return `Завершился (код ${status.exit_code})`;
  return status.error || "Не запущен";
}

function previewStatusLine(status) {
  const line = node("div", "preview-state");
  line.append(
    node("strong", "", previewStatusText(status)),
    node("small", "", status?.url || "Адрес не задан")
  );
  if (status?.error && status.running) line.append(node("small", "preview-error", status.error));
  return line;
}

async function renderPreviewPanel(content, room) {
  if (previewPolling) {
    window.clearInterval(previewPolling);
    previewPolling = null;
  }
  if (!room) {
    content.replaceChildren(node("p", "empty-panel", "Выберите чат."));
    return;
  }
  const page = node("div", "preview-panel");
  const statusLine = node("div");
  const logs = node("pre", "preview-logs");
  logs.textContent = "Логи появятся после запуска.";
  const frame = document.createElement("iframe");
  frame.className = "preview-frame";
  frame.title = `Предпросмотр ${room.title}`;
  frame.hidden = true;

  const command = node("input", "bb-input preview-command");
  command.value = previewCommands.get(room.id) || localStorage.getItem(`mecode.preview.command.${room.id}`) || "";
  command.placeholder = "например, npm run dev";
  const port = node("input", "bb-input preview-port");
  port.type = "number";
  port.min = "1";
  port.max = "65535";
  port.placeholder = "порт";
  port.value = localStorage.getItem(`mecode.preview.port.${room.id}`) || "";
  const url = node("input", "bb-input preview-url");
  url.placeholder = "http://127.0.0.1:3000";
  url.value = localStorage.getItem(`mecode.preview.url.${room.id}`) || "";

  const status = node("p", "settings-status");
  status.setAttribute("role", "status");
  let current = null;

  const apply = (next) => {
    current = next;
    statusLine.replaceChildren(previewStatusLine(next));
    if (next?.logs?.length) logs.textContent = next.logs.join("\n");
    const running = Boolean(next?.running);
    start.disabled = running;
    stop.disabled = !running;
    open.disabled = !next?.url;
    command.disabled = running;
    port.disabled = running;
    url.disabled = running;
    if (running && next.url) {
      if (frame.getAttribute("src") !== next.url) frame.src = next.url;
      frame.hidden = false;
    } else {
      frame.hidden = true;
      frame.removeAttribute("src");
    }
  };

  const start = settingsButton("Запустить", async () => {
    start.disabled = true;
    status.textContent = "";
    try {
      previewCommands.set(room.id, command.value.trim());
      localStorage.setItem(`mecode.preview.command.${room.id}`, command.value.trim());
      localStorage.setItem(`mecode.preview.port.${room.id}`, port.value);
      localStorage.setItem(`mecode.preview.url.${room.id}`, url.value.trim());
      const result = await settingInvoke("preview_start", {
        roomId: room.id,
        command: command.value.trim(),
        port: port.value ? Number(port.value) : null,
        url: url.value.trim() || null
      });
      apply(result);
      status.textContent = "Процесс запущен. Проверьте логи и адрес.";
    } catch (error) {
      status.textContent = error?.message || String(error);
      start.disabled = false;
    }
  }, "bb-button");

  const stop = settingsButton("Остановить", async () => {
    stop.disabled = true;
    try {
      const result = await settingInvoke("preview_stop", { roomId: room.id });
      apply(result);
      status.textContent = "Процесс остановлен.";
    } catch (error) {
      status.textContent = error?.message || String(error);
    }
  }, "bb-button");

  const open = settingsButton("Открыть в браузере", async () => {
    if (!current?.url) return;
    try {
      await settingInvoke("preview_open", { url: current.url });
    } catch (error) {
      status.textContent = error?.message || String(error);
    }
  }, "bb-button");

  const form = node("div", "preview-form");
  form.append(
    bbRow("Команда запуска", "Выполняется в рабочей папке чата. Порт проверяется до запуска.", command),
    bbRow("Порт", "Если занят, запуск не начнётся. Оставьте пустым, если порт назначает само приложение.", port),
    bbRow("Адрес", "Только локальный: http://127.0.0.1 или http://localhost.", url)
  );
  const actions = node("div", "preview-actions");
  actions.append(start, stop, open);
  page.append(form, actions, status, statusLine, frame, node("h4", "", "Логи"), logs);
  content.replaceChildren(page);
  apply(null);

  const refresh = async () => {
    if (panel !== "preview" || activeId !== room.id) return;
    try {
      const next = await settingInvoke("preview_status", { roomId: room.id });
      if (panel === "preview" && activeId === room.id) apply(next);
    } catch (error) {
      if (activeId === room.id) status.textContent = error?.message || String(error);
    }
  };
  void refresh();
  previewPolling = window.setInterval(() => void refresh(), 1200);
  const cleanup = () => {
    if (previewPolling) window.clearInterval(previewPolling);
    previewPolling = null;
  };
  window.addEventListener("mecode-preview-panel-closed", cleanup, { once: true });
}

function initializePreviewUi() {
  const button = document.getElementById("open-preview");
  if (!button) return;
  button.addEventListener("click", () => {
    const open = document.getElementById("inspector-toggle")?.getAttribute("aria-expanded") === "true";
    if (open && panel === "preview") {
      setPanelVisibility(document.getElementById("inspector"), false, button);
      window.dispatchEvent(new Event("mecode-preview-panel-closed"));
    } else {
      setPanelVisibility(document.getElementById("inspector"), true, button);
      selectPanel("preview");
    }
  });
}

initializePreviewUi();
