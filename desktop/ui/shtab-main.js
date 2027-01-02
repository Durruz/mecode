"use strict";
// «Штаб» в главном окне и на телефоне. Экран живёт на месте чата, как облачные сайты:
// чат при этом не размонтируется, его черновик, прокрутка и выбранный чат остаются на месте.
window.mecodeShtab = (() => {
  const root = $("shtab-panel"), nav = $("nav-shtab"), counter = $("nav-shtab-count");
  const phone = Boolean(window.MECODE_PHONE);
  const cloudUrls = {dot: "https://chatgpt.com/dots", duet: "https://claude.ai/duet"};
  let snapshot = null, visible = false, opening = false, client = null, component = null;
  let pending = null, pendingError = null, lastOpened = "";
  let sleeping = false;

  const invoke = (name, args) => {
    const call = window.__TAURI__?.core?.invoke;
    return call ? Promise.resolve(call(name, args)) : Promise.reject(new Error(tr("Не удалось обновить Штаб")));
  };
  const message = error => {
    const raw = String(error?.message || error || "");
    return typeof errorText === "function" ? errorText(error) : raw || tr("Не удалось обновить Штаб");
  };
  function reportError(error) {
    const text = message(error);
    if (component) component.showError(text);
    else pendingError = text;
  }

  const cloudKind = id => Object.hasOwn(cloudUrls,id) ? id : snapshot?.shared?.profiles?.find(p => p.id === id)?.kind;
  function waitingCount() {
    const waiting = new Set();
    try {
      if (typeof workingNow !== "undefined" && workingNow?.current)
        for (const item of workingNow.current()) if (item?.kind === "ask" && item.room?.id) waiting.add(item.room.id);
    } catch { /* связь или список чатов ещё не готовы */ }
    try {
      if (typeof rooms !== "undefined" && typeof roomSignal === "function")
        for (const room of rooms.values()) {
          if (room?.archived || room?.team_task || (room?.workflow && rooms.has(room.parent_id))) continue;
          if (roomSignal(room)?.kind === "ask") waiting.add(room.id);
        }
    } catch { /* состояние чата не критично для счётчика */ }
    for (const agent of snapshot?.agents || [])
      if (agent?.status === "waiting" && cloudKind(agent.id)) waiting.add(agent.id);
    return waiting.size;
  }
  function refreshBadge() {
    if (!nav) return;
    const count = waitingCount();
    const label = tr("Штаб");
    const wait = tr("Нужен ответ");
    if (counter) {
      counter.textContent = count ? String(count) : "";
      counter.hidden = !count;
    }
    const title = count ? `${label} · ${wait}: ${count}` : label;
    nav.setAttribute("aria-label", title);
    nav.title = title;
  }

  if (typeof window.createShtabClient === "function") {
    client = window.createShtabClient({
      standalone: false,
      onSnapshot: next => {
        snapshot = next;
        if (component) component.render(next);
        else pending = next;
        refreshBadge();
      },
      onError: error => reportError(error),
    });
  }

  function opened(id) {
    if (!cloudKind(id)) return;
    lastOpened = id;
    // Клиент сам передаёт ошибку записи в onError.
    client?.opened?.(id, { confirmed: true })?.catch(() => {});
  }

  function hide() {
    if (!visible || yielding) return;
    visible = false;
    opening = false;
    root.hidden = true;
    document.body.classList.remove("shtab-open");
    nav?.setAttribute("aria-pressed", "false");
    for (const chat of document.querySelectorAll("#chat-panes > .conversation")) chat.inert = false;
    component?.setVisible?.(false);
    client?.hide?.();
  }

  function show() {
    if (visible || opening || !root || !component) return;
    opening = true;
    try {
      window.mecodeViews?.close?.();
      if (typeof projectsOpen !== "undefined" && projectsOpen && typeof setProjectsView === "function") setProjectsView(false);
      window.mecodeCloud?.close?.();
    } finally { opening = false; }
    visible = true;
    root.hidden = false;
    document.body.classList.add("shtab-open");
    nav?.setAttribute("aria-pressed", "true");
    for (const chat of document.querySelectorAll("#chat-panes > .conversation")) chat.inert = true;
    component.setVisible?.(true);
    if (pending) { component.render(pending); pending = null; }
    if (pendingError) { component.showError(pendingError); pendingError = null; }
    if (!sleeping) client?.show?.();
    refreshBadge();
  }

  function close() {
    if (opening || yielding) return;
    if (!visible) return;
    hide();
    nav?.focus?.();
  }

  function openRoom(roomId) {
    if (typeof roomId !== "string" || !roomId) return;
    hide();
    if (typeof selectRoom !== "function") return;
    if (typeof rooms !== "undefined" && rooms?.has?.(roomId)) {
      selectRoom(roomId);
      window.mecodeViews?.revealChat?.();
    } else {
      if (typeof desiredRoom !== "undefined") desiredRoom = roomId;
      selectRoom(roomId);
      window.mecodeViews?.revealChat?.();
    }
  }
  function openFiles(roomId) {
    openRoom(roomId);
    window.mecodeViews?.show?.("project");
  }

  // ---------- Чат сбоку от комнаты ----------
  let side = null, yielded = null, yielding = false;
  const swap = (id, options) => { yielding = true; try { selectRoom(id, options); } finally { yielding = false; } };
  /** Та же панель, что в окне доски. Переписка в окне одна на чат, поэтому главный экран на это время её отдаёт. */
  const sideChat = {
    open(host, roomId) {
      sideChat.close();
      if (typeof CanvasChat === "undefined" || !rooms.has(roomId)) return;
      if (activeId === roomId) { yielded = roomId; swap(null, {load: false}); }
      for (const pane of chatPanes) if (pane.id === roomId) pane.close();
      class ShtabChat extends CanvasChat { get panels() { return root; } }
      side = new ShtabChat(host, {
        forget: () => sideChat.close(), sees: () => visible, waits: () => "",
        blank: () => node("div", "cw-blank", tr("Здесь пока пусто. Напишите первое сообщение.")),
      });
      side.root.classList.add("shtab-chat");
      void side.open(roomId);
    },
    close() {
      if (!side) return;
      const pane = side;
      side = null;
      pane.sleep();
      const back = yielded;
      yielded = null;
      // Чуть позже: «Штаб» мог закрыться как раз потому, что человек выбрал другой чат.
      if (back) setTimeout(() => { if (!activeId && !side && rooms.has(back)) swap(back); });
    },
  };

  function openCloud(id) {
    if (!cloudKind(id)) return;
    hide();
    if (phone) {
      const work = typeof settingInvoke === "function"
        ? settingInvoke("settings_open_url", {url: cloudUrls[cloudKind(id)]})
        : invoke("settings_open_url", {url: cloudUrls[cloudKind(id)]});
      Promise.resolve(work).then(() => opened(id), reportError);
      return;
    }
    if (typeof window.mecodeCloud?.open === "function") window.mecodeCloud.open(id, snapshot?.agents?.find(a => a.id === id)?.name);
    else reportError(tr("Не удалось открыть Штаб"));
  }

  function detach() {
    if (phone) return;
    hide();
    invoke("open_shtab").catch(error => {
      reportError(error);
      show();
    });
  }

  if (root && typeof window.mountShtab === "function") {
    component = window.mountShtab(root, {
      chat: sideChat,
      mode: phone ? "phone" : "main",
      action: command => client.action(command),
      hooks: phone ? null : args=>invoke("shtab_hooks",args),
    calendar: phone ? null : args=>invoke("shtab_calendar",args),
    mail: phone ? null : letter=>invoke("shtab_mail",letter),
    publicAddress: async () => {
      if (phone) return location.origin;
      const status = await invoke("phone_status");
      return status?.agents ? status.url : null;
    },
    oauth: phone ? null : args => invoke("shtab_oauth", args),
    openAddress: phone ? null : on => invoke("phone_agents",{on}),
    talkAgents: () => messageAgents.filter(id => providerInfo.get(id)?.enabled).map(id => ({id, name: names[id] || id, job: ""})),
    openFiles,
    forget: phone ? null : (id,erase) => invoke("cloud_forget",{id,erase}),
      save: tasks => client?.save?.(tasks),
      reply: (roomId, text) => client?.reply?.(roomId, text),
      openRoom,
      openCloud,
      openDrive: () => invoke("settings_open_url", {url: "https://drive.google.com/"}),
      drive: phone ? null : args => invoke("shtab_drive", args),
      openBrowser: phone ? null : async id => {
        if (!cloudKind(id)) return;
        await settingInvoke("cloud_agent_browser", {id});
        opened(id);
      },
      hasDraft: () => !phone && typeof draft !== "undefined" && Boolean(draft.value.trim()),
      copyDraft: async () => {
        const text = draft.value.trim();
        if (!text) return;
        try { await navigator.clipboard.writeText(text); }
        catch { throw new Error(tr("Не удалось скопировать. Выделите текст в поле ввода и нажмите Ctrl+C.")); }
      },
      detach,
      attach: () => {},
      close: () => close(),
    });
    component?.setVisible?.(false);
    if (pending) { component?.render?.(pending); pending = null; }
    if (pendingError) { component?.showError?.(pendingError); pendingError = null; }
  }

  const sleep = () => {
    if (sleeping || !visible) return;
    sleeping = true;
    client?.hide?.();
  };
  const wake = () => {
    if (!sleeping) return;
    sleeping = false;
    if (visible) client?.show?.();
  };
  document.addEventListener("visibilitychange", () => document.hidden ? sleep() : wake());
  window.addEventListener("mecode-window-minimized", sleep);
  window.addEventListener("mecode-window-restored", wake);

  if (nav) {
    nav.hidden = false;
    nav.addEventListener("click", async () => {
      if (visible) { close(); return; }
      if (!phone && window.__TAURI__?.core?.invoke) {
        try {
          const raised = await window.__TAURI__.core.invoke("focus_shtab");
          if (raised) return;
        } catch { /* нет отдельного окна — открываем здесь */ }
      }
      show();
    });
  }
  refreshBadge();

  return {
    show, close, hide, opened, refreshBadge,
    openFiles,
    refreshProviders: () => component?.refreshProviders?.(),
    receive: event => { try { client?.receive?.(event); } catch (error) { reportError(error); } },
    connected: () => { client?.connected?.(); refreshBadge(); },
    isVisible: () => visible,
    pane: () => side,
    lastOpened: () => lastOpened,
  };
})();
