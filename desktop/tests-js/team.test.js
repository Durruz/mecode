"use strict";
const {test} = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs"), path = require("node:path"), vm = require("node:vm");
const {modesContext, plain, teamRun} = require("./modes-context.js");
const PLANNED = ["completed", "queued", "queued", "queued"], DONE = Array(4).fill("completed");
const files = (run, changed) => { changed.forEach((list, i) => { run.team.tasks[i + 1].result = {changed: list}; }); return run; };

test("Команда · руководитель и проверяющий отделены от исполнителей", () => {
  const {ctx} = modesContext();
  const choice = plain(ctx.teamSetup(["claude", "codex", "acp-deep"]));
  assert.deepEqual([choice.lead, choice.workers, choice.reviewer, choice.turns], ["claude", ["codex", "acp-deep"], "claude", 16]);
  // Два агента: второй делает обе части, первый их не проверял бы сам у себя.
  assert.deepEqual(plain(ctx.teamSetup(["codex", "acp-deep"])).workers, ["acp-deep", "acp-deep"]);
  assert.equal(ctx.teamSetup(["claude"]), null);
  // FreeHand не умеет только читать: руководить и проверять он не может.
  const free = plain(modesContext({agents: ["acp-free", "codex"]}).ctx.teamSetup(["acp-free", "codex"], {lead: "acp-free", reviewer: "acp-free"}));
  assert.deepEqual([free.lead, free.reviewer, free.workers], ["codex", "codex", ["acp-free", "acp-free"]]);
});

test("Команда · смена роли не даёт агенту проверять свою работу", () => {
  const {ctx} = modesContext(), now = () => { const {lead, workers, reviewer} = ctx.teamChoice(); return plain([lead, workers, reviewer]); };
  ctx.teamPick("reviewer", "codex");
  assert.deepEqual(now(), ["claude", ["claude", "acp-deep"], "codex"], "прежний проверяющий занял место исполнителя");
  ctx.teamPick("1", "codex");
  assert.ok(!now()[1].includes(now()[2]), now().join(" / "));
  ctx.teamPick("lead", "acp-deep");
  assert.equal(now()[0], "acp-deep");
  ctx.teamResize(4);
  assert.equal(now()[1].length, 4);
  assert.ok(!now()[1].includes(now()[2]));
  ctx.teamResize(1);
  assert.equal(now()[1].length, 1);
});

test("Команда · исполнителю всегда можно менять свою копию, остальные только читают", () => {
  const {ctx} = modesContext(), room = ctx.rooms.get("r1");
  room.agents = {codex: {permission: "read", model: "m"}, claude: {permission: "auto"}};
  assert.deepEqual(plain(ctx.teamSettings(room, "codex", false)), {model: "m", effort: "", fast: false, permission: "edits"});
  assert.equal(ctx.teamSettings(room, "claude", false).permission, "auto");
  assert.equal(ctx.teamSettings(room, "claude", true).permission, "read");
});

test("Команда · заголовок и кнопки меняются вместе с ходом работы", () => {
  const {ctx} = modesContext(), room = ctx.rooms.get("r1");
  const view = (...args) => { const got = ctx.teamRunView(room, teamRun(...args)); return [got.title, plain(got.buttons.map(button => button.label))]; };
  assert.deepEqual(view(["running", "queued", "queued", "queued"]), ["Claude делит задачу", ["Пауза", "Стоп"]]);
  assert.deepEqual(view(PLANNED, {}, {status: "paused"}), ["План готов, проверьте задания", ["Начать работу", "Закончить"]]);
  assert.equal(view(["completed", "running", "running", "queued"])[0], "Codex и DeepSeek делают свои части");
  assert.equal(view(["completed", "completed", "running", "queued"])[0], "DeepSeek делает свою часть");
  assert.deepEqual(view(["completed", "running", "completed", "queued"], {pause: true}), ["Пауза, как только закончатся текущие шаги", ["Стоп"]]);
  assert.equal(view(["completed", "completed", "completed", "running"])[0], "Claude сверяет итог");
  assert.deepEqual(view(["completed", "completed", "completed", "queued"], {turns: 16}, {status: "paused", error: "Достигнут лимит команды."}), ["Команда дошла до предела", ["Продолжить с новым пределом", "Закончить"]]);
  assert.deepEqual(view(["completed", "completed", "completed", "queued"], {}, {status: "paused"}), ["Команда на паузе", ["Продолжить", "Закончить"]]);
});

test("Команда · законченный запуск прежней версии открывается из своего чата", () => {
  const {ctx, get} = modesContext(), run = files(teamRun(DONE, {approved: true}, {status: "completed"}), [["a.js"], []]);
  ctx.workflowRunsByRoom.set("team", run);
  ctx.rooms.set("team", {id: "team", workflow: true, parent_id: "r1"});
  const [view] = get("modes").team.runs(ctx.rooms.get("team"));
  assert.deepEqual([view.title, plain(view.buttons.map(button => button.label))], ["Команда закончила", ["Перенести в проект", "Посмотреть изменения", "Подробнее"]]);
  assert.equal(get("modes").team.runs(ctx.rooms.get("r1")).length, 0, "в чате с задачей итог стоит в ленте");
});

test("Команда · исправление видно на карточке исполнителя, а не отдельным агентом", () => {
  const {ctx} = modesContext(), run = teamRun(["completed", "completed", "completed", "running", "queued"], {fixes: 1});
  run.team.tasks.splice(3, 0, {target: "acp-deep", role: "Исправление", instruction: "b.js: пустая корзина", fix: true, result: {}});
  const cards = ctx.teamCards(run);
  assert.deepEqual(plain(cards.map(card => [card.agent, card.state])), [["claude", "done"], ["codex", "done"], ["acp-deep", "now"], ["claude", "wait"]]);
  assert.equal(cards[3].badge.text, 2, "вторая сверка");
  assert.equal(ctx.teamTitle(run), "DeepSeek исправляет замечания");
});

test("Команда · итог не выдаёт остановленную или спорную работу за готовую", () => {
  const {ctx} = modesContext();
  const view = run => { const got = ctx.teamResultView(run); return [got.state, got.title, plain(got.actions.map(action => action.label))]; };
  const done = (team = {}) => files(teamRun(DONE, {approved: true, ...team}, {status: "completed"}), [["a.js"], ["b.js"]]);
  assert.deepEqual(view(done()), ["ok", "Команда закончила", ["Перенести в проект", "Посмотреть изменения", "Подробнее"]]);
  assert.deepEqual(view(done({applied: true})), ["ok", "Изменения уже в проекте", ["Посмотреть изменения", "Вернуть как было", "Подробнее"]]);
  assert.deepEqual(view(done({approved: false})), ["open", "Команда закончила, но замечания остались", ["Исправить ещё раз", "Перенести как есть", "Посмотреть изменения", "Подробнее"]]);
  assert.deepEqual(view(teamRun(DONE, {approved: true}, {status: "completed"})), ["open", "Команда закончила, файлы не изменились", ["Подробнее"]]);
  const failed = files(teamRun(["completed", "completed", "failed", "queued"], {}, {status: "failed", error: "Сервер не отвечает"}), [["a.js"], []]);
  failed.steps[2].error = "Сервер не отвечает";
  assert.deepEqual(view(failed), ["open", "Команда остановилась", ["Продолжить", "Перенести как есть", "Посмотреть изменения", "Подробнее"]]);
  const rows = plain(ctx.teamResultView(failed).rows);
  assert.deepEqual(rows.map(row => [row.state, row.note]), [["done", "Codex · a.js"], ["open", "DeepSeek · Сервер не отвечает"]]);
  assert.equal(ctx.teamResultView(failed).text, "", "сбой исполнителя назван один раз, в его строке");
  const silent = teamRun(["completed", "completed", "completed", "failed"], {}, {status: "failed", error: "Шаг 4: Проверяющий не назвал итог."});
  silent.steps[3].error = "Проверяющий не назвал итог.";
  assert.equal(ctx.teamResultView(silent).text, "Проверяющий не назвал итог.");
  // Замечание, которое исправляли дважды, — одна строка. Неисправленное названо текстом карточки.
  const again = done({approved: false}), fix = text => ({target: "codex", role: "Исправление", instruction: text, fix: true, result: {changed: []}});
  again.team.tasks.splice(3, 0, fix("a.js: ошибка"), fix("a.js: ошибка"), fix("b.js: пусто"));
  again.steps.push({status: "completed"}, {status: "completed"}, {status: "completed"});
  again.team.tasks.at(-1).result = {answer: "MECODE_REVIEW: CHANGES\nb.js: пусто"};
  assert.equal(ctx.teamResultView(again).text, "b.js: пусто");
  assert.deepEqual(plain(ctx.teamResultView(again).rows.map(row => row.text)), ["Часть 1", "Часть 2", "a.js: ошибка"]);
  assert.equal(view(teamRun(["completed", "canceled", "canceled", "queued"], {}, {status: "canceled"}))[0], "stopped");
});

test("Команда · запись о переносе видит агент, человеку хватает строки", () => {
  const {ctx} = modesContext(), note = (text, author = "system") => ctx.teamNote({author, kind: "chat", text});
  assert.equal(note("Команда агентов выполнила задачу пользователя: Корзина\nВ проект перенесены файлы: a.js"), "Правки команды перенесены в проект");
  assert.equal(note("The user removed the team's changes from the project: a.js"), "Правки команды убраны из проекта");
  assert.equal(note("Команда агентов выполнила задачу пользователя: x", "user"), "");
  assert.equal(note("Обычная запись"), "");
});

test("Команда · номер запуска из записи в чате", () => {
  const {teamRunId} = modesContext().ctx;
  assert.equal(teamRunId('Команда взялась за задачу.\n\n```mecode-team\n{"run":"abc"}\n```'), "abc");
  assert.equal(teamRunId("```mecode-team\nне json\n```"), null);
  assert.equal(teamRunId("Обычный текст"), null);
});

test('Команда · мобильный режим просмотра не отправляет команды',async()=>{
  const html=fs.readFileSync(path.resolve(__dirname,'../../crates/mecode-server/web/index.html'),'utf8');
  const js=html.split('<script type="module">')[1].split('</script>')[0];
  const calls=[];
  const controls=vm.runInNewContext(js.slice(js.indexOf('async function controlTeam('),js.indexOf('async function showTeams('))+';controlTeam',
    {caps:{readonly:true},teamPanel:{open:true},api:(...args)=>calls.push(args),confirm:()=>true});
  await controls({id:'run'},'stop',1);
  assert.equal(calls.length,0);
  new vm.Script('(async()=>{'+js+'})()');
});
