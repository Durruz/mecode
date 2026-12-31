"use strict";

const modelServices = [
  ["Ollama", "http://127.0.0.1:11434/v1", "ollama"],
  ["LM Studio", "http://127.0.0.1:1234/v1", "lmstudio"],
  ["llama.cpp", "http://127.0.0.1:8080/v1", "llama"],
  ["vLLM", "http://127.0.0.1:8000/v1", "vllm"],
  ["DeepSeek", "https://api.deepseek.com/v1", "deepseek"],
  ["Gemini", "https://generativelanguage.googleapis.com/v1beta/openai", "gemini"],
  ["OpenRouter", "https://openrouter.ai/api/v1", "openrouter"],
  ["CCode", "https://api.ccode.si", "ccode"],
  ["OpenAI", "https://api.openai.com/v1", "openai"],
  [tr("Свой сервер"), "", "model"]
];

function connectionAlias(base, entries) {
  const aliases = new Set(entries.filter(p=>!p.archived).map(p=>p.alias));
  let candidate=base;
  for(let n=2;aliases.has(candidate);n++) candidate=base+"_"+n;
  return candidate;
}

function connectionModels(first, available) {
  const model=first.trim();
  if(!model) throw Error(tr("Выберите модель из каталога или введите ID вручную."));
  return [...new Set([model,...available])].slice(0,2048);
}

function connectionEndpoint(raw, override = "") {
  const pending = { format: override, base: raw.trim() };
  let url;
  try { url = new URL(pending.base); } catch { return pending; }
  if (!["http:", "https:"].includes(url.protocol) || url.username || url.password || url.search || url.hash) return pending;

  const path = url.pathname.replace(/\/+$/, "");
  const messages = /\/v1\/messages(?:\/count_tokens)?$/;
  const completions = /\/chat\/completions$/;
  const anthropicHost = ["api.anthropic.com", "api.ccode.si", "ccode.si"].includes(url.hostname);
  const cloudBase = url.hostname === "api.cerebras.ai" ? "/v1" :
    modelServices.slice(4, -1).map(([, value]) => new URL(value))
      .find(endpoint => endpoint.origin === url.origin)?.pathname;
  const localPreset = modelServices.slice(0, 4)
    .map(([, value]) => new URL(value)).some(endpoint => endpoint.origin === url.origin);
  const detected = messages.test(path) ? "anthropic" : completions.test(path) ? "openai" :
    anthropicHost || /\/anthropic(?:\/v1)?$/.test(path) ? "anthropic" :
    cloudBase || localPreset ? "openai" : "";
  const format = override || detected;
  let basePath = path.replace(messages, "").replace(completions, "");
  if (format === "openai" && !basePath) basePath = cloudBase || (localPreset ? "/v1" : "");
  return { format, base: url.origin + basePath };
}

async function renderConnections(page,localOnly=false) {
  const config=await request("/api/settings");
  const profiles=config.acp_profiles?.entries || {};
  const saved=Object.entries(profiles).filter(([,p])=>p.chat_api || (!localOnly && p.claude_api));
  const el=(tag,cls,text)=>node(tag,cls,text);
  const button=(label,fn)=>settingsButton(label,fn,"bb-button");
  const hint=text=>el("p","cx-note",text);
  const list=el("div","cx-list"),editor=el("div","cx-editor");
  const heading=el("div","cx-line cx-heading");
  const links=el("div","cx-actions");
  if(!localOnly) links.append(button(tr("Открыть локальные сервисы"),openServiceWindow));
  links.append(button(tr("Добавить"),()=>show()));
  heading.append(el("h4","",tr("Мои подключения · ")+saved.length),links);
  page.append(heading,list,editor);
  for (const [id,p] of saved) {
    const row=el("div","cx-line cx-saved");
    const info=el("div","cx-info");
    const api=p.chat_api || p.claude_api;
    const protocol=p.chat_api?"OpenAI Chat Completions":"Anthropic Messages";
    info.append(el("strong","",p.name+" · @"+p.alias),hint(protocol+" · "+(api.model || api.models?.[0] || "")+" · "+api.base_url));
    // Предел запросов есть у платных сервисов, в окне локальных серверов он не нужен.
    const pace=localOnly||!globalThis.paceSummary?"":paceSummary(id,profiles);
    if(pace)info.append(hint(pace));
    const state=el("span","cx-state",p.archived?tr("Отключён"):tr("Включён"));
    state.classList.toggle("enabled",!p.archived);
    const toggle=button(p.archived?tr("Включить"):tr("Отключить"),async()=>{
      toggle.disabled=true;
      try {
        await saveCoreSettings({acp_profiles:{entries:{[id]:{archived:!p.archived}}}});
        await loadAcpProfiles();
        if (page.isConnected) await openSettingsSection("connections");
      } catch(e) {showError("settings-error",e);toggle.disabled=false;}
    });
    const removeProfile=button(tr("Удалить"),async()=>{
      const description=tr("Будут удалены настройки подключения и сохранённый ключ. История чатов останется. В чатах с этим получателем нужно будет выбрать другого агента.");
      if(!await confirmChatAction(tr`Удалить подключение «${p.name}»?`,description,tr("Удалить")))return;
      removeProfile.disabled=toggle.disabled=true;
      try {
        await settingInvoke("delete_connection",{id});
        await loadAcpProfiles();
        if(page.isConnected)await openSettingsSection("connections");
      } catch(e) {
        showError("settings-error",e);
        removeProfile.disabled=toggle.disabled=false;
      }
    });
    removeProfile.classList.add("cx-delete");
    removeProfile.setAttribute("aria-label",tr("Удалить подключение ")+p.name);
    const actions=el("div","cx-actions");
    actions.append(button(tr("Настроить"),()=>show(id)),toggle,removeProfile);
    row.append(info,state,actions);
    list.append(row);
  }
  if(localOnly)page.configureServer=(index,url,modelId)=>{show();page.onpreset({index,url,modelId});};
  if (!saved.length) show();
  page.append(hint(tr("Режим работы подключения выбирается в разрешениях модели в чате. Для работы инструментов нужны Python 3.10+ и Git Bash. При выборе локального профиля упоминания @агентов в чате не переключают получателя.")));
  if(localOnly)return;
  page.append(bbCard(tr("Другие подключения"),
    bbRow(tr("Codex и Claude Code"),tr("Штатные модели и разрешения"),prefsLink(tr("Провайдеры"),"providers")),
    bbRow("FreeHand",tr("Встроенный агент"),prefsLink(tr("Настроить"),"experiments")),
    bbRow("ACP",tr("Внешние агенты и инструменты"),prefsLink(tr("ACP и MCP"),"acp-agent"))));

  function show(id=null) {
    const prior=profiles[id], api=prior?.chat_api;
    if(prior?.claude_api){
      editor.replaceChildren(editClaudeApiProfile(id,prior,"connections"),paceCard(id,profiles,()=>openSettingsSection("connections")));
      editor.scrollIntoView({block:"start"});
      return;
    }
    const unified=!localOnly && !prior;
    const card=el("section","cx-card");
    const title=el("div","cx-line");
    title.append(el("strong","",prior?tr("Настройка · ")+prior.name:tr("Новое подключение")));
    if(saved.length) title.append(button(tr("Закрыть"),()=>editor.replaceChildren()));
    const presets=el("div","cx-presets");
    const form=el("fieldset","cx-fields");
    const input=(label,placeholder,type="text")=>{
      const control=el("input","bb-input");
      control.type=type;
      control.autocomplete="off";
      control.placeholder=placeholder;
      control.setAttribute("aria-label",label);
      return control;
    };
    const name=input(tr("Название"),tr("Имя в чате")), alias=input(tr("Упоминание"),tr("Без @"));
    name.maxLength=100;
    alias.maxLength=32;
    alias.pattern="[a-z][a-z0-9_]{0,31}";
    const base=input(tr("Базовый URL"),"https://example.org/v1","url");
    base.readOnly=!!prior;
    const key=input(tr("API-ключ"),api?.keyed?tr("Ключ сохранён. Введите новый для замены"):tr("Для локального сервера обычно не нужен"),"password");
    key.autocomplete="new-password";
    const generation=el("details","cx-generation");
    const enabled=el("input");enabled.type="checkbox";
    enabled.checked=!!api?.generation;
    const generationLabel=el("label","cx-forget");
    generationLabel.append(enabled,document.createTextNode(tr("Передавать параметры серверу")));
    const options=el("div","cx-pair");
    function number(label,min,max,value,step=1){
      const field=input(label,"","number");
      Object.assign(field,{min,max,value,step,required:true,disabled:!enabled.checked});
      options.append(settingsField(label,field));
      return field;
    }
    const temp=number(tr("Температура"),0,2,(api?.generation?.temperature_percent??70)/100,0.01);
    const top=number("Top P",0.01,1,(api?.generation?.top_p_percent??95)/100,0.01);
    const limit=number(tr("Лимит токенов ответа"),1,131072,api?.generation?.max_tokens??2048);
    enabled.onchange=()=>{for(const f of [temp,top,limit])f.disabled=!enabled.checked;};
    generation.append(el("summary","",tr("Параметры генерации")),generationLabel,options,hint(tr("Если выключено, используются настройки сервера. Проверочный запрос выполняется без этих параметров.")));
    const pace=localOnly?null:paceFields(id,profiles,()=>base.value.trim());
    const remove=el("input");remove.type="checkbox";
    const forget=el("label","cx-forget");
    forget.append(remove,document.createTextNode(tr("Удалить сохранённый ключ при сохранении")));
    remove.onchange=()=>{key.value="";key.disabled=remove.checked;};
    const model=input(tr("Модель по умолчанию"),tr("Введите ID модели или загрузите каталог"));
    const result=el("div","cx-catalog");
    let available=api?.models.slice() || [];
    const badge=el("span","cx-note");
    const status=el("p","cx-status");
    status.setAttribute("role","status");
    function report(text,error=false){
      status.classList.toggle("failed",error);
      status.textContent=text;
    }
    function drawCatalog(){
      const q=model.value.trim().toLowerCase();
      const items=!q || available.includes(model.value) ? available : available.filter(m=>m.toLowerCase().includes(q));
      result.replaceChildren();
      badge.textContent=available.length?tr("В каталоге · ")+available.length:"";
      for(const value of items.slice(0,100)){
        const option=button(value,()=>{model.value=value;drawCatalog();report("");});
        option.title=value;
        option.setAttribute("aria-pressed",String(model.value===value));
        result.append(option);
      }
      if(items.length>100) result.append(hint(tr("Уточните поиск в поле модели. Показаны первые 100.")));
    }
    function resetCatalog(){
      available=[];model.value="";drawCatalog();report("");
    }
    const ports=el("div","cx-ports");
    for(let port=8080;port<=8084;port++){
      ports.append(button(String(port),()=>{
        base.value="http://127.0.0.1:"+port+"/v1";
        key.value="";
        resetCatalog();
        markPort();
        syncFormat();
      }));
    }
    function markPort(){
      for(const entry of ports.children)entry.setAttribute("aria-pressed",String(base.value==="http://127.0.0.1:"+entry.textContent+"/v1"));
    }
    function choose(index){
      const [service,url,tag]=modelServices[index];
      name.value=service;
      alias.value=connectionAlias(tag,Object.values(profiles));
      base.value=url;
      ports.hidden=tag!=="llama";
      markPort();
      key.value="";
      resetCatalog();
      for(const entry of presets.children) entry.setAttribute("aria-pressed",String(+entry.dataset.preset===index));
      if(unified){
        format.value="auto";
        syncFormat();
      }
    }
    const format=el("select","bb-input");
    const formats={auto:tr("Автоматически"),openai:"OpenAI Chat Completions",anthropic:"Anthropic Messages"};
    for(const [value,label] of Object.entries(formats)){
      const option=el("option","",label);
      option.value=value;
      format.append(option);
    }
    const formatStatus=hint("");
    formatStatus.setAttribute("role","status");
    const anthropic=el("div","");
    let anthropicBase, effective;
    function syncFormat(){
      if(!unified)return;
      pace?.paint();
      const auto=format.value==="auto";
      const endpoint=connectionEndpoint(base.value,auto?"":format.value);
      effective=endpoint.format;
      form.hidden=effective!=="openai";
      anthropic.hidden=effective!=="anthropic";
      formatStatus.textContent=effective
        ? (effective==="openai"?"OpenAI Chat Completions":tr("Anthropic Messages · агент Claude Code с инструментами"))
        : tr("Вставьте URL. Если формат по адресу не определяется, выберите его вручную.");
      const nextAnthropicBase=effective==="anthropic"?endpoint.base:undefined;
      if(anthropicBase!==nextAnthropicBase){
        anthropicBase=nextAnthropicBase;
        anthropic.replaceChildren();
        if(anthropicBase){
          // CCode настраивается автоматически вместе с обходом: остаётся вставить только ключ.
          const host=new URL(anthropicBase).hostname;
          const preset=host==="ccode.si"||host==="api.ccode.si"
            ?{name:name.value.trim()||"CCode",alias:alias.value.trim()||"ccode"}:undefined;
          const card=createClaudeApiProfile("connections",anthropicBase,preset,Boolean(preset));
          anthropic.append(card);
          if(preset) card.querySelector('input[type="password"]')?.focus();
        }
      }
    }
    format.onchange=syncFormat;
    if(localOnly)page.onpreset=({index,url,modelId})=>{
      if(prior||busy)return;
      choose(index);
      base.value=url;
      model.value=modelId||"";
      markPort();
      load.focus();
    };
    if(api){
      name.value=prior.name;alias.value=prior.alias;base.value=api.base_url;model.value=available[0];
      drawCatalog();
    }else{
      (localOnly?modelServices.slice(0,4):modelServices).forEach(([label],i)=>{
        const tab=button(label,()=>choose(i));
        tab.dataset.preset=i;
        presets.append(tab);
      });
      if(unified) syncFormat();
      else choose(0);
    }
    base.oninput=()=>{
      markPort();
      key.value="";
      resetCatalog();
      for(const entry of presets.children) entry.setAttribute("aria-pressed",String(!ports.hidden ? modelServices[+entry.dataset.preset][2]==="llama" : modelServices[+entry.dataset.preset][1]===base.value.trim()));
      syncFormat();
    };
    model.oninput=()=>{drawCatalog();report("");};
    key.oninput=()=>report("");
    function args(){
      if(!base.value.trim()||!base.reportValidity())throw Error(tr("Укажите базовый URL API."));
      if(localOnly && !["localhost","127.0.0.1","[::1]"].includes(new URL(base.value.trim()).hostname))throw Error(tr("Здесь доступны только локальные адреса. Для удалённого сервера используйте настройки подключений."));
      const baseUrl=unified?connectionEndpoint(base.value,"openai").base:base.value.trim();
      return {id,baseUrl,key:key.value.trim()||null};
    }
    let busy=false;
    const task=async fn=>{
      if(busy)return;
      busy=true;
      if(unified)controls.disabled=true;
      showError("settings-error",null);
      try {await fn();}
      catch(e){report(errorText(e),true);}
      finally{if(unified)controls.disabled=false;form.disabled=false;busy=false;}
    };
    const load=button(tr("Загрузить модели"),()=>task(async()=>{
      if(remove.checked)throw Error(tr("Сначала сохраните удаление ключа."));
      const data=args();
      form.disabled=true;
      report(tr("Загружаю список моделей…"));
      const models=await settingInvoke("chat_catalog",data);
      available=models;
      if(!available.includes(model.value))model.value=available[0];
      drawCatalog();
      report(tr("Каталог получен. Для проверки ответа нажмите «Проверить модель»."));
    }));
    const probe=button(tr("Проверить модель"),()=>task(async()=>{
      if(remove.checked)throw Error(tr("Сначала сохраните удаление ключа."));
      const data=args();
      const selected=connectionModels(model.value,[])[0];
      if(!await confirmChatAction(tr("Проверить модель?"),selected+" · "+data.baseUrl+tr("\nСервер получит два тестовых запроса без истории чата. Инструменты не запускаются. Возможен расход токенов."),tr("Отправить")))return;
      form.disabled=true;
      report(tr("Жду ответа модели…"));
      report(await settingInvoke("chat_probe", { ...data, model: selected }));
    }));
    const save=settingsButton(tr("Сохранить профиль"),()=>task(async()=>{
      const data=args();
      if(!name.value.trim()||!alias.value.trim()||!alias.reportValidity())throw Error(tr("Укажите название и псевдоним строчными латинскими буквами без @."));
      const models=connectionModels(model.value,available);
      if(remove.checked && !await confirmChatAction(tr("Удалить ключ?"),tr("Профиль сохранится без ключа. Для повторного подключения его нужно будет ввести заново."),tr("Удалить")))return;
      if(enabled.checked && ![temp,top,limit].every(f=>f.reportValidity()) || pace && !pace.valid())return;
      const params=enabled.checked?{temperature_percent:Math.round(temp.valueAsNumber*100),top_p_percent:Math.round(top.valueAsNumber*100),max_tokens:limit.valueAsNumber}:null;
      form.disabled=true;
      const savedId=await settingInvoke("chat_save",{connection:{
        id,name:name.value.trim(),alias:alias.value.trim(),base_url:data.baseUrl,
        models,generation:params,key:data.key,remove_key:remove.checked
      }});
      key.value="";
      if(!savedId)return;
      if(pace)await savePace(savedId,pace.value(),prior?.pace);
      try {await loadAcpProfiles();} catch {report(tr("Профиль сохранён. Откройте настройки заново для обновления списка."));return;}
      if(page.isConnected)await openSettingsSection("connections");
    }),"send");
    const actions=el("div","cx-submit");
    actions.append(save,probe);
    const pair=el("div","cx-pair");
    pair.append(settingsField(tr("Название"),name),settingsField(tr("Упоминание"),alias));
    const tools=el("div","cx-line");
    tools.append(load,badge);
    const controls=el("fieldset","cx-fields");
    if(unified){
      controls.append(presets,settingsField(tr("Базовый URL"),base),ports,settingsField(tr("Формат API"),format),formatStatus);
      ports.hidden=true;
      base.placeholder="https://api.cerebras.ai/v1";
      name.value=tr("Свой сервер");
      alias.value=connectionAlias("model",Object.values(profiles));
    }else{
      if(!prior)form.append(presets);
      form.append(settingsField(tr("Базовый URL"),base));
      if(!prior)form.append(ports);
    }
    form.append(pair, hint(tr("Доступ к проекту выбирается в чате под полем ввода. По умолчанию — «Только текст». Для чтения и правок нужна модель с поддержкой вызова инструментов.")));
    form.append(
      hint(prior?tr("Для смены адреса создайте новое подключение."):tr("Укажите адрес до /chat/completions. Локальные серверы можно запустить во вкладке «Серверы».")),
      settingsField(tr("API-ключ"),key),hint(globalThis.MECODE_OS === "linux"
        ? tr("Для сохранения ключа нужна системная связка ключей и secret-tool. В конфигурацию ключ не записывается.")
        : tr("Ключ хранится в диспетчере учётных данных Windows. В конфигурацию он не записывается.")));
    if(api?.keyed)form.append(forget);
    form.append(tools,settingsField(tr("Модель по умолчанию"),model),result,generation);
    if(pace)form.append(pace.node);
    form.append(status,actions);
    card.append(title);
    if(unified)card.append(controls);
    card.append(form);
    if(unified)card.append(anthropic);
    editor.replaceChildren(card);
    if(saved.length)card.scrollIntoView({block:"start"});
  }
}
