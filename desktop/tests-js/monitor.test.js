"use strict";
require('./window-context.js');
const {test} = require("node:test");
const assert = require("node:assert/strict");
const fs=require("node:fs"),path=require("node:path"),vm=require("node:vm");
const ui=name=>fs.readFileSync(path.join(__dirname,"../ui",name+".js"),"utf8");
test("В отчёт попадают только тарифы, ошибка одного профиля не мешает остальным",()=>{
  const reads=[];
  const localStorage={
    "mecode.rates.v1.codex":"[2,10,1,3]", "mecode.rates.v1.a":"[0,0,0,0]",
    "mecode.rates.v1.b":"{bad", "mecode.rates.v1.c":"[1,2,null,4]",
    "mecode.rates.v1.d":"[1,2]", "mecode.other":"[1,2,3,4]",
    getItem(key){reads.push(key);return this[key];}
  };
  const ctx=vm.createContext({document:{addEventListener(){}},localStorage});
  vm.runInContext(ui("monitor"),ctx);
  assert.deepEqual(JSON.parse(JSON.stringify(ctx.monitorRates())),{codex:[2,10,1,3],a:[0,0,0,0]});
  assert.equal(reads.includes("mecode.other"),false);
});
test("Без доступа к локальному хранилищу отчёт открывается без тарифов",()=>{
  const ctx=vm.createContext({document:{addEventListener(){}}});
  vm.runInContext(ui("monitor"),ctx);
  assert.deepEqual(Object.keys(ctx.monitorRates()),[]);
});
test("Тысяча фрагментов рисуется за один кадр, при смене чата обновление отменяется",()=>{
  const app=ui("app");
  let queued=[], paints=0, activity=0;
  const live={children:[]};
  const frame=vm.createContext({
    requestAnimationFrame(fn){queued.push(fn);return queued.length;},
    cancelAnimationFrame(id){queued[id-1]=null;},
    $:()=>live,streams:new Map(),activeId:"a",messageAgents:[],
    refreshLiveTurns(){activity++;}
  });
  vm.runInContext(app.slice(app.indexOf("let streamFrame"),app.indexOf("let showArchive")),frame);
  frame.paintChatStreams=()=>{paints++;};
  frame.scheduleStreams(true);
  assert.equal(paints,1);
  assert.equal(activity,1);
  for(let i=0;i<1000;i++)frame.scheduleStreams();
  assert.equal(queued.length,1);
  queued[0]();
  assert.equal(paints,2);
  assert.equal(activity,1,'карточки не обновляются вслед за каждым фрагментом');
  frame.scheduleStreams();
  frame.activeId="b";
  frame.renderStreams();
  assert.equal(queued[1],null);
  assert.equal(paints,3);
  assert.equal(activity,2);
});
test("Лента следует за высотой ответа и оставляет читателя на месте после прокрутки вверх",()=>{
  const app=ui("app"), events={}, observed=[], live={};
  let resize;
  const scroll={scrollHeight:300,clientHeight:100,scrollTop:200,
    addEventListener(name,fn){events[name]=fn;},querySelector:()=>live};
  const frame=vm.createContext({ResizeObserver:class{
    constructor(fn){resize=fn;}
    observe(target){observed.push(target);}
  }});
  vm.runInContext(app.slice(app.indexOf("function followEnd("),app.indexOf("const feedFollow")),frame);
  frame.followEnd(scroll);
  assert.deepEqual(observed,[scroll,live]);
  scroll.scrollHeight=500;
  resize();
  assert.equal(scroll.scrollTop,500);
  scroll.scrollTop=20;
  events.scroll();
  scroll.scrollHeight=600;
  resize();
  assert.equal(scroll.scrollTop,20);
});
test("Серия шагов измеряет ленту один раз, ответ и ручная прокрутка отменяют ожидание",()=>{
  const app=ui("app"), events={}, frames=new Map();
  let height=300, reads=0, next=0;
  const scroll={clientHeight:100,scrollTop:200,
    get scrollHeight(){reads++;return height;},
    addEventListener(name,fn){events[name]=fn;},querySelector(){return {};},
  };
  const frame=vm.createContext({
    ResizeObserver:class{observe(){}},
    requestAnimationFrame(fn){frames.set(++next,fn);return next;},
    cancelAnimationFrame(id){frames.delete(id);}
  });
  vm.runInContext(app.slice(app.indexOf("function followEnd("),app.indexOf("const feedFollow")),frame);
  const follow=frame.followEnd(scroll);
  const paint=()=>{
    assert.equal(frames.size,1);
    const fn=frames.get(next);
    frames.clear();
    fn();
  };
  for(let i=0;i<50;i++){
    height+=20;
    follow.afterAppend("activity");
  }
  assert.equal(reads,0);
  paint();
  assert.equal(reads,1);
  assert.equal(scroll.scrollTop,height);
  follow.afterAppend("activity");
  height+=100;
  follow.afterAppend("chat");
  assert.equal(frames.size,0);
  assert.equal(scroll.scrollTop,height);
  // Запоздалое событие от прокрутки к ответу не означает, что его читают сверху.
  height+=500;
  follow.afterAppend("activity");
  events.scroll({type:"scroll"});
  paint();
  assert.equal(scroll.scrollTop,height);
  follow.afterAppend("activity");
  scroll.scrollTop=20;
  events.scroll({type:"scroll"});
  paint();
  assert.equal(scroll.scrollTop,20);
});
