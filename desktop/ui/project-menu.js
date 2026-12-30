"use strict";
// Меню «Проект»: файлы, изменения, план, сайт и GitHub папки открытого чата. Адреса ищет приложение (project_links.rs),
// а сайт, которого оно не нашло, человек называет один раз.

function projectSiteAddress(input) {
  const url = browserAddress(/^[\w-]+(\.[\w-]+)+(?:[/?#:]|$)/.test(String(input).trim()) && !/^127\./.test(String(input).trim()) ? "https://" + String(input).trim() : input);
  return url.href;
}

const projectMenu = (() => {
  const trigger = $("open-project-menu"), menu = $("project-menu");
  const icons = {files: "M3 7V5a1 1 0 011-1h5l3 3h8a1 1 0 011 1v10a2 2 0 01-2 2H5a2 2 0 01-2-2V7ZM3 10h18",
    changes: "M6 3v12M6 15a3 3 0 100 6 3 3 0 000-6ZM18 3a3 3 0 100 6 3 3 0 000-6ZM18 9q0 7-9 9",
    plan: "M9 5H5q-1 0-1 1v14q0 1 1 1h14q1 0 1-1V6q0-1-1-1h-4M9 3h6v4H9zM8 13l3 3 5-5",
    site: "M12 3a9 9 0 100 18 9 9 0 000-18ZM3 12h18M12 3q5 5 0 18M12 3q-5 5 0 18",
    github: "M9 19c-4 1.300-4-2-6-2.500M15 21v-3.500c0-1 .1-1.400-.5-2 2.800-.3 5.500-1.400 5.500-6a4.600 4.600 0 00-1.300-3.200 4.200 4.200 0 00-.1-3.200s-1.100-.3-3.500 1.300a12 12 0 00-6.200 0C6.500 2.800 5.400 3.100 5.400 3.100a4.200 4.200 0 00-.1 3.200A4.600 4.600 0 004 9.500c0 4.600 2.700 5.700 5.500 6-.6.6-.6 1.200-.5 2V21",
    edit: "M4 20h4L19 9l-4-4L4 16zM13 7l4 4"};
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
  function row(name, label, detail, action, disabled = false) {
    const button = settingsButton("", () => { close(); void action(); }, "pm-row"), text = node("span", "pm-text");
    text.append(node("strong", "", label), node("small", "", detail));
    button.append(glyph(name), text);
    button.dataset.item = name;
    button.disabled = disabled;
    return button;
  }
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
  function siteRow(address, searching) {
    const line = node("div", "pm-site"), short = address.replace(/^https?:\/\//, "").replace(/\/$/, "");
    line.append(row("site", tr("Сайт"), short || (searching ? tr("Ищу адрес…") : tr("Указать адрес")), openSite));
    if (address) {
      const edit = settingsButton("", () => { close(); void changeSite(); }, "pm-edit");
      edit.title = tr("Сменить адрес сайта");
      edit.setAttribute("aria-label", edit.title);
      edit.append(glyph("edit"));
      line.append(edit);
    }
    return line;
  }
  function paint(workspace, found, address, searching) {
    const room = rooms.get(toolRoom()), title = node("div", "pm-head");
    title.append(node("strong", "", workspaceName(workspace)), node("small", "", workspace.replace(/^\\\\\?\\/, "")));
    const repositories = found?.repositories || [];
    const apps = node("div", "pm-apps");
    apps.append(node("span", "", tr("Открыть папку")));
    for (const [app, [name, symbol]] of Object.entries(workspaceApps)) {
      const button = settingsButton("", () => { close(); void launchWorkspace(app); }, "pm-app"), image = node("span", "workspace-app-icon " + symbol);
      image.setAttribute("aria-hidden", "true");
      button.append(image);
      button.title = name;
      button.setAttribute("aria-label", tr`Открыть папку · ${name}`);
      button.disabled = !room;
      apps.append(button);
    }
    const focused = menu.contains(document.activeElement) ? document.activeElement.dataset.item : "";
    menu.replaceChildren(title,
      row("files", tr("Файлы"), tr("Просмотр рядом с чатом"), () => window.mecodeViews.show("project"), !room),
      row("changes", tr("Изменения"), tr("Что изменилось в Git"), () => window.mecodeViews.show("review"), !room),
      row("plan", tr("План и проверка"), tr("Задача, правки и проверки перед коммитом"), () => $("open-run-review").click(), !room),
      siteRow(address, searching),
      ...(repositories.length ? repositories.slice(0, 4).map(repository => row("github", "GitHub", repository.name, () => openMecodeUrl(repository.url)))
        : [row("github", "GitHub", searching ? tr("Ищу репозиторий…") : tr("В папке нет репозитория GitHub"), () => {}, true)]),
      apps);
    if (focused) menu.querySelector(`[data-item="${focused}"]`)?.focus();
  }
  async function refresh() {
    const own = ++revision, workspace = folder(), known = cache.get(workspace)?.links;
    paint(workspace, known, savedSite(workspace) || known?.site || "", !known);
    const [found, live] = await Promise.all([links(workspace).catch(() => null), running(toolRoom())]);
    if (own === revision && menu.matches(":popover-open")) paint(workspace, found, live || savedSite(workspace) || found?.site || "", false);
  }
  menu.addEventListener("beforetoggle", event => { if (event.newState === "open") void refresh(); });
  menu.addEventListener("toggle", event => {
    trigger.setAttribute("aria-expanded", String(event.newState === "open"));
    if (event.newState === "open" && trigger.matches(":focus-visible")) menu.querySelector("button:enabled")?.focus();
  });
  menu.addEventListener("keydown", event => {
    const items = [...menu.querySelectorAll("button:enabled")], at = items.indexOf(document.activeElement);
    const next = {ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: items.length - 1}[event.key];
    if (next === undefined) return;
    event.preventDefault();
    items[(next + items.length) % items.length].focus();
  });
  return {site: openSite, folder};
})();
