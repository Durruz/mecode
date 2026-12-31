"use strict";
// «Автопилот»: один агент работает шаг за шагом, пока не дойдёт до цели или до предела.
// Порядок ведёт ядро (hub/persistent.rs). К уровню рассуждения ∞ Persistent у Codex режим не относится.

const pilotMinutes = [30, 60, 120, 240, 480, 1440], pilotSteps = [10, 20, 50, 100, 200];
const pilotQueues = new Map(); // чат -> следующие цели, пока их только пишут

function pilotSetup(enabled, saved = {}, preferred = "") {
  const agent = [saved.agent, preferred, "claude", ...enabled].find(id => enabled.includes(id));
  if (!agent) return null;
  return {agent, minutes: pilotMinutes.includes(saved.minutes) ? saved.minutes : 120, steps: pilotSteps.includes(saved.steps) ? saved.steps : 50, tokens: Number(saved.tokens) || 0};
}
function pilotChoice(id = mainPlace.id) {
  const choice = pilotSetup(modeAgents(), modeChoice(id, "autopilot"), modePlace(id).agent), {queue} = modeChoice(id, "autopilot");
  return choice && queue?.length ? {...choice, queue} : choice;
}
function pilotPick(values, id = mainPlace.id) {
  const {queue, ...choice} = {...pilotChoice(id), ...values};
  keepModeChoice(id, "autopilot", choice);
  // Следующие цели относятся только к этому чату, в исходный выбор они не попадают.
  if (queue?.length && savedMode(id)?.kind === "autopilot") setChatMode(id, "autopilot", {...choice, queue});
  renderControls();
}
function pilotTime(minutes) {
  const hours = minutes / 60;
  return minutes < 60 ? `${minutes} ${tr.count(minutes, "минуты|минут|минут")}` : `${hours} ${tr.count(hours, "часа|часов|часов")}`;
}
// Работает или ждёт ответа человеку, после которого продолжит сам.
function pilotBusy(room) { return Boolean(room?.persistent) && (room.persistent.status === "active" || Boolean(room.persistent.hold)); }
function pilotGoals(text) { return String(text || "").split(/\r?\n/).map(line => line.trim()).filter(Boolean); }

modes.autopilot = {
  choice: pilotChoice,
  reason: () => pilotChoice() ? "" : tr("Сначала подключите агента"),
  holds: pilotBusy,
  hint: room => room.persistent.hold ? tr("Ответьте агенту, и он продолжит") : tr("Напишите, если хотите что-то поправить. Агент учтёт и продолжит"),
  setup(room, id) {
    const {agent, minutes, steps, tokens, queue = []} = pilotChoice(id), key = room?.id ?? null, open = pilotQueues.has(key) || queue.length > 0;
    const toggle = node("button", "mode-limit", open ? tr("Без следующих целей") : tr("+ Следующие цели"));
    toggle.type = "button";
    toggle.dataset.key = "queue";
    toggle.addEventListener("click", () => { if (open) pilotQueues.delete(key); else pilotQueues.set(key, ""); pilotPick({queue: []}, id); });
    let body = null;
    if (open) {
      body = node("textarea", "mode-queue");
      body.rows = 2;
      body.dataset.key = "goals";
      body.value = pilotQueues.get(key) ?? queue.join("\n");
      body.placeholder = tr("Каждая цель с новой строки. Агент возьмётся за них, когда закончит первую");
      body.setAttribute("aria-label", tr("Следующие цели"));
      body.addEventListener("input", () => pilotQueues.set(key, body.value));
      body.addEventListener("change", () => pilotPick({queue: pilotGoals(body.value)}, id));
    }
    return {
      cards: [{key: "goal", agent: "goal", tint: "amber", name: tr("Цель"), text: tr("напишите ниже")},
        {key: "agent", role: true, agent, name: names[agent], text: tr("работает шаг за шагом"), label: tr("Кто идёт к цели"), badge: {loop: true, text: "", title: tr("Шаги повторяются, пока цель не достигнута")}},
        {key: "finish", agent: "finish", tint: "plain", name: tr("Финиш"), text: tr("когда цель достигнута")}],
      wires: [{from: 0, to: 1}, {from: 1, to: 2}],
      text: tr("Агент сам решает, что делать дальше, и сам проверяет результат. Остановить его можно в любой момент."),
      gap: modeGap(room, agent, "run"),
      limits: [modeLimit("minutes", tr("Сколько времени можно работать"), pilotMinutes.map(n => [n, tr`До ${pilotTime(n)}`]), minutes, n => pilotPick({minutes: Number(n)}, id)),
        modeLimit("steps", tr("Сколько шагов можно сделать"), pilotSteps.map(n => [n, tr`До ${`${n} ${tr.count(n, "шага|шагов|шагов")}`}`]), steps, n => pilotPick({steps: Number(n)}, id)),
        modeBudget(tokens, n => pilotPick({tokens: n}, id))],
      extra: {shape: open, toggle, body},
      placeholder: tr("Какой результат нужен? Например: все тесты проходят")
    };
  },
  role: (key, room) => ({title: tr("Кто идёт к цели"), agent: pilotChoice(room.id).agent, access: "any", pick: agent => pilotPick({agent}, room.id),
    note: tr("Подойдёт любая модель. Чтобы агент сам запускал проверки, дайте ему доступ к командам.")}),
  async start(id, objective, attachments) {
    const {agent, minutes, steps, tokens, queue: kept = []} = pilotChoice(id), typed = pilotQueues.get(id) ?? pilotQueues.get(null);
    const queue = typed === undefined ? kept : pilotGoals(typed);
    await request(roomPath(id, "/persistent"), "POST", {agent, objective, max_minutes: minutes, max_rounds: steps, ...(tokens ? {max_tokens: tokens} : {}), queue, attachments});
    pilotQueues.delete(id);
    pilotQueues.delete(null);
    // Работа начата, дальше чат обычный и остаётся за тем же агентом.
    setChatMode(id, "");
    if (rooms.get(id)?.default_target !== agent) {
      await request(roomPath(id, "/target"), "PUT", {target: agent});
      if (rooms.has(id)) rooms.get(id).default_target = agent;
      if (activeId === id) composerAgent = agent;
    }
  },
  covers: (source, room, agent) => source.id === room.id && room.persistent?.status === "active" && room.persistent.agent === agent,
  runs: room => room.persistent && ["active", "paused"].includes(room.persistent.status) ? [pilotRunView(room)] : []
};

function pilotChange(room, action) {
  // Новое состояние приходит событием: ответ на запрос мог устареть, пока шёл.
  return request(roomPath(room.id, "/persistent/" + action), "POST");
}
// Какой предел кончился и что добавит продолжение.
function pilotLimit(run) {
  const reason = String(run.reason || "");
  if (/лимит времени/.test(reason)) return tr("Дать ещё столько же времени"); // i18n: слова ядра
  if (/лимит раундов/.test(reason)) return tr("Дать ещё столько же шагов"); // i18n: слова ядра
  if (/бюджет токенов/.test(reason)) return tr("Дать ещё столько же токенов"); // i18n: слова ядра
  return "";
}
// Почему работа стоит: на карточке коротко, полные слова ядра остаются в подсказке.
const pilotPauses = [
  [/Пауза/, tr("на паузе")], // i18n: слово ядра
  [/лимит времени/, tr("время вышло")], // i18n: слова ядра
  [/лимит раундов/, tr("шаги кончились")], // i18n: слова ядра
  [/бюджет токенов/, tr("токены кончились")], // i18n: слова ядра
  [/сбойных/, tr("три сбоя подряд")], // i18n: слово ядра
  [/одинаковых/, tr("ответы повторяются")], // i18n: слово ядра
  [/перезапущен/, tr("Mecode перезапускали")] // i18n: слово ядра
];
function pilotPause(reason) { return pilotPauses.find(([words]) => words.test(reason))?.[1] || trCore(reason); }
// Файлы, которые агент менял с начала работы: по его действиям в загруженной части ленты.
function pilotFiles(room) {
  const run = room.persistent, files = new Set();
  for (const message of history.get(room.id)?.values() || []) {
    if (message.seq <= (run.task_seq || 0) || message.kind !== "activity" || message.author !== run.agent) continue;
    const action = describeActivity(message.text);
    if (action.kind === "file" && !action.read) for (const name of activityFileNames(action.detail)) files.add(name);
  }
  return files.size;
}
function pilotRunView(room) {
  const run = room.persistent, name = names[run.agent] || run.agent, active = run.status === "active", limit = active ? "" : pilotLimit(run);
  const wait = active && run.retry_at ? Math.max(1, Math.ceil((Date.parse(run.retry_at) - Date.now()) / 1000)) : 0;
  const asks = run.hold && /ответа/.test(run.reason || ""); // i18n: слово ядра
  const later = !active && roomResume(room.id), time = later && resumeTime(later.at);
  const title = later ? tr`Лимит исчерпан, автопилот продолжит ${time}` : wait ? tr("Сбой, агент попробует ещё раз") : active ? tr`${name} идёт к цели` : asks ? tr`${name} ждёт вашего ответа` : run.hold ? tr`${name} ответит вам и продолжит`
    : limit ? tr("Автопилот дошёл до предела") : tr("Автопилот на паузе");
  const files = pilotFiles(room), spent = Date.parse(run.started_at), step = Math.max(run.rounds, 1);
  const buttons = active || run.hold ? [{id: "pause", label: tr("Пауза"), title: tr("Начатый шаг закончится, следующий не начнётся"), run: () => pilotChange(room, "pause")}]
    : [{id: "go", label: limit || tr("Продолжить"), main: true, run: () => pilotChange(room, limit ? "extend" : "resume")}];
  buttons.push({id: "stop", label: active || run.hold ? tr("Стоп") : tr("Закончить"), run: () => pilotChange(room, "stop")});
  return {
    key: "pilot-" + run.id, title, state: active && !wait || later ? "" : "ask", buttons,
    // На паузе время не идёт: ядро сдвинет начало, когда работа продолжится.
    since: spent, until: active ? 0 : Date.parse(run.paused_at || "") || Date.now(),
    cards: [{key: "goal", agent: "goal", tint: "amber", name: tr("Цель"), text: run.objective.replace(/\s+/g, " "), label: run.objective},
      {key: "agent", agent: run.agent, name, state: active && !wait || run.hold && !asks ? "now" : "warn", badge: {loop: true, text: String(step), title: tr`Шаг ${step} из ${run.max_rounds}`},
        text: later ? tr`продолжит ${time}` : wait ? tr`повтор через ${wait} с` : asks ? tr("ждёт вашего ответа") : active || run.hold ? modeAction(room, run.agent) : pilotPause(run.reason || ""), label: active ? "" : trCore(run.reason || "")},
      {key: "finish", agent: "finish", tint: "plain", name: tr("Финиш"), text: run.queue?.length ? tr`потом ещё ${`${run.queue.length} ${tr.count(run.queue.length, "цель|цели|целей")}`}` : tr("когда цель достигнута"), state: "wait"}],
    wires: [{from: 0, to: 1}, {from: 1, to: 2, wait: true}],
    facts: [tr`Шаг ${step} из ${run.max_rounds}`, files && tr`изменено ${`${files} ${tr.count(files, "файл|файла|файлов")}`}`, modeSpent(run.spent, run.estimated), tr`предел ${pilotTime(run.max_minutes)}`].filter(Boolean).join(" · "),
    more: active && !wait ? modeTurnToggle(room, run.agent) : null
  };
}

// ---- Лента ----
// Просьба сделать следующий шаг: вместо инструкции видна строка. Прежние версии писали «Раунд: 3/50».
function pilotStepInfo(text) {
  const value = String(text || ""), step = /(?:Раунд|Round):\s*(\d+)\s*\/\s*(\d+)/.exec(value) || /(?:Шаг (\d+) из|Step (\d+) of) (\d+)/.exec(value); // i18n: слова ядра
  const goal = /(?:Цель|Goal):\s*("(?:[^"\\]|\\.)*")/.exec(value); // i18n: слово ядра
  let objective = "";
  try { objective = goal ? JSON.parse(goal[1]) : ""; } catch { /* цель покажет карточка */ }
  const numbers = step ? step.slice(1).filter(Boolean).map(Number) : [];
  return {step: numbers[0] ?? null, total: numbers[1] ?? null, objective};
}
function pilotResult(text) {
  const match = /\n```mecode-pilot\r?\n([\s\S]*?)\r?\n```\s*$/.exec(String(text || ""));
  if (!match) return null;
  try { return {head: text.slice(0, match.index).trim(), ...JSON.parse(match[1])}; } catch { return null; }
}
function pilotTitle(result) {
  if (result.status === "done") return ["ok", tr("Цель достигнута")];
  return result.reason === "Остановлено пользователем" ? ["stopped", tr("Автопилот остановлен")] : ["open", tr("Автопилот остановился")]; // i18n: слова ядра
}
function pilotMessageNode(message) {
  const result = pilotResult(message.text), roomId = message.room_id || activeId;
  if (!result) {
    const info = pilotStepInfo(message.text), divider = node("div", "context-clear mode-divider", info.step ? tr`Шаг ${info.step} из ${info.total}` : tr("Следующий шаг"));
    if (info.objective) divider.title = tr`Цель: ${info.objective.slice(0, 600)}`;
    return divider;
  }
  const [state, title] = pilotTitle(result), steps = result.steps || [], count = result.rounds, files = result.files || [];
  const again = {id: "again", label: result.status === "done" ? tr("Новая цель") : tr("Попробовать ещё раз"), main: result.status !== "done", run: () => {
    setChatMode(roomId, "autopilot", {...pilotChoice(roomId), agent: result.agent});
    if (roomId !== activeId && !paneFor(roomId)) selectRoom(roomId);
    const {input} = modePlace(roomId);
    if (result.status !== "done" && !input.value.trim()) { input.value = result.objective; drafts.set(roomId, input.value); }
    input.focus({preventScroll: true});
  }};
  return modeResult(roomId, {
    state, title, crew: [result.agent],
    facts: [names[result.agent] || result.agent, `${count} ${tr.count(count, "шаг|шага|шагов")}`, modeDuration(result.seconds), modeSpent(result.spent, result.estimated)],
    text: trCore(result.reason || ""),
    rows: steps.slice(-5).map(text => ({text: modeSentence(text)})), more: {label: tr`Первые шаги · ${steps.length - 5}`, rows: steps.slice(0, -5).map(text => ({text: modeSentence(text)}))},
    files, actions: files.length ? [{...modeShowChanges(roomId), main: result.status === "done"}, again] : [again]
  });
}
