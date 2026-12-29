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
// Массивы из окна принадлежат другому контексту, сравниваем их содержимое.
const same = (actual, expected) => assert.deepEqual(JSON.parse(JSON.stringify(actual)), expected);
const empty = () => ({providers: {}});
const claude = (models, estimated = 0) => {
  const all = Object.values(models);
  return {label: 'Claude', models, usage: {turns: 1, estimated_turns: estimated, input_tokens: all.reduce((n, m) => n + m.tokens, 0) - 10, output_tokens: 10,
    cache_read_tokens: all.reduce((n, m) => n + m.cached, 0)}};
};
const opus = {tokens: 900, cached: 700, turns: 1, helped: 0, estimated: false}, haiku = {tokens: 100, cached: 90, turns: 0, helped: 1, estimated: false};

test('Доли моделей складываются в целое, кэш и число ответов доходят до строк', () => {
  const c = load(), edges = c.usageEdges(7);
  const summary = c.dailySummary([...Array.from({length: 6}, empty), {providers: {claude: claude({'claude-opus-5-6': opus, 'claude-haiku-5-5': haiku})}}], edges, id => id);
  const rows = c.usageRows(summary, c.usagePaint(summary.groupList));
  assert.equal(summary.total, 1000);
  same(rows.map(r => [r.name, r.total, r.cached, r.turns, r.helped]), [['Opus 5.6', 900, 700, 1, 0], ['Haiku 5.5', 100, 90, 0, 1]]);
  // Помощник не прибавляет ответов: их столько же, сколько в заголовке.
  assert.equal(rows.reduce((n, r) => n + r.turns, 0), summary.turns);
  assert.equal(rows.reduce((n, r) => n + r.total, 0), summary.total);
  assert.match(c.usageShare(100, 1000), /^10\s%$/);
  assert.match(c.usageShare(1, 1e6), /^<0,1/);
});
test('Ответы без названия модели — одна серая строка в конце', () => {
  const c = load(), unknown = {'': {tokens: 500, cached: 0, turns: 2, helped: 0, estimated: true}};
  const summary = c.dailySummary([{providers: {claude: claude({...unknown, 'claude-opus-5-6': opus}, 2), codex: {...claude(unknown, 2), label: 'Codex'}}}], c.usageEdges(1), id => id);
  const rows = c.usageRows(summary, c.usagePaint(summary.groupList));
  same(rows.map(r => [r.name, r.slot, r.total, r.turns, r.estimated]), [['Opus 5.6', 1, 900, 1, false], ['Модель не указана', 0, 1000, 4, true]]);
});
test('Цвет принадлежит модели: Claude и Codex берут свои, повторов нет, лишние серые', () => {
  const c = load(), g = (agent, model) => ({key: agent + model, agent, model});
  const groups = [g('codex', 'a'), g('claude', 'b'), g('acp-1', 'c'), g('claude', 'd'), g('claude', 'e'), g('codex', 'f'), g('acp-2', 'h'), g('claude', '')];
  const paint = [...c.usagePaint(groups).values()];
  same(paint, [2, 1, 5, 3, 6, 4, 0, 0]);
});
test('Шкала: круглые деления, не больше четырёх линий, высокий день почти во всю высоту', () => {
  const c = load();
  for (const peak of [1, 3, 7, 480, 6523, 99844, 593215, 20366154, 9.9e8]) {
    const {top, ticks} = c.usageScale(peak);
    assert.ok(ticks.length >= 2 && ticks.length <= 5, `${peak}: ${ticks}`);
    assert.ok(top >= peak && ticks.at(-1) <= top && (peak < 2 || peak / top > .5), `${peak}: ${top}`);
    assert.ok(ticks.every(Number.isInteger), `${peak}: ${ticks}`);
  }
});
test('Названия моделей читаются, незнакомые остаются как есть', () => {
  const c = load();
  for (const [id, name] of [['claude-opus-5-6', 'Opus 5.6'], ['claude-opus-5', 'Opus 5'], ['claude-haiku-4-5-20251001', 'Haiku 4.5'], ['gpt-6.3-astra', 'GPT-6.3 Astra'],
    ['gpt-5.6', 'GPT-5.6'], ['qwen3-coder:30b', 'qwen3-coder:30b'], ['deepseek-reasoner', 'deepseek-reasoner']]) assert.equal(c.usageModelName('x', id), name);
  const known = load({modelEntry: (agent, id) => agent === 'codex' && id === 'gpt-6.3-astra' ? {name: 'Astra'} : undefined});
  assert.equal(known.usageModelName('codex', 'gpt-6.3-astra'), 'Astra');
});
test('Журнал за 90 дней берётся одним запросом, период только режет его', async () => {
  const calls = [];
  const c = load({request: async (url, method, edges) => { calls.push(edges.length); return Array.from({length: 90}, (_, i) => i < 60 ? empty() : {providers: {claude: claude({'claude-opus-5-6': opus})}}); }});
  const {slice, first} = await c.loadUsageHistory();
  assert.deepEqual(calls, [91]);
  same([7, 30, 90].map(n => [slice(n).days.size, slice(n).total]), [[7, 6300], [30, 27000], [90, 27000]]);
  assert.equal(first, c.usageEdges(30)[0]);
});
