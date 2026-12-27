"use strict";
require('./window-context.js');
const {test}=require("node:test");
const assert=require("node:assert/strict");
const fs=require("node:fs"),path=require("node:path"),vm=require("node:vm");
const ctx=vm.createContext({document:{addEventListener(){}},splitAgentQuestion:()=>({})});
for(const f of ["team","inbox"]) vm.runInContext(fs.readFileSync(path.join(__dirname,"../ui",f+".js"),"utf8"),ctx);
test("Автопилот оставляет одного агента и копирует настройки для всех шагов",()=>{
  const cfg={permission:"read"};
  const steps=ctx.pilotSteps("\n first\nsecond \n","codex",cfg);
  assert.equal(steps.length,2);
  assert.equal(steps[0].target,"codex");
  assert.equal(steps[1].instruction,"second");
  cfg.permission="full";
  assert.equal(steps[1].settings.permission,"read");
  assert.throws(()=>ctx.pilotSteps("","codex",cfg));
  assert.throws(()=>ctx.pilotSteps("step\n".repeat(9),"codex",cfg));
});
test("Вопросы и ошибки не теряются среди завершённых ходов",()=>{
  assert.equal(ctx.turnKind({kind:"chat",text:"Продолжать?"}),"input");
  assert.equal(ctx.turnKind({kind:"error",text:"нет ответа"}),"error");
  assert.equal(ctx.turnKind({kind:"chat",text:"Готово"}),"done");
  const run={id:"a",room_id:"a",status:"running",team:{autopilot:true,awaiting:true},updated_at:123};
  assert.equal(ctx.workflowNotice(run),null);
  run.status="paused";
  const item=ctx.workflowNotice(run);
  assert.equal(item.source,"Автопилот");
  assert.equal(item.label,"Нужен ответ");
  assert.equal(item.kind,"input");
});
test("Уведомления упорядочены, ограничены и не дублируются",()=>{
  let items=[];
  for(let i=0;i<110;i++)items=ctx.addNotice(items,{id:"a"+i,at:i});
  assert.equal(items.length,100);
  assert.equal(items[0].at,109);
  items[0].read=true;
  assert.equal(ctx.addNotice(items,{id:"a109",at:109})[0].read,true);
});
