"use strict";
require('./window-context.js');
const {test} = require("node:test");
const assert = require("node:assert/strict");
const fs=require("node:fs"),path=require("node:path"),vm=require("node:vm");
const ui=name=>fs.readFileSync(path.join(__dirname,"../ui",name+".js"),"utf8");
const ctx=vm.createContext({document:{addEventListener(){}}});
vm.runInContext(ui("monitor"),ctx);
function day(n) {
  const agent = {label:"Same",usage:{turns:1,input_tokens:n,output_tokens:2,cache_read_tokens:3,cache_write_tokens:1,estimated_turns:1}};
  return {providers:{codex:agent,claude:agent}};
}
test("Периоды включают сегодня, одноимённые агенты считаются отдельно",()=>{
  const days=Array.from({length:30},(_,i)=>day(i+10));
  for (const n of [1,7,30]) {
    const rows=ctx.agentTotals(days,n);
    assert.equal(rows.length,2);
    assert.equal(rows[0].input,n*(79-n)/2);
    assert.equal(rows[0].turns,n);
    assert.equal(rows[1].estimates,n);
    assert.equal(rows[1].read,3*n);
  }
  assert.equal(ctx.agentTotals([{providers:{}}],1).length,0);
});
test("Кэш входит во вход и оплачивается один раз по своему тарифу",()=>{
  const [row]=ctx.agentTotals([day(10)],1);
  assert.equal(ctx.agentCharge(row,[2,10,1,3]),38/1e6);
  assert.equal(ctx.agentCharge(row,[2,10,2,2]),40/1e6);
});
test("Отсутствующий тариф отличается от нулевого",()=>{
  const [row]=ctx.agentTotals([day(20)],1);
  for(const rates of [null,undefined,[-1,1,1,1],[0,NaN,0,0],[0,0]]) assert.equal(ctx.agentCharge(row,rates),null);
  assert.equal(ctx.agentCharge(row,[0,0,0,0]),0);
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
