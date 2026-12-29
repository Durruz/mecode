'use strict';
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const path = require('node:path');
const fs = require('node:fs');
test('Установщик, приложение и пакет mecode имеют одну версию', () => {
  const read = name => fs.readFileSync(path.join(__dirname, '..', name), 'utf8');
  const version = JSON.parse(read('tauri.conf.json')).version;
  const manifest = read('Cargo.toml').split(/^\[package\]\s*$/m)[1].split(/^\[/m)[0];
  const locked = read('Cargo.lock').split(/^\[\[package\]\]\s*$/m).find(block => /^name = "mecode"$/m.test(block));
  assert.ok(version && locked);
  for (const section of [manifest, locked]) {
    assert.equal(section.match(/^version\s*=\s*"([^"]+)"/m)?.[1], version);
  }
});
function load(script, globals = {}) {
  const context = vm.createContext({document:{getElementById:()=>null}, ...globals});
  vm.runInContext(fs.readFileSync(path.join(__dirname,'..','ui',script+'.js'),'utf8'),context);
  return context;
}
test('Одинаковые виджеты одновременно запрашивают только одну сводку',async()=>{
  let calls=0;
  const summary={total:54,input:40,output:14,cached:20,turns:4,estimated:2,providerList:[['Claude',54]]};
  const c=load('usage',{providerInfo:new Map(),names:{claude:'Claude'},request:async(url,method,query)=>{
    calls++;
    assert.equal(url,'/api/tokens/summary');assert.equal(method,'POST');assert.equal(query.edges.length,8);
    assert.equal(query.labels.claude,'Claude');assert.equal(query.chart,false);
    return {periods:{7:summary}};
  }});
  const [a,b]=await Promise.all([c.loadTokenSummary(7),c.loadTokenSummary(7)]);
  assert.equal(calls,1);assert.equal(a,b);assert.equal(a,summary);
});
test('Сбой статистики не блокирует повторную загрузку', async()=>{
  let calls=0;
  const c=load('usage',{providerInfo:new Map(),names:{},request:async()=>{if(!calls++) throw Error('offline');return {periods:{7:{total:0}}};}});
  await assert.rejects(c.loadTokenSummary(7),/offline/);
  assert.equal((await c.loadTokenSummary(7)).total,0);
});
test('7/30/90 дней по локальной полуночи и переход через Новый год',()=>{
  const c=load('usage');
  for(const period of [7,30,90]){
    const edges=c.usageEdges(period,new Date(2026,0,2,23));
    assert.equal(edges.length,period+1);
    assert.equal(edges.at(-1),new Date(2026,0,3).getTime());
    assert(edges.every(t=>new Date(t).getHours()===0));
  }
});
test('Чаты одной рабочей папки разделяют план, другие папки изолированы',()=>{
  const c=load('task-board');
  const key=c.boardStorageKey({id:'alpha',workspace:'d:\\project\\'});
  assert.equal(key,c.boardStorageKey({id:'beta',workspace:'d:/project'}));
  assert.notEqual(key,c.boardStorageKey({id:'alpha',workspace:'d:/project/worktree'}));
});
test('Поиск и порядок задач: сроки, открытые, затем завершённые',()=>{
  const c=load('task-board');
  const rows=[{title:'Проверить',date:'',stage:'todo'},{title:'Отчёт',date:'2025-01-02',stage:'done'},{title:'Проверить API',date:'2026-02-01',stage:'doing'}];
  assert.deepEqual(c.boardItems(rows,'',''),[rows[2],rows[0],rows[1]]);
  assert.deepEqual(c.boardItems(rows,'doing',' проверить '),[rows[2]]);
  assert.equal(rows[0].stage,'todo');
});
test('Логи предпросмотра: фильтр нечувствителен к регистру',()=>{
  const c=load('preview');
  assert.equal(c.previewLogLines(['ok','Ошибка','ошибка 2'],'ОШИБ'),'Ошибка\nошибка 2');
  assert.equal(c.previewLogLines(['ok'],'warn'),'Нет совпадений.');
});
