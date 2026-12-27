"use strict";
window.mecodeStudio=(()=>{
  if(!window.__TAURI__?.core?.invoke)return null;
  const {add,get,put,title,text,group,button,option,close,open,panelGo,error}=window.mecodeDesk;
  const html=document.documentElement;
  let tabs,hub,live,activeTab="",signature="";
  const store=(key,value)=>{put(key,value);apply();};
  const badges={violet:tr("Фиолетовый"),blue:tr("Лазурный"),mint:tr("Мятный"),rose:tr("Розовый")};
  function apply(){
    html.dataset.studio=get("modern",true)?"yes":"no";
    html.dataset.swap=get("swap",false)?"yes":"no";
    html.dataset.tight=get("tight",true)?"yes":"no";
    html.dataset.tint=get("tint","native");
    if(tabs)sync();
  }
  function jump(id,reveal=false){
    if(!rooms.has(id))return;
    if(reveal)window.mecodeViews?.revealChat();
    if(paneFor(id)) {paneFor(id).input.focus();return;}
    selectRoom(id);
  }
  // Открытая вкладка не прячется за краем полосы. Саму страницу это не прокручивает.
  function reveal(){
    const current=tabs.querySelector("[aria-current]")?.parentElement;
    if(!current)return;
    const strip=tabs.getBoundingClientRect(),tab=current.getBoundingClientRect();
    if(tab.left<strip.left)tabs.scrollLeft-=strip.left-tab.left;
    else if(tab.right>strip.right)tabs.scrollLeft+=Math.min(tab.right-strip.right,tab.left-strip.left);
  }
  function sync(){
    if(!tabs)return;
    const busy=[...rooms.values()].filter(r=>r.busy?.length||r.queued?.length).length;
    const next=busy?String(busy):"";
    if(live.textContent!==next){
      live.textContent=next;live.hidden=!busy;
      hub.title=busy?tr("Агенты · чатов в работе: ")+busy:tr("Агенты");
      hub.setAttribute("aria-label",hub.title);
    }
    tabs.hidden=html.dataset.studio==="no"||!get("tabs",true)||savedDesign()==="paper"||!activeId;
    if(tabs.hidden)return;
    let ids=get("tabsOpen",[]).filter(id=>rooms.has(id));
    if(activeId&&rooms.has(activeId)&&!ids.includes(activeId)){
      ids.push(activeId);
      put("tabsOpen",ids);
    }
    // В Clay вкладки занимают место заголовка, поэтому одна вкладка ничего не добавляет.
    if(savedDesign()==="clay"&&ids.length<2){tabs.hidden=true;return;}
    const sig=JSON.stringify([activeId,ids.map(id=>[id,rooms.get(id).title,!!rooms.get(id).busy?.length])]);
    if(sig===signature)return;
    signature=sig;
    const old=tabs.scrollLeft;
    const fragment=document.createDocumentFragment();
    for(const id of ids){
      const room=rooms.get(id),item=node("div","ms-tab");
      const pick=button(room.title||tr("Новый чат"),()=>jump(id),"ms-tab-title");
      pick.title=room.title+" · "+room.workspace;
      if(id===activeId)pick.setAttribute("aria-current","page");
      if(room.busy?.length)pick.prepend(sidebarGlyph("busy"));
      const remove=button("×",()=>{
        const j=ids.indexOf(id);
        const remaining=ids.filter(x=>x!==id);put("tabsOpen",remaining);
        if(id===activeId)selectRoom(remaining[j]||remaining[j-1]||null);
        else sync();
      },"ms-tab-close");
      remove.setAttribute("aria-label",tr`Закрыть вкладку «${room.title}»`);
      item.append(pick,remove);fragment.append(item);
    }
    const plus=button("+",()=>openNewChatDraft(),"ms-tab-close");
    plus.setAttribute("aria-label",tr("Открыть новый чат во вкладке"));
    tabs.replaceChildren(fragment,plus);tabs.scrollLeft=old;
    reveal();
    if(activeId!==activeTab){
      activeTab=activeId;
      const item=tabs.querySelector("[aria-current]")?.parentElement;
      if(item){
        const delta=item.getBoundingClientRect().left-tabs.getBoundingClientRect().left;
        if(delta<0||delta+item.offsetWidth>tabs.clientWidth)tabs.scrollLeft+=delta;
      }
    }
  }
  add("live",tr("Агенты"),root=>{
    root.append(title(tr("Задачи во всех чатах")),text(tr("Откройте нужный чат или выведите его рядом с текущим.")),
      group(button(tr("Задачи проекта"),()=>panelGo("tasks")),button(tr("Непрерывная работа"),()=>{close();openSettings("experiments");})));
    const list=node("div","ms-live");root.append(list);
    function paint(){
      if(!root.isConnected)return;
      const active=sortRooms([...rooms.values()].filter(r=>!r.archived&&(r.busy?.length||r.queued?.length||r.persistent?.status==="paused")));
      const ids=new Set();
      for(const r of active){
        ids.add(r.id);
        let row=Array.from(list.children).find(e=>e.dataset.id===r.id);
        if(!row){
          row=node("div","ms-status");row.dataset.id=r.id;
          const name=node("strong"),sub=node("small");
          const actions=group(button(tr("Открыть"),()=>{close();jump(r.id,true);}));
          if(activeId&&r.id!==activeId&&!paneFor(r.id)&&chatPanes.some(p=>!p.id)){
            actions.append(button(tr("Рядом"),()=>{
              const p=chatPanes.find(p=>!p.id);if(!p)throw Error(tr("Все панели заняты."));
              close();p.open(r.id);
            }));
          }
          row.append(name,sub,actions);list.append(row);
        }
        row.querySelector("strong").textContent=r.title;
        row.querySelector("small").textContent=[...new Set([...(r.busy||[]),...(r.queued||[])])].map(a=>(names[a]||a)+" · "+agentStatusText(r,a).text).join(" / ")||tr("На паузе");
      }
      for(const row of [...list.children])if(!ids.has(row.dataset.id))row.remove();
      if(!active.length)list.append(text(tr("Сейчас все агенты свободны.")));
      setTimeout(paint,1400);
    }
    paint();
  });
  add("search",tr("Поиск"),root=>{
    const term=node("input","ms-query");term.type="search";term.placeholder=tr("Введите фрагмент сообщения");term.setAttribute("aria-label",tr("Поиск по всем сообщениям"));
    const box=node("div","ms-matches");root.append(title(tr("Во всех переписках")),term,box);
    let timer,requestId=0;
    term.oninput=()=>{
      const q=term.value.trim(),n=++requestId;
      clearTimeout(timer);
      if(q.length<2){box.replaceChildren(text(tr("Введите хотя бы два символа.")));return;}
      box.replaceChildren(text(tr("Ищу…")));
      timer=setTimeout(async()=>{
        if(!root.isConnected)return;
        try{
          const matches=await request("/api/search/messages?"+new URLSearchParams({q}));
          if(n!==requestId||!root.isConnected)return;
          box.replaceChildren();
          for(const m of matches){
            if(!rooms.has(m.room_id))continue;
            const row=button("",()=>{
              close();
              selectRoom(m.room_id,{load:false});
              window.mecodeViews?.revealChat();
              return loadHistory(m.room_id,false,m.seq);
            },"ms-result");
            row.append(node("strong","",m.room_title),text(m.excerpt));box.append(row);
          }
          if(!box.children.length)box.append(text(tr("Совпадений нет.")));
        }catch(e){if(n===requestId)box.replaceChildren(text(errorText(e)));}
      },220);
    };
    term.oninput();term.focus();
  });
  add("events",tr("Уведомления"),root=>{
    root.append(group(title(tr("Последние события")),button(tr("Все и непрочитанные"),()=>{close();openInbox();}),
      button(tr("Прочитать все"),()=>{for(const n of notices)n.read=true;saveInbox();open("events");})));
    const recent=notices.map(n=>({title:n.source||names[n.agent]||tr("Агент"),time:n.at,body:n.label,room:n.room,read:n.read}));
    if(!recent.length)root.append(text(tr("Здесь появятся результаты проверок, завершённые задачи и смены аккаунтов.")));
    for(const e of recent){
      const slot=node("div","ms-event");
      slot.append(node("strong","",(e.read?"":"• ")+e.title),node("time","",new Date(e.time).toLocaleString(uiLocale)),text(e.body));
      if(e.room&&rooms.has(e.room))slot.append(button(tr("К чату"),()=>{close();jump(e.room,true);}));
      root.append(slot);
    }
  });
  add("view",tr("Вид"),async root=>{
    root.append(title(tr("Рабочее место")),
      option(tr("Обновлённая боковая панель и вкладки"),get("modern",true),v=>store("modern",v)),
      option(tr("Показывать вкладки открытых чатов"),get("tabs",true),v=>store("tabs",v)),
      option(tr("Компактные карточки действий"),get("tight",true),v=>store("tight",v)),
      option(tr("Чаты справа, инструменты слева при ширине от 1200 px"),get("swap",false),v=>store("swap",v)),
      title(tr("Оформление")));
    const colors=group();
    for(const [id,label] of Object.entries({native:tr("Как в теме"),...badges})){
      const b=button(label,()=>{
        store("tint",id);
        for(const x of colors.children)x.setAttribute("aria-pressed",String(x===b));
      });
      b.dataset.tint=id;b.setAttribute("aria-pressed",String(id===get("tint","native")));colors.append(b);
    }
    const modes=group();
    for(const [key,label] of [["system",tr("Системная")],["light",tr("Светлая")],["dark",tr("Тёмная")]]){
      const b=button(label,()=>{
        uiMotion.reveal(()=>setDesktopPreference("colorMode",key));
        for(const x of modes.children)x.setAttribute("aria-pressed",String(x===b));
      });
      b.setAttribute("aria-pressed",String(settingsPreferences.colorMode===key));modes.append(b);
    }
    root.append(modes,colors,group(button(tr("Темы и шрифты"),()=>{close();openSettings("appearance");}),button(tr("Горячие клавиши"),()=>{close();openSettings("keyboard");})),
      title(tr("Профили работы")),text(tr("Меняют режим запросов Codex, порог автосжатия для всех чатов и плотность карточек. Модели и данные входа останутся прежними.")));
    const feedback=text("");
    const presets=[[tr("Программирование"),"smart",80,true],[tr("Учёба"),"standard",85,false],[tr("Экономия"),"clean",65,true],[tr("Максимум"),"smart",95,false]];
    for(const [name,mode,limit,tight] of presets) {
      const row=group(node("strong","",name),text(({smart:tr("Умный"),standard:tr("Стандартный"),clean:tr("Чистый")})[mode]+tr(" · сжатие при ")+limit+"%"),
        button(tr("Применить"),async()=>{
          const prefs=await request("/api/settings");
          await saveCoreSettings({provider_options:{codex_prompt_mode:mode},context_compaction:{...prefs.context_compaction,safety_gate:true,auto_percent:limit}});
          store("tight",tight);put("preset",name);
          feedback.textContent=tr`Применён профиль «${name}».`;
          root.querySelectorAll(".ms-preset button").forEach(b=>b.setAttribute("aria-pressed",String(b.parentElement===row)));
          root.querySelectorAll('input[type="checkbox"]')[2].checked=tight;
        }));
      row.classList.add("ms-preset");row.querySelector("button").setAttribute("aria-pressed",String(get("preset","")===name));root.append(row);
    }
    root.append(feedback,text(tr("В чистом режиме могут не сработать кнопки вопросов и генерация изображений.")),title(tr("Избранные модели")));
    for(const agent of ["codex","claude"]){
      const keys=[...pinnedModels(agent)];
      root.append(text((names[agent]||agent)+" · "+(keys.length?keys.join(", "):tr("Нажмите звезду рядом с моделью в списке выбора."))));
    }
  });
  window.addEventListener("DOMContentLoaded",()=>{
    live=node("b","nav-badge");live.hidden=true;
    hub=button("",()=>open("live"),"sidebar-nav-item ms-hub");
    hub.title=tr("Агенты");hub.setAttribute("aria-label",tr("Агенты"));
    hub.append(sidebarGlyph("busy"),node("span","",tr("Агенты")),live);
    document.querySelector("#sidebar .sidebar-nav").prepend(hub);
    const view=button("",()=>open("view"),"ms-view");
    view.title=tr("Вид и профили");view.setAttribute("aria-label",view.title);view.append(sidebarGlyph("tune"));
    document.querySelector("#sidebar .history-tools").append(view);
    tabs=node("nav","ms-tabs");tabs.setAttribute("aria-label",tr("Открытые чаты"));
    document.querySelector("main.conversation .conversation-header").after(tabs);
    new ResizeObserver(reveal).observe(tabs);
    apply();
  },{once:true});
  return {sync};
})();
