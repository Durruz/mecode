"use strict";
require('./window-context.js');
const {test}=require("node:test");
const assert=require("node:assert/strict");
const fs=require("node:fs"),path=require("node:path"),vm=require("node:vm");
const ctx=vm.createContext({URL});
vm.runInContext(fs.readFileSync(path.join(__dirname,"../ui/browser.js"),"utf8"),ctx);
test("Браузер принимает локальный адрес без схемы и внешние HTTPS",()=>{
  assert.equal(ctx.browserAddress("localhost:5173/p").href,"http://localhost:5173/p");
  assert.equal(ctx.browserAddress("127.0.0.1:8080").href,"http://127.0.0.1:8080/");
  assert.equal(ctx.browserLocal(ctx.browserAddress("https://example.com")),false);
  assert.equal(ctx.browserLocal(ctx.browserAddress("https://localhost.example.com")),false);
});
test("Браузер отклоняет неразрешённые схемы, учётные данные и внутренние адреса",()=>{
  for(const item of ["file:///a","javascript:void(0)","data:text/plain,x","https://tauri.localhost",
    "http://example.org","https://user:pass@example.org","http://localhost@evil.test","https://ipc.localhost",
    "http://localhost\\@not.example","http://localhost:70000","", "a".repeat(2050)]) {
    assert.throws(()=>ctx.browserAddress(item),undefined,item);
  }
});
test("Назад, вперёд и переход на новую страницу после возврата",()=>{
  const h=ctx.browserHistory();
  h.add("a");h.add("a");assert.equal(h.back,false);
  h.add("b");h.add("c");assert.equal(h.move(-1),"b");assert.equal(h.forward,true);
  assert.equal(h.move(1),"c");h.move(-1);h.add("d");
  assert.equal(h.forward,false);
  assert.equal(h.move(-1),"b");
  for(let i=0;i<80;i++) h.add(String(i));
  for(let i=0;i<80;i++) h.move(-1);
  assert.equal(h.current,"20");
});
test("Черновик содержит стили и ширину, исключает параметры и якорь страницы",()=>{
  const url=ctx.browserAddress("localhost:3000/home?session=hidden#private");
  const text=ctx.browserDraft(url,"#card > button:nth-of-type(2)",{color:"#2364ff","font-size":"18px"},"390");
  for(const word of ["http://localhost:3000/home","390 px","font-size: 18px","color: #2364ff","button:nth-of-type(2)"])
    assert.ok(text.includes(word));
  assert.doesNotMatch(text,/hidden|session|private/);
  assert.throws(()=>ctx.browserDraft(url,"#card\nsome text",{}));
  assert.throws(()=>ctx.browserDraft(ctx.browserAddress("https://example.org"),"body",{}));
});
test("Редактор конвертирует цвета и ограничивает синтаксис селектора",()=>{
  assert.equal(ctx.browserHex("rgb(255, 13, 30)"),"#ff0d1e");
  assert.equal(ctx.browserSelector("html > body > main > span:nth-of-type(1)"),true);
  assert.equal(ctx.browserSelector("#element[data-x]"),false);
  assert.equal(ctx.browserSelector("#element { }"),false);
});
