'use strict';
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const ui=name=>fs.readFileSync(path.resolve(__dirname,'../ui',name+'.js'),'utf8');
const app=ui('app');
function fixture(){
  const ctx=vm.createContext({});
  vm.runInContext(ui('activity')+'\n'+app.slice(app.indexOf('const turnInfo ='),app.indexOf('setInterval(refreshLiveTurns')),ctx);
  return ctx;
}
test('Текущая операция, результат и код выхода не дублируют команду',()=>{
  const ctx=fixture(),entry=ctx.turnEntry('r','codex',true);
  ctx.rememberAction(entry,'$ cargo test',true);
  assert.equal(entry.action.label,'Запускает тесты');
  ctx.turnSignal('r','codex','$ cargo test → 101');
  assert.equal(entry.action.failed,true);
  assert.equal(entry.recent.length,1);
  assert.equal(entry.recent[0].detail,'cargo test');
  assert.equal(ctx.describeActivity('$ cargo test → 0').failed,false);
});
test('Различает чтение, запись, поиск и описания FreeHand',()=>{
  const {describeActivity:d}=fixture();
  assert.equal(d('Read: D:/Проект/a.rs').label,'Читает файл');
  assert.equal(d('файлы: update app.js, add b').detail,'~ app.js, + b');
  assert.equal(d('Bash: git diff\nСверяет изменения').label,'Сверяет изменения');
  assert.equal(d('Edit: x').detail,'x');
  assert.equal(d('$ rg test src',true).label,'Ищет по проекту');
  assert.equal(d('$ cat README',true).label,'Читает файл');
  assert.equal(d('Размышление').detail,'');
});
test('Чувствительные параметры не попадают в карточку и список недавних действий',()=>{
  const {rememberAction}=fixture(),entry={};
  for(const s of ['$ cmd --token demo','Bash: git fetch https://a:demo@host','Authorization: Bearer demo','Bash: test\npassword=demo']){
    rememberAction(entry,s,true);
    assert.ok(!JSON.stringify(entry).includes('demo'));
  }
});
test('Таймер хода, отсутствие событий, поток ответа и ограничение списка',()=>{
  const ctx=fixture(),entry=ctx.turnEntry('r','codex',true),room={id:'r',busy:['codex']};
  for(let i=0;i<9;i++)ctx.turnSignal('r','codex','Read: '+i);
  assert.equal(entry.recent.length,5);
  assert.equal(entry.recent[0].detail,'4');
  entry.start=0;entry.last=30000;
  assert.equal(ctx.liveTurn(room,'codex',61000).elapsed,'1 мин 1 с');
  assert.equal(ctx.liveTurn(room,'codex',61000).warn,true);
  ctx.turnSignal('r','codex');
  assert.equal(ctx.liveTurn(room,'codex').label,'Пишет ответ');
  assert.equal(ctx.liveTurn(room,'codex').warn,false);
  assert.equal(ctx.liveTurn(room,'claude').label,'В очереди');
});
test('Командные действия видны участникам и в исходном чате, чужая команда не смешивается',()=>{
  const a={id:'a',busy:['claude']},parent={id:'t',workflow:true,parent_id:'a'},one={id:'1',workflow:true,parent_id:'t',busy:['codex']};
  const two={id:'2',workflow:true,parent_id:'t',queued:['codex']},other={id:'b',workflow:true,parent_id:'q',busy:['acp']};
  const all=new Map([a,parent,one,two,other].map(r=>[r.id,r]));
  const ids=r=>Array.from(fixture().activeParticipants(r,all),x=>x.room.id);
  assert.deepEqual(ids(a),['a','1','2']);
  assert.deepEqual(ids(parent),['1','2']);
  assert.deepEqual(ids(one),['1']);
  one.busy=[];two.queued=[];assert.deepEqual(ids(a),['a']);
});

test('Цель команды видна и при запуске через PowerShell или Bash',()=>{
  const {commandPurpose:purpose}=fixture();
  assert.equal(purpose('"C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe" -NoProfile -Command "Get-Content app.js"'),'Читает файл');
  assert.equal(purpose("/bin/bash -lc 'git status -sb'"),'Проверяет изменения Git');
  assert.equal(purpose("pwsh -Command npm run build"),'Собирает проект');
  assert.equal(purpose('echo cargo test'),'');
});

test('Многострочная команда Codex сохраняет код завершения и все строки',()=>{
  const ctx=fixture(),entry={};
  const command='$ pwsh -Command "cd src\ncargo test"';
  ctx.rememberAction(entry,command,true);
  assert.equal(entry.action.label,'Выполняет команду');
  ctx.rememberAction(entry,command+' → 101',false);
  assert.equal(entry.recent.length,1);
  assert.equal(entry.action.failed,true);
  assert.ok(entry.action.detail.endsWith('cargo test"'));
});
test('Краткая сводка использует имена файлов, заметки Bash, цель команды и код выхода',()=>{
  const {activityPreview:p,describeActivity:d}=fixture();
  assert.equal(p('Read: D:/work/crates/mecode-core/src/agents/claude_api.rs').text,'Чтение claude_api.rs');
  assert.equal(p('Edit: C:\\work\\tool_loop.rs').text,'Правка tool_loop.rs');
  assert.equal(p('файлы: update app.js, add b').text,'Изменения app.js, b');
  assert.equal(p('Bash: cd /d/work && cargo check\nПроверить сборку проекта').text,'Проверить сборку проекта');
  assert.equal(p('Bash: cd /d/work && grep -n "let mut cmd" tool_loop.rs | head\nПроверить импорты в tool_loop.rs').text,'Проверить импорты в tool_loop.rs');
  assert.equal(p('$ cargo test').text,'Запуск тестов');
  assert.equal(p('$ cargo test → 0').text,'Запуск тестов · код 0');
  assert.equal(p('$ cargo test → 101').text,'Запуск тестов · код 101');
  assert.equal(p('$ echo private-output').text,'Команда');
  assert.ok(!p('$ echo private-output').text.includes('private'));
  assert.equal(p('$ cmd --token private-demo').text,'Действие с закрытыми данными');
  assert.ok(!p('$ cmd --token private-demo').text.includes('private-demo'));
  assert.equal(p('Произвольный вывод').text,'Действие агента');
  assert.ok(!p('Произвольный вывод').text.includes('Произвольный'));
  assert.equal(d('$ cargo test → 101').kind,'command');
});
test('Заметка с кодом не считается ошибкой команды',()=>{
  const {activityPreview:p,describeActivity:d}=fixture();
  const raw='Bash: cd /d/work && cargo test\nПроверить код 404';
  assert.equal(d(raw).exitCode,undefined);
  assert.equal(p(raw).failed,false);
  assert.equal(p(raw).text,'Проверить код 404');
});
test('Долгая команда показывает цель и ожидание результата без строк скрипта',()=>{
  const ctx=fixture(),entry=ctx.turnEntry('r','claude',true),room={id:'r',busy:['claude']};
  const old="Bash: python - <<'EOF'\ndef edit(path, pairs):\n    pass\nEOF\nСборка";
  assert.equal(ctx.activityPreview(old).text,'Команда');
  for(const tool of ['Bash','PowerShell']){
    ctx.turnSignal('r','claude',tool+': python setup.py\nСборка проекта');
    ctx.rememberAction(entry,'Выполняет команду',true);
    const state=ctx.liveTurn(room,'claude',entry.last+150000);
    assert.equal(state.label,'Сборка проекта');
    assert.match(state.warning,/Ждём результат команды .*2 мин 30 с/);
    ctx.rememberAction(entry,'Ждёт ответа модели',true);
    assert.equal(ctx.liveTurn(room,'claude').label,'Ждёт ответа модели');
  }
  assert.equal(entry.recent.length,2);
});
test('Сводка хранит три последних различных действия и пропускает размышление',()=>{
  const {appendActivityPreview:add}=fixture(),list=[];
  add(list,'Размышление');
  assert.deepEqual(list.map(x=>x.text),['Размышление']);
  add(list,'Grep: tool_loop');
  add(list,'Размышление');
  add(list,'Grep: tool_loop');
  assert.deepEqual(list.map(x=>x.text),['Поиск по проекту']);
  for(const text of ['Read: D:/w/claude_api.rs','Bash: cd /d/work && cargo check\nПроверить сборку проекта','Edit: D:/w/tool_loop.rs','Read: D:/w/claude_api.rs']) add(list,text);
  assert.deepEqual(list.map(x=>x.text),['Проверить сборку проекта','Правка tool_loop.rs','Чтение claude_api.rs']);
  assert.ok(list.every(x=>!x.think));
  add(list,'$ git diff --token private-demo');
  assert.deepEqual(list.map(x=>x.text),['Правка tool_loop.rs','Чтение claude_api.rs','Действие с закрытыми данными']);
  assert.ok(!JSON.stringify(list).includes('private-demo'));
});
test('Карточка хода показывает компактный контекст, а сырую команду оставляет в последних действиях',()=>{
  const ctx=fixture(),room={id:'r',busy:['codex']},entry=ctx.turnEntry('r','codex',true);
  ctx.rememberAction(entry,'Bash: cd /d/work && grep -n "let mut cmd" tool_loop.rs | head\nПроверить импорты в tool_loop.rs',true);
  let state=ctx.liveTurn(room,'codex');
  assert.equal(state.label,'Проверить импорты в tool_loop.rs');
  assert.equal(state.context,'');
  assert.ok(entry.recent[0].detail.includes('grep -n'));
  ctx.rememberAction(entry,'Read: D:/work/src/agents/claude_api.rs',true);
  state=ctx.liveTurn(room,'codex');
  assert.equal(state.context,'claude_api.rs');
  ctx.rememberAction(entry,'$ cargo test → 101',true);
  state=ctx.liveTurn(room,'codex');
  assert.equal(state.failed,true);
  assert.equal(state.detail,'cargo test');
  assert.equal(state.context,'Запуск тестов');
  assert.ok(!ctx.agentStatusText(room,'codex').text.includes('cargo test'));
});
test('Восстановление хода не перезаписывает новые действия при переподключении',async()=>{
  const ctx=fixture(),room={id:'r',busy:['codex','claude']};
  ctx.roomPath=()=>'/runs';
  ctx.refreshLiveTurns=()=>{};
  ctx.request=()=>Promise.resolve(room.busy.map(agent=>({agent,status:'running',activities:['Read: old'],created:'2026-01-01T04:05:06Z'})));
  ctx.restoreLiveTurns(room);
  ctx.turnSignal('r','codex','Edit: new');
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(ctx.turnEntry('r','claude').action.detail,'old');
  assert.equal(ctx.turnEntry('r','codex').action.detail,'new');
  assert.equal(ctx.turnEntry('r','codex').start,Date.parse('2026-01-01T04:05:06Z'));
});
