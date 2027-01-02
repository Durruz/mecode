"use strict";

// Доска: бесконечный холст, на котором лежат чаты, заметки и сайты. Провод уносит последний ответ одного окна
// в следующий запрос другого, сам контекст собирает ядро (hub/canvas.rs).
//
// Пока доска открыта, главного чата нет (activeId === null): у каждого чата одна лента, и держит её окно доски.
window.mecodeCanvas = (() => {
  const g = canvasGeometry, shell = document.querySelector(".shell");
  const cameraKey = "mecode.canvas.camera", openKey = "mecode.canvas.open", unsavedKey = "mecode.canvas.unsaved";
  const sizes = {chat: {w: 440, h: 600}, note: {w: 280, h: 220}, site: {w: 760, h: 560}};
  const least = {chat: {w: 300, h: 260}, note: {w: 160, h: 120}, site: {w: 320, h: 240}};
  const colors = [["red", tr("Красный")], ["amber", tr("Янтарный")], ["green", tr("Зелёный")], ["teal", tr("Бирюзовый")],
    ["blue", tr("Синий")], ["violet", tr("Фиолетовый")], ["pink", tr("Розовый")]];
  const paths = {
    chat: "M20 14a3 3 0 0 1-3 3H9l-5 4V6a3 3 0 0 1 3-3h10a3 3 0 0 1 3 3zM12 7v6M9 10h6",
    note: "M5 4h14v10l-6 6H5zM19 14h-6v6M8.5 8.5h7M8.5 12h4",
    site: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M3 12h18M12 3q-8 9 0 18M12 3q8 9 0 18",
    fit: "M4 9V5q0-1 1-1h4M15 4h4q1 0 1 1v4M20 15v4q0 1-1 1h-4M9 20H5q-1 0-1-1v-4M9 9h6v6H9z",
    arrange: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
    undo: "M8 5 4 9l4 4M4 9h10a5.500 5.500 0 0 1 0 11H9",
    minus: "M5 12h14",
    shrink: "M10 4v6H4M20 10h-6V4M14 20v-6h6M4 14h6v6",
    replay: "M4 12a8 8 0 1 0 2.500-5.800M4 4v5h5M10.500 9l4.500 3-4.500 3z",
    clock: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18m0 4v5l3 2",
    repeat: "M5 10V8a3 3 0 0 1 3-3h11m-4-4 4 4-4 4m4 5v2a3 3 0 0 1-3 3H5m4-4-4 4 4 4",
    straighten: "M4 16h16M4 13V9m0 0 5-4 6 4 5-4",
    trash: "M4 6h16M9 6V3h6v3m3 0-1 14H7L6 6m4 4v6m4-6v6",
    help: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M9.5 9.3a2.6 2.6 0 1 1 3.7 2.7q-1.2.6-1.2 1.8M12 16.8v.1"
  };
  const wireIcons = {wait: "clock", cycle: "repeat", note: "note", site: "site", task: "right", read: "search", fix: "check", chat: "right"};
  const glyph = name => {
    const svg = icon("plus");
    svg.firstElementChild.setAttribute("d", paths[name] || iconPaths[name]);
    return svg;
  };
  const svgNode = (tag, name) => {
    const element = document.createElementNS("http://www.w3.org/2000/svg", tag);
    if (name) element.setAttribute("class", name);
    return element;
  };

  const root = node("section", "canvas-view"), world = node("div", "canvas-world"), lines = svgNode("svg", "canvas-wires");
  root.id = "canvas-view";
  root.hidden = true;
  root.tabIndex = -1;
  root.setAttribute("aria-label", tr("Доска чатов"));
  lines.setAttribute("aria-hidden", "true");
  const loose = svgNode("path", "canvas-loose"), marquee = node("div", "canvas-marquee"), guides = node("div", "canvas-guides");
  const pill = node("div", "canvas-pill"), picked = node("div", "canvas-picked"), bar = node("div", "canvas-bar");
  const notice = node("div", "canvas-notice"), empty = node("div", "canvas-empty"), problem = node("p", "canvas-problem");
  marquee.hidden = pill.hidden = picked.hidden = notice.hidden = empty.hidden = problem.hidden = true;
  notice.setAttribute("role", "status");
  problem.setAttribute("role", "alert");
  bar.setAttribute("role", "toolbar");
  bar.setAttribute("aria-label", tr("Панель доски"));
  picked.setAttribute("role", "toolbar");
  picked.setAttribute("aria-label", tr("Выбранные окна"));
  lines.append(loose);
  world.append(lines, guides, pill);
  root.append(world, marquee, empty, picked, bar, notice, problem);
  document.getElementById("chat-panes").after(root);

  // Окна команды ставит ядро (Board::seat в canvas.rs), в их ID стоит номер запуска.
  const ofTeam = id => String(id).startsWith("team-");
  let board = {nodes: [], wires: []}, revision = 0, settled = "", words = {}, loaded = false, isOpen = false;
  let camera = readCamera(), hasCamera = Boolean(camera);
  camera ||= {x: 0, y: 0, zoom: 1};
  let active = null, chosenWire = null, pillAnchor = null, linking = null, labels = [], shown = new Map(), tasksZoom = 0;
  let before = {id: null, panes: []}, panKey = false, gesture = null;
  const selected = new Set(), windows = new Map(), undoList = [];

  const byId = id => board.nodes.find(n => n.id === id);
  const byRoom = id => board.nodes.find(n => n.kind === "chat" && n.room === id);
  // Чат ещё не отдал соседям итог: отвечает, стоит в очереди, ведёт режим или команду, не взялся за задание с провода. То же считает ядро.
  const unfinished = room => Boolean(room && (room.busy?.length || room.queued?.length || room.persistent?.status === "active"
    || pairRunning(room) && !room.pair.hold || room.teams?.length || room.handed?.length || room.resume || room.cycle_ask || room.cycle?.state === "active"));
  // Почему чат молчит: сосед на проводе с ожиданием ещё не закончил.
  function waitText(n) {
    const room = rooms.get(n?.room), queued = Boolean(room?.queued?.length || room?.handed?.length);
    if (!room || !queued && room.busy?.length) return "";
    for (const wire of board.wires) {
      if (!wire.wait || wire.cycle || wire.to !== n.id || !queued && !wire.task?.trim()) continue;
      const from = byId(wire.from), source = from?.kind === "chat" && rooms.get(from.room);
      if (!unfinished(source)) continue;
      if (source.teams?.some(team => team.ready)) return tr`Ждёт, когда вы перенесёте правки команды из «${labelOf(from)}»`;
      return queued ? tr`Ждёт ответа из «${labelOf(from)}»` : tr`Начнёт сам, когда ответит «${labelOf(from)}»`;
    }
    return "";
  }
  const seat = n => shown.get(n.id) ? {...n, ...shown.get(n.id)} : n;
  const size = () => ({w: root.clientWidth, h: root.clientHeight});
  // То, что лежит поверх холста: щелчки и клавиши внутри к самому холсту не относятся.
  const layers = ".replay, .canvas-bar, .canvas-picked, .canvas-notice, .canvas-empty, .canvas-pill, .composer-popover";
  const typing = target => Boolean(target?.closest?.("input, textarea, select, [contenteditable]"));

  // ---- Камера ----
  function readCamera() {
    try {
      const saved = JSON.parse(localStorage.getItem(cameraKey));
      return [saved?.x, saved?.y, saved?.zoom].every(Number.isFinite) && saved.zoom > 0 ? saved : null;
    } catch { return null; }
  }
  // Масштаб интерфейса из настроек меняет экранные точки, но не размеры внутри страницы.
  function pointOf(event) {
    const box = root.getBoundingClientRect(), scale = root.currentCSSZoom || 1;
    return {x: (event.clientX - box.left) / scale, y: (event.clientY - box.top) / scale};
  }
  let frame = 0, restTimer = 0, stopFlight = () => {}, stopSettling = () => {};
  function moveCamera(next) {
    camera = next;
    // Меню режима стоит у кнопки в окне, а окно уехало.
    if (composerPlace && composerPlace !== mainPlace) closeComposerPopover();
    frame ||= requestAnimationFrame(paintCamera);
    // Слой закреплён, пока холст движется: иначе браузер перерисовывал бы текст на каждом кадре.
    root.classList.add("is-moving");
    clearTimeout(restTimer);
    restTimer = setTimeout(rest, 160);
  }
  function paintCamera() {
    frame = 0;
    const {x, y, zoom} = camera;
    world.style.transform = `translate(${x}px, ${y}px) scale(${zoom})`;
    lines.style.setProperty("--zoom", zoom);
    pill.style.scale = 1 / zoom;
    // Клетка не мельчает до ряби: издалека шаг удваивается.
    let step = 40 * zoom;
    while (step < 22) step *= 2;
    // Не через переменную: её наследуют все ленты, и браузер пересчитывал бы их стили на каждом кадре.
    root.style.backgroundSize = `${step}px ${step}px`;
    root.style.backgroundPosition = `${x}px ${y}px`;
    root.toggleAttribute("data-far", !full && zoom < g.liveZoom);
    root.toggleAttribute("data-tiny", !full && zoom < .22);
    if (full) seatWindow(byId(full));
    const text = Math.round(zoom * 100) + " %";
    if (zoomLabel.textContent !== text) zoomLabel.textContent = text;
  }
  function rest() {
    root.classList.remove("is-moving");
    localStorage.setItem(cameraKey, JSON.stringify(camera));
    if (tasksZoom !== camera.zoom) paintTasks();
    seatPill();
    wake();
  }
  // Возвращает остановку. У полёта камеры и переезда окон она своя: движение холста не бросает окна на полпути.
  function tween(duration, step, done) {
    if (!uiMotion.enabled() || document.hidden) { step(1); done?.(); return () => {}; }
    const start = performance.now();
    let id = 0;
    const turn = now => {
      const t = Math.min(1, Math.max(0, (now - start) / duration));
      step(1 - (1 - t) ** 3);
      if (t < 1) id = requestAnimationFrame(turn);
      else done?.();
    };
    id = requestAnimationFrame(turn);
    return () => cancelAnimationFrame(id);
  }
  /** `landed` вызывается, если полёт не прервал человек. */
  function fly(target, landed) {
    stopFlight();
    const from = camera, view = size(), middle = {x: view.w / 2, y: view.h / 2};
    const a = g.toWorld(from, middle), b = g.toWorld(target, middle);
    stopFlight = tween(320, t => {
      const zoom = from.zoom * (target.zoom / from.zoom) ** t, x = a.x + (b.x - a.x) * t, y = a.y + (b.y - a.y) * t;
      moveCamera(t === 1 ? target : {zoom, x: middle.x - x * zoom, y: middle.y - y * zoom});
    }, () => { paintCamera(); landed?.(); });
  }
  const zoomBy = (factor, at = {x: size().w / 2, y: size().h / 2}) => { stopFlight(); moveCamera(g.zoomAt(camera, at, camera.zoom * factor)); };
  // Дуги поднимаются над окнами, а нарисованные линии их обходят, поэтому входят в видимую область.
  function extent(list = board.nodes) {
    const ids = new Set(list.map(n => n.id)), marks = board.wires.filter(w => ids.has(w.from) && ids.has(w.to))
      .map(w => g.bounds(g.wirePath(byId(w.from), byId(w.to), w).spots.map(p => ({...p, w: 0, h: 0}))));
    return g.bounds([...list, ...marks, ...labels.map(l => ({x: l.x, y: l.y - 62, w: 0, h: 0}))]);
  }
  const fitAll = () => fly(g.fit(extent(), size()));
  function flyTo(n) {
    const near = g.fit(g.bounds([n]), size(), {max: 1});
    fly(near);
    return near;
  }

  // ---- Окно на весь холст ----
  // Само окно никуда не переезжает: оно закрывает холст, а соседи под ним ждут. Сайт не загружается заново.
  let full = null;
  function setFull(id) {
    const changed = [full, id].filter(key => windows.has(key));
    full = id;
    root.toggleAttribute("data-full", Boolean(id));
    for (const key of changed) {
      const view = windows.get(key), open = key === id;
      view.el.classList.toggle("is-full", open);
      view.full.replaceChildren(glyph(open ? "shrink" : "expand"));
      view.full.title = open ? tr("Свернуть · Esc") : tr("Развернуть");
      view.full.setAttribute("aria-label", open ? tr("Свернуть") : tr("Развернуть"));
      if (byId(key)) seatWindow(byId(key)); // чат могли удалить, пока он был развёрнут
    }
    paintCamera();
    wake();
  }
  function toggleFull(id) {
    const view = windows.get(id), open = full !== id;
    if (!view) return;
    if (active !== id || selected.size > 1) choose(id);
    closeMenu();
    stopFlight();
    land();
    uiMotion.unfold(open, () => view.full, root, () => {
      const settle = view.pane?.hold();
      setFull(open ? id : null);
      settle?.();
    });
  }

  // ---- Данные ----
  async function load() {
    const view = await request("/api/canvas");
    const main = view.boards.find(b => b.id === "main");
    revision = view.revision;
    words = view.words;
    board = {nodes: main.nodes, wires: main.wires.map(wireOf)};
    settled = outline(view);
    // Правка, которую окно не успело отправить перед закрытием.
    let kept = null;
    try { kept = JSON.parse(localStorage.getItem(unsavedKey)); } catch { /* запись испорчена, остаётся доска из ядра */ }
    localStorage.removeItem(unsavedKey);
    if (kept?.revision === revision && Array.isArray(kept.nodes) && Array.isArray(kept.wires)) {
      board = {nodes: kept.nodes, wires: kept.wires};
      save();
    }
    // Чат могли убрать в архив, пока доска была закрыта. Незнакомый чат не трогаем: список мог ещё не загрузиться.
    const gone = new Set(board.nodes.filter(n => n.kind === "chat" && rooms.has(n.room) && !placeable(rooms.get(n.room))).map(n => n.id));
    if (gone.size) {
      board.nodes = board.nodes.filter(n => !gone.has(n.id));
      board.wires = board.wires.filter(w => !gone.has(w.from) && !gone.has(w.to));
      save();
    }
    loaded = true;
    return !revision && !board.nodes.length;
  }
  const wireOf = w => ({from: w.from, to: w.to, wait: Boolean(w.wait), task: w.task || "", ...(w.cycle && {cycle: w.cycle}), ...(w.role && {role: w.role}), ...shapeOf(w)});
  // Доска без окон команды: по ней видно, менял ли её кто-то, кроме ядра.
  const outline = view => { const {nodes, wires} = view.boards.find(b => b.id === "main"); return JSON.stringify([nodes.filter(n => !ofTeam(n.id)), wires.filter(w => !w.role).map(wireOf)]); };
  /** Ядро поставило окна команды. Берём их, а то, что человек двигает прямо сейчас, остаётся как у него. */
  async function adopt(view) {
    view ||= await request("/api/canvas").catch(() => null);
    if (!view || view.revision <= revision) return false;
    const main = view.boards.find(b => b.id === "main"), fresh = new Map(main.nodes.map(n => [n.id, n])), known = new Set(board.nodes.map(n => n.id));
    const joined = main.nodes.filter(n => ofTeam(n.id) && !known.has(n.id));
    const shapes = new Map(board.wires.filter(w => w.role).map(w => [wireKey(w), shapeOf(w)])), busy = dirty || saving || gesture;
    for (const n of board.nodes) if (ofTeam(n.id) && fresh.has(n.id) && n.room !== fresh.get(n.id).room) {
      // Начался новый круг: в том же окне теперь другой чат.
      n.room = fresh.get(n.id).room;
      const window = windows.get(n.id);
      if (window) lull(window);
    }
    board.nodes = [...board.nodes.filter(n => !ofTeam(n.id) || fresh.has(n.id)), ...main.nodes.filter(n => !known.has(n.id) && (ofTeam(n.id) || !busy))];
    board.wires = [...board.wires.filter(w => !w.role), ...main.wires.filter(w => w.role).map(w => ({...wireOf(w), ...shapes.get(wireKey(w))}))];
    words = {...view.words, ...words};
    revision = view.revision;
    settled = outline(view);
    if (dirty) save();
    sync();
    // Команда появилась под чатом: доска отъезжает, чтобы её было видно целиком. Дальше она отъезжает, только пока человек не сдвинул её сам.
    if (joined.length && isOpen) {
      clearTimeout(meetTimer);
      meetTimer = setTimeout(() => {
        const team = joined[0].id.replace(/[^-]+$/, ""), wire = board.wires.find(w => w.role && w.to.startsWith(team) && !ofTeam(w.from)), top = wire && byId(wire.from);
        const still = met?.team !== team || ["x", "y", "zoom"].every(key => camera[key] === met.camera[key]);
        if (top?.id !== active || !still || gesture || full || document.activeElement?.value) return;
        void api.showTeam(top.room).then(camera => { met = {team, camera}; });
      }, 700);
    }
    return true;
  }
  let meetTimer = 0, met = null;
  async function learnWords() {
    const view = await request("/api/canvas").catch(() => null);
    if (!view) return;
    words = {...view.words, ...words};
    for (const n of board.nodes) refreshWindow(n.id);
  }
  let saveTimer = 0, dirty = false, saving = null;
  function save() {
    dirty = true;
    clearTimeout(saveTimer);
    saveTimer = setTimeout(push, 400);
  }
  function push() {
    if (saving || !dirty) return saving;
    clearTimeout(saveTimer);
    saving = writeBoard().finally(() => {
      saving = null;
      if (dirty && !problem.textContent) save();
    });
    return saving;
  }
  async function writeBoard() {
    dirty = false;
    const sent = {revision, nodes: board.nodes, wires: board.wires};
    const written = outline({boards: [{id: "main", ...sent}]});
    try {
      ({revision} = await request("/api/canvas/main", "PUT", sent));
      say(problem, "");
      settled = written;
      if (board.nodes.some(n => n.kind === "chat" && !words[n.room] && rooms.get(n.room)?.last_activity)) void learnWords();
      return true;
    } catch (error) {
      const view = error.message.includes("в другом окне") && await request("/api/canvas").catch(() => null); // i18n: слова ядра
      if (view && outline(view) === settled) {
        // Доску поменяло само ядро: добавляем его окна и сохраняем правку человека ещё раз.
        dirty = true;
        return adopt(view);
      } else if (view) {
        await load().then(sync, () => {});
        toast(tr("Доску изменили в другом окне. Показана свежая версия."));
      } else {
        dirty = true;
        say(problem, tr`Доска не сохранилась: ${errorText(error)}`);
        clearTimeout(saveTimer);
        saveTimer = setTimeout(push, 5000);
      }
      return false;
    }
  }
  // Запрос должен увидеть в ядре те же линии, которые видит человек на доске.
  async function saveBeforeTurn() {
    while (dirty || saving) if (!await push()) return false;
    return true;
  }
  window.addEventListener("pagehide", () => {
    if (dirty || saving) localStorage.setItem(unsavedKey, JSON.stringify({revision, nodes: board.nodes, wires: board.wires}));
  });
  function remember() {
    undoList.push(structuredClone(board));
    if (undoList.length > 50) undoList.shift();
    undoButton.disabled = false;
    // Прежнее «Отменить» относилось к прошлой правке.
    notice.hidden = true;
  }
  function change(edit) {
    remember();
    labels = [];
    edit();
    sync();
    save();
  }
  function undo() {
    const last = undoList.pop();
    undoButton.disabled = !undoList.length;
    if (!last) return;
    // Чат за это время могли удалить или убрать в архив.
    last.nodes = last.nodes.filter(n => n.kind !== "chat" || placeable(rooms.get(n.room)));
    last.wires = last.wires.filter(w => last.nodes.some(n => n.id === w.from) && last.nodes.some(n => n.id === w.to));
    labels = [];
    settle(() => { board = last; });
    save();
    notice.hidden = true;
  }

  // ---- Окна ----
  function build(n) {
    const el = node("section", "canvas-window"), head = node("header", "cw-head"), body = node("div", "cw-body");
    const card = node("div", "cw-card"), title = node("strong", "cw-title");
    const view = {id: n.id, el, head, body, card, title, pane: null};
    el.dataset.id = n.id;
    el.dataset.kind = n.kind;
    el.tabIndex = 0;
    const ports = g.sides.map(side => {
      const port = node("button", "cw-port");
      port.type = "button";
      port.dataset.side = side;
      port.title = n.kind === "chat" ? tr("Потяните линию к другому окну. Как проведёте, так она и ляжет.") : tr("Потяните линию к чату, который получит это содержимое. Как проведёте, так она и ляжет.");
      port.setAttribute("aria-label", n.kind === "chat" ? tr("Соединить с окном") : tr("Соединить с чатом"));
      port.tabIndex = -1; // с клавиатуры то же делает пункт меню «Связать с чатом…»
      port.onclick = () => startLink(n.id, side);
      return port;
    });
    const more = settingsButton("", () => windowMenu(byId(n.id), more), "icon-button cw-tool");
    more.append(icon("more"));
    more.title = tr("Действия с окном");
    more.setAttribute("aria-label", more.title);
    more.setAttribute("aria-haspopup", "menu");
    view.full = settingsButton("", () => toggleFull(n.id), "icon-button cw-tool cw-expand");
    view.full.append(glyph("expand"));
    view.full.title = tr("Развернуть");
    view.full.setAttribute("aria-label", view.full.title);
    if (n.kind === "chat") {
      view.state = node("span", "cw-state");
      view.agent = node("span", "cw-agent");
      head.append(view.state, title, view.agent, view.full, more);
      view.face = node("span", "cw-face");
      view.cardTitle = node("strong");
      view.cardText = node("span", "cw-card-state");
      view.cardWords = node("p");
      card.append(view.face, view.cardTitle, view.cardText, view.cardWords);
    } else if (n.kind === "note") {
      view.text = node("textarea", "cw-note");
      view.text.maxLength = 20000;
      view.text.placeholder = tr("Запишите мысль, план или требования. По проводу заметка уйдёт в чат вместе с запросом.");
      view.text.setAttribute("aria-label", tr("Текст заметки"));
      view.text.value = n.text || "";
      view.text.addEventListener("focus", () => { view.fresh = true; });
      view.text.addEventListener("input", () => {
        // Отменяется вся правка целиком, а не каждая буква.
        if (view.fresh) { remember(); view.fresh = false; }
        byId(n.id).text = view.text.value;
        refreshWindow(n.id);
        save();
      });
      body.append(view.text);
      view.cardWords = node("p");
      card.append(view.cardWords);
      head.append(glyph("note"), title, view.full, more);
    } else {
      view.address = node("input", "cw-address");
      view.address.placeholder = tr("localhost:3000 или https://…");
      view.address.spellcheck = false;
      view.address.autocomplete = "off";
      view.address.setAttribute("aria-label", tr("Адрес страницы"));
      view.address.value = n.url || "";
      view.address.addEventListener("keydown", event => {
        if (event.key === "Enter") { event.preventDefault(); visit(view, view.address.value); }
        if (event.key === "Escape") view.address.value = byId(n.id).url || "";
      });
      const reload = settingsButton("", () => showSite(view, true), "icon-button cw-tool");
      reload.append(icon("reload"));
      reload.title = tr("Обновить страницу");
      reload.setAttribute("aria-label", reload.title);
      view.siteText = node("p", "cw-site-text", tr("Введите адрес: локальный сайт проекта или страницу HTTPS."));
      body.append(view.siteText);
      view.cardTitle = node("strong");
      card.append(glyph("site"), view.cardTitle);
      head.append(reload, view.address, view.full, more);
    }
    el.append(head, body, card, ...ports);
    for (const edge of ["n", "e", "s", "w", "ne", "nw", "se", "sw"]) {
      const grip = node("i", "cw-grip");
      grip.dataset.edge = edge;
      el.append(grip);
    }
    world.append(el);
    windows.set(n.id, view);
    return view;
  }
  function seatWindow(n) {
    const {el} = windows.get(n.id), whole = n.id === full, {zoom} = camera;
    const {x, y, w, h} = whole ? {x: -camera.x / zoom, y: -camera.y / zoom, ...size()} : seat(n);
    el.style.translate = `${x}px ${y}px`;
    el.style.scale = whole ? 1 / zoom : "";
    el.style.width = w + "px";
    el.style.height = h + "px";
    el.style.zIndex = board.nodes.indexOf(n) + 1;
  }
  // У служебных чатов ходы назначает сценарий, а архивные человек уже убрал с глаз. Участников команды ставит сюда ядро.
  const placeable = room => Boolean(room) && (!room.workflow || room.team_task) && !room.archived;
  const titleOf = room => !room?.title || room.title === "Новый чат" ? tr("Новый чат") : room.title; // i18n: слова ядра
  const nameOf = n => n.kind === "chat" ? titleOf(rooms.get(n.room))
    : n.kind === "note" ? (n.text || "").trim().split("\n")[0].slice(0, 80) || tr("Заметка")
    : n.url ? new URL(n.url).host : tr("Сайт");
  // В подсказках одни «Новый чат» не различить: пока у чата нет своего названия, рядом стоит агент.
  const labelOf = n => {
    const room = n.kind === "chat" && rooms.get(n.room), target = room?.default_target;
    return room && titleOf(room) === tr("Новый чат") ? `${tr("Новый чат")} · ${names[target] || tr("Все агенты")}` : nameOf(n);
  };
  function refreshWindow(id) {
    const n = byId(id), view = windows.get(id);
    if (!n || !view) return;
    const name = nameOf(n);
    const put = (element, text) => { if (element && element.textContent !== text) element.textContent = text; };
    put(view.title, name);
    view.el.setAttribute("aria-label", name);
    if (n.color) view.el.dataset.color = n.color;
    else delete view.el.dataset.color;
    if (n.kind === "chat") {
      const room = rooms.get(n.room), word = words[n.room];
      if (!room) return;
      const state = canvasState(room, word), target = room.default_target || "all";
      const agent = room.busy?.[0] || (messageAgents.includes(word?.author) ? word.author : target);
      const waiting = waitText(n), stateText = waiting || state.text;
      view.el.dataset.state = waiting ? "wait" : state.key;
      view.state.title = stateText;
      view.title.title = [room.title, room.workspace].filter(Boolean).join(" · ");
      put(view.agent, target === "all" ? tr("Все агенты") : names[target] || tr("Агент"));
      put(view.cardTitle, name);
      put(view.cardText, stateText);
      // Слова самого Mecode приходят из ядра по-русски, слова агента остаются как есть.
      const said = canvasPlain(word?.text);
      put(view.cardWords, !waiting && state.step || (word?.author === "system" ? trCore(said.replace(/\.$/, "")) : said));
      if (view.face.dataset.agent !== agent) {
        view.face.dataset.agent = agent;
        view.face.replaceChildren(agent === "all" ? glyph("chat") : canvasFace(agent), node("span", "", agent === "all" ? tr("Все агенты") : names[agent] || tr("Агент")));
      }
    } else if (n.kind === "note") {
      put(view.cardWords, n.text || tr("Пустая заметка"));
      if (view.text.value !== (n.text || "") && document.activeElement !== view.text) view.text.value = n.text || "";
    } else {
      put(view.cardTitle, name);
      if (document.activeElement !== view.address) view.address.value = n.url || "";
      if (view.url !== (n.url || "")) showSite(view);
    }
  }
  function sync() {
    if (!isOpen) return;
    const ids = new Set(board.nodes.map(n => n.id));
    if (full && !ids.has(full)) setFull(null);
    for (const [id, view] of windows) if (!ids.has(id)) {
      lull(view);
      view.el.remove();
      windows.delete(id);
      selected.delete(id);
      if (active === id) active = null;
    }
    for (const n of board.nodes) {
      if (!windows.has(n.id)) build(n);
      seatWindow(n);
      refreshWindow(n.id);
    }
    empty.hidden = Boolean(board.nodes.length);
    syncTools(); // окно этого чата могли убрать
    paintWires();
    refreshBlanks();
    paintLabels();
    paintChoice();
    wake();
  }
  function paintLabels() {
    for (const old of world.querySelectorAll(".canvas-label")) old.remove();
    for (const label of labels) {
      const element = node("div", "canvas-label");
      element.append(node("strong", "", label.text), node("span", "", String(label.count)));
      element.style.translate = `${label.x}px ${label.y - 62}px`;
      world.append(element);
    }
  }

  // ---- Сайты ----
  function visit(view, input) {
    try {
      const url = browserAddress(input).href;
      view.address.value = url;
      // Новый адрес открывает sync, а тот же самый человек просит загрузить заново.
      if (url === byId(view.id).url) showSite(view, true);
      else change(() => { byId(view.id).url = url; });
    } catch (error) {
      view.siteText.textContent = errorText(error);
      view.siteText.hidden = false;
    }
  }
  function showSite(view, again = false) {
    const url = byId(view.id)?.url || "";
    if (view.url === url && !again) return;
    view.url = url;
    view.siteText.hidden = Boolean(url);
    view.site?.remove();
    view.site = null;
    if (!url) return;
    const page = node("iframe", "cw-site");
    // Те же ограничения, что у браузера проекта.
    page.setAttribute("sandbox", "allow-scripts allow-same-origin allow-forms");
    page.referrerPolicy = "no-referrer";
    page.title = tr("Страница проекта");
    page.src = url;
    view.site = page;
    view.body.append(page, view.shield ||= node("div", "cw-shield"));
  }

  // ---- Ленты спят, пока их не видно ----
  let wakeTimer = 0;
  function wake() {
    clearTimeout(wakeTimer);
    if (!isOpen || !connected) return;
    const chats = board.nodes.filter(n => n.kind === "chat" && rooms.has(n.room));
    const busy = n => windows.get(n.id)?.pane?.root.contains(document.activeElement);
    const want = g.awake(chats, camera, size(), {keep: new Set(chats.filter(n => n.id === active || n.id === full || busy(n)).map(n => n.id))});
    const now = Date.now(), panes = [...windows.values()].filter(view => view.pane).length;
    let asleep = 0;
    for (const view of windows.values()) {
      if (!view.pane) continue;
      if (want.has(view.id)) { view.idle = 0; continue; }
      view.idle ||= now;
      // Недавно виденную ленту придерживаем: человек часто возвращается к ней тем же движением.
      if (now - view.idle > 20000 || panes - asleep > 16) {
        lull(view);
        asleep++;
      }
    }
    const next = chats.find(n => want.has(n.id) && !windows.get(n.id).pane);
    if (next) {
      rouse(next);
      requestAnimationFrame(wake); // по одной ленте за кадр
    } else if ([...windows.values()].some(view => view.pane && view.idle)) wakeTimer = setTimeout(wake, 21000);
  }
  function lull(view) {
    view.pane?.sleep();
    view.pane = null;
    for (const part of view.head.querySelectorAll("[data-part=split-target], .chat-mode-picker")) part.remove();
    if (view.agent) view.agent.hidden = false;
    view.el.classList.remove("is-awake");
  }
  function rouse(n) {
    const view = windows.get(n.id);
    view.pane = new CanvasChat(view.body, api);
    view.idle = 0;
    // Получателя и режим выбирают в заголовке окна, поле ввода остаётся компактным.
    view.agent.hidden = true;
    view.agent.after(view.pane.el("split-target"), view.pane.modeButton.parentElement);
    void view.pane.open(n.room).then(() => { if (view.pane) view.el.classList.add("is-awake"); });
  }
  function blank(roomId) {
    const room = rooms.get(roomId), box = node("div", "cw-blank");
    const seated = byRoom(roomId), sources = board.wires.filter(w => w.to === seated?.id).map(w => byId(w.from)).filter(Boolean);
    box.append(node("strong", "", sources.length ? titleOf(room) : tr("Новый чат")));
    if (sources.length) box.append(node("p", "", tr`С первым сообщением агент получит содержимое связанных окон: ${sources.map(n => `«${labelOf(n)}»`).join(", ")}`));
    box.append(node("p", "", tr`Папка: ${shortWorkspace(room?.workspace)}`));
    box.append(settingsButton(tr("Выбрать другую папку"), () => pickFolder(roomId), "bb-button"));
    return box;
  }
  async function pickFolder(roomId) {
    try {
      const folder = await window.__TAURI__.dialog.open({directory: true, multiple: false, title: tr("Выберите рабочую папку"),
        defaultPath: rooms.get(roomId)?.workspace || undefined});
      if (typeof folder !== "string") return;
      const room = await request("/api/rooms", "POST", {quick: true, workspace: folder, reuse_empty: roomId});
      applyEvent({type: "room_updated", room});
      refreshBlanks();
      api.paneFor(roomId)?.renderControls();
    } catch (error) { showChatError(roomId, error); }
  }

  // ---- Провода ----
  const wireKey = w => w.from + ">" + w.to;
  // Стороны и изгибы, которые выбрал человек. Остальные провода доска ведёт сама.
  const shapeOf = ({from_side, to_side, bends}) => ({...(from_side && {from_side}), ...(to_side && {to_side}), ...(bends?.length && {bends})});
  function reshape(w, shape = {}) {
    const next = shapeOf(shape); // `shape` бывает и самим проводом
    for (const name of ["from_side", "to_side", "bends"]) delete w[name];
    Object.assign(w, next);
  }
  function paintWires() {
    const known = new Map([...lines.querySelectorAll(".canvas-wire")].map(el => [el.dataset.key, el]));
    for (const w of board.wires) {
      const from = byId(w.from), to = byId(w.to);
      if (!from || !to) continue;
      const key = wireKey(w), shape = g.wirePath(seat(from), seat(to), w);
      let group = known.get(key);
      if (!group) {
        group = svgNode("g", "canvas-wire");
        group.dataset.key = key;
        const direction = svgNode("g", "cwire-direction"), arrow = svgNode("path");
        arrow.setAttribute("d", "M-4-4 4 0-4 4-2 0Z");
        direction.append(arrow);
        group.append(svgNode("path", "cwire-hit"), svgNode("path", "cwire-glow"), svgNode("path", "cwire-line"),
          svgNode("circle", "cwire-start"), svgNode("circle", "cwire-end"), svgNode("text", "cwire-task"), svgNode("g", "cwire-bends"), direction);
        loose.before(group);
      }
      known.delete(key);
      if (group.shape !== shape.d) {
        group.shape = shape.d;
        const [hit, glow, line, start, end, task, bends, direction] = group.children;
        for (const path of [hit, glow, line]) path.setAttribute("d", shape.d);
        direction.style.offsetPath = `path("${shape.d}")`;
        for (const [circle, at] of [[start, shape.start], [end, shape.end]]) {
          circle.setAttribute("cx", at.x);
          circle.setAttribute("cy", at.y);
        }
        task.setAttribute("x", shape.middle.x);
        task.setAttribute("y", shape.middle.y);
        task.setAttribute("dy", "-.75em");
        bends.replaceChildren(...(w.bends ? g.bendSpots(seat(from), seat(to), w) : []).map(at => {
          const dot = svgNode("circle");
          dot.setAttribute("cx", at.x);
          dot.setAttribute("cy", at.y);
          return dot;
        }));
      }
      group.task = w.cycle ? cycleLabel(w.cycle, cycleOf(w)) : w.wait || w.role ? canvasPlain(w.task) : "";
      group.dataset.wire = w.cycle ? "cycle" : w.role || (w.wait ? "wait" : from.kind);
      if (w.role) group.dataset.role = w.role;
      else delete group.dataset.role;
      group.middle = shape.middle;
      if (from.color) group.dataset.color = from.color;
      else delete group.dataset.color;
      group.classList.toggle("is-waiting", Boolean(w.wait && !w.cycle));
      group.classList.toggle("is-cycle", Boolean(w.cycle));
      group.classList.toggle("is-held", Boolean(w.cycle && cycleOf(w)?.hold));
      group.classList.toggle("is-chosen", chosenWire === key);
    }
    for (const old of known.values()) old.remove();
    paintTasks();
    paintPill();
  }
  // Задания подписаны над проводами. Два провода из одного окна идут рядом, и длинные подписи легли бы друг на друга.
  function paintTasks() {
    const signed = [...lines.querySelectorAll(".canvas-wire")].filter(group => group.isConnected), {zoom} = camera;
    for (const group of signed) {
      const near = signed.filter(other => other !== group && other.task && Math.abs(other.middle.y - group.middle.y) * zoom < 18)
        .map(other => Math.abs(other.middle.x - group.middle.x) * zoom);
      const room = g.clamp(Math.floor((Math.min(...near, 320) - 14) / 7), 0, 44), {task} = group;
      const short = task.length <= room ? task : room < 6 ? "" : task.slice(0, room - 1).trimEnd() + "…";
      if (group.children[5].textContent !== short) group.children[5].textContent = short;
    }
    tasksZoom = zoom;
  }
  // Круг лежит в чате исполнителя. Прошлый круг с другим соседом к этому проводу не относится.
  const cycleOf = w => { const run = rooms.get(byId(w.from)?.room)?.cycle; return run?.peer === byId(w.to)?.room ? run : null; };
  /** Включает или снимает «Повторять по кругу». `null` — снять. */
  function setCycle(wire, rules) {
    const refusal = rules && cycleRefusal(board.wires, wire.from, wire.to, g.closesLoop);
    if (refusal) return void toast(refusal);
    change(() => {
      if (!rules) { delete wire.cycle; return; }
      wire.cycle = rules;
      // Чья очередь, решает круг: ожидание между этими двумя чатами только остановило бы обоих.
      for (const w of board.wires) if (w === wire || w.from === wire.to && w.to === wire.from) w.wait = false;
    });
  }
  function loopChats([doer, checker]) {
    const between = board.wires.filter(w => !w.role && [w.from, w.to].includes(doer.id) && [w.from, w.to].includes(checker.id));
    let wire = between.find(w => w.cycle) || between[0];
    if (!wire?.cycle) {
      const refusal = cycleRefusal(board.wires, doer.id, checker.id, g.closesLoop);
      if (refusal) return toast(refusal);
      if (!wire) change(() => board.wires.push({from: doer.id, to: checker.id}));
      wire ||= board.wires.at(-1);
      setCycle(wire, {...cycleDefaults});
      toast(tr`«${labelOf(byId(wire.from))}» делает, «${labelOf(byId(wire.to))}» проверяет. Напишите первому чату задачу.`, true);
    }
    choose(null);
    chosenWire = wireKey(wire);
    paintWires();
  }
  async function cycleAct(roomId, action) {
    try {
      if (action === "resume" && !await saveBeforeTurn()) return;
      await request(roomPath(roomId, "/cycle/" + action), "POST");
    }
    catch (error) { toast(errorText(error)); }
  }
  function paintPill() {
    const group = chosenWire && [...lines.querySelectorAll(".canvas-wire")].find(el => el.dataset.key === chosenWire);
    pill.hidden = !group;
    pillAnchor = group ? group.middle : null;
    if (!group) { chosenWire = null; return; }
    const focused = document.activeElement;
    // Пока человек пишет задание, поле остаётся на месте вместе с курсором.
    if (pill.dataset.key === chosenWire && focused?.matches(".canvas-pill-task, .cycle-form input, .cycle-form select")) return seatPill();
    const key = pill.dataset.key = chosenWire, [from, to] = key.split(">").map(byId);
    const mode = pill.dataset.wire = group.dataset.wire;
    if (group.dataset.color) pill.dataset.color = group.dataset.color;
    else delete pill.dataset.color;
    // Доску могли перечитать, пока открыта подсказка: правим провод, который лежит на ней сейчас.
    const own = () => board.wires.find(w => wireKey(w) === key), wire = own();
    const what = () => from.kind === "note" ? tr`Заметка уйдёт в «${labelOf(to)}» со следующим запросом`
      : from.kind === "site" ? tr`Адрес сайта уйдёт в «${labelOf(to)}» со следующим запросом`
      : own()?.role === "read" ? tr`«${labelOf(to)}» проверяет работу «${labelOf(from)}»`
      : own()?.role && !ofTeam(to.id) ? tr`Итог проверки возвращается в «${labelOf(to)}»`
      : own()?.role ? own().role === "fix" ? tr`«${labelOf(to)}» исправляет то, что нашла проверка` : tr`«${labelOf(to)}» получил задачу из «${labelOf(from)}»`
      : own()?.cycle ? cycleOf(own()) ? cycleLabel(own().cycle, cycleOf(own())) : tr`«${labelOf(from)}» делает, «${labelOf(to)}» проверяет, замечания возвращаются сами. Круг начнётся с вашей задачи первому чату`
      : own()?.wait && own().task?.trim() ? tr`Когда «${labelOf(from)}» ответит, «${labelOf(to)}» начнёт сам с этим заданием`
      : own()?.wait ? tr`Запрос в «${labelOf(to)}» подождёт, пока «${labelOf(from)}» закончит, и получит его последний ответ`
      : tr`Последний ответ из «${labelOf(from)}» уйдёт в «${labelOf(to)}» со следующим запросом`;
    const head = node("div", "canvas-pill-head"), badge = node("span", "canvas-pill-icon"), summary = node("p", "canvas-pill-summary", what());
    badge.append(glyph(wireIcons[mode] || "right"));
    head.append(badge, summary);
    const toggles = node("div", "canvas-pill-toggles"), actions = node("div", "canvas-pill-actions");
    const tick = (mode, text, checked, set) => {
      const label = node("label", "canvas-pill-toggle"), box = node("input"), sample = node("span", "canvas-pill-sample");
      label.dataset.wire = mode;
      box.type = "checkbox";
      box.checked = checked;
      box.addEventListener("change", () => set(box));
      sample.setAttribute("aria-hidden", "true");
      label.append(box, text, sample);
      toggles.append(label);
    };
    if (from.kind === "chat" && wire && !wire.role) {
      if (!wire.cycle) tick("wait", tr("Ждать ответа"), Boolean(wire.wait), box => {
        // Ядро такую доску не примет, и перестали бы сохраняться все правки.
        if (box.checked && g.closesLoop(cycleWaits(board.wires), from.id, to.id)) {
          box.checked = false;
          return toast(tr("Чаты ждали бы друг друга вечно. Чтобы они работали по очереди, включите «Повторять по кругу»."));
        }
        change(() => { own().wait = box.checked; });
      });
      tick("cycle", tr("Повторять по кругу"), Boolean(wire.cycle), box => { setCycle(own(), box.checked ? {...cycleDefaults} : null); paintWires(); });
    }
    if (wire?.cycle) {
      const run = cycleOf(wire);
      for (const action of cycleActions(run)) actions.append(settingsButton(action === "stop" ? tr("Стоп") : tr("Продолжить"), () => cycleAct(from.room, action), "canvas-pill-action"));
      if (run?.state !== "active") {
        const swap = settingsButton(tr("Поменять роли"), () => {
          const w = own(), turned = g.turned(shapeOf(w));
          change(() => { [w.from, w.to] = [w.to, w.from]; reshape(w, turned); });
          chosenWire = wireKey(w);
          paintWires();
        }, "canvas-pill-action");
        swap.title = tr`Делать будет «${labelOf(to)}», а проверять «${labelOf(from)}»`;
        actions.append(swap);
      }
    }
    if (wire && g.drawn(wire)) {
      const straighten = settingsButton(tr("Выпрямить"), () => change(() => reshape(own())), "canvas-pill-action");
      straighten.prepend(glyph("straighten"));
      straighten.title = tr("Вернуть линию, которую доска проводит сама");
      actions.append(straighten);
    }
    const remove = settingsButton(tr("Убрать"), () => removeWire(key), "canvas-pill-action canvas-pill-remove");
    remove.prepend(glyph("trash"));
    actions.append(remove);
    const parts = [head];
    if (toggles.childElementCount) parts.push(toggles);
    if (wire?.cycle) parts.push(cycleForm(wire.cycle, values => {
      const next = {...own().cycle, ...values}, endless = !next.rounds && !next.tokens;
      if (endless) next.tokens = cycleDefaults.tokens;
      document.activeElement?.blur();
      change(() => { own().cycle = next; });
      if (endless) toast(tr("Без предела кругов остаётся предел токенов: иначе круг было бы нечему остановить."));
    }));
    else if (from.kind === "chat" && wire?.wait) {
      const task = node("textarea", "canvas-pill-task");
      task.rows = 2;
      task.maxLength = 20000;
      task.value = wire.task || "";
      task.placeholder = tr("Задание для следующего чата, например: проверь и исправь ошибки. Без задания он дождётся вашего сообщения.");
      task.setAttribute("aria-label", tr("Задание на проводе"));
      let fresh = true;
      task.addEventListener("input", () => {
        if (!own()) return;
        // Отменяется вся правка целиком, а не каждая буква.
        if (fresh) { remember(); fresh = false; }
        own().task = task.value;
        summary.textContent = what();
        paintWires();
        refreshWindow(to.id);
        save();
      });
      parts.push(task);
    }
    const held = pill.contains(focused), checkedMode = held && focused.closest(".canvas-pill-toggle")?.dataset.wire;
    pill.replaceChildren(...parts, actions);
    // Галочку перерисовали под рукой: без фокуса Esc и пробел ушли бы мимо подсказки.
    if (held) {
      const toggle = checkedMode && toggles.querySelector(`[data-wire="${checkedMode}"] input`);
      (toggle || toggles.querySelector("input") || actions.firstElementChild).focus({preventScroll: true});
    }
    seatPill();
  }
  // Подсказка стоит у середины линии. Когда снизу мало места, она открывается над линией.
  function seatPill() {
    if (!pillAnchor) return;
    const {x, y, zoom} = camera, view = size(), spot = {x: x + pillAnchor.x * zoom, y: y + pillAnchor.y * zoom};
    const bottom = view.h - 84; // запас для панели доски
    pill.style.maxHeight = `${Math.max(0, bottom - 8)}px`;
    spot.x = g.clamp(spot.x, 8, Math.max(8, view.w - pill.offsetWidth - 8));
    const height = pill.offsetHeight, above = spot.y - height - 12;
    const preferred = spot.y + 12 + height > bottom && above >= 8 ? above : spot.y + 12;
    spot.y = g.clamp(preferred, 8, Math.max(8, bottom - height));
    pill.style.translate = `${(spot.x - x) / zoom}px ${(spot.y - y) / zoom}px`;
  }
  function refreshBlanks() {
    for (const pane of api.panes()) pane.feed.querySelector(".cw-blank")?.replaceWith(blank(pane.id));
  }
  const removeWire = key => change(() => { board.wires = board.wires.filter(w => wireKey(w) !== key); chosenWire = null; });
  /** `shape` — стороны и изгибы линии, которую провели мышью. */
  function connect(from, to, shape = null) {
    linking = null;
    root.classList.remove("is-linking");
    if (!byId(from) || !byId(to) || from === to) return;
    const way = g.directed(byId(from), byId(to), shape);
    if (!way) return toast(tr("Один конец провода должен быть у чата."));
    const target = way.to;
    [from, to, shape] = [way.from.id, target.id, way.shape && g.plain(way.from, target, way.shape)];
    const known = board.wires.find(w => w.from === from && w.to === to);
    if (known) {
      // Линию провели заново: провод остаётся тем же, с ожиданием и заданием, и ложится по новому пути.
      if (!shape || JSON.stringify(shapeOf(shape)) === JSON.stringify(shapeOf(known))) return toast(tr("Эти окна уже соединены."));
      change(() => reshape(known, shape));
      return toast(tr("Линия проведена заново."), true);
    }
    change(() => board.wires.push({from, to, ...shapeOf(shape || {})}));
    pulse([{from, to}]);
    toast(tr`«${labelOf(target)}» получит это со следующим запросом.`, true);
  }
  function startLink(from, side) {
    linking = {from, side};
    root.classList.add("is-linking");
    toast(byId(from)?.kind === "chat" ? tr("Выберите окно. Чат получит ответ отсюда, а содержимое заметки или сайта придёт сюда. Esc — отмена.")
      : tr("Выберите чат, который получит содержимое этого окна. Esc — отмена."));
  }
  // Свет бежит один раз и только тогда, когда контекст действительно ушёл.
  function pulse(wires) {
    if (!isOpen || !uiMotion.enabled()) return;
    for (const w of wires) {
      const group = [...lines.querySelectorAll(".canvas-wire")].find(el => el.dataset.key === wireKey(w));
      if (!group) continue;
      const spark = svgNode("circle", "cwire-spark");
      spark.style.offsetPath = `path("${group.shape}")`;
      group.append(spark);
      spark.animate([{offsetDistance: "0%", opacity: 0}, {opacity: 1, offset: .12}, {opacity: 1, offset: .86}, {offsetDistance: "100%", opacity: 0}],
        {duration: 1100, easing: "cubic-bezier(.45,.05,.3,1)"}).onfinish = () => spark.remove();
    }
  }

  // ---- Выбор ----
  function paintChoice() {
    for (const [id, view] of windows) {
      view.el.classList.toggle("is-selected", selected.has(id));
      view.el.classList.toggle("is-active", active === id);
    }
    const many = [...selected].map(byId).filter(Boolean);
    picked.hidden = many.length < 2;
    if (picked.hidden) return;
    const button = (label, run, cls = "") => settingsButton(label, run, "canvas-action " + cls);
    const chats = many.filter(n => n.kind === "chat").length;
    picked.replaceChildren(node("strong", "", tr`Выбрано: ${many.length}`),
      ...(chats ? [button(tr("Обсудить вместе"), () => void discuss(many))] : []),
      ...(chats === 2 && many.length === 2 ? [button(tr("Повторять по кругу"), () => loopChats(many))] : []),
      button(tr("Выстроить"), event => arrangeMenu(event.currentTarget)),
      button(tr("Цвет"), event => openMenu([{colors: many}], event.currentTarget)),
      button(tr("Убрать с доски"), () => remove(many), "danger"),
      closeButton(() => choose(null), tr("Снять выбор")));
  }
  function choose(id, {add = false, focus = false} = {}) {
    if (!add) selected.clear();
    if (id && add && selected.has(id)) selected.delete(id);
    else if (id) selected.add(id);
    chosenWire = null;
    if (id && !add) activate(id, focus);
    else if (!id) active = null;
    paintWires();
    paintChoice();
  }
  // Инструменты справа показывают чат выбранного окна. Щёлкнули по заметке — остаётся последний выбранный чат.
  let toolChat = null, toolShown = null;
  const current = () => isOpen && byRoom(toolChat) ? toolChat : null;
  function syncTools() {
    if (toolShown === current()) return;
    toolShown = current();
    renderWorkspaceActions(rooms.get(toolRoom()));
    renderContext();
  }
  function activate(id, focus = false) {
    const n = byId(id);
    if (!n) return;
    active = id;
    if (n.kind === "chat") toolChat = n.room;
    syncTools();
    // Верхнее окно стоит в списке последним. Страницу не двигаем: сайт внутри окна загрузился бы заново.
    if (board.nodes.at(-1) !== n) {
      board.nodes.splice(board.nodes.indexOf(n), 1);
      board.nodes.push(n);
      for (const other of board.nodes) windows.get(other.id).el.style.zIndex = board.nodes.indexOf(other) + 1;
      save();
    }
    if (n.kind === "chat" && roomIsUnread(rooms.get(n.room))) {
      markRoomRead(rooms.get(n.room));
      renderRooms();
      refreshWindow(id);
    }
    paintChoice();
    wake();
    if (focus) focusInside(id);
  }
  function focusInside(id) {
    const view = windows.get(id);
    const field = view?.pane?.input || view?.text || view?.address;
    (field || view?.el)?.focus({preventScroll: true});
  }
  function remove(list) {
    const ids = new Set(list.map(n => n.id)), count = list.length, chats = list.some(n => n.kind === "chat");
    change(() => {
      board.nodes = board.nodes.filter(n => !ids.has(n.id));
      board.wires = board.wires.filter(w => !ids.has(w.from) && !ids.has(w.to));
    });
    root.focus({preventScroll: true});
    const text = count === 1 ? tr("Окно убрано с доски.") : tr`Убрано окон: ${count}.`;
    toast(!chats ? text : count === 1 ? tr("Окно убрано с доски, чат остался в списке.") : tr`Убрано окон: ${count}. Чаты остались в списке.`, true);
  }

  // ---- Новые окна ----
  function add(kind, extra = {}, near = g.toWorld(camera, {x: size().w / 2, y: size().h / 2}), box = sizes[kind]) {
    if (board.nodes.length >= 200) return void toast(tr("На доске помещается не больше 200 окон."));
    const n = {id: crypto.randomUUID().slice(0, 13), kind, ...box, ...g.freeSpot(board.nodes, box, near), ...extra};
    change(() => board.nodes.push(n));
    choose(n.id);
    return n;
  }
  // В новом окне сейчас будут писать: оно видно целиком, не под панелью, и текст в нём читается.
  function reveal(n, landed) {
    if (full) setFull(null);
    const near = g.fit(g.bounds([n]), size(), {max: 1}), zoom = g.clamp(camera.zoom, Math.min(.8, near.zoom), near.zoom);
    const s = size(), a = {x: camera.x + n.x * camera.zoom, y: camera.y + n.y * camera.zoom};
    const inside = a.x >= 12 && a.y >= 12 && a.x + n.w * camera.zoom <= s.w - 12 && a.y + n.h * camera.zoom <= s.h - 80;
    if (inside && zoom === camera.zoom) return landed?.();
    const c = g.center(n), middle = g.center(n).y * near.zoom + near.y;
    fly({zoom, x: s.w / 2 - c.x * zoom, y: middle - c.y * zoom}, landed);
  }
  // Издалека вместо поля ввода карточка, и фокус туда не поставить. Поэтому сначала окно, потом курсор.
  function enter(n) {
    if (n) reveal(n, () => {
      const view = windows.get(n.id);
      if (!view) return;
      if (n.kind === "chat" && !view.pane && connected) rouse(n);
      focusInside(n.id);
    });
  }
  async function newRoom(workspace) {
    const folder = workspace || rooms.get(byId(active)?.room)?.workspace || defaultWorkspace || "";
    const room = await request("/api/rooms", "POST", {quick: true, workspace: folder});
    applyEvent({type: "room_updated", room});
    return room;
  }
  async function newChat(near) {
    if (!connected) return;
    try {
      const room = await newRoom();
      enter(add("chat", {room: room.id}, near));
    } catch (error) { toast(errorText(error)); }
  }
  const newNote = near => enter(add("note", {text: ""}, near));
  const newSite = near => enter(add("site", {url: ""}, near));
  /** Возвращает false, если такому чату на доске не место: его открывают в диалоге. */
  function show(roomId, near) {
    const known = byRoom(roomId);
    if (!placeable(rooms.get(roomId)) || !known && rooms.get(roomId).workflow) return false;
    // Чат открыт во весь холст: щелчок в списке меняет его на другой, а не возвращает на доску.
    const whole = Boolean(full), n = known || add("chat", {room: roomId}, near);
    if (!n) return true;
    choose(n.id);
    if (whole) setFull(n.id);
    else if (known) flyTo(n);
    else reveal(n);
    return true;
  }
  // Общий чат для выбранных окон: каждый агент получит ответы всех, кого к нему подвели.
  async function discuss(list) {
    const first = list.find(n => n.kind === "chat");
    if (!first || !connected) return;
    try {
      const room = await newRoom(rooms.get(first.room)?.workspace);
      const [named] = await Promise.all([request(roomPath(room.id), "PATCH", {title: tr("Обсуждение")}),
        request(roomPath(room.id, "/target"), "PUT", {target: "all"})]);
      applyEvent({type: "room_updated", room: {...named, default_target: "all"}});
      const around = g.bounds(list), box = {w: 620, h: 560};
      const n = add("chat", {room: room.id}, {x: around.x + around.w / 2, y: around.y + around.h + 140 + box.h / 2}, box);
      if (!n) return;
      board.wires.push(...list.map(({id}) => ({from: id, to: n.id})));
      sync();
      save();
      fly(g.fit(extent([...list, n]), size()));
      pulse(list.map(({id}) => ({from: id, to: n.id})));
      // Сначала видно, кто подключился, потом можно писать.
      setTimeout(() => { if (isOpen && active === n.id) enter(n); }, uiMotion.enabled() ? 1300 : 0);
    } catch (error) { toast(errorText(error)); }
  }

  // ---- Раскладки ----
  // Окна едут на новые места, модель уже знает, где они будут.
  function settle(edit) {
    const old = new Map(board.nodes.map(n => [n.id, {x: seat(n).x, y: seat(n).y}]));
    edit();
    const ways = board.nodes.map(n => ({n, from: old.get(n.id)})).filter(way => way.from && (way.from.x !== way.n.x || way.from.y !== way.n.y));
    stopSettling();
    shown = new Map(ways.map(({n, from}) => [n.id, from]));
    sync();
    if (!ways.length) return;
    stopSettling = tween(300, t => {
      shown = t === 1 ? new Map() : new Map(ways.map(({n, from}) => [n.id, {x: from.x + (n.x - from.x) * t, y: from.y + (n.y - from.y) * t}]));
      for (const {n} of ways) if (windows.has(n.id)) seatWindow(n);
      paintWires();
    });
  }
  // Человек взялся за окно, пока оно ехало: оно сразу встаёт на место.
  function land() {
    if (!shown.size) return;
    stopSettling();
    shown = new Map();
    for (const n of board.nodes) if (windows.has(n.id)) seatWindow(n);
    paintWires();
  }
  // Места считает ядро (canvas_layout.rs). Как называются группы, знает окно.
  async function layout(list, kind, groupOf = () => ({key: "", label: "", rank: 0})) {
    const s = size(), ids = new Set(list.map(n => n.id));
    const boxes = list.map(n => { const {key, label, rank} = groupOf(n); return {id: n.id, x: n.x, y: n.y, w: n.w, h: n.h, group: key, title: label, rank: rank || 0}; });
    const {spots, labels} = await request("/api/canvas/arrange", "POST", {kind, boxes, wires: board.wires.filter(w => ids.has(w.from) && ids.has(w.to)).map(w => [w.from, w.to]), aspect: s.w / s.h});
    return {spots, labels};
  }
  async function arrange(kind) {
    const list = selected.size > 1 ? [...selected].map(byId).filter(Boolean) : board.nodes;
    if (list.length < 2) return toast(tr("Раскладывать пока нечего: на доске меньше двух окон."));
    const ids = new Set(list.map(n => n.id)), columns = kind === "state" || kind === "project";
    let found;
    try {
      found = await layout(list, columns ? "groups" : kind, columns ? n => {
        const room = n.kind === "chat" && rooms.get(n.room);
        if (!room) return {key: "~", label: tr("Заметки и сайты"), rank: 9};
        if (kind === "state") { const {label, rank} = canvasState(room, words[n.room]); return {key: label, label, rank}; }
        return {key: workspaceKey(room.workspace), label: projectForWorkspace(room.workspace)?.name || workspaceName(room.workspace)};
      } : undefined);
    } catch (error) { return toast(errorText(error)); }
    // Пока ядро считало, окно могли убрать.
    const next = found.labels, spots = new Map(Object.entries(found.spots));
    if (!list.every(n => byId(n.id))) return;
    remember();
    settle(() => {
      labels = next;
      for (const {id} of list) Object.assign(byId(id), spots.get(id));
      // Линию рисовали для прежних мест: в новой раскладке обходить ей уже нечего.
      for (const w of board.wires) if (ids.has(w.from) && ids.has(w.to)) reshape(w);
    });
    save();
    fly(g.fit(extent(list), size()));
    toast(tr("Окна разложены."), true);
  }

  // ---- Меню ----
  const menu = node("div", "room-menu canvas-menu");
  menu.hidden = true;
  menu.setAttribute("role", "menu");
  document.body.append(menu);
  let menuTrigger = null;
  function closeMenu(focus = false) {
    if (menu.hidden) return;
    menu.hidden = true;
    menu.replaceChildren();
    if (focus) (menuTrigger?.isConnected ? menuTrigger : root).focus({preventScroll: true});
    menuTrigger = null;
  }
  function openMenu(items, trigger, at = null) {
    closeMenu();
    menuTrigger = trigger;
    for (const item of items) {
      if (item === "-") { menu.append(node("div", "room-menu-sep")); continue; }
      if (item.colors) {
        const rowOf = node("div", "canvas-swatches");
        for (const [key, label] of [["", tr("Без цвета")], ...colors]) {
          const swatch = settingsButton("", () => { closeMenu(true); change(() => { for (const n of item.colors) { if (key) byId(n.id).color = key; else delete byId(n.id).color; } }); }, "canvas-swatch");
          if (key) swatch.dataset.color = key;
          swatch.title = label;
          swatch.setAttribute("aria-label", label);
          swatch.setAttribute("role", "menuitemradio");
          swatch.setAttribute("aria-checked", String(item.colors.every(n => (byId(n.id)?.color || "") === key)));
          swatch.tabIndex = -1;
          rowOf.append(swatch);
        }
        menu.append(rowOf);
        continue;
      }
      const button = settingsButton(item.label, () => { closeMenu(true); item.run(); }, "room-menu-item" + (item.danger ? " danger" : ""));
      button.setAttribute("role", "menuitem");
      button.tabIndex = -1;
      button.disabled = Boolean(item.disabled);
      if (item.hint) button.append(node("kbd", "", item.hint));
      menu.append(button);
    }
    menu.hidden = false;
    placeRoomMenuAt(menu, trigger, at);
    menu.querySelector("button:enabled")?.focus();
  }
  // Меню живёт поверх окна, его координаты считаются в точках экрана.
  function placeRoomMenuAt(box, trigger, at) {
    const scale = box.currentCSSZoom || 1, around = trigger?.getBoundingClientRect?.();
    const spot = at || {x: around.left, y: around.bottom + 6}, w = box.offsetWidth, h = box.offsetHeight;
    const x = Math.min(spot.x / scale, innerWidth / scale - w - 8);
    let y = spot.y / scale;
    if (y + h > innerHeight / scale - 8) y = at ? innerHeight / scale - h - 8 : around.top / scale - h - 6;
    box.style.left = Math.max(8, x) + "px";
    box.style.top = Math.max(8, y) + "px";
  }
  menu.addEventListener("keydown", event => {
    const items = [...menu.querySelectorAll("button:enabled")], at = items.indexOf(document.activeElement);
    const next = {ArrowDown: at + 1, ArrowRight: at + 1, ArrowUp: at - 1, ArrowLeft: at - 1, Home: 0, End: items.length - 1}[event.key];
    if (next !== undefined) { event.preventDefault(); items[(next + items.length) % items.length].focus(); }
    if (event.key === "Escape" || event.key === "Tab") { event.preventDefault(); event.stopPropagation(); closeMenu(true); }
  });
  document.addEventListener("pointerdown", event => { if (!menu.contains(event.target)) closeMenu(); }, true);
  const createItems = near => [
    {label: tr("Новый чат"), run: () => void newChat(near)},
    {label: tr("Чат из списка…"), run: () => pickRoom(near)},
    {label: tr("Заметка"), run: () => newNote(near)},
    {label: tr("Сайт"), run: () => newSite(near)}
  ];
  function windowMenu(n, trigger, at) {
    const items = [];
    if (n.kind === "chat") {
      items.push({label: tr("Открыть в диалоге"), run: () => openDialog(n.id)}, {label: tr("Переименовать"), run: () => openRoomDialog("rename", n.room, trigger)});
      items.push({label: tr("Действия с чатом"), run: () => openMenu(chatRoomMenuItems(n.room, trigger), trigger, at)});
    }
    if (n.kind === "site") items.push({label: tr("Открыть в браузере"), disabled: !n.url, run: () => openOutside(n.url)});
    items.unshift({label: full === n.id ? tr("Свернуть") : tr("Развернуть"), hint: full === n.id ? "Esc" : "", run: () => toggleFull(n.id)});
    if (!full) items.push({label: n.kind === "chat" ? tr("Связать с окном…") : tr("Связать с чатом…"), run: () => startLink(n.id)});
    items.push("-", {colors: [n]}, "-", {label: tr("Убрать с доски"), hint: "Del", danger: true, run: () => remove([n])});
    openMenu(items, trigger, at);
  }
  const openOutside = url => settingInvoke(browserLocal(new URL(url)) ? "preview_open" : "settings_open_url", {url}).catch(error => toast(errorText(error)));
  const arrangeMenu = trigger => openMenu([
    {label: tr("Сетка"), run: () => arrange("grid")}, {label: tr("В ряд по проводам"), run: () => arrange("row")},
    {label: tr("По проектам"), run: () => arrange("project")}, {label: tr("По состоянию"), run: () => arrange("state")}], trigger);

  // Список чатов, которых на доске ещё нет.
  function pickRoom(near) {
    const dialogBox = node("dialog", "canvas-picker"), head = node("header"), list = node("div", "canvas-picker-list");
    const find = node("input");
    dialogBox.setAttribute("aria-label", tr("Поставить чат на доску"));
    find.type = "search";
    find.placeholder = tr("Название или папка");
    find.setAttribute("aria-label", tr("Поиск чатов"));
    head.append(find, closeButton(() => dialogBox.close()));
    dialogBox.append(head, list);
    const left = sortRooms([...rooms.values()].filter(r => isListedRoom(r) && placeable(r) && !byRoom(r.id)));
    const draw = () => {
      const query = find.value.trim().toLocaleLowerCase();
      const rows = left.filter(r => (r.title + " " + r.workspace).toLocaleLowerCase().includes(query));
      list.replaceChildren(...rows.map(room => {
        const row = settingsButton("", () => { dialogBox.close(); show(room.id, near); }, "canvas-picker-row");
        row.append(node("strong", "", room.title), node("span", "", shortWorkspace(room.workspace)));
        return row;
      }));
      if (!rows.length) list.append(node("p", "", left.length ? tr("Чаты не найдены") : tr("Все чаты уже на доске.")));
    };
    find.addEventListener("input", draw);
    find.addEventListener("keydown", event => { if (event.key === "Enter") { event.preventDefault(); list.querySelector("button")?.click(); } });
    dialogBox.addEventListener("close", () => dialogBox.remove());
    draw();
    document.body.append(dialogBox);
    dialogBox.showModal();
    find.focus();
  }

  // ---- Панели поверх доски ----
  function say(element, text) {
    element.textContent = text;
    element.hidden = !text;
  }
  let toastTimer = 0;
  function toast(text, undoable = false) {
    notice.replaceChildren(node("span", "", text));
    if (undoable) notice.append(settingsButton(tr("Отменить"), undo, "canvas-undo"));
    notice.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { notice.hidden = true; }, 7000);
  }
  const tool = (name, label, run, text = "") => {
    const button = settingsButton("", run, "canvas-tool");
    button.append(glyph(name));
    if (text) button.append(node("span", "", text));
    button.title = label;
    button.setAttribute("aria-label", label);
    return button;
  };
  const zoomLabel = settingsButton("100 %", () => zoomBy(1 / camera.zoom), "canvas-tool canvas-zoom");
  zoomLabel.title = tr("Вернуть масштаб 100 %");
  const undoButton = tool("undo", tr("Отменить · Ctrl+Z"), undo);
  undoButton.disabled = true;
  const less = tool("minus", tr("Мельче"), () => zoomBy(1 / 1.25)), larger = tool("plus", tr("Крупнее"), () => zoomBy(1.25));
  for (const button of [less, larger]) button.classList.add("canvas-spare");
  bar.append(tool("chat", tr("Новый чат на доске"), () => void newChat(), tr("Чат")), tool("note", tr("Новая заметка"), () => newNote(), tr("Заметка")),
    tool("site", tr("Открыть сайт на доске"), () => newSite(), tr("Сайт")), tool("plus", tr("Поставить чат из списка"), () => pickRoom()), node("i"),
    less, zoomLabel, larger,
    tool("fit", tr("Показать все окна"), fitAll), node("i"),
    tool("arrange", tr("Разложить окна"), event => arrangeMenu(event.currentTarget)), undoButton, node("i"),
    tool("replay", tr("Запись прогона: кто когда работал и что передал"), () => void openReplay()),
    tool("help", tr("Как работает доска"), () => canvasGuide.open(() => root.focus({preventScroll: true}))));
  empty.append(node("h2", "", tr("Доска чатов")), node("p", "", tr("Положите рядом несколько чатов, заметки и сайт проекта. Проводом передайте ответ одного агента другому.")));
  const starters = node("div");
  starters.append(settingsButton(tr("Новый чат"), () => void newChat(), "send"), settingsButton(tr("Поставить недавние чаты"), () => void recent().catch(error => toast(errorText(error))), "bb-button"),
    settingsButton(tr("Как это работает"), () => canvasGuide.open(), "bb-button"));
  empty.append(starters);
  async function recent() {
    const list = sortRooms([...rooms.values()].filter(r => isListedRoom(r) && placeable(r))).slice(0, 6);
    if (!list.length) return toast(tr("Чатов пока нет. Начните с нового."));
    const nodes = list.map((room, i) => ({id: crypto.randomUUID().slice(0, 13), kind: "chat", room: room.id, x: i * 10, y: 0, ...sizes.chat}));
    const {spots} = await layout(nodes, "grid");
    if (board.nodes.length) return;
    change(() => { board.nodes = nodes.map(n => ({...n, ...spots[n.id]})); });
    fitAll();
  }

  // Запись прогона рисует canvas-replay.js, доска только показывает её окна и провода.
  function openReplay() {
    if (full) setFull(null);
    return canvasReplay.open({host: root, toast, pulse,
      light: keys => { for (const [id, view] of windows) view.el.classList.toggle("is-lit", keys.has(id)); },
      look: id => { const n = byId(id); if (n) { choose(id); flyTo(n); } },
      // Окна прогона встают над панелью целиком.
      frame: (keys, below) => {
        const list = board.nodes.filter(n => keys.includes(n.id)), {w, h} = size();
        if (list.length) fly(g.fit(extent(list), {w, h: Math.max(240, h - below)}));
      }}).catch(error => toast(errorText(error)));
  }

  // ---- Мышь ----
  function grab(event, handlers) {
    gesture = {...handlers, id: event.pointerId};
    root.setPointerCapture(event.pointerId);
  }
  function release(event, cancelled = false) {
    if (!gesture || gesture.id !== event.pointerId) return;
    const {up} = gesture;
    gesture = null;
    root.classList.remove("is-panning");
    marquee.hidden = true;
    guides.replaceChildren();
    up?.(event, cancelled);
  }
  function startPan(event) {
    stopFlight();
    let last = pointOf(event);
    root.classList.add("is-panning");
    grab(event, {move(e) {
      const p = pointOf(e);
      moveCamera({...camera, x: camera.x + p.x - last.x, y: camera.y + p.y - last.y});
      last = p;
    }});
  }
  function startMarquee(event) {
    const from = pointOf(event), base = new Set(selected);
    grab(event, {move(e) {
      const to = pointOf(e), box = {x: Math.min(from.x, to.x), y: Math.min(from.y, to.y), w: Math.abs(to.x - from.x), h: Math.abs(to.y - from.y)};
      Object.assign(marquee.style, {left: box.x + "px", top: box.y + "px", width: box.w + "px", height: box.h + "px"});
      marquee.hidden = false;
      const area = {...g.toWorld(camera, box), w: box.w / camera.zoom, h: box.h / camera.zoom};
      selected.clear();
      for (const n of board.nodes) if (base.has(n.id) || g.overlaps(n, area)) selected.add(n.id);
      paintChoice();
    }});
  }
  function startMove(event, id) {
    const from = g.toWorld(camera, pointOf(event));
    if (!selected.has(id)) choose(id);
    const moving = [...selected].map(byId), origin = new Map(moving.map(n => [n.id, {x: n.x, y: n.y}])), frameBox = g.bounds(moving);
    const others = board.nodes.filter(n => !selected.has(n.id));
    let moved = false;
    grab(event, {
      move(e) {
        const p = g.toWorld(camera, pointOf(e));
        let dx = p.x - from.x, dy = p.y - from.y;
        if (!moved && Math.hypot(dx, dy) * camera.zoom < 4) return;
        if (!moved) { moved = true; remember(); labels = []; paintLabels(); root.classList.add("is-dragging"); }
        const box = {...frameBox, x: frameBox.x + dx, y: frameBox.y + dy};
        const pull = e.altKey ? {dx: 0, dy: 0, guides: []} : g.snap(box, others, 7 / camera.zoom);
        dx += pull.dx; dy += pull.dy;
        for (const n of moving) {
          n.x = Math.round(origin.get(n.id).x + dx);
          n.y = Math.round(origin.get(n.id).y + dy);
          seatWindow(n);
        }
        drawGuides(pull.guides);
        paintWires();
      },
      up(e, cancelled) {
        root.classList.remove("is-dragging");
        if (!moved) { if (!e.shiftKey && !e.ctrlKey) choose(id); return; }
        if (cancelled) { undo(); return; }
        save();
        wake();
      }
    });
  }
  function drawGuides(list) {
    guides.replaceChildren(...list.map(line => {
      const element = node("i", line.x1 === line.x2 ? "is-tall" : "is-wide"), thin = 1 / camera.zoom;
      element.style.translate = `${line.x1}px ${line.y1}px`;
      element.style.width = Math.max(thin, line.x2 - line.x1) + "px";
      element.style.height = Math.max(thin, line.y2 - line.y1) + "px";
      return element;
    }));
  }
  function startResize(event, id, edge) {
    const n = byId(id), from = g.toWorld(camera, pointOf(event)), old = {...n}, small = least[n.kind];
    choose(id);
    let moved = false;
    grab(event, {
      move(e) {
        const p = g.toWorld(camera, pointOf(e)), dx = Math.round(p.x - from.x), dy = Math.round(p.y - from.y);
        if (!moved) { moved = true; remember(); }
        if (edge.includes("e")) n.w = g.clamp(old.w + dx, small.w, 2400);
        if (edge.includes("s")) n.h = g.clamp(old.h + dy, small.h, 2400);
        if (edge.includes("w")) { n.w = g.clamp(old.w - dx, small.w, 2400); n.x = old.x + old.w - n.w; }
        if (edge.includes("n")) { n.h = g.clamp(old.h - dy, small.h, 2400); n.y = old.y + old.h - n.h; }
        seatWindow(n);
        paintWires();
      },
      up(e, cancelled) { if (moved && cancelled) undo(); else if (moved) { save(); wake(); } }
    });
  }
  // Провод ведут от точки на стороне окна. Доска помнит путь мыши: обведут соседей — линия их обойдёт.
  function startWire(event, id, side) {
    const from = seat(byId(id)), trail = [], others = board.nodes.filter(n => n.id !== id).map(seat);
    let over = null, moved = false, line = null;
    const mark = (next, goal) => {
      if (over !== next) windows.get(over)?.el.classList.remove("is-target");
      delete windows.get(over)?.el.dataset.goal;
      over = next;
      const view = windows.get(over);
      if (!goal || !view) return;
      view.el.classList.add("is-target");
      view.el.dataset.goal = goal;
    };
    root.classList.add("is-wiring");
    grab(event, {
      move(e) {
        moved = true;
        const p = g.toWorld(camera, pointOf(e)), last = trail.at(-1);
        // Частые точки ничего не добавляют, а считать линию пришлось бы дольше.
        if (!last || Math.hypot(p.x - last.x, p.y - last.y) * camera.zoom > 3) trail.push(p);
        const next = windowAt(e)?.dataset.id, target = g.directed(byId(id), byId(next)) ? seat(byId(next)) : null;
        line = g.trace(from, side, trail.at(-1) === p ? trail : [...trail, p], target, camera.zoom, target ? others.filter(n => n.id !== next) : []);
        loose.setAttribute("d", line.d);
        mark(next, target && line.side);
      },
      up(e, cancelled) {
        const to = over;
        root.classList.remove("is-wiring");
        loose.removeAttribute("d");
        mark(null);
        if (cancelled) return;
        if (!moved) startLink(id, side);
        else if (to) connect(id, to, line.wire);
      }
    });
  }
  // Линию тянут за любое место: в нём появляется изгиб. Вернули на место — изгиб пропал.
  function startBend(event, key) {
    const first = pointOf(event), own = () => board.wires.find(w => wireKey(w) === key);
    const ends = () => [own().from, own().to].map(id => seat(byId(id)));
    let index = -1;
    grab(event, {
      move(e) {
        if (!own()) return; // доску перечитали, и провода больше нет
        const at = pointOf(e);
        if (index < 0) {
          if (Math.hypot(at.x - first.x, at.y - first.y) < 4) return;
          const taken = g.bendAt(...ends(), own(), g.toWorld(camera, first), 14 / camera.zoom);
          if (!taken) return;
          remember();
          root.classList.add("is-bending");
          ({index} = taken);
          reshape(own(), taken.wire);
        }
        reshape(own(), g.moveBend(...ends(), own(), index, g.toWorld(camera, at)));
        paintWires();
      },
      up(e, cancelled) {
        root.classList.remove("is-bending");
        if (index < 0 || !own()) return;
        if (cancelled) return undo();
        reshape(own(), g.easeBend(...ends(), own(), index, 10 / camera.zoom));
        paintWires();
        save();
      }
    });
  }
  // Два пальца двигают холст и меняют масштаб, как карту. Начатое одним пальцем при этом отменяется.
  const fingers = new Map();
  let pinch = null;
  const pinchState = () => {
    const [a, b] = [...fingers.values()];
    return {center: {x: (a.x + b.x) / 2, y: (a.y + b.y) / 2}, gap: Math.max(24, Math.hypot(a.x - b.x, a.y - b.y))};
  };
  function finger(event, down) {
    if (event.pointerType !== "touch" || full) return false;
    if (down) fingers.set(event.pointerId, pointOf(event));
    else if (fingers.has(event.pointerId)) fingers.set(event.pointerId, pointOf(event));
    if (fingers.size !== 2) return Boolean(pinch);
    if (down || !pinch) {
      if (gesture) release({pointerId: gesture.id}, true);
      stopFlight();
      pinch = pinchState();
      return true;
    }
    const now = pinchState(), moved = {...camera, x: camera.x + now.center.x - pinch.center.x, y: camera.y + now.center.y - pinch.center.y};
    moveCamera(g.zoomAt(moved, now.center, moved.zoom * now.gap / pinch.gap));
    pinch = now;
    return true;
  }
  function lift(event) {
    if (!fingers.delete(event.pointerId)) return;
    // Второй палец ещё на экране: он не должен потащить окно под собой.
    if (!fingers.size) pinch = null;
  }
  const windowAt = event => document.elementFromPoint(event.clientX, event.clientY)?.closest(".canvas-window");

  root.addEventListener("pointerdown", event => {
    const target = event.target, view = target.closest(".canvas-window"), id = view?.dataset.id;
    land();
    if (finger(event, true)) { event.preventDefault(); event.stopPropagation(); return; }
    if (full || target.closest(layers)) return;
    if (event.button === 1 || (panKey && event.button === 0)) { event.preventDefault(); event.stopPropagation(); return startPan(event); }
    if (event.button !== 0) return;
    if (linking) {
      event.preventDefault();
      event.stopPropagation();
      return id ? connect(linking.from, id, linking.side && {from_side: linking.side}) : cancelLink();
    }
    if (!view) {
      const wire = target.closest(".canvas-wire");
      root.focus({preventScroll: true});
      event.preventDefault();
      if (wire) {
        choose(null);
        chosenWire = wire.dataset.key;
        paintWires();
        return startBend(event, chosenWire);
      }
      if (event.shiftKey) return startMarquee(event);
      choose(null);
      return startPan(event);
    }
    const port = target.closest(".cw-port");
    if (port) { event.preventDefault(); return startWire(event, id, port.dataset.side); }
    const grip = target.closest(".cw-grip");
    if (grip) { event.preventDefault(); return startResize(event, id, grip.dataset.edge); }
    // Издалека окно целиком служит заголовком: поля ввода там всё равно не видно.
    const handle = target.closest(".cw-head, .cw-card");
    if (handle && !target.closest("button, input, select")) {
      event.preventDefault();
      view.focus({preventScroll: true});
      if (event.shiftKey || event.ctrlKey) return choose(id, {add: true});
      return startMove(event, id);
    }
    if (active !== id || selected.size > 1) choose(id);
  }, true);
  const cancelLink = () => { linking = null; root.classList.remove("is-linking"); notice.hidden = true; };
  root.addEventListener("pointermove", event => {
    if (finger(event, false)) return;
    if (gesture?.id === event.pointerId) gesture.move(event);
  });
  root.addEventListener("pointerup", event => { lift(event); release(event); });
  root.addEventListener("pointercancel", event => { lift(event); release(event, true); });
  root.addEventListener("focusin", event => {
    const id = event.target.closest?.(".canvas-window")?.dataset.id;
    if (!id || gesture || id === active || (selected.size > 1 && selected.has(id))) return;
    choose(id);
    // Дошли клавишей Tab до окна за краем: холст показывает его сам. От щелчка мышью холст с места не двигается.
    if (document.documentElement.dataset.motionInput === "keyboard" && event.target.matches(".canvas-window")) reveal(byId(id));
  });
  root.addEventListener("dblclick", event => {
    // Нажатие на заголовок захватывает мышь для переноса, и щелчок достаётся холсту. Смотрим, что под курсором на самом деле.
    const target = document.elementFromPoint(event.clientX, event.clientY) || event.target, view = target.closest(".canvas-window");
    if (target.closest("button, input, select, textarea, " + layers)) return;
    if (view && target.closest(".cw-head, .cw-card")) return toggleFull(view.dataset.id);
    if (!view && !target.closest(".canvas-wire")) openMenu(createItems(g.toWorld(camera, pointOf(event))), root, {x: event.clientX, y: event.clientY});
  });
  root.addEventListener("contextmenu", event => {
    const view = event.target.closest(".canvas-window"), at = {x: event.clientX, y: event.clientY};
    if (view && !event.target.closest(".cw-head, .cw-card")) return; // внутри чата остаётся обычное меню
    if (event.target.closest(".canvas-bar, .canvas-picked, .canvas-empty, .composer-popover")) return;
    event.preventDefault();
    if (view) { choose(view.dataset.id); return windowMenu(byId(view.dataset.id), view, at); }
    openMenu(createItems(g.toWorld(camera, pointOf(event))), root, at);
  });

  // Колесо листает ленту только в выбранном окне. Иначе холст застревал бы на первом чате под курсором.
  let wheelAt = 0;
  root.addEventListener("wheel", event => {
    if (full || !event.ctrlKey && event.target.closest(".canvas-pill, .composer-popover")) return;
    const view = event.target.closest(".canvas-window");
    const inside = view && view.dataset.id === active && camera.zoom >= g.liveZoom && !event.ctrlKey && Date.now() - wheelAt > 260
      && event.target.closest(".feed-scroll, textarea, .mention-list, .composer-area");
    if (inside) return;
    event.preventDefault();
    wheelAt = Date.now();
    stopFlight();
    const unit = event.deltaMode === 1 ? 32 : event.deltaMode === 2 ? size().h : 1;
    const dx = event.deltaX * unit, dy = event.deltaY * unit;
    // Щелчок колеса кратен 120. Тачпад шлёт дробные шаги и двигает холст двумя пальцами.
    const mouse = !dx && event.wheelDeltaY && event.wheelDeltaY % 120 === 0;
    if (event.ctrlKey || mouse) moveCamera(g.zoomAt(camera, pointOf(event), camera.zoom * Math.exp(-dy * (event.ctrlKey && !mouse ? .01 : .0016))));
    else moveCamera({...camera, x: camera.x - dx, y: camera.y - dy});
  }, {passive: false});

  // ---- Чаты из боковой панели ----
  const hasRoom = event => event.dataTransfer?.types.includes("text/mecode-room");
  root.addEventListener("dragover", event => {
    if (full || !hasRoom(event)) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "move";
    root.classList.add("is-drop");
  });
  root.addEventListener("dragleave", event => { if (!root.contains(event.relatedTarget)) root.classList.remove("is-drop"); });
  root.addEventListener("drop", event => {
    root.classList.remove("is-drop");
    if (!hasRoom(event)) return;
    event.preventDefault();
    const id = event.dataTransfer.getData("text/mecode-room");
    if (rooms.has(id)) show(id, g.toWorld(camera, pointOf(event)));
  });

  // ---- Клавиатура ----
  root.addEventListener("keydown", event => {
    // Esc сначала закрывает открытое меню режима.
    if (event.target.closest(".composer-popover") || event.key === "Escape" && composerPanel) return;
    const view = event.target.closest(".canvas-window");
    // Во весь холст это обычный чат: остаются его клавиши и Esc. Список команд и упоминаний Esc закрывает первым.
    if (full) {
      if (event.key === "Escape" && !event.defaultPrevented && !event.isComposing) { event.preventDefault(); toggleFull(full); }
      return;
    }
    if (event.key === "Escape") {
      if (linking) return cancelLink();
      if (event.target.closest(".canvas-pill")) root.focus({preventScroll: true});
      else if (typing(event.target)) { view?.el?.focus(); view?.focus({preventScroll: true}); return; }
      if (gesture) return release({pointerId: gesture.id}, true);
      return choose(null);
    }
    if (event.defaultPrevented || typing(event.target)
      || event.target.closest(".canvas-bar button, .canvas-picked button, .canvas-pill button, .cw-head button, .cw-body :is(button, summary, a)") && [" ", "Enter"].includes(event.key)) return;
    const ctrl = event.ctrlKey || event.metaKey, chosen = [...selected].map(byId).filter(Boolean);
    const done = run => { event.preventDefault(); event.stopPropagation(); run(); };
    if (ctrl && event.code === "KeyZ" && !event.shiftKey) return done(undo);
    if (ctrl && event.code === "KeyA") return done(() => { for (const n of board.nodes) selected.add(n.id); paintChoice(); });
    if (ctrl || event.altKey) return;
    if (event.key === " ") { panKey = true; root.classList.add("can-pan"); return event.preventDefault(); }
    if (["Delete", "Backspace"].includes(event.key)) return done(() => { if (chosenWire) removeWire(chosenWire); else if (chosen.length) remove(chosen); });
    if (linking && event.key === "Enter" && view) return done(() => connect(linking.from, view.dataset.id, linking.side && {from_side: linking.side}));
    if (event.key === "Enter" && chosen.length === 1) return done(() => enter(chosen[0]));
    if (["=", "+"].includes(event.key)) return done(() => zoomBy(1.25));
    if (event.key === "-") return done(() => zoomBy(1 / 1.25));
    if (event.key === "0") return done(() => zoomBy(1 / camera.zoom));
    if (event.key === "1") return done(fitAll);
    const step = {ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1]}[event.key];
    if (step) return done(() => {
      const by = event.shiftKey ? 40 : 10;
      if (chosen.length) change(() => { for (const n of chosen) { n.x += step[0] * by; n.y += step[1] * by; } });
      else moveCamera({...camera, x: camera.x - step[0] * 60, y: camera.y - step[1] * 60});
    });
  });
  const letGo = () => { panKey = false; root.classList.remove("can-pan"); };
  root.addEventListener("keyup", event => { if (event.key === " ") letGo(); });
  window.addEventListener("blur", letGo);

  // ---- Связь с остальным окном ----
  async function open() {
    if (isOpen) return;
    before = {id: activeId, panes: chatPanes.filter(pane => pane.id).map(pane => pane.id)};
    isOpen = true;
    shell.toggleAttribute("data-canvas", true);
    root.hidden = false;
    localStorage.setItem(openKey, "true");
    selectRoom(null, {load: false});
    renderRooms();
    paintCamera();
    try {
      const first = !loaded && await load();
      if (!isOpen) return;
      if (first && [...rooms.values()].some(r => isListedRoom(r) && placeable(r))) await recent();
      sync();
      if (!hasCamera) { hasCamera = true; moveCamera(g.fit(extent(), size())); }
      const start = before.id && byRoom(before.id);
      if (start) choose(start.id);
      // Клавиши доски работают сразу, без лишнего щелчка по холсту.
      if (!typing(document.activeElement) && !document.querySelector("dialog[open]")) root.focus({preventScroll: true});
      if (!canvasGuide.seen() && !document.querySelector("dialog[open]")) canvasGuide.open(() => root.focus({preventScroll: true}));
    } catch (error) { say(problem, tr`Доска не открылась: ${errorText(error)}`); }
  }
  /** `target` — чат, который откроется вместо доски. Без него это чат выбранного окна или тот, с которого пришли. */
  function close(target) {
    if (!isOpen) return;
    const chosen = byId(active)?.room;
    canvasReplay.close();
    if (full) setFull(null);
    isOpen = false;
    closeMenu();
    stopFlight();
    clearTimeout(wakeTimer);
    localStorage.removeItem(openKey);
    for (const view of windows.values()) {
      lull(view);
      view.el.remove();
    }
    windows.clear();
    selected.clear();
    active = chosenWire = pillAnchor = linking = toolChat = toolShown = null;
    root.hidden = pill.hidden = true;
    shell.removeAttribute("data-canvas");
    if (target !== undefined) return;
    const id = [chosen, before.id].find(key => rooms.has(key));
    selectRoom(id || [...rooms.values()].find(isListedRoom)?.id || null);
    for (const other of before.panes) {
      const pane = other !== activeId && chatPanes.find(p => !p.id);
      if (pane && rooms.has(other)) { pane.open(other, true); void pane.load(); }
    }
  }
  function openDialog(id) {
    active = id;
    window.mecodeViews.show("chat");
  }
  // Чат удалён. Отменить это нельзя, поэтому в список отмены не попадает.
  function forget(roomId) {
    const n = byRoom(roomId);
    delete words[roomId];
    if (!n) return;
    board.nodes = board.nodes.filter(other => other !== n);
    board.wires = board.wires.filter(w => w.from !== n.id && w.to !== n.id);
    sync();
    save();
  }
  function receive(event) {
    const id = event.room_id || event.room?.id;
    if (event.type === "links_used") return pulse(event.wires);
    if (event.type === "canvas_changed") return void (loaded && event.revision > revision && adopt());
    if (event.type === "room_deleted" || (event.type === "room_updated" && event.room.archived)) return void queueMicrotask(() => forget(id));
    if (event.type === "message" && ["chat", "error", "pair", "persistent"].includes(event.message.kind)) {
      const word = canvasWord(event.message);
      if (word.text || !["pair", "persistent"].includes(word.kind)) words[id] = word;
    }
    // Сначала окно обработает событие само, потом меняются карточки.
    if (isOpen && ["message", "agent_status", "agent_queued", "room_updated"].includes(event.type)) queueMicrotask(() => {
      const affected = new Set([id]);
      for (const wire of board.wires) if (wire.wait && byId(wire.from)?.room === id) {
        const to = byId(wire.to);
        if (to?.room) affected.add(to.room);
      }
      for (const roomId of affected) {
        const n = byRoom(roomId);
        if (n) { refreshWindow(n.id); windows.get(n.id)?.pane?.paintTurn(); }
      }
      // Номер круга, кто работает и сколько потрачено, написано на самом проводе.
      if (event.type === "room_updated" && board.wires.some(w => w.cycle && byId(w.from)?.room === id)) paintWires();
    });
  }
  function sees(roomId) {
    const n = byRoom(roomId);
    if (!isOpen || !n || document.hidden) return false;
    return full ? n.id === full : camera.zoom >= g.liveZoom && g.overlaps(n, g.screen(camera, size()));
  }
  new ResizeObserver(() => {
    if (!isOpen) return;
    if (full) seatWindow(byId(full));
    seatPill();
    wake();
  }).observe(root);

  const api = {
    open, close, forget, receive, sees, blank, show, newChat, current, saveBeforeTurn,
    holds: id => Boolean(id && byRoom(id)),
    /** Показывает целиком чат главного и всех, кто сел под ним. */
    async showTeam(roomId) {
      if (!loaded) await load();
      else await adopt();
      const top = byRoom(roomId);
      if (!isOpen || !top) return;
      sync();
      const team = new Set(board.wires.filter(w => w.role && w.from === top.id).map(w => w.to));
      for (const w of board.wires) if (w.role && team.has(w.from)) team.add(w.to);
      choose(top.id);
      const near = g.fit(extent([top, ...board.nodes.filter(n => team.has(n.id))]), size());
      fly(near);
      return near;
    },
    waits: id => waitText(byRoom(id)),
    isOpen: () => isOpen,
    rooms: () => isOpen ? board.nodes.filter(n => n.kind === "chat").map(n => n.room) : [],
    panes: () => [...windows.values()].map(view => view.pane).filter(Boolean),
    paneFor: id => id && api.panes().find(pane => pane.id === id),
    paneAt: element => api.panes().find(pane => pane.root.contains(element)),
    tick() {
      if (!isOpen) return;
      for (const pane of api.panes()) pane.paintTurn();
      for (const n of board.nodes) if (n.kind === "chat" && (rooms.get(n.room)?.busy?.length || modeState(rooms.get(n.room)))) refreshWindow(n.id);
    },
    // Команда работает в своих чатах, и событий в этом чате нет: что план ждёт человека, видно только по ней самой.
    refreshModes() {
      if (isOpen) for (const n of board.nodes) if (n.kind === "chat" && modeState(rooms.get(n.room))) refreshWindow(n.id);
    },
    // Связь появилась: доска открывается там, где её оставили, спящие ленты просыпаются.
    connected() {
      if (isOpen) return sync();
      if (localStorage.getItem(openKey) === "true" && !window.MECODE_OPEN_ROOM) window.mecodeViews?.show("canvas");
    }
  };
  return api;
})();
