'use strict';
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const ui = path.join(__dirname, '../ui');

// В окне Tauri плагин диалогов подменяет confirm и alert: первый возвращает Promise, то есть всегда «да», второй ничего не покажет.
test('Окно спрашивает через confirmChatAction и ждёт ответа', () => {
  for (const name of fs.readdirSync(ui).filter((file) => file.endsWith('.js'))) {
    fs.readFileSync(path.join(ui, name), 'utf8').split('\n').forEach((line, index) => {
      const place = `${name}:${index + 1}`;
      assert.doesNotMatch(line, /(?:^|[^.\w])(?:window\.)?(?:confirm|alert)\(/, place);
      if (/confirmChatAction\(/.test(line)) assert.match(line, /await confirmChatAction\(|return confirmChatAction\(|function confirmChatAction\(/, place);
    });
  }
});

test('Код плагина не запускает команду без согласия и не засыпает вопросами', async () => {
  const code = fs.readFileSync(path.join(ui, 'plugins.js'), 'utf8');
  const asked = [], runs = [];
  let clock = 10000;
  const ctx = vm.createContext({
    window:{addEventListener() {}}, document:{addEventListener() {}, getElementById:() => null}, $:() => null, activeId:'r', rooms:new Map([['r',{workspace:'D:/p'}]]),
    Date:{now:() => clock}, confirmChatAction:(...text) => new Promise((answer) => asked.push({text, answer})),
    settingInvoke:async (command, args) => { runs.push([command, args.commandId]); }
  });
  vm.runInContext(code.slice(code.indexOf('const pluginConfirmLocks'), code.indexOf('function pluginEntries'))
    + 'function pluginDisplayStatus() {}\n' + code.slice(code.indexOf('async function runPluginAction'), code.indexOf('function pluginButton')), ctx);
  const action = {kind:'command', program:'cmd', args:['/c', 'dir']};
  const entry = {commands_enabled:true, plugin:{id:'p', name:'Плагин', commands:[{id:'c', title:'Список', action}]}};
  const fromCode = () => ctx.runPluginAction(entry, {kind:'command', id:'c'}, null, 'frame-1');
  const first = fromCode();
  await fromCode();
  assert.equal(asked.length, 1);
  assert.match(asked[0].text[1], /cmd \/c dir[\s\S]+D:\/p/);
  asked[0].answer(false);
  await first;
  assert.deepEqual(runs, []);
  await fromCode();
  assert.equal(asked.length, 1, 'сразу после ответа вопрос не повторяется');
  const click = ctx.runPluginAction(entry, action);
  assert.equal(asked.length, 2, 'нажатие пользователя паузы не ждёт');
  asked[1].answer(true);
  await click;
  assert.deepEqual(JSON.parse(JSON.stringify(runs)), [['extensions_run_action', 'c']]);
  clock += 2000;
  const later = fromCode();
  assert.equal(asked.length, 3);
  asked[2].answer(false);
  await later;
  assert.equal(runs.length, 1);
});
