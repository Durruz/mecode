"use strict";

// Package IDs and the commands that change Windows are restricted in setup.rs.
const setupTools = {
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
// Без этих программ часть функций не работает. Наличие и версии проверяет setup.rs.
const setupEssentials = {
  webview2: ["WebView2", "Окно Mecode, браузер проекта, Claude Duet и Dot", "https://developer.microsoft.com/microsoft-edge/webview2/"],
  git: ["Git и Git Bash", "Изменения файлов, команда агентов, FreeHand", "https://git-scm.com/downloads/win"],
  node: ["Node.js", "Context Mode, Agent Browser и другие плагины для ИИ", "https://nodejs.org/en/download"],
  python: ["Python", "FreeHand и Code Mode", "https://www.python.org/downloads/windows/"],
  uv: ["uv", "Browser Use и плагины на Python", "https://docs.astral.sh/uv/getting-started/installation/"]
};
const setupMissing = found => found.items.filter(item => item.state !== "ready");
const setupMissingId = found => setupMissing(found).map(item => item.key).join(",");
const setupDoneKey = "mecode.setup.completed";
// Чего не хватало, когда человек закрыл проверку: о том же самом второй раз не спрашиваем.
const setupMissingKey = "mecode.setup.missing";
function initializeFirstSetup() {
  if (!window.__TAURI__?.core?.invoke || window.MECODE_OPEN_ROOM) return;
  if (localStorage.getItem(setupDoneKey)) void checkEssentials();
  else if (!document.querySelector("dialog[open]")) openSetupWizard();
}
async function checkEssentials() {
  let found;
  try { found = await settingInvoke("setup_essentials"); }
  catch (e) { console.warn("Проверка программ", e); return; }
  const missing = setupMissingId(found);
  if (!missing) localStorage.removeItem(setupMissingKey);
  else if (localStorage.getItem(setupMissingKey) !== missing && !document.querySelector("dialog[open]")) openSetupWizard("check", {only:true, found});
}
function renderSetupSettings(page) {
  page.append(bbCard("Первоначальная настройка",
    bbRow("Мастер Mecode", "Дизайн, языки, GitHub, программы Windows и MCP для браузера.", settingsButton("Открыть", () => openSetupWizard(), "bb-button")),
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
function openSetupWizard(start = "check", {only = false, found = null} = {}) {
  if (document.getElementById("setup-wizard")) return;
  const dialog = node("dialog", "setup-wizard");
  dialog.id = "setup-wizard";
  dialog.setAttribute("aria-labelledby", "setup-title");
  const head = node("header", "setup-header");
  const title = node("h2"); title.id = "setup-title";
  const steps = node("ol", "setup-steps");
  steps.setAttribute("aria-label", "Этапы настройки");
  const progress = node("span", "setup-progress-label");
  progress.setAttribute("aria-hidden", "true");
  const body = node("div", "setup-body");
  const foot = node("footer", "setup-footer");
  const pages = {
    check: ["Основа", "Всё ли готово к работе?", essentials],
    design: ["Дизайн", "Как будет выглядеть Mecode?", appearance],
    tools: ["Программы", "Инструменты для работы", programs],
    mcp: ["Расширения", "Браузер для агента", extensions],
    review: ["Подтверждение", "Проверьте свой выбор", review]
  };
  const flow = only ? [start] : Object.keys(pages);
  let page = flow.indexOf(start), design = savedDesign(), busy = false, done = false;
  let needs = found, checking = false, needsError = "";
  // Версии новее из WinGet. Он отвечает несколько секунд, поэтому приходят после проверки.
  let updates = {}, searching = false, searched = false, searchError = "", notice = "", round = 0;
  const at = name => flow[page] === name;
  const last = () => page === flow.length - 1;
  let inventory, loading = false, scanError = "", mcpError = "", registered = [], serversReady = false;
  const picked = new Set(), plugins = new Set();
  const toggle = (set, id, checked) => checked ? set.add(id) : set.delete(id);
  const selected = () => (inventory?.tools || []).filter(t => picked.has(t.key));
  const selectedPlugins = () => setupPlugins.filter(p => plugins.has(p.id));
  const tool = key => inventory?.tools.find(t => t.key === key);
  const sub = message => node("p", "setup-note", message);
  const action = (label, run) => settingsButton(label, run, "setup-action");
  function close() {
    if (busy) return;
    localStorage.setItem(setupDoneKey, "1");
    if (needs) {
      if (setupMissing(needs).length) localStorage.setItem(setupMissingKey, setupMissingId(needs));
      else localStorage.removeItem(setupMissingKey);
    }
    dialog.close();
  }
  dialog.addEventListener("cancel", e => { e.preventDefault(); close(); });
  // Повторный Escape Chromium обрабатывает сам, без события cancel. Во время установки фокус вне окна, поэтому слушаем документ.
  const escape = e => {
    if (e.key !== "Escape" || [...document.querySelectorAll("dialog[open]")].at(-1) !== dialog) return;
    e.preventDefault(); e.stopPropagation(); close();
  };
  document.addEventListener("keydown", escape, true);
  dialog.addEventListener("close", () => { document.removeEventListener("keydown", escape, true); dialog.remove(); }, {once:true});
  const skip = action("Пропустить", close);
  head.append(node("span", "setup-brand", "Mecode  /  Настройка"), skip, title, progress, steps);
  const back = action("Назад", () => { if (!busy && page > 0) { page--; render(); } });
  const next = settingsButton("Далее", advance, "send");
  const count = node("span", "setup-count");
  foot.append(back, count, next);
  dialog.append(head,body,foot);
  document.body.append(dialog);
  function summary() {
    if (at("check")) {
      const missing = needs ? setupMissing(needs).length : 0, newer = updatable().length;
      count.textContent = !needs || checking ? "" : `Готово ${needs.items.length - missing} из ${needs.items.length}`;
      // Кнопка «Далее» не меняет смысл под курсором: обновление без недостающих программ запускает отдельная кнопка.
      next.textContent = checking ? "Проверяем…" : missing && needs.winget ? newer ? `Установить и обновить · ${missing + newer}` : `Установить недостающее · ${missing}` : last() ? "Готово" : "Далее →";
      return;
    }
    const n = selected().length + plugins.size;
    count.textContent = at("design") ? `Шаг ${page+1} из ${flow.length}` : n ? `Выбрано: ${n}` : "Без установки";
    next.textContent = !last() ? "Далее →" : n ? "Подтвердить и применить" : "Сохранить дизайн";
  }
  const updatable = () => (needs?.items || []).filter(item => item.state === "ready" && updates[item.key]);
  async function search() {
    const mine = ++round;
    searching = searched = true; searchError = "";
    let found = {}, problem = "";
    try { found = await settingInvoke("setup_updates"); }
    catch (e) { problem = String(e); }
    // Ответ, который начали ждать до установки или новой проверки, уже неверен.
    if (mine !== round) return;
    updates = found; searchError = problem; searching = false;
    if (dialog.open && !busy && at("check")) render();
  }
  function forget() { round++; updates = {}; searching = searched = false; searchError = notice = ""; }
  async function inspect() {
    checking = true; needsError = "";
    try { needs = await settingInvoke("setup_essentials"); }
    catch (e) { needsError = String(e); }
    finally {
      checking = false;
      if (dialog.open && !busy && at("check")) {
        render();
        if (document.activeElement === skip || !dialog.contains(document.activeElement)) next.focus();
      }
    }
  }
  function needRow(key, item) {
    const [name, use, link] = setupEssentials[key];
    const row = node("div", "setup-need");
    row.dataset.need = key;
    row.dataset.state = item?.state || "checking";
    const text = node("span");
    text.append(node("strong", "", name), node("small", "", use));
    if (item?.error) text.append(node("small", "setup-error", item.error));
    const newer = item?.state === "ready" && updates[key];
    if (newer) row.dataset.update = "true";
    const label = {ready:newer ? `${item.version || "Установлено"} → ${newer}` : item?.version || "Установлено", old:`${item?.version}, нужна ${item?.minimum} или новее`, missing:"Не установлено", installing:item?.version ? "Обновляется…" : "Устанавливается…"}[item?.state] || "Проверяем…";
    const side = node("span", "setup-tag", label);
    row.append(node("i", "setup-mark"), text, side);
    if (item && !busy && (item.error || !needs.winget && item.state !== "ready")) row.append(action("Скачать", () => openMecodeUrl(link)));
    return row;
  }
  function essentials() {
    if (!needs && !checking && !needsError) void inspect();
    if (needs?.winget && !checking && !searched) void search();
    const missing = needs && !checking ? setupMissing(needs) : [], newer = checking ? [] : updatable();
    body.append(sub(checking ? "Проверяем программы, которые нужны Mecode…"
      : needsError ? needsError
      : !missing.length ? `Все нужные программы на месте. ${searching ? "Ищем обновления…" : newer.length ? "Для части из них есть новые версии." : searched && !searchError ? "Обновлений нет." : ""}`.trim()
      : needs.winget ? "Без этих программ часть функций не работает. Mecode скачает их из каталога WinGet и поставит сам. Windows может попросить разрешение."
      : "Без этих программ часть функций не работает. Для установки одной кнопкой нужен WinGet: поставьте App Installer или скачайте программы сами."));
    const list = node("div", "setup-list");
    for (const key of Object.keys(setupEssentials)) list.append(needRow(key, checking ? null : needs?.items.find(item => item.key === key)));
    body.append(list);
    if (checking || busy) return;
    const tools = node("div", "setup-controls");
    if (missing.length && !needs.winget) tools.append(action("Скачать App Installer", () => openMecodeUrl("https://aka.ms/getwinget")));
    if (newer.length && !missing.length) tools.append(action(`Обновить · ${newer.length}`, installAll));
    if (missing.length || newer.length || needsError || searchError) tools.append(action("Проверить заново", () => { needs = null; needsError = ""; forget(); render(); }));
    if (missing.length && needs.winget && !last()) tools.append(action("Продолжить без них", () => { page++; render(); }));
    if (tools.children.length) body.append(tools);
    if (notice) body.append(node("p", "setup-note setup-error", notice));
    if (searchError) body.append(sub(`Не удалось узнать о новых версиях. ${searchError}`));
    if ((missing.length || newer.length) && needs.winget) body.append(sub("Начиная установку, вы принимаете лицензии этих программ и условия каталога WinGet."));
  }
  async function installAll() {
    const work = [...setupMissing(needs), ...updatable()];
    // Установщики Node.js и Git закрывают запущенные копии, а на них работают агенты и их плагины.
    if (work.some(item => item.version) && [...rooms.values()].some(room => room.busy?.length)) {
      notice = "Агенты ещё работают, а обновление может закрыть их программы. Дождитесь конца ответа или нажмите «Стоп», затем повторите.";
      render(); return;
    }
    busy = true; forget(); searched = true;
    for (const item of work) {
      const place = needs.items.indexOf(item);
      needs.items[place] = {...item, state:"installing", error:""};
      render();
      try {
        needs.items[place] = await settingInvoke("setup_essential", {key:item.key, upgrade:item.state === "ready"});
      } catch (e) { needs.items[place] = {...item, error:String(e)}; }
    }
    busy = false; searched = false;
    // Список программ на следующих шагах уже другой.
    inventory = null;
    render();
    next.focus();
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
    body.append(sub("Выберите рабочее пространство. После настройки его можно сменить в любой момент."));
    const grid = node("div", "design-options");
    for (const [key,[name,label]] of Object.entries(workDesigns)) {
      const b = settingsButton("", () => {
        design = key;
        for (const item of grid.children) item.setAttribute("aria-pressed", String(item === b));
      }, "design-choice");
      b.dataset.designChoice = key;
      b.setAttribute("aria-pressed", String(key === design));
      b.append(node("span", "design-preview"), node("strong", "", name), node("small", "", label));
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
    if (inventory.error) body.append(sub(inventory.error));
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
    for (const [label,keys] of [["Языки и среды",["python","node","rust","go","java","dotnet"]],["GitHub и терминал",["git","gh","uv","pwsh","terminal","rg","zip"]]]) {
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
    if (!serversReady) {body.append(sub("Проверяем подключённые серверы…"));return;}
    if (mcpError) {body.append(sub(mcpError)); return;}
    const list = node("div", "setup-list");
    for (const p of setupPlugins) {
      const existing = registered.find(t => t.id === p.id || t.name.toLowerCase() === p.name.toLowerCase());
      const ready = tool(p.dep)?.installed || picked.has(p.dep);
      const state = existing ? (existing.disabled ? "Отключено в ACP" : "Подключено") : ready ? "Подключить" : `Нужен ${setupTools[p.dep][0]}`;
      if (!ready || existing) plugins.delete(p.id);
      const item = setupCheckbox(p.name, p.desc, state, !!existing && !existing.disabled || plugins.has(p.id), !!existing || !ready,
        checked => { toggle(plugins, p.id, checked); summary(); });
      list.append(item);
    }
    body.append(list,sub("Если не хватает uv или Node.js, выберите их на шаге «Программы». При первом запуске агент скачает выбранный пакет. Подключайте только доверенные инструменты: они могут открывать сайты и работать с данными браузера."));
  }
  function review() {
    body.append(sub(`Оформление: ${workDesigns[design][0]}`));
    for (const t of selected()) body.append(node("p", "setup-plan", `${t.update ? "Обновить" : "Установить"} · ${setupTools[t.key][0]} — ${t.package}${t.update ? ` → ${t.update}` : ""}`));
    for (const p of selectedPlugins()) body.append(node("p", "setup-plan", `Подключить MCP · ${p.name} — ${p.command} ${p.args.join(" ")}`));
    if (selected().length) body.append(sub("Подтверждая установку, вы соглашаетесь с условиями источника WinGet и лицензиями выбранных пакетов. Windows может запросить права администратора."));
    if (plugins.size) body.append(sub("Выбранные MCP будут доступны совместимым ACP-агентам в новых сессиях. Управление: Настройки → Плагины для ИИ."));
    if (!plugins.size && !selected().length) body.append(sub("Никакие программы и расширения устанавливаться не будут."));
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
    skip.textContent = only ? "Закрыть" : "Пропустить";
    back.hidden = page === 0;
    skip.hidden = busy;
    if (at("mcp") && !serversReady && !mcpError) void loadServers();
    next.disabled = busy || (at("check") && checking) || (at("tools") && loading) || (at("mcp") && !serversReady);
    summary();
  }
  async function advance() {
    if (busy) return;
    if (done) {close();return;}
    if (at("check") && needs?.winget && setupMissing(needs).length) return installAll();
    if (only) {close();return;}
    if (!last()) {page++;render();return;}
    busy = true;
    back.hidden = skip.hidden = true;
    next.disabled = true; next.textContent="Применяем…"; count.textContent="";
    title.textContent="Настраиваем Mecode";
    body.replaceChildren();
    const failed = new Set();
    const run = async (label, fn) => {
      const line=node("p", "setup-plan", `${label} · выполняется…`);body.append(line);line.scrollIntoView({block:"nearest"});
      try { await fn(); line.textContent=`✓ ${label}`; }
      catch(e) {failed.add(label);line.textContent=`${label} · ${String(e)}`;line.classList.add("setup-error");}
    };
    await run(`Дизайн: ${workDesigns[design][0]}`, () => chooseDesign(design));
    for(const t of selected()) await run(setupTools[t.key][0], () => settingInvoke("setup_tool", {key:t.key, upgrade:!!t.update}));
    for(const p of selectedPlugins()) await run(p.name, async () => {
      if (!tool(p.dep)?.installed && failed.has(setupTools[p.dep][0])) throw new Error("Не установлена зависимость");
      const servers = await request("/api/mcp/servers");
      if (servers.some(s=>s.id===p.id || s.name.toLowerCase()===p.name.toLowerCase())) throw new Error("Сервер уже есть, настройки оставлены без изменений");
      await request(`/api/mcp/servers/${p.id}`, "PUT", {name:p.name,command:p.command,args:p.args,env:{}});
    });
    title.textContent = failed.size ? "Не всё удалось применить" : "Можно начинать работу";
    if(selected().length) body.append(sub("Агенты увидят новые программы сразу, а уже открытые терминалы нужно открыть заново. Если инструмент не установился, повторите проверку в настройках."));
    body.append(sub("В терминале нажмите «GitHub», чтобы подготовить команду для скачивания проекта."));
    busy=false;done=true;next.disabled=false;next.textContent="Готово";next.focus();
  }
  render(); dialog.showModal();next.focus();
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
