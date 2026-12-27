"use strict";
require('./window-context.js');
const {test}=require("node:test");
const assert=require("node:assert/strict");
const fs=require("node:fs"),path=require("node:path"),vm=require("node:vm");
const ctx=vm.createContext({TextEncoder});
vm.runInContext(fs.readFileSync(path.join(__dirname,"../ui/market.js"),"utf8"),ctx);
const plugin={id:"module",version:"1.10.0",name:"Редактор",description:"Текст",commands:[{title:"Сравнить"}]};
test("Каталог ищет по действиям и нескольким словам, учитывает категорию",()=>{
  assert.equal(ctx.marketMatches(plugin,"СРАВНИТЬ редактор","Команды"),true);
  assert.equal(ctx.marketMatches(plugin,"","Панели"),false);
  assert.equal(ctx.marketMatches(plugin,"","Установленные"),false);
});
test("Каталог не предлагает откат или подмену источника пакета",()=>{
  const entry={plugin:{version:"1.9.9"},enabled:true,catalog_id:"a"};
  assert.equal(ctx.packageStatus(entry,{id:"a"},plugin),"Обновить");
  assert.equal(ctx.packageStatus(entry,{id:"b"},plugin),"Другой каталог");
  entry.plugin.version="1.11.0";
  assert.equal(ctx.packageStatus(entry,{id:"a"},plugin),"Установлено");
});
test("Импорт навыка оставляет инструкции без заголовка YAML и поддерживает CRLF",()=>{
  const result=ctx.skillFile("\uFEFF---\r\nname: 'Обзор'\r\ndescription: foo\r\n---\r\nСравни","file");
  assert.equal(result.title,"Обзор");
  assert.equal(result.text,"Сравни");
  for(const s of ["---\nname: test\n---\n","---\nname: test","x".repeat(33000),"\0"])assert.throws(()=>ctx.skillFile(s,"test"));
});
test("Список доступов MCP учитывает отключение сервера и отдельное разрешение FreeHand",()=>{
  assert.match(ctx.serverAccess({cli_agents:true}),/Claude Code, Codex/);
  assert.match(ctx.serverAccess({}),/только ACP/);
  assert.match(ctx.serverAccess({freehand:true}),/ACP и FreeHand/);
  assert.doesNotMatch(ctx.serverAccess({freehand:true,disabled:true}),/FreeHand/);
});
