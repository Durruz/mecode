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
      notice(tr("Ссылка скопирована в буфер обмена"));
      return true;
    } catch {
      notice(tr("Не удалось скопировать ссылку. Попробуйте ещё раз."));
      return false;
    }
  }
  async function openLoginLink(url,copied=false) {
    try { await settingInvoke("settings_open_url",{url}); }
    catch {
      notice(copied?tr("Браузер не открылся. Ссылка скопирована в буфер обмена."):tr("Не удалось открыть браузер. Повторите попытку в настройках аккаунта."));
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
        button(tr("Открыть в браузере"),()=>openLoginLink(link.url)),
        button(tr("Скопировать ссылку"),()=>copyLoginLink(link.url))
      );
      tools.scrollIntoView({block:"nearest"});
    }
  }
  async function accountRequest(agent,action,fields) {
    const args={provider:agent,op:{action,...fields}};
    if(action!=="login"&&action!=="system-login")return settingInvoke("cli_accounts",args);
    if(signingIn.has(agent))throw Error(tr("Завершите текущий вход в браузере."));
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
    return accept(agent, action, await accountRequest(agent,action,fields));
  }
  // «Продолжить» после лимита: ядро обновит лимиты всех аккаунтов и само решит, куда идти. Ответ — что вышло.
  async function goOn(agent, room, id = null) {
    const book = await accountRequest(agent,"continue",{room,id});
    accept(agent, "continue", book);
    return book.way;
  }
  // Провайдер отказал аккаунту этого чата, и более свежих процентов пока нет.
  function refused(agent, room) {
    const book = books.get(agent), id = book?.pins?.[room] || book?.active;
    return Boolean(book?.profiles.find(p => p.id === id)?.refused);
  }
  function accept(agent, action, book) {
    if (!Array.isArray(book?.profiles)) throw Error(tr("Обновите Mecode для работы с аккаунтами."));
    // Имя основного профиля ядро хранит по-русски, пока человек его не сменил.
    for (const p of book.profiles) if (p.name === "Основной") p.name = tr("Основной"); // i18n: имя из ядра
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
      const reason=action==="check"||action==="continue" ? (exhausted.length>1?tr("порог 5 ч и недели"):exhausted[0]?.id==="5h"?tr("порог 5 ч"):exhausted.length?tr("порог недели"):tr("порог лимита")) : action==="remove"?tr("удаление профиля"):tr("вручную");
      const message=labels[agent]+" · "+before.name+" → "+active(book).name+" · "+reason;
      notice(message);
      window.mecodeDesk?.notify("Аккаунты",labels[agent]+" · "+reason); // i18n: источник хранится в истории уведомлений
    }
    if (book.limits) mergeQuotas({[agent]:book.limits});
    else mergeQuotas({});
    const profile = active(book);
    if (action === "list" || action === "refresh") {
      const card = document.querySelector('.ca-page[data-provider="'+agent+'"] .ca-account[data-id="'+book.active+'"]');
      if (card && profile) card.querySelector(".ca-meters").replaceWith(meters(agent,profile));
    }
    // The global refresh button may be busy with another provider. Probe the
    // selected account directly, including on startup with expired quota data.
    const needsQuota = book.auto && profile?.include && profile.margin === null;
    if ((!previous || action === "auto") && needsQuota ||
        (switched && (action === "select" || action === "remove") && (agent === "codex" || book.auto)) ||
        (system && book.active==="main")) {
      void run(agent, "refresh", {id:book.active}).catch(() => {
        if (books.get(agent)?.active === book.active)
          notice(labels[agent] + tr(" · Не удалось проверить лимиты. Проверьте вход в настройках аккаунта."));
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
        notice(labels[agent] + tr(" · Нет аккаунта с подтверждённым остатком. Проверим через две минуты."));
      }
    } catch (e) {
      retry.set(agent, Date.now() + 15000);
      notice(errorText(e));
    } finally {pending.delete(agent);}
  }
  function profileButton(group, agent) {
    if (!managed(agent)) return;
    const book = books.get(agent);
    const pinned = book?.profiles.find(p => p.id===book.pins?.[activeId]);
    const text = pinned ? pinned.name+tr(" · закреплён в чате") : active(book)?.name || tr("Основной");
    const change = button("", () => {
      if ((books.get(agent)?.profiles.filter(p=>p.ready).length||0)<2) return open(agent);
      quickSwitch(agent);
    }, "ca-current");
    change.setAttribute("aria-haspopup","dialog");
    change.append(node("span", "", labels[agent] + " · " + text));
    change.title = tr("Сменить аккаунт ") + labels[agent] + " · " + text;
    change.setAttribute("aria-label", change.title);
    if (pinned ? book?.auto && pinned.include && pinned.margin!=null && pinned.margin<=0 : book?.reached) change.append(node("small", "", tr("Порог")));
    group.append(change);
  }
  function quickSwitch(agent) {
    const book=books.get(agent), room=activeId, bound=book.pins?.[room];
    const dialog=node("dialog","ca-editor ca-quick");
    const title=node("h2","",labels[agent]+tr(" · Сменить аккаунт"));
    dialog.setAttribute("aria-label",title.textContent);
    const help=node("p","",bound?tr("Меняется закрепление только в этом чате."):tr("Для всех чатов без закрепления. Системный вход сохранится."));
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
        }catch(e){msg.textContent=errorText(e);}
        finally{working=false;choose.disabled=false;}
      },"ca-select");
      const info=node("span","ca-info");
      info.append(node("strong","",p.name),node("small","",details(p)));
      choose.append(info,node("span","ca-state",current?tr("Выбран"):p.id==="main"?tr("Системный"):""));
      choose.setAttribute("aria-pressed",String(current));
      choose.dataset.profile=p.id;
      list.append(choose);
    }
    const actions=node("div","ca-actions");
    actions.append(button(tr("Настройки аккаунтов"),()=>{dialog.close();open(agent);}),button(tr("Закрыть"),()=>dialog.close()));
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
    const heading = node("h2", "", (adding ? tr("Добавить аккаунт") : tr("Пороги")) + " · " + labels[agent]);
    heading.id = "ca-editor-title";
    dlg.setAttribute("aria-labelledby", heading.id);
    const name = node("input");
    name.name = "name";
    name.maxLength = 40;
    name.required = true;
    name.value = profile?.name || "";
    name.placeholder = tr("Например, Рабочий");
    const label = (title, input) => {
      const line = node("label");
      line.append(node("span", "", title), input);
      return line;
    };
    form.append(heading, label(tr("Название"), name));
    const include = node("input");
    include.type = "checkbox";
    include.checked = profile?.include ?? true;
    const hours = node("input"), week = node("input");
    if (adding) {
      form.append(node("p", "", agent==="codex"
        ? tr("Этот вход используется только для Codex в Mecode. Аккаунт ChatGPT Desktop останется прежним. Оба порога нового профиля равны 0%.")
        : tr("Вход откроется в браузере через CLI. У нового профиля оба порога равны 0%.")));
    } else {
      form.append(label(tr("Участвует в автопереключении"), include),
        node("p", "", tr("Оставить в запасе. При достижении любого порога Mecode выбирает другой аккаунт.")));
      for (const [field, key, title] of [[hours, "hours", tr("За 5 часов, %")], [week, "week", tr("За неделю, %")]]) {
        field.type = "number";
        field.name = key;
        field.min = "0";
        field.max = "100";
        field.value = profile[key];
        field.required = true;
        form.append(label(title, field));
      }
      const presets = node("div", "ca-actions");
      for (const [title, h, w] of [[tr("Оставить 20% и 10%"), 20, 10], [tr("До нуля"), 0, 0]]) {
        presets.append(button(title, () => {hours.value = h; week.value = w;}));
      }
      include.onchange = () => {
        for (const el of [hours, week, ...presets.children]) el.disabled = !include.checked;
      };
      include.onchange();
      form.append(presets);
    }
    const actions = node("div", "ca-actions"), save = node("button", "ca-button ca-primary", adding ? tr("Войти") : tr("Сохранить"));
    save.type = "submit";
    const error = node("div", "ca-error");
    error.setAttribute("role", "alert");
    actions.append(button(tr("Отмена"), () => dlg.close()), save);
    form.append(error, actions);
    form.onsubmit = async event => {
      event.preventDefault();
      save.disabled = true;
      try {
        const data = await run(agent, adding ? "add" : "edit", adding ? { name:name.value } : {
          id:profile.id, name:name.value===tr("Основной")?"Основной":name.value, hours:include.checked ? hours.valueAsNumber : profile.hours, // i18n: имя из ядра
          week:include.checked ? week.valueAsNumber : profile.week, include:include.checked
        });
        dlg.close();
        after(data);
      } catch (e) { error.textContent = errorText(e); save.disabled = false; }
    };
    dlg.append(form);
    document.body.append(dlg);
    dlg.onclose = () => dlg.remove();
    dlg.showModal();
    (adding ? name : include.checked ? hours : include).focus();
  }

  const percentage = new Intl.NumberFormat(uiLocale, {maximumFractionDigits:2});
  const amount = new Intl.NumberFormat(uiLocale, {notation:"compact",maximumFractionDigits:1});
  function details(p) {
    if (!p.ready) return tr("Завершите вход в браузере");
    const remaining = (p.windows || []).filter(w => Number.isFinite(w.used_percent)).map(w =>
      (w.id === "5h" ? tr("5 ч") : w.id === "7d" ? tr("Неделя") : w.id) + " · " +
      percentage.format(Math.max(0,100-w.used_percent)) + "%");
    return remaining.length ? (p.margin === null ? tr("Ранее · ") : tr("Осталось · ")) + remaining.join("    /    ") : tr("Лимиты ещё не получены");
  }
  // Остаток каждого окна полоской. Черта на ней — запас, который Mecode не тратит.
  function meters(agent,p) {
    const box=node("div","ca-meters"), auto=books.get(agent)?.auto && p.include;
    if(!p.ready){box.append(node("p","ca-empty",tr("Завершите вход в браузере")));return box;}
    const windows=(p.windows||[]).filter(w=>Number.isFinite(w.used_percent));
    if(p.refused)box.append(node("small","ca-low",tr("Провайдер сообщил, что лимит исчерпан")));
    if(!windows.length){box.append(node("p","ca-empty",tr("Лимиты ещё не получены")));return box;}
    for(const w of windows) {
      const left=Math.max(0,Math.min(100,100-w.used_percent)), reserve=!auto?0:w.id==="5h"?p.hours:p.week;
      const name=w.id==="5h"?tr("5 часов"):w.id==="7d"?tr("Неделя"):w.id;
      const meter=node("div","ca-meter"), head=node("div","ca-meter-head"), track=node("div","ca-track"), fill=node("i"), over=w.resets_at>0 && w.resets_at*1000<Date.now();
      meter.dataset.level=left<=reserve?"out":left<20?"low":"ok";
      meter.classList.toggle("is-old",p.margin===null||over);
      const reset=node("small","ca-reset"), rest=node("span","ca-left",tr("осталось")+" ");
      reset.dataset.at=w.resets_at||0;
      reset.textContent=resetLabel(w.resets_at);
      rest.append(node("strong","",percentage.format(left)+"%"));
      head.append(node("span","",name),reset,rest);
      fill.style.width=left+"%";
      track.append(fill);
      if(reserve){const mark=node("b");mark.style.left=reserve+"%";mark.title=tr`Запас ${reserve}%`;track.append(mark);}
      track.setAttribute("role","meter");
      for(const [key,value] of [["valuemin",0],["valuemax",100],["valuenow",Math.round(left)]]) track.setAttribute("aria-"+key,String(value));
      track.setAttribute("aria-label",tr`${name}: осталось ${percentage.format(left)}%`);
      meter.append(head,track);
      if(auto&&left<=reserve)meter.append(node("small","ca-low",tr("Достигнут порог")));
      box.append(meter);
    }
    return box;
  }
  function resetLabel(at) {
    if(!(at>0))return "";
    const duration=resetText(at);
    return duration===tr("Истёк")?tr("лимит уже обновился"):tr("сброс через ")+duration;
  }
  // Расход: столбики за две недели, под ними таблица по дням.
  function historyFor(p) {
    const history=node("div","ca-history"), summary=node("div","ca-history-head"), dates=Object.entries(p.days||{}).reverse();
    if(!dates.length)return null;
    const day=offset=>{const d=new Date();d.setDate(d.getDate()-offset);return [d.getFullYear(),String(d.getMonth()+1).padStart(2,"0"),String(d.getDate()).padStart(2,"0")].join("-");};
    const amounts=Array.from({length:14},(_,i)=>{const d=p.days[day(13-i)];return d?d.tokens+d.estimated:0;}), most=Math.max(...amounts,1), spark=node("span","ca-spark");
    spark.setAttribute("aria-hidden","true");
    for(const value of amounts){const bar=node("i");bar.style.height=(value?Math.max(12,100*value/most):4)+"%";spark.append(bar);}
    summary.append(spark,node("span","",tr`${amount.format(amounts.reduce((a,b)=>a+b,0))} токенов за две недели`));
    history.append(summary,node("small","ca-help",tr("Токены в Mecode за последние 90 дней с активностью. Оценка указана отдельно.")));
    for (const [date,d] of dates) {
      const row=node("div","ca-day");
      row.append(node("time","",date.split("-").reverse().join(".")),node("span","",tr`${d.turns} ход.`),node("span","",percentage.format(d.tokens)+tr(" ток.")+(d.estimated?" + ≈"+percentage.format(d.estimated):"")));
      history.append(row);
    }
    return history;
  }
  function clock(root) {
    if(!root.isConnected)return;
    for(const time of root.querySelectorAll(".ca-reset")) time.textContent=resetLabel(Number(time.dataset.at));
    setTimeout(()=>clock(root),30000);
  }
  function nameLine(p,state) {
    const title=node("div","ca-name");
    title.append(node("strong","",p.name));
    if(state)title.append(node("span","ca-state",state));
    if(p.plan)title.append(node("small","ca-plan",p.plan.charAt(0).toUpperCase()+p.plan.slice(1)));
    return title;
  }
  async function render(page) {
    const agent = selected;
    const root = node("section","ca-page");
    root.dataset.provider = agent;
    const tabs = node("div","ca-tabs"), status = node("p","ca-status");
    status.setAttribute("role","status");
    const all=button(tr("Сводка"),()=>{selected="all";void render(page).catch(e=>showError("settings-error",e));});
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
      root.append(node("p","ca-help",tr("Последние данные из Mecode. Откройте профиль, чтобы обновить его лимиты.")));
      for(const key of providers){
        const b=await run(key,"list");
        if(!root.isConnected)return;
        root.append(node("h4","",labels[key]));
        for(const p of b.profiles){
          const row=button("",()=>{selected=key;void render(page).then(()=>root.parentElement||page.querySelector('[data-profile="'+p.id+'"]')?.focus()).catch(e=>showError("settings-error",e));},"ca-select ca-summary");
          row.append(nameLine(p,p.id===b.active?tr("Активен"):""),meters(key,p));
          if(p.updated)row.title=tr("Данные от ")+new Date(p.updated).toLocaleString(uiLocale);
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
    toggle.setAttribute("aria-label", tr("Автопереключение ") + labels[agent]);
    toggle.checked = initial.auto;
    const summary = tr("При достижении любого порога будет выбран свободный аккаунт с запасом выше его порогов.");
    const tools = node("div","ca-tools"), search = node("input","bb-input");
    search.type = "search";
    search.placeholder = tr("Найти аккаунт");
    search.setAttribute("aria-label", search.placeholder);
    const add = button(tr("Добавить аккаунт"), () => editor(agent, null, book => {
      search.value = "";
      draw();
      void login(book.created);
    }), "ca-button ca-primary");
    const order=node("select","bb-input ca-sort");
    order.setAttribute("aria-label",tr("Порядок выбора аккаунтов"));
    order.add(new Option(tr("По остатку"),"balance"));order.add(new Option(tr("По порядку в списке"),"list"));
    order.onchange=async()=>{
      try{await run(agent,"sort",{ordered:order.value==="list"});draw();}
      catch(e){draw();report(errorText(e),true);}
    };
    const reloadAll=button(tr("Обновить все"),()=>refresh(books.get(agent).profiles.filter(p=>p.ready)));
    reloadAll.title=tr("Обновить лимиты всех аккаунтов");
    tools.append(search, reloadAll, add);
    const after=node("input","bb-switch");
    after.type="checkbox";
    after.setAttribute("role","switch");
    after.setAttribute("aria-label",tr("Продолжать, когда обновится лимит"));
    after.disabled=true;
    void request("/api/settings").then(config=>{after.checked=Boolean(config.continue_after_limit);after.disabled=false;}).catch(()=>{});
    after.onchange=async()=>{
      try{await saveCoreSettings({continue_after_limit:after.checked});}
      catch(e){after.checked=!after.checked;report(errorText(e),true);}
    };
    const prefs=[bbRow(tr("Автопереключение"),summary,toggle),bbRow(tr("Кого выбирать первым"),tr("Порядок нужен автопереключению. В своём порядке аккаунты можно перетаскивать."),order),
      bbRow(tr("Продолжать, когда обновится лимит"),tr("Чат подождёт и сам возьмётся за работу с того же места."),after)];
    const room=activeId;
    const pin=node("select","bb-input ca-pin");
    if(room && rooms.has(room)){
      pin.setAttribute("aria-label",tr`Для чата «${rooms.get(room).title}»`);
      prefs.push(bbRow(tr("Аккаунт этого чата"),tr`«${rooms.get(room).title}». Закреплённый чат аккаунты сам не меняет.`,pin));
      pin.onchange=async()=>{
        pin.disabled=true;
        try{
          await run(agent,"pin",{id:pin.value,room});
          report(pin.value?tr("Профиль закреплён. В этом чате автопереключение отключено."):tr("Чат использует общий выбор."));
        }catch(e){report(errorText(e),true);}
        finally{pin.disabled=false;draw();}
      };
    }
    const rows = node("div","ca-rows");
    const loginTools=node("div","ca-login-tools");
    root.append(tools, status, loginTools, rows, bbCard(tr("Когда лимит кончается"),...prefs), node("p","ca-help",
      tr("Чаты остаются в Mecode. После смены аккаунта агент получает задачу, план и последние сообщения чата и продолжает с того же места.")));
    showLoginTools(agent);
    function report(text, failed=false) {
      status.textContent = text;
      status.classList.toggle("ca-error", failed);
    }
    async function login(id) {
      report(tr`Завершите вход через ${labels[agent]} в системном браузере.`);
      add.disabled = true;
      try {
        const task=run(agent,"login",{id});
        draw();
        await task;
        report(tr("Аккаунт подключён. Нажмите на него, чтобы выбрать."));
      } catch (e) {report(errorText(e),true);}
      finally {add.disabled=false; if(root.isConnected) draw(); else refreshOpenPage();}
    }
    toggle.onchange = async () => {
      toggle.disabled = true;
      try {
        await run(agent,"auto",{enabled:toggle.checked});
        report(toggle.checked ? tr("Автопереключение включено.") : tr("Ручной выбор аккаунта."));
        draw();
      } catch (e) {toggle.checked = !toggle.checked; report(errorText(e),true);}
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
        tr("Mecode удалит локальную папку профиля с сеансами CLI и статистику этого аккаунта. Переписки в Mecode и аккаунт у провайдера сохранятся."),
        book.active===p.id ? tr`Активным станет «${fallback.name}».` : "",
        count ? tr`Закреплённых чатов — ${count}. Они перейдут на общий аккаунт.` : ""
      ].filter(Boolean).join(" ");
      if(!await confirmChatAction(tr`Удалить «${p.name}» из Mecode?`,explanation,tr("Удалить")))return;
      trigger.disabled=true;
      try{
        const result=await run(agent,"remove",{id:p.id,revision:book.revision,confirm:true});
        if(!root.isConnected)return;
        if(!result.profiles.some(row=>row.name.toLowerCase().includes(search.value.trim().toLowerCase())))search.value="";
        draw();
        report(result.cleanupPending?tr("Профиль удалён. Часть файлов занята. Mecode повторит очистку при запуске."):
          tr`Аккаунт «${p.name}» удалён из Mecode.`,result.cleanupPending);
        (rows.querySelector('.ca-select[aria-pressed="true"]')||rows.querySelector(".ca-select")||add).focus();
      }catch(e){
        await sync(agent);
        draw();
        report(errorText(e),true);
      }finally{trigger.disabled=false;}
    }
    async function systemLogin(trigger) {
      const revision=books.get(agent).revision;
      if(!await confirmSystemLogin(agent))return;
      trigger.disabled=add.disabled=true;
      report(tr("Завершите вход в браузере. Затем проверьте аккаунт в ChatGPT Desktop."));
      try{
        await run(agent,"system-login",{id:"main",confirm:true,revision});
        report(tr("Codex подтвердил вход. Проверьте, что в ChatGPT Desktop выбран тот же аккаунт."));
      }catch(e){
        if(books.get(agent)?.active==="main" && quotas)delete quotas[agent];
        await sync(agent);
        report(errorText(e),true);
      }finally{
        trigger.disabled=add.disabled=false;
        if(root.isConnected)draw();else refreshOpenPage();
      }
    }
    // Лимиты обновляются по одному: ядро и так ждёт ответа каждого CLI. Неудача одного не мешает остальным.
    async function refresh(list) {
      reloadAll.disabled=true;
      const failed=[];
      for(const [i,p] of list.entries()) {
        report(list.length>1?tr`Проверяю лимиты «${p.name}» · ${i+1} из ${list.length}`:tr`Проверяю лимиты «${p.name}»…`);
        try{await run(agent,"refresh",{id:p.id});}
        catch(e){failed.push(p.name+": "+errorText(e));}
        if(!root.isConnected)return;
      }
      reloadAll.disabled=false;
      draw();
      if(failed.length)report(failed.join("\n"),true);
      else report(list.length>1?tr("Лимиты всех аккаунтов обновлены."):tr`Лимиты «${list[0].name}» обновлены.`);
    }
    // Активный аккаунт показан первым, остальные по порядку. Соседи считаются по тому, что видно.
    const shown=book=>[...book.profiles].sort((a,b)=>(b.id===book.active)-(a.id===book.active));
    function neighbour(p,step) {
      const book=books.get(agent), list=p.id===book.active?book.profiles:shown(book).filter(row=>row.id!==book.active);
      const next=list[list.findIndex(row=>row.id===p.id)+step];
      return next?book.profiles.indexOf(next):-1;
    }
    const spending=new Set();
    let dragged=null;
    async function move(id,position) {
      if(!id||position<0||termActive())return;
      try{
        await run(agent,"order",{id,position});
        draw();
        rows.querySelector('[data-id="'+id+'"] .ca-grip')?.focus();
        report(books.get(agent).ordered?tr("Порядок сохранён."):tr("Порядок сохранён. Он нужен, когда первым выбирают «По порядку в списке»."));
      }catch(e){report(errorText(e),true);}
    }
    function termActive(){return !!search.value.trim();}
    function draw() {
      const book = books.get(agent);
      const term = search.value.toLowerCase().trim();
      const pendingLogin=signingIn.get(agent);
      add.disabled=!!pendingLogin;
      rows.replaceChildren();
      reloadAll.hidden=book.profiles.filter(p=>p.ready).length<2;
      search.hidden=book.profiles.length<=5;
      order.value=book.ordered?"list":"balance";
      pin.replaceChildren(new Option(tr("Общий выбор"),""));
      for(const p of book.profiles)if(p.ready)pin.add(new Option(p.name,p.id));
      pin.value=book.pins?.[room]||"";
      for (const p of shown(book)) {
        const idx=book.profiles.indexOf(p);
        if (!p.name.toLowerCase().includes(term)) continue;
        const current = p.id === book.active;
        const account = node("div","ca-account"), row = node("div","ca-row"), head = node("div","ca-head");
        account.dataset.id=p.id;
        account.classList.toggle("is-active",current);
        const signing=pendingLogin===p.id;
        const text = signing ? tr("Вход…") : current ? tr("Активен") : !p.ready ? tr("Войти") : tr("Выбрать");
        const choose = button(text, async () => {
          if (current) return;
          if (!p.ready) return login(p.id);
          choose.disabled = true;
          try {
            await run(agent,"select",{id:p.id});
            report(tr`Выбран аккаунт «${p.name}».`);
            draw();
          } catch (e) {choose.disabled=false; report(errorText(e),true);}
        },"ca-select");
        choose.setAttribute("aria-pressed",String(current));
        choose.setAttribute("aria-label",text+" · "+p.name);
        choose.dataset.profile = p.id;
        choose.disabled=!p.ready && !!pendingLogin;
        const grip=node("span","ca-grip");
        if(book.ordered&&book.profiles.length>1)grip.append(node("b","",String(idx+1)));
        else grip.append(icon("grip",15));
        grip.hidden=book.profiles.length<2;
        grip.tabIndex=0;
        grip.setAttribute("role","button");
        grip.setAttribute("aria-label",tr`Порядок · ${p.name}: ${idx+1} из ${book.profiles.length}`);
        grip.title=tr("Перетащите или нажмите ↑ и ↓, чтобы изменить порядок");
        grip.onkeydown=e=>{
          const step={ArrowUp:-1,ArrowDown:1}[e.key];
          if(!step)return;
          e.preventDefault();
          void move(p.id,neighbour(p,step));
        };
        const main=p.id==="main";
        const spent=historyFor(p);
        const more=button("",()=>popMenu(more,[
          p.ready&&{label:tr("Обновить лимиты"),hint:p.updated?tr("Данные от ")+new Date(p.updated).toLocaleString(uiLocale):"",run:()=>refresh([p])},
          spent&&{label:spending.has(p.id)?tr("Скрыть расход"):tr("Расход по дням"),run:()=>{
            if(!spending.delete(p.id))spending.add(p.id);
            draw();
          }},
          {label:tr("Пороги…"),run:()=>editor(agent,p,()=>{
            draw();
            rows.querySelector('[data-profile="'+p.id+'"]')?.focus();
            report(tr("Сохранено.") + (books.get(agent).auto ? "" : tr(" Автопереключение выключено.")));
          })},
          main&&agent==="codex"&&{label:tr("Сменить вход"),hint:tr("Сменить основной аккаунт Codex через браузер"),disabled:!!pendingLogin,run:()=>systemLogin(more)},
          main&&agent==="codex"&&{label:tr("Открыть ChatGPT"),hint:tr("В ChatGPT Desktop выберите тот же аккаунт."),run:async()=>{
            try{await settingInvoke("open_chatgpt_desktop",{});}
            catch(e){report(errorText(e),true);}
          }},
          book.profiles.length>1&&{label:tr("Выше"),disabled:termActive()||neighbour(p,-1)<0,run:()=>move(p.id,neighbour(p,-1))},
          book.profiles.length>1&&{label:tr("Ниже"),disabled:termActive()||neighbour(p,1)<0,run:()=>move(p.id,neighbour(p,1))},
          !main&&{label:tr("Удалить…"),danger:true,disabled:signing,run:()=>removeProfile(p,more)}
        ]),"ca-icon ca-more");
        more.append(icon("more",16));
        more.title=tr("Действия с аккаунтом");
        more.setAttribute("aria-label",tr("Действия с аккаунтом · ")+p.name);
        const title=nameLine(p,"");
        if(!p.include)title.append(node("small","",tr("только вручную")));
        head.append(grip,title,choose,more);
        head.draggable=!term&&book.profiles.length>1;
        head.ondragstart=e=>{dragged=p.id;e.dataTransfer.setData("text/plain",p.name);};
        row.ondragover=e=>{if(dragged){e.preventDefault();row.dataset.drop="true";}};
        row.ondragleave=()=>delete row.dataset.drop;
        head.ondragend=()=>{dragged=null;rows.querySelectorAll("[data-drop]").forEach(r=>delete r.dataset.drop);};
        row.ondrop=e=>{e.preventDefault();delete row.dataset.drop;if(dragged&&p.id!==dragged)void move(dragged,idx);dragged=null;};
        row.append(head,meters(agent,p));
        account.append(row,...(spent&&spending.has(p.id)?[spent]:[]));
        rows.append(account);
      }
      if (!rows.childElementCount) rows.append(node("p","ca-help",tr("Аккаунт не найден.")));
    }
    search.oninput=draw;
    search.onkeydown=e=>{
      if (!e.isComposing && e.key==="Enter") {
        e.preventDefault();
        rows.querySelector('.ca-select[aria-pressed="false"]')?.click();
      }
    };
    draw();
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
    return confirmChatAction(tr`Сменить основной вход ${labels[agent]}?`,
      tr`Откроется браузер. Системный вход может измениться и в других программах, использующих ${labels[agent]}. Следующий запрос основного профиля начнёт новый сеанс. Дополнительные аккаунты сохранятся.`,
      tr("Продолжить"));
  }
  return {render,open,signIn,button:profileButton,schedule,sync,managed,quota,catalog,goOn,refused,
    outdated:(agent,owner)=>books.has(agent)&&books.get(agent).active!==owner};
})();
