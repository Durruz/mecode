"use strict";
// Верхний правый угол в один ряд: «Проект» со всеми действиями, до двух закреплённых рядом, колокольчик и «⋯» чата.
// Адреса сайта и GitHub ищет приложение (project_links.rs), а сайт, которого оно не нашло, человек называет один раз.

function projectSiteAddress(input) {
  const url = browserAddress(/^[\w-]+(\.[\w-]+)+(?:[/?#:]|$)/.test(String(input).trim()) && !/^127\./.test(String(input).trim()) ? "https://" + String(input).trim() : input);
  return url.href;
}

const projectMenu = (() => {
  const trigger = $("open-project-menu"), menu = $("project-menu");
  const icons = {files: "M3 7V5a1 1 0 011-1h5l3 3h8a1 1 0 011 1v10a2 2 0 01-2 2H5a2 2 0 01-2-2V7ZM3 10h18",
    changes: "M6 3v12M6 15a3 3 0 100 6 3 3 0 000-6ZM18 3a3 3 0 100 6 3 3 0 000-6ZM18 9q0 7-9 9",
    commit: "M12 8.500a3.500 3.500 0 100 7 3.500 3.500 0 000-7ZM12 2.500v6M12 15.500v6",
    plan: "M9 5H5q-1 0-1 1v14q0 1 1 1h14q1 0 1-1V6q0-1-1-1h-4M9 3h6v4H9zM8 13l3 3 5-5",
    site: "M12 3a9 9 0 100 18 9 9 0 000-18ZM3 12h18M12 3q5 5 0 18M12 3q-5 5 0 18",
    github: "M9 19c-4 1.300-4-2-6-2.500M15 21v-3.500c0-1 .1-1.400-.5-2 2.800-.3 5.500-1.400 5.500-6a4.600 4.600 0 00-1.300-3.200 4.200 4.200 0 00-.1-3.200s-1.100-.3-3.500 1.300a12 12 0 00-6.200 0C6.500 2.800 5.400 3.100 5.400 3.100a4.200 4.200 0 00-.1 3.200A4.600 4.600 0 004 9.500c0 4.600 2.700 5.700 5.500 6-.6.6-.6 1.200-.5 2V21",
    edit: "M4 20h4L19 9l-4-4L4 16zM13 7l4 4", pin: "M9 3h6l-1 6 4 4v2H6v-2l4-4z M12 15v6", check: "m5 12.300 4.700 4.700L19 7.300",
    folder: "M14 5h5v5M19 5l-8 8M10 5H6a2 2 0 00-2 2v11a2 2 0 002 2h11a2 2 0 002-2v-4",
    tasks: "M4 6l1.500 1.500L8 5M4 12l1.500 1.500L8 11M4 18l1.500 1.500L8 17M11.500 6.500H20M11.500 12.500H20M11.500 18.500H20",
    browser: "M4 4h16q1 0 1 1v14q0 1-1 1H4q-1 0-1-1V5q0-1 1-1M3 9h18M6 6.500h.3M9 6.500h.3", terminal: "M4 5h16q1 0 1 1v12q0 1-1 1H4q-1 0-1-1V6q0-1 1-1M7 10l3 2.500L7 15M12.500 15.500H17",
    split: "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2M12 4v16", desk: "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2M3 9h18M9 9v11", panel: "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2M15 4v16",
    minimal: "M4 9V5q0-1 1-1h4m6 0h4q1 0 1 1v4m0 6v4q0 1-1 1h-4m-6 0H5q-1 0-1-1v-4M9 12h6", design: "M12 3a9 9 0 100 18c1.500 0 2-1 2-2 0-1.500-1-1.500-1-2.500S14 15 15 15h2a4 4 0 004-4c0-4.500-4-8-9-8ZM7.500 11.500h.1M10 7.500h.1M15 7.500h.1",
    monitor: "M3 12h4l3-8 4 16 3-8h4", services: "M5 4h14q1 0 1 1v5q0 1-1 1H5q-1 0-1-1V5q0-1 1-1M5 13h14q1 0 1 1v5q0 1-1 1H5q-1 0-1-1v-5q0-1 1-1M8 7.500h.1M8 16.500h.1", cloud: "M7 18a4 4 0 01-.500-8A6 6 0 0118 9.500a4.300 4.300 0 01-.500 8.500Z"};
  const cache = new Map(); // папка -> найденные адреса; меню открывают часто, а репозиторий меняется редко
  const siteKey = workspace => "mecode.site." + workspaceKey(workspace);
  const savedSite = workspace => localStorage.getItem(siteKey(workspace)) || "";
  const folder = () => rooms.get(toolRoom())?.workspace || newChatWorkspace || defaultWorkspace || "";
  let revision = 0;

  function glyph(name) {
    const svg = inspectorGlyph("project");
    svg.firstElementChild.setAttribute("d", icons[name]);
    return svg;
  }
  async function links(workspace, fresh = false) {
    const known = cache.get(workspace);
    if (known && !fresh && Date.now() - known.at < 60000) return known.links;
    const found = await settingInvoke("project_links", {workspace});
    cache.set(workspace, {at: Date.now(), links: found});
    return found;
  }
  function close() { if (menu.matches(":popover-open")) menu.hidePopover(); }
  // Запущенный из Mecode сервер важнее сохранённого адреса: человек смотрит на то, что сейчас делает.
  async function running(roomId) {
    const status = roomId && await settingInvoke("preview_status", {roomId}).catch(() => null);
    return status?.running && status.url || "";
  }
  async function siteAddress(workspace) {
    return await running(toolRoom()) || savedSite(workspace) || (await links(workspace).catch(() => null))?.site || "";
  }
  function visit(address) {
    const url = browserAddress(address);
    if (browserLocal(url) && toolRoom()) showPreviewSite(url.href);
    else void openMecodeUrl(url.href);
  }
  async function openSite() {
    const workspace = folder(), address = await siteAddress(workspace);
    if (address) visit(address);
    else await changeSite();
  }
  async function changeSite() {
    const workspace = folder(), address = await askSite(workspace, await siteAddress(workspace));
    if (address) visit(address);
  }
  function askSite(workspace, current) {
    return new Promise(resolve => {
      const dialog = node("dialog", "chat-confirm project-site"), form = node("form"), input = node("input", "bb-input"), error = node("p", "inline-error");
      dialog.setAttribute("aria-label", tr("Адрес сайта"));
      input.value = current;
      input.placeholder = tr("example.com или localhost:3000");
      input.setAttribute("aria-label", tr("Адрес сайта"));
      input.autocomplete = "off";
      input.spellcheck = false;
      error.hidden = true;
      error.setAttribute("role", "alert");
      const actions = node("div", "chat-confirm-actions"), cancel = node("button", "chat-tool", tr("Отмена")), accept = node("button", "send", tr("Открыть сайт"));
      cancel.type = "button";
      cancel.addEventListener("click", () => dialog.close());
      actions.append(cancel, accept);
      form.append(node("strong", "", tr`Какой сайт у проекта «${workspaceName(workspace)}»?`),
        node("p", "", tr("Mecode запомнит адрес для этой папки. Локальный сайт откроется рядом с чатом, остальные — в браузере.")), input, error, actions);
      let address = "";
      form.addEventListener("submit", event => {
        event.preventDefault();
        try { address = projectSiteAddress(input.value); }
        catch (reason) { error.textContent = errorText(reason); error.hidden = false; input.focus(); return; }
        localStorage.setItem(siteKey(workspace), address);
        dialog.close();
      });
      dialog.addEventListener("close", () => { dialog.remove(); resolve(address); }, {once: true});
      dialog.append(form);
      document.body.append(dialog);
      dialog.showModal();
      input.select();
    });
  }
  async function openGithub() {
    const found = await links(folder()).catch(() => null), repository = found?.repositories?.[0];
    if (repository) openMecodeUrl(repository.url);
    else showError("inline-error", tr("В папке нет репозитория GitHub"));
  }

  // ---- Что есть в меню. Прежние кнопки остались в разметке и знают своё состояние, меню нажимает их.
  const press = id => () => $(id).click(), pressed = id => $(id).getAttribute("aria-expanded") === "true";
  const hasRoom = () => rooms.has(toolRoom()), needsRoom = () => hasRoom() ? "" : tr("Сначала откройте чат");
  const actions = {
    folder: {name: tr("Папка"), run: () => launchWorkspace(preferredWorkspaceApp), detail: () => workspaceApps[preferredWorkspaceApp][0], why: needsRoom, skip: () => window.MECODE_PHONE},
    site: {name: tr("Сайт"), run: () => openSite()},
    github: {name: "GitHub", run: () => openGithub()},
    files: {name: tr("Файлы"), key: "viewProject", run: () => window.mecodeViews.show("project"), why: needsRoom},
    changes: {name: tr("Изменения"), key: "viewReview", run: () => window.mecodeViews.show("review"), why: needsRoom},
    commit: {name: tr("Git и коммит"), run: press("open-changes"), why: needsRoom},
    tasks: {name: tr("Задачи проекта"), run: press("open-tasks")},
    browser: {name: tr("Браузер проекта"), run: press("open-preview")},
    terminal: {name: tr("Терминал"), key: "openTerminal", run: () => openTerminalPanel(), why: needsRoom, skip: () => window.MECODE_PHONE},
    split: {name: tr("Второй чат"), run: press("split-toggle"), on: () => Boolean(splitChat.id), why: () => activeId ? "" : tr("Сначала откройте чат")},
    desk: {name: tr("Рабочее пространство"), key: "workbench", run: () => window.mecodeDesk?.open()},
    panel: {name: tr("Панель справа"), key: "inspector", run: press("inspector-toggle"), on: () => pressed("inspector-toggle")},
    minimal: {name: tr("Минимализм"), run: () => window.mecodeViews.toggleMinimal(), on: () => window.mecodeViews.isMinimal()},
    design: {name: tr("Оформление"), run: () => openSettings("appearance")},
    monitor: {name: tr("Ресурсы и расходы"), run: press("open-monitor")},
    services: {name: tr("Локальные сервисы"), run: press("open-services")},
    cloud: {name: tr("Облачные агенты"), run: press("open-cloud"), skip: () => $("open-cloud").hidden}
  };
  const groups = [[tr("Открыть"), ["folder", "site", "github"]], [tr("Посмотреть¦раздел меню"), ["files", "changes", "commit", "tasks", "browser", "terminal"]],
    [tr("Вид"), ["split", "desk", "panel", "minimal", "design"]], [tr("Инструменты"), ["monitor", "services", "cloud"]]];
  const shortcut = action => action.key && settingsPreferences.shortcuts ? bbShortcutOf(action.key) : "";

  // ---- До двух любимых пунктов стоят рядом с кнопкой
  const MAX_PINS = 2, pinKey = "mecode.menu.pins", pinBox = $("project-pins");
  let pins = [];
  try { pins = JSON.parse(localStorage.getItem(pinKey)).filter(id => Object.hasOwn(actions, id)).slice(0, MAX_PINS); } catch { /* пока ничего не закрепляли */ }
  function paintPins() {
    pinBox.replaceChildren(...pins.filter(id => !actions[id].skip?.()).map(id => {
      const action = actions[id], button = settingsButton("", () => void action.run(), "icon-button");
      button.dataset.pin = id;
      button.title = [action.name, shortcut(action)].filter(Boolean).join(" · ");
      button.setAttribute("aria-label", action.name);
      button.append(glyph(id));
      return button;
    }));
  }
  function togglePin(id) {
    // Мест два: новый пункт занимает место того, что закрепили раньше.
    pins = pins.includes(id) ? pins.filter(item => item !== id) : [...pins, id].slice(-MAX_PINS);
    localStorage.setItem(pinKey, JSON.stringify(pins));
    paintPins();
    for (const button of menu.querySelectorAll(".pm-pin")) markPin(button);
  }
  function markPin(button) {
    const on = pins.includes(button.dataset.pin), name = actions[button.dataset.pin].name;
    button.setAttribute("aria-pressed", String(on));
    button.title = on ? tr("Убрать из верхнего ряда") : tr("Закрепить рядом с «Проектом»");
    button.setAttribute("aria-label", `${button.title}: ${name}`);
  }

  function item(id, {detail, why, run, name} = {}) {
    const action = actions[id], reason = why ?? action.why?.() ?? "", on = action.on?.();
    const box = node("div", "pm-item"), main = settingsButton("", () => { if (reason) return; close(); void (run || action.run)(); }, "pm-row"), text = node("span", "pm-text");
    box.dataset.item = id;
    box.dataset.name = [name || action.name, detail].join(" ").toLocaleLowerCase();
    text.append(node("strong", "", name || action.name));
    // Недоступное объясняем: погашенная строка сама ничего не говорит.
    const note = reason || detail || action.detail?.() || "";
    if (note) text.append(node("small", "", note));
    main.append(glyph(id), text);
    if (reason) main.setAttribute("aria-disabled", "true");
    if (on !== undefined) {
      main.setAttribute("aria-pressed", String(on));
      if (on) main.append(glyph("check"));
    }
    const keys = shortcut(action);
    if (keys && !on) main.append(node("kbd", "", keys));
    const pin = settingsButton("", () => togglePin(id), "pm-pin");
    pin.dataset.pin = id;
    pin.append(glyph("pin"));
    markPin(pin);
    box.append(main, pin);
    return box;
  }
  function folderItem() {
    const box = item("folder"), apps = node("span", "pm-apps");
    for (const [app, [name, symbol]] of Object.entries(workspaceApps)) {
      if (app === preferredWorkspaceApp || !hasRoom()) continue;
      const button = settingsButton("", () => { close(); void launchWorkspace(app); }, "pm-app"), image = node("span", "workspace-app-icon " + symbol);
      image.setAttribute("aria-hidden", "true");
      button.append(image);
      button.title = tr`Открыть папку · ${name}`;
      button.setAttribute("aria-label", button.title);
      apps.append(button);
    }
    box.querySelector(".pm-pin").before(apps);
    return box;
  }
  function siteItem(address, searching) {
    const short = address.replace(/^https?:\/\//, "").replace(/\/$/, "");
    const box = item("site", {detail: short || (searching ? tr("Ищу адрес…") : tr("Указать адрес"))});
    if (address) {
      const edit = settingsButton("", () => { close(); void changeSite(); }, "pm-pin pm-edit");
      edit.title = tr("Сменить адрес сайта");
      edit.setAttribute("aria-label", edit.title);
      edit.append(glyph("edit"));
      box.querySelector(".pm-pin").before(edit);
    }
    return box;
  }
  function githubItems(repositories, searching) {
    if (!repositories.length) return [item("github", {why: searching ? tr("Ищу репозиторий…") : tr("В папке нет репозитория GitHub")})];
    return repositories.slice(0, 4).map(repository => item("github", {detail: repository.name, run: () => openMecodeUrl(repository.url)}));
  }
  const search = node("input", "pm-search"), list = node("div", "pm-groups"), head = node("div", "pm-head"), nothing = node("p", "pm-nothing", tr("Такого действия нет."));
  search.type = "search";
  search.placeholder = tr("Найти действие");
  search.setAttribute("aria-label", search.placeholder);
  search.addEventListener("input", filter);
  menu.append(head, search, list, nothing);
  function filter() {
    const query = search.value.trim().toLocaleLowerCase();
    for (const group of list.children) {
      const items = [...group.querySelectorAll(".pm-item")];
      for (const box of items) box.hidden = !box.dataset.name.includes(query);
      group.hidden = items.every(box => box.hidden);
    }
    nothing.hidden = [...list.children].some(group => !group.hidden);
  }
  function paint(workspace, found, address, searching) {
    head.replaceChildren(node("strong", "", workspace ? workspaceName(workspace) : tr("Без папки")), node("small", "", workspace.replace(/^\\\\\?\\/, "")));
    const active = menu.contains(document.activeElement) && document.activeElement !== search ? document.activeElement : null;
    const focused = active && [active.closest(".pm-item")?.dataset.item, active.className];
    list.replaceChildren(...groups.map(([title, ids]) => {
      const group = node("section", "pm-group");
      group.setAttribute("aria-label", title);
      group.append(node("h3", "", title), ...ids.filter(id => !actions[id].skip?.()).flatMap(id => id === "folder" ? folderItem() : id === "site" ? siteItem(address, searching)
        : id === "github" ? githubItems(found?.repositories || [], searching) : item(id)));
      return group;
    }));
    filter();
    if (focused) list.querySelector(`[data-item="${focused[0]}"] .${focused[1].split(" ")[0]}`)?.focus();
  }
  async function refresh() {
    const own = ++revision, workspace = folder(), known = cache.get(workspace)?.links;
    paint(workspace, known, savedSite(workspace) || known?.site || "", !known);
    const [found, live] = await Promise.all([links(workspace).catch(() => null), running(toolRoom())]);
    if (own === revision && menu.matches(":popover-open")) paint(workspace, found, live || savedSite(workspace) || found?.site || "", false);
  }
  menu.addEventListener("beforetoggle", event => {
    if (event.newState !== "open") return;
    search.value = "";
    void refresh();
  });
  menu.addEventListener("toggle", event => {
    trigger.setAttribute("aria-expanded", String(event.newState === "open"));
    // На телефоне поле ввода вызвало бы клавиатуру поверх меню.
    if (event.newState === "open" && !window.MECODE_PHONE) search.focus({preventScroll: true});
  });
  menu.addEventListener("keydown", event => {
    const items = [...menu.querySelectorAll(".pm-item:not([hidden]) .pm-row")], at = items.indexOf(document.activeElement);
    if (event.key === "Enter" && document.activeElement === search) {
      event.preventDefault();
      items.find(button => !button.hasAttribute("aria-disabled"))?.click();
      return;
    }
    const next = {ArrowDown: at + 1, ArrowUp: at - 1, ...(document.activeElement === search ? {} : {Home: 0, End: items.length - 1})}[event.key];
    if (next === undefined || !items.length) return;
    event.preventDefault();
    if (next < 0 && at === 0) search.focus();
    else items[(next + items.length) % items.length].focus();
  });
  document.addEventListener("DOMContentLoaded", paintPins);
  return {site: openSite, folder};
})();
