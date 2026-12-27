"use strict";

// Package IDs and the commands that change Windows are restricted in setup.rs.
const setupTools = {
  claude: ["Claude Code", "Агент Anthropic · работает с подпиской Claude"],
  codex: ["Codex", "Агент OpenAI · работает с подпиской ChatGPT"],
  git: ["Git", "Версии файлов, git clone и Git Bash для FreeHand"],
  gh: ["GitHub CLI", "Скачивание репозиториев и релизов из терминала"],
  pwsh: ["PowerShell 7", "Современная оболочка Windows · запуск командой pwsh"],
  terminal: ["Windows Terminal", "Внешний терминал с вкладками и профилями"],
  rg: ["ripgrep", "Быстрый поиск по проекту · rg"],
  zip: ["7-Zip", "Упаковка и распаковка архивов"],
  uv: ["uv", "Пакеты Python и запуск Browser Use через uvx"],
  python: ["Python 3.12", "Скрипты, анализ данных, FreeHand"],
  node: ["Node.js LTS", "JavaScript, npm и npx для Agent Browser"],
  rust: ["Rustup", "Установка Rust и Cargo · для сборки может понадобиться MSVC"],
  go: ["Go", "Компилятор и средства разработки Go"],
  java: ["Java 21 JDK", "Eclipse Temurin · приложения JVM"],
  dotnet: [".NET 10 SDK", "Приложения на C# и F#"]
};
const setupPlugins = [
  { id: "mecodeBrowserUse", name: "Browser Use", dep: "uv", desc: "Управление браузером через Python. Для облака может потребоваться ключ и оплата.", command: "uvx", args: ["--from", "browser-use==1.0.12", "browser-use", "--mcp"] },
  { id: "mecodeAgentBrowser", name: "Agent Browser", dep: "node", desc: "Автоматизация браузера от Vercel. Для отдельного Chrome: npx --yes agent-browser@0.45.0 install.", command: "cmd.exe", args: ["/d", "/c", "npx.cmd", "--yes", "agent-browser@0.45.0", "mcp"] }
];
// Без этих программ часть функций не работает. Наличие и версии проверяет setup/essentials.rs.
const setupEssentials = {
  webview2: ["WebView2", "Окно Mecode, браузер проекта, Claude Duet и Dot", "https://developer.microsoft.com/microsoft-edge/webview2/"],
  git: ["Git и Git Bash", "Изменения файлов, команда агентов, FreeHand", "https://git-scm.com/downloads/win"],
  node: ["Node.js", "Context Mode, Agent Browser и другие плагины для ИИ", "https://nodejs.org/en/download"],
  python: ["Python", "FreeHand и Code Mode", "https://www.python.org/downloads/windows/"],
  uv: ["uv", "Browser Use и плагины на Python", "https://docs.astral.sh/uv/getting-started/installation/"]
};
const setupDoneKey = "mecode.setup.completed";
const setupAgentLinks = {claude: "https://claude.com/product/claude-code", codex: "https://developers.openai.com/codex/cli"};
// О чём окно уже спрашивало. О том же самом оно второй раз само не откроется.
const setupAskedKey = "mecode.setup.asked";
// Что человек ставил из этого окна. Для таких программ Mecode берёт подходящую копию, даже если старая стоит в PATH раньше.
const setupChosenKey = "mecode.setup.chosen";
function setupSaved(name) {
  try { return JSON.parse(localStorage.getItem(name)).filter(key => setupEssentials[key]); }
  catch { return []; }
}
function setupSave(name, keys) { localStorage.setItem(name, JSON.stringify([...new Set(keys)])); }

// Проверка и установка живут отдельно от мастера: его можно скрыть, пока WinGet работает.
const setupPrograms = {winget:false, items:null, updates:{}, problem:"", searchProblem:"", checking:false, searching:false, searched:false, installing:null, round:0};
function updateSetupPrograms(values) {
  Object.assign(setupPrograms, values);
  document.dispatchEvent(new Event("setup-programs"));
}
const setupMissing = items => (items || []).filter(item => item.state !== "ready");
// WinGet может знать о другой, более старой копии: понижать версию не предлагаем.
const setupNewer = (next, now) => !now || next.localeCompare(now, "en", {numeric:true}) > 0;
const setupUpdatable = () => (setupPrograms.items || []).filter(({key, state, version}) =>
  state === "ready" && setupPrograms.updates[key] && setupNewer(setupPrograms.updates[key], version));
async function checkSetupPrograms() {
  if (setupPrograms.installing) return;
  const round = setupPrograms.round + 1;
  updateSetupPrograms({round, items:null, updates:{}, problem:"", searchProblem:"", checking:true, searching:false, searched:false});
  let found = null, problem = "";
  try { found = await settingInvoke("setup_essentials", {chosen:setupSaved(setupChosenKey)}); }
  catch (e) { problem = String(e); }
  if (round === setupPrograms.round) updateSetupPrograms({checking:false, problem, winget:!!found?.winget, items:found?.items || null});
}
// WinGet отвечает секунды, а на плохой сети до двух минут, поэтому новые версии приходят после проверки.
async function searchSetupUpdates() {
  const {round} = setupPrograms;
  updateSetupPrograms({searching:true, searched:true});
  let updates = {}, searchProblem = "";
  try { updates = await settingInvoke("setup_updates"); }
  catch (e) { searchProblem = String(e); }
  // Ответ, который начали ждать до новой проверки или установки, уже неверен.
  if (round === setupPrograms.round) updateSetupPrograms({updates, searchProblem, searching:false});
}
// Итог работы, за которой окно уже не следит.
function setupNotice(failed, done) {
  pushNotice({id:"setup/" + Date.now(), room:"", at:Date.now(), source:"Программы", kind:failed.length ? "error" : "done",
    label:failed.length ? `Не удалось: ${failed.join(", ")}` : `Готово: ${done.join(", ")}`});
}
function installSetupPrograms(work) {
  const run = async () => {
    const failed = [];
    const put = (key, item) => updateSetupPrograms({items:setupPrograms.items.map(old => old.key === key ? item : old)});
    setupSave(setupChosenKey, [...setupSaved(setupChosenKey), ...setupMissing(work).map(item => item.key)]);
    updateSetupPrograms({round:setupPrograms.round + 1, updates:{}, searchProblem:"", searching:false, searched:true});
    for (const item of work) put(item.key, {...item, state:"queued", error:""});
    for (const item of work) {
      put(item.key, {...item, state:"installing", error:""});
      try { put(item.key, await settingInvoke("setup_essential", {key:item.key, upgrade:item.state === "ready"})); }
      catch (e) { failed.push(item.key); put(item.key, {...item, error:String(e)}); }
    }
    // Новые версии ищем заново: список WinGet уже другой.
    updateSetupPrograms({installing:null, searched:false});
    if (document.querySelector("#setup-wizard[data-step=check]")) return;
    const names = keys => keys.map(key => setupEssentials[key][0]);
    setupNotice(names(failed), names(work.map(item => item.key)));
  };
  return setupPrograms.installing ||= Promise.resolve().then(run);
}
// Кому помешает замена Node.js, Git или Python: на них работают агенты, их плагины и команды в терминале.
function setupUsers() {
  const agents = [...rooms.values()].some(room => room.busy?.length);
  const terminals = [...terminalSessions.values()].some(session => session.id);
  return [agents && "Агент ещё отвечает.", terminals && "Открыт терминал."].filter(Boolean).join(" ");
}

function initializeFirstSetup() {
  if (!window.__TAURI__?.core?.invoke || window.MECODE_OPEN_ROOM) return;
  if (localStorage.getItem(setupDoneKey)) void checkEssentials();
  else if (!document.querySelector("dialog[open]")) openSetupWizard();
}
async function checkEssentials() {
  // Окно, которое открывается само, ждёт паузу в наборе: иначе оно съест буквы.
  let typed = -Infinity;
  const note = () => { typed = performance.now(); };
  document.addEventListener("keydown", note, true);
  try {
    await checkSetupPrograms();
    if (!setupPrograms.items) return;
    const missing = setupMissing(setupPrograms.items).map(item => item.key);
    const asked = setupSaved(setupAskedKey).filter(key => missing.includes(key));
    setupSave(setupAskedKey, asked);
    if (missing.every(key => asked.includes(key))) return;
    while (performance.now() - typed < 1500) await new Promise(resolve => setTimeout(resolve, 100));
    if (!document.querySelector("dialog[open]")) openSetupWizard("check", {only:true, checked:true});
  } finally { document.removeEventListener("keydown", note, true); }
}
function renderSetupSettings(page) {
  page.append(bbCard("Первоначальная настройка",
    bbRow("Мастер Mecode", "Агенты, дизайн, языки, GitHub, программы Windows и MCP для браузера.", settingsButton("Открыть", () => openSetupWizard(), "bb-button")),
    bbRow("Агенты", "Claude Code и Codex: установка и вход в аккаунт.", settingsButton("Проверить", () => openSetupWizard("agents", {only:true}), "bb-button")),
    bbRow("Обязательные программы", "WebView2, Git Bash, Node.js, Python и uv. Установка и обновление одной кнопкой.", settingsButton("Проверить", () => openSetupWizard("check", {only:true}), "bb-button")),
    bbRow("Другие программы", "Узнать версии и выбрать обновления через WinGet.", settingsButton("Проверить", () => openSetupWizard("tools"), "bb-button"))));
}
function setupCheckbox(title, description, state, selected, disabled, change) {
  const label = node("label", "setup-choice");
  const input = node("input");
  input.type = "checkbox";
  input.checked = selected;
  input.disabled = disabled;
  input.addEventListener("change", () => change(input.checked));
  const text = node("span");
  text.append(node("strong", "", title), node("small", "", description));
  label.append(input, text, node("span", "setup-tag", state));
  return label;
}
function openSetupWizard(start = "check", {only = false, checked = false} = {}) {
  if (document.getElementById("setup-wizard")) return;
  const dialog = node("dialog", "setup-wizard");
  dialog.id = "setup-wizard";
  dialog.setAttribute("aria-labelledby", "setup-title");
  const head = node("header", "setup-header");
  const title = node("h2"); title.id = "setup-title"; title.tabIndex = -1;
  const steps = node("ol", "setup-steps");
  steps.setAttribute("aria-label", "Этапы настройки");
  const progress = node("span", "setup-progress-label");
  progress.setAttribute("aria-hidden", "true");
  const body = node("div", "setup-body");
  const foot = node("footer", "setup-footer");
  const pages = {
    check: ["Основа", "Всё ли готово к работе?", essentials],
    agents: ["Агенты", "Кто будет работать?", agentsPage],
    design: ["Дизайн", "Как будет выглядеть Mecode?", appearance],
    tools: ["Программы", "Инструменты для работы", programs],
    mcp: ["Расширения", "Браузер для агента", extensions],
    review: ["Подтверждение", "Проверьте свой выбор", review]
  };
  const flow = only ? [start] : Object.keys(pages);
  let page = flow.indexOf(start), design = savedDesign(), look = preferredMode(), busy = false, done = false;
  const at = name => flow[page] === name;
  const last = () => page === flow.length - 1;
  let inventory, outdated = false, loading = false, scanError = "", mcpError = "", registered = [], serversReady = false;
  const picked = new Set(), plugins = new Set();
  const toggle = (set, id, checked) => checked ? set.add(id) : set.delete(id);
  const selected = () => (inventory?.tools || []).filter(t => picked.has(t.key));
  const selectedPlugins = () => setupPlugins.filter(p => plugins.has(p.id));
  const tool = key => inventory?.tools.find(t => t.key === key);
  const sub = message => node("p", "setup-note", message);
  const action = (label, run) => settingsButton(label, run, "setup-action");
  // Окно закрывается в любой момент, в том числе по Escape: всё, что уже началось, доделается без него.
  const close = () => dialog.close();
  document.addEventListener("setup-programs", programsChanged);
  document.addEventListener("agents-ready", agentsChanged);
  dialog.addEventListener("close", () => {
    localStorage.setItem(setupDoneKey, "1");
    document.removeEventListener("setup-programs", programsChanged);
    document.removeEventListener("agents-ready", agentsChanged);
    dialog.remove();
  }, {once:true});
  const skip = action("Пропустить", close);
  head.append(node("span", "setup-brand", "Mecode  /  Настройка"), skip, title, progress, steps);
  const back = action("Назад", () => { if (!busy && page > 0) go(page - 1); });
  const next = settingsButton("Далее", advance, "send");
  const count = node("span", "setup-count");
  foot.append(back, count, next);
  dialog.append(head,body,foot);
  document.body.append(dialog);
  // Кнопка установки сама фокус не получает: пробел или Enter, нажатый при наборе текста, не должен ничего ставить.
  const installs = () => at("check") && setupPrograms.winget && !setupPrograms.installing && setupMissing(setupPrograms.items).length > 0;
  function focusMain() {
    const held = document.activeElement;
    if (dialog.contains(held) && held !== title && held !== dialog) return;
    (next.disabled || installs() ? title : next).focus();
  }
  function go(index) {
    page = index;
    render();
    if (at("check")) programsChanged();
    if (at("agents") && !agentSetup.checking) void checkAgents();
    focusMain();
  }
  function programsChanged() {
    const {items, winget, searched, installing} = setupPrograms;
    // Поиск сам сообщит об изменении и вернёт нас сюда.
    if (at("check") && items && winget && !searched && !installing) { void searchSetupUpdates(); return; }
    if (installing) outdated = true;
    else if (outdated) { outdated = false; inventory = null; }
    if (busy || done || !at("check") && !at("agents") && !at("mcp") && (!at("tools") || inventory)) return;
    const top = body.scrollTop;
    render();
    body.scrollTop = top;
    focusMain();
  }
  function agentsChanged() {
    if (busy || done || !at("agents")) return;
    render();
    focusMain();
  }
  function summary() {
    if (at("check")) {
      const {items, checking, installing} = setupPrograms;
      const missing = setupMissing(items).length, newer = setupUpdatable().length;
      count.textContent = items ? `Готово ${items.length - missing} из ${items.length}` : "";
      // «Далее» не меняет смысл под курсором: обновление без недостающих программ запускает отдельная кнопка.
      setLabel(next, checking ? "Проверяем…" : installing ? "Устанавливаем…" : !installs() ? last() ? "Готово" : "Далее →"
        : newer ? `Установить и обновить · ${missing + newer}` : `Установить недостающее · ${missing}`);
      return;
    }
    if (at("agents")) {
      const ready = Object.keys(cliNames).filter(id => agentState(id) === "ready").length;
      count.textContent = agentSetup.items ? `Готово ${ready} из ${Object.keys(cliNames).length}` : "";
      setLabel(next, last() ? "Готово" : "Далее →");
      return;
    }
    const n = selected().length + plugins.size;
    count.textContent = at("design") ? `Шаг ${page+1} из ${flow.length}` : n ? `Выбрано: ${n}` : "Без установки";
    setLabel(next, !last() ? "Далее →" : n ? "Подтвердить и применить" : "Сохранить дизайн");
  }
  function needRow(key, item) {
    const [name, use, link] = setupEssentials[key];
    const row = node("div", "setup-need");
    row.dataset.need = key;
    row.dataset.state = item?.state || "checking";
    const text = node("span");
    text.append(node("strong", "", name), node("small", "", use));
    if (item?.error) text.append(node("small", "setup-error", item.error));
    const newer = setupUpdatable().includes(item) && setupPrograms.updates[key];
    if (newer) row.dataset.update = "true";
    const label = !item ? setupPrograms.checking ? "Проверяем…" : "Не проверено"
      : item.state === "queued" ? "В очереди"
      : item.state === "installing" ? item.version ? "Обновляется…" : "Устанавливается…"
      : item.state === "old" ? `${item.version}, нужна ${item.minimum} или новее`
      : item.state === "missing" ? item.version ? "Нет Git Bash" : "Не установлено"
      : newer ? `${item.version || "Установлено"} → ${newer}` : item.version || "Установлено";
    row.append(node("i", "setup-mark"), text, node("span", "setup-tag", label));
    if (item && !setupPrograms.installing && (item.error || !setupPrograms.winget && item.state !== "ready")) row.append(action("Скачать", () => openMecodeUrl(link)));
    return row;
  }
  function essentials() {
    const {items, winget, checking, searching, searched, installing, problem, searchProblem} = setupPrograms;
    const missing = setupMissing(items), newer = setupUpdatable();
    if (missing.length && !installing) setupSave(setupAskedKey, [...setupSaved(setupAskedKey), ...missing.map(item => item.key)]);
    body.append(sub(installing ? "Mecode ставит программы по очереди. Окно можно скрыть: установка продолжится, а итог появится в уведомлениях."
      : checking ? "Проверяем программы, которые нужны Mecode…"
      : !items ? `Не удалось проверить программы. ${problem}`
      : !missing.length ? `Все нужные программы на месте. ${searching ? "Ищем обновления…" : newer.length ? "Для части из них есть новые версии." : searched && !searchProblem ? "Обновлений нет." : ""}`.trim()
      : winget ? "Без этих программ часть функций не работает. Mecode скачает их из каталога WinGet и поставит сам. Windows может попросить разрешение."
      : "Без этих программ часть функций не работает. Для установки одной кнопкой нужен WinGet: поставьте App Installer или скачайте программы сами."));
    const list = node("div", "setup-list");
    for (const key of Object.keys(setupEssentials)) list.append(needRow(key, items?.find(item => item.key === key)));
    body.append(list);
    const tools = node("div", "setup-controls");
    if (!checking && !installing) {
      if (missing.length && !winget) tools.append(action("Скачать App Installer", () => openMecodeUrl("https://aka.ms/getwinget")));
      if (newer.length) tools.append(missing.length ? action(`Только недостающее · ${missing.length}`, () => install(missing)) : action(`Обновить · ${newer.length}`, () => install(newer)));
      if (missing.length || newer.length || !items || searchProblem) tools.append(action("Проверить заново", checkSetupPrograms));
    }
    if (!last() && (installing || missing.length && winget)) tools.append(action(installing ? "Продолжить настройку" : "Продолжить без них", () => go(page + 1)));
    if (tools.children.length) body.append(tools);
    if (searchProblem) body.append(sub(`Не удалось узнать о новых версиях. ${searchProblem}`));
    if (!installing && winget && (missing.length || newer.length)) body.append(sub("Начиная установку, вы принимаете лицензии этих программ и условия каталога WinGet."));
  }
  // Достаточно одного агента, поэтому «Далее» здесь никогда не заблокировано.
  function agentsPage() {
    const states = Object.keys(cliNames).map(agentState);
    const ready = states.filter(state => state === "ready").length;
    body.append(sub(agentSetup.problem ? `Не удалось проверить агентов. ${agentSetup.problem}`
      : !agentSetup.items ? "Проверяем Claude Code и Codex…"
      : ready === states.length ? "Оба агента готовы. Можно работать с одним или дать им задачу вместе."
      : ready ? "Одного агента достаточно. Второй пригодится, чтобы проверять работу первого."
      : "Mecode работает через Claude Code и Codex. Начать можно с одного: установите его и войдите в свой аккаунт."));
    const list = node("div", "setup-list");
    for (const id of Object.keys(cliNames)) list.append(agentRow(id));
    body.append(list);
    if (states.includes("signing")) body.append(sub("Завершите вход в браузере. Ссылка скопирована на случай, если он не открылся."));
    if (!agentSetup.checking && !agentSetup.work.size && (agentSetup.problem || ready < states.length)) {
      const tools = node("div", "setup-controls");
      tools.append(action("Проверить заново", checkAgents));
      body.append(tools);
    }
    if (states.includes("missing") && setupPrograms.winget) body.append(sub("Начиная установку, вы принимаете лицензию программы и условия каталога WinGet."));
  }
  function agentRow(id) {
    const state = agentState(id), version = agentSetup.items?.[id]?.version;
    const row = node("div", "setup-need");
    row.dataset.agent = id;
    row.dataset.state = {ready:"ready", missing:"missing", "signed-out":"old", installing:"installing", signing:"installing"}[state] || "checking";
    const text = node("span");
    text.append(node("strong", "", cliNames[id]), node("small", "", setupTools[id][1]));
    const problem = agentSetup.errors.get(id);
    if (problem) text.append(node("small", "setup-error", problem));
    row.append(node("i", "setup-mark"), text, node("span", "setup-tag", {
      checking:"Проверяем…", unknown:"Не проверено", missing:"Не установлен", installing:"Устанавливается…", signing:"Ждём вход…",
      "signed-out":"Нужен вход", ready:/\d+(?:\.\d+)+/.exec(version)?.[0] || "Готов"
    }[state]));
    const work = (label, run) => action(label, async () => {
      let failed = [];
      try { if (await run() === false) return; }
      catch { failed = [cliNames[id]]; }
      if (!dialog.open) setupNotice(failed, [cliNames[id]]);
    });
    if (agentSetup.work.size) return row;
    if (state === "missing") row.append(setupPrograms.winget ? work("Установить", () => installAgent(id)) : action("Скачать", () => openMecodeUrl(setupAgentLinks[id])));
    if (state === "signed-out") row.append(work("Войти", () => signInAgent(id)));
    return row;
  }
  async function install(work) {
    const replaced = work.filter(item => item.version && item.key !== "webview2").map(item => setupEssentials[item.key][0]);
    const users = replaced.length ? setupUsers() : "";
    if (users && !await confirmChatAction("Обновить сейчас?", `${users} Установщик может закрыть программы, которые обновляет: ${replaced.join(", ")}. Ответ агента или команда в терминале тогда прервётся.`, "Обновить")) return;
    void installSetupPrograms(work);
  }
  async function scan() {
    if (loading) return;
    loading = true; scanError = "";
    try {
      inventory = await settingInvoke("setup_inventory");
      for (const key of picked) if (!inventory.winget || !tool(key) || (tool(key).installed && !tool(key).update)) picked.delete(key);
    } catch (e) { scanError = String(e); }
    finally { loading = false; if (dialog.open && !busy && at("tools")) render(); }
  }
  async function loadServers() {
    try { registered = await request("/api/mcp/servers"); }
    catch(e) { mcpError = String(e); }
    serversReady = true;
    if (dialog.open && at("mcp") && !busy) render();
  }
  function appearance() {
    body.append(sub("Выберите рабочее пространство. Нажмите на выбранное ещё раз, чтобы сменить светлый и тёмный вид. Позже всё это можно поменять."));
    const grid = node("div", "design-options");
    grid.dataset.shown = look;
    for (const [key,[name,label]] of Object.entries(workDesigns)) {
      const b = settingsButton("", () => {
        // Как в настройках: повторное нажатие меняет светлый вид на тёмный и обратно.
        if (design === key && !designModes[key]) grid.dataset.shown = look = look === "light" ? "dark" : "light";
        design = key;
        for (const item of grid.children) markDesign(item, item === b);
      }, "design-choice");
      b.dataset.designChoice = key;
      markDesign(b, key === design);
      b.append(designPreview(key), node("strong", "", name), node("small", "", label));
      grid.append(b);
    }
    body.append(grid, sub("Далее Mecode сверит программы Windows с каталогом WinGet. Ничего не установится без подтверждения. Вернуться сюда: Настройки → Мастер настройки."));
  }
  function programs() {
    if (!loading && !inventory && !scanError) void scan();
    if (loading) {
      body.append(sub("Проверяем установленные программы и доступные обновления WinGet…"));
      return;
    }
    const refresh = action("Проверить заново", () => { inventory = null; scanError = ""; render(); });
    if (!inventory) { body.append(sub(scanError), refresh); return; }
    if (!inventory.winget) body.append(sub("WinGet не найден. После установки App Installer перезапустите Mecode."), action("Скачать App Installer", () => openMecodeUrl("https://aka.ms/getwinget")));
    if (inventory.error) body.append(sub(`${inventory.error} Пока показаны только программы из PATH.`));
    const available = inventory.tools.filter(t => t.update);
    const tools = node("div", "setup-controls");
    const mark = keys => {
      for (const key of keys) { const t=tool(key); if (inventory.winget && t && (!t.installed || t.update)) picked.add(key); }
      render();
    };
    if (inventory.winget) {
      tools.append(action("Для GitHub", () => mark(["git","gh"])), action("Для FreeHand", () => mark(["python","git"])));
      if (available.length) tools.append(action(`Выбрать обновления · ${available.length}`, () => mark(available.map(t=>t.key))));
    }
    tools.append(refresh);
    body.append(tools, sub("Отметьте только нужное. Версии из PATH без данных WinGet не обновляются автоматически."));
    for (const [label,keys] of [["Агенты",["claude","codex"]],["Языки и среды",["python","node","rust","go","java","dotnet"]],["GitHub и терминал",["git","gh","uv","pwsh","terminal","rg","zip"]]]) {
      body.append(node("h3", "", label));
      const list = node("div", "setup-list");
      for (const key of keys) {
        const t = tool(key); if (!t) continue;
        const status = t.update ? `${t.version} → ${t.update}` : t.installed ? (t.version || "Установлено") : "Установить";
        const item = setupCheckbox(...setupTools[key], status, picked.has(key), !inventory.winget || (t.installed && !t.update), checked => {toggle(picked, key, checked); summary();});
        item.title = t.package; item.dataset.tool = key;
        if (t.update) item.dataset.update = "true";
        list.append(item);
      }
      body.append(list);
    }
  }
  function extensions() {
    body.append(sub("Необязательно. Это внешние MCP-серверы для совместимых ACP-агентов, не расширения самого Chrome. Для FreeHand выдайте отдельное разрешение в «Экспериментальных функциях»."));
    if (!serversReady || setupPrograms.checking) {body.append(sub("Проверяем подключённые серверы и программы…"));return;}
    if (mcpError) {body.append(sub(mcpError)); return;}
    const list = node("div", "setup-list");
    for (const p of setupPlugins) {
      const existing = registered.find(t => t.id === p.id || t.name.toLowerCase() === p.name.toLowerCase());
      // Прямо на этот шаг приходят из настроек FreeHand, тогда шаг «Программы» ещё не открывали.
      const ready = setupPrograms.items?.some(item => item.key === p.dep && item.state !== "missing") || tool(p.dep)?.installed || picked.has(p.dep);
      const state = existing ? (existing.disabled ? "Отключено в ACP" : "Подключено") : ready ? "Подключить" : `Нужен ${setupTools[p.dep][0]}`;
      if (!ready || existing) plugins.delete(p.id);
      const item = setupCheckbox(p.name, p.desc, state, !!existing && !existing.disabled || plugins.has(p.id), !!existing || !ready,
        checked => { toggle(plugins, p.id, checked); summary(); });
      list.append(item);
    }
    body.append(list,sub("Если не хватает uv или Node.js, вернитесь на шаг «Основа». При первом запуске агент скачает выбранный пакет. Подключайте только доверенные инструменты: они могут открывать сайты и работать с данными браузера."));
  }
  function review() {
    body.append(sub(`Оформление: ${workDesigns[design][0]}${designModes[design] ? "" : look === "light" ? ", светлый вид" : ", тёмный вид"}`));
    for (const t of selected()) body.append(node("p", "setup-plan", `${t.update ? "Обновить" : "Установить"} · ${setupTools[t.key][0]} — ${t.package}${t.update ? ` → ${t.update}` : ""}`));
    for (const p of selectedPlugins()) body.append(node("p", "setup-plan", `Подключить MCP · ${p.name} — ${p.command} ${p.args.join(" ")}`));
    if (selected().length) body.append(sub("Подтверждая установку, вы соглашаетесь с условиями источника WinGet и лицензиями выбранных пакетов. Windows может запросить права администратора."));
    if (plugins.size) body.append(sub("Выбранные MCP будут доступны совместимым ACP-агентам в новых сессиях. Управление: Настройки → Плагины для ИИ."));
    if (!plugins.size && !selected().length) body.append(sub("Никакие программы и расширения устанавливаться не будут."));
    const missing = setupMissing(setupPrograms.items).filter(item => item.state === "missing" || item.state === "old");
    if (missing.length && !setupPrograms.installing) body.append(sub(`Не хватает: ${missing.map(item => setupEssentials[item.key][0]).join(", ")}. Поставить их можно на шаге «Основа».`));
  }
  function render() {
    const [name, heading, draw] = pages[flow[page]];
    dialog.dataset.step = flow[page];
    title.textContent = heading;
    progress.textContent = `Шаг ${page+1} из ${flow.length} · ${name}`;
    steps.hidden = progress.hidden = only;
    steps.replaceChildren(...flow.map((step,i) => {
      const label = pages[step][0];
      const item = node("li", i < page ? "complete" : "");
      if (i === page) item.setAttribute("aria-current", "step");
      item.append(node("span", "", `${i+1}. ${label}`));
      return item;
    }));
    body.replaceChildren(); body.scrollTop = 0;
    draw();
    skip.textContent = at("check") && setupPrograms.installing ? "Скрыть" : only ? "Закрыть" : "Пропустить";
    back.hidden = page === 0;
    if (at("mcp") && !serversReady && !mcpError) void loadServers();
    // Каталог WinGet бывает медленным, а программы на этом шаге необязательные: ждать его, чтобы идти дальше, не нужно.
    next.disabled = (at("check") && !!(setupPrograms.checking || setupPrograms.installing)) || (at("mcp") && (!serversReady || setupPrograms.checking));
    summary();
  }
  async function advance() {
    if (busy) return;
    if (done) {close();return;}
    if (installs()) {await install([...setupMissing(setupPrograms.items), ...setupUpdatable()]);return;}
    if (only) {close();return;}
    if (!last()) {go(page + 1);return;}
    busy = true;
    back.hidden = true; skip.textContent = "Скрыть";
    next.disabled = true; next.textContent="Применяем…"; count.textContent="";
    title.textContent="Настраиваем Mecode";
    body.replaceChildren();
    const failed = new Set();
    const run = async (label, fn) => {
      const line=node("p", "setup-plan", `${label} · выполняется…`);body.append(line);line.scrollIntoView({block:"nearest"});
      try { await fn(); line.textContent=`✓ ${label}`; }
      catch(e) {failed.add(label);line.textContent=`${label} · ${String(e)}`;line.classList.add("setup-error");}
    };
    await run(`Дизайн: ${workDesigns[design][0]}`, () => {
      chooseDesign(design);
      // «Системная» остаётся, пока вид не выбрали явно.
      if (!designModes[design] && preferredMode() !== look) setDesktopPreference("colorMode", look);
    });
    // Два установщика сразу Windows не запустит.
    if (selected().length && setupPrograms.installing) await run("Обязательные программы", () => setupPrograms.installing);
    for(const t of selected()) await run(setupTools[t.key][0], () => settingInvoke("setup_tool", {key:t.key, upgrade:!!t.update}));
    for(const p of selectedPlugins()) await run(p.name, async () => {
      if (!tool(p.dep)?.installed && failed.has(setupTools[p.dep][0])) throw new Error("Не установлена зависимость");
      const servers = await request("/api/mcp/servers");
      if (servers.some(s=>s.id===p.id || s.name.toLowerCase()===p.name.toLowerCase())) throw new Error("Сервер уже есть, настройки оставлены без изменений");
      await request(`/api/mcp/servers/${p.id}`, "PUT", {name:p.name,command:p.command,args:p.args,env:{}});
    });
    if (!dialog.open) setupNotice([...failed], ["настройка Mecode"]);
    title.textContent = failed.size ? "Не всё удалось применить" : "Можно начинать работу";
    if(selected().length) body.append(sub("Агенты увидят новые программы сразу, а уже открытые терминалы нужно открыть заново. Если инструмент не установился, повторите проверку в настройках."));
    body.append(sub("В терминале нажмите «GitHub», чтобы подготовить команду для скачивания проекта."));
    busy=false;done=true;skip.hidden=true;next.disabled=false;next.textContent="Готово";next.focus();
  }
  render(); dialog.showModal(); title.focus();
  if (at("agents")) void checkAgents();
  if (checked || setupPrograms.installing) programsChanged();
  else void checkSetupPrograms();
}

function githubTerminalCommand(source, method) {
  const match = /^(?:https:\/\/github\.com\/)?([a-z0-9][a-z0-9-]{0,38})\/([a-z0-9_.-]{1,104})\/?$/i.exec(source.trim());
  if (!match) return "";
  const name = match[2].replace(/\.git$/i, "");
  if (!name || name === "." || name === ".." || name.startsWith("-")) return "";
  const repo = `${match[1]}/${name}`;
  switch (method) {
    case "git": return `git clone https://github.com/${repo}.git`;
    case "gh": return `gh repo clone ${repo}`;
    case "release": return `gh release download --repo ${repo} --dir ./${name}-release`;
    case "zip": return `Invoke-WebRequest -UseBasicParsing -Uri 'https://api.github.com/repos/${repo}/zipball' -OutFile './${name}-${Date.now()}.zip'`;
    default: return "";
  }
}
function showGithubDownload(session) {
  const dialog = node("dialog", "github-download");
  dialog.setAttribute("aria-label", "Скачать с GitHub");
  const input = node("input");input.placeholder="https://github.com/microsoft/FreeHand";
  input.autocomplete="off";input.spellcheck=false;
  const mode = settingsSelect([["git","Git · клонировать"],["zip","ZIP · без Git"],["gh","GitHub CLI · клонировать"],["release","GitHub CLI · скачать файлы релиза"]], "git");
  const preview = node("code", "setup-command");
  const note = node("p", "setup-note");
  const actions = node("div", "setup-controls");
  const copy = settingsButton("Копировать", async () => {
    try { await navigator.clipboard.writeText(preview.textContent); note.textContent="Команда скопирована."; }
    catch {note.textContent="Выделите команду и нажмите Ctrl+C.";}
  }, "setup-action");
  const paste = settingsButton("Вставить в терминал", () => {
    if (!session.id || session.disposed || session.exited || activeId!==session.roomId) {note.textContent="Сначала запустите терминал этого чата.";return;}
    session.term.paste(preview.textContent);
    dialog.close();session.term.focus();
  }, "send");
  function update() {
    const cmd=githubTerminalCommand(input.value,mode.value);
    preview.textContent=cmd || "Введите ссылку на репозиторий или владелец/проект";
    copy.disabled=paste.disabled=!cmd;
    note.textContent=(mode.value==="gh" || mode.value==="release" ? "Для gh может потребоваться gh auth login. " : "")+"Вставка без выполнения. Проверьте текущую папку и нажмите Enter в терминале.";
  }
  input.addEventListener("input",update);mode.addEventListener("change",update);
  actions.append(settingsButton("Закрыть", () => dialog.close(), "setup-action"),copy,paste);
  dialog.append(node("h2","","Скачать с GitHub"),settingsField("Репозиторий",input),settingsField("Способ",mode),preview,note,actions);
  dialog.addEventListener("close", () => dialog.remove(), {once:true});
  document.body.append(dialog);update();dialog.showModal();input.focus();
}
function terminalSetupBar(session) {
  const bar=node("div", "terminal-setup");
  bar.append(settingsButton("↓ GitHub",()=>showGithubDownload(session),"setup-action"),settingsButton("Инструменты",()=>openSetupWizard("tools"),"setup-action"));
  return bar;
}
