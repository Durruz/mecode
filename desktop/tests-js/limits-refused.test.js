const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const source = fs.readFileSync(path.join(__dirname, '../ui/app.js'), 'utf8').replaceAll('\r\n', '\n');
const piece = name => source.match(new RegExp(`^function ${name}\\([\\s\\S]*?^}`, 'm'))[0];

// Codex показывал 37 %, хотя провайдер уже отказал: проценты остались от прошлого замера.
function cards(refused) {
  const node = (tag, cls = '', text = '') => ({tag, cls, text, kids: [], dataset: {}, classList: {add() {}},
    append(...items) { this.kids.push(...items); }, prepend(...items) { this.kids.unshift(...items); }, replaceChildren(...items) { this.kids = items; }});
  const quotas = {codex: {plan: 'plus', updated_at: new Date().toISOString(), windows: [{id: '5h', used_percent: 63}, {id: '7d', used_percent: 20}]}};
  const context = vm.createContext({node, quotas, activeId: 'chat', providerInfo: new Map(), uiLocale: 'ru', quotaRequest: false, Date, String, Number, Boolean,
    tr: (text, ...values) => typeof text === 'string' ? text : text.reduce((all, part, i) => all + part + (values[i] ?? ''), ''),
    window: {cliAccounts: {button() {}, refused: (agent, room) => refused && agent === 'codex' && room === 'chat'}},
    providerIcon: () => node('i'), providerLabel: name => name, expiredClaude: () => false, resetText: () => '', trCore: text => text,
    remainingPercent: used => Number.isFinite(used) ? 100 - used : null, meter: value => node('meter', '', String(value)), clock: {format: () => ''}, date: {format: () => ''}});
  vm.runInContext(piece('limitRefused') + '\n' + piece('renderQuotaCards'), context);
  const root = node('div');
  context.renderQuotaCards(root, ['codex']);
  const all = item => [item.text, ...item.kids.flatMap(kid => typeof kid === 'string' ? [kid] : all(kid))];
  return all(root).join('|');
}

test('Отказ провайдера важнее старых процентов', () => {
  const text = cards(true);
  assert.match(text, /лимит исчерпан/);
  assert.doesNotMatch(text, /37|80/);
});

test('Без отказа панель показывает остаток', () => {
  const text = cards(false);
  assert.match(text, /37%/);
  assert.match(text, /80%/);
  assert.doesNotMatch(text, /исчерпан/);
});
