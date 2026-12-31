"use strict";
const test=require("node:test"),assert=require("node:assert/strict"),fs=require("node:fs"),path=require("node:path"),vm=require("node:vm");

const source=fs.readFileSync(path.join(__dirname,"../ui/auto-model.js"),"utf8").replaceAll("\r\n","\n");
const c=vm.createContext({tr:text=>text,modelLabel:(agent,id)=>id?"M"+id:"По умолчанию",effortLabels:{high:"Высокое"}});
vm.runInContext(source,c);

test("Запись о подборе узнаётся целиком, похожий текст остаётся обычной строкой",()=>{
  const pick=c.parseAutoPick("Подобрано: Opus 5.6, высокое рассуждение\nСложная задача\nв задаче много пунктов\n= claude-opus-5-6 high hard");
  assert.deepEqual({...pick},{model:"claude-opus-5-6",effort:"high",load:"hard",title:"Сложная задача",why:"в задаче много пунктов"});
  assert.equal(c.autoChoiceName("claude",pick),"Mclaude-opus-5-6 · Высокое");
  const plain=c.parseAutoPick("Подобрано: модель по умолчанию, рассуждение по умолчанию\nОбычная задача\nкороткий вопрос\n= - - usual");
  assert.deepEqual([plain.model,plain.effort,c.autoChoiceName("codex",plain)],["","","По умолчанию"]);
  for(const text of ["Bash: echo 'Подобрано: x'\n= a b hard","Подобрано: x\n= a b hard","Подобрано: x\nа\nб\n= a b other",""])assert.equal(c.parseAutoPick(text),null,text);
});
