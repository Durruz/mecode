require('./window-context.js');
const {test}=require('node:test'),assert=require('node:assert/strict'),vm=require('node:vm');
const page=vm.runInNewContext(require('node:fs').readFileSync(require('node:path').join(__dirname,'../ui/recovery.js'),'utf8')+';historyPage');
const messages=Array.from({length:10000},(_,i)=>({seq:i+1,kind:i===9123?'clear':'chat'}));
test('10 000 сообщений: переход к началу, последним и найденному сообщению',()=>{
  assert.equal(page(messages,null,true).rows[0].seq,9881);
  assert.equal(page(messages,1,true).rows.length,120);
  assert.equal(page(messages,4200,true).rows[60].seq,4200);
});
test('Обход в обе стороны без пропусков и зацикливания',()=>{
 for(const direction of ['next','previous']){let id=direction==='next'?1:null;const ids=new Set();let n=0;
 do{const result=page(messages,id,true);result.rows.forEach(m=>ids.add(m.seq));id=result[direction];assert(++n<90);}while(id!=null);assert.equal(ids.size,10000);}
});
test('Граница очистки не раскрывает старые записи',()=>{assert.equal(page(messages,9125,false).rows[0].seq,9124);assert.equal(page([],null,false).rows.length,0);});

function historyContext() {
  const context = vm.createContext({
    activeId:'r', history:new Map(), rooms:new Map([['r',{}]]), historySync:null,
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
  assert.equal(ctx.requests[1].path,'/history?before_clear=false&focus=900');
  ctx.requests[1].resolve(snapshot(900));assert.equal(await current,true);
  ctx.requests[0].resolve(snapshot(32));assert.equal(await old,false);
  assert.deepEqual([...ctx.history.get('r').keys()],[900]);
});
test('Новые сообщения при загрузке учитываются один раз вместе с ответом на план',async()=>{
  const ctx=historyContext(), pending=ctx.loadHistory('r');
  ctx.incoming({seq:1});
  ctx.incoming({seq:2,kind:'chat',author:'user',text:'план',plan:true});
  for(let i=0;i<2;i++)ctx.incoming({seq:3,kind:'chat',author:'codex',text:'ответ'});
  ctx.requests[0].resolve(snapshot(1));await pending;
  assert.deepEqual([...ctx.history.get('r').keys()],[1,2,3]);
  assert.equal(ctx.metadata().timeline.length,2);assert.equal(ctx.metadata().plan.seq,3);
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
