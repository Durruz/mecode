'use strict';
require('./window-context.js');
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const ui=name=>fs.readFileSync(path.resolve(__dirname,'../ui',name+'.js'),'utf8');
const app=ui('app');
function fixture(){
  const document={hidden:false,addEventListener(name,fn){this[name]=fn;}};
  const ctx=vm.createContext({document});
  vm.runInContext(ui('changes-card')+'\n'+ui('activity')+'\n'+app.slice(app.indexOf('const turnInfo ='),app.indexOf('const sending =')),ctx);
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
test('План из истории читается целиком, а похожий текст планом не считается',()=>{
  const ctx=fixture(),text='План: Сначала тесты\n[x] Прочитать\n[~] Поправить [a]\n[ ] Проверить';
  const plan=ctx.parsePlan(text);
  assert.equal(plan.note,'Сначала тесты');
  assert.deepEqual([...plan.steps].map(s=>[s.state,s.text]),[['completed','Прочитать'],['in_progress','Поправить [a]'],['pending','Проверить']]);
  assert.equal(ctx.parsePlan('План\n[ ] Раз').note,'');
  for(const other of ['План','План готов\n[x] Раз','План\nРаз','Bash: x\n[x] Раз','',null])assert.equal(ctx.parsePlan(other),null,String(other));
  assert.equal(ctx.activityPreview(text).text,'План · 1 из 3');
  assert.equal(ctx.planStateName('in_progress',true),'Выполняется');
  assert.equal(ctx.planStateName('in_progress',false),'Не закончено');
  // Итоговый план не подменяет последнее действие в карточке.
  const entry=ctx.turnEntry('r','codex',true);
  ctx.turnSignal('r','codex','$ cargo test → 0');
  const action=entry.action;
  ctx.turnSignal('r','codex',text);
  assert.equal(entry.action,action);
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
  for(let i=0;i<70;i++)ctx.turnSignal('r','codex','Read: '+i);
  assert.equal(entry.recent.length,60);
  assert.equal(entry.recent[0].detail,'10');
  assert.equal(entry.steps,70,'счётчик помнит и вытесненные шаги');
  entry.start=0;entry.last=30000;
  assert.equal(ctx.liveTurn(room,'codex',61000).elapsed,'1 мин 1 с');
  assert.equal(ctx.liveTurn(room,'codex',61000).warn,true);
  assert.equal(ctx.lastStep(room,'codex'),entry.recent.at(-1).text);
  // Модель рассуждает молча по несколько минут: тревогу поднимать рано, а последний шаг остаётся на виду.
  ctx.turnSignal('r','codex','Размышление');
  entry.last=30000;
  const thinking=ctx.liveTurn(room,'codex',200000);
  assert.deepEqual([thinking.label,thinking.warn,thinking.warning],['Обдумывает задачу',false,'']);
  assert.equal(ctx.liveTurn(room,'codex',331000).warn,true);
  assert.equal(ctx.lastStep(room,'codex'),entry.recent.at(-1).text);
  assert.ok(ctx.lastStep(room,'codex'));
  ctx.turnSignal('r','codex');
  assert.equal(ctx.liveTurn(room,'codex').label,'Пишет ответ');
  assert.equal(ctx.liveTurn(room,'codex').warn,false);
  assert.equal(ctx.liveTurn(room,'claude').label,'В очереди');
});
test('Карточка меняется в начале печати, после паузы и при возврате от команды',()=>{
  const ctx=fixture(),entry=ctx.turnEntry('r','codex',true);
  assert.equal(ctx.turnSignal('r','codex'),true);
  assert.equal(ctx.turnSignal('r','codex'),false);
  entry.last=Date.now()-31000;
  assert.equal(ctx.turnSignal('r','codex'),true);
  assert.equal(ctx.turnSignal('r','codex'),false);
  ctx.turnSignal('r','codex','Read: app.js');
  assert.equal(ctx.turnSignal('r','codex'),true);
});
test('У карточек один таймер, который засыпает вместе с окном и после завершения',()=>{
  const ctx=fixture(),timers=new Map();
  let next=0,painted=0,working=true;
  ctx.connected=true;
  ctx.setTimeout=(fn,ms)=>{assert.equal(ms,1000);timers.set(++next,fn);return next;};
  ctx.clearTimeout=id=>timers.delete(id);
  ctx.refreshLiveTurns=()=>{painted++;if(working)ctx.scheduleTurnClock();};
  const tick=()=>timers.values().next().value();
  assert.equal(timers.size,0);
  for(let i=0;i<100;i++)ctx.scheduleTurnClock();
  assert.equal(next,1,'обновление текста не переносит тик');
  tick();
  assert.equal(painted,1);
  assert.equal(timers.size,1);
  ctx.document.hidden=true;
  ctx.document.visibilitychange();
  ctx.scheduleTurnClock();
  assert.equal(timers.size,0);
  ctx.document.hidden=false;
  ctx.document.visibilitychange();
  assert.equal(painted,2);
  assert.equal(timers.size,1);
  working=false;
  tick();
  assert.equal(timers.size,0);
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

test('В шаге видна сама команда, а не обёртка PowerShell',()=>{
  const {describeActivity}=fixture();
  const wrapped=String.raw`$ "C:\\WINDOWS\\System32\\WindowsPowerShell\\v1.0\\powershell.exe" -Command 'ping -n 12 127.0.0.1'`;
  assert.equal(describeActivity(wrapped).detail,'ping -n 12 127.0.0.1');
  const done=describeActivity(wrapped+' → 0');
  assert.deepEqual([done.detail,done.exitCode],['ping -n 12 127.0.0.1',0]);
});

test('Многострочная команда Codex сохраняет код завершения и все строки',()=>{
  const ctx=fixture(),entry={};
  const command='$ pwsh -Command "cd src\ncargo test\ncargo clippy"';
  ctx.rememberAction(entry,command,true);
  assert.equal(entry.action.label,'Запускает тесты');
  ctx.rememberAction(entry,command+' → 101',false);
  assert.equal(entry.recent.length,1);
  assert.equal(entry.action.failed,true);
  assert.equal(entry.action.detail,'cargo test\ncargo clippy');
});
test('Краткая сводка использует имена файлов, заметки Bash, цель команды и код выхода',()=>{
  const {activityPreview:p,describeActivity:d}=fixture();
  assert.equal(p('Read: D:/work/crates/mecode-core/src/agents/claude_api.rs').text,'Чтение claude_api.rs');
  assert.equal(p('Edit: C:\\work\\tool_loop.rs').text,'Правка tool_loop.rs');
  assert.equal(p('файлы: update app.js, add b').text,'Изменения app.js, b');
  assert.equal(p('Bash: cd /d/work && cargo check\nПроверить сборку проекта').text,'Проверить сборку проекта');
  assert.equal(p('Bash: cd /d/work && grep -n "let mut cmd" tool_loop.rs | head\nПроверить импорты в tool_loop.rs').text,'Проверить импорты в tool_loop.rs');
  assert.equal(p('$ cargo test').text,'Запуск тестов');
  assert.equal(p('$ cargo test → 0').text,'Запуск тестов','код виден только у сбоя');
  assert.equal(p('$ cargo test → 101').text,'Запуск тестов · код 101');
  assert.equal(p('$ echo hello').text,'Команда echo hello');
  assert.equal(p('Bash: cd "D:/work dir" && npx tool --fix src').text,'Команда npx tool --fix src');
  assert.equal(p('$ cmd --token private-demo').text,'Действие с закрытыми данными');
  assert.ok(!p('$ cmd --token private-demo').text.includes('private-demo'));
  assert.equal(p('Произвольный вывод').text,'Действие агента');
  assert.ok(!p('Произвольный вывод').text.includes('Произвольный'));
  assert.equal(d('$ cargo test → 101').kind,'command');
});
test('Подготовка перед командой не мешает понять, что агент делает',()=>{
  const {activityPreview:p}=fixture(), name=(text,want)=>assert.equal(p(text).text,want,text);
  name("$ Set-Location -LiteralPath 'C:\\Base Me\\Mecode'; Get-Content -LiteralPath 'desktop\\ui\\app.js' -TotalCount 40 → 0",'Чтение app.js');
  name("PowerShell: $ErrorActionPreference='Stop' Set-Location \"C:\\Мои проекты\\сайт\" Get-ChildItem -Recurse",'Структура проекта');
  name("$ $ErrorActionPreference = 'Stop'; [Console]::OutputEncoding=[Text.Encoding]::UTF8; rg -n 'fn main' src → 0",'Поиск «fn main»');
  name('Bash: cd "/d/my work" && RUST_LOG=debug cargo test -q','Запуск тестов');
  name("$ & 'C:\\Program Files\\nodejs\\node.exe' app.js → 0",'Команда \'C:\\Program Files\\nodejs\\node.exe\' app.js');
  name('$ python tools/build.py --fast → 0','Запуск build.py');
  name("$ sed -n '10,40p' src/hub.rs → 0",'Чтение hub.rs');
  name('$ git commit -m "x" → 0','Сохранение в Git');
  name('$ npm install left-pad → 1','Установка пакетов · код 1');
  name('$ cd src → 0','Команда cd src');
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
  assert.equal(ctx.activityPreview(old).text,'Запуск программы');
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
test('Строка между репликами называет сделанное: файлы, команды, строки и картинки',()=>{
  const sum=(...texts)=>JSON.parse(JSON.stringify(fixture().stepsSummary(texts)));
  assert.equal(sum('Размышление').text,'Размышление');
  assert.equal(sum('Размышление','$ cargo test → 0').text,'Выполнена 1 команда','размышления рядом с делом не считаем');
  assert.equal(sum('По проводам: чат «Камера»').text,'С доски: чат «Камера»','полученное с доски видно и в свёрнутой строке');
  assert.equal(sum('По проводам: чат «Камера»','$ ls → 0').text,'С доски: чат «Камера» · Выполнена 1 команда');
  assert.equal(sum(...Array(9).fill('Bash: rg total'),'Skill: dataviz').text,'Выполнено 9 команд, навык dataviz');
  const work=sum('Read: D:/w/tokens.rs','Edit: D:/w/tokens.rs\n+4 −3','Edit: D:\\w\\tokens.rs\n+1 −0','Write: D:/w/new.rs\n+12','Write: D:/w/other.rs\n+3','Read: D:/w/hover.png','Grep: total');
  assert.equal(work.text,'Изменён tokens.rs, создано 2 файла, прочитан hover.png, 1 поиск','один файл в разных видах пути — один файл');
  assert.deepEqual([work.added,work.removed,work.pictures],[20,3,['D:/w/hover.png']]);
  assert.equal(sum('Read: a.rs','Write: a.rs\n+5').text,'Изменён a.rs','открытый раньше файл не новый');
  assert.equal(sum('файлы: add src/a.rs, update b.rs, update c.rs\n+7 −2').text,'Изменено 2 файла, создан a.rs');
  assert.equal(sum('файлы: add a.rs','файлы: delete a.rs').text,'Удалён a.rs');
  // Claude пишет о сбое отдельной строкой, Codex — кодом выхода. Поиск без совпадений ошибкой не считается.
  const mixed=sum('Bash: cargo test','Не удалось: Bash: cargo test','Edit: a.rs\n+1','$ cargo build → 101','$ rg missing → 1','↳ Read: b.rs','↳ Не удалось: Read: b.rs');
  assert.equal(mixed.text,'Выполнено 3 команды, изменён a.rs, прочитан b.rs, 3 ошибки');
  assert.equal(sum(...Array(8).fill('Bash: ls'),'Edit: a.rs','Edit: b.rs','Не удалось: Edit: b.rs').text,'Выполнено 8 команд, изменено 2 файла, 1 ошибка');
  const hidden=sum('$ git diff --token private-demo');
  assert.ok(hidden.text && !JSON.stringify(hidden).includes('private-demo'));
});
test('Карточка изменений: запись ядра разбирается целиком или не разбирается вовсе',()=>{
  const {parseChanges,changesOrder,changesBar}=fixture(), tree='a'.repeat(40);
  const text=`Изменения: +130 −22\n@ ${tree} ${tree} 2 C:/My work/app\nM 120 0 src/my file.rs\nD 0 22 old.rs\n@ ${tree} ${tree} 1 C:/My work/site\nA - - logo.png`;
  const data=JSON.parse(JSON.stringify(parseChanges(text)));
  assert.deepEqual([data.added,data.removed,data.total,data.parts],[130,22,3,['C:/My work/app','C:/My work/site']]);
  assert.deepEqual(data.files.map(file=>[file.kind,file.added,file.path,file.part]),[['M',120,'src/my file.rs',0],['D',0,'old.rs',0],['A',null,'logo.png',1]]);
  assert.deepEqual([...changesOrder(data.files)].map(file=>file.path),['src/my file.rs','old.rs','logo.png']);
  for(const bad of ['Изменения','Изменения: +1 −0',`Изменения: +1 −0\nM 1 0 a`,`Изменения: +1 −0\n@ ${tree} ${tree} 1 C:/a\nчто-то ещё`]) assert.equal(parseChanges(bad),null,bad);
  const wide=changesBar({added:900,removed:100},1000),small=changesBar({added:1,removed:0},1000);
  assert.ok(wide[0]>wide[1]&&wide[1]>=2&&wide[0]+wide[1]<=36);
  assert.ok(small[0]>=2&&small[1]===0,'маленькую правку тоже видно');
});
test('Карточка хода называет действие и показывает, над чем оно выполняется',()=>{
  const ctx=fixture(),room={id:'r',busy:['codex']},entry=ctx.turnEntry('r','codex',true);
  ctx.rememberAction(entry,'Bash: cd /d/work && grep -n "let mut cmd" tool_loop.rs | head\nПроверить импорты в tool_loop.rs',true);
  let state=ctx.liveTurn(room,'codex');
  assert.equal(state.label,'Проверить импорты в tool_loop.rs');
  assert.equal(state.context,'','агент сам сказал, что делает: команда остаётся под «Все шаги»');
  assert.equal(entry.recent[0].detail,'grep -n "let mut cmd" tool_loop.rs | head');
  ctx.rememberAction(entry,'$ mytool --fix',true);
  assert.equal(ctx.liveTurn(room,'codex').context,'mytool --fix','незнакомую команду показываем');
  ctx.rememberAction(entry,'Read: D:/work/src/agents/claude_api.rs',true);
  state=ctx.liveTurn(room,'codex');
  assert.equal(state.context,'claude_api.rs');
  ctx.rememberAction(entry,'$ cargo test → 101',true);
  state=ctx.liveTurn(room,'codex');
  assert.equal(state.failed,true);
  assert.equal(state.detail,'cargo test');
  assert.equal(state.context,'cargo test');
  ctx.rememberAction(entry,'$ cargo build → 0',true);
  assert.equal(ctx.liveTurn(room,'codex').label,'Сборка проекта');
});
test('Сбой отмечает уже записанное действие и не становится новым',()=>{
  const ctx=fixture(),entry=ctx.turnEntry('r','claude',true),room={id:'r',busy:['claude']};
  ctx.rememberAction(entry,'Bash: cargo test\nПрогнать тесты',false);
  ctx.rememberAction(entry,'Read: D:/w/a.rs',false);
  ctx.rememberAction(entry,'Не удалось: Bash: cargo test',false);
  assert.equal(JSON.stringify(entry.recent.map(step=>[step.text,Boolean(step.failed)])),JSON.stringify([['Прогнать тесты',true],['Чтение a.rs',false]]));
  assert.equal(ctx.liveTurn(room,'claude').label,'Читает файл');
});
test('Слово token в имени файла или команде не прячет действие, а значение прячет',()=>{
  const {describeActivity:d,activityPreview:p}=fixture();
  assert.equal(p('Read: D:/work/src/tokens.rs\nстроки 100–160').text,'Чтение tokens.rs · строки 100–160');
  assert.equal(p('Edit: D:/work/auth/token.js\n+12 −3').text,'Правка token.js · +12 −3');
  assert.equal(p('Grep: password_hash\nsrc/auth').text,'Поиск «password_hash»');
  assert.equal(d('Bash: rg "secret storage" docs').kind,'command');
  for(const s of ['Bash: curl -H "Authorization: Bearer abcdef123"','$ setx API_KEY=qwerty12','Grep: ghp_abcdefghijklmnop']) assert.equal(d(s).kind,'hidden',s);
});
test('Незнакомые прежде инструменты названы по-русски',()=>{
  const {describeActivity:d,activityPreview:p}=fixture();
  assert.equal(p('Agent: Проверить тесты').text,'Помощник: Проверить тесты');
  assert.equal(d('Agent: Проверить тесты').label,'Поручает помощнику');
  assert.deepEqual([d('Workflow: Проверить правки').label,d('Workflow: Проверить правки').detail,d('Workflow: задача').detail],['Раздаёт работу помощникам','Проверить правки','']);
  assert.equal(p('Skill: pdf').text,'Навык pdf');
  assert.equal(p('mcp__claude_ai_Docs__search_files {"q":1}').text,'Инструмент search files · claude ai Docs');
  assert.equal(p('WebSearch: погода').text,'Поиск в интернете «погода»');
  const helper=d('↳ Read: D:/w/a.rs');
  assert.equal(helper.helper,true);
  assert.equal(helper.label,'Читает файл');
  assert.equal(d('Пишет файл',true).label,'Пишет файл');
});
test('Список шагов складывает соседние чтения и правки одного файла и считает время',()=>{
  const ctx=fixture(),entry={};
  let now=0;
  const step=(text,starting,ms)=>{ctx.rememberAction(entry,text,starting,now);now+=ms;};
  step('Read: D:/w/a.js',false,400);step('Read: D:/w/b.js',false,600);step('Read: D:/w/a.js',false,1000);
  step('Edit: D:/w/a.js\n+12 −3',false,500);step('Edit: D:/w/a.js\n+4',false,1500);
  step('Bash: cargo test\nЗапустить тесты',false,14000);step('Ждёт ответа модели',true,0);
  const rows=ctx.groupSteps(entry.recent);
  assert.deepEqual(Array.from(rows,row=>row.text+' '+row.took),[
    'Чтение a.js, b.js 2000','Правка a.js · +16 −3 2000','Запустить тесты 14000']);
  assert.equal(entry.steps,6);
  assert.equal(entry.action.label,'Ждёт ответа модели');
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
