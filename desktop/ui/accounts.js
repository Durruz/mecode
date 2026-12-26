"use strict";
// Subscription profiles are desktop-only. The native command owns validation,
// login, quota checks and the active CLI home for each provider.
window.cliAccounts = (() => {
  const providers = ["codex", "claude"];
  const labels = {codex:"Codex", claude:"Claude Code"};
  const books = new Map(), pending = new Set(), retry = new Map(), hold = new Set();
  const native = !!window.__TAURI__?.core?.invoke;
  const managed = agent => native && providers.includes(agent);
  const active = book => book?.profiles.find(p => p.id === book.active);
  const button = (text, fn, cls = "ca-button") => settingsButton(text, fn, cls);
  let selected = "codex", timer, noticeTimer;

  const catalogs=new Map();
  function pinned(agent,room) {
    const b=books.get(agent);
    const id=b?.pins?.[room];
    return id&&id!==b.active?b.profiles.find(p=>p.id===id):null;
  }
  function quota(agent,room,fallback) {
    const p=pinned(agent,room);
    return p?{windows:p.windows,updated_at:p.updated,plan:p.plan,account:p.name}:fallback;
  }
  function catalog(agent,room,fallback) {
    const p=pinned(agent,room);
    if(!p)return fallback;
    const key=agent+"/"+p.id;
    const cached=catalogs.get(key);
    if(cached && Date.now()-cached.at<cached.ttl)return cached.items;
    const entry={items:[],at:Date.now(),ttl:600000};
    catalogs.set(key,entry);
    void settingInvoke("cli_accounts",{provider:agent,op:{action:"models",room}}).then(result=>{
      if(result.owner!==p.id || !Array.isArray(result.models)){catalogs.delete(key);return;}
      entry.items=result.models;
      if(pinned(agent,room)?.id===p.id){
        if(activeId===room)renderControls();
        if(modelEdit?.agent===agent)renderModelPicker();
      }
    }).catch(()=>{entry.ttl=15000;});
    return entry.items;
  }
  function notice(text) {
    let box = document.getElementById("ca-notice");
    if (!box) {
      box = node("div");
      box.id = "ca-notice";
      box.setAttribute("role", "status");
      document.body.append(box);
    }
    // A settings dialog is in the top layer. Keep the toast above it, including
    // when the login form has just closed or focus has moved to the browser.
    box.textContent = text;
    box.hidden = false;
    if (box.showPopover) {
      box.setAttribute("popover","manual");
      if(box.matches(":popover-open"))box.hidePopover();
      box.showPopover();
    } else {
      (document.querySelector("dialog[open]") || document.body).append(box);
    }
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => {
      if(box.hidePopover && box.matches(":popover-open"))box.hidePopover();
      box.hidden = true;
    }, 5200);
  }

  // Link data only lives while this particular CLI login is pending.
  const loginLinks=new Map(), signingIn=new Map();
  async function copyLoginLink(url) {
    try {
      if(/Windows/i.test(navigator.userAgent))await settingInvoke("copy_login_link",{url});
      else await navigator.clipboard.writeText(url);
      notice("Ссылка скопирована в буфер обмена");
      return true;
    } catch {
      notice("Не удалось скопировать ссылку. Попробуйте ещё раз.");
      return false;
    }
  }
  async function openLoginLink(url,copied=false) {
    try { await settingInvoke("settings_open_url",{url}); }
    catch {
      notice(copied?"Браузер не открылся. Ссылка скопирована в буфер обмена.":"Не удалось открыть браузер. Повторите попытку в настройках аккаунта.");
    }
  }
  function showLoginTools(agent) {
    const tools=document.querySelector('.ca-page[data-provider="'+agent+'"] .ca-login-tools');
    if(!tools)return;
    const link=loginLinks.get(agent);
    tools.replaceChildren();
    tools.hidden=!link;
    if(link) {
      tools.append(
        button("Открыть в браузере",()=>openLoginLink(link.url)),
        button("Скопировать ссылку",()=>copyLoginLink(link.url))
      );
      tools.scrollIntoView({block:"nearest"});
    }
  }
  async function accountRequest(agent,action,fields) {
    const args={provider:agent,op:{action,...fields}};
    if(action!=="login"&&action!=="system-login")return settingInvoke("cli_accounts",args);
    if(signingIn.has(agent))throw Error("Завершите текущий вход в браузере.");
    const channel=new window.__TAURI__.core.Channel();
    signingIn.set(agent,fields.id);
    let live=true,link,delivery;
    channel.onmessage=payload=>{
      if(!live||link||!payload?.url)return;
      link=payload;
      loginLinks.set(agent,link);
      showLoginTools(agent);
      delivery=copyLoginLink(link.url).then(copied=>{
        if(link.open && live)return openLoginLink(link.url,copied);
      });
    };
    try{
      return await settingInvoke("cli_accounts",{...args,onLogin:channel});
    }finally{
      live=false;
      signingIn.delete(agent);
      if(link && loginLinks.get(agent)===link) {
        loginLinks.delete(agent);
        showLoginTools(agent);
      }
      await delivery;
    }
  }

  async function run(agent, action, fields = {}) {
    const book = await accountRequest(agent,action,fields);
    if (!Array.isArray(book?.profiles)) throw Error("Обновите Mecode для работы с аккаунтами.");
    const previous = books.get(agent);
    if (previous && previous.revision > book.revision) return previous;
    books.set(agent, book);
    const switched = previous && previous.active !== book.active;
    if (switched || action === "auto" || action === "edit" || action === "system-login" || !book.reached) {
      retry.delete(agent);
      hold.delete(agent);
    }
    if (action === "login" || action === "refresh") retry.delete(agent);
    if (action === "select" && book.reached) hold.add(agent);
    const system = action==="system-login";
    if(["login","pin","remove","system-login"].includes(action))catalogs.clear();
    if(action==="pin"||action==="remove"||system||(!previous&&book.pins?.[activeId]))renderControls();
    if (switched || (system && book.active==="main")) {
      modelCatalog = null;
      modelCatalogLoadedAt = 0;
      catalogRequest = null;
      const picker = modelEdit?.agent === agent ? modelEdit : null;
      if (picker) renderModelPicker();
      void loadModels().then(() => {
        if (picker && modelEdit === picker) renderModelPicker();
      }).catch(() => {});
      failedLimitProviders.delete(agent);
      if (quotas) delete quotas[agent];
    }
    if (switched) {
      const before=active(previous);
      const exhausted=(before.windows||[]).filter(w=>["5h","7d"].includes(w.id) && 100-w.used_percent<=(w.id==="5h"?before.hours:before.week));
      const reason=action==="check" ? "порог "+(exhausted.map(w=>w.id==="5h"?"5 ч":"недели").join(" и ")||"лимита") : action==="remove"?"удаление профиля":"вручную";
      const message=labels[agent]+" · "+before.name+" → "+active(book).name+" · "+reason;
      notice(message);
      window.mecodeDesk?.notify("Аккаунты",labels[agent]+" · "+reason);
    }
    if (book.limits) mergeQuotas({[agent]:book.limits});
    else mergeQuotas({});
    const profile = active(book);
    if (action === "list" || action === "refresh") {
      const current = document.querySelector('.ca-page[data-provider="'+agent+'"] .ca-select[data-profile="'+book.active+'"]');
      if (current && profile) {
        current.querySelector(".ca-balance").textContent = details(profile);
        current.querySelector(".ca-low").hidden = !book.reached;
      }
    }
    // The global refresh button may be busy with another provider. Probe the
    // selected account directly, including on startup with expired quota data.
    const needsQuota = book.auto && profile?.include && profile.margin === null;
    if ((!previous || action === "auto") && needsQuota ||
        (switched && (action === "select" || action === "remove") && (agent === "codex" || book.auto)) ||
        (system && book.active==="main")) {
      void run(agent, "refresh", {id:book.active}).catch(() => {
        if (books.get(agent)?.active === book.active)
          notice(labels[agent] + " · Не удалось проверить лимиты. Проверьте вход в настройках аккаунта.");
      });
    }
    return book;
  }
  function sync(agent) {
    return run(agent, "list").catch(() => {});
  }
  function schedule() {
    if (!native || ![...books.values()].some(b => b.reached && b.auto)) return;
    clearTimeout(timer);
    timer = setTimeout(() => providers.forEach(check), 400);
  }
  async function check(agent) {
    const b = books.get(agent);
    if (!b?.auto || !b.reached || pending.has(agent) || hold.has(agent) ||
        Date.now() < (retry.get(agent) || 0) || document.querySelector("dialog[open]") ||
        [...rooms.values()].some(r => r.busy?.includes(agent) || r.queued?.includes(agent))) return;
    pending.add(agent);
    try {
      const next = await run(agent, "check");
      if (!next.changed && next.reached) {
        retry.set(agent, Date.now() + 120000);
        notice(labels[agent] + " · Нет аккаунта с подтверждённым остатком. Проверим через две минуты.");
      }
    } catch (e) {
      retry.set(agent, Date.now() + 15000);
      notice(String(e));
    } finally {pending.delete(agent);}
  }
  function profileButton(group, agent) {
    if (!managed(agent)) return;
    const book = books.get(agent);
    const pinned = book?.profiles.find(p => p.id===book.pins?.[activeId]);
    const text = pinned ? pinned.name+" · закреплён в чате" : active(book)?.name || "Основной";
    const change = button("", () => {
      if ((books.get(agent)?.profiles.filter(p=>p.ready).length||0)<2) return open(agent);
      quickSwitch(agent);
    }, "ca-current");
    change.setAttribute("aria-haspopup","dialog");
    change.append(node("span", "", labels[agent] + " · " + text));
    change.title = "Сменить аккаунт " + labels[agent] + " · " + text;
    change.setAttribute("aria-label", change.title);
    if (pinned ? book?.auto && pinned.include && pinned.margin!=null && pinned.margin<=0 : book?.reached) change.append(node("small", "", "Порог"));
    group.append(change);
  }
  function quickSwitch(agent) {
    const book=books.get(agent), room=activeId, bound=book.pins?.[room];
    const dialog=node("dialog","ca-editor ca-quick");
    const title=node("h2","",labels[agent]+" · Сменить аккаунт");
    dialog.setAttribute("aria-label",title.textContent);
    const help=node("p","",bound?"Меняется закрепление только в этом чате.":"Для всех чатов без закрепления. Системный вход сохранится.");
    const list=node("div","ca-quick-list"), msg=node("p","ca-error");
    msg.setAttribute("role","alert");
    let working=false;
    for(const p of book.profiles.filter(p=>p.ready)) {
      const current=p.id===(bound||book.active);
      const choose=button("",async()=>{
        if(working)return;
        if(current)return dialog.close();
        working=true;
        choose.disabled=true;
        try{
          if(bound) await run(agent,"pin",{id:p.id,room});
          else await run(agent,"select",{id:p.id});
          dialog.close();
        }catch(e){msg.textContent=String(e);}
        finally{working=false;choose.disabled=false;}
      },"ca-select");
      const info=node("span","ca-info");
      info.append(node("strong","",p.name),node("small","",details(p)));
      choose.append(info,node("span","ca-state",current?"Выбран":p.id==="main"?"Системный":""));
      choose.setAttribute("aria-pressed",String(current));
      choose.dataset.profile=p.id;
      list.append(choose);
    }
    const actions=node("div","ca-actions");
    actions.append(button("Настройки аккаунтов",()=>{dialog.close();open(agent);}),button("Закрыть",()=>dialog.close()));
    dialog.append(title,help,list,msg,actions);
    dialog.onclose=()=>dialog.remove();
    document.body.append(dialog);
    dialog.showModal();
    list.querySelector('[aria-pressed="true"]')?.focus();
  }
  function open(agent = selected) {
    selected = agent;
    openSettings("accounts");
  }

  function editor(agent, profile, after) {
    const adding = !profile;
    const dlg = node("dialog", "ca-editor"), form = node("form");
    const heading = node("h2", "", (adding ? "Добавить аккаунт" : "Пороги") + " · " + labels[agent]);
    heading.id = "ca-editor-title";
    dlg.setAttribute("aria-labelledby", heading.id);
    const name = node("input");
    name.name = "name";
    name.maxLength = 40;
    name.required = true;
    name.value = profile?.name || "";
    name.placeholder = "Например, Рабочий";
    const label = (title, input) => {
      const line = node("label");
      line.append(node("span", "", title), input);
      return line;
    };
    form.append(heading, label("Название", name));
    const include = node("input");
    include.type = "checkbox";
    include.checked = profile?.include ?? true;
    const hours = node("input"), week = node("input");
    if (adding) {
      form.append(node("p", "", agent==="codex"
        ? "Этот вход используется только для Codex в Mecode. Аккаунт ChatGPT Desktop останется прежним. Оба порога нового профиля равны 0%."
        : "Вход откроется в браузере через CLI. У нового профиля оба порога равны 0%."));
    } else {
      form.append(label("Участвует в автопереключении", include),
        node("p", "", "Оставить в запасе. При достижении любого порога Mecode выбирает другой аккаунт."));
      for (const [field, key, title] of [[hours, "hours", "За 5 часов, %"], [week, "week", "За неделю, %"]]) {
        field.type = "number";
        field.name = key;
        field.min = "0";
        field.max = "100";
        field.value = profile[key];
        field.required = true;
        form.append(label(title, field));
      }
      const presets = node("div", "ca-actions");
      for (const [title, h, w] of [["Оставить 20% и 10%", 20, 10], ["До нуля", 0, 0]]) {
        presets.append(button(title, () => {hours.value = h; week.value = w;}));
      }
      include.onchange = () => {
        for (const el of [hours, week, ...presets.children]) el.disabled = !include.checked;
      };
      include.onchange();
      form.append(presets);
    }
    const actions = node("div", "ca-actions"), save = node("button", "ca-button ca-primary", adding ? "Войти" : "Сохранить");
    save.type = "submit";
    const error = node("div", "ca-error");
    error.setAttribute("role", "alert");
    actions.append(button("Отмена", () => dlg.close()), save);
    form.append(error, actions);
    form.onsubmit = async event => {
      event.preventDefault();
      save.disabled = true;
      try {
        const data = await run(agent, adding ? "add" : "edit", adding ? { name:name.value } : {
          id:profile.id, name:name.value, hours:include.checked ? hours.valueAsNumber : profile.hours,
          week:include.checked ? week.valueAsNumber : profile.week, include:include.checked
        });
        dlg.close();
        after(data);
      } catch (e) { error.textContent = String(e); save.disabled = false; }
    };
    dlg.append(form);
    document.body.append(dlg);
    dlg.onclose = () => dlg.remove();
    dlg.showModal();
    (adding ? name : include.checked ? hours : include).focus();
  }

  const percentage = new Intl.NumberFormat("ru-RU", {maximumFractionDigits:2});
  function details(p) {
    if (!p.ready) return "Завершите вход в браузере";
    const remaining = (p.windows || []).filter(w => Number.isFinite(w.used_percent)).map(w =>
      (w.id === "5h" ? "5 ч" : w.id === "7d" ? "Неделя" : w.id) + " · " +
      percentage.format(Math.max(0,100-w.used_percent)) + "%");
    return remaining.length ? (p.margin === null ? "Ранее · " : "Осталось · ") + remaining.join("    /    ") : "Лимиты ещё не получены";
  }
  function timers(profile) {
    return (profile.windows||[]).filter(w=>w.resets_at>0).map(w=>{
      const label=w.id==="5h"?"5 ч":w.id==="7d"?"Неделя":w.id;
      const duration=resetText(w.resets_at);
      return label+" — "+(duration==="Истёк"?"обновите данные":"сброс через "+duration);
    }).join(" · ");
  }
  function historyFor(p) {
    const history=node("details","ca-history");
    const dates=Object.entries(p.days||{}).reverse();
    history.append(node("summary","","Расход по дням"));
    history.append(node("small","ca-help",dates.length?"Токены в Mecode за последние 90 дней с активностью. Оценка указана отдельно.":"Здесь появится расход после новых запросов из Mecode."));
    for (const [date,d] of dates) {
      const row=node("div","ca-day");
      row.append(node("time","",date.split("-").reverse().join(".")),node("span","",d.turns+" ход."),node("span","",percentage.format(d.tokens)+" ток."+(d.estimated?" + ≈"+percentage.format(d.estimated):"")));
      history.append(row);
    }
    return history;
  }
  function clock(root) {
    if(!root.isConnected)return;
    for(const time of root.querySelectorAll(".ca-reset")) {
      const p=books.get(time.dataset.agent)?.profiles.find(p=>p.id===time.dataset.id);
      if(p)time.textContent=timers(p);
    }
    setTimeout(()=>clock(root),30000);
  }
  function timerFor(agent,p){
    const t=node("small","ca-reset",timers(p));
    t.dataset.id=p.id;t.dataset.agent=agent;
    return t;
  }
  async function render(page) {
    const agent = selected;
    const root = node("section","ca-page");
    root.dataset.provider = agent;
    const tabs = node("div","ca-tabs"), status = node("p","ca-status");
    status.setAttribute("role","status");
    const all=button("Сводка",()=>{selected="all";void render(page).catch(e=>showError("settings-error",e));});
    all.setAttribute("aria-pressed",String(agent==="all"));
    tabs.append(all);
    for (const key of providers) {
      const tab = button(labels[key], () => {selected=key; void render(page).catch(e=>showError("settings-error",e));});
      tab.setAttribute("aria-pressed", String(key === agent));
      tab.prepend(providerIcon(key));
      tabs.append(tab);
    }
    root.append(tabs);
    page.replaceChildren(root);
    clock(root);
    if(agent==="all") {
      root.append(node("p","ca-help","Последние данные из Mecode. Откройте профиль, чтобы обновить его лимиты."));
      for(const key of providers){
        const b=await run(key,"list");
        if(!root.isConnected)return;
        root.append(node("h3","",labels[key]));
        for(const p of b.profiles){
          const row=button("",()=>{selected=key;void render(page).then(()=>root.parentElement||page.querySelector('[data-profile="'+p.id+'"]')?.focus()).catch(e=>showError("settings-error",e));},"ca-select ca-summary");
          const info=node("span","ca-info");
          info.append(node("strong","",p.name+(p.id===b.active?" · Активен":"")),node("small","",details(p)),timerFor(key,p));
          if(p.updated)info.append(node("small","","Данные от "+new Date(p.updated).toLocaleString("ru-RU")));
          row.append(info);
          root.append(row);
        }
      }
      return;
    }
    const initial = await run(agent,"list");
    if (!root.isConnected) return;
    const toggle = node("input", "bb-switch");
    toggle.type = "checkbox";
    toggle.id = "ca-auto";
    toggle.setAttribute("role","switch");
    toggle.setAttribute("aria-label", "Автопереключение " + labels[agent]);
    toggle.checked = initial.auto;
    const summary = "При достижении любого порога будет выбран свободный аккаунт с запасом выше его порогов." +
      (agent === "claude" ? " Проверка Claude отправляет короткий запрос Haiku и расходует часть лимита." : "");
    root.append(bbCard("Лимиты", bbRow("Автопереключение", summary, toggle)));
    const tools = node("div","ca-tools"), search = node("input","bb-input");
    search.type = "search";
    search.placeholder = "Найти аккаунт";
    search.setAttribute("aria-label", search.placeholder);
    const add = button("Добавить аккаунт", () => editor(agent, null, book => {
      search.value = "";
      draw();
      void login(book.created);
    }), "ca-button ca-primary");
    const order=node("select","bb-input ca-sort");
    order.setAttribute("aria-label","Порядок выбора аккаунтов");
    order.add(new Option("По остатку","balance"));order.add(new Option("По порядку в списке","list"));
    order.onchange=async()=>{
      try{await run(agent,"sort",{ordered:order.value==="list"});draw();}
      catch(e){draw();report(String(e),true);}
    };
    tools.append(search, add);
    const prefs=node("div","ca-prefs");
    const priority=node("label","","Приоритет");
    priority.append(order);prefs.append(priority);
    const room=activeId;
    const pin=node("select","bb-input ca-pin");
    if(room && rooms.has(room)){
      const label=node("label","","Для чата «"+rooms.get(room).title+"»");
      label.append(pin);prefs.append(label);
      pin.onchange=async()=>{
        pin.disabled=true;
        try{
          await run(agent,"pin",{id:pin.value,room});
          report(pin.value?"Профиль закреплён. В этом чате автопереключение отключено.":"Чат использует общий выбор.");
        }catch(e){report(String(e),true);}
        finally{pin.disabled=false;draw();}
      };
    }
    root.append(prefs);
    const rows = node("div","ca-rows");
    const loginTools=node("div","ca-login-tools");
    root.append(tools, status, loginTools, rows, node("p","ca-help",
      "Основной профиль использует вход CLI. Чаты остаются в Mecode. При смене аккаунта следующий запрос начнёт новый сеанс CLI без автоматической пересылки истории."));
    showLoginTools(agent);
    function report(text, failed=false) {
      status.textContent = text;
      status.classList.toggle("ca-error", failed);
    }
    async function login(id) {
      report("Завершите вход через " + labels[agent] + " в системном браузере.");
      add.disabled = true;
      try {
        const task=run(agent,"login",{id});
        draw();
        await task;
        report("Аккаунт подключён. Нажмите на него, чтобы выбрать.");
      } catch (e) {report(String(e),true);}
      finally {add.disabled=false; if(root.isConnected) draw(); else refreshOpenPage();}
    }
    toggle.onchange = async () => {
      toggle.disabled = true;
      try {
        await run(agent,"auto",{enabled:toggle.checked});
        report(toggle.checked ? "Автопереключение включено." : "Ручной выбор аккаунта.");
        draw();
      } catch (e) {toggle.checked = !toggle.checked; report(String(e),true);}
      finally {toggle.disabled = false;}
    };
    function refreshOpenPage(){
      if(page.isConnected&&page.querySelector('.ca-page[data-provider="'+agent+'"]')) {
        void render(page).catch(e=>showError("settings-error",e));
      }
    }
    async function removeProfile(p,trigger) {
      const book=books.get(agent);
      const count=Object.values(book.pins||{}).filter(id=>id===p.id).length;
      const fallback=book.profiles.find(row=>row.id==="main");
      const explanation=[
        "Mecode удалит локальную папку профиля с сеансами CLI и статистику этого аккаунта. Переписки в Mecode и аккаунт у провайдера сохранятся.",
        book.active===p.id ? "Активным станет «"+fallback.name+"»." : "",
        count ? "Закреплённых чатов — "+count+". Они перейдут на общий аккаунт." : ""
      ].filter(Boolean).join(" ");
      if(!await confirmChatAction("Удалить «"+p.name+"» из Mecode?",explanation,"Удалить"))return;
      trigger.disabled=true;
      try{
        const result=await run(agent,"remove",{id:p.id,revision:book.revision,confirm:true});
        if(!root.isConnected)return;
        if(!result.profiles.some(row=>row.name.toLowerCase().includes(search.value.trim().toLowerCase())))search.value="";
        draw();
        report(result.cleanupPending?"Профиль удалён. Часть файлов занята. Mecode повторит очистку при запуске.":
          "Аккаунт «"+p.name+"» удалён из Mecode.",result.cleanupPending);
        (rows.querySelector('.ca-select[aria-pressed="true"]')||rows.querySelector(".ca-select")||add).focus();
      }catch(e){
        await sync(agent);
        draw();
        report(String(e),true);
      }finally{trigger.disabled=false;}
    }
    async function systemLogin(trigger) {
      const revision=books.get(agent).revision;
      if(!await confirmSystemLogin(agent))return;
      trigger.disabled=add.disabled=true;
      report("Завершите вход в браузере. Затем проверьте аккаунт в ChatGPT Desktop.");
      try{
        await run(agent,"system-login",{id:"main",confirm:true,revision});
        report("Codex подтвердил вход. Проверьте, что в ChatGPT Desktop выбран тот же аккаунт.");
      }catch(e){
        if(books.get(agent)?.active==="main" && quotas)delete quotas[agent];
        await sync(agent);
        report(String(e),true);
      }finally{
        trigger.disabled=add.disabled=false;
        if(root.isConnected)draw();else refreshOpenPage();
      }
    }
    let dragged=null;
    async function move(id,position) {
      if(!id||termActive())return;
      try{
        await run(agent,"order",{id,position});
        draw();
        rows.querySelector('[data-profile="'+id+'"]')?.focus();
        report("Приоритет сохранён. Выбор идёт сверху вниз.");
      }catch(e){report(String(e),true);}
    }
    function termActive(){return !!search.value.trim();}
    function draw() {
      const book = books.get(agent);
      const term = search.value.toLowerCase().trim();
      const pendingLogin=signingIn.get(agent);
      add.disabled=!!pendingLogin;
      rows.replaceChildren();
      order.value=book.ordered?"list":"balance";
      pin.replaceChildren(new Option("Общий выбор",""));
      for(const p of book.profiles)if(p.ready)pin.add(new Option(p.name,p.id));
      pin.value=book.pins?.[room]||"";
      for (const [idx,p] of book.profiles.entries()) {
        if (!p.name.toLowerCase().includes(term)) continue;
        const current = p.id === book.active;
        const row = node("div","ca-row");
        const choose = button("", async () => {
          if (current) return;
          if (!p.ready) return login(p.id);
          choose.disabled = true;
          try {
            await run(agent,"select",{id:p.id});
            report("Выбран аккаунт «" + p.name + "».");
            draw();
          } catch (e) {choose.disabled=false; report(String(e),true);}
        },"ca-select");
        choose.setAttribute("aria-pressed",String(current));
        choose.dataset.profile = p.id;
        const info = node("span","ca-info"), title = node("strong","",p.name);
        choose.disabled=!p.ready && !!pendingLogin;
        const text = pendingLogin===p.id ? "Вход…" : current ? "Активен" : !p.ready ? "Войти" : "Выбрать";
        const reserve = p.include ? "Резерв на 5 ч " + p.hours + "% · на неделю " + p.week + "%" : "Только вручную";
        info.append(title,node("small","ca-balance",details(p)),node("small","",reserve));
        const low = node("small","ca-low","Достигнут порог");
        low.hidden = !(p.margin !== null && p.margin <= 0 && p.include && book.auto);
        info.append(low);
        choose.append(info,node("span","ca-state",text));
        const edit = button("Пороги",()=>editor(agent,p,()=>{
          draw();
          rows.querySelector('[data-profile="'+p.id+'"]')?.focus();
          report("Сохранено." + (books.get(agent).auto ? "" : " Автопереключение выключено."));
        }));
        edit.setAttribute("aria-label","Пороги · "+p.name);
        const actions = node("div","ca-actions");
        if (p.ready) {
          const refresh = button("Обновить", async () => {
            refresh.disabled = true;
            report("Проверяю лимиты «" + p.name + "»…");
            try {
              await run(agent,"refresh",{id:p.id});
              report("Лимиты «" + p.name + "» обновлены.");
              draw();
              rows.querySelector('[data-profile="'+p.id+'"]')?.focus({preventScroll:true});
            } catch (e) {refresh.disabled=false; report(String(e),true);}
          });
          refresh.setAttribute("aria-label","Обновить лимиты · "+p.name);
          actions.append(refresh);
        }
        actions.append(edit);
        if(p.id==="main"){
          info.append(node("small","ca-protected","Системный вход · защищён"));
          if(agent==="codex"){
            const relog=button("Сменить вход",()=>systemLogin(relog));
            actions.classList.add("ca-system-actions");
            relog.title="Сменить основной аккаунт Codex через браузер";
            relog.disabled=!!pendingLogin;
            const desktop=button("Открыть ChatGPT",async()=>{
              try{await settingInvoke("open_chatgpt_desktop",{});}
              catch(e){report(String(e),true);}
            });
            actions.append(relog,desktop);
            info.append(node("small","","В ChatGPT Desktop выберите тот же аккаунт."));
          }
        }else{
          const remove=button("Удалить",()=>removeProfile(p,remove),"ca-button ca-remove");
          remove.setAttribute("aria-label","Удалить аккаунт · "+p.name);
          remove.disabled=pendingLogin===p.id;
          actions.append(remove);
        }
        info.append(timerFor(agent,p));
        const position=node("div","ca-position");
        for(const [delta,label] of [[-1,"Выше"],[1,"Ниже"]]){
          const arrow=button(delta<0?"↑":"↓",()=>move(p.id,idx+delta));
          arrow.setAttribute("aria-label",label+" · "+p.name);
          arrow.disabled=termActive()||!book.profiles[idx+delta];
          position.append(arrow);
        }
        row.draggable=!term;
        row.ondragstart=e=>{dragged=p.id;e.dataTransfer.setData("text/plain",p.name);};
        row.ondragover=e=>{if(dragged){e.preventDefault();row.dataset.drop="true";}};
        row.ondragleave=()=>delete row.dataset.drop;
        row.ondragend=()=>{dragged=null;rows.querySelectorAll("[data-drop]").forEach(r=>delete r.dataset.drop);};
        row.ondrop=e=>{e.preventDefault();delete row.dataset.drop;if(dragged&&p.id!==dragged)void move(dragged,idx);dragged=null;};
        row.append(position,choose,actions);
        rows.append(row,historyFor(p));
      }
      if (!rows.childElementCount) rows.append(node("p","ca-help","Аккаунт не найден."));
    }
    search.oninput=draw;
    search.onkeydown=e=>{
      if (!e.isComposing && e.key==="Enter") {
        e.preventDefault();
        rows.querySelector('.ca-select[aria-pressed="false"]')?.click();
      }
    };
    draw();
    search.focus({preventScroll:true});
  }
  if (native) window.addEventListener("DOMContentLoaded", () => {
    for (const agent of providers) void sync(agent);
    document.addEventListener("close", schedule, true);
    setInterval(schedule, 15000);
  }, {once:true});
  // Вход из чата и мастера: только основной аккаунт, дополнительный создают заново в настройках.
  async function signIn(agent, ask=true) {
    const book=await run(agent,"list");
    if(book.active!=="main"){open(agent);return false;}
    if(ask && !await confirmSystemLogin(agent))return false;
    await run(agent,"system-login",{id:"main",confirm:true,revision:book.revision});
    return true;
  }
  function confirmSystemLogin(agent) {
    return confirmChatAction("Сменить основной вход "+labels[agent]+"?",
      "Откроется браузер. Системный вход может измениться и в других программах, использующих "+labels[agent]+". Следующий запрос основного профиля начнёт новый сеанс. Дополнительные аккаунты сохранятся.",
      "Продолжить");
  }
  return {render,open,signIn,button:profileButton,schedule,sync,managed,quota,catalog,
    outdated:(agent,owner)=>books.has(agent)&&books.get(agent).active!==owner};
})();
