'use strict';
require('./window-context.js');
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const source=fs.readFileSync(path.resolve(__dirname,'../ui/team.js'),'utf8');
const {teamStage,teamFiles,teamSummary}=vm.runInNewContext(source+';({teamStage,teamFiles,teamSummary})',{isActiveWorkflow:r=>['running','queued'].includes(r.status)});
const {teamPreset,teamConflicts,teamWarnings}=vm.runInNewContext(source+';({teamPreset,teamConflicts,teamWarnings})');
test('Команда · руководитель и проверяющий отделены от исполнителей',()=>{
  const providers=[{id:'codex'},{id:'claude'},{id:'worker'}];
  const tasks=teamPreset(providers,'worker');
  assert.deepEqual(Array.from(tasks,r=>r.target),['worker','codex','claude','worker']);
  const plan={leader:true,review:true,tasks,max_turns:4};
  assert.equal(teamWarnings(plan).length,0);
  tasks[3].target='codex';
  assert.match(teamWarnings(plan).join(' '),/свою работу/);
  assert.throws(()=>teamPreset([{id:'codex'}]),/два разных/);
  const pair=teamPreset([{id:'fh',freehand:true},{id:'reader'}],'fh');
  assert.equal(pair[0].target,'reader');
  assert.equal(pair.at(-1).target,'reader');
});
test('Команда · конфликты путей на Windows и остаток ходов',()=>{
  const tasks=[{files:['src/Файл 1.js']},{files:['SRC/файл 1.js']},{files:['src']},{files:['src2']}];
  const warnings=teamConflicts(tasks);
  assert.equal(warnings.length,3);
  assert.match(warnings[0],/Шаги 1 и 2/);
  assert.equal(teamWarnings({tasks,turns:3,max_turns:4},1).length,3);
  assert.match(teamWarnings({tasks,turns:3,max_turns:4},2).at(-1),/Осталось по лимиту 1/);
});
test('Команда · завершение вне очереди, остановка одного агента и пауза',()=>{
  const run={team:{tasks:[{},{},{}]},completed_steps:1,total_steps:3,status:'running',steps:[{status:'running'},{status:'completed'},{status:'queued'}]};
  const stages=()=>run.steps.map((_,i)=>teamStage(run,i));
  assert.deepEqual(stages(),['running','done','waiting']);
  run.steps[0].status='canceled';run.status='paused';
  assert.deepEqual(stages(),['blocked','done','waiting']);
  assert.match(teamSummary(run),/33%/);
});
test('Команда · список файлов не разбивает пути по пробелам',()=>{
  assert.deepEqual([...teamFiles(' src/тест 1.js\r\n\nsrc/b.rs\nsrc/b.rs')],['src/тест 1.js','src/b.rs']);
});
test('Команда · мобильный режим просмотра не отправляет команды',async()=>{
  const html=fs.readFileSync(path.resolve(__dirname,'../../crates/mecode-server/web/index.html'),'utf8');
  const js=html.split('<script type="module">')[1].split('</script>')[0];
  const calls=[];
  const controls=vm.runInNewContext(js.slice(js.indexOf('async function controlTeam('),js.indexOf('async function showTeams('))+';controlTeam',
    {caps:{readonly:true},teamPanel:{open:true},api:(...args)=>calls.push(args),confirm:()=>true});
  await controls({id:'run'},'stop',1);
  assert.equal(calls.length,0);
  new vm.Script('(async()=>{'+js+'})()');
});
