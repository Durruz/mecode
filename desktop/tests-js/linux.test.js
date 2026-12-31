'use strict';
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

test('Linux отправляет системные уведомления только при включённой настройке', async () => {
  const app = fs.readFileSync(path.join(__dirname, '../ui/app.js'), 'utf8');
  const calls = [];
  const settingsPreferences = {notifyLevel:'off'};
  const notify = vm.runInNewContext(app.slice(app.indexOf('async function notifyTurnFinished('),
    app.indexOf('const commandSummaries =')) + '\nnotifyTurnFinished', {
    MECODE_OS:'linux', rooms:new Map(), modes:{}, names:{codex:'Codex'}, settingsPreferences,
    document:{hasFocus:()=>false}, noteTurn() {}, splitAgentQuestion:()=>({}), splitPairBlock:text=>({text}),
    settingInvoke:(cmd,args)=>calls.push([cmd,args])
  });
  const send = text => notify('room', 'codex', {kind:'response', text});
  await send('Готово?');
  settingsPreferences.notifyLevel = 'input';
  await send('Готово');
  await send('Готово?');
  assert.equal(calls.length, 1);
  assert.equal(calls[0][0], 'show_windows_notification');
  assert.equal(calls[0][1].body, 'Codex: Готово?');
});

test('При ручном обновлении окно не запрашивает каталог Windows и не ставит таймеры', async () => {
  const calls = [];
  const chip = {dataset:{}, addEventListener() {}}, pop = {hidden:true, addEventListener() {}};
  const nodes = {'update-chip':chip, 'update-pop':pop, 'update-status':{}, 'update-version':{}};
  const ctx = vm.createContext({
    window:{__TAURI__:{core:{invoke:true}}, addEventListener() {}},
    document:{getElementById:id => nodes[id], addEventListener() {}},
    ResizeObserver:class { observe() {} },
    settingInvoke:async (_, {action}) => {
      calls.push(action);
      return {current:'0.14.2', manual:true, defaultProfile:true};
    }
  });
  const code = fs.readFileSync(path.join(__dirname, '../ui/updates.js'), 'utf8');
  await vm.runInContext(code + '\nmecodeUpdates.init()', ctx);
  assert.deepEqual(calls, ['info']);
  assert.equal(nodes['update-status'].textContent, 'Вручную');
  assert.equal(nodes['update-version'].textContent, 'v0.14.2');
});

const source = name => fs.readFileSync(path.join(__dirname, '../ui/'+name+'.js'), 'utf8');

test('Linux различает регистр папок и сохраняет корневой каталог', () => {
  const app = source('app');
  const start = app.indexOf('function workspaceKey(');
  const key = vm.runInNewContext(app.slice(start,app.indexOf('\n}',start)+2)+'\nworkspaceKey', {MECODE_OS:'linux'});
  assert.equal(key('/'), '/');
  assert.equal(key('/home/a/'), '/home/a');
  assert.notEqual(key('/home/A'), key('/home/a'));
});

test('Linux передаёт имена локальных ссылок в GTK с указанием источника', async () => {
  const app = source('composer');
  const calls = [];
  const selected = vm.runInNewContext(app.slice(app.indexOf('function selectedFilePaths('),app.indexOf('function localDraftItem('))+
    '\nselectedFilePaths', {MECODE_OS:'linux', settingInvoke:async(cmd,args)=>{calls.push([cmd,args]);return ['/tmp/Папка'];}});
  const paths = await selected([{name:'Папка'}], true);
  assert.deepEqual(paths,['/tmp/Папка']);
  assert.deepEqual(JSON.parse(JSON.stringify(calls)), [['linux_file_paths',{names:['Папка'],paste:true}]]);
});

test('Сервисы Linux показывают имена программ без расширения exe', () => {
  const commands = vm.runInNewContext(source('services-runtime')+'\nObject.values(runtimeDefinitions).map(v=>v[2])',{MECODE_OS:'linux'});
  assert.deepEqual(Array.from(commands),['llama-server','ollama','lms','vllm','python3','whisper-server']);
});

test('В терминале Linux архив GitHub загружается через curl', () => {
  const app = source('setup');
  const command = vm.runInNewContext(app.slice(app.indexOf('function githubTerminalCommand('), app.indexOf('function showGithubDownload('))+
    '\ngithubTerminalCommand', {setupLinux:true});
  assert.match(command('example/repo', 'zip'), /^curl .*example\/repo\/zipball/);
  assert.equal(command('example/repo;whoami','zip'),'');
});
