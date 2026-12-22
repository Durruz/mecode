"use strict";
// Dot and Claude Duet have no API for other programs, so Mecode shows their own sites:
// Duet in place of the chat, Dot in a separate window.

// Duet is a native window above this page, so it would also cover our menus and dialogs.
// Points every 32 px find anything drawn over the panel; the margin leaves out panel resizers.
function duetCovered(rect,hit){
  const margin=12,step=32;
  for(let y=rect.top+margin;y<rect.bottom-margin;y+=step)
    for(let x=rect.left+margin;x<rect.right-margin;x+=step)if(!hit(x,y))return true;
  return false;
}
// The native side takes physical pixels. devicePixelRatio includes both Windows scaling and zoom.
function duetArea(rect,ratio){
  const x=Math.round(rect.left*ratio),y=Math.round(rect.top*ratio);
  const width=Math.round(rect.right*ratio)-x,height=Math.round(rect.bottom*ratio)-y;
  return width>0&&height>0?{x,y,width,height}:null;
}

function installDuet(){
  const view=$("duet-view"),host=$("duet-host"),nav=$("nav-duet"),site=$("duet-site");
  if(!window.__TAURI__?.core?.invoke)return;
  nav.hidden=false;
  let open=false,sent="",busy=false,timer=0,focus=false,reload=false;
  const wanted=()=>{
    if(!open)return null;
    const rect=host.getBoundingClientRect();
    return duetCovered(rect,(x,y)=>host.contains(document.elementFromPoint(x,y)))?null:duetArea(rect,devicePixelRatio);
  };
  async function sync(){
    if(busy)return;
    busy=true;
    try{
      // The panel may move or close while the native side is still answering.
      for(let area=wanted(),key;(key=JSON.stringify(area))!==sent||reload;area=wanted()){
        const args={area,focus:focus&&!!area,reload};
        sent=key;reload=false;if(area)focus=false;
        const name=await settingInvoke("cloud_agent_embed",args);
        if(name)site.textContent=name;
      }
    }catch(e){if(open)showError("duet-error",e);}
    finally{
      busy=false;
      // A failure while closing must not leave Duet over the chat.
      if(!open&&sent!=="null")void sync();
    }
  }
  function show(next){
    if(next===open)return;
    if(next&&projectsOpen)setProjectsView(false);
    open=focus=next;
    view.hidden=!next;
    document.body.classList.toggle("duet-open",next);
    nav.setAttribute("aria-pressed",String(next));
    for(const chat of document.querySelectorAll("#chat-panes > .conversation"))chat.inert=next;
    clearInterval(timer);
    if(next){showError("duet-error",null);timer=setInterval(sync,150);}
    void sync();
  }
  const soon=()=>{if(open)requestAnimationFrame(()=>void sync());};
  new ResizeObserver(soon).observe(host);
  for(const type of ["click","keydown","contextmenu","toggle"])document.addEventListener(type,soon,true);
  nav.onclick=()=>show(!open);
  $("duet-close").onclick=()=>{show(false);nav.focus();};
  $("duet-reload").onclick=()=>{showError("duet-error",null);reload=focus=true;void sync();};
  $("duet-browser").onclick=async()=>{
    try{await settingInvoke("cloud_agent_open",{id:"duet",external:true});}
    catch(e){showError("duet-error",e);}
  };
  window.mecodeDuet={open:()=>show(true),close:()=>show(false),site:name=>{site.textContent=name;}};
  // After this page reloads, Duet may still be on screen from before.
  void sync();
}

function installCloudAgents(){
  const dialog=$("cloud-dialog"),status=$("cloud-status"),copy=$("cloud-copy");
  const say=(text,failed=false)=>{status.textContent=text;status.hidden=!text;status.classList.toggle("failed",failed);};
  $("open-cloud").onclick=()=>{
    say("");
    copy.hidden=!draft.value.trim();
    dialog.showModal();
  };
  $("cloud-close").onclick=()=>dialog.close();
  copy.onclick=async()=>{
    try{
      await navigator.clipboard.writeText(draft.value.trim());
      say("Черновик скопирован. Откройте агента и вставьте текст: Ctrl+V.");
    }catch{say("Не удалось скопировать. Выделите текст в поле ввода и нажмите Ctrl+C.",true);}
  };
  for(const button of dialog.querySelectorAll("[data-cloud]")){
    button.onclick=async()=>{
      const external=button.dataset.place==="browser";
      if(button.dataset.cloud==="duet"&&!external){dialog.close();window.mecodeDuet?.open();return;}
      button.disabled=true;
      try{
        await settingInvoke("cloud_agent_open",{id:button.dataset.cloud,external});
        dialog.close();
      }catch(e){say(e.message||String(e),true);}
      finally{button.disabled=false;}
    };
  }
}
if(typeof document!=="undefined"){installCloudAgents();installDuet();}
