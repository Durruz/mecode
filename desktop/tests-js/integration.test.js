"use strict";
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
    rooms: new Map([['room', {id: 'room', workspace: 'dir'}]]), activeId: 'room', addOption() {}});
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
  context.reviewLoad = () => loading.promise;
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

test('История: сегодня, вчера и прошлые недели определяются по местной полуночи', () => {
  const code = ui('app.js');
  const ctx = vm.createContext({});
  vm.runInContext(code.slice(code.indexOf('function roomDayGroup('), code.indexOf('function renderRoomRow(')), ctx);
  const now = new Date(2026, 0, 1, 0, 1);
  assert.equal(ctx.roomDayGroup(now.valueOf(), now), 'Сегодня');
  assert.equal(ctx.roomDayGroup(new Date(2025, 11, 31, 23, 59).valueOf(), now), 'Вчера');
  assert.equal(ctx.roomDayGroup(new Date(2025, 11, 22).valueOf(), now), 'За месяц');
  assert.equal(ctx.shortWorkspace('D:\\dev\\NewMe\\'), 'NewMe');
  assert.equal(ctx.shortWorkspace(''), 'Без папки');
});

test('Задачи: различает одноимённые папки и учитывает формат путей Windows', () => {
  const {context} = panelHost();
  vm.runInContext(ui('tasks.js'), context);
  assert.equal(context.taskFolderKey('D:\\NewMe\\'),context.taskFolderKey('d:/newme'));
  assert.notEqual(context.taskFolderKey('D:\\NewMe'),context.taskFolderKey('D:\\dev\\NewMe'));
});
