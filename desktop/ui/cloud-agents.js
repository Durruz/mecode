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
  let inline=null;
  const sites={},reported=new Set();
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
    const target=inline||host;
    if(inline&&!inline.isConnected)return null;
    const rect=cloudBeside(target.getBoundingClientRect(),drawers.map(drawer=>drawer.getBoundingClientRect()));
    return cloudCovered(rect,(x,y)=>target.contains(document.elementFromPoint(x,y)))?null:cloudArea(rect,devicePixelRatio);
  };
  function named(id,name){
    sites[id]=name;
    if(id===open){site.textContent=name;if(inline&&name)inline.textContent=name;}
    // The first successful load of an agent is reported once per opening.
    if(id===open&&name&&!reported.has(id)){reported.add(id);window.mecodeShtab?.opened?.(id);}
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
        const live=settingsPreferences.cloudLive;
        const args={id,area,focus:opening&&!!area,reload,live};
        sent=key;reload=false;
        const name=await settingInvoke("cloud_agent_embed",args);
        if(name&&id){
          named(id,name);
          if(open===id&&area&&opening){opening=false;loading(false);}
        }
      }
    }catch(e){
      if(open===id&&id){loading(false);if(inline)inline.textContent=String(e);showError("cloud-panel-error",e);}
    }
    finally{
      busy=false;
      // A failure must not leave the previous agent over the chat.
      if(open!==id)void sync();
    }
  }
  function show(next,name,slot=null){
    if (name && /^cloud-[a-f0-9]{32}$/.test(next)) cloudAgents[next]=name;
    if(next!==null&&!Object.hasOwn(cloudAgents,next))return;
    if(next===open && inline===slot)return;
    if(next===open && slot && inline){inline=slot;void sync();return;}
    inline=slot;
    if(next&&!inline)window.mecodeShtab?.close?.();
    if(next&&!inline){window.mecodeViews?.close();if(typeof projectsOpen!=="undefined"&&projectsOpen)setProjectsView(false);}
    open=next;opening=!!next;reload=false;
    if(next)reported.delete(next);
    view.hidden=!next||!!inline;
    document.body.classList.toggle("cloud-open",!!next&&!inline);
    for(const chat of document.querySelectorAll("#chat-panes > .conversation"))chat.inert=!!next||!!window.mecodeShtab?.isVisible?.();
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
  $("cloud-panel-close").onclick=()=>show(null);
  $("cloud-panel-reload").onclick=()=>{showError("cloud-panel-error",null);loading(true);reload=opening=true;void sync();};
  $("cloud-panel-browser").onclick=async()=>{
    try{await settingInvoke("cloud_agent_browser",{id:open});}
    catch(e){showError("cloud-panel-error",e);}
  };
  window.mecodeCloud={open:show,embed:show,unembed:()=>{if(inline)show(null);},close:()=>show(null),site:onSite};
  // After this page reloads, an agent may still be on screen from before.
  void sync();
}
if(typeof document!=="undefined")installCloudPanel();
