"use strict";
const test = require("node:test"), assert = require("node:assert/strict");
const {members, audience, lastTalker, span} = require("../ui/shtab-talk.js");
require("../ui/shtab-route.js");
const pick = opts => globalThis.shtabRoute.pick(opts);

const talk = [
  {id: "1", author: "user", text: "вопрос", at: "2027-01-01T10:00:00Z", to: [{id: "claude", state: "done"}]},
  {id: "2", author: "claude", text: "ответ", at: "2027-01-01T10:00:05Z", re: "1"},
  {id: "3", author: "user", text: "ещё", at: "2027-01-01T10:01:00Z", to: [{id: "codex", state: "wait"}]}
];
const locals = [{id: "claude", name: "Claude"}, {id: "codex", name: "Codex"}];

test("Общий чат · Dot без подписки в выбор не попадает, с подпиской отвечает", () => {
  const off = members(locals, [{id: "d1", kind: "dot", name: "Лиса", listens: false}], talk);
  assert.equal(off.find(a => a.id === "d1").canReply, false);
  assert.notEqual(pick({text: "@Лиса привет", agents: off, lastId: null})?.id, "d1");
  const on = members(locals, [{id: "d1", kind: "dot", name: "Лиса", listens: true}], talk);
  assert.deepEqual(pick({text: "@Лиса привет", agents: on, lastId: null}), {id: "d1", why: "mention"});
});
test("Общий чат · занят тот, от кого ждут ответа, разговор продолжает последний ответивший", () => {
  const team = members(locals, [], talk);
  assert.equal(team.find(a => a.id === "codex").status, "working");
  assert.equal(team.find(a => a.id === "claude").lastReplyAt, "2027-01-01T10:00:05Z");
  assert.equal(lastTalker(talk), "claude");
  assert.deepEqual(pick({text: "дальше", agents: team, lastId: lastTalker(talk)}), {id: "claude", why: "talk"});
});
test("Общий чат · время ответа в секундах, минутах и часах", () => {
  assert.equal(span(4400), "4 с");
  assert.equal(span(125000), "2 мин 5 с");
  assert.equal(span(3720000), "1 ч 2 мин");
});

test("Всем · каждый на связи, включая занятого. Упоминание не отменяет явный выбор", () => {
  const team = members(locals, [{id: "d1", kind: "dot", name: "Лиса", listens: true}, {id: "d2", kind: "duet", name: "Кот"}], talk);
  const opts = {team, talk, text: "@Лиса посмотри"};
  assert.deepEqual(audience(opts), {ids: ["d1"], why: "mention"});
  assert.deepEqual(audience({...opts, chosen: "all"}), {ids: ["claude", "codex", "d1"], why: "all"});
  assert.deepEqual(audience({...opts, chosen: "codex"}), {ids: ["codex"], why: "hand"});
  assert.deepEqual(audience({...opts, chosen: "missing"}), {ids: [], why: "unavailable"});
});

test("Лично · нельзя переключить адресата упоминанием, выбором «Всем» или отключением", () => {
  const team = members(locals, [{id: "d1", kind: "dot", name: "Лиса", listens: false}], talk);
  const opts = {team, talk, text: "@Claude личное", chosen: "all"};
  assert.deepEqual(audience({...opts, direct: "codex"}), {ids: ["codex"], why: "direct"});
  assert.deepEqual(audience({...opts, direct: "d1"}), {ids: [], why: "private", contact: "d1"});
  assert.deepEqual(audience({...opts, direct: "missing"}), {ids: [], why: "unavailable"});
  assert.deepEqual(audience({...opts, direct: "d1", team: members(locals, [{id: "d1", kind: "dot", name: "Лиса", listens: true}], talk)}),
    {ids: ["d1"], why: "direct"});
});

test("Общий чат · одноимённые участники и личные сайты не уходят случайному адресату", () => {
  const a = {id: "d1", kind: "dot", name: "Лиса"}, b = {...a, id: "d2", listens: true};
  const opts = {talk, text: "@Лиса ответь"};
  assert.deepEqual(audience({...opts, team: members(locals, [a], talk)}), {ids: [], why: "private", contact: "d1"});
  const team = members(locals, [a, b], talk);
  assert.notEqual(team[2].label, team[3].label);
  assert.deepEqual(audience({...opts, team}), {ids: [], why: "ambiguous", choices: ["d1", "d2"]});
});
