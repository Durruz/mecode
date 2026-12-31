"use strict";
require('./window-context.js');
const {test} = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const path = require("node:path");
const ui = vm.createContext({});
vm.runInContext(fs.readFileSync(path.join(__dirname, "../ui/composer.js"), "utf8"), ui);
const values = breakdown => Array.from(ui.contextRows({used: 35700, breakdown}), row => row[1]);

test("Распределение токенов совпадает с занятым контекстом", () => {
  const b = {input:31500, cached:20900, output:4200, reasoning:1500};
  assert.deepEqual(values(b), [20900,10600,1500,2700]);
  assert.deepEqual(values({...b, cached:0, reasoning:0}), [0,31500,0,4200]);
  assert.deepEqual(values({...b, cached:31500, reasoning:4200}), [31500,0,4200,0]);
});
test("Нет детальных счётчиков или данные неполны", () => {
  assert.deepEqual(values(undefined), []);
  assert.deepEqual(values({input:0,output:1}), []);
  assert.deepEqual(values({input:31500,output:4200}), [31500,4200]);
  assert.deepEqual(values({input:31500,output:4200,cached:42000,reasoning:-1}), [31500,4200]);
  assert.deepEqual(values({input:31500,output:4200,cached:500,reasoning:null}), [500,31000,4200]);
  assert.equal(ui.contextPercent({used:35700,window:258400}),14);
  assert.equal(ui.contextPercent({used:35700,window:null}),null);
  assert.equal(ui.contextPercent({used:260000,window:258400}),100);
});
test("Разделы окна Claude названы понятно и идут от большего к меньшему", () => {
  const rows = ui.claudeContextRows({parts: [
    {id:"system_prompt", name:"System prompt", tokens:3000},
    {id:"messages", name:"Messages", tokens:60000},
    {id:"constructor", name:"Новый раздел", tokens:5000}
  ]});
  assert.deepEqual(Array.from(rows, row => Array.from(row)), [
    ["Сообщения", 60000, "messages"],
    ["Новый раздел", 5000, "other"],
    ["Системный промпт", 3000, "prompt"]
  ]);
});
test("Между подсчётами меняется только переписка, правила и инструменты остаются", () => {
  const report = {used:68000, parts:[{id:"system_prompt",name:"",tokens:3000},{id:"messages",name:"",tokens:60000},{id:"mcp_tools",name:"",tokens:5000}]};
  const rows = used => Object.fromEntries(Array.from(ui.claudeContextRows(report, used), row => [row[2], row[1]]));
  assert.deepEqual(rows(108000), {messages:100000, mcp:5000, prompt:3000});
  assert.deepEqual(rows(8000), {mcp:5000, prompt:3000}, "после сжатия переписки почти нет");
});
test("Порог автосжатия не выходит за окно модели", () => {
  assert.equal(ui.contextLimit(1000000, 0), 967000);
  assert.equal(ui.contextLimit(1000000, 600000), 600000);
  assert.equal(ui.contextLimit(200000, 600000), 167000);
  assert.equal(ui.contextLimit(1000000, 1000), 67000);
});
test("Ускорение доступно только подтверждённым моделям", () => {
  vm.runInContext("var settingsPreferences = {allowFast: true};", ui);
  assert.equal(ui.canUseFast("claude", {fast:true}), true);
  assert.equal(ui.canUseFast("codex", {fast:true}), true);
  assert.equal(ui.canUseFast("claude", {fast:false}), false);
  // «Ультракод» есть у Claude и только там, где есть уровень «Очень высокое».
  assert.equal(ui.canUltracode("claude", {efforts:["low","xhigh","max"]}), true);
  assert.equal(ui.canUltracode("claude", {efforts:["low","max"]}), false);
  assert.equal(ui.canUltracode("codex", {efforts:["xhigh"]}), false);
  assert.equal(ui.canUltracode("claude", null), false);
  assert.equal(ui.canUseFast("claude", null), false);
  assert.equal(ui.canUseFast("acp-1", {fast:true}), false);
  vm.runInContext("settingsPreferences.allowFast = false;", ui);
  assert.equal(ui.canUseFast("codex", {fast:true}), false);
  assert.deepEqual(Array.from(ui.fastText("codex", {fast_speed:"1,5×"})), ["Ускорение 1,5×", "Повышенный расход лимита"]);
  assert.deepEqual(Array.from(ui.fastText("claude", {})), ["Ускорение", "Возможна отдельная оплата кредитами"]);
});
