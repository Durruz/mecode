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
  let queued=[], paints=0;
  const live={children:[]};
  const frame=vm.createContext({
    requestAnimationFrame(fn){queued.push(fn);return queued.length;},
    cancelAnimationFrame(id){queued[id-1]=null;},
    nearBottom:()=>false, $:()=>live,streams:new Map(),activeId:"a",messageAgents:[],
    refreshLiveTurns(){paints++;}
  });
  vm.runInContext(app.slice(app.indexOf("let streamFrame"),app.indexOf("let showArchive")),frame);
  for(let i=0;i<1000;i++)frame.scheduleStreams();
  assert.equal(queued.length,1);
  queued[0]();
  assert.equal(paints,1);
  frame.scheduleStreams();
  frame.activeId="b";
  frame.renderStreams();
  assert.equal(queued[1],null);
  assert.equal(paints,2);
});
