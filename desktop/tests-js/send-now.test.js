"use strict";
require('./window-context.js');
const {test}=require("node:test");
const assert=require("node:assert/strict");
const vm=require("node:vm"),fs=require("node:fs"),path=require("node:path");
const ui=name=>fs.readFileSync(path.resolve(__dirname,"../ui",name),"utf8").replace(/\r\n/g,"\n");
const app=ui("app.js"),html=ui("index.html");
const cut=(from,to)=>app.slice(app.indexOf(from),app.indexOf(to,app.indexOf(from)));

test("Кнопка видна, пока агент работает, и включена, когда есть что отправить",()=>{
  const env=vm.createContext({settingsPreferences:{followup:"queue",sendKey:"enter"},pairRunning:room=>Boolean(room.pair)});
  vm.runInContext(cut("function renderSendNow(","\nfunction contextSummary("),env);
  const look=(room,disabled=false)=>{const b={};env.renderSendNow(b,room,disabled);return b;};
  assert.equal(look(undefined).hidden,true);
  assert.equal(look({busy:[]}).hidden,true);
  assert.equal(look({busy:["claude"],workflow:true}).hidden,true);
  assert.deepEqual([look({busy:["claude"]}).hidden,look({busy:["claude"]},true).disabled],[false,true]);
  assert.equal(look({busy:["claude"],pair:{}}).hidden,true); // во время проверки сразу отправляет сам Enter
  assert.match(look({busy:["claude"]}).title,/Ctrl\+Enter/);
  env.settingsPreferences.followup="steer"; // Enter уже отправляет сразу
  assert.equal(look({busy:["claude"]}).hidden,true);
});
test("Сразу уходит только сообщение занятому агенту",async()=>{
  const sent=[];
  const rooms=new Map([["busy",{busy:["claude"]}],["free",{busy:[]}],["flow",{busy:["claude"],workflow:true}]]);
  const env=vm.createContext({rooms,pendingFiles:new Map(),plannedRooms:new Set(),sending:new Set(),drafts:new Map(),activeId:null,
    settingsPreferences:{followup:"queue"},showChatError(_,e){if(e)throw e;},renderControls(){},renderDraftFiles(){},paneFor:()=>null,composerForRoom:()=>null,holiday:null,
    roomPath:id=>id,window:{},pairRunning:room=>Boolean(room.pair),modeLauncher:()=>null,request:async(id,_,body)=>sent.push([id,body.steer===true])});
  vm.runInContext(cut("function sendsNow(","\nfunction showChatError(")+cut("async function sendChatMessage(","\n$(\"stop\")"),env);
  for(const id of rooms.keys())await env.sendChatMessage(id,"текст",true);
  await env.sendChatMessage("busy","текст",false);
  assert.deepEqual(sent,[["busy",true],["free",false],["flow",false],["busy",false]]);
  // Во время проверки обычное сообщение тоже дополняет текущий ход, а не заканчивает её.
  rooms.set("pair",{busy:["claude"],pair:{}});
  await env.sendChatMessage("pair","текст",false);
  assert.deepEqual(sent.at(-1),["pair",true]);
  assert.deepEqual([env.sendsNow(false),env.sendsNow(true)],[false,true]);
  env.settingsPreferences.followup="steer";
  assert.deepEqual([env.sendsNow(false),env.sendsNow(true)],[true,false]);
});
test("Кнопка есть в обоих чатах и не отправляет форму сама",()=>{
  for(const id of ["send-now","split-now"])assert.match(html,new RegExp(`<button[^>]*type="button"[^>]*id="${id}"|<button[^>]*id="${id}"[^>]*type="button"`));
});
