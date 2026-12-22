"use strict";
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
