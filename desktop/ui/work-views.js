"use strict";

// The chat stays mounted, including its draft, stream, split panes and scroll state.
window.mecodeViews = (() => {
  const shell = document.querySelector(".shell");
  const bar = document.querySelector(".topbar");
  const picker = $("work-view-picker"), options = $("work-view-options"), toggle = $("work-view-toggle");
  const area = $("work-view"), tools = $("work-view-tools"), content = $("work-view-content");
  const drawer = $("inspector");
  const views = [["chat", tr("Диалог"), "note"], ["workspace", tr("Рабочая область"), "project"], ["canvas", tr("Доска¦холст"), "canvas"]];
  const buttons = new Map();
  const minimalKey = "mecode.minimal";
  let minimal = localStorage.getItem(minimalKey) === "true";
  let current = "chat", workspaceView = "project", roomId, workspace, expanded = false;
  const isWorkspace = view => view === "project" || view === "review";
  const headerView = () => isWorkspace(current) ? "workspace" : current;
  const paths = {
    project: "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2M11 4v16",
    browser: "M4 4h16q1 0 1 1v14q0 1-1 1H4q-1 0-1-1V5q0-1 1-1M3 9h18M6 6.5h.3M9 6.5h.3",
    activity: "M2 12h5l3-9 4 18 3-9h5",
    panel: "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2M15 4v16",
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
    if (id === "workspace") b.setAttribute("aria-controls", area.id);
    buttons.set(id, b);
    options.append(b);
  }
  function toggleMinimal() {
    minimal = !minimal;
    localStorage.setItem(minimalKey, String(minimal));
    closeDrawers();
    layout();
  }
  options.addEventListener("toggle", () => {
    if (options.matches(":popover-open")) buttons.get(headerView()).focus();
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
    if (restoreFocus) (folded ? toggle : buttons.get(headerView())).focus();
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
  function workTool(id, icon, label, action, showLabel = true) {
    const b = button(icon, label, () => action(b), showLabel);
    b.dataset.tool = id;
    tools.append(b);
    return b;
  }
  const filesTool = workTool("project", "project", tr("Файлы"), () => show("project"));
  const reviewTool = workTool("review", "changes", tr("Изменения"), () => show("review"));
  for (const b of [filesTool, reviewTool]) b.setAttribute("aria-controls", content.id);
  const siteTool = workTool("preview", "browser", tr("Сайт"), () => void projectMenu.site());
  function inspectorTool(section, icon, label) {
    const b = workTool(section, icon, label, trigger => {
      if (!drawer.inert && drawer.dataset.section === section) {
        setPanelVisibility(drawer, false);
      } else if (section === "terminal") {
        openTerminalPanel("agent", trigger);
      } else {
        setPanelVisibility(drawer, true, trigger);
        selectPanel(section);
      }
    });
    b.setAttribute("aria-controls", drawer.id);
    return b;
  }
  const terminalTool = inspectorTool("terminal", "terminal", tr("Терминал"));
  const activityTool = inspectorTool("activity", "activity", tr("Активность"));
  const panelTool = workTool("panel", "panel", tr("Панель справа"),
    trigger => setPanelVisibility(drawer, drawer.inert, trigger), false);
  panelTool.setAttribute("aria-controls", drawer.id);
  tools.append(maximize, close);

  function syncInspectorTools() {
    const open = !drawer.inert;
    panelTool.setAttribute("aria-expanded", String(open));
    for (const b of [terminalTool, activityTool]) {
      b.setAttribute("aria-pressed", String(open && drawer.dataset.section === b.dataset.tool));
    }
  }
  new MutationObserver(syncInspectorTools).observe(drawer, { attributes: true, attributeFilter: ["inert", "data-section"] });

  function layout() {
    const follow = feedScroll.clientHeight > 0 && nearBottom();
    const open = isWorkspace(current);
    if (open) shell.dataset.workView = current;
    else delete shell.dataset.workView;
    shell.toggleAttribute("data-minimal", minimal);
    shell.toggleAttribute("data-expanded", expanded || (open && !rooms.has(activeId)));
    document.documentElement.toggleAttribute("data-minimal", minimal);
    area.hidden = !open;
    for (const [id, b] of buttons) b.setAttribute("aria-pressed", String(headerView() === id));
    const selected = views.find(([id]) => id === headerView());
    toggle.replaceChildren(glyph(selected[2]), node("span", "", selected[1]), glyph("down"));
    toggle.setAttribute("aria-label", tr("Вид рабочей области · ") + selected[1]);
    toggle.setAttribute("data-active", String(current !== "chat"));
    filesTool.setAttribute("aria-pressed", String(current === "project"));
    reviewTool.setAttribute("aria-pressed", String(current === "review"));
    for (const b of [siteTool, terminalTool, activityTool, panelTool]) b.disabled = !rooms.has(activeId);
    maximize.replaceChildren(glyph(expanded ? "shrink" : "expand"));
    maximize.title = expanded ? tr("Показать чат рядом") : tr("Развернуть");
    maximize.setAttribute("aria-label", maximize.title);
    maximize.setAttribute("aria-pressed", String(expanded));
    fitWorkspace();
    syncEffectiveDrawerLayouts();
    syncInspectorTools();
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
    if (!isWorkspace(current)) return;
    if (!rooms.has(roomId)) return noRoom();
    if (current === "project") renderProjectPreview(content, roomId, target);
    else renderWorkspaceReview(content, roomId);
  }
  function show(view, target) {
    if (view === "workspace") view = workspaceView;
    dismissMenu();
    if (projectsOpen) setProjectsView(false);
    window.mecodeCloud?.close();
    window.mecodeShtab?.close?.();
    if (!isWorkspace(current) || !isWorkspace(view)) closeDrawers();
    if (isWorkspace(view)) workspaceView = view;
    if (view === "chat") expanded = false;
    const changed = current !== view, leaving = changed && current === "canvas";
    current = view;
    if (leaving) window.mecodeCanvas.close();
    layout();
    if (changed && view === "canvas") void window.mecodeCanvas.open();
    if (changed || target) paint(target);
    if (changed && document.activeElement === document.body) {
      (options.hasAttribute("popover") ? toggle : buttons.get(headerView())).focus();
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
    if (current === "review") content.firstElementChild?.sync?.();
    if (!isWorkspace(current) || (activeId === roomId && workspace === rooms.get(activeId)?.workspace)) return;
    if (!activeId) return show("chat");
    layout();
    paint();
  }
  fit();
  layout();
  $("open-run-review").addEventListener("click", () => show("review"));
  return { sync, show, leaveCanvas, toggleMinimal, isMinimal: () => minimal, isOpen: () => isWorkspace(current), // Проекты, Штаб и облачные сайты занимают место чата: список, из которого их открыли, не остаётся поверх.
    close: () => { if (current !== "chat") show("chat"); else closeDrawers(); },
    preview: path => show("project", path), revealChat };
})();
