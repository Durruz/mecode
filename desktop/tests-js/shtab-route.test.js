"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const { pick, labelDuplicates } = require("../ui/shtab-route.js");

function makeAgent(extra) {
  return Object.assign(
    {
      id: "a1",
      name: "Alpha",
      job: "переводы",
      status: "idle",
      canReply: true,
      lastReplyAt: null
    },
    extra || {}
  );
}

test("правило 1: агента с canReply === false не берём никогда", () => {
  const blocked = makeAgent({ id: "off", name: "Alpha", canReply: false });

  assert.equal(pick({ text: "Alpha напиши", agents: [blocked], lastId: null }), null);
  assert.equal(pick({ text: "@Alpha", agents: [blocked], lastId: null }), null);
  assert.equal(pick({ text: "просто текст", agents: [blocked], lastId: "off" }), null);
});

test("правило 2: @имя выбирает упомянутого агента, регистр не важен", () => {
  const result = pick({
    text: "@ALPHA напиши отчёт",
    agents: [makeAgent({ id: "a1", name: "Alpha" })],
    lastId: null
  });
  assert.deepEqual(result, { id: "a1", why: "mention" });
});

test("правило 2: из совпадений берётся самое длинное имя", () => {
  const agents = [
    makeAgent({ id: "dot", name: "Dot", job: "дизайн" }),
    makeAgent({ id: "dot-one", name: "Dot One", job: "переводы" })
  ];
  const result = pick({ text: "@dot one привет", agents, lastId: null });
  assert.deepEqual(result, { id: "dot-one", why: "mention" });
});

test("неоднозначное @имя требует выбора, даже когда только один профиль подключён", () => {
  const agents = [
    makeAgent({id: "first-987654", name: "Dot", canReply: false}),
    makeAgent({id: "other-987654", name: "dot"})
  ];
  labelDuplicates(agents);
  assert.equal(agents[0].label, "Dot · first-987654");
  assert.equal(agents[1].label, "dot · other-987654");
  assert.deepEqual(pick({text: "@Dot отчёт", agents, lastId: agents[1].id}), {
    why: "ambiguous", ids: ["first-987654", "other-987654"]
  });
});

test("правило 2: назван агент, который отвечать не может — вернуть null", () => {
  const agents = [makeAgent({ id: "off", name: "Alpha", canReply: false })];
  assert.equal(pick({ text: "@Alpha напиши", agents, lastId: null }), null);
});

test("правило 3: lastId продолжает разговор", () => {
  const agents = [
    makeAgent({ id: "a1", name: "Alpha" }),
    makeAgent({ id: "a2", name: "Beta", status: "working", lastReplyAt: "2024-01-01T10:00:00Z" })
  ];
  const result = pick({ text: "сообщение", agents, lastId: "a2" });
  assert.deepEqual(result, { id: "a2", why: "talk" });
});

test("правило 3: lastId важнее подбора по job", () => {
  const agents = [
    makeAgent({ id: "a1", name: "Alpha", job: "переводы" }),
    makeAgent({ id: "a2", name: "Beta", job: "переводы" })
  ];
  const result = pick({ text: "переводы", agents, lastId: "a2" });
  assert.deepEqual(result, { id: "a2", why: "talk" });
});

test("правило 4: свободный агент подходит по словам из job", () => {
  const agents = [
    makeAgent({ id: "a1", name: "Alpha", job: "переводы" }),
    makeAgent({ id: "a2", name: "Beta", job: "переводы текстов" })
  ];
  const result = pick({ text: "переводы текстов нужны", agents, lastId: null });
  assert.deepEqual(result, { id: "a2", why: "role" });
});

test("правило 4: короткие слова из job не считаются", () => {
  const agents = [
    makeAgent({ id: "a1", name: "Alpha", job: "код" }),
    makeAgent({ id: "a2", name: "Beta", job: "дизайн" })
  ];
  const result = pick({ text: "код", agents, lastId: null });
  assert.deepEqual(result, { id: "a1", why: "turn" }, "совпадение не засчитано, при равенстве решает id");
});

test("правило 2: адрес почты — не обращение", () => {
  const agents = [makeAgent({ id: "dot", name: "Dot" }), makeAgent({ id: "a2", name: "Beta" })];
  assert.deepEqual(pick({ text: "напиши на mail@dot.ru", agents, lastId: "a2" }), { id: "a2", why: "talk" });
});

test("правило 5: свободный, кто дольше не отвечал, null раньше всех", () => {
  const agents = [
    makeAgent({ id: "a1", name: "Alpha", lastReplyAt: "2024-01-01T10:00:00Z" }),
    makeAgent({ id: "a2", name: "Beta", lastReplyAt: null })
  ];
  const result = pick({ text: "что нового", agents, lastId: null });
  assert.deepEqual(result, { id: "a2", why: "turn" });
});

test("правило 5: при равенстве по id", () => {
  const agents = [
    makeAgent({ id: "b1", name: "Beta", lastReplyAt: null }),
    makeAgent({ id: "a1", name: "Alpha", lastReplyAt: null })
  ];
  const result = pick({ text: "что нового", agents, lastId: null });
  assert.deepEqual(result, { id: "a1", why: "turn" });
});

test("правило 6: свободных нет — вернуть null", () => {
  const agents = [
    makeAgent({ id: "a1", status: "working" }),
    makeAgent({ id: "a2", status: "waiting" }),
    makeAgent({ id: "a3", status: "stale" }),
    makeAgent({ id: "a4", status: "disconnected" })
  ];
  assert.equal(pick({ text: "сообщение", agents, lastId: null }), null);
  assert.equal(pick({ text: "сообщение", agents: [], lastId: null }), null);
});
