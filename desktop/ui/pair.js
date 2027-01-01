"use strict";
// «С проверкой»: один агент делает, второй проверяет без права менять файлы, первый исправляет.
// Порядок ведёт ядро (hub/pair.rs). Здесь выбор агентов, ход работы и итог.

// Проверять могут те, кому Mecode умеет запретить правки: Claude, Codex и модели через API.
function pairCanReview(id) {
  const provider = providerInfo.get(id);
  return id === "claude" || id === "codex" || Boolean(provider?.chat_api || provider?.claude_api);
}
// Кто делает и кто проверяет. Сохранённый выбор действует, пока оба агента включены.
function pairSetup(enabled, saved = {}, preferred = "") {
  const doer = [saved.doer, preferred, "claude", ...enabled].find(id => enabled.includes(id));
  const reviewer = [saved.reviewer, "claude", "codex", ...enabled].find(id => id !== doer && enabled.includes(id) && pairCanReview(id));
  if (!doer || !reviewer) return null;
  return {doer, reviewer, max_rounds: [1, 2, 3].includes(saved.max_rounds) ? saved.max_rounds : 2};
}
function pairChoice(id = mainPlace.id) { return pairSetup(modeAgents(), modeChoice(id, "pair"), modePlace(id).agent); }
function pairRunning(room) { return Boolean(room?.pair) && !["done", "stopped"].includes(room.pair.stage); }
function pairPick(values, id = mainPlace.id) {
  const choice = pairChoice(id);
  if (!choice) return;
  const next = {...choice, ...values};
  // Выбрали того же агента на вторую роль: меняем их местами.
  if (next.doer === next.reviewer) {
    if (values.doer) next.reviewer = choice.doer; else next.doer = choice.reviewer;
  }
  // Пока меню было открыто, агента могли отключить в другом окне.
  const enabled = modeAgents();
  if (!enabled.includes(next.doer) || !enabled.includes(next.reviewer) || !pairCanReview(next.reviewer)) return;
  keepModeChoice(id, "pair", next);
}
const pairFindings = count => `${count} ${tr.count(count, "замечание|замечания|замечаний")}`;

modes.pair = {
  choice: pairChoice,
  reason: () => pairChoice() ? "" : tr("Нужны два агента. Подключите ещё одного"),
  holds: pairRunning,
  hint: room => room.pair.hold ? tr`Ответьте, и ${names[room.pair.doer]} продолжит` : tr("Сообщение дополнит текущий ход"),
  setup(room, id) {
    const {doer, reviewer, max_rounds: rounds} = pairChoice(id), most = rounds * 2;
    return {
      cards: [{key: "doer", role: true, agent: doer, name: names[doer], text: tr("делает"), label: tr("Кто делает")},
        {key: "reviewer", role: true, agent: reviewer, name: names[reviewer], text: tr("проверяет"), label: tr("Кто проверяет")},
        {key: "fixer", agent: doer, name: names[doer], text: tr("исправляет")}],
      wires: [{from: 0, to: 1}, {from: 1, to: 2}],
      text: tr`${names[reviewer]} только читает файлы. На задачу уйдёт от 2 до ${`${most} ${tr.count(most, "ответа|ответов|ответов")}`}.`,
      gap: modeGap(room, doer, "edits"),
      limits: [modeLimit("rounds", tr("Проверок не больше"), [1, 2, 3].map(n => [n, tr`До ${`${n} ${tr.count(n, "проверки|проверок|проверок")}`}`]), rounds,
        n => { pairPick({max_rounds: Number(n)}, id); renderControls(); })],
      placeholder: tr`Опишите задачу. ${names[doer]} сделает, ${names[reviewer]} проверит`
    };
  },
  role(key, room) {
    const choice = pairChoice(room.id);
    if (key === "reviewer") return {title: tr("Кто проверяет"), agent: choice.reviewer, pick: reviewer => pairPick({reviewer}, room.id),
      refuse: id => pairCanReview(id) ? "" : tr("не умеет только читать"), note: tr("Во время проверки менять файлы нельзя, какой бы доступ ни был в чате.")};
    return {title: tr("Кто делает"), agent: choice.doer, access: "edits", pick: doer => pairPick({doer}, room.id),
      note: tr("Этот же агент исправит замечания.")};
  },
  start: (id, task, attachments) => request(roomPath(id, "/pair"), "POST", {...pairChoice(id), task, attachments}),
  covers: (source, room, agent) => source.id === room.id && pairRunning(room) && pairTurn(room.pair) === agent,
  runs: room => pairRunning(room) ? [pairRunView(room)] : []
};

// Чей сейчас ход.
function pairTurn(run) { return run.stage === "reviewing" ? run.reviewer : run.doer; }
function pairRunView(room) {
  const run = room.pair, doer = names[run.doer] || run.doer, reviewer = names[run.reviewer] || run.reviewer, now = pairTurn(run);
  const open = (run.findings || []).filter(item => item.state === "open").length;
  const later = run.hold && roomResume(room.id), time = later && resumeTime(later.at);
  const live = agent => later ? tr`продолжит ${time}` : run.hold ? tr("ждёт вашего ответа") : modeAction(room, agent), busy = run.hold ? "warn" : "now";
  const stage = {working: 0, reviewing: 1, fixing: 2}[run.stage], again = run.round > 1;
  const title = later ? tr`Лимит исчерпан, проверка продолжится ${time}` : run.hold ? tr`${doer} ждёт вашего ответа` : [tr`${doer} делает`, tr`${reviewer} проверяет работу ${doer}`, tr`${doer} исправляет ${pairFindings(open)}`][stage];
  return {
    key: "pair-" + run.id, title, state: run.hold && !later ? "ask" : "", since: Date.parse(run.started_at),
    cards: [
      {key: "doer", agent: run.doer, name: doer, ...(stage === 0 ? {state: busy, text: live(run.doer)} : {state: "done", text: tr("сделал")})},
      {key: "reviewer", agent: run.reviewer, name: reviewer, badge: run.max_rounds > 1 ? {text: `${Math.max(run.round, 1)} / ${run.max_rounds}`, title: tr`Проверка ${Math.max(run.round, 1)} из ${run.max_rounds}`} : null,
        ...(stage === 0 ? {state: "wait", text: tr("проверит")} : stage === 1 ? {state: later ? "warn" : "now", text: live(run.reviewer)} : {state: "done", text: open ? pairFindings(open) : tr("проверил")})},
      {key: "fixer", agent: run.doer, name: doer, ...(stage === 2 ? {state: busy, text: live(run.doer)} : again ? {state: "done", text: tr("исправил")} : {state: "wait", text: tr("исправит, если нужно")})}],
    wires: [{from: 0, to: 1, wait: stage === 0}, {from: 1, to: 2, wait: stage < 2 && !again}],
    facts: [tr`Проверка ${Math.max(run.round, 1)} из ${run.max_rounds}`, modeSpent(run.spent)].filter(Boolean).join(" · "),
    more: run.hold ? null : modeTurnToggle(room, now),
    buttons: [{id: "stop", label: tr("Стоп"), title: tr("Остановить обоих агентов"), run: () => stopChat(room.id)}]
  };
}

// ---- Служебный блок в конце ответа: в ленте вместо JSON виден список ----
function splitPairBlock(text) {
  const match = /(?:^|\n)```mecode-(review|fixes|persistent)[ \t]*\r?\n([\s\S]*?)(?:\r?\n```[ \t]*\s*$|$)/.exec(String(text || ""));
  if (!match) return {text};
  try {
    const data = JSON.parse(match[2]), before = text.slice(0, match.index).trimEnd();
    // Автопилот закончил: об этом скажет карточка итога.
    if (match[1] === "persistent") return data.run_id ? {text: before} : {text};
    const items = match[1] === "review" ? data.findings : data.items;
    if (!Array.isArray(items)) return {text};
    return {text: before, kind: match[1], items};
  } catch { return {text}; }
}

function pairBlockNode(block, roomId) {
  const box = node("div", "mode-notes"), list = node("ul", "mode-list");
  const add = (state, text, note, file) => {
    const li = node("li"), dot = node("i"), body = node("div");
    li.dataset.state = state;
    dot.setAttribute("aria-hidden", "true");
    body.append(node("span", "", text));
    if (note) body.append(node("small", "", note));
    if (file) body.append(modeFile(roomId, file, file));
    li.append(dot, body);
    list.append(li);
  };
  if (block.kind === "review") {
    box.append(node("strong", "", block.items.length ? pairFindings(block.items.length) : tr("Замечаний нет")));
    for (const item of block.items) add("open", String((typeof item === "string" ? item : item.text) ?? ""), "", item.file);
  } else {
    const argued = block.items.filter(item => item?.status === "disputed"), fixed = block.items.length - argued.length;
    box.append(node("strong", "", [fixed && tr`Исправлено: ${fixed}`, argued.length && tr`Не согласен: ${argued.length}`].filter(Boolean).join(" · ") || tr("Исправлений нет")));
    for (const item of argued) add("dropped", tr`Замечание ${item.n}: ${item.note || tr("без объяснения")}`);
  }
  if (list.children.length) box.append(list);
  return box;
}

// ---- Итог ----
function pairResult(text) {
  const match = /\n```mecode-pair\r?\n([\s\S]*?)\r?\n```\s*$/.exec(String(text || ""));
  if (!match) return null;
  try { return {head: text.slice(0, match.index).trim(), ...JSON.parse(match[1])}; } catch { return null; }
}
function pairTitle(result) {
  const open = result.findings.filter(item => item.state === "open").length;
  // Круг между двумя чатами доски: итог тот же, слова про цель.
  if (result.cycle) return result.stopped ? ["stopped", tr("Круг остановлен")] : result.approved ? ["ok", tr("Цель достигнута")]
    : result.reason ? ["open", tr("Круг остановился, нужно ваше решение")] : ["open", tr("Круги кончились, замечания остались")];
  if (result.stopped) return ["stopped", tr("Проверка остановлена")];
  if (result.reason) return ["open", tr("Проверка неполная")];
  if (open) return ["open", tr`Осталось исправить: ${open}`];
  return ["ok", tr("Готово и проверено")];
}
function pairFacts(result) {
  const doer = names[result.doer] || result.doer, reviewer = names[result.reviewer] || result.reviewer;
  return [result.stopped ? tr`${doer} и ${reviewer}` : tr`${doer} сделал, ${reviewer} проверил`,
    result.rounds && `${result.rounds} ${tr.count(result.rounds, "проверка|проверки|проверок")}`, modeDuration(result.seconds), modeSpent(result.spent)];
}
function pairMessageNode(message) {
  const result = pairResult(message.text), roomId = message.room_id || activeId;
  if (teamRunId(message.text)) return teamCardNode(message, roomId);
  if (!result) {
    // Просьба агенту: в ленте достаточно строки, что началось.
    const step = /<mecode_(review|fix) round="(\d+)" of="(\d+)">/.exec(message.text || "");
    return node("div", "context-clear mode-divider", !step ? tr("Проверка работы")
      // 255 — без предела кругов.
      : step[1] === "review" ? step[3] === "255" ? tr`Проверка ${step[2]}` : tr`Проверка ${step[2]} из ${step[3]}` : tr("Исправление замечаний"));
  }
  const [state, title] = pairTitle(result), doer = names[result.doer] || result.doer, reviewer = names[result.reviewer] || result.reviewer;
  const by = value => result.findings.filter(item => item.state === value);
  const rows = [
    ...by("open").map(item => ({state: "open", text: item.text, file: item.file, note: item.note ? `${doer}: ${item.note}` : tr("Не исправлено")})),
    ...by("disputed").map(item => ({state: "open", text: item.text, file: item.file, note: tr`Есть возражение, проверить не успели. ${doer}: ${item.note || tr("без объяснения")}`})),
    ...by("fixed").map(item => ({text: item.text, file: item.file, note: tr("Исправлено")})),
    ...by("dropped").map(item => ({state: "dropped", text: item.text, file: item.file, note: tr`Снято: ${reviewer} согласился с возражением. ${doer}: ${item.note || tr("без объяснения")}`}))];
  const left = [...by("open"), ...by("disputed")], files = result.files || [], actions = [];
  // Последний круг можно продолжить. Проверяющий живёт в другом чате, поэтому остальные кнопки «С проверкой» сюда не подходят.
  if (result.cycle) {
    if (by("open").length && rooms.get(roomId)?.cycle?.ended_seq === message.seq) actions.push({id: "more", label: tr("Продолжить круг"), main: true, run: () => request(roomPath(roomId, "/cycle/resume"), "POST")});
  } else if (left.length) actions.push({id: "fix", label: tr("Исправить остальное"), main: true, run: () => request(roomPath(roomId, "/pair"), "POST", {
    doer: result.doer, reviewer: result.reviewer, max_rounds: pairChoice(roomId)?.max_rounds || 2,
    task: tr("Исправь оставшиеся замечания проверки:\n") + left.map(item => `- ${item.file ? item.file + ": " : ""}${item.text}`).join("\n")
  })});
  if (!result.cycle && result.reason && !result.stopped) actions.push({id: "again", label: tr("Проверить ещё раз"), main: !left.length, run: () => request(roomPath(roomId, "/messages"), "POST", {
    text: tr`@${providerInfo.get(result.reviewer)?.alias || result.reviewer} проверь последнюю выполненную задачу ещё раз и открой изменённые файлы. Ничего не исправляй.`, read_only: true
  })});
  const task = !result.cycle && result.stopped && [...messagesFor(roomId).values()].filter(item => item.author === "user" && item.seq < message.seq).sort((a, b) => a.seq - b.seq).at(-1);
  if (task?.text) actions.push({id: "retry", label: tr("Попробовать ещё раз"), main: true, run: () => request(roomPath(roomId, "/pair"), "POST", {
    doer: result.doer, reviewer: result.reviewer, max_rounds: pairChoice(roomId)?.max_rounds || 2, task: task.text
  })});
  if (files.length) actions.push({...modeShowChanges(roomId), main: !actions.length});
  return modeResult(roomId, {
    state, title, facts: pairFacts(result), crew: [result.doer, result.reviewer],
    text: result.reason ? trCore(result.reason) : !result.findings.length ? files.length || result.stopped ? tr("Замечаний нет.") : tr("Замечаний нет, файлы не менялись.") : "",
    rows: rows.slice(0, 5), more: {label: tr`Ещё ${pairFindings(rows.length - 5)}`, rows: rows.slice(5)}, files, actions
  });
}
