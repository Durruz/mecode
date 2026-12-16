"use strict";

async function openServiceWindow(){
  try {await settingInvoke("open_local_services");}
  catch(e){showError(document.querySelector("#settings-dialog[open]")?"settings-error":"inline-error",e);}
}
document.getElementById("open-services").addEventListener("click",openServiceWindow);

(()=>{
  const channel=new BroadcastChannel("mecode-local-services-v1");
  channel.onmessage=({data})=>{
    if(data?.type!=="insert")return;
    let error="";
    if(!canAttachFiles(activeId)||draft.disabled)error="Откройте доступный чат в основном окне.";
    else if(typeof data.text==="string" && data.text.trim()){
      draft.value+=(draft.value && !/\s$/.test(draft.value)?"\n":"")+data.text.trim();
      draft.dispatchEvent(new Event("input",{bubbles:true}));
    }else if(data.file instanceof File && /^image\/(png|jpeg|webp)$/.test(data.file.type)){
      if(data.file.size>fileLimit)error="Сохраните изображение на диск и прикрепите его как локальную ссылку.";
      else if(providerInfo.get(composerAgent)?.chat_api)error="Выберите в чате агента с поддержкой вложений.";
      else appendDraftItems(activeId,[data.file]);
    }else error="Нет данных для черновика.";
    channel.postMessage({type:"receipt",id:data.id,error});
  };
})();
