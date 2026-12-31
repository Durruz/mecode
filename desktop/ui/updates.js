"use strict";
// One controller for the sidebar, preferences and background checks.
const mecodeUpdates = (() => {
  const hour = 3600000, prefix = "mecode.updates.v1.", repo = "https://github.com/Durruz/mecode/releases";
  const invoke = (action, version, confirm = false) => settingInvoke("updates_control", { action, version, confirm });
  const el = id => document.getElementById(id);
  const get = k => { try { return localStorage.getItem(prefix + k); } catch { return null; } };
  const set = (k, v) => { try { localStorage.setItem(prefix+k, v); } catch {} };
  const status = {
    idle:tr("Проверить"), checking:tr("Проверка…"), fresh:tr("Актуальная"), available:tr("Доступна"), later:tr("Позже"),
    downloading:tr("Загрузка…"), verifying:tr("Проверка файла…"), ready:tr("Установить"), waiting:tr("Ждём задачи"),
    installing:tr("Перезапуск…"), error:tr("Ошибка"), offline:tr("Нет связи"), done:tr("Обновлено"), skipped:tr("Пропущено")
  };
  const icons = {
    refresh:"M20 5v6h-6 M4 19v-6h6 M4.5 9a8 8 0 0 1 15-1l.5 3 M4 13l.5 3a8 8 0 0 0 15-1",
    back:"M9 5 4 10l5 5 M4 10h10a5 5 0 0 1 0 10h-2",
    download:"M12 3v12m-5-5 5 5 5-5 M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4",
    clock:"M12 6v6l4 2 M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0",
    news:"M5 3h14v18H5z M9 8h6 M9 12h6 M9 16h4", close:"M6 6l12 12M6 18 18 6",
    check:"M20 6 9 17l-5-5", select:"M9 6l6 6-6 6", external:"M14 4h6v6m0-6L9 15 M10 5H4v15h15v-6"
  };
  let info, chip, pop, host, initTask, checkTask, rows = [], state = "idle", page = "home", selected;
  let error = "", busy = "", percent = 0, queued = false, interrupted = false;
  let timer, poll, reminder, operation = 0, cancelRequested = false;
  const beta=()=>get("channel")==="beta";
  const latest = () => rows.find(r => !r.preview||beta());
  const inflight = () => ["downloading","verifying","installing","ready","waiting"].includes(state);
  const sizeLabel = n => (n / 1048576).toLocaleString(uiLocale, {maximumFractionDigits:1}) + tr(" МБ");
  const automatic = () => get("auto") === "on" || (info?.defaultProfile && get("auto") !== "off");
  function summary() {
    if (info?.manual) return tr("Вручную");
    if (state === "available") return tr("Есть ") + latest().version;
    if (state === "downloading" && percent) return tr("Загрузка ") + percent + "%";
    return status[state];
  }
  function decide(manual) {
    const r = latest();
    if (!r?.newer) return "fresh";
    if (!manual && get("skip") === r.version) return "skipped";
    if (!manual && get("remindVersion") === r.version && Number(get("remind")) > Date.now()) return "later";
    return "available";
  }
  function history() {
    try {const entries = JSON.parse(get("history") || "[]");return Array.isArray(entries) ? entries.slice(0,12) : [];}
    catch {return [];}
  }
  function init() {
    if (!window.__TAURI__?.core?.invoke || window.MECODE_PHONE) return;
    if (!initTask) initTask = start();
    return initTask;
  }
  async function start() {
    chip = el("update-chip"); pop = el("update-pop");
    if (!chip || !pop) return;
    try { info = await invoke("info"); }
    catch (e) { error = errorText(e);state = "error";paint();initTask=null;return; }
    el("update-version").textContent = "v"+info.current;
    chip.hidden = false;
    const pending = !info.manual && get("pending");
    if (pending) {
      interrupted = pending !== info.current;
      if (!interrupted) {
        set("history", JSON.stringify([{v:info.current,time:Date.now()}, ...history()]));
        state = "done";
      } else {
        state = "error";error = tr("Обновление не завершилось. Текущая версия сохранена. Проверьте обновления ещё раз.");
      }
      set("pending","");
    }
    try {
      const cache = !info.manual && JSON.parse(get("last") || "null");
      if (cache && cache.current === info.current && Array.isArray(cache.rows)) {
        rows = cache.rows.filter(r => typeof r.version === "string" && /^\d+\.\d+\.\d+(?:-[\w.-]+)?$/.test(r.version));
        if (!pending && rows.length) state = decide(false);
      }
    } catch {}
    chip.addEventListener("click", () => pop.hidden ? open() : close());
    chip.addEventListener("keydown", e => {
      if (e.key==="ArrowUp" || e.key==="ArrowDown") { e.preventDefault();open(e.key==="ArrowUp"); }
    });
    document.addEventListener("pointerdown", e => {
      if (!pop.hidden && !chip.contains(e.target) && !pop.contains(e.target)) close(false);
    },true);
    document.addEventListener("focusin",e => {
      if (!pop.hidden && !pop.contains(e.target) && !chip.contains(e.target)) close(false);
    });
    pop.addEventListener("keydown", e => {
      if(e.key==="Escape") {
        e.preventDefault();e.stopPropagation();
        if (page !== "home") go("home"); else close();
      }
      if (!["ArrowDown","ArrowUp","Home","End"].includes(e.key)) return;
      e.preventDefault();
      const buttons = [...pop.querySelectorAll("button:enabled")];
      const i = buttons.indexOf(document.activeElement);
      const n = e.key==="Home"?0:e.key==="End"?buttons.length-1:(i+(e.key==="ArrowUp"?-1:1)+buttons.length)%buttons.length;
      buttons[n]?.focus();
    });
    window.addEventListener("resize", place);
    new ResizeObserver(place).observe(chip);
    if (info.manual) { paint(); return; }
    const background = () => {
      if (!automatic() || inflight() || interrupted || checkTask || !pop.hidden || (host?.isConnected && el("settings-dialog").open)) return;
      if (Date.now() - Number(get("checked")) >= 6*hour || !rows.length) void check(false);
    };
    setInterval(background, 15*60000);
    if (!pending) setTimeout(background, 2000);
    scheduleReminder();paint();
    try {
      const p=await invoke("progress");
      if (p.ready && !inflight()) {
        const known=rows.find(r=>r.version===p.ready);
        if(known){selected=known;state="ready";paint();}
        else await invoke("cancel");
      }
    } catch {}
  }
  function place() {
    if (!pop || pop.hidden) return;
    if (!chip.getClientRects().length) {close(false);return;}
    const r=chip.getBoundingClientRect();
    const scale=pop.currentCSSZoom || parseFloat(getComputedStyle(document.documentElement).zoom) || 1;
    const width=Math.min(316,innerWidth/scale-16);
    const x=Math.max(8,Math.min(r.left/scale,innerWidth/scale-width-8));
    pop.style.width=width+"px";
    pop.style.maxHeight=Math.min(490,Math.max(120,r.top/scale-18))+"px";
    pop.style.left=x+"px";
    pop.style.top=Math.max(6,r.top/scale-pop.offsetHeight-8)+"px";
  }
  function open(last=false) {
    page="home";pop.hidden=false;chip.setAttribute("aria-expanded","true");paint();
    const buttons=[...pop.querySelectorAll("button:enabled")];
    buttons.at(last?-1:0)?.focus({preventScroll:true});
  }
  function close(focus=true) {
    pop.hidden=true;chip.setAttribute("aria-expanded","false");
    if(focus) chip.focus({preventScroll:true});
  }
  function go(next) {page=next;paint();}
  async function check(manual=true, after="home") {
    if (checkTask || inflight() || !info) return checkTask;
    interrupted=false;state="checking";error="";page=after;paint();
    checkTask=(async()=>{
      try {
        rows=await invoke("list");nativeCatalog=true;
        set("checked",String(Date.now()));
        // The cache is for display only. Rust always requires a fresh release for installation.
        set("last",JSON.stringify({current:info.current,rows:rows.slice(0,25).map(r=>({...r,notes:r.notes.slice(0,1000)}))}));
        state=decide(manual);scheduleReminder();
      } catch(e) {error=errorText(e);state="offline";}
      finally {checkTask=null;paint();}
    })();
    return checkTask;
  }
  function uiBlock() {
    if(window.mecodeDesk?.busy())return tr("Дождитесь завершения проверок проекта.");
    if ([...editorRooms.values()].some(files=>[...files.values()].some(f=>f.dirty||f.saving))) return tr("Сохраните изменения в редакторе.");
    if (configsBusy || creatingRoom || sending.size || savingTarget.size) return tr("Дождитесь сохранения изменений.");
    if ([...pendingFiles.values()].some(files=>files.length)) return tr("Отправьте или уберите вложения из черновиков.");
    if (!connected) return tr("Дождитесь подключения к ядру Mecode.");
    if (document.querySelector("dialog[open]:not(#settings-dialog)")) return tr("Завершите работу с открытым окном.");
    return "";
  }
  function save() {
    drafts.set(activeId,draft.value);
    for(const pane of openPanes())drafts.set(pane.id,pane.input.value);
    drafts.beforeUpdate();
    workspaceReviewNotes.beforeUpdate();
    saveChatGrid();
    if(activeId)localStorage.setItem("mecode.room",activeId);
    else localStorage.removeItem("mecode.room");
  }
  async function attempt() {
    if (state!=="ready" && state!=="waiting") return;
    const id=++operation;
    clearTimeout(timer);
    try {
      const blocker=uiBlock() || await invoke("busy") || uiBlock();
      if(id!==operation) return;
      if(blocker) {
        if(busy!==blocker || state!=="waiting") {busy=blocker;state="waiting";paint();}
        if(queued) timer=setTimeout(attempt,2500);
        return;
      }
      save();
      localStorage.setItem(prefix+"pending",selected.version);
      state="installing";busy="";paint();
      document.body.inert=true;
      const reply=await invoke("install",selected.version,true);
      if(reply?.busy) {
        set("pending","");state="waiting";busy=reply.busy;
        if(queued)timer=setTimeout(attempt,2500);
      }
    } catch(e) {
      if(id!==operation)return;
      set("pending","");state="ready";error=errorText(e);queued=false;
    } finally {document.body.inert=false;paint();}
  }
  async function cancel() {
    ++operation;queued=false;cancelRequested=true;clearTimeout(timer);clearInterval(poll);
    try {await invoke("cancel");state=decide(true);error="";}
    catch(e){state="error";error=errorText(e);}
    selected=null;busy="";page="home";paint();
  }
  async function download(r,confirmed=false) {
    if (inflight() || checkTask || !r || !r.signed || (r.preview&&!beta()) || !r.newer&&!r.rollback) return;
    if ((info.portable||r.rollback||r.preview)&&!confirmed) {selected=r;go("confirm");return;}
    const id=++operation;
    selected=r;state="downloading";page="home";queued=false;error="";busy="";percent=0;cancelRequested=false;
    paint();
    try {
      // Refresh native allowlist on first use after restoring the display cache.
      if(!nativeCatalog) {
        const fresh=await invoke("list");
        if(id!==operation)return;
        const match=fresh.find(v=>v.version===r.version && v.signed && !!v.preview===!!r.preview && (!v.preview||beta()) && v.rollback===r.rollback);
        if(!match) throw Error(tr("Список выпусков изменился. Повторите проверку."));
        rows=fresh;nativeCatalog=true;selected=match;
      }
      poll=setInterval(async()=>{
        if(id!==operation || !["downloading","verifying"].includes(state))return;
        try {
          const p=await invoke("progress");
          if(id!==operation || !["downloading","verifying"].includes(state))return;
          percent=p.total?Math.min(100,Math.floor(100*p.received/p.total)):0;
          if(p.checking)state="verifying";
          el("update-status").textContent=summary();
          for(const box of [host,pop]) {
            if(!box?.isConnected)continue;
            const label=box.querySelector(".update-progress-label"),bar=box.querySelector("progress");
            if(label) label.textContent=p.checking?tr("Проверяем подпись…"):(p.total?sizeLabel(p.received)+tr(" из ")+sizeLabel(p.total)+" · "+percent+"%":tr("Подготовка загрузки…"));
            if(bar && p.total)bar.value=percent;
          }
        } catch {}
      },200);
      await invoke("download",selected.version,confirmed);
      if(id!==operation||cancelRequested)return;
      clearInterval(poll);state="ready";paint();
      await attempt();
    } catch(e) {
      if(id!==operation)return;
      clearInterval(poll);error=errorText(e);state="error";paint();
    }
  }
  let nativeCatalog=false;
  function paint() {
    if(!chip || !pop) return;
    if(info) {
      const text=summary();
      el("update-status").textContent=text;
      chip.title="Mecode "+info.current+" · "+text;
      chip.dataset.ready=["available","ready","done"].includes(state)?"yes":"no";
    }
    for (const box of [pop,host]) {
      if(!box?.isConnected || box.hidden)continue;
      const focus=box.contains(document.activeElement);
      const old=focus?document.activeElement?.dataset.action:null;
      box.replaceChildren();
      const p=(text,cls="")=>box.append(node("p",cls,text));
      const row=(icon,title,action,fn,side,primary=false)=>{
        const btn=node("button","update-row"+(primary?" selected":""));
        btn.type="button";btn.dataset.action=action;
        const svg=document.createElementNS("http://www.w3.org/2000/svg","svg");
        svg.setAttribute("viewBox","0 0 24 24");svg.setAttribute("aria-hidden","true");
        for(const [k,v] of Object.entries({stroke:"currentColor",fill:"none","stroke-width":"1.75","stroke-linecap":"round","stroke-linejoin":"round"}))svg.setAttribute(k,v);
        const path=document.createElementNS(svg.namespaceURI,"path");
        path.setAttribute("d",icons[icon]);svg.append(path);
        if(icon==="refresh"&&!fn)svg.classList.add("update-spin");
        btn.append(svg,node("span","",title));if(side)btn.append(node("small","",side));
        if(fn)btn.onclick=fn;else btn.disabled=true;
        box.append(btn);
      };
      const back=(to="home")=>row("back",tr("Назад"),"back",()=>go(to));
      const title=t=>box.append(node("h4","",t));
      const external=r=>row("external",tr("Открыть выпуск на GitHub"),"github",()=>openMecodeUrl(repo+"/tag/v"+r.version));
      const versions=()=>row("back",tr("Другие версии"),"versions",()=>{
        if(!rows.length || !nativeCatalog)void check(true,"versions");else go("versions");
      });
      const choose=r=>{selected=r;go("details");};
      const install=r=>row("download",(r.rollback?tr("Вернуться к "):tr("Обновить до "))+r.version,"download",()=>download(r),r.size?sizeLabel(r.size):"",true);
      const list=preview=>{
        const filtered=rows.filter(r=>r.preview===preview);
        if(!filtered.length && state!=="checking")p(tr("Нет доступных выпусков."));
        for (const r of filtered) {
          const label=r.version===info.current?tr("Установлена"):r.preview?tr("Тестовая"):!r.signed?tr("Вручную"):r.rollback?tr("Откат"):!r.newer?tr("Вручную"):r===latest()?tr("Последняя"):tr("Доступна");
          row(r.version===info.current?"check":"news","v"+r.version,"version-"+r.version,()=>choose(r),label);
        }
      };
      if(!info) {p(error||tr("Получаем версию…"));continue;}
      if (info.manual) {
        title(tr("Установлена версия ")+info.current);
        p(tr("Для обновления закройте Mecode и замените файл приложения новой версией для Linux."));
        row("external",tr("Выпуски на GitHub"),"github",()=>openMecodeUrl(repo));
        continue;
      }
      if(page==="versions" || page==="preview"){
        title(page==="preview"?tr("Предварительные версии"):tr("Другие версии"));
        if(state==="checking")p(tr("Проверяем GitHub…"));
        if(error)p(error);
        list(page==="preview");box.append(node("hr"));
        if(page==="versions" && rows.some(r=>r.preview))row("select",tr("Предварительные версии"),"preview",()=>go("preview"));
        if(state!=="checking")row("refresh",tr("Обновить список"),"list",()=>check(true,page));
        row("external",tr("Все выпуски на GitHub"),"all",()=>openMecodeUrl(repo));
        back(page==="preview"?"versions":"home");
      }else if(page==="details" && selected){
        const r=selected;title("Mecode "+r.version+(r.date?" · "+r.date:""));
        if(r.version===info.current)p(tr("Установленная версия."));
        else if(r.signed && (!r.preview||beta()) && (r.newer||r.rollback))install(r);
        else p(r.preview?tr("Предварительный выпуск. Доступна ручная установка."):tr("Для этой версии доступна только ручная установка через GitHub."));
        if(r.notes)p(r.notes.replace(/\[([^\]]+)\]\([^)]+\)/g,"$1").replace(/^#+\s*/gm,"").replace(/\*\*/g,""),"update-notes");
        external(r);back(r.preview?"preview":"versions");
      }else if(page==="confirm" && selected){
        title(tr("Установка Mecode ")+selected.version);
        if(selected.preview)p(tr("Предварительная версия может содержать ошибки. Создайте резервную копию перед установкой."));
        if(info.portable)p(globalThis.MECODE_OS==="linux"?tr("После проверки подписи Mecode заменит текущий файл AppImage."):tr("Открыта отдельная копия Mecode. Установщик обновит приложение Windows для текущего пользователя. Эта копия останется в своей папке."));
        if(selected.rollback)p(tr("Перед откатом Mecode создаст копию чатов, настроек и вложений в папке update-backups профиля. Храните её локально."));
        p(tr("После проверки файла Mecode перезапустится, если нет активных задач."));
        row("download",selected.rollback?tr("Создать копию и вернуться"):tr("Установить и перезапустить"),"confirm",()=>download(selected,true),null,true);
        row("close",tr("Отмена"),"back",()=>go("home"));
      }else{
        title(tr("Установлена версия ")+info.current);
        if(error)p(error);
        if(state==="checking")row("refresh",tr("Проверка обновлений…"),"checking",null);
        else if(state==="downloading"||state==="verifying"){
          p(summary(),"update-progress-label");const bar=node("progress");bar.max=100;bar.setAttribute("aria-label",tr("Загрузка Mecode"));
          if(percent)bar.value=percent;box.append(bar);
          row("close",tr("Отменить загрузку"),"cancel",cancel);
        }else if(state==="installing")row("refresh",tr("Перезапуск Mecode…"),"installing",null);
        else if(state==="waiting" || state==="ready"){
          p(tr`Версия ${selected.version} загружена и проверена.`);
          if(busy)p(busy);
          if(state==="waiting" && !queued)row("clock",tr("Установить после завершения"),"queue",()=>{queued=true;paint();void attempt();},null,true);
          if(queued)row("clock",tr("Ждём завершения задач"),"wait",null);
          else row("refresh",state==="ready"?tr("Установить и перезапустить"):tr("Проверить и установить"),"install",attempt,null,state==="ready");
          row("clock",tr("Позже"),"later",()=>{queued=false;clearTimeout(timer);++operation;busy="";state="ready";paint();if(box===pop)close();});
          row("close",tr("Удалить загруженный пакет"),"cancel",cancel);
        }else{
          const r=latest();
          if(state==="available" && r) {
            if(r.preview)p(tr("Предварительная версия · Beta"));
            if(r.signed){install(r);p(tr("После загрузки приложение перезапустится, если все задачи завершены."),"update-footnote");}
            else {p(tr`Версия ${r.version} доступна для ручной установки.`);external(r);}
            row("news",tr("Что нового"),"notes",()=>choose(r));
            row("clock",tr("Напомнить через час"),"remind",()=>{
              set("remindVersion",r.version);set("remind",String(Date.now()+hour));
              state="later";scheduleReminder();paint();if(box===pop)close();
            });
            row("close",tr("Пропустить эту версию"),"skip",()=>{set("skip",r.version);state="skipped";paint();});
          }else if(state==="fresh")p(tr("Установлена последняя стабильная версия."));
          else if(state==="done")p(tr`Mecode успешно обновлён до ${info.current}.`);
          else if(state==="skipped" || state==="later")p(state==="later"?tr("Напомним об обновлении позже."):tr`Версия ${r?.version} пропущена. Ручная проверка покажет её снова.`);
          row("refresh",["error","offline"].includes(state)?tr("Повторить проверку"):tr("Проверить обновления"),"check",()=>check(true));
          versions();
        }
        if(box===host){
          const last=Number(get("checked"));
          if(last)p(tr("Последняя успешная проверка · ")+new Date(last).toLocaleString(uiLocale),"update-footnote");
          box.append(node("hr"));
          if(!inflight()&&state!=="checking")row("select",tr("Канал обновлений"),"channel",()=>{
            set("channel",beta()?"stable":"beta");
            if(rows.length)state=decide(true);
            paint();
            if(!rows.length)void check(true);
          },beta()?"Beta":tr("Стабильный"));
          row("clock",tr("Проверять в фоне раз в 6 часов"),"automatic",()=>{
            set("auto",automatic()?"off":"on");paint();if(automatic()&&!inflight())void check(false);
          },automatic()?tr("Вкл."):tr("Выкл."));
          if(!inflight()&&state!=="checking")row("external",tr("Все выпуски на GitHub"),"all",()=>openMecodeUrl(repo));
          const entries=history();
          if(entries.length){title(tr("История обновлений"));for(const h of entries)p("v"+h.v+" · "+new Date(h.time).toLocaleString(uiLocale),"update-footnote");}
        }
      }
      if(focus){
        const buttons=[...box.querySelectorAll("button:enabled")];
        const target=buttons.find(b=>b.dataset.action===old)||buttons[0];
        if(!target){box.tabIndex=-1;box.focus({preventScroll:true});}else target.focus({preventScroll:true});
      }
    }
    place();
  }
  function scheduleReminder(){
    clearTimeout(reminder);
    if(state==="later")reminder=setTimeout(()=>{if(state==="later"){state=decide(false);paint();}},Math.max(1,Number(get("remind"))-Date.now()+100));
  }
  return {init,mount(box){host=box;page="home";void init();paint();requestAnimationFrame(paint);}};
})();
