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
    if (command === 'project_index_pending') return true;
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
function symbolFixture() {
  const timers = new Map(), pending = [], calls = [];
  const context = vm.createContext({
    setTimeout(fn, ms) {timers.set(fn, ms);return fn;},
    clearTimeout(fn) {timers.delete(fn);}
  });
  vm.runInContext(fs.readFileSync(path.join(__dirname, '../ui/project-index.js'), 'utf8'), context);
  const index = context.createProjectIndex((command, data) => {
    calls.push([command,data]);
    switch (command) {
      case 'project_index_reset': return 17;
      case 'project_index_scan': return {languages:[['Rust',1]],watching:true,symbols:2};
      case 'project_index_pending': return false;
      case 'project_index_text':
      case 'project_index_search': return new Promise(resolve => pending.push(resolve));
      case 'project_index_clear': return;
      default: throw Error(command);
    }
  }, () => {}, () => true);
  return {index,calls,pending,async run(ms){
    const pair = [...timers].find(([,delay]) => delay === ms);
    assert.ok(pair); timers.delete(pair[0]); pair[0](); await tick();
  }};
}
test('Индекс: нет повторного сканирования без событий, разбор только по запросу',async()=>{
  const {index,calls,run}=symbolFixture();
  index.toggle('a'); await tick(); await run(2000);
  assert.equal(calls.filter(([cmd])=>cmd==='project_index_scan').length,1);
  assert.equal(calls[1][1].symbols,false);
  index.analyze('a'); await tick();
  assert.equal(calls.at(-1)[1].symbols,true);
  await index.clear('a'); assert.equal(index.current,null);
  assert.equal(calls.at(-1)[0],'project_index_clear');
});
test('Поиск символов: поздний ответ и очистка строки не возвращают старые результаты',async()=>{
  const {index,run,pending}=symbolFixture();
  index.analyze('a'); await tick();
  index.search('old'); await run(180); index.search('new'); await run(180);
  pending[1]([{name:'new'}]); await tick(); pending[0]([{name:'old'}]); await tick();
  assert.equal(index.current.hits[0].name,'new');
  index.search(''); assert.equal(index.current.hits.length,0);
});
test('Связи: пустой фильтр открывает список, старый режим не заменяет обратные связи',async()=>{
  const {index,run,pending,calls}=symbolFixture();
  index.analyze('a'); await tick();
  index.search('', 'imports'); await run(180);
  assert.equal(calls.at(-1)[1].mode,'imports');
  index.search('lib.ts','usedBy'); await run(180);
  assert.equal(calls.at(-1)[1].mode,'usedBy');
  pending[1]([{kind:'edge',path:'app.ts',name:'lib.ts'}]); await tick();
  pending[0]([]); await tick();
  assert.equal(index.current.hits[0].path,'app.ts');
  index.search('lib2.ts'); await run(180);
  assert.equal(calls.at(-1)[1].mode,'usedBy');
  index.search('','symbols'); pending[2]([{kind:'edge'}]); await tick();
  assert.equal(index.current.hits.length,0);
});
test('Текст: только по Enter, с предупреждением о неполных результатах', async () => {
  const {index,run,pending,calls} = symbolFixture();
  index.analyze('a'); await tick();
  index.search('Пример','text'); await tick();
  assert.match(index.current.note,/Enter/);
  assert.equal(calls.some(([cmd])=>cmd==='project_index_text'),false);
  index.search('Пример','text',true); await run(180);
  assert.equal(calls.at(-1)[0],'project_index_text');
  pending[0]({hits:[{name:'Пример',line:2}],skipped:2,limited:true}); await tick();
  assert.match(index.current.note,/лимит.*Пропущено файлов: 2/);
  assert.equal(index.current.hits[0].line,2);
  index.search('Новый'); assert.equal(index.current.hits.length,0);
  index.search('Новый','text',true); await run(180);
  index.stop(); pending[1]({hits:[]}); await tick(); assert.equal(index.current,null);
});
