"use strict";
function packageFeatures(plugin) {
  const result=[];
  if(plugin.prompts?.length) result.push(tr("Шаблоны"));
  if(plugin.panels?.length) result.push(tr("Панели"));
  if(plugin.commands?.length) result.push(tr("Команды"));
  if(plugin.code || plugin.code_source) result.push(tr("Код"));
  return result;
}
function packageStatus(installed,catalog,plugin) {
  if(!installed) return tr("Установить");
  if(installed.catalog_id!==catalog.id) return tr("Другой каталог");
  const old=installed.plugin.version.split(".").map(Number);
  const delta=plugin.version.split(".").map((x,i)=>Number(x)-old[i]).find(x=>x!==0);
  return delta>0 ? tr("Обновить") : installed.enabled ? tr("Установлено") : tr("Отключено");
}
function marketMatches(plugin,query,category,installed) {
  if(category===tr("Установленные") && !installed) return false;
  if(category && category!==tr("Установленные") && !packageFeatures(plugin).includes(category)) return false;
  const text=[plugin.name,plugin.id,plugin.description,...(plugin.prompts||[]).map(x=>x.title),
    ...(plugin.commands||[]).map(x=>x.title),...(plugin.panels||[]).map(x=>x.title)].join(" ").toLowerCase();
  return query.toLowerCase().trim().split(/\s+/).every(word=>text.includes(word));
}
function skillFile(text,fallback) {
  if(text.includes("\0") || new TextEncoder().encode(text).length>32768) throw Error(tr("Выберите текстовый файл до 32 КиБ."));
  const clean=text.replace(/^\uFEFF/,"").replace(/\r\n/g,"\n").trim();
  const header=clean.match(/^---\n([\s\S]*?)\n---(?:\n|$)/);
  if(clean.startsWith("---\n")&&!header) throw Error(tr("Проверьте заголовок SKILL.md."));
  const title=header?.[1].match(/^name:\s*(.+)$/m)?.[1]?.trim().replace(/^["']|["']$/g,"")||fallback;
  const body=clean.slice(header?.[0].length||0).trim();
  if(!body || body.length>32000 || title.length>120) throw Error(tr("Проверьте название и инструкции навыка."));
  return {title,text:body};
}

async function renderMarket(page) {
  const tabs=node("div","market-tabs");
  const content=node("div","market-content");
  page.append(tabs,content);
  const views=[
    [tr("Установленные"),target=>renderExtensionsSettings(target,false,()=>show(1))],
    [tr("Каталог Mecode"),target=>renderExtensionsSettings(target,true)]
  ];
  async function show(index) {
    for(const [i,el] of [...tabs.children].entries()) el.setAttribute("aria-pressed",String(index===i));
    const host=node("div","market-view");
    content.replaceChildren(host);
    showError("settings-error",null);
    try { await views[index][1](host); }
    catch(error) { if(host.isConnected) showError("settings-error",error); }
  }
  views.forEach(([label],i)=>tabs.append(settingsButton(label,()=>void show(i),"bb-button")));
  await show(0);
}

function marketFilters(page,draw) {
  const controls=node("div","market-filters");
  const search=node("input","bb-input");
  search.type="search";
  search.placeholder=tr("Поиск по названию и возможностям");
  search.setAttribute("aria-label",tr("Поиск расширений"));
  const category=settingsSelect([["",tr("Все категории")],...[tr("Шаблоны"),tr("Панели"),tr("Команды"),tr("Код"),tr("Установленные")].map(x=>[x,x])],"");
  category.setAttribute("aria-label",tr("Категория"));
  search.oninput=category.onchange=draw;
  controls.append(search,category);
  page.append(controls);
  return (plugin,installed)=>marketMatches(plugin,search.value,category.value,installed);
}

function skillImport(page,edit) {
  const file=node("input");
  file.type="file";
  file.accept=".md";
  file.hidden=true;
  const info=node("p","settings-note",tr("Импортируйте SKILL.md из папки Claude Code или Codex либо напишите инструкции ниже. Проверьте текст перед сохранением. Скрипты и соседние файлы не импортируются."));
  const button=settingsButton(tr("Импортировать SKILL.md"),()=>file.click(),"bb-button");
  file.onchange=async()=>{
    const chosen=file.files[0];
    file.value="";
    if(!chosen) return;
    try {
      if(chosen.size>32768 || !/\.md$/i.test(chosen.name)) throw Error(tr("Выберите Markdown до 32 КиБ."));
      const record=skillFile(new TextDecoder("utf-8",{fatal:true}).decode(await chosen.arrayBuffer()),chosen.name.slice(0,-3));
      edit(record);
      info.textContent=tr`Проверьте «${record.title}» и нажмите «Сохранить». Навык будет доступен через + в чате.`;
      showError("settings-error",null);
    } catch(e) {showError("settings-error",e);}
  };
  page.append(info,button,file);
}

function serverAccess(server) {
  if(server.disabled) return tr("Отключён для всех агентов");
  if(server.cli_agents) return tr("Новые сессии · ACP, Claude Code, Codex")+(server.freehand?", FreeHand":"");
  return tr("Новые сессии · ")+(server.freehand?tr("ACP и FreeHand"):tr("только ACP"));
}
function addMcpCheck(card,actions,server) {
  const status=node("p","settings-note",serverAccess(server));
  const tools=node("p","market-tools");
  tools.setAttribute("role","status");
  const check=settingsButton(tr("Проверить связь"),async()=>{
    const launch=[server.command,...server.args].join(" ");
    check.disabled=true;
    try {
      if(!await confirmChatAction(tr("Запустить MCP-сервер?"),launch+tr("\nПрограмма получит свои настройки и переменные среды. Mecode запросит список инструментов без их вызова."),tr("Проверить"))) return;
      tools.textContent=tr("Ожидаю ответ MCP…");
      const result=await settingInvoke("check_mcp_server",{id:server.id,command:server.command,args:server.args});
      tools.textContent=tr("На связи · ")+result.names.length+(result.more?"+":"")+tr(" инструментов")+(result.names.length?"\n"+result.names.join(" · "):"");
    } catch(e) { tools.textContent=errorText(e); }
    finally {check.disabled=!!server.disabled;}
  },"bb-button");
  check.disabled=!!server.disabled;
  const allow=settingsButton(server.freehand?tr("Отключить FreeHand"):tr("Разрешить FreeHand"),async()=>{
    if(!server.freehand && !await confirmChatAction(tr("Открыть доступ FreeHand?"),server.name+tr(" · инструменты появятся в новых сессиях FreeHand."),tr("Разрешить")))return;
    allow.disabled=true;
    try {
      await saveCoreSettings({mcp_servers:{servers:{[server.id]:{freehand:!server.freehand}}}});
      server.freehand=!server.freehand;
      status.textContent=serverAccess(server);
      allow.textContent=server.freehand?tr("Отключить FreeHand"):tr("Разрешить FreeHand");
    } catch(e) { tools.textContent=errorText(e); }
    finally { allow.disabled=false; }
  },"bb-button");
  allow.disabled=!!server.disabled;
  const label=()=>server.cli_agents?tr("Отключить Claude и Codex"):tr("Разрешить Claude и Codex");
  const cli=settingsButton(label(),async()=>{
    if(!server.cli_agents && !await confirmChatAction(tr("Разрешить Claude Code и Codex запускать сервер?"),[server.command,...server.args].join(" ")+tr("\nДоступ действует во всех проектах. Разрешайте только доверенные команды."),tr("Разрешить")))return;
    cli.disabled=true;
    try {
      await saveCoreSettings({mcp_servers:{servers:{[server.id]:{cli_agents:!server.cli_agents}}}});
      server.cli_agents=!server.cli_agents;
      status.textContent=serverAccess(server);
      cli.textContent=label();
    } catch(e) { tools.textContent=errorText(e); }
    finally { cli.disabled=false; }
  },"bb-button");
  cli.disabled=!!server.disabled;
  actions.append(check,cli,allow);
  card.append(status,tools);
}
