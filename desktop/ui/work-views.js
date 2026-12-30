"use strict";

// The chat stays mounted, including its draft, stream, split panes and scroll state.
window.mecodeViews = (() => {
  const shell = document.querySelector(".shell");
  const bar = document.querySelector(".topbar");
  const picker = $("work-view-picker"), options = $("work-view-options"), toggle = $("work-view-toggle");
  const area = $("work-view"), tools = $("work-view-tools"), content = $("work-view-content");
  const views = [["chat", tr("Диалог"), "note"], ["project", tr("Файлы"), "project"], ["review", tr("Ревью"), "check"], ["canvas", tr("Доска¦холст"), "canvas"]];
  const buttons = new Map();
  const minimalKey = "mecode.minimal";
  let minimal = localStorage.getItem(minimalKey) === "true";
  let current = "chat", roomId, workspace, expanded = false;
  const paths = {
    project: "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2M11 4v16",
    minimal: "M4 9V5q0-1 1-1h4m6 0h4q1 0 1 1v4m0 6v4q0 1-1 1h-4m-6 0H5q-1 0-1-1v-4M9 12h6",
    browser: "M4 4h16q1 0 1 1v14q0 1-1 1H4q-1 0-1-1V5q0-1 1-1M3 9h18M6 6.5h.3M9 6.5h.3",
    eye: "M2 12Q12 -3 22 12Q12 27 2 12ZM15 12a3 3 0 1 1-6 0a3 3 0 1 1 6 0",
    expand: "M4 9V4h5m6 0h5v5m0 6v5h-5M9 20H4v-5",
    shrink: "M4 9h5V4m6 0v5h5m0 6h-5v5m-6 0v-5H4",
    down: "m6 9 6 6 6-6",
    canvas: "M4 4h6v7H4zM14 13h6v7h-6zM14 4h6v5h-6zM4 15h6v5H4zM10 7.500h4M17 9v4"
  };
  function glyph(name) {
    const svg = inspectorGlyph(name);
    if (paths[name]) svg.firstElementChild.setAttribute("d", paths[name]);
    return svg;
  }
  function button(icon, label, action, showLabel = false) {
    const b = settingsButton("", action, "view-action");
    b.setAttribute("aria-label", label);
    b.title = label;
    b.append(glyph(icon));
    if (showLabel) b.append(node("span", "", label));
    return b;
  }
  function dismissMenu() {
    if (options.matches(":popover-open")) options.hidePopover();
  }
  function closeDrawers() {
    for (const id of ["sidebar", "inspector"]) {
      const drawer = $(id);
      if (drawer.classList.contains("is-open")) setPanelVisibility(drawer, false);
    }
  }
  for (const [id, label, icon] of views) {
    const b = button(icon, label, () => show(id), true);
    b.dataset.view = id;
    buttons.set(id, b);
    options.append(b);
  }
  const minimalButton = button("minimal", tr("Минимализм"), () => {
    dismissMenu();
    minimal = !minimal;
    localStorage.setItem(minimalKey, String(minimal));
    closeDrawers();
    layout();
  }, true);
  minimalButton.id = "minimal-toggle";
  options.append(minimalButton);
  options.addEventListener("toggle", () => {
    if (options.matches(":popover-open")) buttons.get(current).focus();
  });
  options.addEventListener("keydown", event => {
    const items = [...options.children];
    const index = items.indexOf(event.target);
    const next = { ArrowRight: index + 1, ArrowDown: index + 1, ArrowLeft: index - 1,
      ArrowUp: index - 1, Home: 0, End: items.length - 1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    items[(next + items.length) % items.length].focus();
  });

  function fit() {
    const width = bar.clientWidth;
    const paper = document.documentElement.dataset.design === "paper";
    const folded = width < 1100 || paper;
    picker.toggleAttribute("data-small", width < (paper ? 660 : 530));
    picker.toggleAttribute("data-centered", !folded && width >= 1370);
    if (folded === options.hasAttribute("popover")) return;
    const restoreFocus = picker.contains(document.activeElement);
    dismissMenu();
    picker.toggleAttribute("data-folded", folded);
    if (folded) options.setAttribute("popover", "auto");
    else options.removeAttribute("popover");
    if (restoreFocus) (folded ? toggle : buttons.get(current)).focus();
  }
  new ResizeObserver(fit).observe(bar);
  new MutationObserver(fit).observe(document.documentElement, { attributes: true, attributeFilter: ["data-design"] });

  const maximize = button("expand", tr("Развернуть"), () => { expanded = !expanded; layout(); });
  const close = button("close", tr("Вернуться к диалогу"), () => revealChat(true));
  function fitWorkspace() {
    const narrow = shell.clientWidth < 900;
    shell.toggleAttribute("data-work-narrow", narrow);
    maximize.hidden = narrow || !rooms.has(activeId);
  }
  new ResizeObserver(fitWorkspace).observe(shell);
  function inspector(section, trigger) {
    setPanelVisibility($("inspector"), true, trigger);
    selectPanel(section);
  }
  const tabs = [
    ["project", "eye", tr("Просмотр")], ["review", "changes", tr("Изменения")],
    ["preview", "browser", tr("Сайт")], ["review-run", "plan", tr("Проверка")], ["terminal", "terminal", tr("Терминал")]
  ];
  for (const [id, icon, label] of tabs) {
    const b = button(icon, label, () => {
      if (buttons.has(id)) show(id);
      else if (id === "preview") void projectMenu.site();
      else inspector(id === "review-run" ? "review" : id, b);
    }, true);
    b.dataset.tool = id;
    tools.append(b);
  }
  tools.append(maximize, close);
  function layout() {
    const follow = feedScroll.clientHeight > 0 && nearBottom();
    const open = !["chat", "canvas"].includes(current);
    if (open) shell.dataset.workView = current;
    else delete shell.dataset.workView;
    shell.toggleAttribute("data-minimal", minimal);
    shell.toggleAttribute("data-expanded", expanded || (open && !rooms.has(activeId)));
    document.documentElement.toggleAttribute("data-minimal", minimal);
    area.hidden = !open;
    minimalButton.setAttribute("aria-pressed", String(minimal));
    for (const [id, b] of buttons) b.setAttribute("aria-pressed", String(current === id));
    const selected = views.find(([id]) => id === current);
    toggle.replaceChildren(glyph(selected[2]), node("span", "", selected[1]), glyph("down"));
    toggle.setAttribute("aria-label", tr("Вид рабочей области · ") + selected[1]);
    toggle.setAttribute("data-active", String(current !== "chat" || minimal));
    for (const b of tools.querySelectorAll("[data-tool]")) {
      if (buttons.has(b.dataset.tool)) b.setAttribute("aria-pressed", String(b.dataset.tool === current));
      else b.disabled = !rooms.has(activeId);
    }
    maximize.replaceChildren(glyph(expanded ? "shrink" : "expand"));
    maximize.title = expanded ? tr("Показать чат рядом") : tr("Развернуть");
    maximize.setAttribute("aria-label", maximize.title);
    maximize.setAttribute("aria-pressed", String(expanded));
    fitWorkspace();
    syncEffectiveDrawerLayouts();
    if (follow) feedScroll.scrollTop = feedScroll.scrollHeight;
  }
  function revealChat(force = false) {
    if (force || !$("chat-panes").getClientRects().length) show("chat");
    draft.focus();
  }
  function noRoom() {
    const empty = node("div", "work-empty");
    const choose = settingsButton(tr("Выбрать папку"), async () => {
      try {
        const path = await window.__TAURI__.dialog.open({ directory: true, multiple: false });
        if (!path || !empty.isConnected) return;
        const id = await createQuickChat(path, null, { fromComposer: true });
        if (!id && empty.isConnected) message.textContent = $("inline-error").textContent || tr("Не удалось создать чат. Проверьте подключение и повторите попытку.");
        if (id && empty.isConnected && activeId !== id) selectRoom(id);
      } catch (error) {
        if (empty.isConnected) message.textContent = errorText(error);
      }
    }, "bb-button");
    const message = node("p", "", tr("Выберите папку для нового чата или откройте существующий чат."));
    empty.append(glyph("project"), node("h3", "", tr("Рабочая папка")), message, choose,
      settingsButton(tr("Открыть список чатов"), () => setPanelVisibility($("sidebar"), true), "view-action"));
    content.append(empty);
  }
  function paint(target) {
    roomId = activeId;
    workspace = rooms.get(roomId)?.workspace;
    content.replaceChildren();
    if (["chat", "canvas"].includes(current)) return;
    if (!rooms.has(roomId)) return noRoom();
    if (current === "project") renderProjectPreview(content, roomId, target);
    else renderWorkspaceReview(content, roomId);
  }
  function show(view, target) {
    dismissMenu();
    if (projectsOpen) setProjectsView(false);
    window.mecodeCloud?.close();
    closeDrawers();
    if (view === "chat") expanded = false;
    const changed = current !== view, leaving = changed && current === "canvas";
    current = view;
    if (leaving) window.mecodeCanvas.close();
    layout();
    if (changed && view === "canvas") void window.mecodeCanvas.open();
    if (changed || target) paint(target);
    if (changed && document.activeElement === document.body) {
      (options.hasAttribute("popover") ? toggle : buttons.get(view)).focus();
    }
  }
  // Чат уже выбран, доска только уступает ему место.
  function leaveCanvas() {
    if (current !== "canvas") return;
    current = "chat";
    window.mecodeCanvas.close(null);
    layout();
  }
  function sync() {
    if (["chat", "canvas"].includes(current) || (activeId === roomId && workspace === rooms.get(activeId)?.workspace)) return;
    if (!activeId) return show("chat");
    layout();
    paint();
  }
  fit();
  layout();
  return { sync, show, leaveCanvas, isOpen: () => !["chat", "canvas"].includes(current), // Проекты, Duet и Dot занимают место чата: список, из которого их открыли, не остаётся поверх.
    close: () => { if (current !== "chat") show("chat"); else closeDrawers(); },
    preview: path => show("project", path), revealChat };
})();
