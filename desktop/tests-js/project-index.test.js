'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const tick = () => new Promise(resolve => setImmediate(resolve));
function fixture(scan) {
  const timers = new Map();
  let visible = true, generation = 0;
  const context = vm.createContext({
    setTimeout(fn, ms) { assert.equal(ms, 30000); timers.set(fn, ms); return fn; },
    clearTimeout(fn) { timers.delete(fn); }
  });
  vm.runInContext(fs.readFileSync(path.join(__dirname, '../ui/project-index.js'), 'utf8'), context);
  const index = context.createProjectIndex((command, data) => {
    if (command === 'project_index_reset') return ++generation;
    assert.equal(command, 'project_index_scan');
    assert.equal(data.token, generation);
    return scan(data.projectId);
  }, () => {}, () => visible);
  return {index, timers, hide() { visible = false; }, async next() {
    const [fn] = timers.keys(); timers.delete(fn); fn(); await tick();
  }};
}
test('Индекс: запоздалый результат не заменяет сводку нового проекта', async () => {
  let finish;
  const {index, timers} = fixture(id => id === 'a' ? new Promise(r => {finish = r;}) : {languages:[['Rust',4],['CSS',2]]});
  index.toggle('a'); await tick();
  assert.equal(timers.size, 0);
  index.toggle('b'); await tick();
  finish({languages:[]}); await tick();
  assert.equal(index.current.message, 'Файлов: 6 · Rust: 4 · CSS: 2');
  assert.equal(timers.size, 1);
  index.stop(); assert.equal(timers.size, 0);
});
test('Индекс: скрытая страница не запускает обход, остановка удаляет таймер', async () => {
  let count = 0;
  const {index, next, hide, timers} = fixture(() => {count++; return {languages:[]};});
  index.toggle('a'); await tick(); await next(); assert.equal(count, 2);
  hide(); await next(); assert.equal(count, 2);
  index.toggle('a'); assert.equal(index.current, null); assert.equal(timers.size, 0);
});
test('Индекс: сбой не вызывает цикл повторов, доступен ручной перезапуск', async () => {
  let calls = 0;
  const {index, timers} = fixture(() => {if (!calls++) throw Error('private path'); return {languages:[]};});
  index.toggle('a'); await tick(); assert.equal(index.current.failed, true);
  assert.doesNotMatch(index.current.message, /private path/); assert.equal(timers.size, 0);
  index.toggle('a'); await tick(); assert.match(index.current.message, /пока нет/);
});
