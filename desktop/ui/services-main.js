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
    if(!canAttachFiles(activeId)||draft.disabled)error=tr("Откройте доступный чат в основном окне.");
    else if(typeof data.text==="string" && data.text.trim()){
      draft.value+=(draft.value && !/\s$/.test(draft.value)?"\n":"")+data.text.trim();
      draft.dispatchEvent(new Event("input",{bubbles:true}));
    }else if(data.file instanceof File && /^image\/(png|jpeg|webp)$/.test(data.file.type)){
      if(data.file.size>fileLimit)error=tr("Сохраните изображение на диск и прикрепите его как локальную ссылку.");
      else if((providerInfo.get(composerAgent)?.chat_api || providerInfo.get(composerAgent)?.claude_api) && effectivePermission(composerAgentSettings(rooms.get(activeId)),rooms.get(activeId))!=="full")error=tr("Для вложений выберите «Полный доступ» в разрешениях модели.");
      else appendDraftItems(activeId,[data.file]);
    }else error=tr("Нет данных для черновика.");
    channel.postMessage({type:"receipt",id:data.id,error});
  };
})();

async function proposeLocalImage(text){
  const block=/\x60{3}mecode-image[ \t]*\r?\n([\s\S]*?)\r?\n\x60{3}/i.exec(text);
  const prompt=(block?.[1]||text).trim();
  if(!prompt||prompt.length>8000)throw Error(tr("Попросите агента подготовить описание изображения до 8000 символов в блоке mecode-image."));
  await settingInvoke("open_local_services");
  const bus=new BroadcastChannel("mecode-local-services-v1");
  const id=crypto.randomUUID();
  try{
    await new Promise((resolve,reject)=>{
      const offer=()=>bus.postMessage({type:"image-offer",id,prompt});
      const repeat=setInterval(offer,300);
      const timeout=setTimeout(()=>{clearInterval(repeat);reject(Error(tr("Нет ответа от окна локальных сервисов.")));},9000);
      bus.onmessage=({data})=>{
        if(data?.id!==id||data.type!=="image-received")return;
        clearInterval(repeat);clearTimeout(timeout);
        if(data.error)reject(Error(data.error));else resolve();
      };
      offer();
    });
  }finally{bus.close();}
}
