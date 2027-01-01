"use strict";
const {test} = require("node:test");
const assert = require("node:assert/strict");
const {modesContext, plain} = require("./modes-context.js");

const settled = () => new Promise(resolve => setTimeout(resolve, 5));

test("Режимы: выбор хранится у чата, а работает, пока хватает агентов", async () => {
  const {ctx, asked, get} = modesContext();
  ctx.setChatMode("r1", "pair");
  assert.equal(ctx.chatMode("r1"), "pair");
  await settled();
  assert.deepEqual(plain(asked), [["PUT", "/api/rooms/r1/mode", {doer: "claude", reviewer: "codex", max_rounds: 2, kind: "pair"}]]);
  assert.equal(ctx.rooms.get("r1").mode.kind, "pair");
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
  await settled();
  asked.length = 0;
  ctx.setChatMode(null, "autopilot");
  await settled();
  assert.equal(ctx.chatMode(null), "autopilot");
  assert.equal(asked.length, 0, "выбор на новом экране живёт до первого сообщения");
});

test("Режимы: у каждого чата свои агенты и пределы, новый чат начинает с последнего выбора", async () => {
  const {ctx} = modesContext();
  for (const id of ["r2", "r3"]) ctx.rooms.set(id, {id, agents: {}, busy: []});
  for (const id of ["r1", "r2"]) ctx.setChatMode(id, "pair");
  ctx.pairPick({doer: "codex"}, "r1");
  ctx.pairPick({max_rounds: 3}, "r2");
  assert.deepEqual(plain(ctx.pairChoice("r1")), {doer: "codex", reviewer: "claude", max_rounds: 2});
  assert.deepEqual(plain(ctx.pairChoice("r2")), {doer: "claude", reviewer: "codex", max_rounds: 3});
  ctx.setChatMode("r3", "pair");
  assert.deepEqual(plain(ctx.pairChoice("r3")), {doer: "claude", reviewer: "codex", max_rounds: 3}, "как в последнем настроенном чате");
  await settled();
  // Окно открыли заново: выбор пришёл вместе с чатами.
  const again = modesContext({rooms: new Map([...ctx.rooms].map(([id, room]) => [id, plain(room)]))}).ctx;
  assert.deepEqual(["r1", "r2"].map(id => [again.chatMode(id), again.pairChoice(id).doer, again.pairChoice(id).max_rounds]), [["pair", "codex", 2], ["pair", "claude", 3]]);
});

test("Режимы: ядро получает выборы по порядку, а устаревший не записывает", async () => {
  const seen = [];
  const {ctx} = modesContext({request: async (path, method, body) => { await settled(); seen.push(body?.kind ?? null); }});
  ctx.setChatMode("r1", "pair");
  await Promise.resolve();
  ctx.setChatMode("r1", "team");
  ctx.setChatMode("r1", "autopilot");
  assert.equal(ctx.chatMode("r1"), "autopilot", "в окне виден последний выбор, не дожидаясь ядра");
  for (let i = 0; i < 6; i++) await settled();
  assert.deepEqual(seen, ["pair", "autopilot"]);
  ctx.setChatMode("r1", "");
  for (let i = 0; i < 4; i++) await settled();
  ctx.setChatMode("r1", "");
  for (let i = 0; i < 4; i++) await settled();
  assert.deepEqual(seen.slice(2), [null], "обычный чат второй раз обычным не делают");
});

test("Режимы: выбор из прежней версии переезжает в чаты один раз", async () => {
  for (const [key, value] of [["mecode.modes", '{"r1":"pair","удалён":"team"}'], ["mecode.pair.rooms", '["r1"]']]) {
    const old = new Map([[key, value], ["mecode.pair", '{"doer":"codex","reviewer":"claude","max_rounds":3}']]);
    const {ctx, asked, get} = modesContext({localStorage: {getItem: key => old.get(key) ?? null, setItem: (key, value) => old.set(key, value)}});
    assert.equal(ctx.chatMode("r1"), "pair", "режим виден сразу");
    ctx.moveOldModes();
    await settled();
    assert.deepEqual(plain(asked), [["PUT", "/api/rooms/r1/mode", {doer: "codex", reviewer: "claude", max_rounds: 3, kind: "pair"}]]);
    assert.deepEqual([old.get("mecode.modes"), get("oldModes").size], ["{}", 0]);
  }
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

test("Режимы: выбор режима не меняют, пока чат держит работу", async () => {
  const closed = [];
  const {ctx, asked} = modesContext({closeComposerPopover: () => closed.push("закрыли"), draft: {dataset: {}, focus() {}},
    composer: {classList: {toggle() {}}}});
  // Без места — главный чат: режим выбирается в нём.
  ctx.pickChatMode("pair");
  await settled();
  assert.equal(ctx.chatMode("r1"), "pair", "выбор без места достался главному чату");
  assert.deepEqual(plain(asked), [["PUT", "/api/rooms/r1/mode", {doer: "claude", reviewer: "codex", max_rounds: 2, kind: "pair"}]]);
  // Пока идёт команда, режим не меняют: меню закрылось, к ядру запрос не ушёл.
  asked.length = 0;
  ctx.rooms.get("r1").teams = [{run: "run", ready: true}];
  const before = closed.length;
  ctx.pickChatMode("autopilot");
  await settled();
  assert.equal(ctx.chatMode("r1"), "pair", "режим не сменился");
  assert.equal(asked.length, 0, "запрос PUT /mode не уходит");
  assert.equal(closed.length, before + 1, "меню закрылось");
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
