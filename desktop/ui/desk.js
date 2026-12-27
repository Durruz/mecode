"use strict";
// Native-only workspace controls. Keep the WebSocket bridge free of shell commands.
window.mecodeDesk=(()=>{
  const native=!!window.__TAURI__?.core?.invoke;
  const pages=new Map(), checking=new Set(), timers=new Map(), outputs=new Map();
  const checks={diff:"git diff --check",staged:"git diff --cached --check",format:"cargo fmt --all -- --check",rust:"cargo test --locked",node:"npm test"};
  const key=name=>"mecode.desk."+name;
  function get(name,fallback){
    try{return JSON.parse(localStorage.getItem(key(name)))??fallback;}catch{return fallback;}
  }
  function put(name,value){localStorage.setItem(key(name),JSON.stringify(value));}
  function notify(title,body,room=null,failed=false){
    try{
      pushNotice({id:"work-"+crypto.randomUUID(),room:room||"",at:Date.now(),source:title,
        kind:failed?"error":"done",label:String(body).slice(0,200)});
    }catch{}
  }
  function button(label,fn,cls="desk-btn"){
    const b=node("button",cls,label);b.type="button";
    b.addEventListener("click",async()=>{
      if(b.disabled)return;
      b.disabled=true;
      try{await fn(b);}catch(e){error(e);}finally{b.disabled=false;}
    });
    return b;
  }
  const text=(s)=>node("p","desk-text",s);
  const title=(s)=>node("h3","desk-section",s);
  function group(...items){const el=node("div","desk-row");el.append(...items);return el;}
  function option(label,initial,fn){
    const cb=node("input");cb.type="checkbox";cb.checked=initial;
    const field=node("label","desk-option");field.append(cb,node("span","",label));
    cb.onchange=async()=>{
      cb.disabled=true;
      try{if(await fn(cb.checked)===false)cb.checked=!cb.checked;}
      catch(e){cb.checked=!cb.checked;error(e);}finally{cb.disabled=false;}
    };
    return field;
  }
  const projectKey=room=>"project:"+room.workspace;
  const rules=room=>get(projectKey(room),{snapshot:false,checks:[]});
  function setRule(room,patch){put(projectKey(room),{...rules(room),...patch});}
  let modal,area,nav,status,selected="project";
  function error(e){if(status&&modal?.open)status.textContent=errorText(e);else showError("inline-error",e);}
  function add(name,label,render){pages.set(name,{label,render});}
  function close(){modal?.close();}
  function open(name=selected){
    if(!native)return;
    if(!modal){
      modal=node("dialog","desk");
      modal.id="desk";modal.setAttribute("aria-labelledby","desk-title");
      const heading=node("h2","",tr("Рабочее пространство"));heading.id="desk-title";
      const head=node("header");head.append(heading,closeButton(close));
      nav=node("nav");nav.setAttribute("aria-label",tr("Разделы рабочего пространства"));
      status=node("p","desk-error");status.setAttribute("role","alert");
      area=node("div","desk-body");
      modal.append(head,nav,status,area);document.body.append(modal);
      modal.onclose=()=>{area.replaceChildren();$("desk-open").focus({preventScroll:true});};
    }
    if(!pages.has(name))name="project";
    selected=name;
    status.textContent="";
    nav.replaceChildren();
    for(const [id,p] of pages){
      const tab=button(p.label,()=>open(id));
      tab.dataset.page=id;tab.setAttribute("aria-pressed",String(name===id));nav.append(tab);
    }
    const root=node("section","desk-content");root.dataset.page=name;area.replaceChildren(root);area.scrollTop=0;
    if(!modal.open)modal.showModal();
    nav.querySelector('[aria-pressed=true]')?.focus({preventScroll:true});
    Promise.resolve(pages.get(name).render(root,rooms.get(activeId))).catch(e=>{if(root.isConnected)error(e);});
  }
  async function before(id,busy){
    const r=rooms.get(id);
    if(!native||!r?.workspace||!rules(r).snapshot)return;
    if(busy||r.queued?.length||checking.has(r.workspace))throw Error(tr("Для снимка нужен свободный чат. Дождитесь завершения задачи."));
    const cp=await request(roomPath(id,"/checkpoints"),"POST");
    if(!cp.files.length)throw Error(tr("Снимок пуст. Проверьте папку или отключите автоматический снимок."));
    notify(tr("Снимок перед запросом"),tr("Файлов ")+cp.files.length+tr(" · пропущено ")+cp.skipped,id);
  }
  function confirmCheck(room,kind,automatic=false){
    const action=automatic?tr("Запускать после каждого ответа"):tr("Запустить один раз");
    return confirmChatAction(action+" — "+checks[kind]+"?",
      tr("Папка проекта — ")+room.workspace+tr("\nПроверка может выполнить код проекта. Выбирайте только доверенные папки."),
      automatic?tr("Включить"):tr("Запустить"));
  }
  async function check(room,kinds){
    const folder=room.workspace;
    if(checking.has(folder))throw Error(tr("Проверка уже запущена."));
    checking.add(folder);
    try{
      for(const kind of kinds){
        if(!Object.hasOwn(checks,kind))continue;
        const result=await settingInvoke("project_check",{roomId:room.id,workspace:folder,kind});
        const line=checks[kind]+" · "+(result.timed_out?tr("тайм-аут"):result.success?tr("успешно"):tr("ошибка ")+(result.code??""));
        const latest={time:Date.now(),line,output:consoleText(result.output)};
        outputs.set(folder,[latest,...(outputs.get(folder)||[])].slice(0,15));
        if(outputs.size>12)outputs.delete(outputs.keys().next().value);
        notify(tr("Проверка проекта"),line,room.id,result.timed_out||!result.success);
      }
    }finally{checking.delete(folder);}
  }
  function finished(id,agent){
    if(!native)return;
    const room=rooms.get(id);
    if(!room?.workspace)return;
    if(["codex","claude"].includes(agent))void window.cliAccounts?.sync(agent);
    const folder=room.workspace;
    clearTimeout(timers.get(folder));
    timers.set(folder,setTimeout(async()=>{
      timers.delete(folder);
      const r=rooms.get(id);
      if(!r||r.workspace!==folder||[...rooms.values()].some(x=>x.workspace===folder&&(x.busy?.length||x.queued?.length)))return;
      const kinds=rules(r).checks;
      if(kinds.length){
        try{await check(r,kinds);}catch{notify(tr("Проверка не завершена"),tr("Откройте проект и повторите проверку"),id,true);}
      }
    },1000));
  }
  function panelGo(name){
    close();
    setPanelVisibility($("inspector"),true,$("inspector-toggle"));
    selectPanel(name);
  }
  function log(root,room){
    for(const result of outputs.get(room.workspace)||[]){
      const details=node("details","desk-log");
      details.append(node("summary","",new Date(result.time).toLocaleTimeString(uiLocale)+" · "+result.line),node("pre","",result.output||tr("Без вывода")));
      root.append(details);
    }
  }
  add("project",tr("Проект"),async(root,room)=>{
    if(!room?.workspace){root.append(text(tr("Откройте чат с рабочей папкой.")));return;}
    root.append(title(room.title),text(room.workspace));
    const links=group(button(tr("Изменения"),()=>panelGo("changes")),button(tr("План и проверка"),()=>panelGo("review")),
      button(tr("Сравнить и вернуть файлы"),()=>{close();return openCheckpoints();}),button(tr("Журнал запусков"),()=>{close();return openRunJournal();}));
    root.append(links,title(tr("Снимки файлов")),option(tr("Создавать перед отправкой сообщения из чата"),rules(room).snapshot,value=>setRule(room,{snapshot:value})),
      text(tr("До 400 файлов и 20 МиБ. Снимки не включают секреты и большие файлы. При восстановлении можно выбрать отдельные файлы или весь снимок. Новые файлы останутся в папке.")));
    const snap=button(tr("Сделать снимок"),async()=>{
      const cp=await request(roomPath(room.id,"/checkpoints"),"POST");
      snap.textContent=tr("Сохранено файлов — ")+cp.files.length;
    });
    root.append(group(snap),title(tr("Проверки после ответа")),text(tr("Включите нужные проверки для этой папки. Их вывод доступен до закрытия приложения.")));
    const list=node("div","desk-logs");
    for(const [kind,label] of Object.entries(checks)){
      root.append(group(option(label,rules(room).checks.includes(kind),async enabled=>{
        if(enabled&&!await confirmCheck(room,kind,true))return false;
        const next=rules(room).checks.filter(k=>k!==kind);
        if(enabled)next.push(kind);setRule(room,{checks:next});
      }),button(tr("Запустить"),async b=>{
        if(!await confirmCheck(room,kind))return;
        b.textContent=tr("Проверяю…");
        try{await check(room,[kind]);list.replaceChildren();log(list,room);}
        finally{b.textContent=tr("Запустить");}
      })));
    }
    log(list,room);root.append(list,title(tr("Команды агентов")));
    const snapshot=await settingInvoke("agent_terminal_read",{roomId:room.id,since:0});
    if(!root.isConnected)return;
    if(!snapshot.changes.length)root.append(text(tr("В этом чате ещё нет команд.")));
    for(const row of snapshot.changes.slice().reverse()){
      const detail=node("details","desk-log");
      detail.append(node("summary","",shellStatus(row)+" · "+consoleText(row.command)),node("pre","",consoleText(row.output)||tr("Без вывода")));
      root.append(detail);
    }
  });
  add("tabs",tr("Открытые папки"),root=>{
    const groups=new Map();
    for(const r of sortRooms([...rooms.values()].filter(r=>!r.archived&&r.workspace))){
      if(!groups.has(r.workspace))groups.set(r.workspace,[]);
      groups.get(r.workspace).push(r);
    }
    if(!groups.size){root.append(text(tr("Откройте папку или создайте чат.")));return;}
    const tabs=group(),chats=node("div","desk-chats");
    const pins=new Set(get("folders",[]));
    function draw(path){
      for(const b of tabs.children)b.setAttribute("aria-pressed",String(b.title===path));
      chats.replaceChildren(text(path),group(button(pins.has(path)?tr("Открепить папку"):tr("Закрепить папку"),()=>{
        if(pins.has(path))pins.delete(path);else pins.add(path);
        put("folders",[...pins]);renderRooms();open("tabs");
      }),button(tr("Новый чат в папке"),()=>{close();return createQuickChat(path);})));
      for(const r of groups.get(path)){
        const b=button(r.title||tr("Без названия"),()=>{close();selectRoom(r.id);});
        b.setAttribute("aria-pressed",String(r.id===activeId));
        chats.append(b);
      }
    }
    for(const path of [...groups.keys()].sort((a,b)=>Number(pins.has(b))-Number(pins.has(a)))){
      const b=button(path.split(/[\\/]/).filter(Boolean).pop()||path,()=>draw(path));
      if(pins.has(path))b.prepend(sidebarGlyph("pin"));
      b.title=path;tabs.append(b);
    }
    root.append(tabs,chats);
    const current=rooms.get(activeId)?.workspace;
    draw(groups.has(current)?current:groups.keys().next().value);
  });
  if(native)window.addEventListener("DOMContentLoaded",()=>{
    const launcher=$("desk-open");launcher.hidden=false;launcher.onclick=()=>open();
    launcher.title=tr("Рабочее пространство");
  });
  return {add,open,close,get,put,notify,button,text,title,group,option,error,before,finished,panelGo,busy:()=>checking.size>0};
})();
