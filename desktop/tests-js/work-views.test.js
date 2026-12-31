'use strict';
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const fs = require('node:fs');
const path = require('node:path');
const read = file => fs.readFileSync(path.join(__dirname, '../ui', file), 'utf8');

test('Просмотр различает # в путях Windows, якорь строки и фрагмент file URL', () => {
  const ctx = vm.createContext({URL});
  vm.runInContext(read('viewer.js').split('function normalizeViewerTarget')[0], ctx);
  assert.equal(ctx.viewerPathOf('D:\\C#\\readme#1.md'), 'D:\\C#\\readme#1.md');
  assert.equal(ctx.viewerPathOf('D:/C#/src/file.cs#L12-L33'), 'D:/C#/src/file.cs');
  assert.equal(ctx.viewerPathOf('file:///D:/C%23/file%231.md#part'), 'D:/C#/file#1.md');
  assert.equal(ctx.viewerKind('C#/file#1.png'), 'image');
});

function notes(store, full = false) {
  const localStorage = {
    get length() { return store.size; },
    key: i => [...store.keys()][i],
    getItem: key => store.get(key) ?? null,
    setItem(key, text) {
      if (full) throw Error('quota');
      store.set(key, text);
    },
    removeItem: key => store.delete(key)
  };
  const ctx = vm.createContext({localStorage, setTimeout, clearTimeout, showError() {},
    document: {addEventListener() {}}, window: {addEventListener() {}}});
  vm.runInContext(read('chat-tools.js').split('function rememberDraftsRow')[0], ctx);
  vm.runInContext(read('workspace-review.js'), ctx);
  return vm.runInContext('({data:workspaceReviewNotes, forgetReviewNotes, reviewPlace})', ctx);
}

test('Замечания переживают обновление, удаление чата очищает только его записи', () => {
  const store = new Map();
  const first = '["room","D:/project"]/a.js';
  const second = '["room2","D:/project"]/a.js';
  const {data} = notes(store);
  data.set(first, 'первый');
  data.set(second, 'второй');
  data.beforeUpdate();
  const restored = notes(store);
  assert.equal(restored.data.get(first), 'первый');
  restored.forgetReviewNotes('room');
  assert.equal(notes(store).data.has(first), false);
  assert.equal(notes(store).data.get(second), 'второй');
  restored.data.remember(false);
  assert.equal(notes(store).data.has(second), false);
  assert.equal(restored.data.get(second), 'второй');
  assert.throws(() => restored.data.beforeUpdate(), /черновики/);
  restored.data.delete(second);
  restored.data.beforeUpdate();
});

test('При переполненном хранилище обновление откладывается до сохранения замечания', () => {
  const {data} = notes(new Map(), true);
  data.set('["room","D:/project"]/a.js', 'важно');
  assert.throws(() => data.beforeUpdate(), /Обновление отложено/);
});

test('У замечания названо место: строка, файл, шаг плана или вся работа', () => {
  const {reviewPlace} = notes(new Map());
  assert.equal(reviewPlace({target: 'file:src/a.js', line: 4}), 'src/a.js, строка 4');
  assert.equal(reviewPlace({target: 'file:src/a.js'}), 'src/a.js');
  assert.equal(reviewPlace({target: 'file:src/a.js:12'}), 'src/a.js, около строки 12', 'запись прежних версий');
  assert.equal(reviewPlace({target: 'step:2'}), 'Шаг плана 2');
  assert.equal(reviewPlace({target: 'general'}), 'Общее');
});
