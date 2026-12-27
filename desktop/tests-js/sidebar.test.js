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
