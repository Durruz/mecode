'use strict';
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm'), fs = require('node:fs'), path = require('node:path');
const load = (globals = {}) => {
  const context = vm.createContext({providerInfo: new Map(), names: {claude: 'Claude', codex: 'Codex'}, ...globals});
  vm.runInContext(fs.readFileSync(path.join(__dirname, '../ui/usage.js'), 'utf8'), context);
  return context;
};
test('Небольшая доля не округляется до нуля', () => {
  const c = load();
  assert.match(c.usageShare(100, 1000), /^10\s%$/);
  assert.match(c.usageShare(1, 1e6), /^<0,1/);
});
test('Названия моделей читаются, незнакомые остаются как есть', () => {
  const c = load();
  for (const [id, name] of [['claude-opus-5-6', 'Opus 5.6'], ['claude-opus-5', 'Opus 5'], ['claude-haiku-4-5-20251001', 'Haiku 4.5'], ['gpt-6.3-astra', 'GPT-6.3 Astra'],
    ['gpt-5.6', 'GPT-5.6'], ['qwen3-coder:30b', 'qwen3-coder:30b'], ['deepseek-reasoner', 'deepseek-reasoner']]) assert.equal(c.usageModelName('x', id), name);
  const known = load({modelEntry: (agent, id) => agent === 'codex' && id === 'gpt-6.3-astra' ? {name: 'Astra'} : undefined});
  assert.equal(known.usageModelName('codex', 'gpt-6.3-astra'), 'Astra');
});
test('Один запрос на все периоды передаёт названия профилей и локальные границы', async () => {
  let calls = 0;
  const c = load({providerInfo:new Map([['codex',{name:'Рабочий'}]]),request:async (url, method, query) => {
    calls++;
    assert.equal(query.edges.length,91);
    assert.equal(query.chart,true);
    assert.equal(query.labels.codex,'Рабочий');
    assert.equal(query.labels.claude,'Claude');
    return {first:query.edges[60], periods:{7:{},30:{},90:{}}};
  }});
  const {periods, first} = await c.loadUsageHistory();
  assert.equal(calls,1);
  assert.deepEqual(Object.keys(periods),['7','30','90']);
  assert.equal(first, c.usageEdges(30)[0]);
});
