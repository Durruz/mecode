"use strict";

function projectConversation(id) {
  return [...(history.get(id)?.values() || [])].filter(m => m.kind === "chat" && m.text && m.author !== "system")
    .sort((a,b) => b.seq - a.seq);
}
function projectSuggestions(id, notes) {
  const known = new Set(notes.map(note=>note.text.toLowerCase()));
  const result=[];
  for (const msg of projectConversation(id).slice(0,60)) {
    for (const line of msg.text.split("\n")) {
      const text = line.replace(/^[-*#\s]+/, "").trim();
      if (text.length<16 || text.length>400 || !/^(?:решение|договорились|решили|исправлен|причина|важно|запомни|используем|предпочитаю|сборка|тесты|(?:fix(?:ed)?|decision|decided|agreed|cause|important|remember|we (?:use|prefer|decided)|build|tests?)\b)/iu.test(text)) continue;
      if (known.has(text.toLowerCase()) || /password|token|secret|пароль|api.?key/i.test(text)) continue;
      result.push({...msg,text});known.add(text.toLowerCase());
      if (result.length>=4) return result;
    }
  }
  return result;
}
function memoryButton(label, fn, primary=false) {
  return settingsButton(label, fn, primary ? "send" : "setup-action");
}
function brainDialog(title) {
  const dlg=node("dialog", "brain");dlg.setAttribute("aria-label",title);
  const head=node("div", "brain-head");
  head.append(node("h2","", title),closeButton(()=>dlg.close()));
  dlg.append(head);document.body.append(dlg);dlg.addEventListener("close",()=>dlg.remove(),{once:true});dlg.showModal();return dlg;
}
function openProjectMemory(roomId=activeId,message=null) {
  if (!rooms.has(roomId)) {showError("inline-error", tr("Откройте чат проекта."));return;}
  closeComposerPopover();
  const dlg=brainDialog(tr("Память проекта"));dlg.id="brain-dialog";
  const tabs=node("div","brain-tabs"), body=node("section","brain-body"), error=node("p","inline-error");error.setAttribute("role","alert");
  dlg.append(node("p","brain-scope",rooms.get(roomId).workspace), tabs, error,body);
  const tabNames=[tr("Заметки"), tr("Карта"), tr("Контекст")];
  let tab=0, state, generation=0, map, saving=false;
  const action=(label,fn,strong=false)=>memoryButton(label,async ev=>{
    if(saving)return;
    error.textContent="";
    try{await fn(ev);}catch(e){error.textContent=errorText(e);}
  },strong);
  const hint=text=>node("p","setup-note",text);
  const tools=(...items)=>{const box=node("div","brain-actions");box.append(...items);return box;};
  const query = () => roomId===activeId ? draft.value : drafts.get(roomId)||"";
  async function load() {
    const revision=++generation;
    const value=await settingInvoke("project_memory",{roomId,query:query()});
    if(revision!==generation || !dlg.open)return;
    state=value;
    if(message){ const source=message;message=null;edit(null,source.text,source.seq); }
    else render();
  }
  async function save(old, text, pinned, source=null, id=null) {
    saving=true;
    try {
      await settingInvoke("update_project_note", {change:{roomId,scope:state.scope, id:old?.id || id || crypto.randomUUID(),
        expected:old?.text??null,text,pinned,source:old?.source_seq??source}});
      tab=0;await load();
    } finally {saving=false;}
  }
  function edit(note=null, initial="", seq=null, id=null) {
    ++generation;body.replaceChildren();tabs.hidden=true;
    const input=node("textarea","brain-text");input.rows=8;input.value=initial;input.placeholder=tr("Решение, команда сборки или правило проекта…");
    const pin=node("input");pin.type="checkbox";pin.checked=!!note?.pinned;
    const label=node("label","brain-pin");label.append(pin,node("span","",tr("Закрепить · повышенный приоритет в контексте")));
    const size=node("span","brain-size");
    const submit=action(tr("Сохранить"),()=>save(note,input.value.trim(),pin.checked,seq,id),true);
    function update(){const n=Array.from(input.value.trim()).length;size.textContent=`${n} / 2000`;submit.disabled=!n||n>2000;}
    input.addEventListener("input",update);update();
    body.append(node("h3","",note?tr("Изменить заметку"):tr("Новая заметка")),hint(tr("Эти данные могут попасть в запросы ко всем агентам в этой папке и её подпапках. Оставьте только нужное, без ключей и паролей.")),input,label,tools(size,action(tr("Отмена"),render),submit));input.focus();
  }
  function notesPage(){
    const search=node("input");search.type="search";search.placeholder=tr("Поиск в памяти");
    const rows=node("div","brain-list");
    body.append(tools(search,action(tr("+ Заметка"),()=>edit(),true)),rows);
    function filter(){
      const term=search.value.toLowerCase().trim();rows.replaceChildren();
      const filtered = state.notes.filter(n=>n.text.toLowerCase().includes(term)).sort((a,b)=>Number(!!b.pinned)-Number(!!a.pinned)||(b.updated||"").localeCompare(a.updated||""));
      if(!filtered.length)rows.append(hint(term?tr("Нет совпадений."):tr("Нет локальных заметок. Нажмите «Запомнить» под сообщением или добавьте карту проекта.")));
      for(const note of filtered){
        const box=node("article","brain-card");
        const meta=[note.pinned?tr("★ Закреплено"):"",note.source_seq?tr`Реплика №${note.source_seq}`:"",note.updated?new Date(note.updated).toLocaleDateString(uiLocale):""].filter(Boolean).join(" · ");
        if(meta)box.append(node("small","",meta));
        box.append(node("p","",note.text),tools(action(note.pinned?tr("Открепить"):tr("Закрепить"),()=>save(note,note.text,!note.pinned)),action(tr("Изменить"),()=>edit(note,note.text)),action(tr("Удалить"),async()=>{
          if(await confirmChatAction(tr("Удалить заметку?"),tr("Она не попадёт в новые запросы. Прошлые сообщения и история сессий сохранятся."),tr("Удалить")))await save(note,null,false);
        })));rows.append(box);
      }
      if(term)return;
      const inherited=state.all.length-state.notes.length;
      if(inherited)rows.append(hint(tr`Из родительских папок: ${inherited}. Они видны в «Контексте» и редактируются в исходном проекте.`));
      const suggestions=projectSuggestions(roomId,state.all);
      if(suggestions.length)rows.append(node("h3","",tr("Предложения из чата")));
      for(const msg of suggestions) rows.append(tools(node("span","",msg.text),action(tr("Запомнить"),()=>edit(null,msg.text,msg.seq))));
    }
    search.addEventListener("input",filter);filter();
  }
  async function mapPage(revision){
    body.append(hint(tr("Локальная карта по именам файлов и манифестам. Не запускает код. До сохранения не отправляется агентам.")));
    const wait=hint(tr("Собираем карту…"));body.append(wait);
    if(!map)map=await settingInvoke("project_map",{roomId});
    if(!dlg.open || revision!==generation)return;
    wait.remove();
    const existing=state.notes.find(n=>n.id==="mecode-project-map");
    const card=node("article","brain-card");
    for(const line of map.text.split("\n"))card.append(node("p","",line));
    body.append(card,tools(action(tr("Пересобрать"),()=>{map=null;render();}),action(existing?tr("Обновить заметку…"):tr("Сохранить в память…"),()=>edit(existing,map.text,null,"mecode-project-map"),true)));
  }
  function contextPage(){
    const bar=node("progress");bar.max=state.budget;bar.value=state.used;
    const amount=node("input");amount.type="number";amount.min="1";amount.max="100000";amount.value=state.budget;
    body.append(node("h3","",tr`Выбрано ${state.selected.length} из ${state.all.length} · ${state.used} / ${state.budget} символов`),bar,
      hint(tr("Предпросмотр заметок по текущему черновику. Сначала закреплённые, затем совпадения по словам и свежие записи. Записи, которые не помещаются целиком, пропускаются.")),
      tools(settingsField(tr("Бюджет на ход · для всех проектов"),amount),action(tr("Применить"),async()=>{
        const value=Number(amount.value);if(!Number.isInteger(value)||value<1||value>100000)throw Error(tr("Укажите от 1 до 100 000 символов."));
        await saveCoreSettings({memory_budget_chars:value});await load();
      })));
    for(const note of [...state.selected,...state.all.filter(n=>!state.selected.some(s=>s.id===n.id && s.text===n.text))]){
      const box=node("article","brain-card");const picked=state.selected.includes(note);
      box.append(node("small","",picked?tr("✓ В контексте"):tr("Пропущено по бюджету")),node("p","",note.text));body.append(box);
    }
  }
  function render(){
    const revision=++generation;tabs.hidden=false;
    tabs.replaceChildren(...tabNames.map((name,i)=>{const b=action(name,()=>{tab=i;render();});b.setAttribute("aria-pressed",String(tab===i));return b;}));
    body.replaceChildren();body.scrollTop=0;
    if(tab===0)notesPage();else if(tab===1)void mapPage(revision).catch(e=>error.textContent=errorText(e));else contextPage();
  }
  void load().catch(e=>error.textContent=errorText(e));
}

function handoffBrief(id, agent) {
  const dlg=brainDialog(tr`Передать задачу · ${names[agent]||agent}`);
  const body=node("section","brain-body");dlg.append(body);
  const recent = projectConversation(id).slice(0,20);
  const task = recent.find(m=>m.author==="user")?.text || "";
  const result = recent.find(m=>m.author!=="user")?.text || "";
  const area=node("textarea","brain-text");area.rows=9;area.maxLength=6000;
  const next = composerForRoom(id)?.input.value ?? drafts.get(id) ?? "";
  area.value=tr`Задача: ${task.slice(0,1300)}\n\nПоследний ответ: ${result.slice(0,2400)}\n\nСледующий шаг: ${next.slice(0,1500)}`;
  const actions=node("div","brain-actions");
  const submit=memoryButton(tr("Только сводку"),()=>dlg.close("brief"),true);
  area.addEventListener("input",()=>submit.disabled=!area.value.trim());
  actions.append(memoryButton(tr("Последняя история"),()=>dlg.close("history")),submit);
  body.append(node("p","setup-note",tr("Новый чат останется в проекте и получит его память. Передайте только отредактированную сводку вместо истории или оставьте недавние сообщения. Исходный чат и его черновик сохранятся.")),area,actions);
  return new Promise(resolve=>dlg.addEventListener("close",()=>resolve(dlg.returnValue==="brief"?area.value.trim():dlg.returnValue==="history"?null:false),{once:true}));
}
async function renderFreehandMcp(page){
  const card=bbCard(tr("Инструменты MCP для FreeHand"));
  const box=card.querySelector(".bb-card-body");page.append(card);
  const servers=await request("/api/mcp/servers");
  box.append(bbRow(tr("Доступ по серверам"), tr("Разрешение действует для всех профилей FreeHand с полным доступом. Инструменты запускаются по запросу модели, без подтверждения каждого действия."),settingsButton(tr("Управление"),()=>openSettingsSection("acp-agent"),"bb-button")));
  if (!servers.length)box.append(bbRow(tr("Нет серверов"), tr("Добавьте Browser Use или Agent Browser через мастер настройки."),settingsButton(tr("Мастер"),()=>openSetupWizard("mcp"),"bb-button")));
  for(const server of servers){
    const check=node("input");check.type="checkbox";check.className="bb-switch";check.checked=!!server.freehand;check.disabled=!!server.disabled;check.setAttribute("aria-label",`FreeHand · ${server.name}`);
    check.addEventListener("change",async()=>{
      const enabled=check.checked;check.disabled=true;
      try {
        if(enabled && !await confirmChatAction(tr("Разрешить MCP в FreeHand?"),tr`${server.name} · ${server.command}. Сервер сможет запускаться от вашего имени в проектах FreeHand с полным доступом. Включайте только доверенные команды.`,tr("Разрешить")))return;
        await saveCoreSettings({mcp_servers:{servers:{[server.id]:{freehand:enabled}}}});server.freehand=enabled;
      }catch(e){showError("settings-error",e);}finally{check.disabled=false;check.checked=!!server.freehand;}
    });
    box.append(bbRow(server.name,server.disabled?tr("Отключён в ACP"):server.command,check));
  }
}
