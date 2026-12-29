require('./window-context.js');
const {test}=require('node:test'),assert=require('node:assert/strict'),vm=require('node:vm');

function historyContext() {
  const context = vm.createContext({
    activeId:'r', history:new Map(), rooms:new Map([['r',{}]]), historySync:null,
    streams:new Map(), paneFor:()=>null, scheduleStreams(){}, turnSignal(){}, turnEntry(){},
    settingsPreferences:{showBeforeClear:false}, URLSearchParams,
    roomPath:(_,suffix)=>suffix, renderFeed(){},renderContext(){},nearBottom:()=>false,
    requests:[]
  });
  const read = name=>require('node:fs').readFileSync(require('node:path').join(__dirname,'../ui',name+'.js'),'utf8');
  const app = read('app');
  vm.runInContext(read('recovery')+'\n'+app.slice(app.indexOf('async function loadHistory('),app.indexOf('function selectRoom('))+`
    function request(path){return new Promise(resolve=>requests.push({path, resolve}));}
    function incoming(m){historyRequest.updates.push(m);}
    function metadata(){return historyPages.get('r');}`,context);
  return context;
}
const snapshot = seq=>({rows:[{seq}],latest:seq,next:null,previous:null,events:[],authors:[],timeline:[]});
test('Запоздалый ответ сервера не меняет выбранную страницу',async()=>{
  const ctx=historyContext();
  const old=ctx.loadHistory('r',false,32), current=ctx.loadHistory('r',false,900);
  assert.equal(ctx.requests[1].path,'/history?before_clear=false&compact=true&streamed=true&focus=900');
  ctx.requests[1].resolve(snapshot(900));assert.equal(await current,true);
  ctx.requests[0].resolve(snapshot(32));assert.equal(await old,false);
  assert.deepEqual([...ctx.history.get('r').keys()],[900]);
});
test('Новые сообщения при загрузке учитываются один раз, ответ на план остаётся в истории',async()=>{
  const ctx=historyContext(), pending=ctx.loadHistory('r');
  ctx.incoming({seq:1});
  ctx.incoming({seq:2,kind:'chat',author:'user',text:'план',plan:true});
  for(let i=0;i<2;i++)ctx.incoming({seq:3,kind:'chat',author:'codex',text:'ответ'});
  ctx.requests[0].resolve(snapshot(1));await pending;
  assert.deepEqual([...ctx.history.get('r').keys()],[1,2,3]);
  assert.equal(ctx.metadata().timeline.length,2);
  assert.equal(ctx.history.get('r').get(3).text,'ответ');
  assert.equal(ctx.metadata().plan,undefined);
});
test('События с текущей страницы используют сами сообщения, за пределами страницы сохраняют текст',async()=>{
  const ctx=historyContext(), pending=ctx.loadHistory('r');
  const row={seq:10,kind:'activity',text:'действие'}, old={seq:2,kind:'error',text:'ошибка'};
  ctx.requests[0].resolve({...snapshot(10),rows:[row],events:[10,old]});
  await pending;
  assert.equal(ctx.metadata().events[0],ctx.history.get('r').get(10));
  assert.equal(ctx.metadata().events[1],old);
});
test('Фоновый ответ возвращается из ядра при открытии, новая печать и завершение важнее снимка',async()=>{
  const ctx=connectedHistory();
  ctx.updatePreview('other','codex','фон');
  assert.equal(ctx.streams.size,0);
  const pending=ctx.loadHistory('r');
  ctx.receivePreview({...ctx.sent[0],type:'previews',texts:{codex:'старое',claude:'начало',acp:'продолжаю'}});
  ctx.updatePreview('r','codex','новая версия');
  ctx.updatePreview('r','claude');
  ctx.requests[0].resolve({...snapshot(1),previews:{codex:'старое',claude:'завершено',acp:'продолжаю'}});
  await pending;
  assert.deepEqual(Object.fromEntries(ctx.streams.get('r')),{codex:'новая версия',acp:'продолжаю'});
  ctx.releaseHistory('r');
  assert.equal(ctx.streams.size,0);
  assert.equal(ctx.history.size,0);
  assert.equal(ctx.metadata(),undefined);
});
function connectedHistory() {
  const ctx=historyContext();
  ctx.sent=[];
  ctx.WebSocket={OPEN:1};
  vm.runInContext('previewSocket={readyState:1,send(text){sent.push(JSON.parse(text))}}',ctx);
  return ctx;
}
test('Подписка на открытую ленту принимает только свои фрагменты и заменяет исправленный ответ',async()=>{
  const ctx=connectedHistory();
  const pending=ctx.loadHistory('r');
  ctx.watchPreviews('r');
  assert.equal(ctx.sent.length,1);
  const watch=ctx.sent[0];
  assert.equal(watch.type,'watch');
  ctx.receivePreview({...watch,type:'previews',texts:{codex:'Раз',claude:'Два'}});
  const part={...watch,type:'preview',agent:'codex',append:true,text:' 🚀'};
  ctx.receivePreview(part);
  ctx.requests[0].resolve({...snapshot(1),previews:{codex:'устарел',acp:'устарел'}});
  await pending;
  assert.deepEqual(Object.fromEntries(ctx.streams.get('r')),{codex:'Раз 🚀',claude:'Два'});
  ctx.receivePreview({...part,append:false,text:'Заменено'});
  assert.equal(ctx.streams.get('r').get('codex'),'Заменено');
  ctx.releaseHistory('r');
  assert.equal(ctx.sent.at(-1).type,'unwatch');
  ctx.watchPreviews('r');
  ctx.receivePreview({...ctx.sent.at(-1),type:'previews',texts:{codex:'Снова'}});
  ctx.receivePreview(part);
  assert.equal(ctx.streams.get('r').get('codex'),'Снова');
});
test('Без начала ответа панель запрашивает новый снимок и не показывает обрывок',()=>{
  const ctx=connectedHistory(), pane={pending:null,scheduleStreams(){}};
  ctx.paneFor=id=>id==='side'?pane:null;
  ctx.watchPreviews('side');
  const first=ctx.sent[0];
  ctx.receivePreview({...first,type:'preview',agent:'codex',append:true,text:'хвост'});
  assert.equal(ctx.streams.size,0);
  assert.notEqual(ctx.sent[1].generation,first.generation);
  ctx.receivePreview({...ctx.sent[1],type:'previews',texts:{codex:'всё'}});
  ctx.receivePreview({...ctx.sent[1],type:'preview',agent:'codex',append:true,text:' вместе'});
  assert.equal(ctx.streams.get('side').get('codex'),'всё вместе');
});
test('Снимок возобновляет статус печати, сохраняя время последнего события и новые действия',()=>{
  const ctx=connectedHistory();
  const entries={codex:{last:12},claude:{last:13,action:{shell:true}},acp:{last:14,reply:{seq:9}}};
  ctx.turnEntry=(id,author)=>id==='r'?entries[author]:undefined;
  ctx.watchPreviews('r');
  const packet={...ctx.sent[0],type:'previews',texts:{codex:'ответ',claude:'начало',acp:'готово'}};
  ctx.receivePreview({...packet,generation:0});
  assert.equal(entries.codex.writing,undefined);
  ctx.receivePreview(packet);
  assert.deepEqual(entries.codex,{last:12,writing:true});
  assert.equal(entries.claude.writing,undefined);
  assert.equal(entries.acp.writing,undefined);
});
test('Длинный поток сдвигает окно страницами, переход назад не пропускает строки',()=>{
  const ctx=historyContext(), rows=new Map(), info={}, all=[];
  let shifts=0;
  for(let n=1;n<=1000;n++){
    const m={seq:n*2,kind:'activity'};
    all.push(m);rows.set(m.seq,m);
    if(ctx.trimHistoryRows(info,rows)){
      shifts++;
      assert.equal(rows.size,120);
      const focus=all.findIndex(m=>m.seq===info.previous);
      assert.equal(all[focus+60].seq,rows.keys().next().value);
    }
    assert.ok(rows.size<=240);
  }
  assert.equal(shifts,7);
});
test('Ответ агента не вставляется в середину старой страницы',async()=>{
  const ctx=historyContext(), pending=ctx.loadHistory('r',false,1);
  ctx.incoming({seq:1001,kind:'activity',author:'codex',text:'готово'});
  ctx.requests[0].resolve({...snapshot(1),next:181,latest:1000});await pending;
  assert.deepEqual([...ctx.history.get('r').keys()],[1]);assert.equal(ctx.metadata().events[0].seq,1001);
});

test('Отчёт экспорта показывает относительный путь и очищается при следующей операции',()=>{
  const ctx=historyContext();
  ctx.node=(tag,cls,text)=>({tag,text,children:[],append(...items){this.children.push(...items);}});
  const report=ctx.node('details');
  report.replaceChildren=function(){this.children=[];};
  ctx.showProjectOmissions(report,{skipped:103,omissions:[['config/.env','Исключено']]});
  assert.equal(report.hidden,false);
  assert.equal(report.children[1].children[0].children[0].text,'config/.env');
  assert.match(report.children[2].text,/102/);
  report.open=true;
  ctx.showProjectOmissions(report,null);
  assert.equal(report.open,false);
  assert.equal(report.hidden,true);
  assert.equal(report.children.length,0);
});

test('Проверка копий различает ошибку, исправный архив и отсутствие снимков',()=>{
  const ctx=historyContext();
  ctx.node=(tag,cls,text)=>({tag,text,children:[],append(...items){this.children.push(...items);}});
  const report=ctx.node('details'),status={};
  report.replaceChildren=function(){this.children=[];};
  ctx.showBackupCheck(status,report,{checked:3,failed:1,issues:[{file:'r/chat.mchat',error:'SHA-256'}]});
  assert.match(status.textContent,/Исправных: 2/);
  assert.equal(report.children[1].children[0].children[0].text,'r/chat.mchat');
  assert.equal(report.open,true);
  ctx.showBackupCheck(status,report,{checked:2,failed:0,issues:[]});
  assert.equal(report.hidden,true);assert.equal(report.children.length,0);
  assert.match(status.textContent,/Ошибок: 0/);
  ctx.showBackupCheck(status,report,{checked:0,failed:0,issues:[]});
  assert.match(status.textContent,/пока нет/);
});
