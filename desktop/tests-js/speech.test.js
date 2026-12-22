"use strict";
const {test}=require("node:test");
const assert=require("node:assert/strict");
const vm=require("node:vm"),fs=require("node:fs"),path=require("node:path");
const ui=name=>fs.readFileSync(path.resolve(__dirname,"../ui",name),"utf8");
const ctx=vm.createContext({});
vm.runInContext(ui("speech.js"),ctx);
const status=(small,turbo,engine=0,partial=0)=>({engine_bytes:engine,models:[
  {id:"small",installed:small,bytes:190e6,partial},{id:"turbo",installed:turbo,bytes:574e6,partial:0}]});

test("Dictation uses the chosen model and falls back to any downloaded one",()=>{
  assert.equal(ctx.chooseSpeechModel(status(true,true),"turbo"),"turbo");
  assert.equal(ctx.chooseSpeechModel(status(true,false),"turbo"),"small");
  assert.equal(ctx.chooseSpeechModel(status(false,true),"small"),"turbo");
  assert.equal(ctx.chooseSpeechModel(status(false,false),"small"),null);
});
test("Download size counts the engine once and skips the saved part",()=>{
  assert.equal(ctx.speechDownloadSize(status(false,false,9e6),"small"),199e6);
  assert.equal(ctx.speechDownloadSize(status(false,false,0,100e6),"small"),90e6);
});
test("Progress never exceeds 100 percent",()=>{
  assert.equal(ctx.speechProgress({done:50e6,total:200e6}).percent,25);
  assert.equal(ctx.speechProgress({done:0,total:0}).percent,0);
  assert.match(ctx.speechProgress({done:200e6,total:200e6}).text,/Проверка/);
});
test("Dictation never sends a message and has a single microphone handler",()=>{
  assert.doesNotMatch(ui("speech.js"),/requestSubmit|sendMessage|\$\("send"\)/);
  assert.doesNotMatch(ui("services-main.js"),/voice-input/);
});
test("Cloud agents are opened by a fixed name, not by an address",()=>{
  const html=ui("index.html");
  assert.deepEqual([...html.matchAll(/data-cloud="(\w+)"/g)].map(m=>m[1]),["dot","dot","duet","duet"]);
  assert.doesNotMatch(ui("cloud-agents.js"),/https?:/);
});
test("Duet hides under anything drawn over its panel",()=>{
  const env=vm.createContext({});
  vm.runInContext(ui("cloud-agents.js"),env);
  const rect={left:300,top:100,right:1100,bottom:800};
  assert.equal(env.duetCovered(rect,()=>true),false);
  assert.equal(env.duetCovered(rect,()=>false),true);
  // A 40 px menu anywhere inside is noticed, a panel resizer on the edge is not.
  const except=(l,t,r,b)=>(x,y)=>!(x>=l&&x<r&&y>=t&&y<b);
  for(const [x,y] of [[312,112],[555,333],[1040,740]])assert.equal(env.duetCovered(rect,except(x,y,x+40,y+40)),true);
  assert.equal(env.duetCovered(rect,except(296,100,304,800)),false);
});
test("Duet area is in physical pixels without gaps",()=>{
  const env=vm.createContext({});
  vm.runInContext(ui("cloud-agents.js"),env);
  const area=(...a)=>{const r=env.duetArea(...a);return r&&{...r};};
  assert.deepEqual(area({left:244.5,top:100,right:1000,bottom:700},1.25),{x:306,y:125,width:944,height:750});
  assert.equal(area({left:10,top:10,right:10,bottom:400},1),null);
});
test("Remote pages get no permissions",()=>{
  const main=JSON.parse(fs.readFileSync(path.resolve(__dirname,"../capabilities/main.json"),"utf8"));
  assert.deepEqual(main.windows,["main"]);
  assert.equal(main.remote,undefined);
});
test("OpenAI dictation bypasses local models and only fills the draft",async()=>{
  const elements={},calls=[];
  const $=id=>elements[id]??={value:"",append(){},getAttribute(){},setAttribute(){},querySelector(){return {};},focus(){},dispatchEvent(){}};
  const draft=$("draft");
  const env=vm.createContext({
    $,draft,activeId:"room",canAttachFiles:()=>true,window:{addEventListener(){}},
    navigator:{mediaDevices:{getUserMedia:async()=>({getTracks:()=>[]})}},
    MediaRecorder:class{start(){this.state="recording"}stop(){this.state="inactive";queueMicrotask(()=>this.onstop())}},
    Blob,Event,Option:class{},setInterval(){},setTimeout(){},clearTimeout(){},
    prepareSpeech:async()=>"wav",localStorage:{getItem:key=>key==="mecode.speech.provider"?"openai":null},
    showError:(_,err)=>{if(err)throw err},
    settingInvoke:async(name,args)=>{
      calls.push(name);
      if(name==="speech_status")return {...status(false,false),cloudReady:true};
      assert.equal(args.model,"openai");
      assert.equal(args.language,"ru");
      return "Привет";
    }
  });
  vm.runInContext(ui("speech.js")+"\ninstallSpeech();",env);
  await $("voice-input").onclick();
  await $("voice-input").onclick();
  await new Promise(resolve=>setImmediate(resolve));
  assert.deepEqual(calls,["speech_status","speech_transcribe"]);
  assert.equal(draft.value,"Привет");
});
test("Windows voice typing focuses the draft and only invokes the OS shortcut",async()=>{
  const elements={},calls=[],document={};
  const $=id=>elements[id]??={append(){},getAttribute(){},focus(){document.activeElement=this}};
  const draft=$("draft");
  const env=vm.createContext({
    $,document,draft,activeId:"room",canAttachFiles:()=>true,window:{addEventListener(){}},
    Option:class{},setInterval(){},
    localStorage:{getItem:key=>key==="mecode.speech.provider"?"windows":null},
    settingInvoke:async name=>{assert.equal(document.activeElement,draft);calls.push(name)}
  });
  vm.runInContext(ui("speech.js"),env);
  await $("voice-input").onclick();
  assert.deepEqual(calls,["speech_windows"]);
});
test("Codex RTC only inserts user speech once and closes on stop",async()=>{
  const elements={},events={},track={stop(){this.stopped=true;}};
  const $=id=>elements[id]??={value:"",append(){},getAttribute(){},setAttribute(){},querySelector(){return {};},focus(){},dispatchEvent(){}};
  const draft=$("draft");
  let closed=false;
  const env=vm.createContext({
    $,draft,activeId:"room",canAttachFiles:()=>true,window:{addEventListener(){}},
    navigator:{mediaDevices:{getUserMedia:async()=>({getTracks:()=>[track],getAudioTracks:()=>[track]})}},
    RTCPeerConnection:class{
      addTrack(){} createDataChannel(){return events;}
      async createOffer(){return {sdp:"offer"};}
      async setLocalDescription(){} async setRemoteDescription(answer){assert.equal(answer.sdp,"answer");}
      close(){closed=true;}
    },
    Event,Option:class{},setInterval(){},setTimeout(fn,ms){if(ms<3000)queueMicrotask(fn);},clearTimeout(){},
    localStorage:{getItem:key=>key==="mecode.speech.provider"?"codex-rtc":null},
    showError:(_,err)=>{if(err)throw err},
    settingInvoke:async(name,args)=>{
      if(name==="speech_status")return status(false,false);
      assert.equal(name,"speech_codex_offer");assert.equal(args.room,"room");return "answer";
    }
  });
  vm.runInContext(ui("speech.js")+"\ninstallSpeech();",env);
  await $("voice-input").onclick();
  assert.equal(track.enabled,false);
  const emit=(type,id,text)=>events.onmessage({data:JSON.stringify({type,item:{id,text}})});
  await emit("session.started");
  assert.equal(track.enabled,true);
  await emit("input_transcript.added","a"," Hello");
  await emit("input_transcript.added","a"," Hello");
  await emit("output_transcript.added","b"," Assistant reply");
  assert.equal(draft.value,"");
  await $("voice-input").onclick();
  assert.equal(draft.value,"Hello");
  assert.ok(closed&&track.stopped);
});
test("Claude Quick Write holds only from the draft and never submits it",async()=>{
  const elements={},document={},calls=[];
  const $=id=>elements[id]??={value:"",append(){},getAttribute(){},setAttribute(){},querySelector(){return {};},focus(){document.activeElement=this}};
  const draft=$("draft");
  draft.value="draft";
  const env=vm.createContext({
    $,document,draft,activeId:"room",canAttachFiles:()=>true,window:{addEventListener(){}},
    Option:class{},setInterval(){},setTimeout(){},clearTimeout(){},
    localStorage:{getItem:key=>key==="mecode.speech.provider"?"claude-quick-write":null},
    settingInvoke:async name=>{assert.equal(document.activeElement,draft);calls.push(name)}
  });
  vm.runInContext(ui("speech.js"),env);
  const mic=$("voice-input");
  await mic.onpointerdown({button:2});
  assert.equal(calls.length,0);
  await mic.onpointerdown({button:0,pointerType:"mouse",preventDefault(){}});
  await mic.onclick({detail:1});
  assert.deepEqual(calls,["speech_claude_hold"]);
  assert.equal(draft.value,"draft");
});
