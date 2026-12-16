"use strict";
const {test}=require("node:test");
const assert=require("node:assert/strict");
const vm=require("node:vm"),fs=require("node:fs"),path=require("node:path");
const ui=f=>fs.readFileSync(path.resolve(__dirname,"../ui",f+".js"),"utf8");
const ctx=vm.createContext({});
vm.runInContext(ui("connections"),ctx);

test("Восемь пресетов и ручное подключение используют базовые адреса без ключа",()=>{
  const presets=vm.runInContext("modelServices",ctx);
  assert.deepEqual(Array.from(presets,p=>p[0]),["Ollama","LM Studio","llama.cpp","vLLM","DeepSeek","Gemini","OpenRouter","OpenAI","Свой сервер"]);
  for(const [,raw,alias] of presets.slice(0,-1)){
    const url=new URL(raw);
    assert.ok(url.protocol==="https:" || url.hostname==="127.0.0.1");
    assert.equal(url.username+url.password+url.search+url.hash,"");
    assert.match(alias,/^[a-z][a-z0-9_]*$/);
    assert.ok(!raw.endsWith("/chat/completions"));
  }
});

test("Различает несколько подключений одного сервиса",()=>{
  const saved=[{alias:"llama"},{alias:"llama_2"},{alias:"llama_3",archived:true}];
  assert.equal(ctx.connectionAlias("llama",saved),"llama_3");
  assert.equal(ctx.connectionAlias("gemini",saved),"gemini");
});

test("Ручной выбор, порядок каталога и удаление дублей",()=>{
  assert.deepEqual(Array.from(ctx.connectionModels(" X 1 ",["Y","X 1","X 1"])),["X 1","Y"]);
  assert.throws(()=>ctx.connectionModels("  ",[]));
  const models=ctx.connectionModels("z",Array.from({length:2200},(_,i)=>"m"+i));
  assert.equal(models.length,2048);
  assert.equal(models[0],"z");
});

test("В чате доступны имена с пробелами и только текстовые разрешения",()=>{
  const provider={chat_api:true,visible_models:["ref","demo"],model_names:{ref:"Qwen Local"},capabilities:{permissions:["read"]}};
  const c=vm.createContext({providerInfo:new Map([["p",provider]])});
  const code=ui("composer");
  vm.runInContext(code.slice(code.indexOf("function modelEntries("),code.indexOf("function renderComposerControls(")),c);
  assert.equal(c.modelLabel("p","ref"),"Qwen Local");
  assert.equal(c.modelEntries("p")[0].efforts.length,0);
  assert.equal(c.permissionLabel("p","read"),"Только текст");
  const cfg=c.composerAgentSettings({agents:{p:{permission:"full",model:"demo",fast:true,effort:"high"}}},"p");
  assert.deepEqual([cfg.permission,cfg.model,cfg.fast,cfg.effort],["read","demo",false,""]);
});
