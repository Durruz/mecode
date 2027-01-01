"use strict";
// «Команда»: один агент делит задачу, несколько делают части каждый в своей копии проекта, ещё один сверяет итог.
// Порядок ведёт desktop/src/workflows/team.rs. Запуск живёт отдельно от чата, в чате от него остаётся запись
// с номером: по ней карточка в ленте берёт свежее состояние запуска.

const teamTurns = [8, 16, 24, 40];
const crewRounds = [1, 2, 3, 5, 8];
const crewLevels = {simple: tr("простая"), usual: tr("обычная"), hard: tr("сложная")};
const teamCopying = new Set(); // чаты, где копия проекта ещё готовится

// Руководителю и проверяющему хватает чтения. FreeHand без полного доступа не запускается.
function teamCanRead(id) { return !providerInfo.get(id)?.freehand; }
function teamSetup(enabled, saved = {}) {
  const readers = enabled.filter(teamCanRead);
  const lead = [saved.lead, "claude", ...readers].find(id => readers.includes(id));
  const others = enabled.filter(id => id !== lead);
  if (!lead || !others.length) return null;
  const size = Math.min(4, Math.max(1, saved.workers?.length || 2)), first = Math.max(0, others.indexOf("codex"));
  let workers = Array.from({length: size}, (_, i) => enabled.includes(saved.workers?.[i]) ? saved.workers[i] : others[(first + i) % others.length]);
  // Свою работу никто не проверяет: если свободных не осталось, части достаются остальным.
  const free = () => [saved.reviewer, lead, ...readers].find(id => readers.includes(id) && !workers.includes(id));
  if (!free()) workers = workers.map((_, i) => others[(first + i) % others.length]);
  const reviewer = free() || lead;
  const choice = {lead, workers, reviewer, turns: teamTurns.includes(saved.turns) ? saved.turns : 16, tokens: Number(saved.tokens) || 0,
    access: {lead: teamLevel(saved.access?.lead), reviewer: teamLevel(saved.access?.reviewer)}, ...(saved.in_turn ? {in_turn: true} : {})};
  // Запасной не может проверять: свою работу он бы и сверял.
  const spare = checker => enabled.includes(saved.spare) && saved.spare !== checker ? {spare: saved.spare} : {};
  if (!saved.crew) return {...choice, ...spare(reviewer)};
  // Состав назовёт главный. Позвать он может всех, кроме проверяющего.
  const checker = [saved.reviewer, lead, ...readers].find(id => readers.includes(id));
  const {rounds, check = "", done_when = ""} = saved.crew;
  return {...choice, ...spare(checker), reviewer: checker, workers: enabled.filter(id => id !== checker), turns: teamTurns.includes(saved.turns) ? saved.turns : 40,
    crew: {rounds: crewRounds.includes(rounds) ? rounds : 3, check, done_when}};
}
// Руководитель и проверяющий смотрят чужую работу. Их правки в проект не попадают при любом выборе, разница в командах и тестах.
const teamAccess = {read: tr("Только чтение"), auto: tr("Чтение и проверки"), full: tr("Полный доступ")};
function teamLevel(level) { return Object.hasOwn(teamAccess, level) ? level : level === "edits" ? "auto" : "read"; }
function watcherAccess(level) { return {level: teamLevel(level), label: teamAccess[teamLevel(level)]}; }
// Исполнитель правит свою копию проекта всегда, большее берётся из чата.
function workerAccess(room, agent, level = room && effectivePermission(composerAgentSettings(room, agent), room, agent)) {
  if (!level) return null;
  const own = ["auto", "full"].includes(level) ? level : "edits";
  return {level: own, label: own === "edits" ? tr("Правки в копии") : permissionLabel(agent, own)};
}
// Доступ руководителя и проверяющего выбирают здесь же, в окне роли.
function watcherField(room, key, choice) {
  const agent = choice[key], levels = Object.keys(teamAccess).filter(level => level === "read" || availablePermissions(agent, room).includes(level));
  return modeField(room, "watch", tr("Доступ"), levels.map(level => [level, teamAccess[level]]), levels.includes(choice.access[key]) ? choice.access[key] : "read", async level => {
    if (level === "full" && !await confirmChatAction(tr("Полный доступ?"), tr`${names[agent] || agent} сможет выполнять любые команды, в том числе за пределами копии проекта. Его правки в проект всё равно не попадут.`, tr("Разрешить"))) return renderControls();
    const now = teamChoice(room.id);
    keepModeChoice(room.id, "team", {...now, access: {...now.access, [key]: level}});
    renderControls();
  });
}
function spareLimit(choice, limit) {
  const others = modeAgents().filter(id => id !== choice.reviewer);
  return modeLimit("spare", tr("Кто возьмёт часть после двух сбоев подряд"), [["", tr("Без запасной модели")], ...others.map(id => [id, tr`Запасная: ${names[id] || id}`])], choice.spare || "", id => limit({spare: id || undefined}));
}
function teamChoice(id = mainPlace.id) {
  const saved = modeChoice(id, "team");
  // На доске команду собирает главный: её окна встанут под его чатом. Другой выбор человека остаётся за ним.
  if (!("crew" in saved) && !saved.workers && window.mecodeCanvas?.isOpen()) saved.crew = {};
  return teamSetup(modeAgents(), saved);
}
function teamPick(role, agent, id = mainPlace.id) {
  const choice = teamChoice(id), next = {...choice, workers: [...choice.workers]};
  if (role === "lead") next.lead = agent;
  else if (role === "reviewer" && choice.crew) next.reviewer = agent;
  else if (role === "reviewer") {
    next.reviewer = agent;
    // Проверяющий не делает части: его место занимает прежний проверяющий.
    next.workers = next.workers.map(worker => worker === agent ? choice.reviewer : worker);
  } else {
    next.workers[Number(role)] = agent;
    const readers = modeAgents().filter(teamCanRead);
    if (!readers.some(reader => !next.workers.includes(reader))) next.workers = next.workers.map(() => agent);
  }
  keepModeChoice(id, "team", next);
}
function teamResize(count, id = mainPlace.id) {
  const {crew, ...choice} = teamChoice(id);
  if (count === "crew") return keepModeChoice(id, "team", {...choice, turns: 40, crew: crew || {rounds: 3, check: "", done_when: ""}});
  if (crew) choice.workers = choice.workers.slice(0, 2);
  // `null` помнит, что от подбора отказались: на доске он иначе включился бы снова.
  choice.crew = null;
  const others = modeAgents().filter(agent => agent !== choice.reviewer);
  const workers = Array.from({length: count}, (_, i) => choice.workers[i] || others[i % others.length]);
  keepModeChoice(id, "team", {...choice, workers});
}

// Команда, начатая из этого чата, ещё не закончила: работает, стоит на паузе, ждёт согласия с планом или переноса правок.
function teamBusy(room) {
  if (!room) return false;
  if (room.workflow) {
    const run = workflowRunsByRoom.get(room.id) || teamMember(room)?.run;
    return Boolean(run?.team && (isActiveWorkflow(run) || run.status === "paused"));
  }
  // Запуски приходят отдельно от чатов. Пока список не загружен, о команде помнит сам чат: так режим верен и сразу после перезапуска.
  return teamCopying.has(room.id) || Boolean(room.teams?.length) || teamRunsFor(room).some(run => isActiveWorkflow(run) || run.status === "paused");
}

modes.team = {
  choice: teamChoice,
  holds: teamBusy,
  // Команда работает в своих чатах. Получатель, модель и ответы этого чата остаются обычными.
  apart: true,
  hint(room) {
    if (room.workflow) return tr("Сюда пишет только Mecode. Задача и итог — в основном чате.");
    return teamRunsFor(room).some(isActiveWorkflow)
      ? tr("Команда работает отдельно. Здесь можно писать агенту как обычно")
      : tr("Команда ждёт вас. Здесь можно писать агенту как обычно");
  },
  reason: () => !window.__TAURI__?.core?.invoke ? tr("Работает в приложении Mecode для Windows") : teamChoice() ? "" : tr("Нужны два агента. Подключите ещё одного"),
  setup(room, id) {
    const choice = teamChoice(id), {lead, workers, reviewer, turns, tokens, crew} = choice, last = workers.length + 1;
    const limit = values => { keepModeChoice(id, "team", {...teamChoice(id), ...values}); renderControls(); };
    const sizes = [["crew", tr("Исполнителей подберёт главный")], ...[1, 2, 3, 4].map(n => [n, `${n} ${tr.count(n, "исполнитель|исполнителя|исполнителей")}`])];
    const size = modeLimit("workers", tr("Сколько агентов делают части"), sizes, crew ? "crew" : workers.length, n => { teamResize(n === "crew" ? n : Number(n), id); renderControls(); });
    if (crew) return crewSetup(room, id, choice, size, limit);
    return {
      cards: [{key: "lead", role: true, agent: lead, name: names[lead], text: tr("делит задачу"), label: tr("Кто делит задачу"), access: watcherAccess(choice.access.lead)},
        ...workers.map((agent, i) => ({key: String(i), role: true, agent, name: names[agent], label: tr`Кто делает часть ${i + 1}`, access: workerAccess(room, agent),
          text: workers.length > 1 ? tr`делает часть ${i + 1}` : tr("делает")})),
        {key: "reviewer", role: true, agent: reviewer, name: names[reviewer], text: tr("сверяет итог"), label: tr("Кто сверяет итог"), access: watcherAccess(choice.access.reviewer)}],
      wires: workers.flatMap((_, i) => [{from: 0, to: i + 1}, {from: i + 1, to: last}]),
      text: teamCopying.has(room?.id) ? tr("Готовлю копию проекта для команды…") : tr("Каждый работает в своей копии проекта. В проект правки попадут, когда вы согласитесь."),
      gap: paceGap(choice, limit),
      limits: [size, ...paceOrder(choice, limit),
      modeLimit("turns", tr("Предел ответов на всю команду"), teamTurns.map(n => [n, tr`До ${`${n} ${tr.count(n, "ответа|ответов|ответов")}`}`]), turns,
        n => limit({turns: Number(n)})),
      modeBudget(tokens, n => limit({tokens: n})), spareLimit(choice, limit)],
      placeholder: tr`Опишите большую задачу. ${names[lead]} разделит её на части`
    };
  },
  role(key, room) {
    const choice = teamChoice(room.id), pick = agent => teamPick(key, agent, room.id);
    const reading = id => teamCanRead(id) ? "" : tr("не умеет только читать");
    if (key === "lead") return {title: choice.crew ? tr("Кто главный") : tr("Кто делит задачу"), agent: choice.lead, pick, refuse: reading, fields: () => [watcherField(room, "lead", choice)],
      note: choice.crew ? tr("Собирает команду, раздаёт задания и ведёт её до цели. Здесь стоит взять самую сильную модель.") : tr("Смотрит проект и раздаёт части. План вы увидите до начала работы.")};
    if (key === "reviewer") return {title: tr("Кто сверяет итог"), agent: choice.reviewer, pick, refuse: reading, fields: () => [watcherField(room, "reviewer", choice)],
      note: tr("Смотрит правки всех вместе. Замечания исполнители исправят сами, до двух раз.")};
    return {title: tr`Кто делает часть ${Number(key) + 1}`, agent: choice.workers[Number(key)], access: "edits", pick,
      note: tr("Работает в копии проекта, ваши файлы не тронет.")};
  },
  async start(id, goal, attachments) {
    // Большой проект копируется не сразу: говорим, чего ждём.
    const slow = setTimeout(() => { teamCopying.add(id); renderControls(); }, 700);
    try {
      keepTeamRun(await settingInvoke("start_team", {roomId: id, goal, mode: {...teamChoice(id), kind: "team"}, attachments}));
    } finally {
      clearTimeout(slow);
      teamCopying.delete(id);
    }
    // Большая работа начата, следующее сообщение — обычное.
    setChatMode(id, "");
  },
  covers: (source, room) => Boolean(room.team_task) || workflowRunsByRoom.get(room.parent_id)?.team,
  runs(room) {
    const member = teamMember(room);
    if (member) return [{key: "member", title: tr("Чат участника команды"), cards: [], wires: [], facts: tr("Сюда пишет только Mecode. Задача и итог — в основном чате."),
      buttons: [{id: "back", label: tr("К задаче"), main: true, run: () => openTeamSource(member.run)}]}];
    return teamRunsFor(room).filter(run => isActiveWorkflow(run) || run.status === "paused" || run.room_id === room.id)
      .map(run => isActiveWorkflow(run) || run.status === "paused" ? teamRunView(room, run) : teamPastView(run));
  }
};

// ---- Команда до цели ----
// Главный сам решает, сколько нужно исполнителей и насколько трудна каждая часть, а Mecode по уровню берёт модель подешевле.
function crewSetup(room, id, choice, size, limit) {
  const {lead, workers, reviewer, turns, tokens, crew} = choice;
  const field = (key, label, hint, max) => {
    const box = node("label", "crew-field"), input = node("input");
    input.type = "text";
    input.maxLength = max;
    input.value = crew[key];
    input.placeholder = hint;
    input.dataset.key = key;
    input.spellcheck = false;
    input.addEventListener("change", () => limit({crew: {...teamChoice(id).crew, [key]: input.value.trim()}}));
    input.addEventListener("keydown", event => { if (event.key === "Enter") { event.preventDefault(); input.blur(); modePlace(id).input.focus({preventScroll: true}); } });
    box.append(node("span", "", label), input);
    return box;
  };
  const body = node("div", "crew-goal");
  body.append(field("check", tr("Проверять командой"), tr("например, npm test"), 500), field("done_when", tr("Цель достигнута, когда"), tr("например, все тесты проходят"), 1000));
  return {
    cards: [{key: "lead", role: true, agent: lead, name: names[lead], text: tr("главный"), label: tr("Кто собирает команду и ведёт её к цели"), access: watcherAccess(choice.access.lead)},
      {key: "crew", agent: "crew", tint: "amber", name: tr("Исполнители"), text: teamNames(workers), label: tr("Состав и модели назовёт главный. Вы увидите план до начала работы.")},
      ...(crew.check ? [{key: "check", agent: "check", tint: "plain", name: tr("Проверка"), text: crew.check, label: crew.check}] : []),
      {key: "reviewer", role: true, agent: reviewer, name: names[reviewer], text: tr("подтверждает цель"), label: tr("Кто подтверждает, что цель достигнута"), access: watcherAccess(choice.access.reviewer),
        badge: {loop: true, text: "", title: tr("Не прошло: главный раздаёт исправления, и круг повторяется")}}],
    wires: crew.check ? [{from: 0, to: 1}, {from: 1, to: 2}, {from: 2, to: 3}] : [{from: 0, to: 1}, {from: 1, to: 2}],
    text: teamCopying.has(room?.id) ? tr("Готовлю копию проекта для команды…") : tr("Главный покажет план и начнёт после вашего согласия. Команда работает в копии проекта, пока проверка не подтвердит цель."),
    gap: paceGap(choice, limit),
    limits: [size, ...paceOrder(choice, limit), modeLimit("rounds", tr("Сколько раз можно исправлять и проверять заново"), crewRounds.map(n => [n, tr`До ${`${n} ${tr.count(n, "круга|кругов|кругов")}`}`]), crew.rounds, n => limit({crew: {...teamChoice(id).crew, rounds: Number(n)}})),
      modeLimit("turns", tr("Предел ответов на всю команду"), teamTurns.map(n => [n, tr`До ${`${n} ${tr.count(n, "ответа|ответов|ответов")}`}`]), turns, n => limit({turns: Number(n)})), modeBudget(tokens, n => limit({tokens: n})), spareLimit(choice, limit)],
    // Набранное в поле его не пересоздаёт: иначе щелчок по соседнему полю пришёлся бы в пустоту.
    extra: {shape: "crew", body},
    placeholder: tr`Какой результат нужен? ${names[lead]} соберёт команду и доведёт до цели`
  };
}
function crewCards(run) {
  const {tasks, crew, approved} = run.team, active = isActiveWorkflow(run), last = tasks.length - 1, state = i => run.steps[i]?.status;
  const look = (i, texts) => state(i) === "completed" ? {state: "done", text: texts.done} : state(i) === "running" && active ? {state: "now", text: teamLive(tasks[i])}
    : ["failed", "canceled", "running"].includes(state(i)) ? {state: "warn", text: state(i) === "failed" ? tr("не получилось") : tr("остановлен")} : {state: "wait", text: texts.wait};
  const at = list => list.at(-1), plans = tasks.flatMap((task, i) => i === 0 || task.plan ? [i] : []), lead = at(plans);
  const card = (i, extra) => ({key: String(i), agent: tasks[i].target, name: names[tasks[i].target] || tasks[i].target, label: tasks[i].role, access: taskAccess(run, i), ...spareBadge(tasks[i]), ...extra});
  const cards = [card(lead, {key: "lead", ...look(lead, {wait: tr("соберёт команду"), done: plans.length > 1 ? tr("раздал исправления") : tr("собрал команду")}),
    ...(crew.round > 1 ? {badge: {loop: true, text: String(crew.round), title: tr`Круг ${crew.round} из ${crew.rounds}`}} : {})})];
  const seats = new Map();
  tasks.forEach((task, i) => { if (i > 0 && i < last && !task.plan) seats.set(task.seat, i); });
  for (const [seat, i] of [...seats].sort(([a], [b]) => a - b)) {
    const files = tasks[i].result?.changed?.length || 0;
    cards.push(card(i, {key: "seat" + seat, label: `${tasks[i].role} · ${crewLevels[tasks[i].level] || ""}`, ...look(i, {wait: tasks[i].role, done: files ? `${files} ${tr.count(files, "файл|файла|файлов")}` : tr("без правок")})}));
  }
  if (!seats.size) cards.push({key: "crew", agent: "crew", tint: "amber", name: tr("Исполнители"), text: tr("назовёт главный"), state: "wait"});
  if (crew.check) cards.push({key: "check", agent: "check", tint: "plain", name: tr("Проверка"), label: crew.check,
    ...(crew.testing ? {state: "now", text: crew.check} : !crew.tested ? {state: "wait", text: crew.check} : crew.tested.passed ? {state: "done", text: tr("прошла")} : {state: "warn", text: tr("не прошла")})});
  cards.push(card(last, {key: "reviewer", ...look(last, {wait: tr("подтвердит цель"), done: approved ? tr("цель достигнута") : tr("цель не достигнута")})}));
  return cards;
}
function crewWires(cards) {
  const end = cards.length - 1, check = cards.findIndex(card => card.key === "check"), gate = check < 0 ? end : check;
  const wires = cards.slice(1, gate).flatMap((card, i) => [{from: 0, to: i + 1, wait: cards[0].state !== "done"}, {from: i + 1, to: gate, wait: card.state !== "done"}]);
  return check < 0 ? wires : [...wires, {from: check, to: end, wait: cards[check].state !== "done"}];
}
function crewTitle(run, busy) {
  const {tasks, crew} = run.team, lead = names[tasks[0].target] || tasks[0].target;
  if (crew.testing) return tr`Проверяю: ${crew.check}`;
  if (busy[0] === tasks[0]) return tr`${lead} собирает команду`;
  if (busy[0]?.plan) return tr`Круг ${crew.round}: ${lead} раздаёт исправления`;
  if (busy[0] === tasks.at(-1)) return tr`${names[busy[0].target] || busy[0].target} проверяет, достигнута ли цель`;
  return busy[0]?.round > 1 ? tr`Круг ${crew.round}: команда исправляет` : "";
}
// Окна команды стоят на доске под чатом главного.
async function crewToBoard(run) {
  await teamChange(run, "board");
  window.mecodeViews?.show("canvas");
  await window.mecodeCanvas?.showTeam(teamSource(run));
}
function openTeamSource(run) {
  const id = teamSource(run);
  if (!window.mecodeCanvas?.isOpen() || !mecodeCanvas.show(id)) selectRoom(id);
}

// ---- Запуски ----
function teamSource(run) { return rooms.get(run.room_id)?.parent_id || run.room_id; }
function teamRunsFor(room) {
  return [...workflowRunsByRoom.values()].filter(run => run.team && (run.room_id === room.id || teamSource(run) === room.id)).sort((a, b) => a.created_at - b.created_at);
}
function teamRun(id) { return [...workflowRunsByRoom.values()].find(run => run.id === id); }
function teamMember(room) {
  const run = room.workflow && workflowRunsByRoom.get(room.parent_id);
  if (!run?.team) return null;
  const index = run.team.tasks.findIndex(task => task.result?.room === room.id);
  return index < 0 ? null : {run, index};
}
function keepTeamRun(run) {
  workflowRunsByRoom.set(run.room_id, run);
  trackWorkflow(run);
  paintTeamCards(run.id);
  renderControls();
  renderRooms();
  watchTeams();
}
async function teamChange(run, action, index = null, payload = {}) {
  keepTeamRun(await settingInvoke("team_action", {runId: run.id, action, index, payload}));
}
async function teamResume(run) { keepTeamRun(await settingInvoke("resume_workflow", {runId: run.id})); }
async function teamStop(run) { keepTeamRun(await settingInvoke("cancel_workflow", {runId: run.id})); }

// Пока кто-то работает, состояние обновляется само.
const teamFiles = new Map(); // запуск -> файлы, которые сейчас меняют в копиях
let teamTimer = 0;
function watchTeams() {
  if (teamTimer || ![...workflowRunsByRoom.values()].some(run => run.team && isActiveWorkflow(run))) return;
  teamTimer = setTimeout(async () => {
    try {
      const before = new Map([...workflowRunsByRoom.values()].filter(run => run.team).map(run => [run.id, JSON.stringify(run)]));
      const runs = await loadWorkflowRuns();
      for (const run of runs.filter(run => run.team)) {
        if (isActiveWorkflow(run) && run.team.isolated) {
          const live = await settingInvoke("team_live_files", {runId: run.id}).catch(() => ({}));
          teamFiles.set(run.id, [...new Set([...teamChanged(run), ...Object.values(live).flat()])]);
        }
        if (before.get(run.id) === JSON.stringify(run)) continue;
        trackWorkflow(run);
        paintTeamCards(run.id);
        renderRooms();
      }
      renderControls();
    } catch { /* окно закрывается или ядро перезапускается: следующая попытка разберётся */ }
    teamTimer = 0;
    watchTeams();
  }, 1250);
}
function teamChanged(run) { return [...new Set(run.team.tasks.flatMap(task => task.result?.changed || []))]; }

// ---- Ход работы ----
// Доступ, который агент получил или получит: его назвало ядро, с учётом предела проекта.
function taskAccess(run, i) {
  const task = run.team.tasks[i], level = task.access || task.settings?.permission;
  return !level ? null : task.access ? watcherAccess(level) : workerAccess(null, task.target, level);
}
const spareBadge = task => task.spare ? {badge: {text: tr("запасная"), title: tr("Прежняя модель не справилась или упёрлась в лимит, часть делает запасная")}} : {};
function teamLive(task) { const room = rooms.get(task.result?.room); return room ? modeAction(room, task.target) : tr("начинает"); }
function teamCards(run) {
  if (run.team.crew) return crewCards(run);
  const {tasks, leader, review, approved} = run.team, active = isActiveWorkflow(run);
  const last = tasks.length - 1, cards = [], state = i => run.steps[i]?.status;
  const look = (i, texts) => state(i) === "completed" ? {state: "done", text: texts.done} : state(i) === "running" && active ? {state: "now", text: teamLive(tasks[i])}
    : ["failed", "canceled"].includes(state(i)) || state(i) === "running" ? {state: "warn", text: state(i) === "failed" ? tr("не получилось") : tr("остановлен")} : {state: "wait", text: texts.wait};
  tasks.forEach((task, i) => {
    if (task.fix || task.plan) return;
    const card = {key: String(i), agent: task.target, name: names[task.target] || task.target, label: task.role, access: taskAccess(run, i), ...spareBadge(task)};
    const files = task.result?.changed?.length || 0;
    if (leader && i === 0) Object.assign(card, look(i, {wait: tr("разделит задачу"), done: tr("разделил задачу")}));
    else if (review && i === last) {
      const rounds = 1 + run.team.fixes;
      Object.assign(card, look(i, {wait: tr("сверит итог"), done: approved ? tr("всё сходится") : tr("есть замечания")}));
      if (rounds > 1) card.badge = {text: rounds, loop: true, title: tr`Сверка ${rounds}`};
    } else Object.assign(card, look(i, {wait: task.role, done: files ? `${files} ${tr.count(files, "файл|файла|файлов")}` : tr("без правок")}));
    cards.push(card);
  });
  // Руководитель делит заново сорвавшуюся часть: это видно на его карточке.
  tasks.forEach((task, i) => { if (task.part && state(i) !== "completed") Object.assign(cards[0], look(i, {wait: tr("разделит часть заново")})); });
  // Исправления делает один из исполнителей: это видно на его карточке.
  tasks.forEach((task, i) => {
    if (!task.fix || state(i) === "completed") return;
    const card = cards.find(card => card.agent === task.target && card.key !== "0" && card.key !== String(last));
    if (card) Object.assign(card, look(i, {wait: tr("исправит замечания")}));
  });
  return cards;
}
function teamNames(list) {
  const unique = [...new Set(list)].map(id => names[id] || id);
  return unique.length < 2 ? unique[0] || "" : tr`${unique.slice(0, -1).join(", ")} и ${unique.at(-1)}`;
}
function teamTitle(run) {
  const {tasks, leader, review, pause, awaiting, autopilot} = run.team, busy = tasks.filter((_, i) => run.steps[i]?.status === "running");
  if (awaiting) return tr("Нужно ваше решение");
  if (run.status === "paused") return teamPlanned(run) ? tr("План готов, проверьте задания") : run.error ? tr("Команда дошла до предела") : tr("Команда на паузе");
  if (pause) return tr("Пауза, как только закончатся текущие шаги");
  if (busy[0]?.part) return tr`${names[busy[0].target] || busy[0].target} делит заново часть «${busy[0].part}»`;
  const goal = run.team.crew && crewTitle(run, busy);
  if (goal) return goal;
  if (!busy.length) return tr("Команда собирается");
  if (leader && busy[0] === tasks[0]) return tr`${names[busy[0].target]} делит задачу`;
  if (review && busy[0] === tasks.at(-1)) return tr`${names[busy[0].target]} сверяет итог`;
  if (busy[0].fix) return tr`${names[busy[0].target]} исправляет замечания`;
  if (autopilot) return tr`${names[busy[0].target]} выполняет шаг ${run.completed_steps + 1}`;
  const who = teamNames(busy.map(task => task.target));
  return new Set(busy.map(task => task.target)).size > 1 ? tr`${who} делают свои части` : busy.length > 1 ? tr`${who} делает части задачи` : tr`${who} делает свою часть`;
}
// Руководитель закончил, исполнители ещё не начинали: план ждёт человека.
// То же самое, когда он заново разделил сорвавшуюся часть.
function teamPlanned(run) { return run.team.leader && run.status === "paused" && (run.completed_steps === 1 && run.steps[0]?.status === "completed" || run.team.tasks.some(task => task.fresh)); }

// ---- Сбой исполнителя ----
let teamSwap = null; // {id: запуск/шаг, agent, model, effort} — кому сейчас меняют модель
function teamTroubles(run) {
  return run.team.tasks.map((task, index) => ({task, index})).filter(({task, index}) => task.trouble && ["failed", "canceled"].includes(run.steps[index]?.status));
}
// Кому можно отдать часть: другим исполнителям и запасному, но не проверяющему.
function teamOthers(run, index) {
  const {tasks, crew, review, spare} = run.team, checker = review ? tasks.at(-1).target : "", own = tasks[index].target;
  return [...new Set([...(crew?.pool || []), ...tasks.slice(1, review ? -1 : undefined).filter(task => !task.plan).map(task => task.target), spare])].filter(id => id && id !== own && id !== checker);
}
// Исполнитель работает, но давно ждёт лимит сервиса: его можно заменить, не дожидаясь.
function teamStuck(run) {
  return !isActiveWorkflow(run) ? [] : run.team.tasks.flatMap((task, index) => {
    const entry = run.steps[index]?.status === "running" && task.result?.room && paceStuck(task.result.room, task.target);
    return entry ? [{task, index, entry}] : [];
  });
}
function troubleBody(run) {
  const found = teamTroubles(run), stuck = teamStuck(run);
  return found.length || stuck.length ? {shape: JSON.stringify([found, teamSwap, run.status, stuck.map(({index, entry}) => [index, entry.start, entry.stuck > 1])]), build: () => troubleList(run, found, stuck)} : null;
}
// До выбора замены он стоит в очереди и может продолжить сам. Останавливает его ядро, сделанные правки достаются следующему.
function stuckRow(run, {task, index, entry}) {
  const li = node("li"), box = node("div"), id = run.id + "/" + index, room = rooms.get(teamSource(run)), checker = run.team.review ? run.team.tasks.at(-1).target : "";
  box.append(node("strong", "", `${names[task.target] || task.target} · ${task.part || task.role}`), node("p", "", paceReason(task.target, entry).join(" ")));
  if (teamSwap?.id === id) box.append(swapForm(run, index, (action, at, payload) => async () => { await teamChange(run, action, at, payload); teamSwap = null; }));
  else {
    const row = node("div", "mode-actions"), allowed = agent => task.access ? teamCanRead(agent) : agent !== checker;
    row.append(...paceButtons(task.result.room, room, task.target, {id, allowed, repaint: () => { [teamSwap, paceSwap] = [paceSwap || teamSwap, null]; paintTeamCards(run.id); renderControls(); }}).map(button => modeButton(button, teamSource(run))));
    box.append(row);
  }
  li.append(modeMark(task.target), box);
  return li;
}
function troubleList(run, found, stuck = []) {
  const list = node("ul", "mode-plan mode-trouble"), roomId = teamSource(run), active = isActiveWorkflow(run);
  list.append(...stuck.map(item => stuckRow(run, item)));
  // Остальные работают дальше. Остановившийся запуск после решения продолжается сам.
  const decide = (action, index, payload) => async () => {
    await teamChange(run, action, index, payload);
    teamSwap = null;
    if (!active) await teamResume(run);
  };
  for (const {task, index} of found) {
    const {trouble} = task, li = node("li"), box = node("div"), known = providerIssue(trouble.issue), stopped = run.steps[index].status === "canceled";
    const watches = Boolean(task.access) || task.plan, id = run.id + "/" + index, who = names[trouble.who] || trouble.who;
    box.append(node("strong", "", `${who} · ${task.part || task.role}`), node("p", "", stopped ? tr("Остановлен вами.") : known ? `${known.label}. ${known.hint}` : trCore(trouble.error.split("\n")[0])));
    if (trouble.files?.length) box.append(node("p", "mode-facts", tr`Сделанные правки сохранены: ${trouble.files.slice(0, 6).join(", ")}. Их получит тот, кто продолжит.`));
    if (!stopped) {
      const details = node("details");
      details.append(node("summary", "fold", tr("Технические подробности")), node("pre", "", trCore(trouble.error)));
      box.append(details);
    }
    if (teamSwap?.id === id) box.append(swapForm(run, index, decide));
    else if (trouble.share) box.append(node("p", "mode-facts", tr("Руководитель разделит эту часть, когда остальные закончат.")));
    else {
      const row = node("div", "mode-actions");
      row.append(modeButton({id: "retry", label: tr("Повторить"), main: true, run: decide("retry", index)}, roomId),
        modeButton({id: "swap", label: tr("Сменить модель"), run: () => {
          const {model = "", effort = ""} = task.settings || {};
          const levels = regularEfforts(modelEntry(task.target, model, roomId));
          teamSwap = {id, agent: task.target, model, effort: levels.includes(effort) ? effort : ""};
          paintTeamCards(run.id);
        }}, roomId));
      if (!watches && run.team.leader && teamOthers(run, index).length) row.append(modeButton({id: "share", label: tr("Отдать другим"), title: tr("Руководитель разделит только эту часть заново. План вы увидите до запуска"), run: decide("share", index)}, roomId));
      box.append(row);
    }
    li.append(modeMark(trouble.who), box);
    list.append(li);
  }
  return list;
}
// Агент, модель и рассуждение вместо прежних. Те же поля в чате, который долго ждёт лимит (pace.js).
function swapFields(room, swap, agents, repaint) {
  const models = modelEntries(swap.agent, room?.id).map(entry => [entry.id, entry.name || entry.id]);
  if (!models.some(([id]) => id === swap.model)) models.unshift([swap.model, swap.model === AUTO_MODEL ? autoModelName : swap.model || tr("По умолчанию")]);
  const levels = regularEfforts(modelEntry(swap.agent, swap.model, room?.id));
  const fields = [modeField(room, "agent", tr("Агент"), agents.map(id => [id, names[id] || id]), swap.agent, agent => repaint({agent, model: modelEntries(agent, room?.id)[0]?.id || "", effort: ""})),
    modeField(room, "model", tr("Модель"), models, swap.model, model => repaint({model, effort: ""}))];
  if (levels.length > 1) fields.push(modeField(room, "effort", tr("Рассуждение"), levels.map(level => [level, level ? effortLabels[level] || level : tr("Авто")]), swap.effort, effort => repaint({effort})));
  return fields;
}
function swapForm(run, index, decide) {
  const room = rooms.get(teamSource(run)), task = run.team.tasks[index], watches = Boolean(task.access), checker = run.team.review ? run.team.tasks.at(-1).target : "";
  const form = node("div", "team-swap"), row = node("div", "mode-actions"), swap = teamSwap;
  const repaint = values => { teamSwap = {...swap, ...values}; paintTeamCards(run.id); renderControls(); };
  const agents = modeAgents().filter(id => watches ? teamCanRead(id) : id !== checker);
  form.append(...swapFields(room, swap, agents, repaint));
  row.append(modeButton({id: "go", label: tr("Запустить с этой моделью"), main: true, run: () => decide("replace", index, {target: swap.agent, model: swap.model, effort: swap.effort})()}, teamSource(run)),
    modeButton({id: "cancel", label: tr("Отмена"), run: () => { teamSwap = null; paintTeamCards(run.id); }}, teamSource(run)));
  form.append(row);
  return form;
}

let teamEditing = ""; // запуск/шаг, задание которого сейчас правят
function teamRunView(room, run) {
  const t = run.team, active = isActiveWorkflow(run), cards = teamCards(run), last = cards.length - 1;
  const files = teamFiles.get(run.id) || teamChanged(run), waits = key => cards[key].state === "wait";
  const wires = t.crew ? crewWires(cards) : !t.leader && !t.review ? cards.slice(1).map((_, i) => ({from: i, to: i + 1, wait: waits(i + 1)}))
    : cards.flatMap((_, i) => i === 0 || i === last ? [] : [{from: 0, to: i, wait: cards[0].state !== "done"}, {from: i, to: last, wait: cards[i].state !== "done"}]);
  const planned = teamPlanned(run), buttons = [], troubles = teamTroubles(run).length > 0;
  // Главный уже на доске: его команда садится под ним сама, пока человек не убрал её окна.
  const begun = t.crew ? t.tasks.filter((task, i) => i && !task.plan && task.result?.room) : [], seated = window.mecodeCanvas?.holds(teamSource(run)) && (!begun.length || begun.some(task => mecodeCanvas.holds(task.result.room)));
  if (active) {
    if (!t.pause) buttons.push({id: "pause", label: tr("Пауза"), title: tr("Начатые шаги закончатся, новые не начнутся"), run: () => teamChange(run, "pause")});
    buttons.push({id: "stop", label: tr("Стоп"), run: () => teamStop(run)});
  } else if (!t.awaiting) {
    const spent = run.error && (t.turns >= (t.max_turns || 16) || t.max_tokens && t.tokens >= t.max_tokens);
    buttons.push(spent ? {id: "more", label: tr("Продолжить с новым пределом"), main: true, run: async () => {
      const grown = {turns: Math.min(40, Math.max(t.max_turns || 16, t.turns + 8)), tokens: t.max_tokens ? t.tokens + t.max_tokens : 0};
      await teamChange(run, "limits", null, grown);
      await teamResume(run);
    }} : {id: "go", label: planned ? tr("Начать работу") : tr("Продолжить"), main: true, run: () => teamResume(run)},
    {id: "stop", label: tr("Закончить"), run: () => teamStop(run)});
  }
  if (t.crew && !planned && !seated) buttons.push({id: "board", label: tr("Показать на доске"), title: tr("Окна команды встанут под этим чатом"), run: () => crewToBoard(run)});
  return {
    key: "team-" + run.id, title: teamTitle(run), state: active && !troubles ? "" : "ask", since: run.created_at * 1000, until: active ? 0 : run.updated_at * 1000,
    cards, wires, buttons, body: t.awaiting && !active ? teamQuestion(run) : planned ? teamPlan(run) : troubleBody(run),
    facts: [t.crew?.round ? tr`Круг ${t.crew.round} из ${t.crew.rounds}` : "", files.length ? tr`Изменено в копиях: ${`${files.length} ${tr.count(files.length, "файл|файла|файлов")}`}` : "", modeSpent(t.tokens, t.estimated), tr`${t.turns} из ${t.max_turns || 16} ответов`].filter(Boolean).join(" · "),
    more: {label: tr("Подробнее"), anywhere: true, run: () => openTeamRun(run.id)}
  };
}
// Законченный запуск прежних версий жил в отдельном чате: отсюда открываются его итог и правки.
function teamPastView(run) {
  const result = teamResultView(run);
  return {key: "team-" + run.id, title: result.title, cards: [], wires: [], facts: result.facts.filter(Boolean).join(" · "),
    buttons: result.actions.map(action => ({...action, main: false}))};
}
// План до начала работы: задания можно поправить на месте.
function teamPlan(run) {
  const fresh = run.team.tasks.some(task => task.fresh);
  const parts = run.team.tasks.map((task, index) => ({task, index})).filter(({task, index}) => fresh ? task.fresh : index > 0 && !(run.team.review && index === run.team.tasks.length - 1));
  return {shape: JSON.stringify([parts, teamEditing]), build: () => {
    const list = node("ul", "mode-plan");
    for (const {task, index} of parts) {
      const li = node("li"), box = node("div"), id = run.id + "/" + index;
      const name = node("strong", "", task.role);
      if (task.level) name.append(node("span", "crew-level", crewLevels[task.level]));
      box.append(name);
      li.append(modeMark(task.target), box);
      if (teamEditing === id) {
        const text = node("textarea"), paths = node("input"), row = node("div", "mode-actions");
        text.value = task.instruction;
        text.rows = 5;
        text.setAttribute("aria-label", tr("Задание"));
        paths.value = (task.files || []).join(", ");
        paths.placeholder = tr("Файлы через запятую, например src/cart.js");
        paths.setAttribute("aria-label", tr("Файлы"));
        const level = task.level && settingsSelect(Object.entries(crewLevels).map(([id, name]) => [id, tr`Часть ${name}`]), task.level);
        if (level) { level.className = "mode-limit"; level.setAttribute("aria-label", tr("Насколько трудна часть: по этому подбирается модель")); }
        row.append(modeButton({id: "save", label: tr("Сохранить"), main: true, run: async () => {
          if (!text.value.trim()) return text.focus();
          const files = [...new Set(paths.value.split(/[,\n]/).map(path => path.trim().replaceAll("\\", "/")).filter(Boolean))];
          const {result, ...plain} = task;
          if (level && plain.settings?.model === AUTO_MODEL) Object.assign(plain, {level: level.value, settings: {...plain.settings, effort: level.value}});
          await teamChange(run, "edit", index, {task: {...plain, instruction: text.value, files}, revision: run.team.revision});
          teamEditing = "";
        }}, teamSource(run)), modeButton({id: "cancel", label: tr("Отмена"), run: () => { teamEditing = ""; }}, teamSource(run)));
        box.append(text, paths, ...(level ? [level] : []), row);
        queueMicrotask(() => text.focus());
      } else {
        const files = node("div", "mode-files");
        for (const path of task.files || []) files.append(node("code", "mode-file", path));
        box.append(node("p", "", task.instruction));
        if (task.files?.length) box.append(files);
        li.append(modeButton({id: "edit", label: tr("Изменить"), run: () => { teamEditing = id; }}, teamSource(run), "mode-more"));
      }
      list.append(li);
    }
    return list;
  }};
}
// Запуски прежнего пошагового автопилота могли остаться с вопросом.
function teamQuestion(run) {
  const question = (run.team.tasks[run.completed_steps]?.result?.answer || "").replace(/^MECODE_INPUT:\s*/, "");
  return {shape: "ask" + run.team.revision, build: () => {
    const text = node("textarea"), row = node("div", "mode-actions");
    text.rows = 3;
    text.maxLength = 2000;
    text.setAttribute("aria-label", tr("Ваш ответ"));
    row.append(modeButton({id: "answer", label: tr("Ответить и продолжить"), main: true, run: async () => {
      if (!text.value.trim()) return text.focus();
      await teamChange(run, "answer", null, {answer: text.value.trim(), revision: run.team.revision});
      await teamResume(run);
    }}, teamSource(run)), modeButton({id: "stop", label: tr("Закончить"), run: () => teamStop(run)}, teamSource(run)));
    const box = node("div", "mode-plan");
    box.append(node("p", "", question), text, row);
    return box;
  }};
}

// ---- Карточка в ленте ----
function teamRunId(text) {
  const match = /```mecode-team\r?\n([\s\S]*?)\r?\n```/.exec(String(text || ""));
  try { return match ? JSON.parse(match[1]).run : null; } catch { return null; }
}
function teamCardNode(message, roomId) {
  const id = teamRunId(message.text), box = node("div", "mode-anchor");
  box.dataset.teamRun = id;
  box.dataset.room = roomId;
  fillTeamCard(box);
  if (!teamRun(id)) scheduleInboxScan(0);
  return box;
}
// Запись о переносе правок нужна агентам. Человеку хватает строки: файлы названы на карточке.
const teamMoved = /^(?:Команда агентов выполнила задачу пользователя|A team of agents completed the user's task):/; // i18n: слова ядра
const teamRemoved = /^(?:Пользователь убрал из проекта правки команды|The user removed the team's changes from the project):/; // i18n: слова ядра
function teamNote(message) {
  if (message.author !== "system" || message.kind !== "chat") return "";
  return teamMoved.test(message.text) ? tr("Правки команды перенесены в проект") : teamRemoved.test(message.text) ? tr("Правки команды убраны из проекта") : "";
}
function paintTeamCards(id) {
  for (const box of document.querySelectorAll(`.mode-anchor[data-team-run="${id}"]`)) fillTeamCard(box);
}
function fillTeamCard(box) {
  const run = teamRun(box.dataset.teamRun), shape = JSON.stringify([run || null, run && teamSwap?.id.startsWith(run.id + "/") ? teamSwap : null]);
  if (box.dataset.shape === shape) return;
  box.dataset.shape = shape;
  const open = Boolean(run) && (isActiveWorkflow(run) || run.status === "paused");
  box.replaceChildren(!run || open ? node("div", "context-clear mode-divider", tr("Команда взялась за задачу")) : modeResult(box.dataset.room, teamResultView(run)));
}
const teamFirstLine = text => { const line = String(text || "").split("\n").map(part => part.replace(/^[\s*#>-]+/, "").trim()).find(Boolean) || ""; return line.length > 180 ? line.slice(0, 179) + "…" : line; };
function teamResultView(run) {
  const t = run.team, files = teamChanged(run), done = run.status === "completed", last = t.tasks.length - 1;
  const reviewer = t.review ? names[t.tasks[last].target] || t.tasks[last].target : "";
  const left = done && t.review && !t.approved && !t.autopilot, remarks = left ? teamRemarks(t.tasks[last].result?.answer) : "", told = new Set([teamFirstLine(remarks)]);
  // Замечание, которое исправляли дважды, — одна строка. Неисправленное названо выше, его здесь нет.
  const repeated = task => { const line = teamFirstLine(task.instruction); return Boolean(task.fix) && (told.has(line) || !told.add(line)); };
  const rows = t.tasks.map((task, i) => ({task, i})).filter(({task, i}) => !(t.leader && i === 0) && !task.plan && !(t.review && i === last) && !repeated(task)).map(({task, i}) => {
    const who = names[task.target] || task.target, state = run.steps[i]?.status === "completed" ? "done" : "open", changed = task.result?.changed || [];
    return task.fix ? {state, text: teamFirstLine(task.instruction), note: state === "done" ? tr`${reviewer} нашёл при сверке, ${who} исправил` : tr`${reviewer} нашёл при сверке`}
      : {state, text: task.role, note: [who, changed.slice(0, 4).join(", ") || (state === "done" ? tr("без правок") : trCore(run.steps[i]?.error || "") || tr("не закончено"))].join(" · ")};
  });
  const title = t.applied ? tr("Изменения уже в проекте") : t.dismissed ? tr("Правки команды не перенесены") : t.crew && done ? left ? tr("Круги кончились, а цель не достигнута") : tr("Цель достигнута") : left ? tr("Команда закончила, но замечания остались") : done ? files.length || !t.isolated ? tr("Команда закончила") : tr("Команда закончила, файлы не изменились")
    : run.status === "failed" ? tr("Команда остановилась") : tr("Команда остановлена");
  const actions = [];
  if (!done) actions.push({id: "go", label: tr("Продолжить"), main: true, run: () => teamResume(run)});
  if (left && !t.applied) actions.push({id: "again", label: t.crew ? tr("Ещё один круг") : tr("Исправить ещё раз"), main: true, run: async () => { await teamChange(run, "again"); await teamResume(run); }});
  if (t.isolated && files.length && !t.applied) actions.push({id: "apply", label: done && !left ? tr("Перенести в проект") : tr("Перенести как есть"), main: !actions.length, run: () => teamApply(run)});
  // Пока решения нет, чат остаётся в «Команде», а соседи на доске ждут. Отказ тоже решение.
  if (done && t.isolated && files.length && !t.applied && !t.dismissed) actions.push({id: "dismiss", label: tr("Не переносить"), title: tr("Проект останется как есть. Перенести правки можно будет и позже"), run: () => teamChange(run, "dismiss")});
  if (t.isolated && files.length) actions.push({id: "changes", label: tr("Посмотреть изменения"), run: () => openTeamChanges(run.id)});
  if (t.applied) actions.push({id: "revert", label: tr("Вернуть как было"), title: tr("Убрать из проекта правки команды"), run: () => teamChange(run, "revert")});
  actions.push({id: "more", label: tr("Подробнее"), run: () => openTeamRun(run.id)});
  const crew = [...new Set(t.tasks.map(task => task.target))];
  // Сбой исполнителя назван в его строке. Выше пишем о том, чего в списке нет.
  const apart = t.leader && run.steps[0]?.error || t.review && run.steps[last]?.error || (run.steps.some(step => step.error) ? "" : run.error);
  return {
    state: !done && run.status !== "failed" ? "stopped" : done && !left && (files.length || !t.isolated) ? "ok" : "open", title, crew,
    facts: [`${crew.length} ${tr.count(crew.length, "агент|агента|агентов")}`, t.crew ? `${t.crew.round} ${tr.count(t.crew.round, "круг|круга|кругов")}` : "", modeDuration(run.updated_at - run.created_at), modeSpent(t.tokens, t.estimated)],
    text: run.error ? trCore(apart || "") : remarks, body: teamTroubles(run).length ? () => troubleList(run, teamTroubles(run)) : null,
    rows, files, openFile: t.isolated && !t.applied ? path => openTeamChanges(run.id, path) : null, filesRoom: teamSource(run), actions
  };
}
function teamRemarks(answer) {
  const marker = /^[\s*`_#>]*MECODE_REVIEW:\s*(?:PASS|CHANGES|UNCHECKED)[\s*`_#>]*$/;
  return String(answer || "").split("\n").filter(line => !marker.test(line)).join("\n").trim();
}
async function teamApply(run) {
  const {head, hidden} = await settingInvoke("team_review", {runId: run.id, index: null});
  if (hidden && !await confirmChatAction(tr("Перенести правки?"), tr("В них есть строки, похожие на пароли или ключи. Проверьте, что им место в проекте."), tr("Перенести"))) return;
  await teamChange(run, "apply", null, {head});
}

// ---- Подробности: задания, отчёты, чаты, правки ----
function teamDialog(title) {
  const dialog = node("dialog", "mode-dialog"), head = node("header"), body = node("div", "mode-dialog-body"), foot = node("footer"), error = node("p", "inline-error");
  const heading = node("h2", "", title);
  heading.id = "mode-dialog-title";
  dialog.setAttribute("aria-labelledby", heading.id);
  error.setAttribute("role", "alert");
  head.append(heading, closeButton(() => dialog.close()));
  dialog.append(head, error, body, foot);
  dialog.addEventListener("close", () => dialog.remove());
  document.body.append(dialog);
  dialog.showModal();
  const act = fn => async () => { error.textContent = ""; try { await fn(); } catch (problem) { error.textContent = errorText(problem); } };
  return {dialog, body, foot, act};
}
function openTeamRun(id) {
  const {dialog, body, foot, act} = teamDialog(teamRun(id).team.goal), opened = new Set();
  let shape = "";
  const paint = () => {
    const run = teamRun(id);
    if (!run) return dialog.close();
    const t = run.team, next = JSON.stringify(run);
    for (const live of body.querySelectorAll("[data-live]")) {
      const task = t.tasks[live.dataset.live], room = rooms.get(task?.result?.room);
      if (room) live.textContent = modeAction(room, task.target);
    }
    if (next === shape) return;
    shape = next;
    const scroll = body.scrollTop;
    body.replaceChildren(...t.tasks.map((task, i) => {
      const step = run.steps[i], box = node("section", "mode-member"), head = node("header"), tools = node("div", "mode-actions"), res = task.result || {};
      const label = {queued: tr("ждёт"), running: tr("работает"), completed: tr("готово"), failed: tr("не получилось"), canceled: tr("остановлен")}[step?.status] || "";
      box.dataset.state = step?.status || "queued";
      head.append(modeMark(task.target), node("strong", "", task.role), node("span", "", names[task.target] || task.target), node("small", "", label));
      box.append(head);
      if (task.instruction) box.append(node("p", "", task.instruction));
      if (step?.error) box.append(node("p", "inline-error", trCore(step.error)));
      if (step?.status === "running") { const live = node("p", "mode-live"); live.dataset.live = i; box.append(live); }
      if (res.answer) {
        const report = node("details"), text = node("div", "markdown");
        report.open = opened.has(i);
        report.addEventListener("toggle", () => { if (report.open) opened.add(i); else opened.delete(i); });
        renderMarkdown(text, teamRemarks(res.answer));
        report.append(node("summary", "fold", t.leader && i === 0 || task.plan ? tr("План") : tr("Отчёт")), text);
        box.append(report);
      }
      if (rooms.has(res.room)) tools.append(modeButton({id: "chat", label: tr("Открыть чат"), run: act(() => { dialog.close(); if (!window.mecodeCanvas?.isOpen() || !mecodeCanvas.show(res.room)) selectRoom(res.room); })}, activeId));
      if (res.changed?.length && t.isolated) tools.append(modeButton({id: "files", label: tr`Правки · ${res.changed.length}`, run: act(() => openTeamChanges(id, "", i))}, activeId));
      if (step?.status === "running" && isActiveWorkflow(run)) tools.append(modeButton({id: "stop", label: res.stopped ? tr("Останавливается…") : tr("Остановить этого агента"), run: act(() => teamChange(run, "stop", i))}, activeId));
      if (tools.children.length) box.append(tools);
      return box;
    }));
    const log = node("details", "mode-log");
    log.append(node("summary", "fold", tr("Журнал")), ...(t.log || []).map(line => { const [time, ...rest] = line.split(" · "); return node("p", "", `${time} · ${trCore(rest.join(" · "))}`); }));
    body.append(log);
    body.scrollTop = scroll;
    foot.replaceChildren(node("p", "mode-facts", [tr`Сделано шагов: ${run.completed_steps} из ${run.total_steps}`, modeSpent(t.tokens, t.estimated), tr`${t.turns} из ${t.max_turns || 16} ответов`].filter(Boolean).join(" · ")));
  };
  paint();
  const timer = setInterval(paint, 700);
  dialog.addEventListener("close", () => clearInterval(timer));
}
async function openTeamChanges(id, path = "", index = null) {
  const {dialog, body, foot, act} = teamDialog(index === null ? tr("Изменения команды") : tr`Правки: ${teamRun(id).team.tasks[index].role}`);
  dialog.classList.add("is-wide");
  const waiting = node("p", "mode-facts", tr("Загрузка…"));
  body.append(waiting);
  await act(async () => {
    const {patches, files, hidden, cut} = await settingInvoke("team_review", {runId: id, index}).finally(() => waiting.remove()), run = teamRun(id);
    // Каждый файл отдельно: длинную правку легче читать по частям.
    for (const {name, lines} of patches) {
      const box = node("details", "mode-patch");
      box.open = path ? name === path : files.length < 6;
      box.append(node("summary", "fold", name), lines.length ? reviewPatch(lines) : node("p", "mode-facts", tr("Двоичный или пустой файл: показать нечего.")));
      body.append(box);
      if (name === path) queueMicrotask(() => box.scrollIntoView({block: "start"}));
    }
    if (!files.length) body.append(node("p", "empty-panel", tr("Правок нет.")));
    const notes = [hidden && tr("Строки, похожие на пароли и ключи, скрыты. При переносе они сохранятся."), cut && tr("Показано начало, правок больше.")].filter(Boolean);
    if (notes.length) body.prepend(node("p", "mode-facts", notes.join(" ")));
    if (index === null && !run.team.applied && files.length && !isActiveWorkflow(run)) {
      foot.append(modeButton({id: "apply", label: tr("Перенести в проект"), main: true, run: act(async () => { await teamApply(run); dialog.close(); })}, activeId));
    }
  })();
}
