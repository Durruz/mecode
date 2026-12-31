"use strict";
const {test} = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs"), path = require("node:path"), vm = require("node:vm");
const {modesContext, plain, teamRun} = require("./modes-context.js");
const ui = name => fs.readFileSync(path.join(__dirname, "..", "ui", name), "utf8");
const profiles = {
  v1: {name: "V1", chat_api: {base_url: "https://api.modular.com/v1"}, pace: {requests: 60, tokens: 600000}},
  v2: {name: "V2", chat_api: {base_url: "https://api.modular.com/v1"}, pace: {group: "v1", requests: 180}},
  own: {name: "Свой", chat_api: {base_url: "http://127.0.0.1:8080/v1"}}
};

test("Лимит в минуту · второй ключ той же организации запас не прибавляет", () => {
  const {ctx} = modesContext();
  assert.deepEqual(plain([ctx.paceOf("v1", profiles), ctx.paceMates("v2", profiles)]), [{requests: 60, tokens: 600000}, ["V1"]], "предел самый строгий, как в ядре");
  assert.match(ctx.paceSummary("v2", profiles), /^До 60 запросов и 600.000 токенов в минуту, общий лимит с «V1»$/);
  assert.equal(ctx.paceSummary("own", profiles), "");
});

test("Лимит в минуту · «Команда» предупреждает, когда исполнители делят один предел", () => {
  const limit = {key: "v1", requests: 60, tokens: 0}, {ctx} = modesContext({agents: ["claude", "codex", "acp-deep", "acp-free"]});
  for (const id of ["acp-deep", "acp-free"]) ctx.providerInfo.get(id).limit = limit;
  let chosen = null;
  const choose = values => { chosen = plain(values); };
  const gap = ctx.paceGap({workers: ["acp-deep", "codex", "acp-free"]}, choose);
  assert.match(gap.text, /DeepSeek и FreeHand.*60 запросов в минуту/);
  gap.run();
  assert.deepEqual(chosen, {in_turn: true});
  assert.ok(ctx.sharedPace(["acp-deep", "acp-deep"]), "одно подключение делает две части");
  assert.equal(ctx.paceGap({workers: ["codex", "acp-deep"]}, choose), null);
  assert.ok(ctx.paceGap({workers: ["acp-deep"], crew: {}}, choose), "главный раздаст одному подключению все части");
  assert.equal(ctx.paceGap({workers: ["acp-deep", "acp-free"], in_turn: true}, choose), null);
  assert.equal(ctx.teamSetup(["claude", "codex", "acp-deep"], {in_turn: true}).in_turn, true, "выбор доходит до ядра");
});

test("Лимит в минуту · обратный отсчёт и выбор вместо долгого ожидания", () => {
  const entry = {start: 1, last: 1}, waits = "Ждёт лимит до ";
  const ctx = vm.createContext({names: {}, document: {addEventListener() {}}, parseChanges: () => null, turnEntry: () => entry, STALL_SECONDS: 60, THINK_SECONDS: 300, formatElapsed: ms => ms / 1000 + " с"});
  vm.runInContext(ui("activity.js"), ctx);
  const now = Date.now(), room = {id: "r", busy: ["a"]};
  ctx.rememberAction(entry, waits + (now + 20000), true);
  assert.deepEqual([ctx.liveTurn(room, "a", now).label, entry.stuck], ["Ждёт лимит, 20 с", 0]);
  ctx.rememberAction(entry, `${waits}${now + 5000}, отказ 1`, true);
  assert.equal(entry.stuck, 0, "первый отказ ждём молча");
  ctx.rememberAction(entry, `${waits}${now + 10000}, отказ 2`, true);
  assert.equal(entry.stuck, 2);
  ctx.rememberAction(entry, "Ждёт ответа модели", true);
  assert.equal(entry.stuck, 0);
  ctx.rememberAction(entry, waits + (now + 90000), true);
  assert.equal(entry.stuck, 1, "дольше минуты: предлагаем замену");
  assert.equal(entry.recent.length, 0, "ожидание не засоряет список шагов");
});

test("Лимит в минуту · замена не предлагает тех, кто ждёт в той же очереди", () => {
  const entry = {start: 5, stuck: 2}, run = teamRun(["completed", "completed", "running", "queued"]);
  run.team.tasks[2].result = {room: "part", changed: []};
  const {ctx} = modesContext({agents: ["claude", "codex", "acp-deep", "acp-free"], turnEntry: () => entry, modelEntries: () => [{id: "m1"}, {id: "m2"}]});
  ctx.rooms.set("part", {id: "part", busy: ["acp-deep"]});
  for (const id of ["acp-deep", "codex"]) ctx.providerInfo.get(id).limit = {key: "v1", requests: 60, tokens: 0};
  ctx.providerInfo.get("claude").enabled = false;
  assert.deepEqual(plain(ctx.paceOptions(ctx.rooms.get("r1"), "acp-deep")), {model: "m1", agent: "acp-free"});
  assert.deepEqual(plain(ctx.teamStuck(run).map(item => item.index)), [2]);
  ctx.paceButtons("part", ctx.rooms.get("r1"), "acp-deep", {id: "run/2", repaint() {}})[0].run();
  assert.equal(ctx.teamStuck(run).length, 0, "«Подождать» убирает предложение до конца хода");
});
