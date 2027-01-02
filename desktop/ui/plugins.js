"use strict";
// Локальные плагины: декларативные панели, команды и изолированный JS-вид.
// Код плагина выполняется только в sandbox-iframe и общается с хостом
// сообщениями; привилегированный IPC Tauri ему недоступен.

let pluginSnapshot = null;
let pluginLoading = null;
const pluginErrors = new Map();
const pluginFrameCleanup = [];
const pluginFrameStates = new Map();
const pluginConfirmLocks = new Set();
const pluginConfirmTimes = new Map();
const PLUGIN_MESSAGES_PER_WINDOW = 40;
const PLUGIN_MESSAGE_WINDOW_MS = 5000;
const PLUGIN_CONFIRM_COOLDOWN_MS = 1500;

function pluginEntries() {
  return (pluginSnapshot?.installed || []).filter((entry) => entry.enabled);
}

function pluginHasUi(entry) {
  return Boolean(entry.plugin.panels?.length || entry.plugin.commands?.length || pluginCodeSource(entry));
}

function pluginCodeSource(entry) {
  return entry.code_source || entry.plugin.code_source || "";
}

function pluginCodeEnabled(entry) {
  return Boolean(entry.code_enabled) && Boolean(pluginCodeSource(entry));
}

function pluginDisplayStatus(message, error = false) {
  const status = $("plugin-status");
  if (!status) return;
  status.textContent = message || "";
  status.classList.toggle("error", Boolean(error));
}

async function refreshPlugins() {
  if (pluginLoading) return pluginLoading;
  pluginLoading = (async () => {
    try {
      pluginSnapshot = await settingInvoke("extensions_list");
      refreshPluginTabs();
      drawPluginCommands();
    } catch (error) {
      pluginSnapshot = null;
      pluginDisplayStatus(errorText(error), true);
    } finally {
      pluginLoading = null;
    }
    return pluginSnapshot;
  })();
  return pluginLoading;
}

function refreshPluginTabs() {
  const toggle = $("plugins-panel-toggle");
  if (toggle) toggle.hidden = false;
}

function drawPluginCommands() {
  const container = $("plugin-commands");
  if (!container) return;
  container.replaceChildren();
  const commands = pluginEntries().flatMap((entry) => (entry.plugin.commands || []).map((command) => ({ entry, command })));
  container.hidden = !commands.length;
  if (!commands.length) return;
  container.append(node("div", "section-label", tr("Команды плагинов")));
  for (const { entry, command } of commands) {
    const button = node("button", "plugin-command", `⊞ ${command.title}`);
    button.type = "button";
    button.title = `${entry.plugin.name}: ${command.title}`;
    button.addEventListener("click", () => {
      const place = toolsPlace();
      if (!place) return;
      closeComposerPopover(true);
      void runPluginAction(entry, command.action, command, "ui", place);
    });
    container.append(button);
  }
}

function insertPluginPrompt(text, place) {
  const id = place ? place.id : activeId;
  if (!id || (!place && typeof draft === "undefined")) return false;
  const input = place ? place.input : draft;
  const value = String(text || "");
  input.setRangeText(value, input.selectionStart, input.selectionEnd, "end");
  drafts?.set(id, input.value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
  input.focus();
  return true;
}

async function runPluginAction(entry, action, command = null, frameId = "ui", place = null) {
  if (!action) return;
  if (frameId !== "ui") {
    if (action.kind === "command") {
      command = entry.plugin.commands?.find(item => item.id === action.id);
      if (!command) return;
      action = command.action;
    } else if (action.kind !== "prompt" || typeof action.text !== "string" || action.text.length > 20000) return;
  }
  const roomId = place?.id;
  const fail = message => {
    pluginDisplayStatus(message, true);
    if (place) showChatError(roomId, message);
  };
  if (action.kind === "prompt") {
    if (!insertPluginPrompt(action.text, place)) return fail(tr("Сначала откройте чат"));
    pluginDisplayStatus(tr`Вставлено из «${entry.plugin.name}»`);
    return;
  }
  if (action.kind !== "command") return;
  if (!entry.commands_enabled) {
    fail(tr("Разрешите команды в настройках установленного расширения."));
    return;
  }
  const declared = command || (entry.plugin.commands || []).find((item) => JSON.stringify(item.action) === JSON.stringify(action));
  if (!declared) {
    fail(tr("Команда не объявлена в манифесте плагина"));
    return;
  }
  const workspace = rooms.get(place ? roomId : activeId)?.workspace || "";
  if (!workspace) {
    fail(tr("Сначала выберите рабочую папку чата"));
    return;
  }
  const program = [action.program, ...(action.args || [])].join(" ");
  // Код плагина не должен засыпать окно вопросами: один за раз и с паузой после ответа.
  const id = entry.plugin.id;
  if (frameId !== "ui" && (pluginConfirmLocks.has(id) || Date.now() - (pluginConfirmTimes.get(id) || 0) < PLUGIN_CONFIRM_COOLDOWN_MS)) return;
  pluginConfirmLocks.add(id);
  try {
    if (!await confirmChatAction(tr("Запустить команду плагина?"), tr`${entry.plugin.name}: ${declared.title}\n${program}\n\nПапка: ${workspace}`, tr("Запустить"))) return;
  } finally {
    pluginConfirmLocks.delete(id);
    pluginConfirmTimes.set(id, Date.now());
  }
  try {
    await settingInvoke("extensions_run_action", {
      pluginId: entry.plugin.id,
      commandId: declared.id,
      workspace
    });
    pluginDisplayStatus(tr`Запущено: ${declared.title}`);
  } catch (error) {
    fail(errorText(error));
  }
}

function pluginButton(entry, block) {
  const button = node("button", "plugin-action", block.label);
  button.type = "button";
  button.addEventListener("click", () => void runPluginAction(entry, block.action));
  return button;
}

function cleanupPluginFrames() {
  for (const cleanup of pluginFrameCleanup.splice(0)) cleanup();
  pluginFrameStates.clear();
}

function drawPluginError(card, entry, message, retry) {
  const error = node("div", "plugin-error");
  error.setAttribute("role", "alert");
  error.append(node("strong", "", tr("Ошибка плагина")), node("p", "", message));
  const retryButton = settingsButton(tr("Перезагрузить"), () => {
    pluginErrors.delete(entry.plugin.id);
    retry();
  }, "bb-button");
  const disable = settingsButton(tr("Отключить код"), async () => {
    try {
      pluginSnapshot = await settingInvoke("extensions_set_code_enabled", { pluginId: entry.plugin.id, enabled: false });
      pluginErrors.delete(entry.plugin.id);
      renderPluginsPanel($("panel-content"));
    } catch (failure) {
      pluginDisplayStatus(errorText(failure), true);
    }
  }, "bb-button");
  error.append(retryButton, disable);
  card.append(error);
}

async function disablePluginCodeAfterErrors(entry) {
  try {
    pluginSnapshot = await settingInvoke("extensions_set_code_enabled", { pluginId: entry.plugin.id, enabled: false });
    pluginErrors.set(entry.plugin.id, { count: 3, message: tr("Код отключён после трёх ошибок. Исправьте плагин или включите его снова.") });
    if (typeof panel !== "undefined" && panel === "plugins") renderPluginsPanel($("panel-content"));
  } catch { /* состояние уже могло измениться */ }
}

function pluginFrameAllows(frameId, entry, card) {
  if (!frameId || frameId === "ui") return true;
  const now = Date.now();
  let state = pluginFrameStates.get(frameId);
  if (!state) {
    state = { start: now, count: 0, strikes: 0 };
    pluginFrameStates.set(frameId, state);
  }
  if (now - state.start >= PLUGIN_MESSAGE_WINDOW_MS) {
    state.start = now;
    state.count = 0;
  }
  state.count += 1;
  if (state.count <= PLUGIN_MESSAGES_PER_WINDOW) return true;
  state.strikes += 1;
  pluginDisplayStatus(tr`Плагин «${entry.plugin.name}» превысил лимит сообщений: ${PLUGIN_MESSAGES_PER_WINDOW} за ${PLUGIN_MESSAGE_WINDOW_MS / 1000} с. Лишние сообщения проигнорированы.`, true);
  if (state.strikes >= 3) {
    const record = pluginErrors.get(entry.plugin.id) || { count: 0, message: "" };
    record.count = Math.max(record.count, 3);
    record.message = tr("Код отключён: плагин повторно превысил лимит сообщений.");
    pluginErrors.set(entry.plugin.id, record);
    void disablePluginCodeAfterErrors(entry);
    if (!card.querySelector(".plugin-error")) {
      drawPluginError(card, entry, record.message, () => renderPluginsPanel($("panel-content")));
    }
  }
  return false;
}

function pluginFrameId(frame) {
  if (!frame.dataset.pluginFrameId) {
    frame.dataset.pluginFrameId = `pf-${crypto.randomUUID()}`;
  }
  return frame.dataset.pluginFrameId;
}

function mountPluginFrame(card, entry) {
  const source = pluginCodeSource(entry);
  if (!source) return;
  const error = pluginErrors.get(entry.plugin.id);
  if (error) {
    drawPluginError(card, entry, errorText(error), () => renderPluginsPanel($("panel-content")));
    return;
  }
  if (!pluginCodeEnabled(entry)) {
    const note = node("div", "plugin-code-off");
    note.append(node("p", "", tr("Код плагина выключен. Декларативные панели и команды работают без него.")));
    note.append(settingsButton(tr("Включить код…"), async () => {
      if (!await confirmChatAction(tr("Включить код плагина?"), tr`«${entry.plugin.name}». Код выполняется в песочнице без доступа к IPC Mecode.`, tr("Включить"))) return;
      try {
        pluginSnapshot = await settingInvoke("extensions_set_code_enabled", { pluginId: entry.plugin.id, enabled: true });
        pluginErrors.delete(entry.plugin.id);
        renderPluginsPanel($("panel-content"));
      } catch (error) {
        pluginDisplayStatus(errorText(error), true);
      }
    }, "bb-button"));
    card.append(note);
    return;
  }

  const frame = document.createElement("iframe");
  frame.className = "plugin-frame";
  frame.sandbox = "allow-scripts";
  frame.title = tr`Интерфейс плагина ${entry.plugin.name}`;

  const frameId = pluginFrameId(frame);
  const listener = (event) => {
    if (!frame.isConnected || event.origin !== "null" || event.source !== frame.contentWindow) return;
    const data = event.data;
    if (!data || typeof data !== "object") return;
    if (!pluginFrameAllows(frameId, entry, card)) return;
    if (data.type === "mecode:action") {
      void runPluginAction(entry, data.action, null, frameId);
      return;
    }
    if (data.type === "mecode:error") {
      const record = pluginErrors.get(entry.plugin.id) || { count: 0, message: "" };
      record.count += 1;
      record.message = String(data.message || tr("Неизвестная ошибка")).slice(0, 500);
      pluginErrors.set(entry.plugin.id, record);
      pluginDisplayStatus(tr`Плагин ${entry.plugin.name}: ${record.message}`, true);
      if (!card.querySelector(".plugin-error")) {
        drawPluginError(card, entry, record.message, () => renderPluginsPanel($("panel-content")));
      }
      if (record.count >= 3) void disablePluginCodeAfterErrors(entry);
    }
  };
  // Слушатель загрузки ставится до src: иначе быстрый iframe успевает
  // загрузиться раньше, чем хост отправит код, и панель остаётся пустой.
  frame.addEventListener("load", () => {
    frame.contentWindow?.postMessage({ type: "mecode:init", code: source, plugin: entry.plugin.id }, "*");
  }, { once: true });
  window.addEventListener("message", listener);
  pluginFrameCleanup.push(() => window.removeEventListener("message", listener));
  frame.src = `${apiBase}/plugin-sandbox.html`;
  const host = node("div", "plugin-frame-host");
  host.append(frame);
  card.append(host);
}

function renderPluginsPanel(content) {
  if (!content || panel !== "plugins") return;
  cleanupPluginFrames();
  content.replaceChildren();
  if (!pluginSnapshot) {
    content.append(node("p", "empty-panel", tr("Загружаем плагины…")));
    void refreshPlugins().then(snapshot => {
      if (panel !== "plugins") return;
      if (snapshot) renderPluginsPanel(content);
      else content.replaceChildren(node("p", "empty-panel", tr("Не удалось загрузить плагины.")));
    });
    return;
  }
  const entries = pluginSnapshot.installed || [];
  const tools = node('div','panel-tools');
  const search = node('input','bb-input');
  search.type='search';
  search.placeholder=tr('Найти плагин или команду');
  search.setAttribute('aria-label',search.placeholder);
  const scope = settingsSelect([['all',tr('Все')],['on',tr('Включены')],['off',tr('Отключены')]], 'all');
  scope.setAttribute('aria-label',tr('Состояние расширения'));
  tools.append(search, scope, settingsButton(tr('Настроить'),()=>openSettings('extensions'),'bb-button'));
  const count = node('p','metric-sub');
  count.setAttribute('aria-live','polite');
  const cards=[];
  function filter() {
    const term=search.value.trim().toLocaleLowerCase();
    let visible=0;
    for (const {entry,card} of cards) {
      const {name,description,commands=[]}=entry.plugin;
      const fields=[name,description,...(commands || []).map(c=>c.title)];
      card.hidden=(scope.value!=='all' && entry.enabled!==(scope.value==='on')) || !fields.join(' ').toLocaleLowerCase().includes(term);
      if (!card.hidden) visible++;
    }
    count.textContent=tr`Найдено: ${visible} из ${entries.length}`;
  }
  search.oninput=scope.onchange=filter;
  if (!entries.length) {
    content.append(node("p", "empty-panel", tr("Плагины пока не установлены.")));
    content.append(settingsButton(tr("Открыть расширения"), () => openSettings("extensions"), "bb-button"));
    return;
  }
  const status = node("p", "plugin-status");
  status.id = "plugin-status";
  status.setAttribute("role", "status");
  content.append(tools,count,status);
  for (const entry of entries) {
    const card = node("section", "plugin-panel-card");
    const header = node("div", "plugin-panel-header");
    const title = node("div", "bb-row-text");
    title.append(node("strong", "", entry.plugin.name), node("small", "", `${entry.plugin.version} · ${entry.plugin.description || tr("локальный плагин")}`));
    const toggle = settingsButton(entry.enabled?tr('Отключить'):tr('Включить'),async()=>{
      toggle.disabled=true;
      try {
        pluginSnapshot=await settingInvoke('extensions_set_enabled',{pluginId:entry.plugin.id,enabled:!entry.enabled});
        refreshPluginTabs();
        drawPluginCommands();
        if(panel==='plugins') renderPluginsPanel(content);
      } catch(error) {pluginDisplayStatus(errorText(error),true);toggle.disabled=false;}
    },'bb-button');
    header.append(title,toggle);
    card.append(header);
    cards.push({entry,card});
    if (!entry.enabled) {content.append(card);continue;}
    for (const panel of entry.plugin.panels || []) {
      const section = node("div", "plugin-panel-section");
      section.append(node("h4", "", panel.title));
      for (const block of panel.blocks || []) {
        if (block.type === "heading") section.append(node("h5", "", block.text));
        else if (block.type === "text") section.append(node("p", "", block.text));
        else if (block.type === "button") section.append(pluginButton(entry, block));
      }
      card.append(section);
    }
    if (pluginCodeSource(entry)) mountPluginFrame(card, entry);
    if (entry.plugin.commands?.length) {
      const commands = node("div", "plugin-panel-commands");
      commands.append(node("h4", "", tr("Команды")));
      for (const command of entry.plugin.commands) {
        const button = node("button", "plugin-action", command.title);
        button.type = "button";
        button.addEventListener("click", () => void runPluginAction(entry, command.action, command));
        commands.append(button);
      }
      card.append(commands);
    }
    content.append(card);
  }
  filter();
}

window.addEventListener("mecode-extensions-changed", () => {
  pluginSnapshot = null;
  void refreshPlugins().then(() => {
    if (typeof panel !== "undefined" && panel === "plugins") renderPluginsPanel($("panel-content"));
  });
});

void refreshPlugins();
