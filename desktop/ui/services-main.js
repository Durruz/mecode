"use strict";

async function openServiceWindow(){
  try {await settingInvoke("open_local_services");}
  catch(e){showError(document.querySelector("#settings-dialog[open]")?"settings-error":"inline-error",e);}
}
document.getElementById("open-services").addEventListener("click",openServiceWindow);

(()=>{
  const channel=new BroadcastChannel("mecode-local-services-v1");
  // The secondary WebView shares the active palette (including project overrides),
  // never provider configuration or user content.
  let watching=false, pending=false, previous="";
  const publish=force=>{
    pending=false;
    const css=getComputedStyle(document.documentElement);
    const colors={};
    for(const key of ["page","panel","raised","hover","line","line-strong","text","body","muted","accent","accent-hover","accent-ink","selected","selected-border","warning"]) {
      colors[key]=css.getPropertyValue("--"+key).trim();
    }
    const appearance={colors,scheme:css.colorScheme,scale:Number.parseFloat(css.zoom)||1,font:css.fontFamily};
    const signature=JSON.stringify(appearance);
    if(force||signature!==previous)channel.postMessage({type:"appearance",appearance});
    previous=signature;
  };
  channel.onmessage=({data})=>{
    if(data?.type==="request-appearance"){
      if(!watching){
        watching=true;
        new MutationObserver(()=>{
          if(!pending){pending=true;queueMicrotask(()=>publish(false));}
        }).observe(document.documentElement,{attributes:true});
      }
      publish(true);return;
    }
    if(data?.type!=="insert")return;
    let error="";
    if(!canAttachFiles(activeId)||draft.disabled)error="Откройте доступный чат в основном окне.";
    else if(typeof data.text==="string" && data.text.trim()){
      draft.value+=(draft.value && !/\s$/.test(draft.value)?"\n":"")+data.text.trim();
      draft.dispatchEvent(new Event("input",{bubbles:true}));
    }else if(data.file instanceof File && /^image\/(png|jpeg|webp)$/.test(data.file.type)){
      if(data.file.size>fileLimit)error="Сохраните изображение на диск и прикрепите его как локальную ссылку.";
      else if((providerInfo.get(composerAgent)?.chat_api || providerInfo.get(composerAgent)?.claude_api) && effectivePermission(composerAgentSettings(rooms.get(activeId)),rooms.get(activeId))!=="full")error="Для вложений выберите «Полный доступ» в разрешениях модели.";
      else appendDraftItems(activeId,[data.file]);
    }else error="Нет данных для черновика.";
    channel.postMessage({type:"receipt",id:data.id,error});
  };
})();

async function proposeLocalImage(text){
  const block=/\x60{3}mecode-image[ \t]*\r?\n([\s\S]*?)\r?\n\x60{3}/i.exec(text);
  const prompt=(block?.[1]||text).trim();
  if(!prompt||prompt.length>8000)throw Error("Попросите агента подготовить описание изображения до 8000 символов в блоке mecode-image.");
  await settingInvoke("open_local_services");
  const bus=new BroadcastChannel("mecode-local-services-v1");
  const id=crypto.randomUUID();
  try{
    await new Promise((resolve,reject)=>{
      const offer=()=>bus.postMessage({type:"image-offer",id,prompt});
      const repeat=setInterval(offer,300);
      const timeout=setTimeout(()=>{clearInterval(repeat);reject(Error("Нет ответа от окна локальных сервисов."));},9000);
      bus.onmessage=({data})=>{
        if(data?.id!==id||data.type!=="image-received")return;
        clearInterval(repeat);clearTimeout(timeout);
        if(data.error)reject(Error(data.error));else resolve();
      };
      offer();
    });
  }finally{bus.close();}
}

(()=>{
  const button=document.getElementById("voice-input"),note=document.getElementById("voice-note");
  const cancel=document.getElementById("voice-cancel");
  let session=null;
  function show(msg,canCancel=false){
    note.hidden=!msg;
    note.querySelector("span").textContent=msg;
    cancel.hidden=!canCancel;
  }
  function finish(s){
    clearTimeout(s.timer);
    if(s.recorder?.state==="recording")s.recorder.stop();
    s.stream?.getTracks().forEach(t=>t.stop());
    button.setAttribute("aria-pressed","false");
    button.title=button.getAttribute("aria-label");
  }
  function discard(){
    const s=session;
    if(!s)return;
    session=null;finish(s);show("");button.disabled=false;
  }
  cancel.onclick=discard;
  window.addEventListener("pagehide",discard);
  const available=s=>s===session&&activeId===s.room&&!draft.disabled&&canAttachFiles(activeId);
  async function recognize(s){
    if(session!==s)return;
    finish(s);
    button.disabled=true;
    try{
      if(!available(s))throw Error("Чат изменился. Диктовка отменена.");
      show("Подготовка записи…",true);
      const audio=await prepareSpeech(new Blob(s.chunks,{type:s.recorder.mimeType}));
      if(!available(s))throw Error("Чат изменился. Диктовка отменена.");
      show("whisper.cpp распознаёт речь…");
      const text=await settingInvoke("whisper_request",{address:s.address,language:s.language,audio});
      if(!available(s))throw Error("Чат изменился. Текст в другой чат не вставлен.");
      draft.value+=(draft.value && !/\s$/.test(draft.value)?" ":"")+text;
      draft.dispatchEvent(new Event("input",{bubbles:true}));
      draft.focus();show("");
    }catch(e){
      if(session===s){show("");showError("inline-error",Error((e.message||String(e))+" Проверьте «Локальные сервисы → Речь»."));}
    }finally{
      if(session===s){session=null;button.disabled=false;}
    }
  }
  button.onclick=async()=>{
    if(session){
      if(session.recorder?.state==="recording"){button.disabled=true;finish(session);}
      return;
    }
    if(!canAttachFiles(activeId)||draft.disabled)return;
    const s=session={room:activeId,chunks:[],address:localStorage.getItem("mecode.local.whisper-url")||"http://127.0.0.1:8085",language:localStorage.getItem("mecode.local.language")||"ru"};
    button.disabled=true;showError("inline-error",null);
    try{
      await settingInvoke("whisper_request",{address:s.address,language:s.language,audio:null});
      if(!available(s)){if(session===s)discard();return;}
      s.stream=await navigator.mediaDevices.getUserMedia({audio:true});
      if(!available(s)){s.stream.getTracks().forEach(t=>t.stop());if(session===s)discard();return;}
      s.recorder=new MediaRecorder(s.stream);
      s.recorder.ondataavailable=event=>s.chunks.push(event.data);
      s.recorder.onstop=()=>recognize(s);
      s.recorder.onerror=()=>{if(session===s){discard();showError("inline-error",Error("Не удалось записать аудио."));}};
      s.recorder.start();
      s.timer=setTimeout(()=>{if(session===s)finish(s);},599000);
      button.disabled=false;
      button.title="Остановить и распознать";
      button.setAttribute("aria-pressed","true");
      show("Идёт запись · нажмите микрофон для распознавания",true);
    }catch(e){
      if(session===s){discard();showError("inline-error",Error((e.message||String(e))+" Проверьте микрофон и «Локальные сервисы → Речь»."));}
    }
  };
  setInterval(()=>{if(session && activeId!==session.room)discard();},400);
})();
