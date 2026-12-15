"use strict";
// P2: локальный предпросмотр приложения. Процесс запускается только явной
// командой и живёт отдельно от панели: закрытие панели его не останавливает.

const previewCommands = new Map();
let closePreview = null;
function previewLogLines(lines, search) {
  const term = search.trim().toLocaleLowerCase();
  if (!lines.length) return 'Логи появятся после запуска.';
  return lines.filter(line => line.toLocaleLowerCase().includes(term)).join('\n') || 'Нет совпадений.';
}

function previewStatusText(status) {
  if (!status) return "Не запущен";
  if (status.running) return "Работает";
  if (status.exit_code != null) return `Завершился (код ${status.exit_code})`;
  return status.error || "Не запущен";
}

function previewStatusLine(status) {
  const line = node("div", "preview-state");
  line.dataset.state = status?.running ? "running" : status?.error || status?.exit_code ? "failed" : "idle";
  line.append(node("strong", "", previewStatusText(status)));
  if (status?.url) line.append(node("small", "", status.url));
  if (status?.error && status.running) line.append(node("small", "preview-error", status.error));
  return line;
}

async function renderPreviewPanel(content, room) {
  if (closePreview && content.firstElementChild?.dataset.previewRoom === room?.id && room) return;
  closePreview?.();
  if (!room) {
    content.replaceChildren(node("p", "empty-panel", "Выберите чат."));
    return;
  }
  const page = node("div", "preview-panel");
  page.dataset.previewRoom = room.id;
  const statusLine = node("div", "preview-status");
  const logs = node("pre", "preview-logs");
  logs.textContent = "Логи появятся после запуска.";
  const frame = document.createElement("iframe");
  frame.className = "preview-frame";
  frame.title = `Предпросмотр ${room.title}`;
  frame.hidden = true;

  const command = node("input", "bb-input preview-command");
  command.value = previewCommands.get(room.id) || localStorage.getItem(`mecode.preview.command.${room.id}`) || "";
  command.placeholder = "npm run dev";
  const port = node("input", "bb-input preview-port");
  port.type = "number";
  port.min = "1";
  port.max = "65535";
  port.placeholder = "Авто";
  port.value = localStorage.getItem(`mecode.preview.port.${room.id}`) || "";
  const url = node("input", "bb-input preview-url");
  url.placeholder = "http://localhost:3000";
  url.value = localStorage.getItem(`mecode.preview.url.${room.id}`) || "";

  const status = node("p", "settings-status");
  status.setAttribute("role", "status");
  let current = null;
  let busy = false;
  let generation = 0;
  let lines = [];
  const search = node('input', 'bb-input');
  search.placeholder = 'Фильтр логов';
  search.setAttribute('aria-label', search.placeholder);
  search.oninput = () => { logs.textContent = previewLogLines(lines, search.value); };
  const viewport = node('div', 'preview-viewport');
  viewport.append(frame);
  const width = settingsSelect([['','По ширине'],['390','Телефон · 390'],['768','Планшет · 768'],['1280','Ноутбук · 1280']], '');
  width.setAttribute('aria-label','Ширина предпросмотра');
  width.onchange = () => { frame.style.width = width.value ? `${width.value}px` : '100%'; };
  const refreshFrame = settingsButton('Обновить', () => {
    if (current?.running && current.url) frame.src = current.url;
  }, 'bb-button');
  const tools = node('div','panel-tools');
  tools.append(width,refreshFrame);

  const apply = (next) => {
    current = next;
    statusLine.replaceChildren(previewStatusLine(next));
    if (next?.logs) {
      lines = next.logs;
      const text = previewLogLines(lines, search.value);
      if (text !== logs.textContent) logs.textContent = text;
    }
    const running = Boolean(next?.running);
    start.hidden = running;
    start.disabled = running;
    stop.hidden = !running;
    open.hidden = !next?.url;
    tools.hidden = viewport.hidden = !running || !next.url;
    search.hidden = !lines.length;
    logs.dataset.empty = String(!lines.length);
    logCount.textContent = lines.length ? String(lines.length) : "";
    form.hidden = running;
    intro.hidden = running;
    if (running) status.textContent = "";
    stop.disabled = !running;
    open.disabled = !next?.url;
    refreshFrame.disabled = !running || !next.url;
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
    if (!command.value.trim()) { status.textContent = 'Укажите команду запуска.'; command.focus(); return; }
    if (!port.reportValidity()) return;
    start.disabled = busy = true;
    generation++;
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
      lines = [];
      logs.textContent = previewLogLines(lines, search.value);
      apply(result);
      status.textContent = result.running ? "" : previewStatusText(result);
    } catch (error) {
      status.textContent = error?.message || String(error);
      start.disabled = false;
    } finally { busy = false; }
  }, "bb-button");

  const stop = settingsButton("Остановить", async () => {
    stop.disabled = busy = true;
    generation++;
    try {
      const result = await settingInvoke("preview_stop", { roomId: room.id });
      apply(result);
      status.textContent = "Процесс остановлен.";
    } catch (error) {
      status.textContent = error?.message || String(error);
      stop.disabled = false;
    } finally { busy = false; }
  }, "bb-button");

  const open = settingsButton("В браузере", async () => {
    if (!current?.url) return;
    try {
      await settingInvoke("preview_open", { url: current.url });
    } catch (error) {
      status.textContent = error?.message || String(error);
    }
  }, "bb-button");

  const launch = node("section", "ins-card preview-launch");
  const heading = node("div", "ins-heading");
  heading.append(node("h3", "", "Локальный сервер"), statusLine);
  const form = node("div", "preview-form");
  const intro = node("p", "ins-help", "Команда выполнится в папке чата.");
  const field = (label, control) => {
    const box = node("label", "preview-field");
    box.append(node("span", "", label), control);
    return box;
  };
  const cmd = field("Команда запуска", command);
  const address = field("Локальный адрес", url);
  const portBox = field("Порт", port);
  const endpoint = node("div", "preview-endpoint");
  endpoint.append(address,portBox);
  port.addEventListener("input", () => { url.placeholder = `http://localhost:${port.value || "3000"}`; });
  const hint = node("p", "ins-hint", "Укажите свободный порт или оставьте его пустым. Для адреса используйте localhost или 127.0.0.1.");
  form.append(cmd, endpoint, hint);
  const actions = node("div", "preview-actions");
  start.classList.add("ins-primary");
  start.prepend(inspectorGlyph("play"));
  stop.prepend(inspectorGlyph("stop"));
  open.prepend(inspectorGlyph("external"));
  actions.append(start, stop, open);
  launch.append(heading, intro, form, actions, status);
  const logPane = node("section", "ins-card preview-output");
  const logHead = inspectorHeading("terminal", "Журнал запуска");
  const logCount = node("span", "ins-count");
  logHead.append(logCount);
  logPane.append(logHead,search,logs);
  page.append(launch, tools, viewport, logPane);
  content.replaceChildren(page);
  apply(null);

  let polling = false;
  const refresh = async () => {
    if (busy || polling || panel !== 'preview' || activeId !== room.id || !page.isConnected) return;
    const revision = generation;
    polling = true;
    try {
      const next = await settingInvoke('preview_status', {roomId: room.id});
      if (revision !== generation || !page.isConnected) return;
      if (current?.exit_code != null && !next.running && !next.command) return;
      apply(next);
    } catch (error) {
      if (revision === generation) status.textContent = error?.message || String(error);
    } finally { polling = false; }
  };
  const timer = window.setInterval(refresh,1200);
  closePreview = () => {
    generation++;
    window.clearInterval(timer);
    window.removeEventListener('mecode-preview-panel-closed',closePreview);
    frame.removeAttribute('src');
    closePreview = null;
  };
  window.addEventListener('mecode-preview-panel-closed', closePreview);
  void refresh();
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
