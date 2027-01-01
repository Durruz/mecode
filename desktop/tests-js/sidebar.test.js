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
  for(const id of ["nav-projects","archive-toggle","nav-shtab","history-projects","history-detailed"])
    assert.match(html,new RegExp(`id="${id}"[^>]*aria-label="[^"]+"`),id);
});
test("Штаб replaces the Dot and Duet tiles and has an accessible waiting counter",()=>{
  const html=ui("index.html");
  assert.doesNotMatch(html,/(?:id="nav-duet"|id="nav-dot"|id="open-cloud"|id="cloud-dialog")/);
  const tile=html.match(/<button[^>]*id="nav-shtab"[\s\S]*?\/button>/);
  assert.ok(tile);
  assert.match(tile[0],/aria-pressed="false"/);
  assert.match(tile[0],/aria-label="Штаб"/);
  assert.match(tile[0],/>Штаб</);
  assert.match(tile[0],/id="nav-shtab-count"/);
  assert.doesNotMatch(tile[0],/aria-hidden="true"[^>]*nav-shtab-count/);
});

// Список чатов без окна: только разбор по семьям и состояния.
function chats(extra={}) {
  const context=vm.createContext({localStorage:{getItem:()=>null},document:{addEventListener(){}},rooms:new Map(),pinnedRooms:new Set(),notices:[],
    tr:(parts,...values)=>typeof parts==="string"?parts:String.raw({raw:parts},...values),modeState:room=>room.mode||null,roomIsUnread:room=>Boolean(room.unread),...extra});
  vm.runInContext(ui("sidebar.js"),context);
  return context;
}
const chat=(id,more={})=>({id,title:id,busy:[],queued:[],...more});
test("Чат, созданный из другого, лежит под ним, а место семьи решает самый свежий чат",()=>{
  const context=chats(), show=list=>{
    for (const room of list) context.rooms.set(room.id,room);
    const {roots,kids}=context.roomFamilies(list), draw=room=>[room.id,...(kids.get(room.id)||[]).map(draw)];
    return JSON.stringify(roots.map(({room,lead})=>[draw(room),lead.id]));
  };
  assert.equal(show([chat("c",{parent_id:"a"}),chat("b"),chat("a"),chat("d",{parent_id:"c"})]),JSON.stringify([[["a",["c",["d"]]],"c"],[["b"],"b"]]));
  context.pinnedRooms.add("p2");
  assert.equal(show([chat("p1"),chat("p2",{parent_id:"p1"})]),JSON.stringify([[["p1"],"p1"],[["p2"],"p2"]]),"закреплённый чат стоит сам");
  context.rooms.set("old",chat("old",{parent_id:"top"}));
  assert.equal(show([chat("top"),chat("new",{parent_id:"old"})]),JSON.stringify([[["top",["new"]],"top"]]),"архивный чат посередине семью не разрывает");
  assert.equal(show([chat("lost",{parent_id:"deleted"})]),JSON.stringify([[["lost"],"lost"]]));
  assert.equal(show([chat("x",{parent_id:"y"}),chat("y",{parent_id:"x"})]).length>0,true,"петля в данных не вешает окно");
});
test("У чата одно состояние, самое важное, а свёрнутый показывает и спрятанные под ним",()=>{
  const context=chats(), kind=room=>context.roomSignal(room)?.kind;
  assert.equal(kind(chat("a")),undefined);
  assert.equal(kind(chat("a",{unread:true})),"new");
  assert.equal(kind(chat("a",{unread:true,queued:["codex"]})),"queue");
  assert.equal(kind(chat("a",{unread:true,busy:["codex"]})),"busy");
  assert.equal(kind(chat("a",{mode:{title:"План готов",asks:true},busy:["codex"]})),"ask");
  context.notices.push({room:"q",kind:"input"},{room:"q",kind:"done"});
  assert.equal(kind(chat("q",{unread:true})),"ask","агент закончил вопросом");
  assert.equal(kind(chat("q")),undefined,"вопрос уже открывали");
  assert.equal(kind(chat("a",{workspace:"C:\\data\\worktrees\\abc123def456-18a3f2bc91d2\\src"})),"branch");
  assert.equal(kind(chat("a",{workspace:"C:\\work\\worktrees\\shop"})),undefined);
  const kids=new Map([["top",[chat("kid",{busy:["claude"]})]]]);
  assert.equal(context.familySignal(chat("top"),kids),null);
  vm.runInContext('foldedRooms.add("top")',context);
  assert.deepEqual({...context.familySignal(chat("top"),kids)},{kind:"busy",title:"kid · Агент работает"});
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
