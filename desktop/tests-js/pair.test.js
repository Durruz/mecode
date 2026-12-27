"use strict";
require('./window-context.js');
const {test} = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const ui = name => fs.readFileSync(path.join(__dirname, "..", "ui", name), "utf8");
const plain = value => JSON.parse(JSON.stringify(value));

function context(extra = {}) {
  const saved = new Map();
  const ctx = vm.createContext({
    names: {claude: "Claude", codex: "Codex"}, tokenNumber: new Intl.NumberFormat("en", {notation: "compact"}),
    localStorage: {getItem: key => saved.get(key) ?? null, setItem: (key, value) => saved.set(key, value)}, ...extra
  });
  vm.runInContext(ui("pair.js"), ctx);
  return ctx;
}

test("Проверка: роли достаются двум разным агентам, а проверяют только Claude и Codex", () => {
  const {pairSetup} = context();
  assert.deepEqual(plain(pairSetup(["codex", "claude"], {}, "codex")), {doer: "codex", reviewer: "claude", max_rounds: 2});
  assert.deepEqual(plain(pairSetup(["claude", "codex", "acp-1"], {doer: "acp-1", reviewer: "codex", max_rounds: 3})), {doer: "acp-1", reviewer: "codex", max_rounds: 3});
  // Сохранённый проверяющий отключён или не умеет работать без правок.
  assert.equal(pairSetup(["claude", "acp-1"], {doer: "claude", reviewer: "acp-1"}), null);
  assert.equal(pairSetup(["claude"], {}), null);
  assert.equal(pairSetup(["claude", "codex"], {doer: "claude", reviewer: "codex", max_rounds: 9}).max_rounds, 2);
});

test("Проверка: вместо JSON в ответе виден список, испорченный блок остаётся текстом", () => {
  const {splitPairBlock, hidePairBlock} = context();
  const good = 'Вывод.\n```mecode-review\n{"findings":[{"file":"a.js:3","text":"падает"}]}\n```';
  assert.deepEqual(plain(splitPairBlock(good)), {text: "Вывод.", kind: "review", items: [{file: "a.js:3", text: "падает"}]});
  assert.equal(splitPairBlock('```mecode-fixes\r\n{"items":[]}\r\n```').kind, "fixes");
  for (const text of ["Обычный ответ", "```mecode-review\nне json\n```", '```mecode-review\n{"verdict":"ok"}\n```'])
    assert.deepEqual(plain(splitPairBlock(text)), {text});
  assert.equal(hidePairBlock('Вывод.\n```mecode-review\n{"find'), "Вывод.");
  assert.equal(hidePairBlock("```js\nlet a;\n```"), "```js\nlet a;\n```");
});

test("Проверка: заголовок итога не выдаёт неизвестный или неполный результат за готовый", () => {
  const {pairResult, pairTitle, pairFacts} = context();
  const result = data => pairResult("Итог.\n\n```mecode-pair\n" + JSON.stringify({doer: "claude", reviewer: "codex", findings: [], files: [], ...data}) + "\n```");
  assert.equal(pairResult("Обычный текст"), null);
  assert.equal(result({approved: true}).head, "Итог.");
  assert.deepEqual(plain(pairTitle(result({approved: true}))), ["ok", "Проверено, замечаний нет"]);
  assert.deepEqual(plain(pairTitle(result({findings: [{text: "x", state: "fixed"}, {text: "y", state: "dropped"}]}))), ["ok", "Проверено, замечания исправлены"]);
  assert.deepEqual(plain(pairTitle(result({findings: [{text: "x", state: "open"}]}))), ["open", "Осталось исправить: 1"]);
  assert.equal(pairTitle(result({reason: "Codex не назвал итог проверки."}))[0], "open");
  assert.equal(pairTitle(result({stopped: true, reason: "Сбой"}))[0], "stopped");
  assert.equal(pairFacts(result({rounds: 2, seconds: 250, spent: 120000})), "Claude делал, Codex проверял · 2 проверки · 4 мин · 120K ток.");
});

test("Проверка: полоса показывает, чей сейчас ход", () => {
  const {pairSteps, pairRunning} = context();
  const now = (stage, round) => pairSteps({doer: "claude", reviewer: "codex", stage, round}).map(step => step.now ? "сейчас" : step.done ? "готово" : "");
  assert.deepEqual(plain(now("working", 0)), ["сейчас", "", ""]);
  assert.deepEqual(plain(now("reviewing", 1)), ["готово", "сейчас", ""]);
  assert.deepEqual(plain(now("fixing", 1)), ["готово", "готово", "сейчас"]);
  assert.deepEqual(plain(now("reviewing", 2)), ["готово", "сейчас", "готово"]);
  assert.equal(pairRunning({pair: {stage: "fixing"}}), true);
  assert.equal(pairRunning({pair: {stage: "done"}}) || pairRunning({}) || pairRunning(undefined), false);
});
