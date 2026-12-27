"use strict";

const byId=id=>document.getElementById(id);
const settingInvoke=(cmd,args)=>window.__TAURI__.core.invoke(cmd,args);
const channel=new BroadcastChannel("mecode-local-services-v1");
try{document.documentElement.dataset.theme=JSON.parse(localStorage.getItem("mecode.desktop.preferences")||"{}").theme||"";}catch{}
channel.addEventListener("message",({data})=>{
  if(data?.type!=="appearance"||!data.appearance)return;
  const {colors,scheme,scale,font}=data.appearance,root=document.documentElement;
  for(const key of ["page","panel","raised","hover","line","line-strong","text","body","muted","accent","accent-hover","accent-ink","selected","selected-border","warning"]){
    const value=colors?.[key];
    if(typeof value==="string"&&CSS.supports("color",value))root.style.setProperty("--"+key,value);
  }
  if(scheme==="dark"||scheme==="light"){root.style.colorScheme=scheme;root.dataset.mode=scheme;}
  if(Number.isFinite(scale)&&scale>=.9&&scale<=1.5)root.style.zoom=scale===1?"":String(scale);
  if(typeof font==="string"&&CSS.supports("font-family",font))root.style.fontFamily=font;
});
channel.postMessage({type:"request-appearance"});
function node(tag,cls="",text=""){
  const el=document.createElement(tag);
  el.className=cls;
  el.textContent=text;
  return el;
}
function settingsButton(label,fn,style){
  const btn=node("button",style,label);
  btn.type="button";
  btn.onclick=fn;
  return btn;
}
function settingsField(title,input){
  const label=node("label","",title);
  label.append(input);
  return label;
}
function showError(id,e){byId(id).textContent=trCore(e?.message||String(e||""));}
function confirmChatAction(title,text,label){
  const dialog=byId("question");
  dialog.querySelector("h2").textContent=title;
  dialog.querySelector("p").textContent=text;
  dialog.querySelector(".primary").textContent=label;
  dialog.returnValue="";
  return new Promise(resolve=>{
    dialog.onclose=()=>resolve(dialog.returnValue==="yes");
    dialog.showModal();
  });
}
function request(){return settingInvoke("local_profiles");}
function saveCoreSettings(patch){
  const [id,{archived}]=Object.entries(patch.acp_profiles.entries)[0];
  return settingInvoke("local_archive",{id,archived});
}
// The hub publishes profile changes to the main chat after saving.
function loadAcpProfiles(){}
async function openSettingsSection(){
  const page=byId("models");
  page.replaceChildren();
  try{await renderConnections(page,true);}catch(e){showError("settings-error",e);}
}
openSettingsSection();

const tabs=document.querySelectorAll("nav button");
for(const tab of tabs)tab.onclick=()=>{
  if(tab.dataset.target!=="speech")stopRecording();
  for(const other of tabs){
    other.setAttribute("aria-pressed",String(other===tab));
    byId(other.dataset.target).hidden=other!==tab;
  }
  byId("settings-error").hidden=tab.dataset.target!=="models";
};

function sendToDraft(payload){
  return new Promise((resolve,reject)=>{
    const id=crypto.randomUUID();
    const timer=setTimeout(()=>{cleanup();reject(Error(tr("Нет ответа от чата. Проверьте черновик.")));},6000);
    function cleanup(){clearTimeout(timer);channel.removeEventListener("message",receive);}
    function receive({data}){
      if(data?.type!=="receipt"||data.id!==id)return;
      cleanup();
      if(data.error)reject(Error(data.error));else resolve(tr("Добавлено в черновик. Сообщение не отправлено."));
    }
    channel.addEventListener("message",receive);
    channel.postMessage({type:"insert",id,...payload});
  });
}
function report(id,text,failed=false){
  const line=byId(id+"-status");
  line.textContent=text;
  line.classList.toggle("failed",failed);
}
function action(button,id,fn){
  const el=byId(button);
  el.onclick=async()=>{
    el.disabled=true;
    try{const msg=await fn();if(msg)report(id,msg);}
    catch(e){report(id,errorText(e),true);}
    finally{el.disabled=false;}
  };
}
function address(field){
  const raw=field.value.trim();
  let url;
  try{url=new URL(raw);}catch{}
  if(!url||!["http:","https:"].includes(url.protocol)||!["127.0.0.1","localhost","[::1]"].includes(url.hostname)
     ||url.search||url.hash||url.username||url.password)throw Error(tr("Укажите локальный адрес сервера без ключей и параметров."));
  localStorage.setItem("mecode.local."+field.id,raw);
  return raw;
}
const comfy=byId("comfy-url"),whisper=byId("whisper-url");
for(const field of [comfy,whisper])field.value=localStorage.getItem("mecode.local."+field.id)||field.value;
const checkpoint=byId("checkpoint");
const requestImage=(base,action,data=null)=>settingInvoke("comfy_request",{address:base,action,data});
comfy.oninput=()=>{
  checkpoint.replaceChildren(new Option(tr("Сначала проверьте подключение"),""));
  report("image","");
};
action("comfy-check","image",async()=>{
  const base=address(comfy);
  comfy.disabled=byId("generate").disabled=true;
  report("image",tr("Проверяю ComfyUI…"));
  try{
    const choices=await requestImage(base,"models");
    checkpoint.replaceChildren(...choices.filter(c=>typeof c==="string").map(c=>new Option(c,c)));
    if(!checkpoint.value)throw Error(tr("ComfyUI доступен, но в models/checkpoints нет подходящих моделей."));
    return tr("ComfyUI подключён. Доступно моделей · ")+checkpoint.options.length;
  }finally{comfy.disabled=byId("generate").disabled=false;}
});
let imageResult=null,stopWaiting=false;
byId("stop-wait").onclick=()=>{
  stopWaiting=true;
  report("image",tr("Останавливаю ожидание. Задание останется в очереди ComfyUI."));
};
action("generate","image",async()=>{
  const base=address(comfy);
  const graph=comfyGraph(checkpoint.value,byId("positive").value,byId("negative").value,
    byId("resolution").value,byId("steps").valueAsNumber,crypto.getRandomValues(new Uint32Array(1))[0]);
  stopWaiting=false;
  comfy.disabled=byId("comfy-check").disabled=byId("image-params").disabled=true;
  byId("image-save").disabled=byId("image-chat").disabled=true;
  report("image",tr("Отправляю задание в ComfyUI…"));
  try{
    const id=await requestImage(base,"submit",graph);
    byId("stop-wait").hidden=false;
    const start=Date.now();
    while(!stopWaiting && Date.now()-start<20*60*1000){
      report("image",tr("Ожидаю изображение · ")+Math.floor((Date.now()-start)/1000)+tr(" с"));
      const result=await requestImage(base,"history",id);
      if(stopWaiting)break;
      if(result){
        const preview=byId("preview");
        const src="data:image/"+result.format+";base64,"+result.bytes;
        const test=new Image();test.src=src;
        await test.decode();
        imageResult=result;
        preview.src=src;
        byId("placeholder").hidden=true;
        preview.hidden=false;
        return tr("Изображение готово и сохранено в ComfyUI.");
      }
      await new Promise(resolve=>setTimeout(resolve,1500));
    }
    return (stopWaiting?tr("Ожидание остановлено."):tr("Прошло 20 минут."))+tr(" Проверьте результат в ComfyUI. Задание не отменено.");
  }finally{
    byId("stop-wait").hidden=true;
    comfy.disabled=byId("comfy-check").disabled=byId("image-params").disabled=false;
    byId("image-save").disabled=byId("image-chat").disabled=!imageResult;
  }
});
action("image-save","image",async()=>await settingInvoke("save_comfy_image",{bytes:imageResult.bytes})?tr("Копия сохранена."):tr("Сохранение отменено."));
action("image-chat","image",()=>{
  const {bytes,format}=imageResult;
  const raw=Uint8Array.from(atob(bytes),c=>c.charCodeAt(0));
  return sendToDraft({file:new File([raw],"ComfyUI."+format,{type:"image/"+format})});
});

let audio=null,recorder=null,recordTimer=null;
const languageSelect=byId("language");
languageSelect.value=localStorage.getItem("mecode.local.language")||"ru";
languageSelect.onchange=()=>localStorage.setItem("mecode.local.language",languageSelect.value);
const player=byId("player"),mic=byId("mic"),transcript=byId("transcript");
function setAudio(blob,name){
  if(!blob?.size || blob.size>40*1024*1024)throw Error(tr("Выберите непустое аудио до 40 МБ."));
  if(player.src)URL.revokeObjectURL(player.src);
  audio=blob;
  player.src=URL.createObjectURL(blob);
  player.hidden=false;
  byId("track-name").textContent=name;
  byId("transcribe").disabled=false;
  report("speech","");
}
byId("browse").onclick=()=>byId("audio-file").click();
byId("audio-file").onchange=event=>{
  const file=event.target.files[0];
  event.target.value="";
  if(file)try{setAudio(file,file.name);}catch(e){report("speech",e.message,true);}
};
function stopRecording(){
  clearTimeout(recordTimer);
  if(!recorder)return;
  if(recorder.state!=="inactive")recorder.stop();
  recorder.stream.getTracks().forEach(t=>t.stop());
}
window.addEventListener("pagehide",stopRecording);
mic.onclick=async()=>{
  if(recorder){stopRecording();return;}
  mic.disabled=true;
  let stream;
  try{
    player.pause();
    stream=await navigator.mediaDevices.getUserMedia({audio:true});
    if(byId("speech").hidden){stream.getTracks().forEach(t=>t.stop());return;}
    const clips=[];
    recorder=new MediaRecorder(stream);
    recorder.ondataavailable=e=>clips.push(e.data);
    recorder.onstop=()=>{
      clearTimeout(recordTimer);
      stream.getTracks().forEach(t=>t.stop());
      const blob=new Blob(clips,{type:recorder.mimeType});
      recorder=null;
      mic.textContent=tr("Записать с микрофона");
      mic.classList.remove("active");
      byId("browse").disabled=false;
      byId("transcribe").disabled=!audio;
      try{setAudio(blob,tr("Запись с микрофона"));}catch(e){report("speech",e.message,true);}
    };
    recorder.start();
    byId("browse").disabled=byId("transcribe").disabled=true;
    mic.textContent=tr("Остановить запись");
    mic.classList.add("active");
    report("speech",tr("Идёт запись. Автоматическая остановка через 10 минут."));
    recordTimer=setTimeout(stopRecording,599000);
  }catch{
    stream?.getTracks().forEach(t=>t.stop());
    recorder=null;
    report("speech",tr("Проверьте доступ Mecode к микрофону в Windows или откройте файл."),true);
  }finally{mic.disabled=false;}
};
whisper.oninput=()=>report("speech","");
function recognize(base,audio){
  return settingInvoke("whisper_request",{address:base,language:byId("language").value,audio});
}
action("whisper-check","speech",async()=>{
  whisper.disabled=true;
  report("speech",tr("Проверяю сервер…"));
  try{return await recognize(address(whisper),null);}finally{whisper.disabled=false;}
});
action("transcribe","speech",async()=>{
  if(whisper.disabled)return;
  const base=address(whisper);
  const controls=[mic,byId("whisper-check"),byId("browse"),byId("language"),whisper];
  controls.forEach(el=>el.disabled=true);
  try{
    report("speech",tr("Преобразую запись в WAV…"));
    const wav=await prepareSpeech(audio);
    report("speech",tr("Распознаю речь на локальном сервере…"));
    const result=await recognize(base,wav);
    transcript.value+=(transcript.value.trim()?"\n":"")+result;
    return tr("Текст добавлен. Проверьте его перед вставкой в чат.");
  }finally{controls.forEach(el=>el.disabled=false);}
});
function speechText(){
  if(!transcript.value.trim())throw Error(tr("Сначала распознайте речь или введите текст."));
  return transcript.value.trim();
}
action("copy","speech",async()=>{await navigator.clipboard.writeText(speechText());return tr("Текст скопирован.");});
action("speech-chat","speech",()=>sendToDraft({text:speechText()}));

let lastOffer="";
channel.addEventListener("message",async({data})=>{
  if(data?.type!=="image-offer"||typeof data.prompt!=="string"||data.prompt.length>8000||data.id===lastOffer)return;
  lastOffer=data.id;
  const busy=byId("image-params").disabled||byId("question").open;
  channel.postMessage({type:"image-received",id:data.id,error:busy?tr("Окно занято. Завершите текущее действие."):""});
  if(busy)return;
  const field=byId("positive");
  if(field.value.trim() && field.value!==data.prompt &&
    !await confirmChatAction(tr("Заменить текущее описание?"),data.prompt.slice(0,350),tr("Заменить")))return;
  document.querySelector("[data-target=images]").click();
  field.value=data.prompt;
  field.focus();
  report("image",tr("Описание из чата. Проверьте его, выберите модель и нажмите «Создать изображение»."));
});
