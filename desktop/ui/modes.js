"use strict";
// Режимы «С проверкой», «Команда» и «Автопилот»: то, что у них общее.
// Агенты — карточки, передача работы — провод, как на доске. Полоса с карточками стоит в поле ввода при настройке
// и в карточке хода над ним, итог остаётся карточкой в ленте. Порядок работы ведёт ядро, здесь только показ и выбор.
//
// Каждый режим записывает себя в `modes`: choice, reason, setup, role, start, busy, runs (см. pair.js, team.js, pilot.js).

const modes = {};
const modesKey = "mecode.modes", oldPairRoomsKey = "mecode.pair.rooms";
const modeKeys = {pair: "mecode.pair", team: "mecode.team", autopilot: "mecode.pilot"};
const modeTexts = {
  pair: tr("Один делает, второй проверяет, первый исправляет"),
  team: tr("Большую задачу делят на части и делают одновременно"),
  autopilot: tr("Один агент работает сам, пока не дойдёт до цели")
};

function modeSaved(key, empty) {
  try { return JSON.parse(localStorage.getItem(key)) ?? empty; } catch { return empty; }
}
function modeSave(key, value) {
  try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* выбор не сохранится, работать это не мешает */ }
}

// ---- Режим чата ----
// Выбор хранит сам чат: какой режим, кто что делает и где предел. Ядру он нужен, когда задание приходит по проводу доски.
// Последний выбор каждого режима остаётся в окне (`modeKeys`) и подставляется чатам, где его ещё не настраивали.
let homeMode = null; // чат ещё не создан
const savingModes = new Map(), modeWrites = new Map(); // чат -> выбор, который ядро ещё не сохранило, и очередь записи
// Прежде окно помнило только название режима, а агенты и пределы были общими на все чаты.
const oldModes = new Map(Object.entries(modeSaved(modesKey, null)
  || Object.fromEntries(modeSaved(oldPairRoomsKey, []).map(id => [id, "pair"]))));
function savedMode(id) {
  if (id == null) return homeMode;
  if (savingModes.has(id)) return savingModes.get(id);
  return rooms.get(id)?.mode || (oldModes.has(id) ? {kind: oldModes.get(id)} : null);
}
function modeChoice(id, kind) {
  const own = savedMode(id);
  return {...modeSaved(modeKeys[kind], {}), ...(own?.kind === kind ? own : {})};
}
// Новый выбор ролей или пределов: его получает этот чат, а другие увидят как исходный.
function keepModeChoice(id, kind, choice) {
  modeSave(modeKeys[kind], choice);
  if (savedMode(id)?.kind === kind) setChatMode(id, kind, choice);
}
function setChatMode(id, kind, choice = kind && modes[kind].choice(id)) {
  const value = kind ? {...choice, kind} : null;
  if (id == null) { homeMode = value; return; }
  const before = savedMode(id);
  if (oldModes.delete(id)) modeSave(modesKey, Object.fromEntries(oldModes));
  if (!value && !before) return;
  savingModes.set(id, value);
  modeWrites.set(id, (modeWrites.get(id) || Promise.resolve()).then(async () => {
    if (!savingModes.has(id) || savingModes.get(id) !== value) return; // за это время выбрали другое
    try {
      await request(roomPath(id, "/mode"), "PUT", value);
      if (rooms.has(id)) rooms.get(id).mode = value;
    } catch (error) { showChatError(id, error); }
    if (savingModes.get(id) === value) savingModes.delete(id);
    renderControls();
  }));
}
function moveOldModes() {
  for (const [id, kind] of oldModes) {
    if (!rooms.has(id) || rooms.get(id).mode || !modes[kind]) oldModes.delete(id);
    else if (!modes[kind].reason()) setChatMode(id, kind);
  }
  modeSave(modesKey, Object.fromEntries(oldModes));
}
function forgetChatMode(id) {
  savingModes.delete(id);
  modeWrites.delete(id);
  pilotQueues.delete(id);
}
// Выбранный, но ещё не начатый режим зовёт этого агента. Человек передал чат другому: такой режим позвал бы прежнего снова.
function modeCalls(id, agent) {
  const own = savedMode(id);
  if (!own || !modes[own.kind]) return false;
  const {agent: runner, doer, reviewer, lead, workers = []} = modes[own.kind].choice(id) || {};
  return [runner, doer, reviewer, lead, ...workers].includes(agent);
}
// Режим действует, пока для него хватает агентов.
function chatMode(id) {
  const kind = savedMode(id)?.kind;
  return kind && modes[kind] && !rooms.get(id)?.workflow && !modes[kind].reason() ? kind : "";
}
// Режим, который видно у поля ввода: пока работа идёт, это её режим.
function shownMode(room) {
  return Object.keys(modes).find(key => modes[key].holds?.(room)) || chatMode(room?.id ?? null);
}

// ---- Место, где выбирают режим ----
// Это главное поле ввода, второй чат или окно доски (`SplitChat`). Меню и окно роли одни на всех: их открывает то место, где их позвали.
const mainPlace = {
  get id() { return activeId ?? null; }, get form() { return composer; }, get input() { return draft; }, get panels() { return composer; },
  get modeButton() { return $("chat-mode"); }, get modeSetup() { return $("mode-setup"); }, get agent() { return composerAgent; },
  get modelButton() { return $("model-toggle"); }, get contextButton() { return $("context-toggle"); },
  get toolsButton() { return $("tools-toggle"); }, get planChip() { return $("plan-chip"); },
  get computerChip() { return $("computer-chip"); }, get sendNowButton() { return $("send-now"); },
  get filesList() { return $("draft-files"); },
  get scroll() { return feedScroll; }, get feed() { return feed; },
  nearBottom() { return nearBottom(); }, jumpHistory(seq) { return showHistoryAt(seq); },
  part(key) { return $(key); }
};
function modePlace(id) { return (id ?? null) === mainPlace.id ? mainPlace : paneFor(id) || mainPlace; }
// Сообщение начинает новую работу, а не дополняет идущую.
function modeLauncher(id) {
  const mode = chatMode(id), room = rooms.get(id);
  return mode && !Object.values(modes).some(item => item.holds?.(room)) ? modes[mode] : null;
}
function modeAgents() {
  return messageAgents.filter(id => providerInfo.get(id)?.enabled && !disabledAgentMap[id]);
}

// ---- Карточки и провода ----
const modeTints = ["teal", "violet", "green", "pink", "amber"];
function modeTint(agent) {
  if (agent === "claude" || agent === "codex") return agent;
  const at = messageAgents.filter(id => !["claude", "codex", "acp"].includes(id)).indexOf(agent);
  return at < 0 ? "plain" : modeTints[at % modeTints.length];
}
const modeGlyphs = {check: "M4 5h16v14H4zM7.500 9.500l3 2.500-3 2.500M12.500 14.500h4", crew: "M9 11a3 3 0 1 0 0-6 3 3 0 0 0 0 6M3.500 19a5.500 5.500 0 0 1 11 0M16 5.300a3 3 0 0 1 0 5.400M17.500 14a5.500 5.500 0 0 1 3 5", goal: "M5 4h14v11l-5 5H5zM14 20v-5h5M8.5 8.5h7M8.5 12h4", finish: "M6.5 21V4.5m0 .5h11l-2.5 4 2.5 4h-11"};
function modeSvg(tag, values) {
  const el = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [key, value] of Object.entries(values)) el.setAttribute(key, value);
  return el;
}
function modeMark(agent, tint = modeTint(agent)) {
  const box = node("span", "mode-mark");
  box.setAttribute("aria-hidden", "true");
  box.dataset.tint = tint;
  if (modeGlyphs[agent]) {
    const svg = modeSvg("svg", {viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", "stroke-width": 1.8, "stroke-linecap": "round", "stroke-linejoin": "round"});
    svg.append(modeSvg("path", {d: modeGlyphs[agent]}));
    box.append(svg);
    return box;
  }
  const logo = ["claude", "codex"].includes(agent) && avatar(agent).querySelector("svg");
  if (logo) box.append(logo); else box.textContent = (names[agent] || agent).trim().charAt(0).toUpperCase();
  return box;
}

// card: {key, agent, name, text, state: wait|now|done|warn, badge, open, label, tint}. `open` — что сделать по нажатию.
function modeCard(card) {
  const el = node(card.open ? "button" : "div", "mode-card");
  if (card.open) {
    el.type = "button";
    el.addEventListener("click", () => card.open(el));
    el.setAttribute("aria-haspopup", "dialog");
    el.setAttribute("aria-expanded", "false");
  }
  if (card.label) el.title = card.label;
  el.dataset.key = card.key;
  el.dataset.tint = card.tint || modeTint(card.agent);
  if (card.state) el.dataset.state = card.state;
  const mark = card.open ? node("span", "menu-chevron") : node("span", {now: "mode-spin", done: "mode-tick"}[card.state] || "");
  mark.setAttribute("aria-hidden", "true");
  el.append(modeMark(card.agent, el.dataset.tint), node("strong", "", card.name), mark, node("small", "", card.text));
  // Что агенту можно, видно до запуска. «Полный» выделен цветом.
  if (card.access) {
    const access = node("span", "mode-access", card.access.label);
    access.dataset.level = card.access.level;
    el.append(access);
  }
  if (card.badge) {
    const badge = node("span", "mode-badge");
    if (card.badge.loop) badge.append(icon("reload", 12));
    badge.append(card.badge.text);
    if (card.badge.title) badge.title = card.badge.title;
    el.append(badge);
  }
  return el;
}

function modeWirePath(from, to, room) {
  const middle = box => box.x + box.w / 2;
  if (Math.abs(from.y - to.y) < 8) {
    // Соседи соединяются дугой над верхними кромками, дальний провод проходит выше ближнего.
    const lift = Math.min(room, 14 + Math.abs(middle(to) - middle(from)) * .045), top = from.y - lift * 4 / 3;
    return `M${middle(from)} ${from.y}C${middle(from)} ${top} ${middle(to)} ${top} ${middle(to)} ${to.y}`;
  }
  const down = to.y > from.y, start = down ? from.y + from.h : from.y, end = down ? to.y : to.y + to.h;
  const bend = Math.max(10, Math.abs(end - start) * .55) * (down ? 1 : -1);
  return `M${middle(from)} ${start}C${middle(from)} ${start + bend} ${middle(to)} ${end - bend} ${middle(to)} ${end}`;
}
function drawModeWires(row) {
  const cards = [...row.children].filter(el => el.classList.contains("mode-card"));
  const box = el => ({x: el.offsetLeft, y: el.offsetTop, w: el.offsetWidth, h: el.offsetHeight});
  for (const group of row.querySelectorAll(".mode-wire")) {
    const d = modeWirePath(box(cards[group.dataset.from]), box(cards[group.dataset.to]), 28);
    for (const path of group.children) path.setAttribute("d", d);
  }
}
const modeResize = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(entries => { for (const {target} of entries) drawModeWires(target); });

// Свет бежит по проводу один раз, когда работу действительно передали.
function lightModeWire(group) {
  if (typeof uiMotion === "undefined" || !uiMotion.enabled()) return;
  const shape = group.firstElementChild?.getAttribute("d");
  if (!shape) return;
  const spark = modeSvg("circle", {r: 4.5, class: "mode-spark"});
  spark.style.offsetPath = `path("${shape}")`;
  group.append(spark);
  spark.animate([{offsetDistance: "0%", opacity: 0}, {opacity: 1, offset: .14}, {opacity: 1, offset: .84}, {offsetDistance: "100%", opacity: 0}],
    {duration: 1000, easing: "cubic-bezier(.45,.05,.3,1)"}).onfinish = () => spark.remove();
}

function modeBoard() {
  const board = node("div", "mode-board"), row = node("div", "mode-row");
  board.append(row);
  return board;
}
// Пока состав и состояния прежние, меняется только подпись: кружок крутится без рывков, фокус остаётся на месте.
function paintModeBoard(board, cards, wires) {
  const row = board.firstElementChild;
  const shape = JSON.stringify([cards.map(c => [c.key, c.agent, c.name, c.state, c.badge?.text, Boolean(c.open), c.tint, c.access?.label]), wires]);
  if (row.dataset.shape !== shape) {
    const before = row.states || {}, focused = row.contains(document.activeElement) ? document.activeElement.dataset.key : null;
    row.dataset.shape = shape;
    row.states = Object.fromEntries(cards.map(c => [c.key, c.state]));
    row.style.setProperty("--n", cards.length);
    row.classList.toggle("is-long", cards.length > 3);
    const lines = modeSvg("svg", {class: "mode-wires", "aria-hidden": "true"});
    for (const wire of wires) {
      const group = modeSvg("g", {class: "mode-wire", "data-from": wire.from, "data-to": wire.to, "data-state": wire.wait ? "wait" : "done",
        "data-tint": cards[wire.from].tint || modeTint(cards[wire.from].agent)});
      group.append(modeSvg("path", {class: "mode-glow"}), modeSvg("path", {class: "mode-line"}));
      lines.append(group);
    }
    row.replaceChildren(lines, ...cards.map(modeCard));
    if (focused) row.querySelector(`.mode-card[data-key="${focused}"]`)?.focus({preventScroll: true});
    modeResize?.observe(row);
    drawModeWires(row);
    for (const group of lines.children) {
      const to = cards[group.dataset.to];
      if (to.state === "now" && before[to.key] && before[to.key] !== "now") lightModeWire(group);
    }
  }
  const texts = row.querySelectorAll(".mode-card > small");
  cards.forEach((card, i) => { if (texts[i].textContent !== card.text) texts[i].textContent = card.text; });
}

// Предел работы: обычный список, оформленный как подпись.
function modeLimit(key, label, options, value, change) {
  const known = options.some(([id]) => String(id) === String(value));
  const input = settingsSelect(known ? options.map(([id, text]) => [String(id), text]) : [[String(value), String(value)], ...options.map(([id, text]) => [String(id), text])], String(value));
  input.className = "mode-limit";
  input.dataset.key = key;
  input.setAttribute("aria-label", label);
  input.title = label;
  input.addEventListener("change", () => change(input.value));
  return input;
}
// Сколько токенов можно потратить на одну работу. 0 — без предела.
const modeBudgets = [0, 200000, 500000, 1000000, 3000000, 10000000];
function modeBudget(value, change) {
  return modeLimit("tokens", tr("Предел токенов"), modeBudgets.map(n => [n, n ? tr`До ${tokenNumber.format(n)} токенов` : tr("Без предела токенов")]), value || 0, n => change(Number(n)));
}

// ---- Доступ агента для его роли ----
// need: read — открыть файлы, edits — менять их, run — ещё и запускать проверки.
function modeGap(room, agent, need) {
  if (!room) return null;
  const now = effectivePermission(composerAgentSettings(room, agent), room, agent), name = names[agent] || agent;
  const allowed = availablePermissions(agent, room);
  const offer = (text, label, access) => ({text, agent, ...(allowed.includes(access) ? {label, access} : {})});
  if (now === "text") return offer(tr`${name} не видит файлы проекта.`, tr("Разрешить правки"), "edits");
  if (need !== "read" && now === "read") return offer(tr`${name} только читает файлы.`, tr("Разрешить правки"), "edits");
  // Codex запускает команды в песочнице и так, Claude без «Автопроверки» каждый раз просит разрешения.
  if (need === "run" && now === "edits" && agent === "claude") return offer(tr`${name} не сможет запускать команды и проверки.`, tr("Разрешить команды"), "auto");
  return null;
}
async function setModeAccess(roomId, agent, access) {
  if (access === "full" && !await confirmChatAction(tr("Полный доступ?"), tr`${names[agent] || agent} сможет выполнять любые команды, в том числе за пределами папки проекта.`, tr("Разрешить"))) return renderControls();
  await persistPermission(roomId, agent, composerAgentSettings(rooms.get(roomId), agent), access, () => true);
}

// ---- Настройка в поле ввода ----
let modeRole = null; // открытая карточка роли
function modeRoleCard() { return modeRole && composerPlace.modeSetup.querySelector(`.mode-card[data-key="${modeRole}"]`); }
async function openModeRole(key, place) {
  // Настройки агента хранит чат, поэтому на новом экране он сначала создаётся.
  const id = place.id || await createQuickChat(newChatWorkspace || defaultWorkspace, null, {fromComposer: true});
  if (!id || place.id !== id) return;
  if (composerPanel === "mode-role" && composerPlace === place && modeRole === key) return closeComposerPopover(true);
  closeComposerPopover();
  modeRole = key;
  showComposerPopover("mode-role", place);
}

function renderModes(place) {
  if (oldModes.size && connected) moveOldModes();
  renderAutoOffer(place);
  renderReturnOffer(place);
  renderPaceOffer(place);
  renderComputerAsk(place);
  const room = rooms.get(place.id), mode = room || place === mainPlace ? shownMode(room) : "";
  const held = Object.values(modes).find(item => item.holds?.(room)), holding = Boolean(held), choosing = composerPanel === "mode-role" && composerPlace === place;
  if (place === mainPlace) for (const option of $("chat-mode-menu").querySelectorAll("[data-mode]")) {
    const item = modes[option.dataset.mode];
    if (!item) continue;
    const reason = item.reason();
    option.classList.toggle("is-off", Boolean(reason));
    option.setAttribute("aria-disabled", String(Boolean(reason)));
    writeText(option.querySelector("small"), reason || modeTexts[option.dataset.mode]);
  }
  place.form.classList.toggle("has-mode", Boolean(mode) && !held?.apart);
  const box = place.modeSetup, view = mode && !holding ? modes[mode].setup(room, place.id) : null;
  box.hidden = !view;
  if (!view) {
    if (choosing) closeComposerPopover();
    box.dataset.shape = "";
    box.replaceChildren();
  } else paintModeSetup(box, room, view, place);
  if (view && choosing) renderModeRole();
  // Обычная подсказка поля ввода возвращается вместе с обычным режимом.
  const input = place.input;
  input.dataset.plain ??= input.placeholder;
  const hint = (holding ? modes[mode].hint?.(room) : view?.placeholder) || input.dataset.plain;
  if (input.placeholder !== hint) input.placeholder = hint;
}
// view: {cards, wires, text, gap, limits, extra, placeholder}
function paintModeSetup(box, room, view, place) {
  let board = box.querySelector(".mode-board");
  if (!board) {
    board = modeBoard();
    box.replaceChildren(board, node("div", "mode-foot"));
  }
  paintModeBoard(board, view.cards.map(card => card.role ? {...card, open: () => void openModeRole(card.key, place)} : card), view.wires);
  const opened = composerPanel === "mode-role" && composerPlace === place ? modeRole : null;
  for (const card of board.querySelectorAll("button.mode-card")) {
    card.disabled = !connected;
    card.setAttribute("aria-expanded", String(card.dataset.key === opened));
  }
  const shape = JSON.stringify([view.text, view.gap, view.limits.map(input => [input.dataset.key, input.value]), view.extra?.shape, connected, room?.id]);
  if (box.dataset.shape === shape) return;
  box.dataset.shape = shape;
  const foot = box.lastElementChild, focused = foot.contains(document.activeElement) ? document.activeElement.dataset.key : null;
  const parts = [node("p", "", view.text)];
  if (view.gap) {
    const warn = node("p", "mode-gap", view.gap.text);
    if (view.gap.label) {
      const fix = node("button", "", view.gap.label);
      fix.type = "button";
      fix.dataset.key = "gap";
      fix.addEventListener("click", async () => {
        fix.disabled = true;
        try { await (view.gap.run ? view.gap.run() : setModeAccess(room.id, view.gap.agent, view.gap.access)); }
        catch (error) { showChatError(room.id, error); renderControls(); }
      });
      warn.append(" ", fix);
    }
    parts.push(warn);
  }
  const limits = node("div", "mode-limits");
  limits.append(...view.limits);
  if (view.extra?.toggle) limits.append(view.extra.toggle);
  parts.push(limits);
  if (view.extra?.body) parts.push(view.extra.body);
  foot.replaceChildren(...parts);
  if (focused) foot.querySelector(`[data-key="${focused}"]`)?.focus({preventScroll: true});
}

// Окно роли: кто это будет, на какой модели и с каким доступом.
function renderModeRole() {
  const panel = $("composer-role-panel"), room = rooms.get(composerPlace.id), role = modes[shownMode(room)]?.role(modeRole, room);
  if (!room || !role) return closeComposerPopover();
  const focused = panel.contains(document.activeElement) ? document.activeElement.dataset.key : null;
  const title = node("h2", "section-label", role.title);
  title.id = "mode-role-title";
  const list = node("div", "mode-agents");
  list.setAttribute("role", "group");
  list.setAttribute("aria-labelledby", title.id);
  for (const id of modeAgents()) {
    const why = role.refuse?.(id) || "";
    const button = node("button", "mode-agent");
    button.type = "button";
    button.dataset.key = "agent-" + id;
    button.disabled = Boolean(why);
    button.setAttribute("aria-pressed", String(id === role.agent));
    button.append(modeMark(id), node("strong", "", names[id] || id));
    if (why) button.append(node("small", "", why));
    button.addEventListener("click", () => { role.pick(id); renderControls(); });
    list.append(button);
  }
  const parts = [title, list, ...modeAgentFields(room, role.agent, role.access), ...(role.fields?.() || [])];
  if (role.note) parts.push(node("p", "mode-role-note", role.note));
  panel.replaceChildren(...parts);
  if (focused) panel.querySelector(`[data-key="${focused}"]`)?.focus({preventScroll: true});
}
function modeField(room, key, label, options, value, change) {
  const row = node("label", "mode-field"), input = settingsSelect(options, value);
  input.dataset.key = key;
  input.disabled = !connected || options.length < 2;
  input.addEventListener("change", async () => {
    input.disabled = true;
    try { await change(input.value); }
    catch (error) { showChatError(room.id, error); renderControls(); }
  });
  row.append(node("span", "", label), input);
  return row;
}
function modeAgentFields(room, agent, access) {
  const settings = composerAgentSettings(room, agent), provider = providerInfo.get(agent);
  if (!settings) return [];
  const field = (...args) => modeField(room, ...args);
  const save = values => persistAgent(room.id, agent, {...settings, ...values});
  const fields = [];
  if (provider?.capabilities.models ?? agents.includes(agent)) {
    const entries = modelEntries(agent, room.id).map(entry => [entry.id, entry.name || entry.id]);
    if (!provider?.visible_models && !entries.some(([id]) => id === "")) entries.unshift(["", tr("По умолчанию")]);
    if (!entries.some(([id]) => id === (settings.model || ""))) entries.push([settings.model || "", settings.model || tr("По умолчанию")]);
    fields.push(field("model", tr("Модель"), entries, settings.model || "", model => save({model, effort: "", fast: false})));
    const levels = regularEfforts(modelEntry(agent, settings.model || "", room.id));
    if (levels.length > 1) fields.push(field("effort", tr("Рассуждение"), levels.map(level => [level, level ? effortLabels[level] || level : tr("Авто")]),
      levels.includes(settings.effort || "") ? settings.effort || "" : "", effort => save({effort})));
    if (!provider?.visible_models && !modelCatalog?.[agent]) void loadModels().then(() => { if (composerPanel === "mode-role") renderModeRole(); }).catch(() => {});
  }
  if (access) {
    const now = effectivePermission(settings, room, agent);
    const levels = availablePermissions(agent, room).filter(level => access === "any" || level !== "read");
    if (!levels.includes(now)) levels.unshift(now);
    fields.push(field("access", tr("Доступ"), levels.map(level => [level, permissionLabel(agent, level)]), now, level => setModeAccess(room.id, agent, level)));
  }
  return fields;
}

// ---- Ход работы над полем ввода ----
// view: {key, title, since, until, buttons: [{id, label, main, run}], cards, wires, facts, body: {shape, build}, more}
const modeOpenTurns = new Set(); // чьи подробные шаги раскрыты
// Та же карточка стоит во втором чате и в окне доски. Подробные шаги агента показывает только главный чат.
function renderModeRuns(room, box = $("mode-run")) {
  const views = room && connected ? Object.values(modes).flatMap(item => item.runs(room)) : [];
  if (views.some(view => view.since && !view.until)) scheduleTurnClock();
  if (box.id !== "mode-run") for (const view of views) if (!view.more?.anywhere) view.more = null;
  box.hidden = !views.length;
  const known = new Map([...box.children].map(el => [el.dataset.key, el]));
  for (const view of views) {
    let card = known.get(view.key);
    if (!card) {
      card = node("section", "mode-run");
      card.dataset.key = view.key;
      const head = node("div", "mode-head"), body = node("div", "mode-body"), foot = node("div", "mode-foot");
      head.append(node("h3"), node("time"), node("div", "mode-buttons"));
      foot.append(node("p", "mode-facts"));
      card.append(head, modeBoard(), body, foot);
      box.append(card);
    }
    known.delete(view.key);
    paintModeRun(card, view, room);
  }
  for (const card of known.values()) card.remove();
}
function modeButton(item, roomId, cls = "") {
  const button = node("button", cls + (item.main ? " is-main" : ""), item.label);
  button.type = "button";
  button.dataset.key = item.id;
  if (item.title) button.title = item.title;
  if (item.pressed !== undefined) button.setAttribute("aria-expanded", String(item.pressed));
  button.addEventListener("click", async () => {
    button.disabled = true;
    try { await item.run(); }
    catch (error) { showChatError(roomId, error); }
    finally { button.disabled = false; renderControls(); }
  });
  return button;
}
function paintModeRun(card, view, room) {
  const [head, board, body, foot] = card.children, [title, time, buttons] = head.children;
  if (title.textContent !== view.title) title.textContent = view.title;
  card.setAttribute("aria-label", view.title);
  card.dataset.state = view.state || "";
  const took = view.since ? formatElapsed(Math.max(0, (view.until || Date.now()) - view.since)) : "";
  if (time.textContent !== took) time.textContent = took;
  const shape = JSON.stringify(view.buttons.map(item => [item.id, item.label, item.main]));
  if (buttons.dataset.shape !== shape) {
    buttons.dataset.shape = shape;
    const focused = buttons.contains(document.activeElement) ? document.activeElement.dataset.key : null;
    buttons.replaceChildren(...view.buttons.map(item => modeButton(item, room.id)));
    if (focused) buttons.querySelector(`[data-key="${focused}"]`)?.focus({preventScroll: true});
  }
  board.hidden = !view.cards.length;
  if (view.cards.length) paintModeBoard(board, view.cards, view.wires);
  body.hidden = !view.body;
  if (body.dataset.shape !== (view.body?.shape || "")) {
    body.dataset.shape = view.body?.shape || "";
    body.replaceChildren(...(view.body ? [view.body.build()].flat() : []));
  }
  const facts = foot.firstElementChild;
  if (facts.textContent !== view.facts) facts.textContent = view.facts;
  const more = foot.querySelector(".mode-more"), wanted = view.more ? view.more.label : "";
  if ((more?.textContent || "") !== wanted) {
    more?.remove();
    if (view.more) foot.append(modeButton({id: "more", ...view.more}, room.id, "mode-more"));
  }
}
// Одной строкой для списка чатов и доски: что делает режим и ждёт ли он человека.
function modeState(room) {
  const view = room && connected ? Object.values(modes).flatMap(item => item.runs(room)).find(item => item.cards.length) : null;
  return view ? {title: view.title, asks: view.state === "ask"} : null;
}
// Что агент делает прямо сейчас, одной строкой.
function modeAction(room, agent) {
  if (!room?.busy?.includes(agent)) return room?.queued?.includes(agent) ? tr("ждёт очереди") : tr("начинает");
  const state = liveTurn(room, agent), files = state.kind === "file" ? activityFileNames(state.detail) : [];
  // На карточке места мало: имя файла важнее общих слов.
  if (files.length) {
    const name = files[0] + (files.length > 1 ? tr` и ещё ${files.length - 1}` : "");
    return state.read ? tr`Читает ${name}` : tr`Правит ${name}`;
  }
  return [state.label, state.context].filter(Boolean).join(" · ");
}
// С заглавной буквы, но имя файла или программы в начале строки не трогаем.
function modeSentence(text) {
  return /^\p{Ll}+(?:-\p{Ll}+)*[,:;]?(?:\s|$)/u.test(text) ? text.charAt(0).toLocaleUpperCase(uiLocale) + text.slice(1) : text;
}
// «Подробнее»: обычная карточка хода со всеми шагами агента.
function modeTurnToggle(room, agent) {
  const id = room.id + "/" + agent, open = modeOpenTurns.has(id);
  return {label: open ? tr("Скрыть шаги") : tr("Шаги агента"), pressed: open, run: () => {
    if (open) modeOpenTurns.delete(id); else modeOpenTurns.add(id);
    refreshLiveTurns();
  }};
}
// Ход, который уже виден в карточке режима, второй раз не показываем.
function modeCoversTurn(source, room, agent) {
  if (modeOpenTurns.has(room.id + "/" + agent)) return false;
  return Object.values(modes).some(item => item.covers?.(source, room, agent));
}

// ---- Итог в ленте ----
function modeFile(roomId, path, label = String(path).split("/").at(-1), show = null) {
  const open = node("button", "mode-file", label);
  open.type = "button";
  open.title = tr`Открыть ${path}`;
  open.addEventListener("click", () => show ? show(path) : openInViewer(String(path).replace(/:\d+(?:[-:]\d+)?$/, ""), null, roomId));
  return open;
}
function modeSpent(tokens, estimated = false) {
  return tokens ? (estimated ? "≈ " : "") + tr`${tokenNumber.format(tokens)} токенов` : "";
}
function modeDuration(seconds) {
  if (seconds == null) return "";
  const minutes = Math.round(seconds / 60), hours = Math.floor(minutes / 60);
  return hours ? tr`${hours} ч ${minutes % 60} мин` : minutes ? tr`${minutes} мин` : tr`${seconds} с`;
}
// view: {state: ok|open|stopped, title, facts: [], crew: [], text, rows: [{state, text, note, file}], more, files, actions}
function modeResult(roomId, view) {
  const card = node("section", "mode-result"), head = node("header"), crew = node("div", "mode-crew");
  card.dataset.state = view.state;
  card.setAttribute("aria-label", view.title);
  crew.append(...[...new Set(view.crew)].map(agent => modeMark(agent)));
  const seal = node("span", "mode-seal");
  seal.setAttribute("aria-hidden", "true");
  head.append(seal, node("h3", "", view.title), crew, node("small", "mode-facts", view.facts.filter(Boolean).join(" · ")));
  card.append(head);
  if (view.text) card.append(node("p", "", view.text));
  const list = rows => {
    const ul = node("ul", "mode-list");
    for (const row of rows) {
      const li = node("li"), box = node("div"), dot = node("i");
      li.dataset.state = row.state || "done";
      dot.setAttribute("role", "img");
      dot.setAttribute("aria-label", row.label || {open: tr("Осталось"), dropped: tr("Снято")}[row.state] || tr("Готово"));
      box.append(node("span", "", row.text));
      if (row.note) box.append(node("small", "", row.note));
      if (row.file) box.append(modeFile(roomId, row.file, row.file));
      li.append(dot, box);
      ul.append(li);
    }
    return ul;
  };
  if (view.rows?.length) card.append(list(view.rows));
  if (view.more?.rows.length) {
    const box = node("details", "mode-rest");
    box.append(node("summary", "fold", view.more.label), list(view.more.rows));
    card.append(box);
  }
  if (view.files?.length) {
    const box = node("div", "mode-files"), count = view.files.length;
    box.append(node("span", "", tr`Изменено: ${`${count} ${tr.count(count, "файл|файла|файлов")}`}`), ...view.files.slice(0, 6).map(path => modeFile(view.filesRoom || roomId, path, undefined, view.openFile)));
    if (count > 6) box.append(node("span", "", tr`и ещё ${count - 6}`));
    card.append(box);
  }
  if (view.body) card.append(...[view.body()].flat());
  if (view.actions?.length) {
    const box = node("div", "mode-actions");
    box.append(...view.actions.map(item => modeButton(item, roomId)));
    card.append(box);
  }
  return card;
}
// Изменения рабочей папки открываются в панели справа.
function modeShowChanges(roomId) {
  return {id: "changes", label: tr("Посмотреть изменения"), run: () => {
    // На доске инструменты справа показывают выбранное окно: уходить с неё незачем.
    if (roomId !== toolRoom()) window.mecodeCanvas?.paneFor(roomId) ? window.mecodeCanvas.show(roomId) : selectRoom(roomId);
    setPanelVisibility($("inspector"), true, $("inspector-toggle"));
    selectPanel("changes");
  }};
}
// Задача или цель, которую человек дал режиму: в ленте это обычное его сообщение.
function isModeTask(message) {
  return message.author === "user" && (message.kind === "pair" || message.kind === "persistent");
}

// Что итог режима говорит уведомлениям и списку чатов: состояние и заголовок карточки.
function modeResultState(message) {
  const pair = message.kind === "pair" && pairResult(message.text), pilot = message.kind === "persistent" && pilotResult(message.text);
  return pair ? pairTitle(pair)[0] : pilot ? pilotTitle(pilot)[0] : "";
}
function modeResultTitle(message) {
  const pair = message.kind === "pair" && pairResult(message.text), pilot = message.kind === "persistent" && pilotResult(message.text);
  return pair ? pairTitle(pair)[1] : pilot ? pilotTitle(pilot)[1] : "";
}

async function pickChatMode(mode, place = mainPlace) {
  closeComposerPopover(true);
  if (Object.values(modes).some(item => item.holds?.(rooms.get(place.id)))) return;
  const reason = modes[mode]?.reason();
  if (reason) return openSettings("providers");
  setChatMode(place.id, mode);
  renderControls();
  place.input.focus({preventScroll: true});
}
