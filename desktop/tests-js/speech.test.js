"use strict";
require('./window-context.js');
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
test("Cloud agents keep their fixed sites without the old dialog or sidebar buttons",()=>{
  const html=ui("index.html");
  assert.doesNotMatch(html,/id="(?:open-cloud|cloud-dialog|nav-duet|nav-dot)"/);
  assert.match(html,/id="nav-shtab"/);
  assert.doesNotMatch(ui("cloud-agents.js"),/https?:/);
  assert.match(ui("cloud-agents.js"),/dot:"Dot"/);
  assert.match(ui("cloud-agents.js"),/duet:"Claude Duet"/);
});
function cloudPanel(){
  const calls=[],elements={},classes=new Set(),opened=[];
  const element=()=>({hidden:true,textContent:"",attributes:{},setAttribute(k,v){this.attributes[k]=v;},focus(){},
    getBoundingClientRect:()=>({left:0,top:0,right:400,bottom:300}),contains:()=>true,firstElementChild:{textContent:""},querySelectorAll:()=>[]});
  const $=id=>elements[id]??=element();
  const env=vm.createContext({$,window:{__TAURI__:{core:{invoke(){}}},mecodeShtab:{opened:id=>opened.push(id)}},projectsOpen:false,devicePixelRatio:1,showError(){},
    document:{elementFromPoint:()=>({}),addEventListener(){},querySelectorAll:()=>[],body:{classList:{toggle:(n,on)=>on?classes.add(n):classes.delete(n)}}},
    ResizeObserver:class{observe(){}},setInterval:()=>1,clearInterval(){},setTimeout,clearTimeout,requestAnimationFrame(){},
    settingsPreferences:{cloudLive:2},
    settingInvoke:async(name,args)=>{assert.equal(args.live,2);calls.push([name,args.id,!!args.area]);return args.id&&args.id+".example";}});
  vm.runInContext(ui("cloud-agents.js").replace(/if\(typeof document[\s\S]*$/,"installCloudPanel();"),env);
  const settle=()=>new Promise(done=>setImmediate(done));
  return {env,$,elements,classes,calls,opened,settle};
}
test("Opening one cloud agent puts the other behind it without removed buttons",async()=>{
  const {env,$,elements,classes,calls,opened,settle}=cloudPanel();
  await settle();
  assert.ok(!Object.keys(elements).some(id=>id.startsWith("nav-")), "cloud-agents does not touch removed nav buttons");
  const cloud=env.window.mecodeCloud;
  cloud.open("duet");await settle();
  assert.deepEqual([$("cloud-panel-title").textContent,$("cloud-panel-site").textContent],["Claude Duet","duet.example"]);
  assert.deepEqual(opened,["duet"],'successful site opening is reported once');
  cloud.open("dot");await settle();
  assert.deepEqual([$("cloud-panel-title").textContent,$("cloud-panel-site").textContent],["Dot","dot.example"]);
  assert.deepEqual(opened,["duet","dot"],'the other agent reports its own opening');
  // A late answer about the hidden agent does not rename the one on screen.
  cloud.site("duet","claude.ai");
  assert.deepEqual(opened,["duet","dot"],'a hidden site is not reported again');
  assert.equal($("cloud-panel-site").textContent,"dot.example");
  cloud.close();await settle();
  assert.ok($("cloud-panel").hidden&&!classes.size);
  assert.deepEqual(calls.map(call=>call.join()),["cloud_agent_embed,,false","cloud_agent_embed,duet,true","cloud_agent_embed,dot,true","cloud_agent_embed,,false"]);
});
test("A site that loads after the initial command is shown without a resize or another click",async()=>{
  const {env,$,settle}=cloudPanel();
  await settle();
  const cloud=env.window.mecodeCloud,requests=[];
  env.settingInvoke=async(_,args)=>{
    requests.push(args);
    return requests.length===1?null:"claude.ai";
  };
  cloud.open("duet");await settle();
  cloud.site("duet","claude.ai");await settle();
  assert.equal($("cloud-panel-host").firstElementChild.textContent,"");
  assert.equal(requests.length,2);
  assert.equal(requests[1].focus,true);
  cloud.site("duet","claude.ai");await settle();
  assert.equal(requests.length,2);
});
test("A slow first response only shows the selected site, using the current panel bounds",async()=>{
  const {env,$,settle}=cloudPanel();
  await settle();
  const cloud=env.window.mecodeCloud,host=$("cloud-panel-host"),requests=[];
  let slow,finish;
  env.setTimeout=callback=>{slow=callback;return 1;};
  env.settingInvoke=async(_,args)=>{
    requests.push(args);
    if(args.id==="dot"&&requests.length===2)return new Promise(done=>{finish=done;});
    return args.id==="dot"?"chatgpt.com":null;
  };
  cloud.open("duet");await settle();
  assert.equal(host.firstElementChild.textContent,"Загрузка…");
  slow();
  assert.match(host.firstElementChild.textContent,/Обновить/);
  cloud.open("dot");
  cloud.site("duet","claude.ai");
  assert.equal($("cloud-panel-site").textContent,"");
  host.getBoundingClientRect=()=>({left:42,top:0,right:400,bottom:300});
  cloud.site("dot","chatgpt.com");
  finish(null);await settle();
  assert.deepEqual(requests.map(a=>[a.id,a.area.x,a.focus]),[["duet",0,true],["dot",0,true],["dot",42,true]]);
  assert.equal(host.firstElementChild.textContent,"");
  cloud.close();await settle();
  cloud.site("dot","chatgpt.com");await settle();
  assert.equal(requests.length,4);
  assert.equal(requests.at(-1).area,null);
});
test("A cloud agent hides under anything drawn over its panel",()=>{
  const env=vm.createContext({});
  vm.runInContext(ui("cloud-agents.js"),env);
  const rect={left:300,top:100,right:1100,bottom:800};
  assert.equal(env.cloudCovered(rect,()=>true),false);
  assert.equal(env.cloudCovered(rect,()=>false),true);
  // A 40 px menu anywhere inside is noticed, a panel resizer on the edge is not.
  const except=(l,t,r,b)=>(x,y)=>!(x>=l&&x<r&&y>=t&&y<b);
  for(const [x,y] of [[312,112],[555,333],[1040,740]])assert.equal(env.cloudCovered(rect,except(x,y,x+40,y+40)),true);
  assert.equal(env.cloudCovered(rect,except(296,100,304,800)),false);
});
test("With the chat list open over the page the agent stays beside it",()=>{
  const env=vm.createContext({});
  vm.runInContext(ui("cloud-agents.js"),env);
  const rect={left:0,top:100,right:1200,bottom:800},beside=(...drawers)=>({...env.cloudBeside(rect,drawers)});
  assert.deepEqual(beside(),rect);
  assert.deepEqual(beside({left:0,right:244}),{...rect,left:244});
  assert.deepEqual(beside({left:860,right:1200}),{...rect,right:860});
  // A drawer over most of a phone-sized window leaves no useful space: the site hides as under a menu.
  assert.deepEqual({...env.cloudBeside({left:0,top:0,right:360,bottom:600},[{left:0,right:244}])},{left:0,top:0,right:360,bottom:600});
});
test("Its area is in physical pixels without gaps",()=>{
  const env=vm.createContext({});
  vm.runInContext(ui("cloud-agents.js"),env);
  const area=(...a)=>{const r=env.cloudArea(...a);return r&&{...r};};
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
    voiceRecorder:()=>({start(){this.state="recording"},stop(){this.state="inactive";queueMicrotask(()=>this.onstop())}}),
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
test("Dictation uses the chat pane that started recording and ignores a replaced chat",async()=>{
  const elements=new Map();
  const el=id=>{
    if(!elements.has(id))elements.set(id,{id,value:"",append(){},getAttribute(){},setAttribute(){},querySelector:()=>({}),focus(){},dispatchEvent(){}});
    return elements.get(id);
  };
  const input=el("split-draft"),draft=el("draft"),pane={id:"board-chat",input,el};
  const pending=[],errors=[];
  const env=vm.createContext({
    $:el,draft,activeId:"main-chat",canAttachFiles:()=>true,window:{addEventListener(){}},
    navigator:{mediaDevices:{getUserMedia:async()=>({getTracks:()=>[]})}},
    voiceRecorder:()=>({start(){this.state="recording";},stop(){this.state="inactive";queueMicrotask(()=>this.onstop());}}),
    Blob,Event,Option:class{},setInterval(){},setTimeout(){},clearTimeout(){},
    prepareSpeech:async()=>"wav",localStorage:{getItem:key=>key==="mecode.speech.provider"?"openai":null},
    showError:(id,error)=>{if(error)errors.push([id,error]);},
    settingInvoke:async name=>name==="speech_status"?{...status(false,false),cloudReady:true}:new Promise(resolve=>pending.push(resolve))
  });
  vm.runInContext(ui("speech.js")+"\ninstallSpeech();",env);
  env.window.bindPaneSpeech(pane);
  const settle=()=>new Promise(resolve=>setImmediate(resolve));
  const record=async()=>{
    await el("split-voice").onclick();
    await el("split-voice").onclick();
    await settle();
    assert.equal(pending.length,1);
  };
  draft.value="Текст диалога";
  input.value="Текст на доске";
  await record();
  pending.shift()("под диктовку");
  await settle();
  assert.equal(input.value,"Текст на доске под диктовку");
  await record();
  pane.id="another-chat";
  input.value="Другой чат";
  pending.shift()("опоздавший текст");
  await settle();
  assert.equal(input.value,"Другой чат");
  assert.equal(draft.value,"Текст диалога");
  assert.deepEqual(errors,[]);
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
test("When Claude Desktop inserts nothing, dictation moves into Mecode with one press",async()=>{
  const elements={},document={},calls=[],timers=[],store={"mecode.speech.provider":"claude-quick-write"};
  let now=0,recording=0;
  const $=id=>elements[id]??={value:"",append(){},replaceChildren(){},getAttribute(){},setAttribute(){},span:{},querySelector(){return this.span;},
    focus(){document.activeElement=this},dispatchEvent(){}};
  const draft=$("draft");
  const env=vm.createContext({
    $,document,draft,activeId:"room",canAttachFiles:()=>true,window:{addEventListener(){}},node:()=>({append(){},setAttribute(){}}),
    Option:class{},setInterval(){},setTimeout:fn=>timers.push(fn),clearTimeout(){},Date:{now:()=>now},
    navigator:{mediaDevices:{getUserMedia:async()=>({getTracks:()=>[]})}},
    voiceRecorder:()=>({start(){recording++;this.state="recording"}}),
    localStorage:{getItem:key=>store[key]??null,setItem(key,value){store[key]=value;},removeItem(key){delete store[key];}},
    showError:(_,err)=>{if(err)throw err},
    settingInvoke:async name=>{calls.push(name);if(name==="speech_claude_hold")now+=3000;if(name==="speech_status")return status(true,false);}
  });
  vm.runInContext(ui("speech.js"),env);
  const mic=$("voice-input"),note=$("voice-note"),change=$("voice-switch");
  const hold=()=>mic.onpointerdown({button:0,pointerType:"mouse",preventDefault(){}});
  const wait=ms=>{now+=ms;timers.splice(0).forEach(run=>run());};
  // The text arrived: nothing to explain.
  await hold();assert.match(note.span.textContent,/Ждём/);
  draft.value="Привет";wait(200);
  assert.equal(note.hidden,true);
  // Nothing arrived: the reason and a way out.
  await hold();wait(200);assert.match(note.span.textContent,/Ждём/);
  wait(9000);
  assert.match(note.span.textContent,/не вставил/);assert.equal(change.hidden,false);
  await change.onclick();
  assert.equal(store["mecode.speech.provider"],undefined);
  assert.equal(recording,1);
  assert.equal(draft.value,"Привет");
});
