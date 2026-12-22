"use strict";
(()=>{
  const {add,get,put,title,text,group,button,option,notify,close}=window.mecodeDesk;
  const native=!!window.__TAURI__?.core?.invoke;
  if(!native)return;
  const active=()=>[activeId,...chatPanes.map(p=>p.id)].filter(Boolean);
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
  window.addEventListener("unhandledrejection",()=>events("Асинхронная операция"));
  window.addEventListener("error",()=>events("Интерфейс"));
  window.addEventListener("offline",()=>events("Сеть недоступна"));
  window.addEventListener("mecode-operation-error",()=>events("Ошибка операции"));
  add("system","Система",async(root,room)=>{
    const line=node("div","desk-hardware");
    const stats=text("Собираю показатели…");
    const note=text("");
    const list=node("div");
    let last=null;
    const brief=()=>({
      version:last?.version,connected:!!connected,loadedRooms:rooms.size,
      busy:[...rooms.values()].filter(r=>r.busy?.length).length,
      processes:last?.processes.length,history:last?.history,
      providers:["codex","claude"].map(id=>({id,available:health==null?null:!!health[id]})),
      errors:get("errors",[]).map(e=>({time:e.time,kind:e.kind}))
    });
    async function refresh(){
      last=await settingInvoke("machine_local",{});
      if(!root.isConnected)return;
      line.replaceChildren();
      const names=["Процесс","PID","ЦП","Память"];
      for(const name of names)line.append(node("strong","",name));
      for(const p of last.processes){
        for(const v of [p.name,String(p.pid),p.cpu==null?"—":p.cpu+"%",(p.ram/1048576).toFixed(1)+" МиБ"])line.append(node("span","",v));
      }
      stats.textContent="Mecode "+last.version+" · процессов "+last.processes.length+" · сжато чатов "+last.history.compressed_chats+
        " · сообщений в памяти "+last.history.resident_messages;
      list.replaceChildren();
      for(const [id,p] of providerInfo){
        if(p.enabled===false)continue;
        const state=!health?"Нет данных":health[id]?"Доступен":id==="codex"||id==="claude"?"Проверьте установку CLI и вход":"Проверьте адрес сервера и модель";
        list.append(group(node("span","",providerLabel(id)),text(state)));
      }
    }
    root.append(title("Процессы Mecode"),stats,group(button("Обновить",refresh),button("Нагрузка компьютера",()=>{close();openMonitor();})),line,
      text("Показаны приложение и его дочерние процессы. Внешние серверы в подсчёт не входят."),
      title("Память и копии"),option("Сжимать кэш неактивных чатов каждые 10 минут",get("cool",false),v=>put("cool",v)),
      group(button("Освободить память",async()=>{const n=await trim();await refresh();note.textContent="Сжато чатов — "+n;}),
        button("Копии и восстановление",()=>{close();openSettings("configs");})),
      note,title("Подключения"),text("Последняя проверка доступности. Запрос модели не отправляется."),list,
      group(button("Аккаунты",()=>{close();openSettings("accounts");}),button("Обновления",()=>{close();openSettings("updates");})),
      title("Журнал ошибок"),text("Сохраняются время и категория последних 50 ошибок. Тексты сообщений, пути и данные входа исключены."));
    const errors=node("div","desk-errors");
    const draw=()=>{
      errors.replaceChildren();
      const log=get("errors",[]);
      if(!log.length)errors.append(text("Ошибок пока нет."));
      for(const entry of log)errors.append(text(new Date(entry.time).toLocaleString("ru-RU")+" · "+entry.kind));
    };
    draw();
    root.append(group(button("Скопировать отчёт",async b=>{
      await navigator.clipboard.writeText(JSON.stringify(brief(),null,2));b.textContent="Скопировано";
    }),button("Очистить журнал",()=>{put("errors",[]);draw();})),errors);
    await refresh();
  });
})();
