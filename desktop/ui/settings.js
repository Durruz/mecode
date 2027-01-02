"use strict";

const settingsPreferences = {
  branchPrefix: "mecode/",
  theme: "graphite",
  textSize: "normal",
  sendKey: "enter",
  shortcuts: true,
  showActivity: true,
  selfHostUrl: "",
  colorMode: "system",
  palette: "default",
  navigateOnCreate: true,
  rewriteLocalhost: true,
  streamerMode: false,
  faviconColor: "default",
  fadeInactive: true,
  keyHints: true,
  allowFast: true,
  archiveConfirm: true,
  copyOnSelect: true,
  terminalFontSize: 13,
  notifyLevel: "off",
  showBeforeClear: false,
  summarizeShell: true,
  commandDescriptions: true,
  shortcutMap: {},
  followup: "queue",
  collapseClaude: true,
  collapseCodex: true,
  toolbarMenu: true,
  cloudLive: 3,
  holiday: false
};
let settingsPage = "general";
let settingsRevision = 0;
const workflowRunsByRoom = new Map();
const workflowStepLabels = {
  queued: tr("ожидает"), running: tr("выполняется"), completed: tr("готово"), failed: tr("сбой"), canceled: tr("отменён")
};
const workflowLabels = {
  paused: tr("На паузе"), queued: tr("В очереди"), running: tr("Выполняется"), completed: tr("Завершён"), failed: tr("Ошибка"), canceled: tr("Отменён")
};

const settingsSections = [
  ["general", tr("Основные"), tr("General язык language чат черновики очередь архив терминал стример приватность Enter"), renderGeneralSettings],
  ["first-setup", tr("Мастер настройки"), tr("WinGet GitHub языки программирования Python Node.js плагины браузер Browser Use обновления"), renderSetupSettings, true],
  ["configs", tr("Конфиги"), tr("Configs экспорт импорт перенос профили пути команды"), (page) => renderConfigsSettings(page), true],
  ["providers", tr("Провайдеры"), "Providers Claude Codex", renderProviderSettings],
  ["accounts", tr("Аккаунты"), tr("Codex Claude Code переключение пороги резерв подписки логин лимиты"), (page) => cliAccounts.render(page), true],
  ["ai-services", tr("Сервисы ИИ"), tr("AI services заголовки"), renderAiSettings],
  ["appearance", tr("Внешний вид"), tr("Appearance палитра тема шрифт дизайн Orbit Studio Paper тёмная светлая новый год новогоднее оформление праздник снег снеговик"), renderAppearanceSettings],
  ["appearance-editor", tr("Оформление и панели"), tr("Graphic config темы шрифты размеры анимации анимация уменьшить движение панели кнопки"), (page) => renderUiConfigEditor(page), true],
  ["keyboard", tr("Клавиатура"), tr("Keyboard клавиши"), renderKeyboardSettings],
  ["browser", tr("Браузер"), tr("Browser ссылки localhost"), renderBrowserSettings],
  ["files", tr("Файлы"), tr("Files папки"), (page) => renderWorkspaceScope(page, "files"), true],
  ["projects", tr("Проекты"), "Projects", renderProjects],
  ["automations", tr("Автоматизации"), tr("Automations расписание запуск промптов"), renderAutomationsSettings],
  ["machines", tr("Компьютеры"), tr("Machines машины компьютер Keep Awake локальная сеть LAN https сервер телефон код привязка Wi-Fi"), renderMachineSettings],
  ["computer", tr("Управление компьютером"), tr("Computer use компьютер мышь клавиатура программы окна разрешения agent-desktop снимок экрана"), (page) => renderComputerSettings(page)],
  ["remote", tr("Телефон"), tr("bb connect Mobile подключение мобильный доступ сервер HTTPS телефон iPhone Android QR Cloudflare мини-приложение"), (page) => renderPhoneSettings(page)],
  ["environment", tr("Переменные окружения"), tr("Environment variables переменные среды"), renderEnvironmentSettings],
  ["updates", tr("Обновления"), tr("Updates версия"), renderUpdatesSettings],
  ["ai-plugins", tr("Плагины для ИИ"), tr("MCP инструменты Context Mode Claude Opus Codex FreeHand"), renderMcpSettings],
  ["ai-skills", tr("Навыки для ИИ"), tr("Skills скиллы SKILL.md инструкции"), page => renderLibrarySettings(page, "skill")],
  ["extensions", tr("Плагины Mecode"), tr("Установленные плагины приложения панели команды каталог"), renderMarket],
  ["experiments", tr("Экспериментальные функции"), tr("Эксперименты Experiments Microsoft FreeHand Git Bash агент ChatGPT фрихенд фриханд MCP"), renderExperimentalSettings, true],
  ["community", tr("Сообщество"), "Community issues", renderCommunitySettings],
  ["guide", tr("Справка Mecode"), tr("справка помощь guide help инструкция как пользоваться файлы 100 миБ галерея черновики"), renderGuideSettings, true],
  ["questions", tr("Вопросы пользователю"), "Ask User Question", renderQuestionSettings, true],
  ["context", tr("Оптимизация контекста"), tr("контекст токены экономия расход лимит сжатие навыки память субагенты Codex Claude режим запроса промпт умный чистый CLAUDE.md AGENTS.md профили работы"), (page) => contextSettings.render(page), true],
  ["claude-code", tr("Провайдер Claude Code"), tr("Claude Code provider песочница Chrome быстрые ответы серверы"), (page) => renderProviderOptions(page, "claude"), true],
  ["acp-agent", tr("ACP-агент"), tr("ACP providers внешний агент opencode MCP инструменты"), renderAcpSettings, true],
  ["connections", tr("Подключения моделей"), tr("Ollama LM Studio llama.cpp vLLM ComfyUI whisper.cpp DeepSeek Gemini OpenRouter CCode OpenAI Chat Completions API ключ локальные модели"), renderConnections, true],
  ["agents", tr("Агенты"), tr("Claude Code свой API URL ключ DeepSeek Anthropic"), renderClaudeApiSettings, true],
  ["codex-provider", tr("Провайдер Codex"), tr("Codex provider песочница Windows"), (page) => renderProviderOptions(page, "codex"), true],
  ["notifications", tr("Уведомления"), tr("Push notifications уведомления рабочего стола"), renderNotificationSettings, true],
  ["storage", tr("Хранилище и очистка"), tr("Storage retention архив удалять старые чаты"), renderStorageSettings, true],
  ["concurrency", tr("Параллельность"), "Concurrency limit", renderConcurrencySettings, true],
  ["instructions", tr("Инструкции агентам"), "Custom instructions", renderInstructionSettings, true],
  ["git", "Git", tr("ветка изменения"), (page) => renderWorkspaceScope(page, "git"), true],
  ["pull-requests", tr("Запросы на слияние"), "GitHub PR Status", (page) => renderWorkspaceScope(page, "pull-requests"), true],
  ["usage", tr("Лимиты провайдеров"), tr("Provider usage расход"), renderUsageSettings, true],
  ["provider-retry", tr("Повтор запуска провайдера"), "Provider retry", renderRetrySettings, true],
  ["memory", tr("Память"), tr("Memory заметки карта проекта общий контекст библиотека"), (page) => renderWorkspaceScope(page, "memory"), true],
  ["workflows", tr("Рабочие процессы"), tr("Workflows шаблоны"), (page) => renderLibrarySettings(page, "workflow"), true]
];

// На телефоне нет того, что меняет сам компьютер: программ, ключей, подключений и плагинов.
if (window.MECODE_PHONE) {
  const here = ["general", "providers", "accounts", "ai-services", "appearance", "files", "projects", "automations", "guide", "questions",
    "notifications", "storage", "concurrency", "instructions", "git", "pull-requests", "usage", "memory", "workflows"];
  settingsSections.splice(0, settingsSections.length, ...settingsSections.filter(([id]) => here.includes(id)));
}

const settingsGroups = [
  [tr("Приложение"), ["general", "first-setup", "configs", "appearance", "appearance-editor", "keyboard", "notifications", "updates", "guide"]],
  [tr("Модели и агенты"), ["connections", "accounts", "context", "agents", "providers", "ai-services", "codex-provider", "claude-code", "acp-agent", "usage", "concurrency", "provider-retry", "questions", "instructions"]],
  [tr("Рабочее пространство"), ["projects", "files", "git", "pull-requests", "memory", "storage", "environment"]],
  [tr("Инструменты"), ["automations", "workflows", "browser", "computer", "machines", "remote"]],
  [tr("Расширения"), ["ai-plugins", "ai-skills", "extensions", "experiments", "community"]],
];

function applySettingsPreferences() {
  const keyHint = $("sidebar-new-key");
  if (keyHint && typeof bbShortcutOf === 'function') {
    const combo = settingsPreferences.shortcuts ? bbShortcutOf('newChat') : '';
    keyHint.textContent = combo.length < 10 ? combo : '';
    $("new-room").title = combo ? tr`Новый чат · ${combo}` : tr('Новый чат');
  }
  document.documentElement.dataset.theme = settingsPreferences.theme;
  document.documentElement.dataset.textSize = settingsPreferences.textSize;
  document.documentElement.dataset.showActivity = String(settingsPreferences.showActivity);
  $("composer-key-hint").textContent = settingsPreferences.sendKey === "enter"
    ? tr("Shift + Enter · новая строка")
    : tr("Ctrl + Enter · отправить");
  applyBbPreferences();
  if (typeof refreshTerminalAppearance === "function") refreshTerminalAppearance();
}

function setDesktopPreference(key, value) {
  settingsPreferences[key] = value;
  localStorage.setItem("mecode.desktop.preferences", JSON.stringify(settingsPreferences));
  applySettingsPreferences();
}

function applyUiPreferencesRecord(saved) {
  if (!saved || typeof saved !== "object") return;
  if (typeof saved.branchPrefix === "string") settingsPreferences.branchPrefix = saved.branchPrefix;
  for (const key of ["holiday", "toolbarMenu", "shortcuts", "showActivity", "navigateOnCreate", "rewriteLocalhost", "streamerMode", "fadeInactive", "keyHints", "allowFast", "archiveConfirm", "copyOnSelect", "showBeforeClear", "summarizeShell", "commandDescriptions", "collapseClaude", "collapseCodex"]) {
    if (typeof saved[key] === "boolean") settingsPreferences[key] = saved[key];
  }
  if (["graphite", "slate", "warm"].includes(saved.theme)) settingsPreferences.theme = saved.theme;
  if (saved.shortcutMap && typeof saved.shortcutMap === "object" && !Array.isArray(saved.shortcutMap)) {
    settingsPreferences.shortcutMap = {};
    for (const [id, combo] of Object.entries(saved.shortcutMap)) {
      if (bbShortcutDefs.some((def) => def.id === id) && typeof combo === "string" && combo.length <= 40) settingsPreferences.shortcutMap[id] = combo;
    }
  }
  if (["off", "input", "all"].includes(saved.notifyLevel)) settingsPreferences.notifyLevel = saved.notifyLevel;
  if (Number.isInteger(saved.terminalFontSize) && saved.terminalFontSize >= 10 && saved.terminalFontSize <= 24) settingsPreferences.terminalFontSize = saved.terminalFontSize;
  if (Number.isInteger(saved.cloudLive) && saved.cloudLive >= 1 && saved.cloudLive <= 5) settingsPreferences.cloudLive = saved.cloudLive;
  if (["queue", "steer"].includes(saved.followup)) settingsPreferences.followup = saved.followup;
  if (["system", "light", "dark"].includes(saved.colorMode)) settingsPreferences.colorMode = saved.colorMode;
  if (bbPalettes.some(([key]) => key === saved.palette)) settingsPreferences.palette = saved.palette;
  if (saved.faviconColor in bbFaviconColors) settingsPreferences.faviconColor = saved.faviconColor;
  if (["normal", "large"].includes(saved.textSize)) settingsPreferences.textSize = saved.textSize;
  if (["enter", "ctrl-enter"].includes(saved.sendKey)) settingsPreferences.sendKey = saved.sendKey;
  if (typeof saved.selfHostUrl === "string") settingsPreferences.selfHostUrl = selfHostOrigin(saved.selfHostUrl);
}

function applyPanelWidths(widths) {
  if (!widths || typeof widths !== "object") return;
  const current = (() => {
    try { return JSON.parse(localStorage.getItem("mecode.panelWidths") || "{}"); } catch { return {}; }
  })();
  const sidebar = Number(widths.sidebar);
  const inspector = Number(widths.inspector);
  if (Number.isInteger(sidebar) && sidebar >= 180 && sidebar <= 480) current.sidebar = sidebar;
  if (Number.isInteger(inspector) && inspector >= 260 && inspector <= 900) current.inspector = inspector;
  localStorage.setItem("mecode.panelWidths", JSON.stringify(current));
  const shell = document.querySelector(".shell");
  if (shell && current.sidebar) shell.style.setProperty("--sidebar-user", `${current.sidebar}px`);
  if (shell && current.inspector) shell.style.setProperty("--inspector-user", `${current.inspector}px`);
}

function settingsUiSnapshot() {
  let widths = {};
  try { widths = JSON.parse(localStorage.getItem("mecode.panelWidths") || "{}"); } catch { /* нет данных */ }
  return {
    preferences: JSON.parse(JSON.stringify(settingsPreferences)),
    panel_widths: {
      sidebar: Number.isInteger(widths.sidebar) ? widths.sidebar : null,
      inspector: Number.isInteger(widths.inspector) ? widths.inspector : null
    }
  };
}

function rememberUiRollback() {
  localStorage.setItem("mecode.desktop.rollback", JSON.stringify(settingsUiSnapshot()));
}

function applyPortableUi(ui) {
  if (!ui || typeof ui !== "object") return false;
  if (ui.preferences && typeof ui.preferences === "object") applyUiPreferencesRecord(ui.preferences);
  if (ui.panel_widths) applyPanelWidths(ui.panel_widths);
  localStorage.setItem("mecode.desktop.preferences", JSON.stringify(settingsPreferences));
  applySettingsPreferences();
  return true;
}

function restoreUiRollback() {
  let saved;
  try { saved = JSON.parse(localStorage.getItem("mecode.desktop.rollback") || "null"); } catch { saved = null; }
  if (!saved) return false;
  applyPortableUi(saved);
  return true;
}

function hasUiRollback() {
  return Boolean(localStorage.getItem("mecode.desktop.rollback"));
}

function initializeSettings() {
  try {
    applyUiPreferencesRecord(JSON.parse(localStorage.getItem("mecode.desktop.preferences") || "{}"));
  } catch {
    // The default values also cover an unreadable preference record.
  }
  applySettingsPreferences();
  $("settings-toggle").addEventListener("click", () => openSettings());
  $("sidebar-settings-toggle")?.addEventListener("click", () => openSettings());
  $("settings-close").addEventListener("click", () => $("settings-dialog").close());
  $("settings-dialog").addEventListener("close", () => bbCapture?.());
  initPreferenceNavigation();
  $("settings-search").addEventListener("input", renderSettingsNavigation);
  $("settings-search").addEventListener("keydown", (event) => {
    const first = $("settings-nav").querySelector(".settings-nav-item");
    if (!first) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      const jump = $("prefs-jump");
      (jump.getClientRects().length ? jump : first).focus();
    } else if (event.key === "Enter" && event.currentTarget.value.trim()) {
      event.preventDefault();
      first.click();
      $("settings-page-title").focus();
    }
  });
  document.addEventListener("keydown", (event) => {
    if (!settingsPreferences.shortcuts || event.defaultPrevented) return;
    const action = bbShortcutAction(event);
    // Внутри терминала сочетания приложения не перехватываем, кроме открытия терминала и настроек.
    if (event.target.closest?.(".terminal-host") && !["openTerminal", "settings"].includes(action)) return;
    if (action) bbRunShortcut(action, event);
  });
}

function openSettings(section = settingsPage) {
  if (!$("settings-dialog").open) settingsWorkspaceKey = "";
  $("settings-search").value = "";
  renderSettingsNavigation();
  if (!$("settings-dialog").open) $("settings-dialog").showModal();
  $("settings-search").focus();
  void openSettingsSection(section);
}

function renderSettingsNavigation() {
  const nav = $("settings-nav");
  const query = $("settings-search").value.trim().toLocaleLowerCase().replaceAll("ё", "е");
  const terms = query.split(/\s+/);
  const jump = $("prefs-jump");
  jump.replaceChildren();
  nav.replaceChildren();
  const sections = settingsSections.filter(([, label, keywords]) => {
    const text = `${label} ${keywords}`.toLocaleLowerCase().replaceAll("ё", "е");
    return terms.every((term) => text.includes(term));
  });
  const appendSection = (parent, [id, label]) => {
    const button = settingsButton("", () => void openSettingsSection(id), "settings-nav-item");
    button.append(preferenceIcon(id), node("span", "", label));
    jump.add(new Option(label, id));
    button.dataset.section = id;
    if (id === settingsPage) button.setAttribute("aria-current", "page");
    parent.append(button);
  };
  if (query) {
    for (const section of sections) appendSection(nav, section);
  } else {
    const remaining = new Map(sections.map((section) => [section[0], section]));
    for (const [label, ids] of settingsGroups) {
      const group = node("div", "settings-nav-group");
      group.append(node("p", "settings-nav-label", label));
      for (const id of ids) {
        const section = remaining.get(id);
        if (!section) continue;
        appendSection(group, section);
        remaining.delete(id);
      }
      if (group.childElementCount > 1) nav.append(group);
    }
    for (const section of remaining.values()) appendSection(nav, section);
  }
  if (!nav.childElementCount) jump.add(new Option(tr("Разделы не найдены"), ""));
  jump.disabled = !nav.childElementCount;
  if ([...jump.options].some(o => o.value === settingsPage)) jump.value = settingsPage;
  else if (nav.childElementCount) jump.add(new Option(tr`Найдено: ${sections.length} · выбрать`, "", false, true), 0);
  if (!nav.childElementCount) {
    const empty = node("p", "settings-empty", tr("Разделы не найдены"));
    empty.setAttribute("role", "status");
    nav.append(empty);
  }
}

async function openSettingsSection(id) {
  const section = settingsSections.find(([key]) => key === id);
  // На телефоне показаны не все разделы, а ссылка на такой раздел может стоять в любом месте.
  if (!section) return showError("settings-error", tr("Этот раздел открывается на компьютере."));
  const revision = ++settingsRevision;
  const switchingPage = settingsPage !== id;
  settingsPage = id;
  for (const button of $("settings-nav").querySelectorAll("button")) {
    if (button.dataset.section === id) {
      button.setAttribute("aria-current", "page");
      button.scrollIntoView({ block: "nearest", inline: "nearest" });
    } else button.removeAttribute("aria-current");
  }
  const jump = $("prefs-jump");
  if (![...jump.options].some(o => o.value === id)) {
    $("settings-search").value = "";
    renderSettingsNavigation();
  }
  jump.value = id;
  $("prefs-help").hidden = id === "guide";
  const group = settingsGroups.find(([, ids]) => ids.includes(id));
  $("settings-page-group").textContent = group?.[0] ?? "";
  $("settings-page-title").textContent = section[1];
  $("settings-page-description").textContent = preferenceIntro[id] || "";
  $("settings-page-description").hidden = !preferenceIntro[id];
  $("settings-content").closest(".settings-main").scrollTop = 0;
  showError("settings-error", null);
  const content = node("div");
  content.dataset.pane = id;
  if (settingsGroups.slice(1,3).some(([, ids]) => ids.includes(id))) content.classList.add("pref-detail");
  $("settings-content").replaceChildren(content);
  try {
    if (content.classList.contains('pref-detail')) {
      const busy = node('p','pref-busy',tr('Загрузка…'));
      busy.setAttribute('role','status');
      $("settings-content").append(busy);
      try { await section[3](content); } finally { busy.remove(); }
    } else await section[3](content);
    if (switchingPage && revision === settingsRevision) uiMotion.enter(content);
  } catch (error) {
    if (revision === settingsRevision) showError("settings-error", error);
  }
}

function settingsButton(label, handler, style = "icon-button") {
  const button = node("button", style, label);
  button.type = "button";
  button.addEventListener("click", handler);
  return button;
}

function settingsField(label, input) {
  const wrapper = node("label");
  wrapper.append(node("span", "", label), input);
  return wrapper;
}

function settingsSelect(options, value) {
  const control = node("select");
  for (const [key, label] of options) addOption(control, key, label);
  control.value = value;
  return control;
}

function settingsCheck(page, label, checked, change) {
  const input = node("input");
  input.type = "checkbox";
  input.checked = checked;
  input.addEventListener("change", () => change(input.checked));
  const wrapper = node("label", "settings-check");
  wrapper.append(input, node("span", "", label));
  page.append(wrapper);
}

function settingsForm(page, fields, action, submit, ...extra) {
  const form = node("form", "settings-fields");
  const button = node("button", "send", action);
  const status = node("div", "settings-status");
  status.setAttribute("role", "status");
  const footer = node("div", "settings-actions");
  footer.append(button, ...extra, status);
  form.append(...fields, footer);
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    button.disabled = true;
    status.textContent = "";
    showError("settings-error", null);
    try {
      if (await submit() !== false) status.textContent = tr("Сохранено");
    } catch (error) {
      if (form.isConnected) showError("settings-error", error);
    } finally {
      button.disabled = false;
    }
  });
  page.append(form);
}

// Подзаголовок страницы: слева название, справа действия.
function settingsHeading(title, ...actions) {
  const heading = node("div", "settings-heading");
  heading.append(typeof title === "string" ? node("h4", "", title) : title);
  if (actions.length) {
    const row = node("div", "settings-row");
    row.append(...actions);
    heading.append(row);
  }
  return heading;
}

function settingInvoke(command, args) {
  const invoke = window.__TAURI__?.core?.invoke;
  if (!invoke) throw new Error(tr("Раздел доступен в приложении Mecode"));
  return invoke(command, args);
}

function isActiveWorkflow(run) {
  return run?.status === "queued" || run?.status === "running";
}

async function loadWorkflowRuns() {
  const runs = await settingInvoke("list_workflow_runs");
  workflowRunsByRoom.clear();
  for (const run of runs) workflowRunsByRoom.set(run.room_id, run);
  if (rooms.get(activeId)?.workflow) renderControls();
  return runs;
}

async function saveCoreSettings(changes) {
  const saved = await request("/api/settings", "PATCH", changes);
  if ("default_target" in changes || "disabled_agents" in changes) setDefaultTarget(saved);
  return saved;
}

const settingsTargets = [["all", tr("Всем")], ["claude", "Claude"], ["codex", "Codex"]];

async function renderAiSettings(page) {
  const config = await request("/api/settings");
  const autoTitle = node("input");
  autoTitle.type = "checkbox";
  autoTitle.checked = config.auto_title_rooms;
  autoTitle.className = "bb-switch";
  autoTitle.setAttribute("role", "switch");
  autoTitle.setAttribute("aria-label", tr("Заполнять заголовки других чатов без названия"));
  autoTitle.addEventListener("change", async () => {
    autoTitle.disabled = true;
    try {
      await saveCoreSettings({ auto_title_rooms: autoTitle.checked });
      showError("settings-error", null);
    } catch (error) {
      autoTitle.checked = !autoTitle.checked;
      showError("settings-error", error);
    } finally {
      autoTitle.disabled = false;
    }
  });
  page.append(
    bbCard(tr("Заголовки чатов"),
      bbRow(tr("Источник заголовка"), tr("Mecode формирует заголовок локально из первого сообщения."), null),
      bbRow(tr("Заполнять заголовки других чатов без названия"), tr("Для чатов, созданных кнопкой «Новый чат», заголовок из первого сообщения включён автоматически."), autoTitle)),
  );
}

async function renderProviderSettings(page) {
  const config = await request("/api/settings");
  const timed = task => Promise.race([task,new Promise(resolve=>setTimeout(resolve,4500,null))]).catch(()=>null);
  const [status, models] = await Promise.all([timed(request("/api/health")),timed(loadModels())]);
  if (!page.isConnected) return;
  const catalog = models || {};
  if (!status || !models) page.append(settingsHint(tr("Часть данных недоступна"), tr("Настройки доступны. Проверьте подключение и повторите загрузку каталога."),prefsLink(tr("Повторить"),"providers")));
  page.append(bbCard(tr("Подключения моделей"),bbRow(tr("Локальные модели и облачные API"),tr("Ollama, LM Studio, llama.cpp, vLLM, DeepSeek, Gemini, OpenRouter, CCode и OpenAI"),prefsLink(tr("Настроить"),"connections"))));
  page.append(providerListCard(config, status || {}));
  page.append(bbCard(tr("Общие"),
    await bbFastToggle(config),
    ...["claude", "codex"].map(agent => bbToggle(agent === "claude" ? "collapseClaude" : "collapseCodex",
      tr`Сворачивать ход работы ${names[agent]}`, tr("Показывать только последние шаги, остальные открываются по нажатию. Сообщения агента видны всегда."),
      collapse => {
        for (const steps of feed.querySelectorAll(".agent-reply." + agent + " .reply-steps")) steps.open = !collapse;
      }))));
  for (const agent of agents) {
    const saved = { ...config.agent_defaults[agent] };
    const options = [["", tr("По умолчанию")], [AUTO_MODEL, autoModelName], ...(catalog[agent] || []).filter((model) => model.id).map((model) => [model.id, model.name || model.id])];
    if (saved.model && !options.some(([id]) => id === saved.model)) options.push([saved.model, saved.model]);
    const model = settingsSelect(options, saved.model);
    const permission = settingsSelect(Object.entries(permissions).filter(([key]) => key !== "full" || saved.permission === "full").map(([key, value]) => [key, value[0]]), saved.permission);
    model.className = permission.className = "bb-select";
    model.setAttribute("aria-label", tr`Модель ${names[agent]}`);
    permission.setAttribute("aria-label", tr`Разрешения ${names[agent]}`);
    const controls = node('div', 'pref-model-controls');
    const edit = settingsButton(tr('Указать ID'), () => {
      entry.hidden = !entry.hidden;
      edit.textContent = entry.hidden ? tr('Указать ID') : tr('Отмена');
      if (!entry.hidden) { custom.value = model.value; custom.focus(); custom.select(); }
    }, 'bb-button');
    const entry = node('form','pref-model-entry');
    entry.hidden = true;
    const custom = node('input');
    custom.required = true;
    custom.placeholder = tr('ID модели');
    custom.maxLength = 100;
    custom.setAttribute('aria-label',tr`ID модели ${names[agent]}`);
    const submit = node('button','bb-button',tr('Применить'));
    submit.type = 'submit';
    entry.append(custom,submit);
    controls.append(model,edit,entry);
    const save = async (id) => {
      model.disabled = permission.disabled = edit.disabled = submit.disabled = true;
      try {
        const changed = saved.model !== id;
        const next = {
          ...saved,
          model: id,
          permission: permission.value,
          effort: changed ? "" : saved.effort,
          fast: !changed && saved.fast
        };
        await saveCoreSettings({ agent_defaults: { [agent]: next } });
        Object.assign(saved, next);
        if (![...model.options].some(option=>option.value===id)) addOption(model, id, id);
        model.value=id;
        entry.hidden=true;
        edit.textContent=tr('Указать ID');
        showError("settings-error", null);
      } catch (error) {
        model.value = saved.model;
        permission.value = saved.permission;
        showError("settings-error", error);
      } finally {
        model.disabled = permission.disabled = edit.disabled = submit.disabled = false;
      }
    };
    entry.onsubmit = event => {
      event.preventDefault();
      if (custom.value.trim() && !submit.disabled) void save(custom.value.trim());
    };
    model.addEventListener("change", () => void save(model.value));
    permission.addEventListener("change", () => void save(model.value));
    page.append(bbCard(names[agent],
      bbRow(tr("Состояние"), status?.[agent] || tr("Команда CLI не найдена или не отвечает."), prefsLink(tr("Параметры"), agent === "codex" ? "codex-provider" : "claude-code")),
      bbRow(tr("Модель для новых чатов"), tr("Выберите из каталога или укажите ID вручную. Доступность проверит провайдер при запуске."), controls),
      bbRow(tr("Разрешения для новых чатов"), tr("Режим доступа агента в новых чатах."), permission)));
  }
  page.append(autoModelsCard(config, catalog));
}

function renderBrowserSettings(page) {
  const form = node("form", "settings-fields");
  form.noValidate = true;
  const address = node("input");
  address.type = "url";
  address.required = true;
  address.placeholder = "https://example.com";
  const actions = node("div", "settings-row");
  const preview = node("button", "bb-button", tr("Открыть в панели чата"));
  preview.type = "submit";
  preview.disabled = !toolRoom();
  const external = node("button", "bb-button", tr("Открыть в системном браузере"));
  external.type = "submit";
  actions.append(external, preview);
  form.append(settingsField(tr("Адрес страницы"), address), actions);
  if (!toolRoom()) form.append(node("small", "settings-note", tr("Для просмотра в боковой панели сначала откройте чат.")));
  address.addEventListener("input", () => address.setCustomValidity(""));
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    let url;
    try { url = new URL(address.value); } catch { /* Пустой или некорректный адрес. */ }
    if (!url || address.validity.typeMismatch || !["http:", "https:"].includes(url.protocol) || url.username || url.password) {
      address.setCustomValidity(tr("Введите адрес HTTP или HTTPS без логина и пароля."));
      address.reportValidity();
      return;
    }
    if (event.submitter === preview && toolRoom()) {
      openInViewer(url.href);
      $("settings-dialog").close();
    } else {
      void openMecodeUrl(url.href);
    }
  });
  page.append(
    bbCard(tr("Ссылки из чата"),
      bbToggle("rewriteLocalhost", tr("Переписывать ссылки localhost"), tr("Подставлять адрес, по которому открыт Mecode, в ссылки на локальный сервер."))),
    settingsHeading(tr("Открыть страницу")),
    form);
}

function selfHostOrigin(value) {
  if (!value.trim()) return "";
  const url = new URL(value);
  if (url.protocol !== "https:" || url.username || url.password || url.pathname !== "/" || url.search || url.hash) {
    throw new Error(tr("Введите HTTPS-адрес сервера без пути, параметров и учётных данных."));
  }
  return url.origin;
}

function renderRemoteSettings(page) {
  const address = node("input");
  address.type = "url";
  address.value = settingsPreferences.selfHostUrl;
  address.placeholder = "https://mecode.example.com";
  const open = settingsButton(tr("Открыть сервер"), () => void openMecodeUrl(settingsPreferences.selfHostUrl));
  open.disabled = !settingsPreferences.selfHostUrl;
  const card = bbCard(tr("Отдельный сервер Mecode"));
  page.append(card);
  settingsForm(card.querySelector(".bb-card-body"), [settingsField(tr("Адрес сервера"), address)], tr("Сохранить"), () => {
    const origin = selfHostOrigin(address.value);
    setDesktopPreference("selfHostUrl", origin);
    address.value = origin;
    open.disabled = !origin;
  }, open);
  page.append(bbCard(tr("В домашней сети"),bbRow(tr("Локальный сервер"), tr("QR-код, права и привязка телефона на этом ПК."),prefsLink(tr("Компьютеры"), "machines"))));
}

// Привязанные устройства: телефоны и другие браузеры с доступом к чатам.
function renderDeviceSettings(page) {
  const codeBox = node("p", "lan-code");
  codeBox.setAttribute('role','status');codeBox.hidden=true;
  const list = node("div", "lan-devices");
  const reload = async () => {
    try {
      const {devices} = await request("/api/devices");
      if (!page.isConnected) return;
      list.replaceChildren();
      for (const device of (devices || []).filter(d=>!d.revoked)) {
        const revoke=settingsButton(tr('Отозвать'),async()=>{
          if (!await confirmChatAction(tr('Отозвать доступ?'),tr`Устройство «${device.name}» потеряет доступ к чатам.`, tr('Отозвать'))) return;
          try {await request(`/api/devices/${encodeURIComponent(device.id)}`, 'DELETE');await reload();}
          catch(e){showError('settings-error',e);}
        },'bb-button');
        const time=device.last_seen_at ? new Date(device.last_seen_at*1000).toLocaleString(uiLocale) : tr('нет данных');
        const scope=scopes[device.access] || tr('Чат и управление');
        list.append(bbRow(device.name,tr`${scope} · Последний вход: ${time}`,revoke));
      }
      if (!list.childElementCount) list.append(bbRow(tr('Нет привязанных устройств'), tr('После входа обновите список.'),null));
    } catch (e) {if(page.isConnected)showError('settings-error', e);}
  };
  const scopes={view:tr('Только просмотр'),chat:tr('Чат и управление'),chat_git:tr('Чат и просмотр Git')};
  const access=node('select','bb-select');
  access.setAttribute('aria-label',tr('Права устройства'));
  for(const [id,title] of Object.entries(scopes))addOption(access,id,title);
  const description=node('p','lan-help');
  access.onchange=()=>{
    description.textContent=access.value==='view' ? tr('Только чтение всех чатов и поиск по ним. Без отправки сообщений, файлов и команд.') :
      tr('Доступ ко всем чатам и отправке задач агентам на ПК. Только для доверенных устройств.') + (access.value==='chat_git'?tr(' Включает просмотр изменений отслеживаемых файлов Git.'):'');
  };
  access.onchange();
  const issue=settingsButton(tr('Выдать код привязки'),async()=>{
    const mode=access.value;
    issue.disabled=access.disabled=true;
    const reset=()=>{codeBox.replaceChildren();codeBox.hidden=true;issue.disabled=access.disabled=false;};
    try{
      const {code,ttl_sec:ttl}=await request(`/api/devices/pairing-codes?access=${mode}`,'POST');
      if(!codeBox.isConnected)return;
      const label=node('span');
      codeBox.replaceChildren(node('strong','',code),label);codeBox.hidden=false;
      const until=Date.now()+ttl*1000;
      let left=ttl;
      const tick=()=>{
        left=Math.ceil((until-Date.now())/1000);
        if(left<=0 || !codeBox.isConnected || !$('settings-dialog').open){clearInterval(timer);reset();return;}
        label.textContent=tr`${scopes[mode]} · один раз · ${Math.floor(left/60)}:${String(left%60).padStart(2,'0')}`;
        if(left%6===0)void reload();
      };
      const timer=setInterval(tick,1000);tick();
    }catch(e){reset();showError('settings-error',e);}
  },'bb-button');
  page.append(bbCard(tr('Привязка устройств'),bbRow(tr('Права устройства'),tr('Для смены прав отзовите доступ и привяжите браузер заново.'),access),
    description,bbRow(tr('Одноразовый код'),tr('Введите его в браузере телефона в течение 5 минут.'),issue),codeBox,
    bbRow(tr('Устройства'),tr('Отзыв отключит браузер от сервера.'),settingsButton(tr('Обновить'),reload,'bb-button')),list));
  void reload();
}

async function openMecodeUrl(url) {
  showError("settings-error", null);
  try {
    await settingInvoke("settings_open_url", { url });
  } catch (error) {
    showError("settings-error", error);
  }
}

async function renderWorkspaceFiles(page, directory = "", reportError = (error) => showError("settings-error", error), roomId = toolRoom()) {
  const valid = () => page.isConnected && (page.closest(".pref-detail") || toolRoom() === roomId);
  if (!roomId) {
    page.append(
      node("p", "", tr("Откройте чат с рабочей папкой, чтобы просмотреть её файлы.")),
      settingsButton(tr("Перейти к проектам"), () => void openSettingsSection("projects"), "bb-button"),
    );
    return;
  }
  const listing = await settingInvoke("workspace_list", { roomId, directory });
  if (!valid()) return;
  const openFolder = (path) => {
    if (valid()) void renderWorkspaceFiles(page, path, reportError,roomId).catch(error=>{if(valid())reportError(error);});
  };
  reportError(null);
  page.replaceChildren();
  const inSettings = page.closest('.pref-detail');
  if (!inSettings || listing.directory) page.append(node("p", "settings-code", listing.directory || rooms.get(roomId).workspace));
  const filter = node('input','bb-input file-filter');
  filter.type='search';filter.placeholder=tr('Найти в текущей папке');filter.setAttribute('aria-label',filter.placeholder);
  const list = node("ul", "settings-list");
  if (listing.directory) {
    const parts = listing.directory.split(/[\\/]/);
    parts.pop();
    page.append(settingsButton(tr("↑ Уровнем выше"), () => openFolder(parts.join("/"))));
  }
  for (const entry of listing.entries) {
    const item = node("li");
    if (entry.kind === "directory") {
      item.append(settingsButton(entry.name + "/", () => openFolder(entry.path), "icon-button settings-item"));
    } else if (entry.kind === "file") {
      const detail = Number.isFinite(entry.size) ? " · " + fileSize(entry.size) : "";
      item.append(settingsButton(entry.name + detail, async () => {
        try {
          if (!valid()) return;
          const file = await settingInvoke("workspace_read_text", { roomId, path: entry.path });
          if (!valid()) return;
          openWorkspaceEditor(page, roomId, file, () => openFolder(listing.directory));
          reportError(null);
        } catch (error) {
          if (page.isConnected) reportError(error);
        }
      }, "icon-button settings-item"));
    } else {
      item.textContent = entry.name + tr(" · ссылка");
    }
    if (item.firstElementChild) item.firstElementChild.prepend(preferenceIcon(entry.kind==='directory'?'projects':'files'));
    list.append(item);
  }
  if(inSettings && listing.entries.length) {
    const empty = node('p','settings-empty',tr('Совпадений нет.'));empty.hidden = true;
    filter.addEventListener('input',()=>{
      const term=filter.value.trim().toLocaleLowerCase();let count=0;
      for(const row of list.children){row.hidden=!row.textContent.toLocaleLowerCase().includes(term);if(!row.hidden)count++;}
      empty.hidden=count>0;
    });
    page.append(filter,empty);
  }
  page.append(listing.entries.length ? list : node('p','settings-empty',tr('В этой папке нет файлов.')));
  if (listing.truncated) page.append(node("p", "settings-empty", tr("Показана часть файлов в этой папке.")));
}

async function pickProjectFolder(title) {
  const open = window.__TAURI__?.dialog?.open;
  if (!open) throw new Error(tr("Выбор папки доступен в приложении Mecode"));
  const folder = await open({ directory: true, multiple: false, title });
  return typeof folder === "string" ? folder : null;
}

function projectSection(title, hint) {
  const section = node("section", "project-section");
  section.append(node("h5", "", title));
  if (hint) section.append(node("small", "", hint));
  return section;
}

async function renderProjects(page) {
  const [config, projects, providers] = await Promise.all([
    request("/api/settings"), settingInvoke("projects_list"), request("/api/providers")
  ]);
  const selectedFolder = settingsWorkspaceSelection(settingsWorkspaceOptions(projects));
  let projectRules = config.project_agent_permissions || {};
  const contexts = config.project_context || {};
  const reload = async () => {
    page.replaceChildren();
    await renderProjects(page);
    void refreshProjects();
  };
  const fail = (error) => showError("settings-error", error);
  const saveContext = async (project, context) => {
    const old = contextOf(project);
    const changes = Object.fromEntries(Object.entries(context).filter(([key,value]) => JSON.stringify(old[key]) !== JSON.stringify(value)));
    const updated = await saveCoreSettings({ project_context: { [project.workspace]: changes } });
    contexts[project.workspace] = updated.project_context[project.workspace];
    if (page.isConnected) showError("settings-error", null);
  };
  const contextOf = (project) => {
    const current = contexts[project.workspace] || {};
    return { ...current, instructions: current.instructions || "", folders: [...(current.folders || [])], memory: [...(current.memory || [])], github_read: Boolean(current.github_read) };
  };

  const add = settingsButton(tr("＋ Добавить проект"), async () => {
    try {
      const folder = await pickProjectFolder(tr("Выберите папку проекта"));
      if (!folder) return;
      await settingInvoke("projects_register", { workspace: folder, name: null });
      projectToOpen = folder;
      settingsWorkspaceKey = workspaceKey(folder);
      showError("settings-error", null);
      await reload();
    } catch (error) { fail(error); }
  }, "bb-button pref-main-action");
  page.append(settingsHeading(tr`Сохранённые проекты · ${projects.length}`, add));
  if (!projects.length && !selectedFolder) page.append(node("p", "settings-empty", tr("Проектов пока нет. Добавьте папку, чтобы собрать чаты, память и контекст в одном месте.")));

  for (const project of projects) {
    const card = node("details", "project-card");
    const selected = projectToOpen || selectedFolder?.workspace;
    card.open = Boolean(selected && workspaceKey(selected) === workspaceKey(project.workspace));
    const summary=node("summary");
    const heading=node("span","project-heading");heading.append(node("strong","",project.name),node("small","",project.available ? tr`Чатов: ${project.room_ids.length}` : tr("Папка недоступна")));
    summary.append(preferenceIcon("projects"),heading,sidebarGlyph("down"));
    card.append(summary);
    card.append(node("small", "settings-code", settingsPath(project.workspace)));

    const actions = node("div", "settings-row");
    actions.classList.add("project-manage");
    const name = node("input", "bb-input");
    name.type = "text";
    name.value = project.name;
    name.maxLength = 120;
    name.setAttribute("aria-label", tr("Название проекта"));
    actions.append(name, settingsButton(tr("Переименовать"), async () => {
      try {
        await settingInvoke("projects_rename", { projectId: project.id, name: name.value });
        projectToOpen = project.workspace;
        await reload();
      } catch (error) { fail(error); }
    }), settingsButton(tr("Убрать из списка"), async () => {
      if (!await confirmChatAction(tr("Убрать проект?"), tr`«${project.name}» исчезнет из списка. Чаты и файлы останутся.`,tr("Убрать"))) return;
      try {
        await settingInvoke("projects_remove", { projectId: project.id });
        await reload();
      } catch (error) { fail(error); }
    }, "icon-button is-danger"));
    card.append(actions);
    if (project.available) {
      const links = node("div","settings-row project-links");
      if (connected) links.append(settingsButton(tr("Новый чат"), () => { $("settings-dialog").close(); void createQuickChat(project.workspace); }));
      for (const [id,label] of [["files",tr("Файлы")],["git","Git"],["pull-requests",tr("Запросы на слияние")],["memory",tr("Память")]]) {
        const go=settingsButton(label,()=>{settingsWorkspaceKey=workspaceKey(project.workspace);void openSettingsSection(id);},"bb-button");
        go.prepend(preferenceIcon(id));links.append(go);
      }
      card.append(links);
    }
    const chats = node("div", "settings-row");
    for (const id of project.room_ids) {
      const room = rooms.get(id);
      if (room) chats.append(settingsButton(room.title, () => { $("settings-dialog").close(); selectRoom(id); }));
    }
    if (chats.childElementCount) {
      const group=node("details","project-rooms");
      group.append(node("summary","",tr`Чаты · ${chats.childElementCount}`),chats);card.append(group);
    }

    const policy = projectSection(tr("Разрешения агентов"), tr("Предел действует со следующего хода в этой папке и её подпапках. Из нескольких правил применяется самое строгое."));
    const matchPath = (path) => /Windows/.test(navigator.userAgent) ? workspaceKey(path) : path.replace(/\/+$/, "");
    const rulesAt = () => Object.entries(projectRules)
      .find(([path]) => matchPath(path) === matchPath(project.workspace))?.[1] || {};
    for (const provider of providers) {
      if (!provider.enabled && !rulesAt()[provider.id]) continue;
      const options = [["", tr("Без отдельного ограничения")], ...provider.capabilities.permissions.map((mode) => [
        mode, provider.chat_api || provider.claude_api ? permissions[mode][0] : provider.freehand && mode === "read" ? tr("Запретить запуск")
          : provider.adapter === "acp" && mode === "edits" ? tr("Разрешать запросы") : permissions[mode][0]
      ])];
      const select = settingsSelect(options, rulesAt()[provider.id] || "");
      select.setAttribute("aria-label", tr`Предел разрешений · ${provider.name}`);
      select.addEventListener("change", async () => {
        select.disabled = true;
        try {
          const result = await request("/api/settings/project-permission", "PUT", {
            workspace: project.workspace, agent: provider.id, maximum: select.value || null
          });
          projectRules = result.project_agent_permissions;
          showError("settings-error", null);
        } catch (error) {
          fail(error);
        } finally {
          select.value = rulesAt()[provider.id] || "";
          select.disabled = false;
        }
      });
      policy.append(bbRow(provider.name, provider.chat_api || provider.claude_api ? tr("Предел доступа модели к проекту. В новых чатах включён режим «Только текст».") : provider.freehand ? tr("FreeHand работает только с полным доступом.")
        : provider.adapter === "acp" ? tr("Относится к запросам разрешений ACP.") : "", select));
    }
    card.append(policy);

    // Инструкции
    const instr = projectSection(tr("Инструкции проекта"), tr("Добавляются к каждому ходу агентов в этом проекте."));
    const text = node("textarea", "commit-message");
    text.rows = 4;
    text.maxLength = 8192;
    text.value = contextOf(project).instructions;
    text.setAttribute("aria-label", tr("Инструкции проекта"));
    const status = node("small", "settings-status");
    status.setAttribute("role", "status");
    instr.append(text, settingsButton(tr("Сохранить"), async () => {
      try {
        const context = contextOf(project);
        context.instructions = text.value;
        await saveContext(project, context);
        status.textContent = tr("Сохранено");
      } catch (error) { fail(error); }
    }), status);
    card.append(instr);

    // Память
    const memory = projectSection(tr("Память проекта"), tr("Короткие факты, которые агенты должны помнить в этом проекте."));
    const notes = node("ul", "settings-list");
    const drawNotes = () => {
      notes.replaceChildren();
      for (const note of contextOf(project).memory) {
        const item = node("li", "pref-pair");
        item.append(node("span", "", note.text), settingsButton("✕", async () => {
          try {
            const context = contextOf(project);
            context.memory = context.memory.filter((entry) => entry.id !== note.id);
            await saveContext(project, context);
            drawNotes();
          } catch (error) { fail(error); }
        }, "icon-button review-tool"));
        item.lastElementChild.setAttribute("aria-label", tr("Удалить заметку"));
        notes.append(item);
      }
      if (!notes.childElementCount) notes.append(node("li", "settings-empty", tr("Заметок нет.")));
    };
    drawNotes();
    const noteInput = node("input", "bb-input");
    noteInput.type = "text";
    noteInput.maxLength = 2000;
    noteInput.placeholder = tr("Например: сборка запускается через cargo build");
    noteInput.setAttribute("aria-label", tr("Новая заметка"));
    const addNote = async () => {
      const value = noteInput.value.trim();
      if (!value) return;
      try {
        const context = contextOf(project);
        context.memory.push({ id: crypto.randomUUID(), text: value });
        await saveContext(project, context);
        noteInput.value = "";
        drawNotes();
      } catch (error) { fail(error); }
    };
    noteInput.addEventListener("keydown", (event) => { if (event.key === "Enter") { event.preventDefault(); void addNote(); } });
    memory.append(notes, noteInput, settingsButton(tr("Добавить заметку"), () => void addNote()));
    card.append(memory);
    const github = projectSection("GitHub");
    const githubToggle = document.createElement("input");
    githubToggle.type = "checkbox";
    githubToggle.className = "bb-check";
    githubToggle.checked = Boolean(contextOf(project).github_read);
    githubToggle.setAttribute("aria-label", tr("Разрешить чтение задач GitHub"));
    githubToggle.addEventListener("change", async () => {
      try {
        await saveContext(project, { ...contextOf(project), github_read: githubToggle.checked });
        showError("settings-error", null);
      } catch (error) {
        githubToggle.checked = !githubToggle.checked;
        fail(error);
      }
    });
    const githubLabel = node("label", "settings-hint", "");
    githubLabel.append(githubToggle, document.createTextNode(tr(" Чтение открытых задач GitHub: только просмотр, без записи. В api.github.com уходят адрес репозитория и название проекта; вход не используется, закрытые репозитории недоступны")));
    const githubList = node("div", "settings-hint", "");
    github.append(githubLabel, settingsButton(tr("Показать задачи"), async () => {
      if (!githubToggle.checked) {
        fail(new Error(tr("Сначала включите чтение задач GitHub")));
        return;
      }
      try {
        const issues = await settingInvoke("github_issues", { workspace: project.workspace });
        githubList.replaceChildren();
        if (!issues.length) githubList.append(node("p", "", tr("Открытых задач нет")));
        for (const issue of issues) {
          const link = node("a", "settings-link", `#${issue.number} ${issue.title}`);
          link.href = issue.url;
          link.target = "_blank";
          link.rel = "noreferrer";
          githubList.append(link);
        }
        showError("settings-error", null);
      } catch (error) { fail(error); }
    }), githubList);
    card.append(github);

    // Дополнительные папки
    const folders = projectSection(tr("Дополнительные папки"), tr("Агенты смогут читать их вместе с папкой проекта."));
    const folderList = node("ul", "settings-list");
    const drawFolders = () => {
      folderList.replaceChildren();
      for (const folder of contextOf(project).folders) {
        const item = node("li", "pref-pair");
        item.append(node("span", "settings-code", folder), settingsButton("✕", async () => {
          try {
            const context = contextOf(project);
            context.folders = context.folders.filter((entry) => entry !== folder);
            await saveContext(project, context);
            drawFolders();
          } catch (error) { fail(error); }
        }, "icon-button review-tool"));
        item.lastElementChild.setAttribute("aria-label", tr("Убрать папку"));
        folderList.append(item);
      }
      if (!folderList.childElementCount) folderList.append(node("li", "settings-empty", tr("Дополнительных папок нет.")));
    };
    drawFolders();
    folders.append(folderList, settingsButton(tr("＋ Добавить папку"), async () => {
      try {
        const folder = await pickProjectFolder(tr("Выберите дополнительную папку"));
        if (!folder) return;
        const context = contextOf(project);
        if (!context.folders.includes(folder)) context.folders.push(folder);
        await saveContext(project, context);
        drawFolders();
      } catch (error) { fail(error); }
    }));
    card.append(folders);
    page.append(card);
  }
  projectToOpen = null;
  appendWorkspaceFolders(page,projects,reload,fail);
  if (projects.length) {
    const budget = node("input", "bb-input");
    budget.type = "number";
    budget.min = "0";
    budget.max = "100000";
    budget.step = "200";
    budget.value = String(config.memory_budget_chars || 0);
    budget.setAttribute("aria-label", tr("Бюджет заметок памяти на ход"));
    budget.title = tr("Сколько символов заметок подставлять в один ход. 0 — значение по умолчанию (2000).");
    budget.addEventListener("change", async () => {
      const value = Math.max(0, Math.min(100000, Number(budget.value) || 0));
      budget.value = String(value);
      try {
        await saveCoreSettings({ memory_budget_chars: value });
        config.memory_budget_chars = value;
      } catch (error) { fail(error); }
    });
    page.append(bbCard(tr("Контекст всех проектов"),bbRow(tr("Бюджет заметок на ход"), tr("Число символов. 0 — значение по умолчанию (2000)."), budget)));
  }
}

async function renderMachineSettings(page) {
  const machine = await settingInvoke("workspace_machine");
  const card = bbCard(tr("Этот компьютер"),bbRow(machine.name,tr`${machine.os.replace(/^./, c => c.toUpperCase())} · ${machine.arch} · логических процессоров: ${machine.logical_cpus}`,null));
  if (machine.keep_awake_supported) {
    const keep = node('input','bb-switch');keep.type='checkbox';keep.checked=machine.keep_awake;
    keep.setAttribute('role','switch');keep.setAttribute('aria-label',tr('Не переводить компьютер в сон'));
    keep.onchange=async()=>{
      keep.disabled=true;
      try {await settingInvoke('workspace_set_keep_awake',{enabled:keep.checked});}
      catch(e){keep.checked=!keep.checked;showError('settings-error',e);}
      finally{keep.disabled=false;}
    };
    card.querySelector('.bb-card-body').append(bbRow(tr('Не переводить компьютер в сон'),tr('Пока открыт Mecode. При переходе в спящий режим веб-чат недоступен.'),keep));
  }
  page.append(card);
  const host=node('div','lan-panel');page.append(host);
  function draw(state){
    host.replaceChildren();
    const toggle=settingsButton(state.enabled?tr('Остановить'):tr('Запустить'),async()=>{
      toggle.disabled=true;
      try {draw(await settingInvoke('lan_switch',{enabled:!state.enabled}));showError('settings-error',null);}
      catch(e){showError('settings-error',e);toggle.disabled=false;}
    },'bb-button');
    const rows=[];
    if(!state.enabled){
      const network=node('select','bb-select');network.setAttribute('aria-label',tr('Частная сеть'));
      const port=node('select','bb-select');port.setAttribute('aria-label',tr('Порт HTTPS'));
      for(let n=8443;n<=8449;n++)addOption(port,String(n),String(n));
      const choose=node('div','lan-config');choose.hidden=true;
      const prepare=settingsButton(tr('Создать и запустить'),async()=>{
        const ip=network.value;
        if(!ip || !await confirmChatAction(tr('Запустить HTTPS?'),tr`Адрес https://${ip}:${port.value}. Будет создан новый сертификат${state.configured?tr(' взамен прежнего'):''}. Правила брандмауэра не изменятся.`,tr('Запустить')))return;
        prepare.disabled=true;toggle.disabled=true;
        try{
          await settingInvoke('lan_prepare',{ip,port:Number(port.value),firewall:false});
          draw(await settingInvoke('lan_switch',{enabled:true}));showError('settings-error',null);
        }catch(e){draw(await settingInvoke('lan_status'));showError('settings-error',e);}
        finally{prepare.disabled=toggle.disabled=false;}
      },'bb-button');
      choose.append(bbRow(tr('Сеть Windows'),tr('Выберите интерфейс общего с телефоном роутера.'),network),bbRow(tr('Порт'),tr('Обычно 8443. При конфликте выберите другой.'),port),bbRow(tr('Сертификат HTTPS'),tr('Сверьте отпечаток на новом устройстве.'),prepare));
      const detect=settingsButton(state.configured?tr('Сменить сеть'):tr('Найти сеть'),async()=>{
        detect.disabled=true;choose.hidden=true;
        try{
          const nets=await settingInvoke('lan_networks');network.replaceChildren();
          if(!nets.length)throw Error(globalThis.MECODE_OS==='linux'?tr('Не найдена частная сеть. Проверьте подключение Wi-Fi или Ethernet.'):tr('Не найдена частная сеть. Проверьте профиль Wi-Fi или Ethernet в Windows.'));
          for(const n of nets)addOption(network,n.ip,`${n.name} · ${n.ip}`);
          choose.hidden=false;showError('settings-error',null);
        }catch(e){showError('settings-error',e);}finally{detect.disabled=false;}
      },'bb-button');
      rows.push(bbRow(tr('Сетевой адрес'),tr('Частная сеть Wi-Fi или Ethernet. Для подключения используется локальная подсеть /24.'),detect),choose);
    }
    if(state.configured)
    rows.push(bbRow(state.enabled?tr('Сервер включён'):tr('Сервер остановлен'),state.error || tr('Работает только при открытом Mecode. Выбор сохраняется после перезапуска.'),toggle));
    if (state.enabled) {
      const copy=settingsButton(tr('Скопировать адрес'),async()=>{
        try{await navigator.clipboard.writeText(state.url);copy.textContent=tr('Скопировано');}catch{showError('settings-error',state.url);}
      },'bb-button');
      const url=bbRow(state.url,tr('Откройте на телефоне или другом ПК в той же сети. В браузере не требуется устанавливать Mecode.'),copy);
      url.classList.add('lan-url');rows.push(url);
      const qrHolder=node('div','lan-qr');qrHolder.hidden=true;
      const qrButton=settingsButton(tr('Показать QR'),async()=>{
        qrButton.disabled=true;
        try{
          if(qrHolder.childElementCount){qrHolder.hidden=!qrHolder.hidden;qrButton.textContent=qrHolder.hidden?tr('Показать QR'):tr('Скрыть QR');return;}
          const grid=await settingInvoke('lan_qr');
          const size=Math.max(2,Math.ceil(220/grid.length));
          const canvas=node('canvas','lan-qr-canvas');canvas.width=canvas.height=(grid.length+8)*size;
          const ctx=canvas.getContext('2d');
          if(!ctx)throw new Error(tr('Браузер не поддерживает canvas'));
          ctx.fillStyle='#fff';ctx.fillRect(0,0,canvas.width,canvas.height);
          ctx.fillStyle='#111';
          grid.forEach((row,y)=>row.forEach((dark,x)=>{if(dark)ctx.fillRect((x+4)*size,(y+4)*size,size,size);}));
          qrHolder.append(canvas);
          qrHolder.hidden=false;qrButton.textContent=tr('Скрыть QR');
        }catch(e){showError('settings-error',e);}
        finally{qrButton.disabled=false;}
      },'bb-button');
      const qrRow=bbRow(tr('QR-код'),tr('Наведите камеру телефона, чтобы открыть веб-чат без ввода адреса.'),qrButton);
      qrRow.classList.add('lan-qr-row');rows.push(qrRow,qrHolder);
      const cert=node('details','lan-cert');
      cert.append(node('summary','',tr('Сертификат HTTPS · SHA-256')),node('code','',state.fingerprint.match(/../g).join(':')));
      rows.push(cert);
      const address=new URL(state.url);
      const result=node('p','lan-help');result.hidden=true;result.setAttribute('role','status');
      const diagnose=settingsButton(tr('Проверить сеть'),async()=>{
        diagnose.disabled=true;
        try{
          const [current,networks]=await Promise.all([settingInvoke('lan_status'),settingInvoke('lan_networks')]);
          const live=networks.find(n=>n.ip===address.hostname);
          result.hidden=false;
          result.textContent=!current.enabled || current.url!==state.url ? tr('Состояние изменилось. Откройте настройки заново.') : !live ?
            tr('IP больше не найден в частной сети. Остановите сервер и нажмите «Сменить сеть».') :
            tr`${live.name} · ${live.ip} · HTTPS слушает порт ${address.port}. Если телефон не подключается, проверьте общую сеть Wi-Fi, изоляцию клиентов на роутере и брандмауэр.`;
        }catch(e){showError('settings-error',e);}finally{diagnose.disabled=false;}
      },'bb-button');
      const allow=settingsButton(tr('Настроить правило'),async()=>{
        if(!await confirmChatAction(globalThis.MECODE_OS==='linux'?tr('Брандмауэр UFW'):tr('Брандмауэр Windows'),tr`Разрешить доступ к Mecode по TCP ${address.port} из подсети ${address.hostname.split('.').slice(0,3).join('.')}.0/24 только в этой частной сети? Для этого нужны права администратора.`,tr('Разрешить')))return;
        allow.disabled=true;
        try{await settingInvoke('lan_prepare',{ip:address.hostname,port:Number(address.port),firewall:true});result.hidden=false;result.textContent=tr('Правило для частной сети создано.');showError('settings-error',null);}
        catch(e){result.hidden=false;result.textContent=tr('Правило не создано. Проверьте права администратора. Сервер запущен, но вход с телефона может быть недоступен.');showError('settings-error',e);}
        finally{allow.disabled=false;}
      },'bb-button');
      rows.push(bbRow(tr('Диагностика'),tr('Проверить сетевой адрес и состояние сервера.'),diagnose),bbRow(globalThis.MECODE_OS==='linux'?tr('Брандмауэр UFW'):tr('Брандмауэр Windows'),globalThis.MECODE_OS==='linux'?tr('Правило для одного IP, порта и подсети действует и после выхода из Mecode.'):tr('Только для этого приложения и одной подсети.'),allow),result);

    }
    host.append(bbCard(tr('Локальная сеть'), ...rows));
    if (state.enabled) renderDeviceSettings(host);
  }
  draw(await settingInvoke('lan_status'));
}

async function renderEnvironmentSettings(page) {
  const [config, variables, projects] = await Promise.all([
    request("/api/settings"),
    settingInvoke("settings_environment").catch(() => []),
    settingInvoke("projects_list").catch(() => [])
  ]);
  let environment = config.environment || { global: {}, projects: {} };
  const scope = node("select", "bb-select");
  scope.setAttribute("aria-label",tr("Область переменных"));
  addOption(scope, "", tr("Все проекты"));
  for (const project of settingsWorkspaceOptions(projects).values()) addOption(scope, project.workspace, `${project.name} · ${settingsPath(project.workspace)}`);
  const body = node("div");
  const change = async (project, name, value) => {
    const result = await request("/api/settings/environment", "PUT", { project: project || null, name, value });
    environment = result.environment;
    draw();
  };

  function draw() {
    const project = scope.value;
    const current = project ? environment.projects?.[project] || {} : environment.global || {};
    const rows = Object.keys(current).sort().map((name) => {
      const remove = settingsButton(tr("Удалить"), async () => {
        try {
          await change(project, name, null);
          showError("settings-error", null);
        } catch (error) {
          showError("settings-error", error);
        }
      }, "bb-button is-danger");
      const row = bbRow(name, tr("Значение скрыто"), remove);
      row.querySelector("strong").classList.add("settings-code");
      return row;
    });
    const nameInput = node("input", "bb-input");
    nameInput.placeholder = "KEY";
    nameInput.setAttribute("aria-label", tr("Имя переменной"));
    nameInput.autocomplete = "off";
    const valueInput = node("input", "bb-input");
    valueInput.type = "password";
    valueInput.placeholder = tr("значение");
    valueInput.setAttribute("aria-label", tr("Значение переменной"));
    valueInput.autocomplete = "off";
    const add = settingsButton(tr("Добавить"), async () => {
      const name = nameInput.value.trim();
      if (!name) return;
      add.disabled = true;
      try {
        await change(project, name, valueInput.value);
        showError("settings-error", null);
      } catch (error) {
        showError("settings-error", error);
        add.disabled = false;
      }
    }, "bb-button");
    const form = node("div", "bb-env-form");
    add.disabled = true;
    nameInput.oninput = () => { add.disabled=!nameInput.value.trim(); add.textContent=Object.hasOwn(current,nameInput.value.trim())?tr("Обновить"):tr("Добавить"); };
    valueInput.onkeydown = e => { if(e.key==="Enter"){e.preventDefault();add.click();} };
    form.append(nameInput, valueInput, add);
    const addRow = bbRow(tr("Новая переменная"), tr("Значение сохраняется на этом компьютере и в интерфейсе не показывается."), form);
    body.replaceChildren(bbCard(project ? tr("Переменные проекта") : tr("Общие переменные"), ...rows, addRow));
  }

  scope.addEventListener("change", draw);
  page.append(
    bbCard(null, bbRow(tr("Показывать переменные для"), tr("Общие переменные доступны процессам агентов во всех чатах. Переменные проекта перекрывают общие для чатов в его папке."), scope)),
    body);
  draw();
  const known = node("ul", "settings-list");
  for (const entry of variables) {
    const item = node("li", "pref-pair");
    item.append(node("code", "", entry.name),
      node("span", entry.present ? "pref-badge is-on" : "pref-badge", entry.present ? tr("доступна процессу") : tr("не задана")));
    known.append(item);
  }
  if (variables.length) page.append(settingsHeading(tr("Среда приложения")), known);
}

async function renderUpdatesSettings(page) {
  const host = node("div", "update-box update-settings");
  const linux = globalThis.MECODE_OS === "linux";
  page.append(bbCard(linux ? "Mecode · Linux" : tr("Mecode для Windows"), host),
    bbCard(linux ? tr("Инструменты Linux") : tr("Инструменты Windows"), bbRow(linux ? tr("Другие программы") : tr("Обновления инструментов"), linux ? tr("Проверить программы в PATH.") : tr("Проверить установленные программы через WinGet."),
      settingsButton(tr("Проверить"), () => openSetupWizard("tools"), "bb-button"))));
  mecodeUpdates.mount(host);
}

async function renderExtensionsSettings(page, catalogPage, openCatalog) {
  const list = node("ul", catalogPage ? "settings-list market-catalog" : "settings-list");
  let snapshot = await settingInvoke("extensions_list");
  const matches=catalogPage ? marketFilters(page,draw) : null;
  const run = async (button, command, args) => {
    button.disabled = true;
    try {
      snapshot = await settingInvoke(command, args);
      if (page.isConnected) showError("settings-error", null);
      draw();
      window.dispatchEvent(new Event("mecode-extensions-changed"));
    } catch (error) {
      if (page.isConnected) showError("settings-error", error);
    } finally {
      button.disabled = false;
    }
  };
  function describe(plugin) {
    const item = node("li");
    item.append(node("strong", "", `${plugin.name} · ${plugin.version}`));
    if (plugin.description) item.append(node("p", "", plugin.description));
    return item;
  }
  function draw() {
    list.replaceChildren();
    if (catalogPage) {
      for (const catalog of snapshot.catalogs) {
        const group = node("li");
        group.append(node("h4", "", catalog.name));
        const plugins = node("ul", "settings-list");
        for (const plugin of catalog.plugins) {
          const item = describe(plugin);
          const installed = snapshot.installed.find((entry) => entry.plugin.id === plugin.id);
          if(!matches(plugin,installed)) continue;
          const state=packageStatus(installed,catalog,plugin);
          const features=node("div","market-tags");
          for(const label of packageFeatures(plugin)) features.append(node("span","",label));
          item.append(features);
          const install = settingsButton(state, () => {
            void run(install, "extensions_install", { catalogId: catalog.id, pluginId: plugin.id });
          });
          install.className="bb-button";
          install.disabled = ![tr("Обновить"),tr("Установить")].includes(state);
          item.append(install);
          plugins.append(item);
        }
        if(!plugins.childElementCount) continue;
        group.append(plugins);
        list.append(group);
      }
      if (!list.childElementCount) list.append(node("li", "settings-empty", tr("Нет подходящих расширений.")));
      return;
    }
    for (const entry of snapshot.installed) {
      const { plugin, enabled } = entry;
      const item = describe(plugin);
      const toggle = settingsButton(enabled ? tr("Отключить") : tr("Включить"), () => {
        void run(toggle, "extensions_set_enabled", { pluginId: plugin.id, enabled: !enabled });
      });
      const remove = settingsButton(tr("Удалить"), async () => {
        if (!await confirmChatAction(tr("Удалить расширение?"), plugin.name, tr("Удалить"))) return;
        void run(remove, "extensions_uninstall", { pluginId: plugin.id });
      }, "icon-button is-danger");
      const controls = node("div", "settings-row");
      controls.append(toggle, remove);
      item.append(controls);
      if (enabled) {
        if (plugin.prompts.length) {
          const prompts = node("ul", "settings-list");
          for (const prompt of plugin.prompts) {
            const row = node("li");
            const use = settingsButton(prompt.title + tr(" → В поле чата"), () => {
              $("settings-dialog").close();
              draft.value = [draft.value, prompt.text].filter(Boolean).join("\n\n");
              draft.dispatchEvent(new Event("input", { bubbles: true }));
              draft.focus();
            });
            use.disabled = !activeId || rooms.get(activeId)?.workflow;
            row.append(use);
            prompts.append(row);
          }
          item.append(prompts);
        }
        if (plugin.panels?.length) {
          item.append(node("p", "settings-note", tr`Панели: ${plugin.panels.map((panel) => panel.title).join(", ")}`));
        }
        if (plugin.commands?.length) {
          item.append(node("p", "settings-note", tr`Команды: ${plugin.commands.map((command) => command.title).join(", ")}`));
        }
        if(plugin.commands?.some(c=>c.action.kind==="command")) {
          const rights=settingsButton(entry.commands_enabled?tr("Запретить команды"):tr("Разрешить команды"),async()=>{
            if(!entry.commands_enabled && !await confirmChatAction(tr("Разрешить запуск программ?"),plugin.name+tr(" · каждый запуск по-прежнему требует подтверждения."),tr("Разрешить")))return;
            await run(rights,"extensions_set_commands",{pluginId:plugin.id,enabled:!entry.commands_enabled});
          },"bb-button");
          item.append(rights);
        }
        const codeSource = entry.code_source || plugin.code_source;
        if (codeSource) {
          const codeRow = node("div", "settings-row");
          const codeToggle = settingsButton(entry.code_enabled ? tr("Отключить код") : tr("Включить код…"), async () => {
            if (!entry.code_enabled && !await confirmChatAction(tr("Включить код плагина?"), tr`«${plugin.name}». Код выполняется в изолированном iframe без доступа к IPC Mecode.`, tr("Включить"))) return;
            await run(codeToggle, "extensions_set_code_enabled", { pluginId: plugin.id, enabled: !entry.code_enabled });
          }, "bb-button");
          codeRow.append(node("span", "", entry.code_enabled ? tr("Код включён") : tr("Код выключен")), codeToggle);
          item.append(codeRow);
        }
      }
      list.append(item);
    }
    if (!snapshot.installed.length) {
      const empty = node("li", "settings-empty", tr("Плагинов пока нет. "));
      empty.append(settingsButton(tr("Открыть каталог"), openCatalog));
      list.append(empty);
    }
  }
  if (catalogPage) {
    const importButton = settingsButton(tr("Импортировать JSON-каталог"), async () => {
      try {
        const path = await window.__TAURI__.dialog.open({ multiple: false, filters: [{ name: tr("Каталог Mecode"), extensions: ["json"] }] });
        if (typeof path === "string") await run(importButton, "extensions_import_catalog", { path });
      } catch (error) {
        if (page.isConnected) showError("settings-error", error);
      }
    });
    page.querySelector(".market-filters").append(importButton);
  }
  page.append(list);
  draw();
}

function renderCommunitySettings(page) {
  const link = (label, path) => settingsButton(label, () => void openMecodeUrl("https://github.com/Durruz/mecode/" + path), "bb-button");
  page.append(bbCard(tr("Mecode на GitHub"),
    bbRow(tr("Сообщить об ошибке"), tr("Опишите, что вы делали и что пошло не так. Снимок экрана поможет."), link(tr("Открыть ↗"), "issues")),
    bbRow(tr("Выпуски"), tr("Что нового в каждой версии и установщики."), link(tr("Открыть ↗"), "releases"))));
}

function renderQuestionSettings(page) {
  const toggle = node('input','bb-switch');toggle.type='checkbox';toggle.setAttribute('role','switch');
  toggle.setAttribute('aria-label',tr('Показывать кнопки ответов'));toggle.checked=agentAnswerButtons();
  const sample=node('div','settings-row');
  const note=node('small','settings-note',tr('Пример не изменяет чат.'));
  const example=bbCard(tr('Пример'),bbRow(tr('Что проверить сначала?'),null,null),sample,note);
  function draw(){
    sample.replaceChildren();
    for (const option of [tr('Интерфейс'),tr('Логику')]) sample.append(toggle.checked
      ? settingsButton(option,()=>{note.textContent=tr`Пример черновика: @codex ${option}`;},'bb-button')
      : node('span','pref-badge',option));
    note.textContent=tr('Пример не изменяет чат.');
  }
  toggle.onchange=()=>{
    localStorage.setItem('mecode.agent-answers',toggle.checked?'buttons':'text');
    draw();if(activeId)renderFeed(false);
  };draw();
  page.append(bbCard(tr("Варианты ответа"),bbRow(tr("Показывать кнопки ответов"), tr("Выбранный вариант добавляется в черновик. Когда переключатель выключен, варианты остаются обычным текстом."),toggle)), example);
}

async function renderConcurrencySettings(page) {
  const [config, activity] = await Promise.all([request("/api/settings"), request("/api/settings/concurrency")]);
  page.append(settingsHint(tr("Загрузка сейчас"), tr`Работают: ${activity.running} · в очереди: ${activity.queued}`,prefsLink(tr("Обновить"),"concurrency")));
  const limit = node("input");
  limit.type = "number";
  limit.min = "1";
  limit.max = "64";
  limit.value = config.max_concurrent_agents ?? "";
  limit.placeholder = tr("Без ограничения");
  settingsForm(page, [bbRow(tr("Одновременные запуски агентов"), tr("От 1 до 64. Остальные запуски ждут в очереди."), limit)], tr("Сохранить"), () =>
    saveCoreSettings({ max_concurrent_agents: limit.value ? Number(limit.value) : null })
  );
}

async function renderInstructionSettings(page) {
  const config = await request("/api/settings");
  const editor = node("textarea");
  editor.value = config.custom_instructions;
  editor.rows=9;editor.placeholder=tr("Например: отвечай по-русски, перед правкой сверяйся с README.");
  const counter=node('small','pref-bytes');counter.setAttribute('role','status');
  const measure=()=>{
    const bytes=new TextEncoder().encode(editor.value).length;
    const large=bytes>16384;
    counter.textContent=tr`${bytes.toLocaleString(uiLocale)} / 16 384 байт`+(large?tr(" · Сократите текст перед сохранением"):"");
    editor.setCustomValidity(large ? tr("Инструкции больше 16 КиБ") : "");counter.classList.toggle('error',large);
  };
  editor.addEventListener('input',measure);measure();
  settingsForm(page, [settingsField(tr("Общие инструкции агентам"), editor),counter], tr("Сохранить"), () => saveCoreSettings({ custom_instructions: editor.value }));
}

async function renderRetrySettings(page) {
  const config = await request("/api/settings");
  const retries = node("input");
  retries.type = "number";
  retries.required = true;
  retries.min = "0";
  retries.max = "3";
  retries.value = config.provider_start_retries ?? 0;
  settingsForm(page, [bbRow(tr("Повторные попытки"), tr("От 0 до 3 повторов. После успешного запуска процесса Mecode не повторяет запрос к модели."), retries)], tr("Сохранить"), () => saveCoreSettings({ provider_start_retries: Number(retries.value) }));
}

async function renderGitSettings(page, roomId) {
  const prefix = node("input");
  prefix.value = settingsPreferences.branchPrefix;
  prefix.placeholder = tr("Без префикса");
  settingsForm(page, [bbRow(tr("Префикс новой ветки"), tr("Префикс добавляется к имени новой ветки чата. Например, feature/ или fix-."), prefix)], tr("Сохранить"), async () => {
    const value = prefix.value;
    await settingInvoke("workspace_validate_branch_prefix", { prefix: value });
    setDesktopPreference("branchPrefix", value);
  });
  if (!roomId) return;
  const status = await settingInvoke("workspace_git_status", { roomId });
  if (!status.available) {
    page.append(settingsHint(tr("Git недоступен"), trCore(status.message) || tr("Выберите папку с Git-репозиторием."),prefsLink(tr("Инструменты"),"first-setup")));
    return;
  }
  const changed = status.changes.length ? tr`${status.changes.length} изм.` : tr("Без изменений");
  // Счётчиков нет, пока ветка не связана с удалённой.
  const remote = [status.ahead && tr`отправить ${status.ahead}`, status.behind && tr`получить ${status.behind}`].filter(Boolean);
  page.append(settingsHint(status.branch ? tr`Ветка ${status.branch}` : tr("Без ветки"),
    status.ahead == null ? tr("Ветка пока не связана с удалённым репозиторием.") : remote.length ? tr`Коммиты: ${remote.join(", ")}.` : tr("Совпадает с удалённой веткой."),
    node("span","pref-badge", changed)));
  const list = node("ul", "settings-list");
  for (const change of status.changes) {
    const item = node("li", "settings-code");
    item.append(settingsButton(change.path, async () => {
      try {
        const diff = await settingInvoke("workspace_git_diff", { roomId, path: change.path });
        if (!page.isConnected) return;
        page.replaceChildren(settingsButton(tr("← К изменениям"), () => {
          page.replaceChildren();
          void renderGitSettings(page,roomId).catch((error) => showError("settings-error", error));
        }), node("h4", "", diff.path));
        if (diff.binary) page.append(node("p", "settings-note", tr("Двоичный файл: сравнение текста недоступно.")));
        if (diff.untracked && !diff.message && !diff.unstaged) page.append(node("p", "settings-note", tr("Файл ещё не добавлен в Git.")));
        if (diff.truncated) page.append(node("p", "settings-note", tr("Показана только часть изменений.")));
        if (diff.message) page.append(node("p", "", diff.message));
        if (diff.staged) page.append(node("h4", "", tr("В индексе")), node("pre", "settings-code", diff.staged));
        if (diff.unstaged) page.append(node("h4", "", tr("В рабочей копии")), node("pre", "settings-code", diff.unstaged));
      } catch (error) {
        if (page.isConnected) showError("settings-error", error);
      }
    }, "icon-button settings-item"));
    item.firstElementChild.append(node("span", "change-kind", gitChangeName(change.status)));
    list.append(item);
  }
  if (status.changes.length) page.append(list);
  if (status.truncated) page.append(node("p", "settings-empty", tr("Показана часть изменений.")));
}

async function renderPullRequestSettings(page,roomId) {

  const state = await settingInvoke("workspace_git_status",{roomId});
  if (!state.available || !state.branch) {
    page.append(settingsHint(tr("Нет текущей ветки"),trCore(state.message) || tr("Выберите Git-репозиторий с активной веткой."),prefsLink("Git","git")));
    return;
  }
  const note = node("p","settings-note");
  note.setAttribute("role","status");
  const button = settingsButton(tr("Проверить PR текущей ветки"), async () => {
    button.disabled = true;note.textContent=tr("Проверяем запросы через GitHub CLI…");
    try {
      const status = await settingInvoke("workspace_pr_status", { roomId });
      const pr = status.pull_request;
      note.replaceChildren();
      if (pr) {
        note.append(node("span", "", `#${pr.number} ${pr.title} · ${pr.is_draft ? tr("Черновик") : pr.state} `),
          settingsButton(tr("Открыть PR"), () => void openMecodeUrl(pr.url)));
      } else note.textContent = trCore(status.message) || tr("Для этой ветки нет PR");
    } catch (error) {
      note.textContent="";if (page.isConnected) showError("settings-error", error);
    } finally {
      button.disabled = false;
    }
  });
  button.className="bb-button";
  page.append(bbCard("GitHub",bbRow(state.branch,tr("Поиск запроса на слияние для выбранной ветки через GitHub CLI (gh)."),button),note),settingsHint(tr("Нет GitHub CLI?"), tr("Установите gh в мастере, затем выполните gh auth login в терминале."),prefsLink(tr("Открыть мастер"),"first-setup")));
}

function renderUsageSettings(page) {
  const chart=node('section','settings-usage'),period=node('div');
  const cards=node('div','prefs-quotas');
  const refresh=settingsButton(tr('Обновить'), async()=>{
    const confirmed=await confirmChatAction(tr('Обновить лимиты?'), tr('Будет запрошена квота всех провайдеров. Проверка Claude может израсходовать часть лимита.'), tr('Обновить'));
    if (!confirmed || !page.isConnected) return;
    await loadLimits(true,'all');
  },'bb-button');
  refresh.disabled=quotaRequest || !connected;
  const aside=settingsButton(tr("Показать лимиты слева"), () => {
    $("settings-dialog").close();
    $("open-limits").click();
  }, "bb-button");
  page.append(bbCard(tr('Квоты и подписки'),bbRow(tr('Последние данные'), tr('Только для провайдеров, которые передают лимиты. Процент показывает, сколько осталось.'),refresh),
    bbRow(tr("Лимиты рядом с чатами"),tr("Те же данные в панели слева."),aside)),cards,settingsHeading(tr('Расход токенов'),period),chart);
  renderQuotaCards(cards,limitAgentIds());
  void loadLimits();
  void renderTokenUsage(chart,period);
}

async function renderLibrarySettings(page, kind) {
  const search = node("input");
  search.type = "search";
  const list = node("ul", "settings-list");
  const title = node("input");
  title.required = true;
  title.maxLength = 120;
  const editor = node("textarea");
  editor.required = true;
  editor.maxLength = 32000;
  const clear = settingsButton(tr("Новая запись"), () => edit(null));
  const heading = settingsHeading(tr("Новая запись"));
  let record = null;
  let currentFilter = 0;

  function edit(entry) {
    record = entry;
    heading.firstElementChild.textContent = entry?.title || tr("Новая запись");
    title.value = entry?.title || "";
    editor.value = entry?.text || "";
    title.focus();
  }

  async function refresh() {
    const revision = ++currentFilter;
    const results = await settingInvoke("list_library", { kind, query: search.value });
    if (revision !== currentFilter) return;
    list.replaceChildren();
    for (const entry of results) {
      const item = node("li");
      const row = node("div", "settings-row");
      row.append(settingsButton(entry.title, () => edit(entry), "library-title"));
      if (kind === "workflow") {
        const use = settingsButton(tr("В поле чата"), () => {
          $("settings-dialog").close();
          draft.value = [draft.value, entry.text].filter(Boolean).join("\n\n");
          draft.dispatchEvent(new Event("input", { bubbles: true }));
          draft.focus();
        });
        use.disabled = !activeId || rooms.get(activeId)?.workflow;
        row.append(use);
        const target = settingsSelect(settingsTargets.slice(1), "claude");
        target.setAttribute("aria-label", tr("Агент для процесса"));
        const run = settingsButton(tr("Запустить"), async () => {
          const roomId = activeId;
          if (!roomId || !await confirmChatAction(tr("Запустить процесс?"), tr`«${entry.title}» начнётся в отдельном чате. Агент: ${names[target.value]}.`, tr("Запустить"))) return;
          run.disabled = true;
          try {
            const process = await settingInvoke("start_workflow", { workflowId: entry.id, roomId, target: target.value });
            workflowRunsByRoom.set(process.room_id, process);
            await renderWorkflowRuns(runList);
          } catch (error) {
            if (page.isConnected) showError("settings-error", error);
          } finally {
            run.disabled = false;
          }
        });
        run.disabled = !activeId || rooms.get(activeId)?.workflow;
        row.append(target, run);
      } else {
        const insert = settingsButton(tr("В поле чата"), () => {
          $("settings-dialog").close();
          draft.value = [draft.value, entry.text].filter(Boolean).join("\n\n");
          draft.dispatchEvent(new Event("input", { bubbles: true }));
          draft.focus();
        });
        insert.disabled = !activeId || rooms.get(activeId)?.workflow;
        row.append(insert);
      }
      row.append(settingsButton(tr("Удалить"), async () => {
        if (!await confirmChatAction(tr("Удалить запись?"),entry.title,tr("Удалить"))) return;
        try {
          await settingInvoke("delete_library_entry", { id: entry.id, kind });
          if (record?.id === entry.id) edit(null);
          await refresh();
        } catch (error) {
          if (page.isConnected) showError("settings-error", error);
        }
      }, "icon-button is-danger"));
      item.append(row);
      list.append(item);
    }
    if (!results.length) list.append(node("li", "settings-empty", tr("Записей не найдено")));
  }

  search.addEventListener("input", () => void refresh().catch((error) => {
    if (page.isConnected) showError("settings-error", error);
  }));
  search.placeholder=tr("Поиск по названию и тексту");
  search.setAttribute("aria-label",search.placeholder);
  const toolbar=node("div","settings-row library-controls");toolbar.append(search,clear);
  page.append(toolbar,list,heading);
  const fields=[settingsField(tr("Название"), title), settingsField(tr("Текст"), editor)];
  if (kind === "workflow") fields.push(node("p", "settings-note", tr("Разделяйте шаги строкой с тремя дефисами (---). При запуске выбранный агент выполнит шаги по порядку в отдельном чате. Шаг можно начать с @claude, @codex или @acp — тогда его выполнит этот агент, например проверку можно поручить другому.")));
  if (kind === "skill") {
    title.placeholder=tr("Название навыка");
    editor.placeholder=tr("Инструкции для агента");
    const {button,file,info}=skillImport(edit);
    toolbar.append(button,file);
    fields.push(info);
  }
  settingsForm(page, fields, tr("Сохранить"), async () => {
    record = await settingInvoke("save_library_entry", { entry: { id: record?.id, kind, title: title.value, text: editor.value } });
    heading.firstElementChild.textContent = record.title;
    await refresh();
  });
  const runList = node("ul", "settings-list");
  if (kind === "workflow") {
    const refreshRuns = settingsButton(tr("Обновить"), () => void renderWorkflowRuns(runList).catch((error) => {
      if (page.isConnected) showError("settings-error", error);
    }));
    page.append(settingsHeading(tr("История запусков"), refreshRuns), runList);
    await renderWorkflowRuns(runList);
  }
  await refresh();
}

async function renderWorkflowRuns(list) {
  const runs = await loadWorkflowRuns();
  list.replaceChildren();
  for (const run of runs) {
    const item = node("li");
    item.append(node("strong", "", run.title),
      node("p", "", `${workflowLabels[run.status]} · ${run.completed_steps}/${run.total_steps} · ${names[run.target]}`));
    if (run.steps?.length) {
      const steps = node("ol", "workflow-steps");
      for (const step of run.steps) {
        const line = node("li", `workflow-step ${step.status}`, tr`Шаг ${step.index + 1}: ${workflowStepLabels[step.status] || step.status}`);
        if (step.error) line.title = trCore(step.error);
        steps.append(line);
      }
      item.append(steps);
    }
    if (run.error) item.append(node("p", "inline-error", trCore(run.error)));
    const actions = node("div", "settings-row");
    if (rooms.has(run.room_id)) actions.append(settingsButton(tr("Открыть чат"), () => {
      $("settings-dialog").close();
      selectRoom(run.team && rooms.has(teamSource(run)) ? teamSource(run) : run.room_id);
    }));
    if (run.team && rooms.has(run.room_id)) actions.append(settingsButton(tr("Подробнее"), () => {
      $("settings-dialog").close();
      openTeamRun(run.id);
    }));
    if (!run.team && (run.status === "failed" || run.status === "canceled")) actions.append(settingsButton(tr("Продолжить"), async () => {
      const answer = window.prompt(tr`С какого шага продолжить? Выполнено ${run.completed_steps} из ${run.total_steps}.`, String(Math.min(run.total_steps, run.completed_steps + 1)));
      if (answer === null) return;
      const step = Number(answer);
      if (!Number.isInteger(step) || step < 1 || step > run.total_steps) {
        showError("settings-error", new Error(tr`Шаг должен быть от 1 до ${run.total_steps}`));
        return;
      }
      try {
        await settingInvoke("resume_workflow", { runId: run.id, fromStep: step - 1 });
        await renderWorkflowRuns(list);
      } catch (error) {
        if (list.isConnected) showError("settings-error", error);
      }
    }));
    if (isActiveWorkflow(run)) actions.append(settingsButton(tr("Остановить"), async () => {
      try {
        await settingInvoke("cancel_workflow", { runId: run.id });
        await renderWorkflowRuns(list);
      } catch (error) {
        if (list.isConnected) showError("settings-error", error);
      }
    }));
    item.append(actions);
    list.append(item);
  }
  if (!runs.length) list.append(node("li", "settings-empty", tr("Запусков пока нет")));
}

const harnessFeedback = new Map();
document.addEventListener("agents-ready", () => {
  for (const button of $("settings-content").querySelectorAll("[data-harness-update]")) {
    paintHarnessUpdate(button);
  }
});

function paintHarnessUpdate(button) {
  const agent = button.dataset.harnessUpdate;
  button.disabled = agentSetup.work.has(agent);
  button.textContent = agentSetup.work.get(agent) === "updating" ? tr("Обновляется…") : tr("Обновить CLI");
  const feedback = button.closest(".provider-choice").querySelector("[data-harness-feedback]");
  feedback.textContent = harnessFeedback.get(agent) || "";
  feedback.hidden = !feedback.textContent;
}

function providerListCard(config, status) {
  const rows = agents.map((agent) => {
    const row = node("div", "bb-provider");
    row.append(providerIcon(agent));
    const text = node("div", "bb-row-text");
    const version = node("small", "", status[agent] || tr("CLI недоступен"));
    const feedback = node("small");
    feedback.dataset.harnessFeedback = "";
    feedback.setAttribute("role", "status");
    text.append(node("strong", "", names[agent]), version, feedback);
    row.append(text);
    const disabled = (config.disabled_agents || []).includes(agent);
    const isDefault = config.default_target === agent;
    if (!disabled && agents.every(id=>id===agent || (config.disabled_agents||[]).includes(id))) {
      text.append(node("small", "", tr("Чтобы отключить, сначала включите второго агента.")));
    }
    const controls = node("div", "bb-shortcut-actions");
    if (desktopWindow()) {
      const update = settingsButton(tr("Обновить CLI"), async () => {
        harnessFeedback.delete(agent);
        try {
          await agentWork(agent, "updating", async () => {
            const result = await settingInvoke("setup_update_harness", {key: agent});
            if (result === "store") {
              harnessFeedback.set(agent, tr("Открыт раздел обновлений Microsoft Store. Обновите Codex там и перезапустите Mecode."));
              return;
            }
            refreshModelCatalog();
            const found = (await request("/api/health"))[agent];
            if (!found) throw new Error(tr("Обновление завершилось, но CLI недоступен. Перезапустите Mecode."));
            const changed = status[agent] && status[agent] !== found;
            status[agent] = found;
            version.textContent = found;
            harnessFeedback.set(agent, changed ? tr("Обновлено") : tr("Версия проверена"));
          });
        } catch (error) {
          harnessFeedback.set(agent, errorText(error));
        } finally {
          updateAgentSetup();
        }
      }, "bb-button");
      update.dataset.harnessUpdate = agent;
      update.setAttribute("aria-label", tr`Обновить ${cliNames[agent]}`);
      controls.append(update);
    } else feedback.hidden = true;
    if (!disabled) {
      controls.append(isDefault
        ? node("span", "bb-badge", tr("По умолчанию"))
        : settingsButton(tr("Сделать по умолчанию"), async () => {
          try {
            await saveCoreSettings({ default_target: agent });
            void openSettingsSection("providers");
          } catch (error) {
            showError("settings-error", error);
          }
        }, "bb-button"));
    }
    const toggle = node("input");
    toggle.type = "checkbox";
    toggle.className = "bb-switch";
    toggle.setAttribute("role", "switch");
    toggle.setAttribute("aria-label", tr`${names[agent]} включён`);
    toggle.checked = !disabled;
    toggle.disabled = !disabled && agents.every(id=>id===agent || (config.disabled_agents||[]).includes(id));
    toggle.addEventListener("change", async () => {
      const others = (config.disabled_agents || []).filter((item) => item !== agent);
      const next = toggle.checked ? others : [...others, agent];
      const change = { disabled_agents: next };
      if (!toggle.checked && config.default_target === agent) change.default_target = agents.find((item) => item !== agent);
      try {
        const saved = await saveCoreSettings(change);
        applyDisabledAgents(saved.disabled_agents);
        void openSettingsSection("providers");
      } catch (error) {
        toggle.checked = !toggle.checked;
        showError("settings-error", error);
      }
    });
    controls.append(toggle);
    const wrapper = node("div", "bb-row provider-choice");
    wrapper.append(row, controls);
    const update = controls.querySelector("[data-harness-update]");
    if (update) paintHarnessUpdate(update);
    return wrapper;
  });
  const card = bbCard(tr("Встроенные агенты"), ...rows);
  card.append(node("p", "settings-note", tr("Новые чаты используют выбранного адресата. Отключённые агенты скрываются в списке чата.")));
  return card;
}
