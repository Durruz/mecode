"use strict";
const {test} = require("node:test");
const assert = require("node:assert/strict");
const {modesContext, plain} = require("./modes-context.js");

test("Проверка: роли достаются двум разным агентам, проверяют те, кому можно запретить правки", () => {
  const {ctx} = modesContext({agents: ["claude", "codex", "acp-deep", "acp-other"]});
  assert.deepEqual(plain(ctx.pairSetup(["codex", "claude"], {}, "codex")), {doer: "codex", reviewer: "claude", max_rounds: 2});
  assert.deepEqual(plain(ctx.pairSetup(["claude", "codex", "acp-other"], {doer: "acp-other", reviewer: "codex", max_rounds: 3})), {doer: "acp-other", reviewer: "codex", max_rounds: 3});
  assert.equal(ctx.pairSetup(["claude", "acp-deep"], {}).reviewer, "acp-deep", "модель через API тоже проверяет");
  // Внешняя программа меняет файлы сама, запретить ей это Mecode не может.
  assert.equal(ctx.pairSetup(["claude", "acp-other"], {doer: "claude", reviewer: "acp-other"}), null);
  assert.equal(ctx.pairSetup(["claude"], {}), null);
  assert.equal(ctx.pairSetup(["claude", "codex"], {doer: "claude", reviewer: "codex", max_rounds: 9}).max_rounds, 2);
});

test("Проверка: отключённый агент не становится проверяющим даже из открытого меню", () => {
  const {ctx} = modesContext();
  ctx.pairPick({reviewer: "codex"});
  ctx.disabledAgentMap.codex = true;
  assert.equal(ctx.pairChoice().reviewer, "acp-deep");
  ctx.pairPick({reviewer: "acp-deep"});
  ctx.pairPick({reviewer: "codex"});
  delete ctx.disabledAgentMap.codex;
  assert.equal(ctx.pairChoice().reviewer, "acp-deep");
});

test("Проверка: тот же агент на второй роли меняет роли местами", () => {
  const {ctx} = modesContext();
  assert.deepEqual(plain(ctx.pairChoice()), {doer: "claude", reviewer: "codex", max_rounds: 2});
  ctx.pairPick({doer: "codex"});
  assert.deepEqual(plain(ctx.pairChoice()), {doer: "codex", reviewer: "claude", max_rounds: 2});
  ctx.pairPick({reviewer: "acp-deep", max_rounds: 1});
  assert.deepEqual(plain(ctx.pairChoice()), {doer: "codex", reviewer: "acp-deep", max_rounds: 1});
});

test("Проверка: вместо JSON в ответе виден список, испорченный блок остаётся текстом", () => {
  const {splitPairBlock} = modesContext().ctx;
  const good = 'Вывод.\n```mecode-review\n{"findings":[{"file":"a.js:3","text":"падает"}]}\n```';
  assert.deepEqual(plain(splitPairBlock(good)), {text: "Вывод.", kind: "review", items: [{file: "a.js:3", text: "падает"}]});
  assert.equal(splitPairBlock('```mecode-fixes\r\n{"items":[]}\r\n```').kind, "fixes");
  for (const text of ["Обычный ответ", "```mecode-review\nне json\n```", '```mecode-review\n{"verdict":"ok"}\n```'])
    assert.deepEqual(plain(splitPairBlock(text)), {text});
  // О конце автопилота скажет карточка итога.
  assert.deepEqual(plain(splitPairBlock('Сделано: всё.\n```mecode-persistent\n{"run_id":"1","status":"done","summary":"ок"}\n```')), {text: "Сделано: всё."});
});

test("Проверка: заголовок итога не выдаёт неизвестный или неполный результат за готовый", () => {
  const {pairResult, pairTitle, pairFacts} = modesContext().ctx;
  const result = data => pairResult("Итог.\n\n```mecode-pair\n" + JSON.stringify({doer: "claude", reviewer: "codex", findings: [], files: [], ...data}) + "\n```");
  assert.equal(pairResult("Обычный текст"), null);
  assert.equal(result({}).head, "Итог.");
  assert.deepEqual(plain(pairTitle(result({}))), ["ok", "Готово и проверено"]);
  assert.deepEqual(plain(pairTitle(result({findings: [{text: "x", state: "fixed"}, {text: "y", state: "dropped"}]}))), ["ok", "Готово и проверено"]);
  assert.deepEqual(plain(pairTitle(result({findings: [{text: "x", state: "open"}]}))), ["open", "Осталось исправить: 1"]);
  assert.equal(pairTitle(result({reason: "Codex не назвал итог проверки."}))[0], "open");
  assert.equal(pairTitle(result({stopped: true, reason: "Сбой"}))[0], "stopped");
  assert.deepEqual(plain(pairFacts(result({rounds: 2, seconds: 250, spent: 120000}))), ["Claude сделал, Codex проверил", "2 проверки", "4 мин", "120K токенов"]);
});

test("Проверка: карточка показывает, чей сейчас ход, и ждёт ответа на вопрос", () => {
  const {ctx} = modesContext();
  const view = (stage, round, more = {}) => ctx.pairRunView({id: "r1", busy: [], pair: {id: "1", doer: "claude", reviewer: "codex", stage, round, max_rounds: 2, findings: [], started_at: "2026-01-01T00:00:00Z", ...more}});
  const states = (...args) => plain(view(...args).cards.map(card => card.state));
  assert.deepEqual(states("working", 0), ["now", "wait", "wait"]);
  assert.deepEqual(states("reviewing", 1), ["done", "now", "wait"]);
  assert.deepEqual(states("fixing", 1), ["done", "done", "now"]);
  assert.deepEqual(states("reviewing", 2), ["done", "now", "done"], "второй проверке предшествовало исправление");
  assert.equal(view("fixing", 1, {findings: [{state: "open"}, {state: "fixed"}]}).title, "Claude исправляет 1 замечание");
  const asks = view("working", 0, {hold: true});
  assert.deepEqual([asks.title, asks.state, asks.cards[0].state], ["Claude ждёт вашего ответа", "ask", "warn"]);
  ctx.roomResume = () => ({agent: "codex"});
  const waits = view("reviewing", 1, {hold: true});
  assert.deepEqual([waits.title, waits.state, waits.cards[1].text], ["Лимит исчерпан, проверка продолжится в 21:10", "", "продолжит в 21:10"], "лимит человека не зовёт");
  assert.equal(ctx.pairRunning({pair: {stage: "fixing"}}), true);
  assert.equal(ctx.pairRunning({pair: {stage: "done"}}) || ctx.pairRunning({}) || ctx.pairRunning(undefined), false);
});
