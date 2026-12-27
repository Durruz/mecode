"use strict";
// «Сделать и проверить»: один агент делает, второй проверяет без права менять файлы, первый исправляет.
// Порядок ведёт ядро (hub/pair.rs). Здесь выбор агентов, ход работы и итог.

const pairChoiceKey = "mecode.pair", pairRoomsKey = "mecode.pair.rooms";
const pairReviewers = ["claude", "codex"]; // только они соблюдают запрет на правки

function pairSaved(key, empty) {
  try { return JSON.parse(localStorage.getItem(key)) || empty; } catch { return empty; }
}
// Чаты, где включён режим «С проверкой». `null` — ещё не созданный чат.
const pairRooms = new Set(pairSaved(pairRoomsKey, []));
function setPairMode(id, on) {
  if (on) pairRooms.add(id); else pairRooms.delete(id);
  localStorage.setItem(pairRoomsKey, JSON.stringify([...pairRooms].filter(Boolean)));
}

// Кто делает и кто проверяет. Сохранённый выбор действует, пока оба агента включены.
function pairSetup(enabled, saved = {}, preferred = "") {
  const doer = [saved.doer, preferred, "claude", ...enabled].find(id => enabled.includes(id));
  const reviewer = [saved.reviewer, ...pairReviewers].find(id => id !== doer && pairReviewers.includes(id) && enabled.includes(id));
  if (!doer || !reviewer) return null;
  return {doer, reviewer, max_rounds: [1, 2, 3].includes(saved.max_rounds) ? saved.max_rounds : 2};
}
function pairEnabled() { return messageAgents.filter(id => providerInfo.get(id)?.enabled && !disabledAgentMap[id]); }
function pairChoice() { return pairSetup(pairEnabled(), pairSaved(pairChoiceKey, {}), composerAgent); }
function pairMode(id) { return pairRooms.has(id) && !rooms.get(id)?.workflow && Boolean(pairChoice()); }
function pairRunning(room) { return Boolean(room?.pair) && !["done", "stopped"].includes(room.pair.stage); }

function renderPairControls(room) {
  const on = pairMode(activeId), choice = pairChoice();
  composer.classList.toggle("is-pair", on);
  const option = $("chat-mode-menu").querySelector('[data-mode="pair"]');
  option.disabled = !choice;
  option.title = choice ? tr("Один агент делает, второй проверяет, первый исправляет") : tr("Нужны два включённых агента: Claude и Codex");
  const chip = $("pair-setup");
  chip.hidden = !on;
  if (on) {
    $("pair-setup-text").textContent = tr`${names[choice.doer]} делает, ${names[choice.reviewer]} проверяет`;
    chip.title = tr`Кто делает и кто проверяет. Не больше ${`${choice.max_rounds} ${tr.count(choice.max_rounds, "проверки|проверок|проверок")}`}`;
    chip.disabled = !connected;
  } else if (composerPanel === "pair-setup") closeComposerPopover();
  renderPairProgress(room);
}

function renderPairPanel() {
  const choice = pairChoice();
  if (!choice) return;
  const change = values => {
    const next = {...pairChoice(), ...values};
    // Выбрали того же агента на вторую роль: меняем их местами.
    if (next.doer === next.reviewer) {
      if (values.doer) next.reviewer = choice.doer; else next.doer = choice.reviewer;
    }
    localStorage.setItem(pairChoiceKey, JSON.stringify(next));
    renderControls();
    renderPairPanel();
  };
  const select = (label, options, value, save) => {
    const row = node("label", "pair-field");
    const input = settingsSelect(options, value);
    input.addEventListener("change", () => save(input.value));
    row.append(node("span", "", label), input);
    return row;
  };
  const enabled = pairEnabled();
  const focused = [...$("pair-fields").querySelectorAll("select")].indexOf(document.activeElement);
  $("pair-fields").replaceChildren(
    select(tr("Делает"), enabled.map(id => [id, names[id]]), choice.doer, doer => change({doer})),
    select(tr("Проверяет"), enabled.filter(id => pairReviewers.includes(id)).map(id => [id, names[id]]), choice.reviewer, reviewer => change({reviewer})),
    select(tr("Проверок не больше"), [1, 2, 3].map(n => [String(n), String(n)]), String(choice.max_rounds), n => change({max_rounds: Number(n)})));
  if (focused >= 0) $("pair-fields").querySelectorAll("select")[focused].focus();
  const most = choice.max_rounds * 2;
  $("pair-cost").textContent = tr`На одну задачу уйдёт от 2 до ${`${most} ${tr.count(most, "ответа|ответов|ответов")}`} агентов. Если замечаний нет, работа закончится после первой проверки.`;
}

// Полоса над полем ввода: чей сейчас ход.
function pairSteps(run) {
  const stage = {working: 0, reviewing: 1, fixing: 2}[run.stage];
  return [[run.doer, tr("делает")], [run.reviewer, tr("проверяет")], [run.doer, tr("исправляет")]]
    .map(([agent, verb], index) => ({agent, verb, now: index === stage, done: index < stage || run.round > 1 && index === 2 && stage === 1}));
}
function renderPairProgress(room) {
  const bar = $("pair-progress"), run = room?.pair;
  bar.hidden = !pairRunning(room);
  if (bar.hidden) return;
  const signature = [room.id, run.id, run.stage, run.round].join("/");
  if (bar.dataset.state === signature) return;
  bar.dataset.state = signature;
  const list = node("ol");
  for (const step of pairSteps(run)) {
    const item = node("li", step.now ? "is-now" : step.done ? "is-done" : "", `${names[step.agent] || step.agent} ${step.verb}`);
    if (step.now) item.setAttribute("aria-current", "step");
    list.append(item);
  }
  bar.replaceChildren(list, node("span", "pair-round", tr`Проверка ${Math.max(run.round, 1)} из ${run.max_rounds}`));
  bar.title = tr("Сообщение дополнит текущий ход. «Стоп» остановит обоих агентов.");
}

// Служебный блок в конце ответа: в ленте вместо JSON виден список.
function splitPairBlock(text) {
  const match = /(?:^|\n)```mecode-(review|fixes)[ \t]*\r?\n([\s\S]*?)(?:\r?\n```[ \t]*\s*$|$)/.exec(String(text || ""));
  if (!match) return {text};
  try {
    const data = JSON.parse(match[2]);
    const items = match[1] === "review" ? data.findings : data.items;
    if (!Array.isArray(items)) return {text};
    return {text: text.slice(0, match.index).trimEnd(), kind: match[1], items};
  } catch { return {text}; }
}
// Во время печати блок ещё не закончен: прячем его целиком.
function hidePairBlock(output) { return output.replace(/(?:^|\n)```mecode-(?:review|fixes)\b[\s\S]*$/, "").trimEnd(); }

function pairFinding(roomId, {file, text}, note = "") {
  const item = node("li");
  if (file) {
    const open = node("button", "pair-file", String(file));
    open.type = "button";
    open.title = tr("Открыть файл");
    open.addEventListener("click", () => openInViewer(String(file).replace(/:\d+(?:[-:]\d+)?$/, ""), null, roomId));
    item.append(open);
  }
  item.append(node("span", "", String(text ?? "")));
  if (note) item.append(node("small", "", note));
  return item;
}
function pairBlockNode(block, roomId) {
  const box = node("div", "pair-list");
  if (block.kind === "review") {
    box.append(node("strong", "", block.items.length ? `${block.items.length} ${tr.count(block.items.length, "замечание|замечания|замечаний")}` : tr("Замечаний нет")));
    if (block.items.length) {
      const list = node("ol");
      for (const item of block.items) list.append(pairFinding(roomId, typeof item === "string" ? {text: item} : item));
      box.append(list);
    }
    return box;
  }
  const argued = block.items.filter(item => item?.status === "disputed");
  const fixed = block.items.length - argued.length;
  box.append(node("strong", "", [fixed && tr`Исправлено: ${fixed}`, argued.length && tr`Не согласен: ${argued.length}`].filter(Boolean).join(" · ") || tr("Исправлений нет")));
  if (argued.length) {
    const list = node("ul");
    for (const item of argued) list.append(node("li", "", tr`Замечание ${item.n}: ${item.note || tr("без объяснения")}`));
    box.append(list);
  }
  return box;
}

function pairResult(text) {
  const match = /\n```mecode-pair\r?\n([\s\S]*?)\r?\n```\s*$/.exec(String(text || ""));
  if (!match) return null;
  try { return {head: text.slice(0, match.index).trim(), ...JSON.parse(match[1])}; } catch { return null; }
}
function pairTitle(result) {
  const open = result.findings.filter(item => item.state === "open").length;
  if (result.stopped) return ["stopped", tr("Проверка остановлена")];
  if (result.reason) return ["open", tr("Проверка неполная")];
  if (open) return ["open", tr`Осталось исправить: ${open}`];
  return ["ok", result.findings.length ? tr("Проверено, замечания исправлены") : tr("Проверено, замечаний нет")];
}
function pairFacts(result) {
  const minutes = Math.round((result.seconds || 0) / 60);
  return [tr`${names[result.doer] || result.doer} делал, ${names[result.reviewer] || result.reviewer} проверял`,
    result.rounds && `${result.rounds} ${tr.count(result.rounds, "проверка|проверки|проверок")}`,
    result.seconds != null && (minutes ? tr`${minutes} мин` : tr`${result.seconds} с`),
    result.spent && tr`${tokenNumber.format(result.spent)} ток.`].filter(Boolean).join(" · ");
}

function pairMessageNode(message) {
  const result = pairResult(message.text);
  if (!result) {
    // Просьба агенту: в ленте достаточно строки, что началось.
    const step = /<mecode_(review|fix) round="(\d+)" of="(\d+)">/.exec(message.text || "");
    return node("div", "context-clear pair-divider", !step ? tr("Проверка работы")
      : step[1] === "review" ? tr`Проверка ${step[2]} из ${step[3]}` : tr("Исправление замечаний"));
  }
  const roomId = message.room_id || activeId;
  const [state, title] = pairTitle(result);
  const card = node("section", "pair-card");
  card.dataset.state = state;
  card.setAttribute("aria-label", title);
  card.append(node("strong", "pair-title", title), node("small", "pair-facts", pairFacts(result)));
  if (result.reason) card.append(node("p", "", trCore(result.reason)));
  const by = value => result.findings.filter(item => item.state === value);
  const group = (label, items, note, closed = false) => {
    if (!items.length) return;
    const box = node(closed ? "details" : "div", "pair-group");
    const list = node("ul");
    for (const item of items) list.append(pairFinding(roomId, item, note(item)));
    box.append(node(closed ? "summary" : "h4", "", `${label} · ${items.length}`), list);
    card.append(box);
  };
  const doer = names[result.doer] || result.doer;
  const objection = item => item.note ? `${doer}: ${item.note}` : "";
  group(tr("Не исправлено"), by("open"), objection);
  group(tr("Есть возражение, проверить не успели"), by("disputed"), objection);
  group(tr("Исправлено"), by("fixed"), () => "", true);
  group(tr("Снято после возражения"), by("dropped"), objection, true);
  const files = result.files || [];
  if (files.length) {
    const box = node("div", "pair-files");
    box.append(node("span", "", `${files.length} ${tr.count(files.length, "файл изменён|файла изменено|файлов изменено")}`));
    for (const file of files.slice(0, 8)) {
      const open = node("button", "pair-file", file.split("/").at(-1));
      open.type = "button";
      open.title = file;
      open.addEventListener("click", () => openInViewer(file, null, roomId));
      box.append(open);
    }
    if (files.length > 8) box.append(node("span", "", tr`и ещё ${files.length - 8}`));
    card.append(box);
  } else if (!result.stopped) card.append(node("p", "", tr("Файлы не менялись.")));
  const actions = node("div", "pair-actions");
  const action = (label, run) => {
    const button = node("button", "bb-button", label);
    button.type = "button";
    button.addEventListener("click", async () => {
      button.disabled = true;
      try { await run(); } catch (error) { showChatError(roomId, error); }
      finally { button.disabled = false; }
    });
    actions.append(button);
  };
  const left = [...by("open"), ...by("disputed")];
  if (left.length) action(tr("Исправить остальное"), () => request(roomPath(roomId, "/pair"), "POST", {
    doer: result.doer, reviewer: result.reviewer, max_rounds: pairChoice()?.max_rounds || 2,
    task: tr("Исправь оставшиеся замечания проверки:\n") + left.map(item => `- ${item.file ? item.file + ": " : ""}${item.text}`).join("\n")
  }));
  if (result.reason && !result.stopped) action(tr("Проверить ещё раз"), () => request(roomPath(roomId, "/messages"), "POST", {
    text: tr`@${providerInfo.get(result.reviewer)?.alias || result.reviewer} проверь последнюю выполненную задачу ещё раз и открой изменённые файлы. Ничего не исправляй.`, read_only: true
  }));
  if (files.length) action(tr("Посмотреть изменения"), () => {
    if (roomId !== activeId) selectRoom(roomId);
    setPanelVisibility($("inspector"), true, $("inspector-toggle"));
    selectPanel("changes");
  });
  if (actions.children.length) card.append(actions);
  return card;
}
