require('./window-context.js');
const {test} = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const path = require("node:path");
test("Today requests only the current local day", async()=>{
  const context={providerInfo:new Map(),names:{codex:"Codex"},request:async(url,method,query)=>{
    assert.equal(url,"/api/tokens/summary");
    assert.equal(method,"POST");
    assert.equal(query.chart,false);
    assert.equal(query.edges.length,2);
    assert.equal(new Date(query.edges[0]).getHours(),0);
    return {periods:{1:{total:9,input:7,cached:0}}};
  }};
  vm.runInNewContext(fs.readFileSync(path.join(__dirname,"../ui/usage.js"),"utf8"),context);
  const stats=await context.loadTokenSummary(1);
  assert.equal(stats.total,9);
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
test("Orbit formats the reported cost and distinguishes free usage from a missing rate",()=>{
  const {orbitSpend}=load(null);
  assert.match(orbitSpend(undefined),/не задан/);
  assert.match(orbitSpend(0),/0,00/);
  assert.match(orbitSpend(1.5),/1,50/);
});

test("Requests share a summary only when the rates match, including legacy rates",async()=>{
  const old=load('{"rates":[2,5]}').readOrbitWidgets();
  assert.deepEqual([...old.rates],[2,5,null]);
  const prefs=load('{"rates":[2,5,0.2]}').readOrbitWidgets();
  assert.deepEqual([...prefs.rates],[2,5,0.2]);
  const queries=[];
  const context={providerInfo:new Map(),names:{},request:async(url,method,query)=>{
    queries.push([...query.rates]);
    return {periods:{1:{cost:query.rates[2]===null ? 2.5 : 1.06}}};
  }};
  vm.runInNewContext(fs.readFileSync(path.join(__dirname,"../ui/usage.js"),"utf8"),context);
  const reports=await Promise.all([old.rates,prefs.rates,[...prefs.rates]].map(rates=>context.loadTokenSummary(1,rates)));
  assert.deepEqual(queries,[[2,5,null],[2,5,0.2]]);
  assert.deepEqual(reports.map(r=>r.cost),[2.5,1.06,1.06]);
});
