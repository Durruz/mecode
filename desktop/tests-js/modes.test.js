"use strict";
const {test} = require("node:test");
const assert = require("node:assert/strict");
const {modesContext, plain} = require("./modes-context.js");

test("Режимы: выбор хранится у чата, а работает, пока хватает агентов", () => {
  const {ctx, saved, get} = modesContext();
  ctx.setChatMode("r1", "pair");
  assert.equal(ctx.chatMode("r1"), "pair");
  assert.deepEqual(JSON.parse(saved.get("mecode.modes")), {r1: "pair"});
  // Второй агент отключён: чат снова обычный, выбор не пропал.
  ctx.disabledAgentMap = {codex: true, "acp-deep": true};
  assert.equal(ctx.chatMode("r1"), "");
  assert.match(get("modes").pair.reason(), /Нужны два агента/);
  assert.match(get("modes").team.reason(), /Нужны два агента/);
  assert.equal(get("modes").autopilot.reason(), "", "автопилоту хватает одного");
  ctx.disabledAgentMap = {};
  assert.equal(ctx.chatMode("r1"), "pair");
  // Чужой чат команды и ещё не созданный чат.
  ctx.rooms.set("w", {id: "w", workflow: true});
  ctx.setChatMode("w", "team");
  assert.equal(ctx.chatMode("w"), "");
  ctx.setChatMode(null, "autopilot");
  assert.equal(ctx.chatMode(null), "autopilot");
  assert.ok(!saved.get("mecode.modes").includes("autopilot"), "выбор на новом экране живёт до первого сообщения");
});

test("Режимы: чаты, где раньше включили проверку, её сохраняют", () => {
  const old = new Map([["mecode.pair.rooms", '["r1"]']]);
  const {ctx} = modesContext({localStorage: {getItem: key => old.get(key) ?? null, setItem() {}}});
  assert.equal(ctx.chatMode("r1"), "pair");
});

test("Режимы: пока работа идёт, сообщение дополняет её, а не начинает новую", () => {
  const {ctx, get} = modesContext();
  ctx.setChatMode("r1", "autopilot");
  assert.equal(ctx.modeLauncher("r1"), get("modes").autopilot);
  const room = ctx.rooms.get("r1");
  room.persistent = {status: "active"};
  assert.equal(ctx.modeLauncher("r1"), null);
  assert.equal(ctx.shownMode(room), "autopilot");
  room.persistent = {status: "paused", hold: true};
  assert.equal(ctx.modeLauncher("r1"), null, "ответ агенту — не новая цель");
  room.persistent = {status: "paused"};
  room.pair = {stage: "reviewing"};
  assert.equal(ctx.shownMode(room), "pair", "видно тот режим, который работает");
});

test("Режимы: провода соседей идут дугой, дальний выше ближнего, между рядами — сверху вниз", () => {
  const {ctx} = modesContext();
  const box = (x, y) => ({x, y, w: 100, h: 50}), top = path => Number(path.split(" ")[2].split(/[ C]/)[0]);
  const near = ctx.modeWirePath(box(0, 60), box(110, 60), 40), far = ctx.modeWirePath(box(0, 60), box(330, 60), 40);
  assert.match(near, /^M50 60C50 /);
  assert.ok(top(far) < top(near) && top(near) < 60, near + far);
  assert.match(ctx.modeWirePath(box(0, 0), box(0, 90), 40), /^M50 50C.* 50 90$/);
});

test("Режимы: предупреждение о доступе предлагает ровно тот уровень, которого не хватает", () => {
  const {ctx} = modesContext(), room = ctx.rooms.get("r1");
  const gap = (agent, permission, need) => { room.agents[agent] = {permission}; return plain(ctx.modeGap(room, agent, need) || {}); };
  assert.equal(gap("acp-deep", "text", "edits").access, "edits");
  assert.equal(gap("claude", "read", "edits").access, "edits");
  assert.deepEqual(gap("claude", "read", "read"), {});
  assert.deepEqual([gap("claude", "edits", "run").access, gap("claude", "edits", "run").label], ["auto", "Разрешить команды"]);
  assert.deepEqual(gap("codex", "edits", "run"), {}, "Codex запускает команды в песочнице и так");
  assert.deepEqual(gap("claude", "auto", "run"), {});
});

test("Режимы: заглавная буква не портит имя файла", () => {
  const {modeSentence} = modesContext().ctx;
  assert.equal(modeSentence("форма готова."), "Форма готова.");
  assert.equal(modeSentence("wrote the form"), "Wrote the form");
  for (const text of ["step-1.txt записан", "src/a.js готов", "total.js", "iPhone ready", "3 теста"]) assert.equal(modeSentence(text), text);
});
