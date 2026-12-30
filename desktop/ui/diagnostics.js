"use strict";
(()=>{
  const {add,get,put,text,button,option,close,card,line,stat}=window.mecodeDesk;
  const native=!!window.__TAURI__?.core?.invoke;
  if(!native)return;
  const active=()=>[activeId,...openPanes().map(p=>p.id)].filter(Boolean);
  async function trim(){
    const result=await settingInvoke("trim_history",{preserve:active()});
    return result.compressed_chats;
  }
  setInterval(()=>{
    if(get("cool",false)&&!sending.size)void trim().catch(()=>{});
  },600000);
  function events(kind){
    const records=get("errors",[]);
    const time=Date.now();
    if(records[0]?.kind===kind&&time-records[0].time<5000)return;
    put("errors",[{time,kind},...records].slice(0,49));
  }
  window.addEventListener("unhandledrejection",()=>events(tr("Асинхронная операция")));
  window.addEventListener("error",()=>events(tr("Интерфейс")));
  window.addEventListener("offline",()=>events(tr("Сеть недоступна")));
  window.addEventListener("mecode-operation-error",()=>events(tr("Ошибка операции")));
  add("system",tr("Система"),async root=>{
    const percent=new Intl.NumberFormat(uiLocale,{maximumFractionDigits:1});
    const size=bytes=>bytes>=1073741824?percent.format(bytes/1073741824)+tr(" ГБ"):Math.round(bytes/1048576)+tr(" МБ");
    const cpu=stat(tr("Процессор")),ram=stat(tr("Память")),count=stat(tr("Процессов")),kept=stat(tr("Сообщений в памяти"));
    const numbers=node("div","desk-stats");numbers.append(cpu,ram,count,kept);
    const list=node("div","desk-hardware"),links=node("div"),version=node("strong","","Mecode");
    list.append(text(tr("Собираю показатели…")));
    let last=null;
    const brief=()=>({
      version:last?.version,connected:!!connected,loadedRooms:rooms.size,
      busy:[...rooms.values()].filter(r=>r.busy?.length).length,
      processes:last?.count,history:last?.history,
      providers:["codex","claude"].map(id=>({id,available:health==null?null:!!health[id]})),
      errors:get("errors",[]).map(e=>({time:e.time,kind:e.kind}))
    });
    function program(row,most){
      const item=node("details","desk-program"),head=node("summary"),bar=node("i"),level=node("b");
      level.style.width=Math.max(1,100*row.ram/most)+"%";bar.append(level);
      const name=node("span","",tr(row.name));
      if(row.processes.length>1)name.append(node("small"," ","×"+row.processes.length));
      head.append(name,bar,node("span","",percent.format(row.cpu)+"%"),node("span","",size(row.ram)));
      item.append(head);
      for(const p of row.processes){
        const one=node("div");
        one.append(node("span","","PID "+p.pid),node("span","",p.cpu==null?"—":percent.format(p.cpu)+"%"),node("span","",size(p.ram)));
        item.append(one);
      }
      return item;
    }
    async function refresh(){
      last=await settingInvoke("machine_local",{});
      if(!root.isConnected)return;
      version.textContent="Mecode "+last.version;
      cpu.value(percent.format(last.cpu)+"%");ram.value(size(last.ram));count.value(String(last.count));
      kept.value(String(last.history.resident_messages),tr("сжато чатов: ")+last.history.compressed_chats);
      list.replaceChildren(...last.programs.map(row=>program(row,last.programs[0].ram)));
      links.replaceChildren();
      for(const [id,p] of providerInfo){
        if(p.enabled===false)continue;
        const ok=!!health?.[id],state=!health?tr("Нет данных"):ok?tr("Доступен"):id==="codex"||id==="claude"?tr("Проверьте установку CLI и вход"):tr("Проверьте адрес сервера и модель");
        const dot=node("i","desk-dot");dot.dataset.state=!health?"idle":ok?"done":"failed";
        links.append(line(providerLabel(id),"",node("span","desk-state",state),dot));
      }
    }
    root.actions.append(button(tr("Нагрузка компьютера"),()=>{close();openMonitor();}),button(tr("Обновить"),refresh));
    const freed=node("small","",tr("Чаты, которые давно не открывали, лягут в сжатом виде и откроются как обычно."));
    const errors=node("div","desk-errors");
    const draw=()=>{
      const log=get("errors",[]);
      errors.replaceChildren(...log.map(entry=>{
        const row=node("div");
        row.append(node("span","",entry.kind),node("time","",new Date(entry.time).toLocaleString(uiLocale,{day:"numeric",month:"short",hour:"2-digit",minute:"2-digit"})));
        return row;
      }));
      if(!log.length)errors.append(text(tr("Ошибок пока нет.")));
    };
    draw();
    const journal=card(tr("Журнал ошибок"),tr("Время и категория последних 50 ошибок. Тексты сообщений, пути и данные входа сюда не попадают."),errors);
    const tools=node("div","desk-row");
    tools.append(button(tr("Скопировать отчёт"),async b=>{
      await navigator.clipboard.writeText(JSON.stringify(brief(),null,2));b.textContent=tr("Скопировано");
    }),button(tr("Очистить журнал"),()=>{put("errors",[]);draw();}));
    journal.append(tools);
    root.append(numbers,card(tr("Что запущено"),tr("Mecode и всё, что он запустил. Внешние серверы сюда не входят."),list),
      card(tr("Память"),"",
        line(tr("Сжимать давние чаты"),tr("Каждые 10 минут, пока Mecode открыт."),option("",get("cool",false),v=>put("cool",v))),
        line(tr("Сжать сейчас"),freed,button(tr("Освободить память"),async()=>{const n=await trim();await refresh();freed.textContent=tr("Сжато чатов — ")+n;})),
        line(tr("Копии данных"),tr("Сохранить настройки и чаты или вернуть их из копии."),button(tr("Открыть"),()=>{close();openSettings("configs");}))),
      card(tr("Подключения"),tr("Последняя проверка. Модель при этом не вызывалась."),links,
        line(tr("Вход и лимиты"),"",button(tr("Аккаунты"),()=>{close();openSettings("accounts");})),
        line(version,"",button(tr("Обновления"),()=>{close();openSettings("updates");}))),
      journal);
    await refresh();
  },tr("Нагрузка, память и подключения"));
})();
