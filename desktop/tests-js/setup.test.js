'use strict';
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const code = fs.readFileSync(path.join(__dirname, '../ui/setup.js'), 'utf8');

/** Логика обязательных программ без окна: ответы Windows и WinGet задаёт сам тест. */
function setup({answers = {}, saved = {}, wizard = null, os = "windows"} = {}) {
  const store = new Map(Object.entries(saved)), notices = [], calls = [], opened = [];
  const ctx = vm.createContext({
    window:{}, MECODE_OS:os, console, performance, setTimeout, Event:class { constructor(type) { this.type = type; } },
    localStorage:{getItem:(key) => store.get(key) ?? null, setItem:(key, value) => { store.set(key, String(value)); }},
    document:{dispatchEvent() {}, addEventListener() {}, removeEventListener() {}, querySelector:(query) => query.startsWith('#setup-wizard') ? wizard : null},
    rooms:new Map(), terminalSessions:new Map(), pushNotice:(item) => notices.push(item),
    settingInvoke:async (name, args) => {
      calls.push([name, args && JSON.parse(JSON.stringify(args))]);
      const answer = answers[name];
      return typeof answer === 'function' ? answer(args) : answer;
    }
  });
  vm.runInContext(code, ctx);
  ctx.opened = opened;
  vm.runInContext('openSetupWizard = (...args) => opened.push(args)', ctx);
  return {ctx, store, notices, calls, opened, run:(text) => vm.runInContext(text, ctx)};
}
const item = (key, state = 'ready', version = '30.0.1') => ({key, state, version, minimum:''});
const plain = (value) => JSON.parse(JSON.stringify(value));

test('Linux проверяет системные программы и запускает Agent Browser через npx', () => {
  const {run} = setup({os:'linux'});
  const essentials = plain(run('setupEssentials'));
  assert.deepEqual(Object.keys(essentials), ['git', 'node', 'python', 'uv']);
  assert.doesNotMatch(JSON.stringify(essentials), /windows|downloads\/win|WebView2/i);
  assert.deepEqual(plain(run('[setupPlugins[1].command, ...setupPlugins[1].args]')),
    ['npx', '--yes', 'agent-browser@0.45.0', 'mcp']);
  assert.equal(setup().run('setupPlugins[1].command'), 'cmd.exe');
});

test('Обновлением считается только версия новее той, что запускает Mecode', () => {
  const {run} = setup();
  for (const [next, now, newer] of [['26.15.1', '26.9.0', true], ['3.12.10', '3.13.5', false], ['2.56.1.2', '2.56.0.3', true],
    ['2.56.1', '2.56.1', false], ['1.0', null, true]]) {
    assert.equal(run(`setupNewer(${JSON.stringify(next)}, ${JSON.stringify(now)})`), newer, `${now} → ${next}`);
  }
  run(`Object.assign(setupPrograms, {items:${JSON.stringify([item('git'), item('python', 'ready', '3.13.5'), item('uv', 'missing', null)])}, updates:{git:'31', python:'3.12.10', uv:'1'}})`);
  assert.deepEqual(plain(run('setupUpdatable().map(i => i.key)')), ['git']);
});

test('Окно открывается само, только если не хватает того, о чём ещё не спрашивали', async () => {
  const start = async (missing, asked) => {
    const t = setup({answers:{setup_essentials:{winget:true, items:['git', 'python', 'uv'].map((key) => item(key, missing.includes(key) ? 'missing' : 'ready'))}},
      saved:asked === undefined ? {} : {'mecode.setup.asked':asked}});
    await t.run('checkEssentials()');
    return [t.opened.length, t.store.get('mecode.setup.asked')];
  };
  assert.deepEqual(await start([], undefined), [0, '[]']);
  assert.deepEqual(await start(['uv'], undefined), [1, '[]']);
  assert.deepEqual(await start(['uv'], '["python","uv"]'), [0, '["uv"]'], 'остальное поставили: о нём спросим, если снова пропадёт');
  assert.deepEqual(await start(['uv', 'python'], '["uv"]'), [1, '["uv"]']);
  assert.deepEqual(await start(['uv'], 'испорчено'), [1, '[]']);
  assert.deepEqual(await start(['uv'], '{"a":1}'), [1, '[]']);

  const broken = setup({answers:{setup_essentials:() => { throw Error('нет ответа'); }}});
  await broken.run('checkEssentials()');
  assert.equal(broken.opened.length, 0, 'сбой проверки не повод открывать окно');
});

test('Скрытая установка доходит до конца, запоминает выбор и сообщает итог', async () => {
  let release, late;
  const t = setup({answers:{
    setup_updates:() => new Promise((resolve) => { late = resolve; }),
    setup_essential:({key}) => key === 'uv' ? Promise.reject('нет места') : new Promise((resolve) => { release = () => resolve(item(key)); })
  }});
  t.run(`Object.assign(setupPrograms, {winget:true, items:${JSON.stringify([item('git'), item('node', 'old', '22.0.0'), item('uv', 'missing', null)])}})`);
  const search = t.run('searchSetupUpdates()');
  const first = t.run('installSetupPrograms([...setupMissing(setupPrograms.items), setupPrograms.items[0]])');
  assert.equal(t.run('installSetupPrograms([])'), first, 'вторая установка не начинается');
  late({git:'31'});
  await search;
  assert.deepEqual(plain(t.run('setupPrograms.updates')), {}, 'ответ WinGet, начатый до установки, устарел');
  assert.deepEqual(plain(t.run('setupPrograms.items.map(i => i.state)')), ['queued', 'installing', 'queued']);
  release();
  while (t.calls.length < 4) await new Promise((resolve) => setImmediate(resolve));
  release();
  await first;
  assert.deepEqual(t.calls.slice(1).map(([, args]) => args), [{key:'node', upgrade:false}, {key:'uv', upgrade:false}, {key:'git', upgrade:true}]);
  assert.deepEqual(plain(t.run('setupPrograms.items.map(i => [i.state, i.error || ""])')), [['ready', ''], ['ready', ''], ['missing', 'нет места']]);
  assert.equal(t.store.get('mecode.setup.chosen'), '["node","uv"]', 'обновление ничего не выбирает, установка выбирает');
  assert.deepEqual(t.notices.map((n) => [n.kind, n.source, n.label]), [['error', 'Программы', 'Не удалось: uv']]);
  assert.equal(t.run('setupPrograms.installing'), null);

  const seen = setup({wizard:{}, answers:{setup_essential:({key}) => item(key)}});
  seen.run(`Object.assign(setupPrograms, {items:${JSON.stringify([item('uv', 'missing', null)])}})`);
  await seen.run('installSetupPrograms(setupPrograms.items)');
  assert.equal(seen.notices.length, 0, 'итог виден в самом окне');
});
