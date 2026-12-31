"use strict";
// «Сейчас работают»: кнопка в боковой панели видна, только когда кто-то работает или ждёт человека.
// По нажатию — короткий список: чат, кто работает, чем занят и сколько времени. Сверху те, кто ждёт ответа.

const workingNow = (() => {
  let hub, long, short, badge, menu, list, timer = 0, signature = "";

  const modeRun = room => Object.values(modes).flatMap(mode => mode.runs(room)).find(run => run.cards.length) || null;
  // Чаты исполнителей и запусков представляет тот чат, из которого их запустили.
  const inner = room => room.team_task || room.workflow && rooms.has(room.parent_id);
  function current() {
    const found = [];
    if (!connected) return found;
    for (const room of rooms.values()) {
      if (room.archived || inner(room)) continue;
      const signal = roomSignal(room);
      if (signal && ["ask", "busy", "queue"].includes(signal.kind)) found.push({room, kind: signal.kind, title: signal.title});
    }
    const rank = {ask: 0, busy: 1, queue: 2};
    return found.sort((a, b) => rank[a.kind] - rank[b.kind] || roomActivityAt(b.room) - roomActivityAt(a.room));
  }

  // Что происходит, простыми словами: одна строка на агента, у режима — его собственный заголовок.
  function lines({room, kind, title}) {
    if (kind === "ask") return [{who: "", what: title, warn: true}];
    if (modeState(room)) return [{who: "", what: title}];
    return [...new Set([...(room.busy || []), ...(room.queued || [])])].map(agent => {
      const state = liveTurn(room, agent);
      return {who: names[agent] || agent, what: [state.label, state.context].filter(Boolean).join(" · "), warn: Boolean(state.warn)};
    });
  }
  function elapsed({room, kind}) {
    if (kind !== "busy") return "";
    const starts = activeParticipants(room, rooms).map(({room: at, agent}) => turnEntry(at.id, agent)?.start).filter(Boolean);
    return starts.length ? formatElapsed(Date.now() - Math.min(...starts)) : "";
  }
  async function stop(room) {
    const button = modeRun(room)?.buttons?.find(item => item.id === "stop");
    if (button) return button.run();
    return stopChat(room.id);
  }
  function reveal(room) {
    menu.hidePopover();
    window.mecodeViews?.revealChat();
    if (paneFor(room.id)) paneFor(room.id).input.focus();
    else selectRoom(room.id);
    setDrawer($("sidebar"), false);
  }

  function row(item) {
    const box = node("article", "work-now"), text = node("div", "work-now-text"), head = node("div", "work-now-head"), tools = node("div", "work-now-tools");
    box.dataset.id = item.room.id;
    head.append(node("i", "work-now-dot"), node("strong"), node("time"));
    text.append(head, node("div", "work-now-lines"));
    tools.append(settingsButton(tr("Открыть"), () => reveal(rooms.get(item.room.id)), "work-now-button"));
    const halt = settingsButton(tr("Стоп"), () => {
      halt.disabled = true;
      void Promise.resolve(stop(rooms.get(item.room.id))).catch(error => showChatError(item.room.id, error)).finally(() => { halt.disabled = false; });
    }, "work-now-button is-stop");
    tools.append(halt);
    box.append(text, tools);
    return box;
  }
  function paint() {
    if (!menu?.matches(":popover-open")) return;
    const items = current();
    if (!items.length) return menu.hidePopover();
    const known = new Map([...list.children].map(box => [box.dataset.id, box])), boxes = [];
    for (const item of items) {
      const box = known.get(item.room.id) || row(item);
      box.dataset.kind = item.kind;
      writeText(box.querySelector("strong"), roomTitle(item.room));
      writeText(box.querySelector("time"), elapsed(item));
      box.querySelector(".is-stop").hidden = item.kind === "ask" && !item.room.busy.length;
      const texts = lines(item), place = box.querySelector(".work-now-lines"), key = JSON.stringify(texts);
      if (place.dataset.key !== key) {
        place.dataset.key = key;
        place.replaceChildren(...texts.map(({who, what, warn}) => {
          const line = node("p", warn ? "is-warn" : "");
          if (who) line.append(node("b", "", who), " ");
          line.append(what);
          return line;
        }));
      }
      boxes.push(box);
    }
    // Порядок меняем, только когда он действительно другой: иначе кнопка ушла бы из-под курсора.
    if (boxes.length !== list.children.length || boxes.some((box, index) => list.children[index] !== box)) list.replaceChildren(...boxes);
    clearTimeout(timer);
    timer = setTimeout(paint, 1000);
  }

  function sync() {
    if (!hub) return;
    const items = current(), waits = items.filter(item => item.kind === "ask").length, busy = items.length - waits;
    const next = busy + "/" + waits;
    if (next === signature) return paint();
    signature = next;
    hub.hidden = !items.length;
    const works = busy && `${tr.count(busy, "Работает|Работают|Работают")} ${busy}`, asks = waits && `${tr.count(waits, "ждёт вас|ждут вас|ждут вас")} ${waits}`;
    const label = [works, asks].filter(Boolean).join(", ");
    writeText(long, label && label.charAt(0).toLocaleUpperCase(uiLocale) + label.slice(1));
    writeText(short, waits ? tr("Ждут вас") : tr("Работают"));
    writeText(badge, String(waits || busy));
    hub.toggleAttribute("data-waits", Boolean(waits));
    hub.title = tr`Сейчас работают · ${long.textContent}`;
    hub.setAttribute("aria-label", hub.title);
    if (!items.length && menu.matches(":popover-open")) menu.hidePopover();
    paint();
  }

  document.addEventListener("DOMContentLoaded", () => {
    if (!window.__TAURI__?.core?.invoke) return;
    menu = node("div", "work-now-menu");
    menu.id = "working-now";
    menu.setAttribute("popover", "auto");
    menu.setAttribute("aria-label", tr("Сейчас работают"));
    list = node("div", "work-now-list");
    menu.append(node("h2", "", tr("Сейчас работают")), list);
    menu.addEventListener("toggle", event => {
      hub.setAttribute("aria-expanded", String(event.newState === "open"));
      if (event.newState === "open") paint();
      else { clearTimeout(timer); list.replaceChildren(); }
    });
    long = node("span", "hub-long");
    short = node("span", "hub-short");
    badge = node("b", "nav-badge");
    hub = node("button", "sidebar-nav-item working-hub");
    hub.type = "button";
    hub.hidden = true;
    hub.setAttribute("popovertarget", menu.id);
    hub.setAttribute("aria-expanded", "false");
    hub.append(sidebarGlyph("busy"), long, short, badge);
    document.querySelector("#sidebar .sidebar-nav").prepend(hub);
    document.body.append(menu);
    sync();
  });
  return {sync, current};
})();
