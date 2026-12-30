"use strict";
window.mecodeStudio=(()=>{
  if(!window.__TAURI__?.core?.invoke)return null;
  const {add,get,put,text,button,option,close,open,panelGo,card,line,choice,empty,glyph}=window.mecodeDesk;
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
  const ago=time=>relativeCommitDate(time/1000);
  add("live",tr("Агенты"),root=>{
    root.actions.append(button(tr("Задачи проекта"),()=>panelGo("tasks")),button(tr("Автопилот"),()=>{close();void pickChatMode("autopilot");}));
    const list=node("div","ms-live"),recent=node("div","desk-chats");
    const past=card(tr("Недавно закончили"),"",recent);
    root.append(list,past);
    function row(r){
      const box=node("article","ms-status"),actions=node("div","desk-row");
      box.dataset.id=r.id;
      if(activeId&&r.id!==activeId&&!paneFor(r.id)&&chatPanes.some(p=>!p.id)){
        actions.append(button(tr("Рядом"),()=>{
          const p=chatPanes.find(p=>!p.id);if(!p)throw Error(tr("Все панели заняты."));
          close();p.open(r.id);
        }));
      }
      actions.append(button(tr("Открыть"),()=>{close();jump(r.id,true);}));
      if(r.busy?.length)actions.append(button(tr("Остановить"),()=>stopChat(r.id),"desk-btn desk-danger"));
      box.append(node("strong"),node("div","ms-agents"),actions);
      return box;
    }
    function paint(){
      if(!root.isConnected)return;
      const active=sortRooms([...rooms.values()].filter(r=>!r.archived&&(r.busy?.length||r.queued?.length||r.persistent?.status==="paused")));
      const ids=new Set(active.map(r=>r.id));
      for(const old of [...list.children])if(!ids.has(old.dataset.id))old.remove();
      for(const r of active){
        let box=Array.from(list.children).find(e=>e.dataset.id===r.id);
        if(!box){box=row(r);list.append(box);}
        box.querySelector("strong").textContent=roomTitle(r);
        const agents=[...new Set([...(r.busy||[]),...(r.queued||[])])].map(a=>{
          const state=agentStatusText(r,a),item=node("span",state.warn?"is-warn":"");
          const dot=node("i","desk-dot");dot.dataset.state=r.busy?.includes(a)?"now":"idle";
          item.append(dot,node("b","",names[a]||a)," "+state.text);
          return item;
        });
        if(!agents.length)agents.push(node("span","",tr("На паузе")));
        box.querySelector(".ms-agents").replaceChildren(...agents);
      }
      if(!active.length)list.append(empty("live",tr("Сейчас все агенты свободны."),tr("Когда агент возьмётся за работу в любом чате, он появится здесь.")));
      const done=[...rooms.values()].filter(r=>!r.archived&&!r.workflow&&r.last_activity&&!ids.has(r.id))
        .sort((a,b)=>Date.parse(b.last_activity)-Date.parse(a.last_activity)).slice(0,6);
      const key=done.map(r=>r.id+r.last_activity+roomTitle(r)).join();
      past.hidden=!done.length;
      if(recent.dataset.key!==key){
        recent.dataset.key=key;
        recent.replaceChildren(...done.map(r=>{
          const b=button("",()=>{close();jump(r.id,true);},"desk-chat"),dot=node("i");
          dot.dataset.state="done";
          b.append(dot,node("strong","",roomTitle(r)),node("small","",ago(Date.parse(r.last_activity))));
          return b;
        }));
      }
      setTimeout(paint,1400);
    }
    paint();
  },tr("Кто сейчас работает во всех чатах"));
  // Совпадение подсвечено: видно, почему сообщение попало в список.
  function marked(excerpt,q){
    const out=node("p"),plain=excerpt.toLowerCase(),want=q.toLowerCase();
    let from=0;
    for(let at=plain.indexOf(want);want&&at>=0;at=plain.indexOf(want,from)){
      out.append(excerpt.slice(from,at),node("mark","",excerpt.slice(at,at+want.length)));
      from=at+want.length;
    }
    out.append(excerpt.slice(from));
    return out;
  }
  add("search",tr("Поиск"),root=>{
    const field=node("label","ms-field"),term=node("input","ms-query");
    term.type="search";term.placeholder=tr("Введите фрагмент сообщения");term.setAttribute("aria-label",tr("Поиск по всем сообщениям"));
    field.append(glyph("search"),term);
    const box=node("div","ms-matches");root.append(field,box);
    let timer,requestId=0;
    term.oninput=()=>{
      const q=term.value.trim(),n=++requestId;
      clearTimeout(timer);
      if(q.length<2){box.replaceChildren(empty("search",tr("Поиск по всем чатам"),tr("Введите хотя бы два символа.")));return;}
      timer=setTimeout(async()=>{
        if(!root.isConnected)return;
        try{
          const matches=(await request("/api/search/messages?"+new URLSearchParams({q}))).filter(m=>rooms.has(m.room_id));
          if(n!==requestId||!root.isConnected)return;
          if(!matches.length){box.replaceChildren(empty("search",tr("Совпадений нет."),tr("Попробуйте другое слово или его часть.")));return;}
          box.replaceChildren(node("small","ms-count",matches.length>=50?tr("Показаны последние 50 сообщений"):tr("Найдено сообщений: ")+matches.length),...matches.map(m=>{
            const row=button("",()=>{
              close();
              selectRoom(m.room_id,{load:false});
              window.mecodeViews?.revealChat();
              return loadHistory(m.room_id,false,m.seq);
            },"ms-result");
            row.append(node("strong","",m.room_title),node("small","",(m.author==="user"?tr("Вы"):names[m.author]||m.author)+" · "+ago(Date.parse(m.ts))),marked(m.excerpt,q));
            return row;
          }));
        }catch(e){if(n===requestId)box.replaceChildren(text(errorText(e)));}
      },220);
    };
    term.oninput();term.focus();
  },tr("По всем перепискам сразу"));
  let shownKind="";
  add("events",tr("Уведомления"),root=>{
    const read=button(tr("Прочитать все"),()=>{for(const n of notices)n.read=true;saveInbox();open("events");});
    read.disabled=!notices.some(n=>!n.read);
    root.actions.append(read);
    if(!notices.length){root.append(empty("events",tr("Уведомлений пока нет."),tr("Здесь появятся результаты проверок, завершённые задачи и смены аккаунтов.")));return;}
    const list=node("div","ms-events");
    const day=time=>{
      const d=new Date(time),today=new Date();today.setHours(0,0,0,0);
      const days=Math.round((today-new Date(time).setHours(0,0,0,0))/86400000);
      return days===0?tr("Сегодня"):days===1?tr("Вчера"):d.toLocaleDateString(uiLocale,{weekday:"long",day:"numeric",month:"long"});
    };
    function draw(){
      list.replaceChildren();
      let heading="",last=null;
      for(const n of notices){
        if(shownKind&&!(shownKind==="unread"?!n.read:shownKind===n.kind))continue;
        const when=day(n.at),room=rooms.get(n.room),key=[when,n.room,n.kind,n.source||n.agent,n.label].join("\n");
        // Подряд одно и то же из одного чата: одна строка со счётчиком.
        if(last?.key===key){last.count++;last.badge.textContent="×"+last.count;last.badge.hidden=false;continue;}
        if(when!==heading){heading=when;list.append(node("h4","",when));}
        const slot=button("",()=>{
          n.read=true;saveInbox();
          if(room){close();jump(n.room,true);}else if(noticePlaces[n.source]){close();noticePlaces[n.source][1]();}
        },"ms-event"),badge=node("b"),head=node("span"),name=node("strong","",(n.source?tr(n.source):names[n.agent]||tr("Агент"))+" · "+trCore(n.label));
        badge.hidden=true;slot.dataset.kind=n.kind;slot.classList.toggle("is-new",!n.read);
        head.append(name,node("small","",room?roomTitle(room):noticePlaces[n.source]?.[0]||tr("Чат недоступен")));
        slot.append(glyph(n.kind in {done:1,input:1,error:1,stop:1}?n.kind:"done"),head,badge,
          node("time","",new Date(n.at).toLocaleTimeString(uiLocale,{hour:"2-digit",minute:"2-digit"})));
        list.append(slot);last={key,badge,count:1};
      }
      if(!list.childElementCount)list.append(empty("events",tr("Здесь пусто"),tr("Таких уведомлений нет.")));
    }
    root.append(choice([["",tr("Все")],["unread",tr("Непрочитанные")],["input",tr("Нужен ответ")],["error",tr("Ошибки")],["done",tr("Завершённые")]],shownKind,kind=>{shownKind=kind;draw();}),list);
    draw();
  },tr("Ответы, проверки и ошибки во всех чатах"));
  add("view",tr("Вид"),async root=>{
    root.actions.append(button(tr("Горячие клавиши"),()=>{close();openSettings("keyboard");}),button(tr("Темы и шрифты"),()=>{close();openSettings("appearance");}));
    const colors=choice(Object.entries({native:tr("Как в теме"),...badges}),get("tint","native"),id=>store("tint",id));
    colors.classList.add("ms-tints");
    for(const b of colors.children)b.dataset.tint=b.dataset.value;
    const modes=choice([["system",tr("Системная")],["light",tr("Светлая")],["dark",tr("Тёмная")]],settingsPreferences.colorMode,key=>uiMotion.reveal(()=>setDesktopPreference("colorMode",key)));
    const place=(name,hint,key,initial)=>line(name,hint,option("",get(key,initial),v=>store(key,v)));
    const tightRow=place(tr("Компактные карточки действий"),tr("Ходы агентов занимают меньше места."),"tight",true);
    const presets=[[tr("Программирование"),"smart",80,true],[tr("Учёба"),"standard",85,false],[tr("Экономия"),"clean",65,true],[tr("Максимум"),"smart",95,false]];
    const grid=node("div","ms-presets"),feedback=node("p","desk-text");
    feedback.setAttribute("role","status");
    for(const [name,mode,limit,tight] of presets) {
      const pick=button("",async()=>{
        const prefs=await request("/api/settings");
        await saveCoreSettings({provider_options:{codex_prompt_mode:mode},context_compaction:{...prefs.context_compaction,safety_gate:true,auto_percent:limit}});
        store("tight",tight);put("preset",name);
        feedback.textContent=tr`Применён профиль «${name}».`;
        for(const b of grid.children)b.setAttribute("aria-pressed",String(b===pick));
        tightRow.querySelector("input").checked=tight;
      },"ms-preset");
      pick.append(node("strong","",name),node("span","",tr("Запросы Codex: ")+({smart:tr("Умный"),standard:tr("Стандартный"),clean:tr("Чистый")})[mode]),
        node("span","",tr`Сжатие чата при ${limit}%`),node("span","",tight?tr("Карточки компактные"):tr("Карточки просторные")));
      pick.setAttribute("aria-pressed",String(get("preset","")===name));grid.append(pick);
    }
    const favourite=node("div");
    for(const agent of ["codex","claude"]){
      const keys=[...pinnedModels(agent)],chips=node("div","ms-chips");
      chips.append(...keys.map(key=>node("span","",key)));
      favourite.append(line(names[agent]||agent,keys.length?"":tr("Нажмите звезду рядом с моделью в списке выбора."),chips));
    }
    root.append(card(tr("Оформление"),"",line(tr("Тема"),"",modes),line(tr("Цвет"),"",colors)),
      card(tr("Рабочее место"),"",
        place(tr("Обновлённая боковая панель и вкладки"),"","modern",true),
        place(tr("Показывать вкладки открытых чатов"),"","tabs",true),tightRow,
        place(tr("Чаты справа, инструменты слева"),tr("Когда окно шире 1200 px."),"swap",false)),
      card(tr("Профили работы"),tr("Меняют режим запросов Codex, порог автосжатия для всех чатов и плотность карточек. Модели и данные входа останутся прежними. В чистом режиме могут не сработать кнопки вопросов и генерация изображений."),grid,feedback),
      card(tr("Избранные модели"),"",favourite));
  },tr("Тема, панели и готовые профили"));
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
