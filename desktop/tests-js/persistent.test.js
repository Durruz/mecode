"use strict";
const {test} = require("node:test");
const assert = require("node:assert/strict");
const {modesContext, plain} = require("./modes-context.js");

test("Автопилот в ленте: вместо инструкции видна строка с номером шага", () => {
  const {ctx} = modesContext({node: (tag, cls, text) => ({tag, cls, text, title: ""})});
  const old = '<mecode_persistent_round>\nЦель: "Довести тесты\\nдо зелёного"\nРаунд: 3/50. Бюджет: 120 мин с 2026-01-01.\n...';
  assert.deepEqual(plain(ctx.pilotStepInfo(old)), {step: 3, total: 50, objective: "Довести тесты\nдо зелёного"}, "чаты прежних версий");
  assert.deepEqual(plain(ctx.pilotStepInfo('<mecode_persistent_round>\nЦель: "x"\nШаг 2 из 20. Осталось 5 мин.')), {step: 2, total: 20, objective: "x"});
  assert.deepEqual(plain(ctx.pilotStepInfo('<mecode_persistent_round>\nGoal: "x"\nStep 2 of 20. 5 min left.')), {step: 2, total: 20, objective: "x"});
  const divider = ctx.pilotMessageNode({text: old});
  assert.equal(divider.cls, "context-clear mode-divider");
  assert.equal(divider.text, "Шаг 3 из 50");
  assert.match(divider.title, /^Цель: Довести тесты\nдо зелёного$/);
  assert.equal(ctx.pilotMessageNode({text: "неизвестный текст"}).text, "Следующий шаг");
});

test("Автопилот в ленте: достигнутая цель, остановка человеком и собственный отказ различаются", () => {
  const {pilotResult, pilotTitle} = modesContext().ctx;
  const title = data => plain(pilotTitle(pilotResult("Итог.\n\n```mecode-pilot\n" + JSON.stringify({agent: "claude", steps: [], ...data}) + "\n```")));
  assert.deepEqual(title({status: "done", reason: "Тесты проходят"}), ["ok", "Цель достигнута"]);
  assert.deepEqual(title({status: "stopped", reason: "Остановлено пользователем"}), ["stopped", "Автопилот остановлен"]);
  assert.deepEqual(title({status: "stopped", reason: "Нет доступа к серверу"}), ["open", "Автопилот остановился"]);
  assert.equal(pilotResult("Обычный текст"), null);
  assert.equal(pilotResult("Итог.\n```mecode-pilot\nне json\n```"), null);
});
