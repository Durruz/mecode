"use strict";
// Dot and Claude Duet have no API for other programs, so Mecode shows their own sites in place of the chat.
const cloudAgents={duet:"Claude Duet",dot:"Dot"};

// The site is a native window above this page, so it would also cover our menus and dialogs.
// Points every 32 px find anything drawn over the panel; the margin leaves out panel resizers.
function cloudCovered(rect,hit){
  const margin=12,step=32;
  for(let y=rect.top+margin;y<rect.bottom-margin;y+=step)
    for(let x=rect.left+margin;x<rect.right-margin;x+=step)if(!hit(x,y))return true;
  return false;
}
// In a narrow window and in the minimal layout the chat list and the context panel lie over the page.
// The site takes the space beside them instead of disappearing.
function cloudBeside(rect,drawers){
  let {left,top,right,bottom}=rect;
  const middle=(left+right)/2;
  for(const drawer of drawers){
    if(drawer.right<=middle)left=Math.max(left,drawer.right);
    else if(drawer.left>=middle)right=Math.min(right,drawer.left);
  }
  return {left,top,right,bottom};
}
// The native side takes physical pixels. devicePixelRatio includes both Windows scaling and zoom.
function cloudArea(rect,ratio){
  const x=Math.round(rect.left*ratio),y=Math.round(rect.top*ratio);
  const width=Math.round(rect.right*ratio)-x,height=Math.round(rect.bottom*ratio)-y;
  return width>0&&height>0?{x,y,width,height}:null;
}

function installCloudPanel(){
  const view=$("cloud-panel"),host=$("cloud-panel-host"),site=$("cloud-panel-site");
  // The sites open in a native window on the computer, a phone has nowhere to show it.
  if(!window.__TAURI__?.core?.invoke||window.MECODE_PHONE)return;
  const ids=Object.keys(cloudAgents),nav=id=>$("nav-"+id);
  const sites={};
  // `open` is the agent on screen. The other one keeps running behind it.
  let open=null,sent="",busy=false,timer=0,opening=false,reload=false,slowTimer=0;
  function loading(active){
    clearTimeout(slowTimer);
    host.firstElementChild.textContent=active?tr("Загрузка…"):"";
    if(active)slowTimer=setTimeout(()=>{
      host.firstElementChild.textContent=tr("Сайт долго не отвечает. Нажмите «Обновить» или откройте его в браузере.");
    },10000);
  }
  const wanted=()=>{
    if(!open)return null;
    const drawers=["sidebar","inspector"].map($).filter(drawer=>drawer.classList?.contains("is-open"));
    const rect=cloudBeside(host.getBoundingClientRect(),drawers.map(drawer=>drawer.getBoundingClientRect()));
    return cloudCovered(rect,(x,y)=>host.contains(document.elementFromPoint(x,y)))?null:cloudArea(rect,devicePixelRatio);
  };
  function named(id,name){
    sites[id]=name;
    if(id===open)site.textContent=name;
  }
  function onSite(id,name){
    named(id,name);
    // The first response can arrive while embed is pending or after a switch.
    // Recompute the area instead of showing the window at its old position.
    if(id===open&&name&&opening){
      sent="";
      void sync();
    }
  }
  async function sync(){
    if(busy)return;
    busy=true;
    let id=open;
    try{
      // The panel may move, close or switch to the other agent while the native side is still answering.
      for(let area=wanted(),key;(key=JSON.stringify([id=open,area]))!==sent||reload;area=wanted()){
        const args={id,area,focus:opening&&!!area,reload};
        sent=key;reload=false;
        const name=await settingInvoke("cloud_agent_embed",args);
        if(name&&id){
          named(id,name);
          if(open===id&&area&&opening){opening=false;loading(false);}
        }
      }
    }catch(e){
      if(open===id&&id){loading(false);showError("cloud-panel-error",e);}
    }
    finally{
      busy=false;
      // A failure must not leave the previous agent over the chat.
      if(open!==id)void sync();
    }
  }
  function show(next){
    if(next===open)return;
    if(next)window.mecodeViews?.close();
    if(next&&projectsOpen)setProjectsView(false);
    open=next;opening=!!next;reload=false;
    view.hidden=!next;
    document.body.classList.toggle("cloud-open",!!next);
    for(const id of ids)nav(id).setAttribute("aria-pressed",String(id===next));
    for(const chat of document.querySelectorAll("#chat-panes > .conversation"))chat.inert=!!next;
    clearInterval(timer);
    loading(!!next);
    if(next){
      $("cloud-panel-title").textContent=cloudAgents[next];
      site.textContent=sites[next]||"";
      showError("cloud-panel-error",null);
      timer=setInterval(sync,150);
    }
    void sync();
  }
  const soon=()=>{if(open)requestAnimationFrame(()=>void sync());};
  new ResizeObserver(soon).observe(host);
  for(const type of ["click","keydown","contextmenu","toggle"])document.addEventListener(type,soon,true);
  for(const id of ids){
    nav(id).hidden=false;
    nav(id).onclick=()=>show(open===id?null:id);
  }
  $("cloud-panel-close").onclick=()=>{const id=open;show(null);nav(id)?.focus();};
  $("cloud-panel-reload").onclick=()=>{showError("cloud-panel-error",null);loading(true);reload=opening=true;void sync();};
  $("cloud-panel-browser").onclick=async()=>{
    try{await settingInvoke("cloud_agent_browser",{id:open});}
    catch(e){showError("cloud-panel-error",e);}
  };
  window.mecodeCloud={open:show,close:()=>show(null),site:onSite};
  // After this page reloads, an agent may still be on screen from before.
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
      say(tr("Черновик скопирован. Откройте агента и вставьте текст: Ctrl+V."));
    }catch{say(tr("Не удалось скопировать. Выделите текст в поле ввода и нажмите Ctrl+C."),true);}
  };
  for(const button of dialog.querySelectorAll("[data-cloud]")){
    button.onclick=async()=>{
      const id=button.dataset.cloud;
      if(button.dataset.place!=="browser"){dialog.close();window.mecodeCloud?.open(id);return;}
      button.disabled=true;
      try{
        await settingInvoke("cloud_agent_browser",{id});
        dialog.close();
      }catch(e){say(errorText(e),true);}
      finally{button.disabled=false;}
    };
  }
}
if(typeof document!=="undefined"){installCloudAgents();installCloudPanel();}
