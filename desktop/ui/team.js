"use strict";
// «Команда»: один агент делит задачу, несколько делают части каждый в своей копии проекта, ещё один сверяет итог.
// Порядок ведёт desktop/src/workflows/team.rs. Запуск живёт отдельно от чата, в чате от него остаётся запись
// с номером: по ней карточка в ленте берёт свежее состояние запуска.

const teamChoiceKey = "mecode.team";
const teamTurns = [8, 16, 24, 40];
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
  return {lead, workers, reviewer, turns: teamTurns.includes(saved.turns) ? saved.turns : 16, tokens: Number(saved.tokens) || 0};
}
function teamChoice() { return teamSetup(modeAgents(), modeSaved(teamChoiceKey, {})); }
function teamPick(role, id) {
  const choice = teamChoice(), next = {...choice, workers: [...choice.workers]};
  if (role === "lead") next.lead = id;
  else if (role === "reviewer") {
    next.reviewer = id;
    // Проверяющий не делает части: его место занимает прежний проверяющий.
    next.workers = next.workers.map(worker => worker === id ? choice.reviewer : worker);
  } else {
    next.workers[Number(role)] = id;
    const readers = modeAgents().filter(teamCanRead);
    if (!readers.some(reader => !next.workers.includes(reader))) next.workers = next.workers.map(() => id);
  }
  modeSave(teamChoiceKey, next);
}
function teamResize(count) {
  const choice = teamChoice(), others = modeAgents().filter(id => id !== choice.reviewer);
  const workers = Array.from({length: count}, (_, i) => choice.workers[i] || others[i % others.length]);
  modeSave(teamChoiceKey, {...choice, workers});
}
// Исполнитель работает в копии проекта, поэтому права на правки ему нужны всегда, а большие берутся из чата.
function teamSettings(room, agent, reading) {
  const {model = "", effort = "", fast = false} = composerAgentSettings(room, agent) || {};
  const now = effectivePermission(composerAgentSettings(room, agent), room, agent);
  return {model, effort, fast, permission: reading ? "read" : ["auto", "full"].includes(now) ? now : "edits"};
}

modes.team = {
  reason: () => !window.__TAURI__?.core?.invoke ? tr("Работает в приложении Mecode для Windows") : teamChoice() ? "" : tr("Нужны два агента. Подключите ещё одного"),
  setup(room) {
    const {lead, workers, reviewer, turns, tokens} = teamChoice(), last = workers.length + 1;
    return {
      cards: [{key: "lead", role: true, agent: lead, name: names[lead], text: tr("делит задачу"), label: tr("Кто делит задачу")},
        ...workers.map((agent, i) => ({key: String(i), role: true, agent, name: names[agent], label: tr`Кто делает часть ${i + 1}`,
          text: workers.length > 1 ? tr`делает часть ${i + 1}` : tr("делает")})),
        {key: "reviewer", role: true, agent: reviewer, name: names[reviewer], text: tr("сверяет итог"), label: tr("Кто сверяет итог")}],
      wires: workers.flatMap((_, i) => [{from: 0, to: i + 1}, {from: i + 1, to: last}]),
      text: teamCopying.has(room?.id) ? tr("Готовлю копию проекта для команды…") : tr("Каждый работает в своей копии проекта. В проект правки попадут, когда вы согласитесь."),
      gap: null,
      limits: [modeLimit("workers", tr("Сколько агентов делают части"), [1, 2, 3, 4].map(n => [n, `${n} ${tr.count(n, "исполнитель|исполнителя|исполнителей")}`]), workers.length,
        n => { teamResize(Number(n)); renderControls(); }),
      modeLimit("turns", tr("Предел ответов на всю команду"), teamTurns.map(n => [n, tr`До ${`${n} ${tr.count(n, "ответа|ответов|ответов")}`}`]), turns,
        n => { modeSave(teamChoiceKey, {...teamChoice(), turns: Number(n)}); renderControls(); }),
      modeBudget(tokens, n => { modeSave(teamChoiceKey, {...teamChoice(), tokens: n}); renderControls(); })],
      placeholder: tr`Опишите большую задачу. ${names[lead]} разделит её на части`
    };
  },
  role(key) {
    const choice = teamChoice(), pick = id => teamPick(key, id);
    const reading = id => teamCanRead(id) ? "" : tr("не умеет только читать");
    if (key === "lead") return {title: tr("Кто делит задачу"), agent: choice.lead, pick, refuse: reading,
      note: tr("Смотрит проект и раздаёт части. План вы увидите до начала работы.")};
    if (key === "reviewer") return {title: tr("Кто сверяет итог"), agent: choice.reviewer, pick, refuse: reading,
      note: tr("Смотрит правки всех вместе. Замечания исполнители исправят сами, до двух раз.")};
    return {title: tr`Кто делает часть ${Number(key) + 1}`, agent: choice.workers[Number(key)], access: "edits", pick,
      note: tr("Работает в копии проекта, ваши файлы не тронет.")};
  },
  async start(id, goal, attachments) {
    const {lead, workers, reviewer, turns, tokens} = teamChoice(), room = rooms.get(id);
    const task = (target, role, reading) => ({target, role, instruction: "", settings: teamSettings(room, target, reading)});
    // Большой проект копируется не сразу: говорим, чего ждём.
    const slow = setTimeout(() => { teamCopying.add(id); renderControls(); }, 700);
    try {
      keepTeamRun(await settingInvoke("start_team", {roomId: id, team: {
        goal, isolated: true, parallel: true, leader: true, review: true, max_turns: turns, max_tokens: tokens, minutes: 30,
        tasks: [task(lead, tr("Руководитель"), true), ...workers.map((agent, i) => task(agent, tr`Часть ${i + 1}`, false)), task(reviewer, tr("Проверяющий"), true)]
      }, attachments}));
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
      buttons: [{id: "back", label: tr("К задаче"), main: true, run: () => selectRoom(teamSource(member.run))}]}];
    return teamRunsFor(room).filter(run => isActiveWorkflow(run) || run.status === "paused" || run.room_id === room.id)
      .map(run => isActiveWorkflow(run) || run.status === "paused" ? teamRunView(room, run) : teamPastView(run));
  }
};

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
function teamCards(run) {
  const {tasks, leader, review, approved} = run.team, active = isActiveWorkflow(run);
  const last = tasks.length - 1, cards = [], state = i => run.steps[i]?.status;
  const live = task => { const room = rooms.get(task.result?.room); return room ? modeAction(room, task.target) : tr("начинает"); };
  const look = (i, texts) => state(i) === "completed" ? {state: "done", text: texts.done} : state(i) === "running" && active ? {state: "now", text: live(tasks[i])}
    : ["failed", "canceled"].includes(state(i)) || state(i) === "running" ? {state: "warn", text: state(i) === "failed" ? tr("не получилось") : tr("остановлен")} : {state: "wait", text: texts.wait};
  tasks.forEach((task, i) => {
    if (task.fix) return;
    const card = {key: String(i), agent: task.target, name: names[task.target] || task.target, label: task.role};
    const files = task.result?.changed?.length || 0;
    if (leader && i === 0) Object.assign(card, look(i, {wait: tr("разделит задачу"), done: tr("разделил задачу")}));
    else if (review && i === last) {
      const rounds = 1 + run.team.fixes;
      Object.assign(card, look(i, {wait: tr("сверит итог"), done: approved ? tr("всё сходится") : tr("есть замечания")}));
      if (rounds > 1) card.badge = {text: rounds, loop: true, title: tr`Сверка ${rounds}`};
    } else Object.assign(card, look(i, {wait: task.role, done: files ? `${files} ${tr.count(files, "файл|файла|файлов")}` : tr("без правок")}));
    cards.push(card);
  });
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
  if (!busy.length) return tr("Команда собирается");
  if (leader && busy[0] === tasks[0]) return tr`${names[busy[0].target]} делит задачу`;
  if (review && busy[0] === tasks.at(-1)) return tr`${names[busy[0].target]} сверяет итог`;
  if (busy[0].fix) return tr`${names[busy[0].target]} исправляет замечания`;
  if (autopilot) return tr`${names[busy[0].target]} выполняет шаг ${run.completed_steps + 1}`;
  const who = teamNames(busy.map(task => task.target));
  return new Set(busy.map(task => task.target)).size > 1 ? tr`${who} делают свои части` : busy.length > 1 ? tr`${who} делает части задачи` : tr`${who} делает свою часть`;
}
// Руководитель закончил, исполнители ещё не начинали: план ждёт человека.
function teamPlanned(run) { return run.team.leader && run.status === "paused" && run.completed_steps === 1 && run.steps[0]?.status === "completed"; }

let teamEditing = ""; // запуск/шаг, задание которого сейчас правят
function teamRunView(room, run) {
  const t = run.team, active = isActiveWorkflow(run), cards = teamCards(run), last = cards.length - 1;
  const files = teamFiles.get(run.id) || teamChanged(run), waits = key => cards[key].state === "wait";
  const wires = !t.leader && !t.review ? cards.slice(1).map((_, i) => ({from: i, to: i + 1, wait: waits(i + 1)}))
    : cards.flatMap((_, i) => i === 0 || i === last ? [] : [{from: 0, to: i, wait: cards[0].state !== "done"}, {from: i, to: last, wait: cards[i].state !== "done"}]);
  const planned = teamPlanned(run), buttons = [];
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
  return {
    key: "team-" + run.id, title: teamTitle(run), state: active ? "" : "ask", since: run.created_at * 1000, until: active ? 0 : run.updated_at * 1000,
    cards, wires, buttons, body: t.awaiting && !active ? teamQuestion(run) : planned ? teamPlan(run) : null,
    facts: [files.length ? tr`Изменено в копиях: ${`${files.length} ${tr.count(files.length, "файл|файла|файлов")}`}` : "", modeSpent(t.tokens, t.estimated), tr`${t.turns} из ${t.max_turns || 16} ответов`].filter(Boolean).join(" · "),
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
  const parts = run.team.tasks.map((task, index) => ({task, index})).filter(({index}) => index > 0 && !(run.team.review && index === run.team.tasks.length - 1));
  return {shape: JSON.stringify([parts, teamEditing]), build: () => {
    const list = node("ul", "mode-plan");
    for (const {task, index} of parts) {
      const li = node("li"), box = node("div"), id = run.id + "/" + index;
      box.append(node("strong", "", task.role));
      li.append(modeMark(task.target), box);
      if (teamEditing === id) {
        const text = node("textarea"), paths = node("input"), row = node("div", "mode-actions");
        text.value = task.instruction;
        text.rows = 5;
        text.maxLength = 4000;
        text.setAttribute("aria-label", tr("Задание"));
        paths.value = (task.files || []).join(", ");
        paths.placeholder = tr("Файлы через запятую, например src/cart.js");
        paths.setAttribute("aria-label", tr("Файлы"));
        row.append(modeButton({id: "save", label: tr("Сохранить"), main: true, run: async () => {
          if (!text.value.trim()) return text.focus();
          const files = [...new Set(paths.value.split(/[,\n]/).map(path => path.trim().replaceAll("\\", "/")).filter(Boolean))];
          const {result, ...plain} = task;
          await teamChange(run, "edit", index, {task: {...plain, instruction: text.value.trim(), files}, revision: run.team.revision});
          teamEditing = "";
        }}, teamSource(run)), modeButton({id: "cancel", label: tr("Отмена"), run: () => { teamEditing = ""; }}, teamSource(run)));
        box.append(text, paths, row);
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
  const run = teamRun(box.dataset.teamRun), shape = JSON.stringify(run || null);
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
  const rows = t.tasks.map((task, i) => ({task, i})).filter(({task, i}) => !(t.leader && i === 0) && !(t.review && i === last) && !repeated(task)).map(({task, i}) => {
    const who = names[task.target] || task.target, state = run.steps[i]?.status === "completed" ? "done" : "open", changed = task.result?.changed || [];
    return task.fix ? {state, text: teamFirstLine(task.instruction), note: state === "done" ? tr`${reviewer} нашёл при сверке, ${who} исправил` : tr`${reviewer} нашёл при сверке`}
      : {state, text: task.role, note: [who, changed.slice(0, 4).join(", ") || (state === "done" ? tr("без правок") : trCore(run.steps[i]?.error || "") || tr("не закончено"))].join(" · ")};
  });
  const title = t.applied ? tr("Изменения уже в проекте") : left ? tr("Команда закончила, но замечания остались") : done ? files.length || !t.isolated ? tr("Команда закончила") : tr("Команда закончила, файлы не изменились")
    : run.status === "failed" ? tr("Команда остановилась") : tr("Команда остановлена");
  const actions = [];
  if (!done) actions.push({id: "go", label: tr("Продолжить"), main: true, run: () => teamResume(run)});
  if (left && !t.applied) actions.push({id: "again", label: tr("Исправить ещё раз"), main: true, run: async () => { await teamChange(run, "again"); await teamResume(run); }});
  if (t.isolated && files.length && !t.applied) actions.push({id: "apply", label: done && !left ? tr("Перенести в проект") : tr("Перенести как есть"), main: !actions.length, run: () => teamApply(run)});
  if (t.isolated && files.length) actions.push({id: "changes", label: tr("Посмотреть изменения"), run: () => openTeamChanges(run.id)});
  if (t.applied) actions.push({id: "revert", label: tr("Вернуть как было"), title: tr("Убрать из проекта правки команды"), run: () => teamChange(run, "revert")});
  actions.push({id: "more", label: tr("Подробнее"), run: () => openTeamRun(run.id)});
  const crew = [...new Set(t.tasks.map(task => task.target))];
  // Сбой исполнителя назван в его строке. Выше пишем о том, чего в списке нет.
  const apart = t.leader && run.steps[0]?.error || t.review && run.steps[last]?.error || (run.steps.some(step => step.error) ? "" : run.error);
  return {
    state: !done && run.status !== "failed" ? "stopped" : done && !left && (files.length || !t.isolated) ? "ok" : "open", title, crew,
    facts: [`${crew.length} ${tr.count(crew.length, "агент|агента|агентов")}`, modeDuration(run.updated_at - run.created_at), modeSpent(t.tokens, t.estimated)],
    text: run.error ? trCore(apart || "") : remarks,
    rows, files, openFile: t.isolated && !t.applied ? path => openTeamChanges(run.id, path) : null, filesRoom: teamSource(run), actions
  };
}
function teamRemarks(answer) { return String(answer || "").split("\n").filter(line => !line.includes("MECODE_REVIEW:")).join("\n").trim(); }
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
        text.innerHTML = markdown.render(teamRemarks(res.answer));
        report.append(node("summary", "fold", t.leader && i === 0 ? tr("План") : tr("Отчёт")), text);
        box.append(report);
      }
      if (rooms.has(res.room)) tools.append(modeButton({id: "chat", label: tr("Открыть чат"), run: act(() => { dialog.close(); selectRoom(res.room); })}, activeId));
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
    const {patch, files, hidden, cut} = await settingInvoke("team_review", {runId: id, index}).finally(() => waiting.remove()), run = teamRun(id);
    // Каждый файл отдельно: длинную правку легче читать по частям.
    for (const part of patch.split(/^(?=diff --git )/m).filter(Boolean)) {
      const name = files.find(file => part.startsWith(`diff --git a/${file} b/${file}`)) || part.slice(11).split("\n")[0];
      const box = node("details", "mode-patch");
      box.open = path ? name === path : files.length < 6;
      // Служебные строки Git человеку ничего не говорят.
      const lines = part.split("\n").slice(1), at = lines.findIndex(line => line.startsWith("@@"));
      box.append(node("summary", "fold", name), at < 0 ? node("p", "mode-facts", tr("Двоичный или пустой файл: показать нечего.")) : reviewPatch(lines.slice(at).join("\n")));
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
