"use strict";
require('./window-context.js');
const {test}=require("node:test");
const assert=require("node:assert/strict");
const vm=require("node:vm"),fs=require("node:fs"),path=require("node:path");
const dir=path.resolve(__dirname,"../ui"),ui=name=>fs.readFileSync(path.join(dir,name),"utf8");

test("Only the open chat is highlighted",()=>{
  // Every row has aria-current="true" or "false", so a bare [aria-current] matches the whole list.
  for(const name of fs.readdirSync(dir).filter(f=>f.endsWith(".css")))
    assert.doesNotMatch(ui(name),/\.room-button\[aria-current\]/,name);
});
test("A project keeps its dot colour",()=>{
  const context=vm.createContext({localStorage:{getItem:()=>null},document:{addEventListener(){}},
    workspaceKey:s=>String(s).replaceAll("\\","/").toLowerCase()});
  vm.runInContext(ui("sidebar.js"),context);
  const hue=context.projectHue("D:\\Work\\mecode");
  assert.equal(hue,context.projectHue("d:/work/mecode"));
  assert.ok(new Set(["a","b","c","d","e","f"].map(x=>context.projectHue("D:/"+x))).size>=4);
  assert.ok(Number.isInteger(context.projectHue(undefined)));
});
test("Sidebar buttons keep a name when their captions are hidden",()=>{
  const html=ui("index.html");
  for(const id of ["nav-projects","archive-toggle","nav-duet","nav-dot","history-projects","history-compact"])
    assert.match(html,new RegExp(`id="${id}"[^>]*aria-label="[^"]+"`),id);
});

test("Повторные действия обновляют время, а смена порядка и состояния обновляет весь список",()=>{
  const app=ui("app.js"), start=Date.UTC(2026,1,1,12,0);
  const first={id:"a",stamp:start+100}, other={id:"b",stamp:start+200};
  let time={dateTime:new Date(start).toISOString()}, renders=0;
  const ctx=vm.createContext({
    first, activeId:first.id, roomSort:"activity", roomActivityAt:r=>r.stamp, modeState:r=>r.mode,
    $:()=>({querySelector:()=>time}), renderRooms(){renders++;}
  });
  vm.runInContext(app.slice(app.indexOf("let newestListedRoom"),app.indexOf("function renderRooms()"))+
    "\nnewestListedRoom=first;",ctx);
  ctx.refreshRoomActivity(first,"activity");
  assert.equal(Date.parse(time.dateTime),first.stamp);
  assert.equal(renders,0);
  ctx.refreshRoomActivity(other,"activity");
  ctx.activeId=other.id;
  ctx.refreshRoomActivity(other,"activity");
  assert.equal(renders,2,"новая активность поднимает чат наверх");
  ctx.activeId=first.id;
  first.mode={title:"На проверке"};
  ctx.refreshRoomActivity(first,"activity");
  first.mode=null;
  ctx.refreshRoomActivity(first,"chat");
  first.stamp=start+60000;
  ctx.refreshRoomActivity(first,"activity");
  first.stamp=start+50;
  ctx.refreshRoomActivity(first,"activity");
  time=null;
  ctx.refreshRoomActivity(first,"activity");
  assert.equal(renders,7,"режим, ответ, смена минуты, более старое время, свёрнутая группа");
  ctx.roomSort="created";
  ctx.refreshRoomActivity(first,"activity");
  assert.equal(renders,7);
  ctx.refreshRoomActivity(other,"activity");
  assert.equal(renders,8,"в фоне учитываем непрочитанное при любой сортировке");
});
