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
const sample={providers:{claude:{label:null,usage:{turns:2,input_tokens:20,output_tokens:7,cache_read_tokens:10,estimated_turns:1},models:{a:{tokens:25,estimated:true},b:{tokens:2,estimated:false}}}}};
test('Старые журналы: имена, кэш и оценочные ходы; запрос не возвращает историю',async()=>{
  let calls=0;
  const c=load('usage',{providerInfo:new Map(),names:{claude:'Claude'},request:async(url,method,edges)=>{
    calls++;
    assert.equal(url,'/api/tokens/daily');assert.equal(method,'POST');assert.equal(edges.length,8);
    return [sample,sample];
  }});
  const [a,b]=await Promise.all([c.loadTokenSummary(7),c.loadTokenSummary(7)]);
  assert.equal(calls,1);assert.equal(a,b);
  assert.deepEqual([a.total,a.input,a.output,a.cached,a.turns,a.estimated],[54,40,14,20,4,2]);
  assert.deepEqual([...a.providerList[0]],['Claude',54]);
  assert.equal(a.groupList[0].total,50);
  assert.equal(a.days.values().next().value.groups.get(a.groupList[1].key),2);
});
test('Сбой статистики не блокирует повторную загрузку', async()=>{
  let calls=0;
  const c=load('usage',{request:async()=>{if(!calls++) throw Error('offline');return [];}});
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
