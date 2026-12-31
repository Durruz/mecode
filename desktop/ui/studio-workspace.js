"use strict";
window.mecodeStudio=(()=>{
  if(!window.__TAURI__?.core?.invoke)return null;
  const {get,put,button}=window.mecodeDesk;
  const html=document.documentElement;
  let tabs,activeTab="",signature="";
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
    workingNow.sync();
    if(!tabs)return;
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
  // ---- Настройки вида и профили работы: их показывают «Внешний вид» и «Оптимизация контекста».
  function toggle(name,hint,key,initial){
    const input=node("input","bb-switch");
    input.type="checkbox";input.checked=get(key,initial);input.setAttribute("role","switch");input.setAttribute("aria-label",name);
    input.addEventListener("change",()=>store(key,input.checked));
    return bbRow(name,hint,input);
  }
  function lookCard(){
    const tint=settingsSelect(Object.entries({native:tr("Как в теме"),...badges}),get("tint","native"));
    tint.className="bb-select";
    tint.addEventListener("change",()=>store("tint",tint.value));
    return bbCard(tr("Рабочее место"),bbRow(tr("Оттенок"),tr("Красит кнопки и выбранное в любом дизайне."),tint),
      toggle(tr("Обновлённая боковая панель и вкладки"),"","modern",true),
      toggle(tr("Показывать вкладки открытых чатов"),"","tabs",true),
      toggle(tr("Компактные карточки действий"),tr("Ходы агентов занимают меньше места."),"tight",true),
      toggle(tr("Чаты справа, инструменты слева"),tr("Когда окно шире 1200 px."),"swap",false));
  }
  function profilesCard(changed){
    const presets=[[tr("Программирование"),"smart",80,true,true,""],[tr("Учёба"),"standard",85,false,false,""],[tr("Экономия"),"clean",65,true,true,"haiku"],[tr("Максимум"),"smart",95,false,false,""]];
    const grid=node("div","ms-presets"),feedback=node("p","desk-text");
    feedback.setAttribute("role","status");
    for(const [name,mode,limit,tight,brief,helper] of presets) {
      const pick=settingsButton("",async()=>{
        pick.disabled=true;
        try{
          const prefs=await request("/api/settings");
          await saveCoreSettings({provider_options:{codex_prompt_mode:mode,claude_short_skills:brief,claude_subagent_model:helper},context_compaction:{...prefs.context_compaction,safety_gate:true,auto_percent:limit}});
          store("tight",tight);put("preset",name);
          feedback.textContent=tr`Применён профиль «${name}».`;
          for(const b of grid.children)b.setAttribute("aria-pressed",String(b===pick));
          changed?.();
        }catch(error){feedback.textContent=errorText(error);}
        finally{pick.disabled=false;}
      },"ms-preset");
      pick.append(node("strong","",name),node("span","",tr("Запросы Codex: ")+({smart:tr("Умный"),standard:tr("Стандартный"),clean:tr("Чистый")})[mode]),
        node("span","",tr`Сжатие чата при ${limit}%`),
        node("span","",brief?tr("Навыки Claude коротко"):tr("Навыки Claude полностью")),node("span","",helper?tr("Субагенты Claude на Haiku"):tr("Субагенты как главный агент")),node("span","",tight?tr("Карточки компактные"):tr("Карточки просторные")));
      pick.setAttribute("aria-pressed",String(get("preset","")===name));grid.append(pick);
    }
    const card=bbCard(tr("Профили работы"),grid,feedback);
    card.classList.add("ms-profiles");
    return card;
  }
  window.addEventListener("DOMContentLoaded",()=>{
    tabs=node("nav","ms-tabs");tabs.setAttribute("aria-label",tr("Открытые чаты"));
    document.querySelector("main.conversation .conversation-header").after(tabs);
    new ResizeObserver(reveal).observe(tabs);
    apply();
  },{once:true});
  return {sync,lookCard,profilesCard};
})();
