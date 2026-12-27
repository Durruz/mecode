"use strict";
require('./window-context.js');
const {test}=require("node:test");
const assert=require("node:assert/strict");
const vm=require("node:vm"),fs=require("node:fs"),path=require("node:path");
const ui=f=>fs.readFileSync(path.resolve(__dirname,"../ui",f+".js"),"utf8");
const ctx=vm.createContext({});
vm.runInContext(ui("services-runtime"),ctx);
const sample={programs:{llama:["a/llama-server.exe","b/llama-server.exe"]},models:{"speech.bin":10,"model.gguf":200},scripts:[]};

test("runtime presets keep user overrides separate from executable arguments",()=>{
  const cfg=ctx.runtimeConfig("llama",sample,{threads:1,context:8192,port:8083,args:"unsafe",kind:"other"});
  assert.equal(cfg.kind,"llama");
  assert.equal(cfg.threads,1);
  assert.equal(cfg.context,8192);
  assert.equal(cfg.port,8083);
  assert.equal(cfg.model,"model.gguf");
  assert.equal(cfg.program,"a/llama-server.exe");
  assert.equal(cfg.args,undefined);
  assert.equal(ctx.runtimeConfig("whisper",sample,{}).model,"speech.bin");
  assert.equal(ctx.runtimeConfig("comfy",sample,{}).model,"");
  assert.equal(ctx.runtimeConfig("vllm",sample,{}).gpu,75);
  assert.equal(ctx.runtimeConfig("ollama",sample,{}).port,11434);
  assert.equal(ctx.runtimeConfig("lmstudio",sample,{}).port,1234);
});

test("model paths are matched by extension and missing VRAM stays unknown",()=>{
  assert.equal(ctx.runtimeAccepts("llama","My Model.GGUF"),true);
  assert.equal(ctx.runtimeAccepts("llama","My Model.GGUF.exe"),false);
  assert.equal(ctx.runtimeAccepts("whisper","ggml-small.bin"),true);
  assert.equal(ctx.runtimeAccepts("vllm","llm/config.json"),true);
  assert.equal(ctx.runtimeAccepts("ollama","file.gguf"),false);
  assert.equal(ctx.runtimeSize(1073741824),"1 ГиБ");
  assert.equal(ctx.runtimeSize(0),"0 МиБ");
  assert.equal(ctx.runtimeSize(null),"нет данных");
});

test("an image request only proposes the fenced prompt and never invokes ComfyUI",async()=>{
  const sent=[];
  class Bus{
    postMessage(data){sent.push(data);this.onmessage({data:{id:data.id,type:"image-received"}});}
    close(){}
  }
  const main=vm.createContext({crypto:{randomUUID:()=>"request"},BroadcastChannel:Bus,settingInvoke:async cmd=>assert.equal(cmd,"open_local_services"),setInterval,clearInterval,setTimeout,clearTimeout});
  const code=ui("services-main");
  vm.runInContext(code.slice(code.indexOf("async function proposeLocalImage"),code.indexOf("\n(()=>{",code.indexOf("async function proposeLocalImage"))),main);
  await main.proposeLocalImage("prefix\n"+String.fromCharCode(96).repeat(3)+"mecode-image\nlake\n"+String.fromCharCode(96).repeat(3)+"\npost");
  assert.equal(sent.length,1);assert.equal(sent[0].prompt,"lake");assert.equal(sent[0].type,"image-offer");
  await assert.rejects(main.proposeLocalImage("x".repeat(8001)));
});
