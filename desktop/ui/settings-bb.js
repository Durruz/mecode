"use strict";
// Настройки в стиле bb: строки «название + пояснение + контрол справа».
// Подключается до settings.js: разделы ссылаются на эти функции при загрузке.

const bbPalettes = [
  ["default", tr("По умолчанию")], ["nord", "Nord"], ["dracula", "Dracula"], ["solarized", "Solarized"],
  ["gruvbox", "Gruvbox"], ["catppuccin", "Catppuccin"]
];
const bbFaviconColors = {
  default: null, red: "#ef6b6b", orange: "#f59e4b", yellow: "#e8c547", green: "#6fcf7f",
  teal: "#4fd1c5", blue: "#5b9df5", purple: "#a77bf3", pink: "#f27bb5"
};
const bbFaviconLabels = [
  ["default", tr("По умолчанию")], ["red", tr("Красный")], ["orange", tr("Оранжевый")], ["yellow", tr("Жёлтый")], ["green", tr("Зелёный")],
  ["teal", tr("Бирюзовый")], ["blue", tr("Синий")], ["purple", tr("Фиолетовый")], ["pink", tr("Розовый")]
];

let bbControlSequence = 0;
function bbRow(title, description, control) {
  const row = node("div", "bb-row");
  const text = node("div", "bb-row-text");
  text.append(node("strong", "", title));
  if (description) text.append(node("small", "", description));
  row.append(text);
  if (control) {
    row.append(control);
    if (control.matches('select,input,textarea')) {
      const prefix = 'pref-control-' + (++bbControlSequence);
      if (!control.hasAttribute('aria-label') && !control.hasAttribute('aria-labelledby')) {
        text.firstElementChild.id = prefix + '-label';
        control.setAttribute('aria-labelledby', text.firstElementChild.id);
      }
      if (description && !control.hasAttribute('aria-describedby')) {
        text.lastElementChild.id = prefix + '-hint';
        control.setAttribute('aria-describedby', text.lastElementChild.id);
      }
    }
  }
  row.dataset.search = `${title} ${description || ""}`.toLocaleLowerCase();
  return row;
}

function bbToggle(key, title, description, extra) {
  const input = node("input");
  input.type = "checkbox";
  input.className = "bb-switch";
  input.checked = Boolean(settingsPreferences[key]);
  input.setAttribute("role", "switch");
  input.setAttribute("aria-label", title);
  input.addEventListener("change", () => {
    setDesktopPreference(key, input.checked);
    extra?.(input.checked);
  });
  return bbRow(title, description, input);
}

function bbSelect(key, title, description, options) {
  const select = settingsSelect(options, String(settingsPreferences[key]));
  select.className = "bb-select";
  select.setAttribute("aria-label", title);
  select.dataset.preference = key;
  const apply = () => setDesktopPreference(key, typeof settingsPreferences[key] === "number" ? Number(select.value) : select.value);
  select.addEventListener("change", () => ["colorMode", "palette", "theme"].includes(key) ? uiMotion.reveal(apply) : apply());
  return bbRow(title, description, select);
}

function bbCard(title, ...rows) {
  const card = node("section", "bb-card");
  if (title) card.append(node("h4", "bb-card-title", title));
  const body = node("div", "bb-card-body");
  body.append(...rows);
  card.append(body);
  return card;
}

function languageCard() {
  const select = settingsSelect(Object.entries(uiLanguages).map(([code, {name}]) => [code, name]), uiLanguage);
  select.className = "bb-select";
  select.id = "ui-language";
  select.setAttribute("aria-label", tr("Язык интерфейса"));
  select.addEventListener("change", () => setLanguage(select.value));
  return bbCard(tr("Язык"), bbRow(tr("Язык интерфейса"), tr("Окно перезагрузится, черновики и чаты останутся на месте. Агенты отвечают на том языке, на котором вы пишете."), select));
}

function renderGeneralSettings(page) {
  page.append(preferenceShortcuts(), languageCard());
  return renderCoreGeneral(page).then(() => {
    page.append(
      bbCard(tr("Чаты и редактирование"),
        rememberDraftsRow(),
        bbToggle("navigateOnCreate", tr("Переходить в чат при создании"), tr("Открывать новый чат сразу после нажатия «Новый чат».")),
        bbToggle("showBeforeClear", tr("Показывать сообщения до очистки контекста"), tr("Прежние сообщения остаются в чате для чтения. Агент их не видит."), () => { if (activeId) void navigateHistory(null,"bottom"); }),
        bbToggle("archiveConfirm", tr("Подтверждение архивации"), tr("Спрашивать перед архивацией чата с неархивными дочерними чатами.")),
        bbSelect("followup", tr("Поведение Enter, пока агент отвечает"), tr("Очередь: сообщение уйдёт, когда агент закончит. Сразу: Claude и Codex прочтут сообщение, не прерывая работу, другой агент остановится и начнёт с него. Ctrl+Enter делает наоборот."), [["queue", tr("Очередь")], ["steer", tr("Сразу")]]),
        bbToggle("summarizeShell", tr("Сводки команд"), tr("Показывать короткие сводки для команд чтения, списка и поиска. Выключите, чтобы видеть текст команды; вывод раскрывается по щелчку."), () => { if (activeId) renderFeed(false); }),
        bbToggle("showActivity", tr("Показывать действия инструментов"), tr("Выключите, чтобы скрыть строки действий агентов в ленте и оставить только ответы.")),
        bbRow(tr("Руководство по настройке"), tr("Краткая справка о подключении агентов, проектов и устройств."),
          settingsButton(tr("Открыть справку"), () => void openSettingsSection("guide"), "bb-button"))),
      bbCard(tr("Терминал"),
        bbToggle("copyOnSelect", tr("Копировать при выделении"), tr("Выделенный в терминале текст сразу копируется в буфер обмена. На остальной интерфейс не влияет.")),
        bbSelect("terminalFontSize", tr("Размер шрифта терминала"), tr("Размер символов во встроенном терминале."), [12, 13, 14, 15, 16, 18].map((size) => [String(size), `${size} px`]))),
      bbCard(tr("Приватность"),
        bbToggle("streamerMode", tr("Режим стримера"), tr("Скрывает почту аккаунтов в лимитах, чтобы её не было видно при показе экрана."), applyStreamerMode)));
  });
}

async function renderCoreGeneral(page) {
  const config = await request("/api/settings");
  const targets = settingsTargets.filter(([id])=>!(config.disabled_agents||[]).includes(id));
  for (const [id, profile] of Object.entries(config.acp_profiles?.entries || {})) {
    if (!profile.archived || config.default_target === id) {
      targets.push([id, profile.archived ? tr`${profile.name} (отключён)` : profile.name]);
    }
  }
  if (config.default_target === "acp" || config.acp_agent?.bin) targets.push(["acp", "ACP"]);
  const target = settingsSelect(targets, config.default_target);
  target.className = "bb-select";
  target.setAttribute("aria-label", tr("Адресат в новом чате"));
  const hops = node("input", "bb-input");
  hops.setAttribute("aria-label", tr("Ответы агентов друг другу"));
  hops.type = "number";
  hops.min = "0";
  hops.max = "256";
  hops.value = config.max_agent_hops;
  const save = () => saveCoreSettings({ default_target: target.value, max_agent_hops: Number(hops.value) || 0 })
    .then(() => showError("settings-error", null), (error) => showError("settings-error", error));
  target.addEventListener("change", save);
  hops.addEventListener("change", save);
  const toggle = (key, label) => {
    const input = node("input");
    input.type = "checkbox";
    input.className = "bb-switch";
    input.setAttribute("role", "switch");
    input.setAttribute("aria-label", label);
    input.checked = Boolean(config[key]);
    input.addEventListener("change", async () => {
      try {
        await saveCoreSettings({ [key]: input.checked });
        showError("settings-error", null);
      } catch (error) {
        input.checked = !input.checked;
        showError("settings-error", error);
      }
    });
    return input;
  };
  const resume = toggle("resume_interrupted", tr("Возобновлять прерванные чаты после перезапуска"));
  const afterLimit = toggle("continue_after_limit", tr("Продолжать, когда обновится лимит"));
  page.append(bbCard(tr("Агенты"),
    bbRow(tr("Адресат в новом чате"), tr("Кто получит первое сообщение, если вы не укажете адресата."), target),
    bbRow(tr("Ответы агентов друг другу"), tr("Сколько раз агенты могут ответить друг другу, прежде чем остановиться."), hops),
    bbRow(tr("Возобновлять прерванные чаты после перезапуска"), tr("Если приложение закрыли посреди хода, агент продолжит и узнает, что работа была прервана. Выключено: в чате только появится сообщение о прерывании."), resume),
    bbRow(tr("Продолжать, когда обновится лимит"), tr("Если у агента кончился лимит, чат подождёт и сам продолжит с того же места. С автопереключением аккаунтов продолжит сразу, если есть свободный."), afterLimit)));
}

const displayOptions = {
  font: [tr("Шрифт интерфейса"), [["default",tr("Из темы")],["system",tr("Системный")],["verdana","Verdana"],["arial","Arial"]]],
  scale: [tr("Масштаб интерфейса"), ["90","100","110","125","150"].map(n=>[n,n+"%"])],
  density: [tr("Плотность"), [["normal",tr("Обычная")],["compact",tr("Компактная")],["roomy",tr("Свободная")]]]
};
function displayPreference(key) {
  const saved = localStorage.getItem("mecode.display."+key);
  return displayOptions[key][1].some(([id])=>id===saved) ? saved : key==="scale" ? "100" : displayOptions[key][1][0][0];
}
let configuredDisplayFont = "default";
function applyDisplayFont(configured) {
  if (configured !== undefined) configuredDisplayFont = configured;
  const preference = displayPreference("font");
  document.documentElement.dataset.uiFont = preference === "default" ? configuredDisplayFont : preference;
}
function applyDisplayOptions() {
  const root=document.documentElement;
  applyDisplayFont();
  root.dataset.density=displayPreference("density");
  const scale=Number(displayPreference("scale"))/100;
  root.style.zoom=scale===1 ? "" : String(scale);
}
function displayCard() {
  return bbCard(tr("Чтение и компоновка"),...Object.entries(displayOptions).map(([key,[label,items]])=>{
    const select=node("select","bb-select");
    select.setAttribute("aria-label",label);
    for (const [value,name] of items) select.add(new Option(name,value));
    select.value=displayPreference(key);
    select.onchange=()=>{
      localStorage.setItem("mecode.display."+key,select.value);
      applyDisplayOptions();
    };
    return bbRow(label,"",select);
  }));
}
applyDisplayOptions();

function renderAppearanceSettings(page) {
  page.append(designPicker());
  const festive = bbCard(tr("Праздник"),
    bbToggle("holiday", tr("Новогоднее оформление"), tr("Снег в чате, сугроб на поле ввода и снеговик. Подходит к любому дизайну.")));
  festive.classList.add("holiday-card");
  page.append(festive);
  holiday.dress(festive.querySelector(".bb-card-body"));
  page.append(displayCard());
  page.append(
    bbCard(tr("Внешний вид"),
      bbSelect("colorMode", tr("Тема"), tr("Системная, светлая или тёмная."), [["system", tr("Системная")], ["light", tr("Светлая")], ["dark", tr("Тёмная")]]),
      bbSelect("palette", tr("Палитра"), tr("Меняет акцент и цвета темы в классическом дизайне Mecode."), bbPalettes),
      bbSelect("theme", tr("Фон тёмной темы"), tr("Оттенок поверхностей, когда выбрана палитра «По умолчанию»."), [["graphite", tr("Графит")], ["slate", tr("Сланец")], ["warm", tr("Тёплая")]]),
      bbSelect("faviconColor", tr("Цвет значка"), tr("Красить значок вкладки, чтобы различать копии."), bbFaviconLabels),
      bbToggle("toolbarMenu", tr("Один ряд кнопок"), tr("Действия вверху окна собраны в меню «Проект». Выключите, чтобы вернуть отдельные кнопки.")),
      bbToggle("fadeInactive", tr("Затемнять неактивные панели"), tr("Цвета панелей без фокуса становятся менее насыщенными.")),
      bbSelect("textSize", tr("Размер текста"), tr("Размер шрифта в ленте чата."), [["normal", tr("Обычный")], ["large", tr("Крупный")]])));
  if (window.mecodeStudio) page.append(window.mecodeStudio.lookCard());
}

function renderKeyboardSettings(page) {
  const list = node("div", "bb-shortcuts prefs-stack");
  const filter = node("input", "bb-input bb-key-search");
  filter.type = "search";
  filter.placeholder = tr("Поиск сочетаний");
  filter.setAttribute("aria-label", tr("Поиск сочетаний"));
  filter.addEventListener("input", () => renderBbShortcutRows(list, filter));
  const resetAll = settingsButton(tr("Сбросить все"), () => {
    settingsPreferences.shortcutMap = {};
    setDesktopPreference("shortcutMap", {});
    showError("settings-error", null);
    renderBbShortcutRows(list, filter);
  }, "bb-button");
  const toolbar = node("div", "settings-row library-controls");
  toolbar.append(filter, resetAll);
  renderBbShortcutRows(list, filter);
  page.append(bbCard(null,
    bbToggle("shortcuts", tr("Горячие клавиши"), tr("Выключите, чтобы отключить все сочетания ниже.")),
    bbToggle("keyHints", tr("Показывать подсказки при удержании Ctrl"), tr("Показывать бейджи сочетаний, пока удерживается Ctrl.")),
    bbSelect("sendKey", tr("Отправка сообщения"), tr("Какая клавиша отправляет сообщение."), [["enter", "Enter"], ["ctrl-enter", "Ctrl + Enter"]])),
    toolbar, list);
}

function renderExperimentalSettings(page) {
  return renderFreehandSettings(page);
}

function applyStreamerMode() {
  document.documentElement.dataset.streamer = String(Boolean(settingsPreferences.streamerMode));
}

function applyFavicon() {
  try {
    let link = document.querySelector("link[rel=icon]");
    if (!link) {
      link = document.createElement("link");
      link.rel = "icon";
      document.head.append(link);
    }
    if (!("original" in link.dataset)) link.dataset.original = link.getAttribute("href") || "";
    const color = bbFaviconColors[settingsPreferences.faviconColor];
    if (!color) {
      if (link.dataset.original) link.href = link.dataset.original;
      else link.removeAttribute("href");
      return;
    }
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 32;
    const context = canvas.getContext("2d");
    context.fillStyle = color;
    context.beginPath();
    context.arc(16, 16, 13, 0, Math.PI * 2);
    context.fill();
    link.href = canvas.toDataURL("image/png");
  } catch {
    // Значок вкладки не критичен.
  }
}

function applyColorMode() {
  const design=savedDesign();
  document.documentElement.dataset.design=design;
  const mode = design === "paper" ? "light" : design === "studio" || design === "terminal" ? "dark" : settingsPreferences.colorMode;
  const light = mode === "light" || (mode === "system" && window.matchMedia?.("(prefers-color-scheme: light)").matches);
  document.documentElement.dataset.mode = light ? "light" : "dark";
  document.documentElement.dataset.palette = design==='classic'?settingsPreferences.palette:'default';
  document.documentElement.style.colorScheme = light ? "light" : "dark";
  applyFavicon();
}

function applyBbPreferences() {
  applyStreamerMode();
  applyColorMode();
  document.documentElement.dataset.toolbar = settingsPreferences.toolbarMenu ? "menu" : "all";
  document.documentElement.toggleAttribute("data-holiday", Boolean(settingsPreferences.holiday));
  document.documentElement.dataset.fadeInactive = String(Boolean(settingsPreferences.fadeInactive));
  document.documentElement.dataset.hideClaude = String(Boolean(settingsPreferences.collapseClaude));
  document.documentElement.dataset.hideCodex = String(Boolean(settingsPreferences.collapseCodex));
}

window.matchMedia?.("(prefers-color-scheme: light)").addEventListener?.("change", () => applyColorMode());
for (const [type, hold] of [["keydown", true], ["keyup", false]]) {
  document.addEventListener(type, (event) => {
    if (event.key === "Control") document.documentElement.dataset.hints = String(hold && settingsPreferences.keyHints);
  });
}
window.addEventListener("blur", () => { document.documentElement.dataset.hints = "false"; });

const providerOptionRows = {
  claude: [
    ["claude_disable_memory", tr("Отключить память Claude Code"), tr("Claude Code не читает и не пишет собственную автопамять в чатах Mecode.")],
    ["claude_disable_subagents", tr("Отключить субагентов провайдера"), tr("Скрыть встроенные субагенты Claude Code. Изменение действует со следующего хода.")],
    ["claude_disable_workflow", tr("Отключить инструмент Workflow"), tr("Скрыть встроенный инструмент Workflow Claude Code.")],
    ["claude_disable_1m", tr("Отключить контекст 1M"), tr("Не использовать окно контекста в 1 млн токенов. Действует со следующего хода.")],
    ["claude_sandbox", tr("Песочница Claude Code"), tr("Выполнять команды Bash в песочнице в режимах «Разрешать правки» и «Авто». Работает на macOS, Linux и WSL2; в обычном Windows параметр может не действовать.")],
    ["claude_chrome", "Claude in Chrome", tr("Запускать Claude Code с инструментами браузера Claude in Chrome. Нужны расширение Chrome и вход в claude.ai.")],
    ["claude_keep_open", tr("Быстрые ответы"), tr("Claude Code остаётся открытым ещё 5 минут после ответа, поэтому следующее сообщение уходит сразу, без нового запуска. Так же работают подключения по API-ключу с полным доступом. Занимает память, одновременно держит до четырёх чатов.")],
    ["claude_mecode_servers_only", tr("Только серверы Mecode"), tr("Ускоряет ответы: Claude Code не подключает MCP-серверы и коннекторы из собственных настроек и не ждёт их перед каждым сообщением. Серверы из раздела «Плагины для ИИ» остаются.")]
  ],
  codex: [
    ["codex_memories", tr("Память Codex"), tr("Разрешить Codex вспоминать память и создавать новые записи из чатов Mecode.")],
    ["codex_disable_subagents", tr("Отключить субагентов провайдера"), tr("Запретить Codex запускать собственные субагенты.")],
    ["codex_plain_sandbox", tr("Обычная песочница Windows"), tr("Включите, если команды Codex не запускаются из-за песочницы с правами администратора. Обычная тоже ограничивает запись, но слабее закрывает сеть. Настройки самого Codex не меняются.")]
  ]
};

const claudeCompactChoices = [[200000, tr("200 тыс. токенов")], [300000, tr("300 тыс. токенов")], [400000, tr("400 тыс. токенов")],
  [600000, tr("600 тыс. токенов")], [800000, tr("800 тыс. токенов")], [0, tr("Решает Claude Code (около 967 тыс.)")]];

function claudeCompactRow(options) {
  const current = Number(options.claude_compact_at) || 0;
  const choices = claudeCompactChoices.some(([value]) => value === current) ? claudeCompactChoices
    : [[current, tr`${contextCount.format(current)} токенов`], ...claudeCompactChoices];
  const select = settingsSelect(choices, String(current));
  select.className = "bb-select";
  select.setAttribute("aria-label", tr("Сжимать контекст Claude Code"));
  select.addEventListener("change", async () => {
    const before = options.claude_compact_at;
    select.disabled = true;
    try {
      options.claude_compact_at = Number(select.value);
      await saveCoreSettings({ provider_options: { claude_compact_at: options.claude_compact_at } });
      showError("settings-error", null);
    } catch (error) {
      options.claude_compact_at = before;
      select.value = String(before);
      showError("settings-error", error);
    } finally {
      select.disabled = false;
    }
  });
  return bbRow(tr("Сжимать контекст Claude Code"), tr("Когда переписка дорастёт до этого размера, Claude Code сам сожмёт её и продолжит. Действует со следующего хода. У моделей с окном меньше выбранного сжатие начнётся раньше."), select);
}

async function renderProviderOptions(page, agent) {
  const config = await request("/api/settings");
  const options = { ...(config.provider_options || {}) };
  if (agent === "codex") window.codexPrompt?.settings(page, options,config.context_compaction);
  const rows = providerOptionRows[agent].map(([key, title, description]) => {
    const input = node("input");
    input.type = "checkbox";
    input.className = "bb-switch";
    input.setAttribute("role", "switch");
    input.setAttribute("aria-label", title);
    input.checked = Boolean(options[key]);
    input.addEventListener("change", async () => {
      input.disabled = true;
      try {
        options[key] = input.checked;
        await saveCoreSettings({ provider_options: { [key]: input.checked } });
        showError("settings-error", null);
      } catch (error) {
        input.checked = !input.checked;
        options[key] = input.checked;
        showError("settings-error", error);
      } finally {
        input.disabled = false;
      }
    });
    return bbRow(title, description, input);
  });
  if (agent === "claude") rows.unshift(claudeCompactRow(options));
  const extra = agent === "claude"
    ? [bbToggle("commandDescriptions", tr("Описания команд"), tr("Заголовком строки Bash служит короткое описание от Claude, а не сама команда. Команда видна при раскрытии строки."), () => { if (activeId) renderFeed(false); })]
    : [];
  page.append(bbCard(agent === "claude" ? "Claude Code" : "Codex", ...rows, ...extra));
}

async function renderAcpSettings(page) {
  const config = await request("/api/settings");
  const launch = config.acp_agent || { bin: "", args: [] };
  const bin = node("input", "bb-input");
  bin.type = "text";
  bin.placeholder = tr("например, opencode");
  bin.value = launch.bin || "";
  bin.setAttribute("aria-label", tr("Программа ACP-агента"));
  const args = node("textarea", "bb-input");
  args.rows = 2;
  args.placeholder = tr("например, acp");
  args.value = (launch.args || []).join("\n");
  args.setAttribute("aria-label", tr("Аргументы ACP-агента"));
  const status = node("p", "review-feedback");
  status.setAttribute("role", "status");
  const save = async () => {
    status.textContent = "";
    try {
      await saveCoreSettings({ acp_agent: { bin: bin.value.trim(), args: args.value.split(/\r?\n/).map(x=>x.trim()).filter(Boolean) } });
      showError("settings-error", null);
      status.textContent = bin.value.trim()
        ? tr("Сохранено. Обратитесь к агенту через @acp.")
        : tr("Сохранено. Агент выключен, если программа не задана и в config.json.");
    } catch (error) {
      throw error;
    }
  };
  const main = bbCard(tr("Внешний ACP-агент"));
  settingsForm(main,[
    bbRow(tr("Программа"), tr("Команда, которая запускает ACP-сервер. Пусто: берётся блок acp из config.json, а если и там пусто, агент выключен."), bin),
    bbRow(tr("Аргументы"), tr("Один аргумент на строку. Пробелы внутри пути сохраняются."), args)],tr("Сохранить запуск"),save);
  page.append(main, status);

  const profileField = (title, placeholder, value = "") => {
    const input = node("input", "bb-input");
    input.type = "text";
    input.placeholder = placeholder;
    input.value = value;
    input.required = true;
    input.setAttribute("aria-label", title);
    return input;
  };
  const saveProfile = async (id, patch) => {
    await saveCoreSettings({ acp_profiles: { entries: { [id]: patch } } });
    await openSettingsSection("acp-agent");
  };
  const profiles = Object.entries(config.acp_profiles?.entries || {}).filter(([, profile]) => !profile.claude_api && !profile.chat_api && profile.launch.bin !== freehandProfile);
  for (const [id, profile] of profiles) {
    const name = profileField(tr("Имя профиля"), "OpenCode", profile.name);
    const alias = profileField(tr("Упоминание профиля"), "opencode", profile.alias);
    alias.pattern = "[a-z][a-z0-9_]{0,31}";
    const card = bbCard(profile.name);
    const launch = bbRow(tr("Команда¦запуск"), "", node("code", "", [profile.launch.bin, ...profile.launch.args].join(" ")));
    const archive = settingsButton(profile.archived ? tr("Включить профиль") : tr("Архивировать профиль"), async () => {
      try {
        await saveProfile(id, { archived: !profile.archived });
      } catch (error) {
        showError("settings-error", error);
      }
    });
    if (!profile.archived) {
      settingsForm(card, [
        launch,
        bbRow(tr("Имя"), "", name),
        bbRow(tr("Упоминание"), `@${profile.alias}`, alias)
      ], tr("Сохранить имя и упоминание"), () => saveProfile(id, { name: name.value.trim(), alias: alias.value.trim() }), archive);
    } else card.querySelector(".bb-card-body").append(launch, bbRow(tr("В архиве"), `@${profile.alias}`, archive));
    page.append(card);
  }
  const name = profileField(tr("Имя нового профиля"), "DeepSeek Harness");
  const alias = profileField(tr("Упоминание нового профиля"), "dsh");
  alias.pattern = "[a-z][a-z0-9_]{0,31}";
  const program = profileField(tr("Программа нового профиля"), "dsh");
  const argv = node("textarea", "bb-input");
  argv.rows = 2;
  argv.placeholder = "--profile\nacp";
  argv.setAttribute("aria-label", tr("Аргументы нового профиля"));
  const create = bbCard(tr("Новый профиль ACP"));
  settingsForm(create, [
    bbRow(tr("Имя"), "", name),
    bbRow(tr("Упоминание"), tr("Строчные латинские буквы, цифры и подчёркивания. Первый символ — буква."), alias),
    bbRow(tr("Программа"), tr("Имя команды или полный путь к файлу."), program),
    bbRow(tr("Аргументы"), tr("Один аргумент на строку."), argv),
  ], tr("Добавить профиль"), () => saveProfile(`acp-${crypto.randomUUID()}`, {
    name: name.value.trim(),
    alias: alias.value.trim(),
    launch: { bin: program.value.trim(), args: argv.value.split(/\r?\n/).map((arg) => arg.trim()).filter(Boolean) },
  }));
  page.append(create, node("p", "settings-note", tr("Разрешения и песочница зависят от ACP-агента. В режиме «Только чтение» Mecode отклоняет запросы разрешения от агента.")));

  page.append(settingsHint(tr("Инструменты MCP"), tr("Внешние серверы, которые получают ACP-агенты."), prefsLink(tr("Плагины для ИИ"), "ai-plugins")));
}

function claudeApiModelList() {
  const list = node("fieldset", "claude-api-model-list");
  const entries = new Map();
  const paint = (models, hidden = []) => {
    entries.clear();
    list.replaceChildren(node("legend", "", tr("Модели в чате")));
    for (const item of models) {
      const id = typeof item === "string" ? item : item && item.id;
      if (!id || entries.has(id)) continue;
      const chat = typeof item === "string" || item.chat !== false;
      const box = node("input");
      box.type = "checkbox";
      box.checked = !hidden.includes(id);
      const label = node("label", "settings-check");
      label.append(box, node("span", "", id));
      if (!chat) label.title = tr("Провайдер помечает модель как несовместимую с чатом");
      entries.set(id, { box, chat });
      list.append(label);
    }
    list.hidden = !entries.size;
  };
  paint([]);
  return {
    list,
    update: paint,
    catalog: () => [...entries.keys()],
    visible: () => [...entries].filter(([, entry]) => entry.box.checked).map(([id]) => id),
    hidden: () => [...entries].filter(([, entry]) => !entry.box.checked).map(([id]) => id),
    firstSuitable: () => [...entries].find(([, entry]) => entry.chat)?.[0] || "",
  };
}

function claudeApiModelControl() {
  const input = node("input", "bb-input");
  input.type = "text";
  input.placeholder = tr("ID модели");
  input.setAttribute("aria-label", tr("ID модели по умолчанию"));
  const select = node("select", "bb-input");
  select.setAttribute("aria-label", tr("Модель по умолчанию из каталога"));
  const wrap = node("div", "claude-api-model-control");
  wrap.append(select, input);
  const options = (ids) => {
    select.replaceChildren();
    const empty = node("option", "", tr("Выберите из каталога"));
    empty.value = "";
    select.append(empty);
    for (const id of ids) {
      const option = node("option", "", id);
      option.value = id;
      select.append(option);
    }
    const current = input.value.trim();
    select.value = ids.includes(current) ? current : "";
  };
  select.addEventListener("change", () => {
    if (select.value) input.value = select.value;
  });
  options([]);
  return { wrap, input, options };
}

function claudeApiInput(label, value, placeholder, type = "text") {
  const input = node("input", "bb-input");
  input.type = type;
  input.value = value;
  input.placeholder = placeholder;
  input.setAttribute("aria-label", label);
  return input;
}

function claudeApiStatus() {
  const status = node("p", "muted");
  status.setAttribute("role", "status");
  return status;
}

function claudeApiDocsHint(url) {
  let host = "";
  try { host = new URL(url).hostname.toLowerCase(); } catch { return ""; }
  if (host === "ccode.si" || host.endsWith(".ccode.si")) {
    return tr("CCode · Anthropic Messages · Free-ключ обходится заголовком x-ccode-client: ccode/1.0 (сервер CCode принимает только значения вида ccode/<версия>); при пустом каталоге подставляются бесплатные модели glm-5.3-flash-free, glm-5.3-free, deepseek-v4.1-flash-free и другие. В чате доступны режимы «Только текст», «Только чтение», «Разрешать правки», «Автопроверка» и «Полный доступ».");
  }
  return "";
}

function claudeApiAliasHint(name, url) {
  const translit = {
    а: "a", б: "b", в: "v", г: "g", д: "d", е: "e", ё: "e", ж: "zh", з: "z", и: "i",
    й: "i", к: "k", л: "l", м: "m", н: "n", о: "o", п: "p", р: "r", с: "s", т: "t",
    у: "u", ф: "f", х: "h", ц: "ts", ч: "ch", ш: "sh", щ: "sch", ъ: "", ы: "y", ь: "",
    э: "e", ю: "yu", я: "ya"
  };
  const normalize = (text) => [...String(text || "").toLowerCase()]
    .map((char) => /[a-z0-9]/.test(char) ? char : (translit[char] ?? (/\s|[-_.\\/]/.test(char) ? "_" : "")))
    .join("").replace(/_+/g, "_").replace(/^[^a-z]+/, "").slice(0, 28).replace(/_+$/, "");
  let base = normalize(name);
  if (!base) {
    try {
      base = normalize(new URL(url).hostname.split(".").find((part) => !["api", "www"].includes(part)) || "");
    } catch {
      base = "";
    }
  }
  return base || "agent";
}

function claudeApiForm(initial, action, submit, embedded = false) {
  const models = claudeApiModelList();
  models.update(initial.catalog || [], initial.hidden || []);
  const name = claudeApiInput(tr("Имя провайдера"), initial.name || "", tr("Например, CCode"));
  const alias = claudeApiInput(tr("Упоминание агента"), initial.alias || "", "ccode");
  alias.pattern = "[a-z][a-z0-9_]{0,31}";
  const baseUrl = claudeApiInput(tr("Базовый URL"), initial.base_url || "", "https://api.ccode.si", "url");
  const key = claudeApiInput(tr("API-ключ"), "", initial.id ? tr("Оставьте пустым, если ключ не меняется") : tr("Ключ для заголовка Authorization (Bearer)"), "password");
  key.autocomplete = "off";
  const model = claudeApiModelControl();
  model.input.value = initial.model || "";
  model.options(models.catalog());
  const catalogStatus = claudeApiStatus();
  const chatStatus = claudeApiStatus();
  const docsHint = node("p", "muted", claudeApiDocsHint(initial.base_url || ""));
  docsHint.hidden = !docsHint.textContent;
  const urlNote = node("p", "muted", tr("Адрес изменился: введите ключ для нового адреса. Старый ключ туда не отправляется; ID профиля и история Mecode сохраняются, а сессия Claude Code начнётся с нового адреса."));
  urlNote.hidden = true;

  const normalized = (url) => String(url || "").trim().replace(/\/+$/, "");
  const payload = () => {
    const catalog = models.catalog();
    let modelId = model.input.value.trim();
    if (models.hidden().includes(modelId)) modelId = models.visible()[0] || "";
    return {
      base_url: normalized(baseUrl.value),
      model: modelId,
      catalog,
      hidden: models.hidden().filter((id) => catalog.includes(id)),
    };
  };
  const urlChanged = () => normalized(baseUrl.value) !== normalized(initial.base_url);
  const showHelp = (message) => {
    const hint = claudeApiDocsHint(payload().base_url);
    if (!hint || message.includes("https://api.ccode.si")) return message;
    return `${message} ${hint}`;
  };
  const discover = async () => {
    catalogStatus.textContent = tr("Загружаем каталог…");
    const url = payload().base_url;
    const credential = key.value.trim();
    if (!credential && !initial.id) throw new Error(tr("Сначала введите API-ключ: без него провайдер не отдаёт каталог."));
    if (!credential && urlChanged()) throw new Error(tr("Для нового адреса введите ключ, чтобы загрузить каталог."));
    const entries = credential
      ? await settingInvoke("claude_api_models", { baseUrl: url, key: credential })
      : await settingInvoke("claude_api_profile_models", { id: initial.id });
    if (url !== payload().base_url) return;
    const ids = entries.map((entry) => entry.id);
    models.update(entries, models.hidden().filter((id) => ids.includes(id)));
    model.options(models.catalog());
    const current = model.input.value.trim();
    if (!current) model.input.value = models.firstSuitable() || ids[0] || "";
    catalogStatus.textContent = ids.length
      ? tr`Каталог: ${ids.length} моделей. По умолчанию выбрана первая совместимая — её можно сменить.`
      : tr("Каталог пуст. Введите ID модели вручную: сохранение и проверка чата доступны и без каталога.");
    if (!ids.length) catalogStatus.textContent = showHelp(catalogStatus.textContent);
  };
  const loadModels = settingsButton(tr("Загрузить модели"), async () => {
    loadModels.disabled = true;
    catalogStatus.textContent = "";
    chatStatus.textContent = "";
    try {
      await discover();
    } catch (error) {
      catalogStatus.textContent = showHelp(errorText(error));
    } finally {
      loadModels.disabled = false;
    }
  });
  const check = settingsButton(tr("Проверить чат"), async () => {
    check.disabled = true;
    chatStatus.textContent = "";
    try {
      const data = payload();
      if (!data.model) throw new Error(tr("Сначала выберите модель или введите её ID."));
      if (!key.value.trim()) throw new Error(tr("Для проверки чата введите API-ключ."));
      if (!await confirmChatAction(tr("Проверить чат и инструменты?"), tr("Сервер получит два тестовых запроса без истории чата. Инструменты не запускаются. Возможен расход токенов."), tr("Отправить"))) return;
      chatStatus.textContent = await settingInvoke("claude_api_check", { api: data, key: key.value.trim() });
    } catch (error) {
      chatStatus.textContent = showHelp(errorText(error));
    } finally {
      check.disabled = false;
    }
  });

  let discoverTimer = 0;
  const scheduleDiscover = () => {
    clearTimeout(discoverTimer);
    urlNote.hidden = !initial.id || !urlChanged();
    docsHint.textContent = claudeApiDocsHint(baseUrl.value);
    docsHint.hidden = !docsHint.textContent;
    if (!alias.value.trim()) alias.placeholder = tr`Например, ${claudeApiAliasHint(name.value, baseUrl.value)}`;
    if (key.value.trim().length < 8 || !baseUrl.value.trim()) return;
    discoverTimer = setTimeout(async () => {
      try {
        await discover();
      } catch (error) {
        catalogStatus.textContent = showHelp(errorText(error));
      }
    }, 700);
  };
  if (!embedded) {
    key.addEventListener("input", scheduleDiscover);
    baseUrl.addEventListener("input", scheduleDiscover);
  }
  name.addEventListener("input", () => {
    if (!alias.value.trim()) alias.placeholder = tr`Например, ${claudeApiAliasHint(name.value, baseUrl.value)}`;
  });

  const tests = node("div", "settings-row");
  tests.append(loadModels, check);
  const card = embedded ? node("div", "cx-anthropic") : bbCard(initial.name || tr("Claude Code со своим API"));
  settingsForm(card, [
    ...(initial.id ? [bbRow(tr("ID профиля"), tr("История Mecode остаётся привязанной к этому профилю при смене адреса."), node("code", "", initial.id))] : []),
    ...(!embedded ? [bbRow(tr("Базовый URL"), tr("Адрес шлюза с Anthropic Messages. Для CCode — https://api.ccode.si."), baseUrl)] : []),
    bbRow(initial.id ? tr("Новый API-ключ") : tr("API-ключ"), tr("Хранится в Windows Credential Manager и не показывается."), key),
    bbRow(tr("Модель по умолчанию"), tr("Список каталога или ручной ID. Первая совместимая выбирается автоматически."), model.wrap),
    bbRow(tr("Имя провайдера"), tr("Отображается в чате. Можно изменить."), name),
    bbRow(tr("Упоминание"), tr("Для @упоминания: строчные латинские буквы, цифры и подчёркивания. Пусто — сгенерируем из имени или домена и проверим конфликты."), alias),
    tests, models.list, docsHint, urlNote, catalogStatus, chatStatus,
  ], action, submit);
  if (initial.catalog && initial.catalog.length) {
    catalogStatus.textContent = tr`Моделей в сохранённом каталоге: ${models.catalog().length}. «Загрузить модели» обновит список.`;
  }
  return { card, models, payload, discover, name, alias, key, baseUrl, catalogStatus, chatStatus, urlNote };
}

function editClaudeApiProfile(id, profile, section) {
  const api = profile.claude_api;
  const ui = claudeApiForm({
    id,
    name: profile.name,
    alias: profile.alias,
    base_url: api.base_url,
    model: api.model,
    catalog: [api.model, ...(api.catalog || [])].filter(Boolean),
    hidden: api.hidden || [],
  }, tr("Сохранить профиль"), async () => {
    const data = ui.payload();
    if (!data.model) throw new Error(tr("Выберите модель из каталога или введите ID."));
    if (!ui.urlNote.hidden && !ui.key.value.trim()) {
      throw new Error(tr("Для нового адреса введите ключ: старый ключ на новый адрес не отправляется."));
    }
    await settingInvoke("claude_api_profile_update", {
      id,
      api: data,
      name: ui.name.value.trim(),
      alias: ui.alias.value.trim(),
      key: ui.key.value.trim() || null,
    });
    ui.key.value = "";
    await openSettingsSection(section);
  });
  ui.card.querySelector(".settings-actions > .send").after(settingsButton(profile.archived ? tr("Включить профиль") : tr("Архивировать профиль"), async () => {
    try {
      await saveCoreSettings({ acp_profiles: { entries: { [id]: { archived: !profile.archived } } } });
      await openSettingsSection(section);
    } catch (error) {
      showError("settings-error", error);
    }
  }));
  return ui.card;
}

function createClaudeApiProfile(section, baseUrl, preset, auto = false) {
  let manualBusy = false;
  const create = claudeApiForm({ base_url: baseUrl, name: preset?.name, alias: preset?.alias }, tr("Сохранить профиль"), async () => {
    if (manualBusy) return false;
    const key = create.key.value.trim();
    if (!create.payload().catalog.length) {
      try {
        await create.discover();
      } catch (error) {
        if (!create.payload().model) throw error;
      }
    }
    if (!create.card.isConnected) return false;
    const data = create.payload();
    if (!data.model) {
      create.catalogStatus.textContent = tr("Каталог недоступен. Введите ID модели вручную.");
      throw new Error(tr("Каталог недоступен. Введите ID модели вручную."));
    }
    await settingInvoke("claude_api_save", {
      api: data,
      key,
      name: create.name.value.trim(),
      alias: create.alias.value.trim(),
    });
    create.key.value = "";
    await loadAcpProfiles();
    if (create.card.isConnected) await openSettingsSection(section);
  }, true);
  if (auto) {
    // CCode настраивается сама: пользователь вставляет только API-ключ.
    // Адрес, каталог, совместимая модель, профиль и проверка ключа (в claude_api_save) делаются автоматически.
    create.card.insertBefore(node("p", "cx-note", tr("Вставьте API-ключ — адрес, каталог, модель и профиль настроятся автоматически.")), create.card.firstChild);
    let busy = false, timer = 0, wanted = "", tried = "";
    const connect = async () => {
      if (busy || !create.card.isConnected) return;
      const key = wanted;
      if (!key || key === tried || key.length < 4) return;
      busy = manualBusy = true;
      tried = key;
      create.catalogStatus.textContent = tr("Проверяю ключ и загружаю каталог…");
      try {
        await create.discover();
        if (!create.card.isConnected) return;
        const data = create.payload();
        if (!data.model) throw new Error(tr("Каталог пуст. Введите ID модели вручную и нажмите «Сохранить профиль»."));
        create.catalogStatus.textContent = tr("Сохраняю профиль…");
        const save = () => settingInvoke("claude_api_save", {
          api: data,
          key,
          name: create.name.value.trim(),
          alias: create.alias.value.trim(),
        });
        try { await save(); }
        catch (error) {
          // Псевдоним @ccode уже занят другим профилем — пусть Mecode подберёт свободный.
          if (!create.alias.value.trim() || !String(error?.message || error).includes("псевдоним")) throw error; // i18n: текст ядра
          create.alias.value = "";
          await save();
        }
        create.key.value = "";
        wanted = "";
        await loadAcpProfiles();
        if (create.card.isConnected) await openSettingsSection(section);
      } catch (error) {
        if (create.card.isConnected) create.catalogStatus.textContent = errorText(error);
      } finally {
        busy = manualBusy = false;
        // Повтор, только если пока шла проверка ключ заменили на другой.
        if (wanted && wanted !== key && create.card.isConnected) void connect();
      }
    };
    create.key.addEventListener("input", () => {
      clearTimeout(timer);
      wanted = create.key.value.trim();
      if (!wanted) {
        create.catalogStatus.textContent = "";
        return;
      }
      timer = setTimeout(() => { if (create.card.isConnected) void connect(); }, 700);
    });
  }
  return create.card;
}

async function renderClaudeApiSettings(page) {
  const config = await request("/api/settings");
  const profiles=config.acp_profiles?.entries || {};
  const rows=[bbRow(tr("Подключения моделей"),tr("OpenAI Chat Completions и Anthropic Messages"),prefsLink(tr("Подключить"),"connections")),
    bbRow(tr("Codex и Claude Code"), tr("Модели и разрешения для новых чатов."),prefsLink(tr("Провайдеры"),"providers")),
    bbRow("FreeHand",Object.values(profiles).some(p=>!p.archived && p.launch?.bin===freehandProfile)?tr("Включён"):tr("Экспериментальный агент"),prefsLink(tr("Настроить"),"experiments")),
    bbRow(tr("Внешние агенты"),tr`Профилей ACP: ${Object.values(profiles).filter(p=>!p.archived&&!p.claude_api&&!p.chat_api&&p.launch?.bin!==freehandProfile).length}`,prefsLink("ACP","acp-agent"))];
  page.append(bbCard(tr("Подключения"), ...rows));
  for (const [id, profile] of Object.entries(profiles)) {
    if (profile.claude_api) page.append(editClaudeApiProfile(id, profile, "agents"));
  }
}

// Реестр MCP-серверов: внешние инструменты для ACP-агентов.
async function renderMcpSettings(page) {
  const status = node("p", "review-feedback");
  status.setAttribute("role", "status");
  const list = node("div", "settings-list");
  const fail = (error) => showError("settings-error", error);
  const name = profileFieldMcp(tr("Имя сервера"), "Filesystem");
  const command = profileFieldMcp(tr("Команда¦запуск"), "npx");
  const args = node("textarea", "bb-input");
  args.rows = 3;
  args.placeholder = "-y\n@modelcontextprotocol/server-filesystem\n/workspace";
  args.setAttribute("aria-label", tr("Аргументы MCP-сервера"));
  const env = node("textarea", "bb-input");
  env.rows = 2;
  env.placeholder = tr("API_KEY=значение");
  env.setAttribute("aria-label", tr("Переменные среды MCP-сервера"));
  let editing = null;
  let editingDisabled = false;
  const formCard = bbCard(tr("MCP-сервер"));
  const saveServer = async () => {
    status.textContent = "";
    const id = editing || ("mcp" + crypto.randomUUID().replace(/-/g, "")).slice(0, 24);
    const environment = {};
    for (const line of env.value.split("\n")) {
      const trimmed = line.trim();
      if (!trimmed) continue;
      const index = trimmed.indexOf("=");
      if (index <= 0) throw new Error(tr("Укажите переменные MCP в формате ИМЯ=значение."));
      environment[trimmed.slice(0, index).trim()] = trimmed.slice(index + 1);
    }
    const server = {
      name: name.value.trim(),
      command: command.value.trim(),
      args: args.value.split("\n").map((arg) => arg.trim()).filter(Boolean),
      env: environment, disabled: !!editing && editingDisabled, freehand: false,
    };
    if (!server.name || !server.command) {
      throw new Error(tr("Укажите имя и команду MCP-сервера."));
    }
    try {
      await request(`/api/mcp/servers/${id}`, "PUT", server);
      showError("settings-error", null);
      editing = null;
      formCard.querySelector('.send').textContent=tr('Добавить сервер');
      name.value = "";
      command.value = "";
      args.value = "";
      env.value = "";
      status.textContent = tr("Сохранено. Сервер передаётся ACP-агентам при создании сессии.");
      await reload();
    } catch (error) { fail(error); return false; }
  };
  const reload = async () => {
    try {
      const servers = await request("/api/mcp/servers");
      list.replaceChildren();
      if (!servers.length) list.append(node("p", "settings-empty", tr("MCP-серверов пока нет. Добавьте сервер, чтобы его инструменты были доступны агентам.")));
      for (const server of servers) {
        const card = bbCard(`${server.name}${server.disabled ? tr(" · выключен") : ""}`,
          bbRow(tr("Команда¦запуск"), "", node("code", "", [server.command, ...(server.args || [])].join(" "))));
        const body = card.querySelector(".bb-card-body");
        const actions = node("div", "settings-row");
        actions.append(settingsButton(server.disabled ? tr("Включить") : tr("Выключить"), async () => {
          try {
            await request(`/api/mcp/servers/${encodeURIComponent(server.id)}`, "PUT", { ...server, disabled: !server.disabled });
            showError("settings-error", null);
            await reload();
          } catch (error) { fail(error); }
        }));
        actions.append(settingsButton(tr("Изменить"), () => {
          editing = server.id;
          formCard.querySelector('.send').textContent=tr('Сохранить сервер');
          name.focus();
          editingDisabled = !!server.disabled;
          name.value = server.name;
          command.value = server.command;
          args.value = (server.args || []).join("\n");
          env.value = Object.entries(server.env || {}).map(([key, value]) => `${key}=${value}`).join("\n");
          status.textContent = tr`Изменяется сервер «${server.name}». После изменения заново разрешите доступ для Claude Code, Codex и FreeHand.`;
        }));
        const remove = settingsButton(tr("Удалить"), async () => {
          if (!await confirmChatAction(tr("Удалить MCP-сервер?"),server.name,tr("Удалить"))) return;
          try {
            await request(`/api/mcp/servers/${encodeURIComponent(server.id)}`, "DELETE");
            if (editing === server.id) {
              editing = null;
              name.value=command.value=args.value=env.value="";
              formCard.querySelector('.send').textContent=tr('Добавить сервер');
              status.textContent='';
            }
            showError("settings-error", null);
            await reload();
          } catch (error) { fail(error); }
        }, "icon-button is-danger");
        addMcpCheck(body,actions,server);
        actions.append(remove);
        body.append(actions);
        list.append(card);
      }
    } catch (error) { fail(error); }
  };
  settingsForm(formCard, [
    bbRow(tr("Имя"), tr("Название для интерфейса и журнала."), name),
    bbRow(tr("Команда¦запуск"), tr("Имя команды или полный путь к исполняемому файлу."), command),
    bbRow(tr("Аргументы"), tr("Один аргумент на строку."), args),
    bbRow(tr("Переменные среды"), tr("Строки вида КЛЮЧ=значение."), env),
  ], tr("Добавить сервер"), saveServer);
  page.append(list, status, formCard);
  await reload();
}

function profileFieldMcp(title, placeholder) {
  const input = node("input", "bb-input");
  input.type = "text";
  input.placeholder = placeholder;
  input.setAttribute("aria-label", title);
  return input;
}

async function bbFastToggle(config) {
  config ||= await request("/api/settings");
  const input = node("input");
  input.type = "checkbox";
  input.className = "bb-switch";
  input.setAttribute("role", "switch");
  input.setAttribute("aria-label", tr("Разрешить ускорение Codex"));
  input.checked = !config.provider_options?.codex_disable_fast;
  input.addEventListener("change", async () => {
    input.disabled = true;
    try {
      await saveCoreSettings({ provider_options: { codex_disable_fast: !input.checked } });
      setDesktopPreference("allowFast", input.checked);
      showError("settings-error", null);
    } catch (error) {
      input.checked = !input.checked;
      showError("settings-error", error);
    } finally {
      input.disabled = false;
    }
  });
  settingsPreferences.allowFast = input.checked;
  return bbRow(tr("Разрешить ускорение Codex"), tr("Выключите, чтобы все новые ходы Codex шли на стандартном тарифе, включая очередь. Кнопка «Ускорение» скрывается."), input);
}

// ---- Горячие клавиши в стиле bb ----
const bbKeyGroups = [tr("Чаты"), tr("Окно и панели"), tr("Поле ввода и модели"), tr("Настройки и проверка")];

function bbVisibleRoomButtons() {
  return [...document.querySelectorAll("#room-list .room-button[data-room]:not(.message-match)")];
}

function bbOpenRoomAt(index) {
  const buttons = bbVisibleRoomButtons();
  if (index >= 0 && index < buttons.length) selectRoom(buttons[index].dataset.room);
}

function bbStepRoom(direction) {
  const buttons = bbVisibleRoomButtons();
  if (!buttons.length) return;
  const current = buttons.findIndex((button) => button.dataset.room === activeId);
  const next = current < 0 ? 0 : (current + direction + buttons.length) % buttons.length;
  selectRoom(buttons[next].dataset.room);
}

function bbTogglePanel(id) {
  const toggle = $(id === "sidebar" ? "navigation-toggle" : "inspector-toggle");
  setPanelVisibility($(id), toggle.getAttribute("aria-expanded") !== "true", toggle);
}

function bbCycle(list, current, direction) {
  const index = list.indexOf(current);
  return list[(index < 0 ? 0 : index + direction + list.length) % list.length];
}

async function bbCycleAgentSettings(kind, direction) {
  const room = rooms.get(activeId);
  const current = room?.agents?.[composerAgent];
  if (!room || !current || room.workflow || !connected) return;
  const catalog = await loadModels().catch(() => null);
  if (!catalog) return;
  let next;
  if (kind === "model") {
    const entries = [{ id: "" }, ...(catalog[composerAgent] || []).filter((entry) => entry.id)];
    const target = bbCycle(entries.map((entry) => entry.id), current.model, direction);
    const entry = entries.find((item) => item.id === target);
    next = { ...current, model: target, effort: "", fast: Boolean(current.fast && canUseFast(composerAgent,entry)) };
  } else {
    const model = modelEntry(composerAgent, current.model);
    if (current.effort === "persistent" && model?.persistent) return;
    const levels = regularEfforts(model);
    next = { ...current, effort: bbCycle(levels, current.effort, direction) };
  }
  try {
    await persistAgent(activeId, composerAgent, next);
  } catch (error) {
    showError("inline-error", error);
  }
}

function bbCycleProvider(direction) {
  if (!agents.includes(composerAgent)) return;
  const enabled = agents.filter((agent) => !(agent in disabledAgentMap));
  if (!enabled.length) return;
  composerAgent = bbCycle(enabled, composerAgent, direction);
  renderComposerControls(rooms.get(activeId));
}


function bbOpenSettingsPage(id) {
  const dialog = $("settings-dialog");
  if (dialog.open) void openSettingsSection(id);
  else openSettings(id);
}

function bbStepSettingsPage(direction) {
  const ids = settingsGroups.flatMap(([, sections]) => sections);
  const current = ids.indexOf(settingsPage);
  bbOpenSettingsPage(ids[(current + direction + ids.length) % ids.length]);
}

const bbSettingsPages = [
  "general", "providers", "appearance", "keyboard", "environment", "storage",
  "claude-code", "codex-provider", "experiments",
];

const bbShortcutDefs = [
  { id: "workbench",group:0,label:tr("Рабочее пространство"),desc:tr("Проверки проекта, папки с чатами и нагрузка."),combo:"Ctrl+Shift+K",run:()=>window.mecodeDesk?.open() },
  { id: "workSearch",group:0,label:tr("Поиск по перепискам"),desc:tr("Найти сообщение во всех чатах."),combo:"Ctrl+Shift+F",run:()=>searchMessagesEverywhere() },
  { id: "workEvents",group:0,label:tr("Центр уведомлений"),desc:tr("Открыть последние события."),combo:"Ctrl+Shift+J",run:()=>openInbox() },
  { id: "cliAccounts", group: 3, label: tr("Сменить аккаунт"), desc: tr("Выбрать профиль Codex или Claude Code."), combo: "Ctrl+Shift+U", run: () => cliAccounts.open() },
  { id: "newChat", group: 0, label: tr("Новый чат"), desc: tr("Открыть черновик нового чата."), combo: "Ctrl+N", run: () => openNewChatDraft() },
  { id: "search", group: 0, label: tr("Поиск чатов"), desc: tr("Перейти к поиску в списке чатов."), combo: "Ctrl+K", run: () => {
    setPanelVisibility($("sidebar"), true, $("navigation-toggle"));
    $("room-search").focus();
  } },
  { id: "renameChat", group: 0, label: tr("Переименовать чат"), desc: tr("Переименовать текущий чат."), combo: "", run: () => activeId && openRoomDialog("rename") },
  { id: "archiveChat", group: 0, label: tr("Архивировать чат"), desc: tr("Отправить текущий чат в архив или вернуть его."), combo: "", run: () => activeId && $("archive-room").click() },
  { id: "prevChat", group: 0, label: tr("Предыдущий чат"), desc: tr("Открыть предыдущий чат в списке."), combo: "Ctrl+Shift+[", run: () => bbStepRoom(-1) },
  { id: "nextChat", group: 0, label: tr("Следующий чат"), desc: tr("Открыть следующий чат в списке."), combo: "Ctrl+Shift+]", run: () => bbStepRoom(1) },
  ...Array.from({ length: 9 }, (_, index) => ({
    id: `openChat${index + 1}`, group: 0, label: tr`Открыть чат ${index + 1}`, desc: tr`Открыть чат ${index + 1} в списке.`, combo: `Ctrl+${index + 1}`, run: () => bbOpenRoomAt(index)
  })),
  { id: "settings", group: 1, label: tr("Открыть настройки"), desc: tr("Открыть или закрыть настройки Mecode."), combo: "Ctrl+,", run: () => {
    const dialog = $("settings-dialog");
    if (dialog.open) dialog.close();
    else openSettings();
  }, allowInModal: true },
  { id: "sidebar", group: 1, label: tr("Список чатов"), desc: tr("Показать или скрыть список чатов."), combo: "Ctrl+\\", run: () => bbTogglePanel("sidebar") },
  { id: "inspector", group: 1, label: tr("Панель контекста"), desc: tr("Показать или скрыть панель контекста."), combo: "Ctrl+J", run: () => bbTogglePanel("inspector") },
  { id: "clearContext", group: 0, label: tr("Очистить контекст"), desc: tr("Агенты забудут разговор до этого места, история остаётся в чате."), combo: "", run: () => void clearRoomContext() },
  { id: "compactContext", group: 0, label: tr("Сжать контекст"), desc: tr("Сводка заменит агентам прошлый разговор. Проверьте её перед подтверждением."), combo: "", run: () => { document.getElementById("room-action-list")?.setAttribute("hidden", ""); void compactRoomContext(); } },
  { id: "openTerminal", group: 1, label: tr("Открыть терминал"), desc: tr("Открыть терминал в папке текущего чата."), combo: "Ctrl+Shift+Enter", run: () => openTerminalPanel() },
  { id: "stopAgents", group: 1, label: tr("Остановить агентов"), desc: tr("Остановить работающих агентов в чате."), combo: "", run: () => { if (!$("stop").hidden) $("stop").click(); } },
  { id: "focusComposer", group: 2, label: tr("Поле ввода"), desc: tr("Перейти в поле ввода и поставить курсор в конец."), combo: "Ctrl+Shift+C", run: () => {
    draft.focus();
    draft.setSelectionRange(draft.value.length, draft.value.length);
  } },
  { id: "modelPicker", group: 2, label: tr("Выбор модели"), desc: tr("Открыть или закрыть выбор модели."), combo: "Ctrl+Shift+M", run: () => { if (!$("model-toggle").disabled) $("model-toggle").click(); } },
  { id: "modelNext", group: 2, label: tr("Следующая модель"), desc: tr("Выбрать следующую модель провайдера, по кругу."), combo: "Alt+M", run: () => void bbCycleAgentSettings("model", 1) },
  { id: "modelPrev", group: 2, label: tr("Предыдущая модель"), desc: tr("Выбрать предыдущую модель провайдера, по кругу."), combo: "Alt+Shift+M", run: () => void bbCycleAgentSettings("model", -1) },
  { id: "providerNext", group: 2, label: tr("Следующий провайдер"), desc: tr("Выбрать следующего провайдера в поле ввода."), combo: "Alt+P", run: () => bbCycleProvider(1) },
  { id: "providerPrev", group: 2, label: tr("Предыдущий провайдер"), desc: tr("Выбрать предыдущего провайдера в поле ввода."), combo: "Alt+Shift+P", run: () => bbCycleProvider(-1) },
  { id: "effortNext", group: 2, label: tr("Больше рассуждения"), desc: tr("Следующий уровень рассуждения, по кругу."), combo: "Alt+T", run: () => void bbCycleAgentSettings("effort", 1) },
  { id: "effortPrev", group: 2, label: tr("Меньше рассуждения"), desc: tr("Предыдущий уровень рассуждения, по кругу."), combo: "Alt+Shift+T", run: () => void bbCycleAgentSettings("effort", -1) },
  ...bbSettingsPages.map((page, index) => ({
    id: `settingsPage-${page}`,
    group: 3,
    get label() { return tr`Настройки: ${settingsSections.find(([id]) => id === page)[1]}`; },
    get desc() { return tr`Открыть раздел «${settingsSections.find(([id]) => id === page)[1]}» напрямую.`; },
    combo: `Ctrl+Alt+${index + 1}`,
    run: () => bbOpenSettingsPage(page),
    allowInModal: true,
  })),
  { id: "settingsNext", group: 3, label: tr("Следующий раздел настроек"), desc: tr("Перейти к следующему разделу настроек, по кругу."), combo: "Ctrl+Alt+]", run: () => bbStepSettingsPage(1), allowInModal: true },
  { id: "settingsPrev", group: 3, label: tr("Предыдущий раздел настроек"), desc: tr("Перейти к предыдущему разделу настроек, по кругу."), combo: "Ctrl+Alt+[", run: () => bbStepSettingsPage(-1), allowInModal: true },
  { id: "refreshLimits", group: 3, label: tr("Обновить лимиты"), desc: tr("Обновить лимиты подписок в боковой панели."), combo: "Ctrl+Alt+L", run: () => { if (!$("refresh-limits").disabled) $("refresh-limits").click(); } },
  { id: "toggleArchive", group: 3, label: tr("Список или архив чатов"), desc: tr("Переключить список чатов между обычным видом и архивом."), combo: "Ctrl+Alt+A", run: () => $("archive-toggle").click() },
  { id: "viewChat", group: 1, label: tr("Диалог"), desc: tr("Вернуться к переписке."), combo: "Alt+1", run: () => window.mecodeViews?.revealChat(true) },
  { id: "viewProject", group: 1, label: tr("Файлы"), desc: tr("Посмотреть файлы текущего чата."), combo: "Alt+2", run: () => window.mecodeViews?.show("project") },
  { id: "viewReview", group: 1, label: tr("Изменения"), desc: tr("Итог запуска, правки файлов и замечания."), combo: "Alt+3", run: () => window.mecodeViews?.show("review") },
  { id: "viewCanvas", group: 1, label: tr("Доска¦холст"), desc: tr("Чаты, заметки и сайты на одном холсте."), combo: "Alt+4", run: () => window.mecodeViews?.show("canvas") }
];

function bbShortcutOf(id) {
  return settingsPreferences.shortcutMap[id] ?? bbShortcutDefs.find((def) => def.id === id).combo;
}

const bbCodeNames = {
  BracketLeft: "[", BracketRight: "]", Backslash: "\\", Comma: ",", Period: ".", Slash: "/", Semicolon: ";",
  Quote: "'", Backquote: "`", Minus: "-", Equal: "=", Space: "Space"
};

// Сочетание считается по физической клавише: работает при русской раскладке.
function bbNormalizeCombo(event) {
  if (["Control", "Shift", "Alt", "Meta"].includes(event.key)) return "";
  let key = event.key;
  if (/^Key[A-Z]$/.test(event.code)) key = event.code.slice(3);
  else if (/^Digit\d$/.test(event.code)) key = event.code.slice(5);
  else if (event.code in bbCodeNames) key = bbCodeNames[event.code];
  else if (key.length === 1) key = key.toUpperCase();
  return [event.ctrlKey || event.metaKey ? "Ctrl" : "", event.altKey ? "Alt" : "", event.shiftKey ? "Shift" : "", key].filter(Boolean).join("+");
}

function bbComboLabel(combo) {
  return combo ? combo.split("+").join(" + ") : tr("Не назначено");
}

const bbReservedCombos = new Set(["Ctrl+C", "Ctrl+V", "Ctrl+X", "Ctrl+A", "Ctrl+Z", "Ctrl+Y", "Ctrl+Enter", "Ctrl+Backspace", "Ctrl+Delete", "Alt+F4", "Ctrl+W", "Ctrl+R", "Ctrl+F5", "Alt+Left", "Alt+Right"]);
let bbCapture = null;

function bbShortcutAction(event) {
  // Windows использует Alt и цифровой блок для ввода символов по коду.
  if (event.isComposing || event.repeat || (event.altKey && event.code.startsWith("Numpad"))) return null;
  const combo = bbNormalizeCombo(event);
  if (!combo || !combo.includes("+") || bbReservedCombos.has(combo)) return null;
  return bbShortcutDefs.find((def) => bbShortcutOf(def.id) === combo)?.id ?? null;
}

function bbRunShortcut(id, event) {
  const def = bbShortcutDefs.find((item) => item.id === id);
  const modal = document.querySelector("dialog[open]");
  if (modal && !(def.allowInModal && modal === $("settings-dialog"))) return;
  if (def.allowInModal && modal && modal !== $("settings-dialog")) return;
  event.preventDefault();
  def.run(event);
}

function bbIconButton(label, path, handler, disabled) {
  const button = node("button", "bb-key-icon");
  button.type = "button";
  button.setAttribute("aria-label", label);
  button.title = label;
  button.disabled = disabled;
  button.innerHTML = `<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${path}</svg>`;
  button.addEventListener("click", handler);
  return button;
}

function bbSetCombo(id, combo) {
  const def = bbShortcutDefs.find((item) => item.id === id);
  if (combo === def.combo) delete settingsPreferences.shortcutMap[id];
  else settingsPreferences.shortcutMap[id] = combo;
  setDesktopPreference("shortcutMap", settingsPreferences.shortcutMap);
}

function renderBbShortcutRows(list, filter) {
  list.replaceChildren();
  const query = filter.value.trim().toLocaleLowerCase();
  bbKeyGroups.forEach((groupName, groupIndex) => {
    const defs = bbShortcutDefs.filter((def) => def.group === groupIndex
      && (!query || `${def.label} ${def.desc} ${bbShortcutOf(def.id)}`.toLocaleLowerCase().includes(query)));
    if (!defs.length) return;
    const rows = [];
    for (const def of defs) {
      const row = node("div", "bb-row bb-keyrow");
      const text = node("div", "bb-row-text");
      text.append(node("strong", "", def.label), node("small", "", def.desc));
      if (def.combo && def.id in settingsPreferences.shortcutMap) {
        const defaults = node("div", "bb-defaults");
        defaults.append(node("span", "", tr("По умолчанию:")), node("kbd", "", bbComboLabel(def.combo)));
        text.append(defaults);
      }
      const current = bbShortcutOf(def.id);
      const keys = node("button", "bb-keybox", bbComboLabel(current));
      keys.type = "button";
      keys.title = tr("Нажмите и введите новое сочетание. Escape отменяет.");
      keys.addEventListener("click", () => {
        bbCapture?.();
        keys.textContent = tr("Нажмите сочетание…");
        const capture = (event) => {
          event.preventDefault();
          event.stopPropagation();
          if (event.key === "Escape") return finish();
          const combo = bbNormalizeCombo(event);
          if (!combo) return;
          if (!combo.includes("+")) {
            showError("settings-error", new Error(tr("Сочетание должно включать Ctrl, Alt или Shift.")));
            return;
          }
          if (bbReservedCombos.has(combo)) {
            showError("settings-error", new Error(tr`«${bbComboLabel(combo)}» зарезервировано для редактирования текста или окна.`));
            return;
          }
          const taken = bbShortcutDefs.find((other) => other.id !== def.id && bbShortcutOf(other.id) === combo);
          if (taken) {
            showError("settings-error", new Error(tr`«${bbComboLabel(combo)}» уже занято: ${taken.label}.`));
            return;
          }
          finish(combo);
        };
        const finish = (combo) => {
          document.removeEventListener("keydown", capture, true);
          bbCapture = null;
          if (combo !== undefined) {
            bbSetCombo(def.id, combo);
            showError("settings-error", null);
          }
          renderBbShortcutRows(list, filter);
        };
        document.addEventListener("keydown", capture, true);
        bbCapture = () => {
          document.removeEventListener("keydown", capture, true);
          bbCapture = null;
        };
      });
      const clear = bbIconButton(tr("Снять назначение"), '<path d="M6 6l12 12M18 6L6 18"/>', () => {
        bbSetCombo(def.id, "");
        showError("settings-error", null);
        renderBbShortcutRows(list, filter);
      }, !current);
      const reset = bbIconButton(tr("Вернуть значение по умолчанию"), '<path d="M20 12a8 8 0 1 1-2.5-5.8"/><path d="M20 4v5h-5"/>', () => {
        const taken = def.combo && bbShortcutDefs.find((other) => other.id !== def.id && bbShortcutOf(other.id) === def.combo);
        if (taken) {
          showError("settings-error", new Error(tr`«${bbComboLabel(def.combo)}» уже занято: ${taken.label}.`));
          return;
        }
        delete settingsPreferences.shortcutMap[def.id];
        setDesktopPreference("shortcutMap", settingsPreferences.shortcutMap);
        showError("settings-error", null);
        renderBbShortcutRows(list, filter);
      }, !(def.id in settingsPreferences.shortcutMap));
      const controls = node("div", "bb-key-controls");
      controls.append(keys, clear, reset);
      row.append(text, controls);
      rows.push(row);
    }
    list.append(bbCard(groupName, ...rows));
  });
  if (!list.childElementCount) list.append(node("p", "settings-empty", tr("Сочетания не найдены")));
}

const retentionChoices = [[null, tr("Никогда")], [7, tr("Через 7 дней")], [14, tr("Через 14 дней")], [30, tr("Через 30 дней")], [90, tr("Через 90 дней")], [180, tr("Через 180 дней")], [365, tr("Через год")]];

async function renderStorageSettings(page) {
  const config = await request("/api/settings");
  const rules = config.retention || {};
  const field = (key, title, description) => {
    const select = node("select", "bb-select");
    for (const [days, label] of retentionChoices) addOption(select, days === null ? "" : String(days), label);
    const saved = rules[key];
    if (saved && !retentionChoices.some(([days]) => days === saved)) addOption(select, String(saved), tr`Через ${saved} дн.`);
    select.value = saved ? String(saved) : "";
    select.setAttribute("aria-label", title);
    select.addEventListener("change", async () => {
      const days = select.value ? Number(select.value) : null;
      if (key === "delete_archived_after_days" && days && !await confirmChatAction(tr("Включить автоматическое удаление?"), tr`Архивные чаты будут удаляться безвозвратно через ${days} дн. после архивации.`,tr("Включить"))) {
        select.value = rules[key] ? String(rules[key]) : "";
        return;
      }
      select.disabled=true;
      try {
        await saveCoreSettings({ retention: { [key]: days } });
        rules[key] = days;
        showError("settings-error", null);
      } catch (error) {
        select.value = rules[key] ? String(rules[key]) : "";
        showError("settings-error", error);
      } finally {select.disabled=false;}
    });
    return bbRow(title, description, select);
  };
  page.append(
    bbCard(tr("Автоматическое хранение"),
      field("archive_after_days", tr("Архивировать неактивные чаты"), tr("После этого срока без сообщений чат уходит в архив. История сохраняется.")),
      field("delete_archived_after_days", tr("Удалять архивные чаты"), tr("Безвозвратно, через этот срок после отправки в архив."))),
    node("p", "settings-note", tr("Автоматическая очистка работает, пока запущено приложение, и проверяется раз в час. Чаты с работающим агентом и чаты сценариев не затрагиваются.")));
}

async function renderNotificationSettings(page) {
  const linux = globalThis.MECODE_OS === "linux";
  const supported = linux || typeof Notification !== "undefined";
  const webview2 = Boolean(window.__TAURI__) && /Windows/.test(navigator.userAgent);
  const status = node("p", "settings-note");
  const describe = () => {
    status.textContent = !supported
      ? tr("Это окно не поддерживает системные уведомления.")
      : linux ? tr("Уведомления показывает системная служба Linux.")
      : Notification.permission === "granted" ? tr("Разрешение на уведомления получено.")
        : webview2 ? tr("Выберите уровень уведомлений, чтобы включить их для Mecode.")
          : Notification.permission === "denied" ? tr("Уведомления запрещены для этого окна. Разрешите их в настройках системы.")
          : tr("Разрешение появится при включении.");
  };
  describe();
  const select = node("select", "bb-select");
  addOption(select, "off", tr("Выключены"));
  addOption(select, "input", tr("Только когда нужен ответ"));
  addOption(select, "all", tr("Все завершённые ходы"));
  select.value = settingsPreferences.notifyLevel;
  select.disabled = !supported;
  select.setAttribute("aria-label", tr("Уведомления рабочего стола"));
  select.addEventListener("change", async () => {
    const level = select.value;
    select.disabled = true;
    if (level === "off") setDesktopPreference("notifyLevel", "off");
    try {
      if (webview2) {
        await settingInvoke("settings_notification_permission", { enabled: level !== "off" });
      } else if (!linux && level !== "off" && Notification.permission === "default") {
        await Notification.requestPermission();
      }
      if (!linux && level !== "off" && Notification.permission !== "granted") {
        throw new Error(tr("Не удалось получить разрешение на уведомления."));
      }
      if (level !== "off") setDesktopPreference("notifyLevel", level);
      describe();
    } catch (error) {
      select.value = settingsPreferences.notifyLevel;
      status.textContent = errorText(error);
    } finally {
      select.disabled = false;
    }
  });
  const test = settingsButton(tr("Проверить"), async () => {
    if (!supported || (!linux && Notification.permission !== "granted")) {
      describe();
      return;
    }
    try {
      const body = tr("Уведомления работают.");
      if (linux) {
        await settingInvoke("show_windows_notification", { title: "Mecode", body });
        status.textContent = tr("Тестовое уведомление отправлено.");
        return;
      }
      if (webview2 && await settingInvoke("show_windows_notification", { title: "Mecode", body })) {
        status.textContent = tr("Тестовое уведомление отправлено в Windows.");
        return;
      }
      const notification = new Notification("Mecode", { body });
      notification.onshow = () => { status.textContent = tr("Тестовое уведомление показано."); };
      notification.onerror = () => { status.textContent = tr("Не удалось показать тестовое уведомление."); };
    } catch (error) {
      status.textContent = errorText(error);
    }
  }, "bb-button");
  page.append(
    bbCard(tr("Рабочий стол"),
      bbRow(tr("Уведомления рабочего стола"), tr("«Только когда нужен ответ»: вопрос агента или ошибка. «Все»: каждый завершённый ход."), select),
      bbRow(tr("Проверка¦уведомления"), tr("Показать тестовое уведомление."), test)),
    status);
}
