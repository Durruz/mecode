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
  const paths={
    project:"M3 7V5a1 1 0 011-1h5l3 3h8a1 1 0 011 1v10a2 2 0 01-2 2H5a2 2 0 01-2-2V7Z",tabs:"M4 9h5l2 2h9v8H4zM7 5.500h5l2 2h6",
    system:"M2 12h5l3-8 4 16 3-8h5",live:"M12 4v3M6.500 7h11A2.500 2.500 0 0120 9.500v7a2.500 2.500 0 01-2.500 2.500h-11A2.500 2.500 0 014 16.500v-7A2.500 2.500 0 016.500 7ZM9 12v2M15 12v2",
    search:"M17 10.500a6.500 6.500 0 1 1-13 0 6.500 6.500 0 0 1 13 0M15.300 15.300 20 20",events:"M5 10a7 7 0 0114 0v4l2 3H3l2-3zM10 20q2 2 4 0",
    view:"M4 8h5m5 0h6M4 16h9m5 0h2M14 8a2.500 2.500 0 1 1-5 0 2.500 2.500 0 0 1 5 0M18 16a2.500 2.500 0 1 1-5 0 2.500 2.500 0 0 1 5 0",
    changes:"M6 3v12M6 15a3 3 0 100 6 3 3 0 000-6ZM18 3a3 3 0 100 6 3 3 0 000-6ZM18 9q0 7-9 9",plan:"M9 5H5q-1 0-1 1v14q0 1 1 1h14q1 0 1-1V6q0-1-1-1h-4M9 3h6v4H9zM8 13l3 3 5-5",
    restore:"M4 12a8 8 0 1 0 2.500-5.800M4 4v5h5M12 8v4.500l3 2",journal:"M6 4h12v16H6zM9 8.500h6M9 12h6M9 15.500h4",
    done:"M5 12.300l4.700 4.700L19 7.300",input:"M12 8v5M12 16.500h.01M12 3.500a8.500 8.500 0 100 17 8.500 8.500 0 000-17Z",error:"M12 9v4M12 16.500h.01M10.300 4.300 2.700 17.500A2 2 0 004.400 20.500h15.200a2 2 0 001.700-3L13.700 4.300a2 2 0 00-3.400 0Z",stop:"M8 8h8v8H8z",
    account:"M12 12a4 4 0 100-8 4 4 0 000 8ZM4.500 20a7.500 7.500 0 0115 0"
  };
  function glyph(name){
    const svg=inspectorGlyph("project");
    svg.firstElementChild.setAttribute("d",paths[name]);
    return svg;
  }
  /** Карточка раздела: заголовок, пояснение и строки. */
  function card(name,hint,...rows){
    const box=node("section","desk-card"),head=node("header","desk-card-head");
    head.append(node("h4","",name));
    if(hint)head.append(node("p","",hint));
    box.append(head,...rows.filter(Boolean));
    return box;
  }
  /** Строка карточки: подпись с пояснением слева, управление справа. */
  function line(name,hint,...controls){
    const row=node("div","desk-line"),label=node("div","desk-line-text");
    label.append(typeof name==="string"?node("strong","",name):name);
    if(hint)label.append(typeof hint==="string"?node("small","",hint):hint);
    row.append(label,...controls);
    return row;
  }
  function tile(icon,name,hint,fn){
    const b=button("",fn,"desk-tile"),label=node("span");
    label.append(node("strong","",name),node("small","",hint));
    b.append(glyph(icon),label);
    return b;
  }
  /** Выбор одного из нескольких. entries: [ключ, подпись]. */
  function choice(entries,current,fn){
    const box=node("div","desk-choice");
    for(const [id,label] of entries){
      const b=button(label,()=>{for(const x of box.children)x.setAttribute("aria-pressed",String(x===b));return fn(id);},"");
      b.dataset.value=id;b.setAttribute("aria-pressed",String(id===current));box.append(b);
    }
    return box;
  }
  /** Число с подписью: box.value(число, пояснение). */
  function stat(name){
    const box=node("div","desk-stat"),value=node("strong","","—"),hint=node("small");
    box.append(node("span","",name),value,hint);
    box.value=(shown,more="")=>{value.textContent=shown;hint.textContent=more;};
    return box;
  }
  function empty(icon,name,hint){
    const box=node("div","desk-empty");
    box.append(glyph(icon),node("strong","",name),node("p","",hint));
    return box;
  }
  function option(label,initial,fn){
    const cb=node("input");cb.type="checkbox";cb.checked=initial;cb.setAttribute("role","switch");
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
  function add(name,label,render,hint=""){pages.set(name,{label,render,hint});}
  function close(){modal?.close();}
  function open(name=selected){
    if(!native)return;
    if(!modal){
      modal=node("dialog","desk");
      modal.id="desk";modal.setAttribute("aria-labelledby","desk-title");
      const heading=node("h2","",tr("Рабочее пространство"));heading.id="desk-title";
      nav=node("nav");nav.setAttribute("aria-label",tr("Разделы рабочего пространства"));
      const side=node("aside");side.append(heading,nav);
      status=node("p","desk-error");status.setAttribute("role","alert");
      area=node("div","desk-body");
      const main=node("div","desk-main");
      main.append(closeButton(close),status,area);
      modal.append(side,main);document.body.append(modal);
      modal.onclose=()=>{area.replaceChildren();$("desk-open").focus({preventScroll:true});};
    }
    if(!pages.has(name))name="project";
    selected=name;
    status.textContent="";
    const order=["project","tabs","live","search","events","system","view"];
    nav.replaceChildren();
    for(const [id,p] of [...pages].sort(([a],[b])=>order.indexOf(a)-order.indexOf(b))){
      const tab=button("",()=>open(id));
      tab.append(glyph(id),node("span","",p.label));
      const count=id==="events"?notices.filter(n=>!n.read).length:id==="live"?[...rooms.values()].filter(r=>r.busy?.length||r.queued?.length).length:0;
      if(count)tab.append(node("b","",count>99?"99+":String(count)));
      tab.dataset.page=id;tab.setAttribute("aria-pressed",String(name===id));nav.append(tab);
    }
    const root=node("section","desk-content"),page=pages.get(name),top=node("header","desk-top"),caption=node("div");
    root.dataset.page=name;
    caption.append(node("h3","",page.label));
    if(page.hint)caption.append(node("p","",page.hint));
    root.actions=node("div","desk-actions");
    top.append(caption,root.actions);root.append(top);
    area.replaceChildren(root);area.scrollTop=0;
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
        const latest={time:Date.now(),line,failed:result.timed_out||!result.success,output:consoleText(result.output)};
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
  // Одна строка о команде и её вывод внутри. Целиком длинный скрипт виден только в раскрытой записи.
  function record(state,name,time,output,full=""){
    const details=node("details","desk-log"),summary=node("summary"),dot=node("i");
    dot.dataset.state=state;
    summary.append(dot,node("code","",name));
    if(time)summary.append(node("time","",time));
    summary.title=(full||name).slice(0,600);
    details.append(summary);
    if(full&&full!==name)details.append(node("pre","desk-command",full));
    details.append(node("pre","",output||tr("Без вывода")));
    return details;
  }
  function log(root,room){
    for(const result of outputs.get(room.workspace)||[])
      root.append(record(result.failed?"failed":"done",result.line,new Date(result.time).toLocaleTimeString(uiLocale,{hour:"2-digit",minute:"2-digit"}),result.output));
  }
  add("project",tr("Проект"),async(root,room)=>{
    if(!room?.workspace){root.append(empty("project",tr("Нет открытого чата"),tr("Откройте чат с рабочей папкой.")));return;}
    const tiles=node("div","desk-tiles");
    tiles.append(tile("changes",tr("Изменения"),tr("Что изменилось в Git"),()=>panelGo("changes")),tile("plan",tr("План и проверка"),tr("Задача, правки и проверки перед коммитом"),()=>panelGo("review")),
      tile("restore",tr("Сравнить и вернуть файлы"),tr("Снимки папки и возврат к ним"),()=>{close();return openCheckpoints();}),tile("journal",tr("Журнал запусков"),tr("Кто, когда и чем закончил"),()=>{close();return openRunJournal();}));
    const where=node("div","desk-where");
    where.append(node("strong","",room.title),node("small","",room.workspace.replace(/^\\\\\?\\/,"")));
    const snap=button(tr("Сделать снимок"),async()=>{
      const cp=await request(roomPath(room.id,"/checkpoints"),"POST");
      snap.textContent=tr("Сохранено файлов — ")+cp.files.length;
    });
    const list=node("div","desk-logs"),rows=[];
    for(const [kind,label] of Object.entries(checks)){
      const toggle=option(tr("после ответа"),rules(room).checks.includes(kind),async enabled=>{
        if(enabled&&!await confirmCheck(room,kind,true))return false;
        const next=rules(room).checks.filter(k=>k!==kind);
        if(enabled)next.push(kind);setRule(room,{checks:next});
      });
      const row=line(node("code","",label),"",toggle,button(tr("Запустить"),async b=>{
        if(!await confirmCheck(room,kind))return;
        b.textContent=tr("Проверяю…");
        try{await check(room,[kind]);list.replaceChildren();log(list,room);}
        finally{b.textContent=tr("Запустить");}
      }));
      row.classList.add("desk-row");rows.push(row);
    }
    log(list,room);
    const commands=node("div","desk-logs");
    root.append(where,tiles,
      card(tr("Снимки файлов"),tr("До 400 файлов и 20 МиБ, без секретов. Вернуть можно отдельные файлы или весь снимок, новые файлы останутся."),
        line(tr("Перед каждым сообщением"),tr("Снимок делается сам, когда вы пишете в этот чат."),option("",rules(room).snapshot,value=>setRule(room,{snapshot:value}))),
        line(tr("Сейчас"),tr("Запомнить папку такой, какая она есть."),snap)),
      card(tr("Проверки"),tr("Команды запускаются в папке проекта. Включите «после ответа», и они пойдут сами, когда агент закончит."),...rows,list),
      card(tr("Команды агентов"),"",commands));
    const snapshot=await settingInvoke("agent_terminal_read",{roomId:room.id,since:0});
    if(!root.isConnected)return;
    const all=snapshot.changes.slice().reverse(),shown=8;
    if(!all.length)commands.append(text(tr("В этом чате ещё нет команд.")));
    const show=items=>items.map(row=>{
      const full=consoleText(row.command),state=row.state==="running"?"now":row.state==="failed"||row.code?"failed":row.state==="stopped"||row.state==="unknown"?"idle":"done";
      return record(state,shortCommand(bareCommand(full))||full,shellStatus(row),consoleText(row.output),full);
    });
    commands.append(...show(all.slice(0,shown)));
    if(all.length>shown){
      const more=button(tr`Показать ещё: ${all.length-shown}`,()=>{more.replaceWith(...show(all.slice(shown)));},"desk-more");
      commands.append(more);
    }
  },tr("Папка открытого чата: снимки, проверки и команды"));
  add("tabs",tr("Открытые папки"),root=>{
    const groups=new Map();
    for(const r of sortRooms([...rooms.values()].filter(r=>!r.archived&&!r.workflow&&r.workspace))){
      if(!groups.has(r.workspace))groups.set(r.workspace,[]);
      groups.get(r.workspace).push(r);
    }
    if(!groups.size){root.append(empty("tabs",tr("Папок пока нет"),tr("Откройте папку или создайте чат.")));return;}
    const split=node("div","desk-split"),tabs=node("div","desk-folders"),chats=node("div","desk-chats");
    const pins=new Set(get("folders",[])),plain=path=>path.replace(/^\\\\\?\\/,"");
    let shown="";
    function draw(path){
      shown=path;
      for(const b of tabs.children)b.setAttribute("aria-pressed",String(b.dataset.path===path));
      const pin=button(pins.has(path)?tr("Открепить папку"):tr("Закрепить папку"),()=>{
        if(pins.has(path))pins.delete(path);else pins.add(path);
        put("folders",[...pins]);renderRooms();open("tabs");
      });
      root.actions.replaceChildren(pin,button(tr("Новый чат в папке"),()=>{close();return createQuickChat(path);},"desk-btn desk-main-action"));
      chats.replaceChildren(node("small","desk-path",plain(path)));
      for(const r of groups.get(path)){
        const b=button("",()=>{close();selectRoom(r.id);},"desk-chat"),busy=r.busy?.length||r.queued?.length;
        const state=busy?[...new Set([...(r.busy||[]),...(r.queued||[])])].map(a=>names[a]||a).join(", ")+" · "+tr("работает"):r.last_activity?relativeCommitDate(Date.parse(r.last_activity)/1000):tr("Пустой чат");
        const dot=node("i");dot.dataset.state=busy?"now":"idle";
        b.append(dot,node("strong","",r.title||tr("Без названия")),node("small","",state));
        b.setAttribute("aria-pressed",String(r.id===activeId));
        chats.append(b);
      }
    }
    for(const path of [...groups.keys()].sort((a,b)=>Number(pins.has(b))-Number(pins.has(a)))){
      const own=plain(path),name=own.split(/[\\/]/).filter(Boolean).pop()||own,b=button("",()=>draw(path),"desk-folder"),label=node("span");
      label.append(node("strong","",name),node("small","",own.slice(0,-name.length).replace(/[\\/]$/,"")||own));
      b.append(pins.has(path)?sidebarGlyph("pin"):glyph("project"),label,node("b","",String(groups.get(path).length)));
      b.title=own;b.dataset.path=path;tabs.append(b);
    }
    split.append(tabs,chats);root.append(split);
    const current=rooms.get(activeId)?.workspace;
    draw(groups.has(current)?current:groups.keys().next().value);
  },tr("Все папки, где есть чаты"));
  if(native)window.addEventListener("DOMContentLoaded",()=>{
    const launcher=$("desk-open");launcher.hidden=false;launcher.onclick=()=>open();
    launcher.title=tr("Рабочее пространство");
  });
  return {add,open,close,get,put,notify,button,text,title,group,option,card,line,tile,stat,choice,empty,glyph,error,before,finished,panelGo,busy:()=>checking.size>0};
})();
