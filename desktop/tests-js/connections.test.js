"use strict";
require('./window-context.js');
const {test}=require("node:test");
const assert=require("node:assert/strict");
const vm=require("node:vm"),fs=require("node:fs"),path=require("node:path");
const ui=f=>fs.readFileSync(path.resolve(__dirname,"../ui",f+".js"),"utf8");
const ctx=vm.createContext({URL});
vm.runInContext(ui("connections"),ctx);

test("Девять пресетов и ручное подключение используют базовые адреса без ключа",()=>{
  const presets=vm.runInContext("modelServices",ctx);
  assert.deepEqual(Array.from(presets,p=>p[0]),["Ollama","LM Studio","llama.cpp","vLLM","DeepSeek","Gemini","OpenRouter","CCode","OpenAI","Свой сервер"]);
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

test("Удаление по ID отличает одноимённые подключения, требует подтверждения и обновляет список",async()=>{
  const buttons=[], calls=[];
  let accept=false;
  const element=()=>({append(){},classList:{add(){},toggle(){}},setAttribute(){}});
  const c=vm.createContext({
    node:element, settingsButton(label,click){const b={...element(),label,click};buttons.push(b);return b;},
    request:async()=>({acp_profiles:{entries:{
      first:{name:"Bot",alias:"bot",chat_api:{models:["demo"]}},
      second:{name:"Bot",alias:"bot",archived:true,claude_api:{model:"demo"}}
    }}}),
    openServiceWindow(){},bbCard(){},bbRow(){},prefsLink(){},
    confirmChatAction:async()=>accept,settingInvoke:async(cmd,{id})=>calls.push([cmd,id]),
    loadAcpProfiles:async()=>calls.push("profiles"),openSettingsSection:async name=>calls.push(name),
    showError:(_,error)=>{throw error;}
  });
  vm.runInContext(ui("connections"),c);
  await c.renderConnections({...element(),isConnected:true});
  const remove=buttons.filter(b=>b.label==="Удалить");
  assert.equal(remove.length,2);
  await remove[0].click();
  assert.deepEqual(calls,[]);
  accept=true;
  await remove[1].click();
  assert.deepEqual(calls,[["delete_connection","second"],"profiles","connections"]);
});

test("Определяет формат по домену или полному пути к API",()=>{
  const examples=[
    ["https://api.cerebras.ai","openai","https://api.cerebras.ai/v1"],
    ["https://api.cerebras.ai/v1/chat/completions/","openai","https://api.cerebras.ai/v1"],
    ["https://api.ccode.si","anthropic","https://api.ccode.si"],
    ["http://localhost:4000/anthropic/v1/messages","anthropic","http://localhost:4000/anthropic"],
    ["https://gateway.test/openai/v1/chat/completions","openai","https://gateway.test/openai/v1"],
    ["https://api.cerebras.ai.gateway.test/v1","","https://api.cerebras.ai.gateway.test/v1"],
    ["http://localhost:4000/v1","","http://localhost:4000/v1"],
  ];
  for(const [url,format,base] of examples){
    const actual=ctx.connectionEndpoint(url);
    assert.deepEqual([actual.format,actual.base],[format,base],url);
  }
  assert.equal(ctx.connectionEndpoint("http://localhost:4000/v1","anthropic").format,"anthropic");
  assert.equal(ctx.connectionEndpoint("https://api.cerebras.ai/v1","anthropic").format,"anthropic");
});

test("Ручной выбор, порядок каталога и удаление дублей",()=>{
  assert.deepEqual(Array.from(ctx.connectionModels(" X 1 ",["Y","X 1","X 1"])),["X 1","Y"]);
  assert.throws(()=>ctx.connectionModels("  ",[]));
  const models=ctx.connectionModels("z",Array.from({length:2200},(_,i)=>"m"+i));
  assert.equal(models.length,2048);
  assert.equal(models[0],"z");
});

test("В чате доступны имена с пробелами и текстовый режим по умолчанию",()=>{
  const provider={chat_api:true,visible_models:["ref","demo"],model_names:{ref:"Qwen Local"},capabilities:{permissions:["read","full"]}};
  const c=vm.createContext({providerInfo:new Map([["p",provider]]),rooms:new Map(),activeId:null,AUTO_MODEL:"auto",agents:["claude","codex"],autoModelName:"Подобрать самому"});
  const code=ui("composer");
  vm.runInContext(code.slice(code.indexOf("function modelEntries("),code.indexOf("function renderComposerControls(")),c);
  assert.equal(c.modelLabel("claude","auto"),"Подобрать самому");
  assert.equal(c.modelLabel("p","ref"),"Qwen Local");
  assert.equal(c.modelEntries("p")[0].efforts.length,3,"уровень рассуждения уходит в запрос в любом режиме");
  assert.equal(c.permissionLabel("p","read"),"Только текст");
  const cfg=c.composerAgentSettings({agents:{p:{permission:"full",model:"demo",fast:true,effort:"high"}}},"p");
  assert.deepEqual([cfg.permission,cfg.model,cfg.fast,cfg.effort],["read","demo",false,"high"]);
});

test("Кнопка CCode использует Anthropic Messages",()=>{
  const [,url]=vm.runInContext("modelServices.find(p=>p[2]==='ccode')",ctx);
  assert.equal(url,"https://api.ccode.si");
  assert.equal(ctx.connectionEndpoint(url).format,"anthropic");
  assert.equal(ctx.connectionEndpoint(url,"openai").format,"openai");
});
