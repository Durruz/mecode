"use strict";
// P2: локальный предпросмотр приложения. Процесс запускается только явной
// командой и живёт отдельно от панели: закрытие панели его не останавливает.

const previewCommands = new Map();
let closePreview = null;
let previewBrowser = null; // браузер открытой панели
function previewLogLines(lines, search) {
  const term = search.trim().toLocaleLowerCase();
  if (!lines.length) return tr('Логи появятся после запуска.');
  return lines.filter(line => line.toLocaleLowerCase().includes(term)).join('\n') || tr('Нет совпадений.');
}

function previewStatusText(status) {
  if (!status) return tr("Не запущен");
  if (status.running) return tr("Работает");
  if (status.exit_code != null) return tr`Завершился (код ${status.exit_code})`;
  return status.error || tr("Не запущен");
}

function previewStatusLine(status) {
  const line = node("div", "preview-state");
  line.dataset.state = status?.running ? "running" : status?.error || status?.exit_code ? "failed" : "idle";
  line.append(node("strong", "", previewStatusText(status)));
  if (status?.url) line.append(node("small", "", status.url));
  if (status?.error && status.running) line.append(node("small", "preview-error", trCore(status.error)));
  return line;
}

async function renderPreviewPanel(content, room) {
  if (closePreview && content.firstElementChild?.dataset.previewRoom === room?.id && room) return;
  closePreview?.();
  if (!room) {
    content.replaceChildren(node("p", "empty-panel", tr("Выберите чат.")));
    return;
  }
  const page = node("div", "preview-panel");
  page.dataset.previewRoom = room.id;
  const statusLine = node("div", "preview-status");
  const logs = node("pre", "preview-logs");
  logs.textContent = tr("Логи появятся после запуска.");
  const browser = projectBrowser(room);
  const command = node("input", "bb-input preview-command");
  command.value = previewCommands.get(room.id) || localStorage.getItem(`mecode.preview.command.${room.id}`) || "";
  command.placeholder = "npm run dev";
  const port = node("input", "bb-input preview-port");
  port.type = "number";
  port.min = "1";
  port.max = "65535";
  port.placeholder = tr("Авто");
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
  search.placeholder = tr('Фильтр логов');
  search.setAttribute('aria-label', search.placeholder);
  search.oninput = () => { logs.textContent = previewLogLines(lines, search.value); };
  const apply = (next) => {
    const wasRunning = current?.running;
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
    if (running && !wasRunning && next.url && !browser.current) browser.navigate(next.url,3);
    search.hidden = !lines.length;
    logs.dataset.empty = String(!lines.length);
    logPane.hidden = !lines.length && !running;
    logCount.textContent = lines.length ? String(lines.length) : "";
    form.hidden = running;
    intro.hidden = running;
    if (running && !wasRunning) status.textContent = "";
    stop.disabled = !running;
    open.disabled = !next?.url;
    show.hidden = !running || !next.url;
    command.disabled = running;
    port.disabled = running;
    url.disabled = running;
    if (!running && wasRunning && next?.url && browser.current === new URL(next.url).href) browser.unload();
  };

  const start = settingsButton(tr("Запустить"), async () => {
    if (!command.value.trim()) { status.textContent = tr('Укажите команду запуска.'); command.focus(); return; }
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
      if (result.url && browser.current) browser.navigate(result.url,3);
      lines = [];
      logs.textContent = previewLogLines(lines, search.value);
      apply(result);
      status.textContent = result.running ? "" : previewStatusText(result);
    } catch (error) {
      status.textContent = errorText(error);
      start.disabled = false;
    } finally { busy = false; }
  }, "bb-button");

  const stop = settingsButton(tr("Остановить"), async () => {
    stop.disabled = busy = true;
    generation++;
    try {
      const result = await settingInvoke("preview_stop", { roomId: room.id });
      apply(result);
      status.textContent = tr("Процесс остановлен.");
    } catch (error) {
      status.textContent = errorText(error);
      stop.disabled = false;
    } finally { busy = false; }
  }, "bb-button");

  const show = settingsButton(tr("На панели"), () => browser.navigate(current.url), "bb-button");
  const open = settingsButton(tr("Внешний"), async () => {
    if (!current?.url) return;
    try {
      await settingInvoke("preview_open", { url: current.url });
    } catch (error) {
      status.textContent = errorText(error);
    }
  }, "bb-button");

  const launch = node("section", "ins-card preview-launch");
  const heading = node("div", "ins-heading");
  heading.append(node("h3", "", tr("Локальный сервер")), statusLine);
  const form = node("div", "preview-form");
  const intro = node("p", "ins-help", tr("Команда выполнится в папке чата."));
  const field = (label, control) => {
    const box = node("label", "preview-field");
    box.append(node("span", "", label), control);
    return box;
  };
  const cmd = field(tr("Команда запуска"), command);
  const address = field(tr("Локальный адрес"), url);
  const portBox = field(tr("Порт"), port);
  const endpoint = node("div", "preview-endpoint");
  endpoint.append(address,portBox);
  port.addEventListener("input", () => { url.placeholder = `http://localhost:${port.value || "3000"}`; });
  const hint = node("p", "ins-hint", tr("Укажите свободный порт или оставьте его пустым. Для адреса используйте localhost или 127.0.0.1."));
  form.append(cmd, endpoint, hint);
  const actions = node("div", "preview-actions");
  start.classList.add("ins-primary");
  start.prepend(inspectorGlyph("play"));
  stop.prepend(inspectorGlyph("stop"));
  open.prepend(inspectorGlyph("external"));
  actions.append(start, stop, show, open);
  launch.append(heading, intro, form, actions, status);
  const logPane = node("section", "ins-card preview-output");
  const logHead = inspectorHeading("terminal", tr("Журнал запуска"));
  const logCount = node("span", "ins-count");
  logHead.append(logCount);
  logPane.append(logHead,search,logs);
  page.append(browser.root, launch, logPane);
  content.replaceChildren(page);
  previewBrowser = browser;
  apply(null);

  let polling = false;
  const refresh = async () => {
    if (busy || polling || panel !== 'preview' || toolRoom() !== room.id || !page.isConnected) return;
    const revision = generation;
    polling = true;
    try {
      const next = await settingInvoke('preview_status', {roomId: room.id});
      if (revision !== generation || !page.isConnected) return;
      if (current?.exit_code != null && !next.running && !next.command) return;
      apply(next);
    } catch (error) {
      if (revision === generation) status.textContent = errorText(error);
    } finally { polling = false; }
  };
  const timer = window.setInterval(refresh,1200);
  closePreview = () => {
    generation++;
    window.clearInterval(timer);
    window.removeEventListener('mecode-preview-panel-closed',closePreview);
    browser.dispose();
    closePreview = previewBrowser = null;
  };
  window.addEventListener('mecode-preview-panel-closed', closePreview);
  void refresh();
}

// Локальный сайт проекта открывается рядом с чатом.
function showPreviewSite(address) {
  setPanelVisibility($("inspector"), true, $("open-preview"));
  selectPanel("preview");
  previewBrowser?.navigate(address, 3);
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
