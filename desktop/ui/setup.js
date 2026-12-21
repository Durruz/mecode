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
const setupDoneKey = "mecode.setup.completed";
function initializeFirstSetup() {
  if (!window.__TAURI__?.core?.invoke || window.MECODE_OPEN_ROOM || localStorage.getItem(setupDoneKey)) return;
  if (!document.querySelector("dialog[open]")) openSetupWizard();
}
function renderSetupSettings(page) {
  page.append(bbCard("Первоначальная настройка",
    bbRow("Мастер Mecode", "Дизайн, языки, GitHub, программы Windows и MCP для браузера.", settingsButton("Открыть", () => openSetupWizard(), "bb-button")),
    bbRow("Установленные программы", "Узнать версии и выбрать обновления через WinGet.", settingsButton("Проверить", () => openSetupWizard(1), "bb-button"))));
}
function isNewerRelease(latest, current) {
  const a = latest.split(".").map(Number), b = current.split(".").map(Number);
  return a.some((v, i) => v > b[i] && a.slice(0, i).every((n, k) => n === b[k]));
}
function releaseButtons(version) {
  const box = node("div", "setup-release");
  const status = node("p", "");
  const check = settingsButton("Проверить Mecode", async () => {
    check.disabled = true;
    status.textContent = "Проверяем GitHub…";
    try {
      const latest = await settingInvoke("setup_release");
      status.textContent = isNewerRelease(latest, version) ? `Доступна ${latest} · скачайте установщик со страницы релизов.` : `На GitHub нет версии новее ${version}.`;
    } catch (e) { status.textContent = String(e); }
    finally { check.disabled = false; }
  }, "bb-button");
  box.append(check, settingsButton("Обновления инструментов", () => openSetupWizard(1), "bb-button"), status);
  return box;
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
function openSetupWizard(start = 0) {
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
  const names = ["Дизайн", "Программы", "Расширения", "Подтверждение"];
  const titles = ["Как будет выглядеть Mecode?", "Инструменты для работы", "Браузер для агента", "Проверьте свой выбор"];
  let page = start, design = savedDesign(), busy = false, done = false;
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
    dialog.close();
  }
  dialog.addEventListener("cancel", e => { e.preventDefault(); close(); });
  dialog.addEventListener("close", () => dialog.remove(), {once:true});
  const skip = action("Пропустить", close);
  head.append(node("span", "setup-brand", "Mecode  /  Настройка"), skip, title, progress, steps);
  const back = action("Назад", () => { if (!busy && page > 0) { page--; render(); } });
  const next = settingsButton("Далее", advance, "send");
  const count = node("span", "setup-count");
  foot.append(back, count, next);
  dialog.append(head,body,foot);
  document.body.append(dialog);
  function summary() {
    const n = selected().length + plugins.size;
    count.textContent = page === 0 ? "Шаг 1 из 4" : n ? `Выбрано: ${n}` : "Без установки";
    next.textContent = page < 3 ? "Далее →" : n ? "Подтвердить и применить" : "Сохранить дизайн";
  }
  async function scan() {
    if (loading) return;
    loading = true; scanError = "";
    try {
      inventory = await settingInvoke("setup_inventory");
      for (const key of picked) if (!inventory.winget || !tool(key) || (tool(key).installed && !tool(key).update)) picked.delete(key);
    } catch (e) { scanError = String(e); }
    finally { loading = false; if (dialog.open && !busy && page === 1) render(); }
  }
  async function loadServers() {
    try { registered = await request("/api/mcp/servers"); }
    catch(e) { mcpError = String(e); }
    serversReady = true;
    if (dialog.open && page === 2 && !busy) render();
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
    if (selected().length) body.append(sub("Подтверждая установку, вы соглашаетесь с условиями источника WinGet и лицензиями выбранных пакетов. Windows может запросить права администратора. После установки перезапустите Mecode для обновления PATH."));
    if (plugins.size) body.append(sub("Выбранные MCP будут доступны совместимым ACP-агентам в новых сессиях. Управление: Настройки → ACP-агент."));
    if (!plugins.size && !selected().length) body.append(sub("Никакие программы и расширения устанавливаться не будут."));
  }
  function render() {
    dialog.dataset.step = String(page);
    title.textContent = titles[page];
    progress.textContent = `Шаг ${page+1} из ${names.length} · ${names[page]}`;
    steps.replaceChildren(...names.map((label,i) => {
      const item = node("li", i < page ? "complete" : "");
      if (i === page) item.setAttribute("aria-current", "step");
      item.append(node("span", "", `${i+1}. ${label}`));
      return item;
    }));
    body.replaceChildren(); body.scrollTop = 0;
    [appearance,programs,extensions,review][page]();
    back.hidden = page === 0;
    next.disabled = (page===1 && loading) || (page===2 && !serversReady);
    summary();
  }
  async function advance() {
    if (busy) return;
    if (done) {close();return;}
    if (page<3) {
      page++;
      if (page===2 && !serversReady) void loadServers();
      render();return;
    }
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
    if(selected().length) body.append(sub("После установки перезапустите Mecode. Если инструмент не установился, повторите проверку в настройках."));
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
  bar.append(settingsButton("↓ GitHub",()=>showGithubDownload(session),"setup-action"),settingsButton("Инструменты",()=>openSetupWizard(1),"setup-action"));
  return bar;
}
