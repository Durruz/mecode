require('./window-context.js');
const {test} = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const path = require("node:path");
test("Today uses a supported seven-day request and excludes previous days", async()=>{
  const context={providerInfo:new Map(),names:{codex:"Codex"},request:async(url,method,edges)=>{
    assert.equal(url,"/api/tokens/daily");
    assert.equal(method,"POST");
    assert.equal(edges.length,8);
    return Array.from({length:7},(_,i)=>({providers:{codex:{models:{},usage:{
      input_tokens:i+1,output_tokens:2,cache_read_tokens:0,turns:1,estimated_turns:0
    }}}}));
  }};
  vm.runInNewContext(fs.readFileSync(path.join(__dirname,"../ui/usage.js"),"utf8"),context);
  const stats=await context.loadTokenSummary(1);
  assert.equal(stats.total,9);
  assert.equal(stats.days.size,1);
  assert.equal(stats.input,7);
  assert.equal(stats.cached,0);
});
function load(value) {
  const context = {localStorage:{getItem:()=>value},document:{addEventListener(){}}};
  vm.runInNewContext(fs.readFileSync(path.join(__dirname,"../ui/orbit-widgets.js"),"utf8"),context);
  return context;
}
test("Orbit restores only known widgets once and tolerates missing or broken preferences",()=>{
  for (const data of ["null","{","[]"]) {
    assert.deepEqual([...load(data).readOrbitWidgets().order],["agents","servers","usage"]);
  }
  const prefs=load('{"order":["usage","bad","usage"],"hidden":["agents","bad"],"rates":[-2,0]}').readOrbitWidgets();
  assert.deepEqual([...prefs.order],["usage","agents","servers"]);
  assert.deepEqual([...prefs.hidden],["agents"]);
  assert.deepEqual([...prefs.rates],[null,0,null]);
});
test("Missing prices are distinct from a free model, cost uses separate input and output rates",()=>{
  const {orbitSpend}=load(null);
  const summary={input:500000,output:100000};
  assert.match(orbitSpend(summary,[null,0]),/не задан/);
  assert.match(orbitSpend(summary,[0,0]),/0,00/);
  assert.match(orbitSpend(summary,[2,5]),/1,50/);
});

test("Orbit cache pricing migrates previous rates and charges cache read only once",()=>{
  const {orbitSpend}=load(null);
  const old=load('{"rates":[2,5]}').readOrbitWidgets();
  assert.deepEqual([...old.rates],[2,5,null]);
  const prefs=load('{"rates":[2,5,0.2]}').readOrbitWidgets();
  assert.deepEqual([...prefs.rates],[2,5,0.2]);
  const summary={input:1000000,output:100000,cached:800000};
  assert.match(orbitSpend(summary,prefs.rates),/1,06/);
  assert.match(orbitSpend(summary,old.rates),/2,50/);
  assert.match(orbitSpend(summary,[2,5,0]),/0,90/);
  assert.match(orbitSpend({input:100,output:0,cached:200},[2,5,0]),/0,00/);
});