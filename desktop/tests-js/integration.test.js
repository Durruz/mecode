"use strict";
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const ui = name => fs.readFileSync(path.join(__dirname, '..', 'ui', name), 'utf8');

test('Все скрипты окна загружаются вместе без повторных глобальных объявлений', () => {
  const files = Array.from(ui('index.html').matchAll(/<script src="([^"]+)"/g), m => m[1]);
  assert.ok(files.includes('app.js'));
  assert.equal(new Set(files).size, files.length);
  new vm.Script(files.map(ui).join('\n;\n'));
});

function panelHost() {
  const content = { replaceChildren(next) {
    if (this.current) this.current.parentNode = null;
    this.current = next;
    next.parentNode = this;
  }};
  const node = () => ({append() {}, setAttribute() {}});
  const context = vm.createContext({document: {getElementById: () => null}, node, bbCard: node,
    rooms: new Map([['room', {id: 'room', workspace: 'dir'}]]), toolRoom: () => 'room', addOption() {}});
  return {context, content};
}

test('Ответ Git для задач не перезаписывает открытую за это время вкладку', async () => {
  const {context, content} = panelHost();
  const git = Promise.withResolvers();
  const started = Promise.withResolvers();
  context.panel = 'tasks';
  context.settingInvoke = method => {
    if (method === 'tasks_overview') return [];
    started.resolve();
    return git.promise;
  };
  vm.runInContext(ui('tasks.js'), context);
  const rendering = context.renderTasksPanel(content);
  await started.promise;
  context.panel = 'activity';
  const activity = {};
  content.replaceChildren(activity);
  git.resolve({branches: []});
  await rendering;
  assert.equal(content.current, activity);
});

test('Ошибка старого запроса ревью не меняет новую панель', async () => {
  const {context, content} = panelHost();
  context.panel = 'review';
  vm.runInContext(ui('run-review.js'), context);
  const loading = Promise.withResolvers();
  context.settingInvoke = (name, args) => {
    assert.equal(name, 'run_review_context');
    assert.equal(args.roomId, 'room');
    return loading.promise;
  };
  const rendering = context.renderRunReview(content, {id: 'room'});
  context.panel = 'tasks';
  const tasks = {};
  content.replaceChildren(tasks);
  loading.reject(new Error('stale'));
  await rendering;
  assert.equal(content.current, tasks);
});

test('Плагин выбирает действие по ID манифеста, неизвестные и слишком длинные запросы игнорируются', async () => {
  const context = vm.createContext({window: {addEventListener() {}}, $: () => null, settingInvoke: async () => ({installed: []})});
  vm.runInContext(ui('plugins.js'), context);
  const inserted = [];
  context.insertPluginPrompt = text => inserted.push(text);
  const entry = {plugin: {name: 'test', commands: [{id: 'hello', action: {kind: 'prompt', text: 'ok'}}]}};
  const send = action => context.runPluginAction(entry, action, null, 'frame');
  await send({kind: 'command', id: 'missing'});
  await send({kind: 'prompt', text: 'a'.repeat(20001)});
  await send({kind: 'command', id: 'hello', text: 'wrong'});
  assert.deepEqual(inserted, ['ok']);
});

test('История: сегодня, вчера и числа за неделю определяются по местной полуночи', () => {
  const code = ui('app.js');
  const ctx = vm.createContext({uiLocale: 'ru-RU'});
  vm.runInContext(code.slice(code.indexOf('function roomDayGroup('), code.indexOf('let projectToOpen')), ctx);
  const now = new Date(2026, 0, 1, 0, 1);
  assert.equal(ctx.roomDayGroup(now.valueOf(), now), 'Сегодня');
  assert.equal(ctx.roomDayGroup(new Date(2025, 11, 31, 23, 59).valueOf(), now), 'Вчера');
  assert.equal(ctx.roomDayGroup(new Date(2025, 11, 29, 8).valueOf(), now), '29 дек.');
  assert.equal(ctx.roomDayGroup(new Date(2025, 11, 26, 8).valueOf(), now), '26 дек.');
  assert.equal(ctx.roomDayGroup(new Date(2025, 11, 25, 23).valueOf(), now), 'Ранее');
  assert.equal(ctx.shortWorkspace('D:\\dev\\NewMe\\'), 'NewMe');
  assert.equal(ctx.shortWorkspace(''), 'Без папки');
});

test('Задачи: различает одноимённые папки и учитывает формат путей Windows', () => {
  const {context} = panelHost();
  vm.runInContext(ui('tasks.js'), context);
  assert.equal(context.taskFolderKey('D:\\NewMe\\'),context.taskFolderKey('d:/newme'));
  assert.notEqual(context.taskFolderKey('D:\\NewMe'),context.taskFolderKey('D:\\dev\\NewMe'));
});

test('FreeHand: каталог аккаунта больше профиля, выбор, поиск, выключение и возврат профиля', async () => {
  const code = ui('settings-bb.js');
  const all = [];
  function node(tag, cls, text) {
    const el = {tag, cls, text, isConnected: true, children: [], classList: {remove(){},toggle(){}},
      append(...items) {this.children.push(...items);}, replaceChildren(){this.children=[];},
      setAttribute(key, value) {this[key]=value;}, addEventListener(key, run){this[key]=run;}, value: ''};
    all.push(el);
    return el;
  }
  const opened = [], buttons = new Map(), calls = [];
  const entries = {};
  const models = Array.from({length: 45}, (_, i) => ({id: `chat-${i}`, name: `Чат ${i}`}));
  const ctx = vm.createContext({node, crypto: {randomUUID: () => 'id'}, request: async () => ({acp_profiles: {entries}}),
    settingsButton: (label, run) => {buttons.set(label,run); return node('button','',label);},
    settingInvoke: async (method, opts) => {
      calls.push([method, opts.login]);
      return method === 'freehand_models' ? models : {version:'0.1.5', chatgpt:true};
    },
    openSettingsSection: async id => opened.push(id),
    saveCoreSettings: async patch => {
      for (const [id, changes] of Object.entries(patch.acp_profiles.entries)) entries[id] = {...entries[id], ...changes};
    },
  });
  vm.runInContext(code.slice(code.indexOf('function renderExperimentalSettings'), code.indexOf('function applyStreamerMode')), ctx);
  vm.runInContext(ui('freehand.js'), ctx);
  await ctx.renderExperimentalSettings(node());
  assert.deepEqual(calls, [['freehand_setup', false], ['freehand_models', undefined]]);
  const list = all.find(el => el.cls === 'fh-list');
  assert.equal(list.children.length, 45);
  const search = all.find(el => el.cls === 'fh-search');
  search.value = 'Чат 44'; search.input();
  assert.equal(list.children.length, 1);
  list.children[0].click();
  await all.find(el => el.tag === 'form').submit({preventDefault(){}});
  const profile = entries['acp-id'];
  assert.equal(profile.launch.bin, 'mecode:freehand');
  assert.deepEqual([...profile.launch.args], ['chat-44']);
  assert.equal(profile.alias, 'freehand');
  await ctx.renderExperimentalSettings(node());
  await buttons.get('Отключить FreeHand')();
  assert.equal(entries['acp-id'].archived, true);
  await ctx.renderExperimentalSettings(node());
  await buttons.get('Включить FreeHand')();
  assert.deepEqual(entries, {'acp-id': {...profile, archived: false}});
  assert.deepEqual(opened, ['experiments', 'experiments', 'experiments']);
});

test('Проводник: обычные файлы копируются, большие файлы и папки идут по пути', async () => {
  const code = ui('composer.js');
  const events = {}, files = new Map(), sending = new Set();
  let highlighted, error;
  const chat = {contains: el => el === 'chat', classList:{toggle(_,v){highlighted=v;}, remove(){highlighted=false;}}};
  const ctx = vm.createContext({pendingFiles:files, sending, fileLimit:100, resolvingFiles:new Map(), activeId:null, rooms:new Map(),
    draft:{focus(){}, value:'черновик'}, window: {addEventListener(){}}, $:()=>({hidden:true}),
    document: {querySelector:s => s === 'main.conversation' ? chat : null, addEventListener:(k,fn)=>events[k]=fn},
    renderDraftFiles(){}, renderControls(){}, showError:(_,msg)=>{error=msg;}, File});
  vm.runInContext(code.slice(code.indexOf('function addPickedFiles('), code.indexOf('function handleDraftPaste(')),ctx);
  ctx.selectedFilePaths = async files => Array.from(files, file=>`D:/test/${file.name}`);
  ctx.initializeFileDrop();
  const item = (name,size,isDirectory=false) => ({kind:'file',getAsFile:()=>new File(['a'.repeat(size)], name),webkitGetAsEntry:()=>({isDirectory})});
  const evt = {target:'chat', preventDefault(){this.prevented=true;}, dataTransfer:{types:['Files'],
    items:[item('а.txt',100),item('а.txt',2),item('big',101),item('dir',0,true)]}};
  events.dragover(evt);
  assert.equal(highlighted,true);
  assert.equal(evt.dataTransfer.dropEffect,'copy');
  events.drop(evt);
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(highlighted,false);
  assert.deepEqual(Array.from(files.get(null), e=>e.file.name), ['а.txt','а-2.txt','big','dir']);
  assert.equal(ctx.draft.value,'черновик');
  assert.equal(error,null);
  assert.equal(files.get(null)[2].file.local,'file');
  assert.equal(files.get(null)[3].file.local,'folder');
  assert.equal(files.get(null)[3].file.path,'D:/test/dir');
  events.drop({...evt,target:'outside'});
  sending.add(null);
  events.drop(evt);
  assert.equal(files.get(null).length,4);
  const move = {...evt, prevented:false, dataTransfer:{types:['text/mecode-room']}};
  events.dragover(move);
  assert.equal(move.prevented,false);
});

test('Настройки: папки чатов и зарегистрированные проекты объединяются по пути Windows, а не имени', () => {
  const app = ui('app.js');
  const key = app.slice(app.indexOf('function workspaceKey('), app.indexOf('function workspaceName('));
  const rooms = new Map([
    ['first', {id:'first',workspace:'d:/Demo/App'}],
    ['current',{id:'current',workspace:'D:/Demo/App/'}],
    ['other',{id:'other',workspace:'D:/Extra/App'}],
    ['hidden',{id:'hidden',workspace:'D:/Old',archived:true}]
  ]);
  const ctx=vm.createContext({rooms, activeId:'current'});
  vm.runInContext(key+ui('settings-workspace.js'),ctx);
  const folders=ctx.settingsWorkspaceOptions([{name:'App', workspace:'\\\\?\\D:\\Demo\\App',available:true}]);
  assert.equal(folders.size,2);
  assert.equal(ctx.settingsWorkspaceSelection(folders).roomId,'current');
  assert.equal(ctx.settingsWorkspaceSelection(folders).registered,true);
  const labels=ctx.settingsFolderLabels(folders);
  assert.equal(labels[0][1],'App · D:\\Demo\\App');
  assert.equal(labels[1][1],'App · D:/Extra/App');
  vm.runInContext("settingsWorkspaceKey=workspaceKey('D:/Extra/App')",ctx);
  assert.equal(ctx.settingsWorkspaceSelection(folders).roomId,'other');
  assert.equal(ctx.activeId,'current');
});

test('Настройки: для проекта без чата выбирается именно этот проект, а не чужой чат', () => {
  const app=ui('app.js');
  const ctx=vm.createContext({rooms:new Map(),activeId:null});
  vm.runInContext(app.slice(app.indexOf('function workspaceKey('),app.indexOf('function workspaceName('))+ui('settings-workspace.js'),ctx);
  const options=ctx.settingsWorkspaceOptions([{workspace:'C:/Demo',name:'Demo',available:true}]);
  assert.equal(ctx.settingsWorkspaceSelection(options).roomId,undefined);
  assert.equal(ctx.settingsFolderLabels(options)[0][1],'Demo');
  assert.equal(ctx.settingsPath('\\\\?\\UNC\\computer\\dir'),'\\\\computer\\dir');
});

test('Команда: шаги не переходят в готовые после остановки', () => {
  const {modesContext,teamRun,plain}=require('./modes-context.js'),{ctx}=modesContext();
  const run=teamRun(['completed','running','queued','queued']),states=()=>plain(ctx.teamCards(run).map(card=>card.state));
  assert.deepEqual(states(),['done','now','wait','wait']);
  for(const status of ['failed','canceled']){run.status=status;assert.deepEqual(states(),['done','warn','wait','wait']);}
  run.status='completed';for(const step of run.steps)step.status='completed';
  assert.deepEqual(states(),['done','done','done','done']);
});
