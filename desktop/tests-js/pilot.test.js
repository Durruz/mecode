"use strict";
const {test} = require("node:test");
const assert = require("node:assert/strict");
const {modesContext, plain} = require("./modes-context.js");

const run = (values = {}) => ({id: "p", objective: "Все тесты проходят", agent: "acp-deep", status: "active", rounds: 2, max_rounds: 50, max_minutes: 120,
  started_at: "2026-01-01T00:00:00Z", spent: 0, queue: [], steps: [], reason: null, hold: false, ...values});

test("Автопилот: подходит любой включённый агент, пределы берутся из известных", () => {
  const {ctx} = modesContext();
  assert.equal(ctx.pilotSetup(["acp-deep"], {}).agent, "acp-deep");
  assert.equal(ctx.pilotSetup([], {}), null);
  assert.deepEqual(plain(ctx.pilotSetup(["claude", "codex"], {agent: "codex", minutes: 7, steps: 20, tokens: 500000}, "claude")), {agent: "codex", minutes: 120, steps: 20, tokens: 500000});
  assert.equal(ctx.pilotSetup(["claude", "codex"], {agent: "ушёл"}, "codex").agent, "codex", "сначала тот, с кем говорят в чате");
  assert.deepEqual(plain(ctx.pilotGoals("\n  Первая \r\n\nВторая  ")), ["Первая", "Вторая"]);
  assert.deepEqual([30, 60, 120, 1440].map(ctx.pilotTime), ["30 минут", "1 часа", "2 часов", "24 часов"]);
});

test("Автопилот: запуск отправляет цель, пределы и очередь, а чат остаётся за тем же агентом", async () => {
  const {ctx, get, asked} = modesContext();
  ctx.setChatMode("r1", "autopilot");
  ctx.pilotPick({agent: "acp-deep", steps: 20});
  get("pilotQueues").set("r1", "Документация\nСсылки");
  await get("modes").autopilot.start("r1", "Все тесты проходят", ["a1"]);
  assert.deepEqual(plain(asked.filter(([, url]) => !url.endsWith("/mode"))), [
    ["POST", "/api/rooms/r1/persistent", {agent: "acp-deep", objective: "Все тесты проходят", max_minutes: 120, max_rounds: 20, queue: ["Документация", "Ссылки"], attachments: ["a1"]}],
    ["PUT", "/api/rooms/r1/target", {target: "acp-deep"}]]);
  assert.equal(ctx.chatMode("r1"), "", "следующее сообщение — обычное");
  assert.equal(get("pilotQueues").size, 0);
});

test("Автопилот: следующие цели хранит сам чат, другим они не достаются", async () => {
  const {ctx, get, asked} = modesContext();
  ctx.rooms.set("r2", {id: "r2", agents: {}, busy: []});
  ctx.setChatMode("r1", "autopilot");
  ctx.pilotPick({queue: ["Документация"], minutes: 60}, "r1");
  ctx.pilotPick({steps: 10}, "r1");
  assert.deepEqual(plain(ctx.pilotChoice("r1")), {agent: "claude", minutes: 60, steps: 10, tokens: 0, queue: ["Документация"]});
  ctx.setChatMode("r2", "autopilot");
  assert.deepEqual(plain(ctx.pilotChoice("r2")), {agent: "claude", minutes: 60, steps: 10, tokens: 0});
  await get("modes").autopilot.start("r1", "Цель", []);
  assert.deepEqual(plain(asked.find(([, url]) => url.endsWith("/persistent"))[2].queue), ["Документация"]);
});

test("Автопилот: карточка хода называет причину остановки и предлагает нужное действие", () => {
  const {ctx} = modesContext();
  const view = values => ctx.pilotRunView({id: "r1", busy: [], persistent: run(values)}), labels = values => plain(view(values).buttons.map(button => button.label));
  assert.equal(view({}).title, "DeepSeek идёт к цели");
  assert.deepEqual(labels({}), ["Пауза", "Стоп"]);
  const paused = {status: "paused", paused_at: "2026-01-01T00:10:00Z"};
  assert.deepEqual(labels({...paused, reason: "Пауза пользователя"}), ["Продолжить", "Закончить"]);
  assert.equal(view({...paused, reason: "Пауза пользователя"}).cards[1].text, "на паузе");
  assert.equal(view({...paused, reason: "Достигнут лимит раундов"}).cards[1].text, "шаги кончились");
  assert.equal(view({...paused, reason: "Три сбойных раунда подряд"}).cards[1].text, "три сбоя подряд");
  assert.equal(view({...paused, reason: "Агент отключён"}).cards[1].text, "Агент отключён", "незнакомую причину показываем словами ядра");
  assert.deepEqual(labels({...paused, reason: "Достигнут лимит раундов"}), ["Дать ещё столько же шагов", "Закончить"]);
  assert.deepEqual(labels({...paused, reason: "Истёк лимит времени"}), ["Дать ещё столько же времени", "Закончить"]);
  assert.deepEqual(labels({...paused, reason: "Достигнут бюджет токенов"}), ["Дать ещё столько же токенов", "Закончить"]);
  assert.equal(view({...paused, hold: true, reason: "Агент ждёт вашего ответа"}).title, "DeepSeek ждёт вашего ответа");
  assert.match(view({retry_at: new Date(Date.now() + 9500).toISOString()}).cards[1].text, /повтор через (9|10) с/);
  assert.equal(view({queue: ["ещё", "две"]}).cards[2].text, "потом ещё 2 цели");
  ctx.roomResume = () => ({agent: "acp-deep"});
  assert.deepEqual([view({...paused, reason: "Лимит исчерпан"}).title, view({...paused, reason: "Лимит исчерпан"}).state], ["Лимит исчерпан, автопилот продолжит в 21:10", ""]);
  assert.equal(view({}).title, "DeepSeek идёт к цели", "пока агент работает, ожидание ни при чём");
});

test("Автопилот: файлы считаются с начала работы, чужие и прочитанные не считаются", () => {
  const messages = [[1, "acp-deep", "Write: old.js"], [6, "acp-deep", "Write: a.js"], [7, "acp-deep", "Write: a.js"], [8, "acp-deep", "Read: b.js"], [9, "claude", "Write: c.js"]]
    .map(([seq, author, text]) => [seq, {seq, author, text, kind: "activity"}]);
  const {ctx} = modesContext({history: new Map([["r1", new Map(messages)]])});
  assert.equal(ctx.pilotFiles({id: "r1", persistent: run({task_seq: 5})}), 1);
});
