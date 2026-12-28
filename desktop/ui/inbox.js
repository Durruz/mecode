"use strict";

// Keep references and statuses only. Message bodies, paths and questions stay in chat.
function turnKind(message) {
  if(message.kind==="error")return "error";
  const mode=modeResultState(message);
  if(mode)return mode==="ok"?"done":mode==="stopped"?"stop":"input";
  return splitAgentQuestion(message.text).question || /\?\s*$/.test(message.text) ? "input" : "done";
}
function workflowNotice(run) {
  const kind={completed:"done",failed:"error",paused:"input",canceled:"stop"}[run.status];
  if(!kind)return null;
  const source=run.team?.autopilot?tr("Автопилот"):run.team?tr("Команда"):tr("Сценарий");
  const label=run.team?.awaiting?tr("Нужен ответ"):run.team&&teamPlanned(run)?tr("Проверьте план"):run.team&&run.status==="completed"?teamResultView(run).title:
    {done:tr("Завершено"),input:tr("На паузе"),error:tr("Ошибка"),stop:tr("Остановлено")}[kind];
  return {id:[run.id,run.status,run.team?run.team.turns:run.updated_at,run.completed_steps].join("/"),
    room:run.team?teamSource(run):run.room_id,kind,source,label,at:run.updated_at*1000};
}
function addNotice(list,item) {
  if(list.some(x=>x.id===item.id)) return list;
  return [{...item,read:false},...list].sort((a,b)=>b.at-a.at).slice(0,100);
}
let notices=[],inboxTimer,inboxBusy=false;
const inboxKey="mecode.inbox.v1";
let inboxSince=Date.now();
try {
  const saved=JSON.parse(localStorage.getItem(inboxKey));
  if(Array.isArray(saved?.items) && Number.isFinite(saved.since)) {
    notices=saved.items.filter(x=>x && typeof x.room==="string" && typeof x.id==="string").slice(0,100);
    inboxSince=saved.since;
  }
} catch { /* Start with an empty list if storage is unavailable. */ }
function saveInbox(){
  try {localStorage.setItem(inboxKey,JSON.stringify({since:inboxSince,items:notices}));} catch {}
  const count=notices.filter(n=>!n.read).length;
  const badge=$("inbox-count");
  badge.hidden=count===0;
  badge.textContent=String(count);
  $("open-inbox").title=count?tr("Непрочитанных уведомлений · ")+count:tr("Центр уведомлений");
  document.getElementById("inbox-dialog")?.dispatchEvent(new Event("inbox-change"));
}
function pushNotice(item) {
  const next=addNotice(notices,item);
  if(next!==notices) {notices=next;saveInbox();uiMotion.ring($("open-inbox").querySelector("svg"));}
}
function noteTurn(room,agent,message) {
  const kind=turnKind(message);
  pushNotice({id:room+"/"+agent+"/"+message.seq,room,kind,at:Date.now(),agent,
    label:modeResultState(message)?modeResultTitle(message):{input:tr("Нужен ответ"),error:tr("Ошибка"),done:tr("Ответ готов")}[kind]});
}
function trackWorkflow(run){
  const item=workflowNotice(run);
  if(!item) {scheduleInboxScan();return;}
  if(item.at>=inboxSince-1000 && rooms.has(item.room) && (notices.length<100 || item.at>notices.at(-1).at)) {
    const fresh=!notices.some(n=>n.id===item.id);
    pushNotice(item);
    if(fresh && run.team)void notifyTeam(run,item);
  }
}
// План готов, команда закончила или остановилась: окно может быть свёрнуто.
async function notifyTeam(run,item){
  const level=settingsPreferences.notifyLevel;
  if(level==="off" || item.kind==="stop" || document.hasFocus()&&!document.hidden || level==="input"&&item.kind==="done")return;
  await settingInvoke("show_windows_notification",{title:rooms.get(item.room)?.title||"Mecode",body:tr("Команда")+": "+trCore(item.label),roomId:item.room}).catch(()=>{});
}
function scheduleInboxScan(wait=2400){
  if(inboxTimer || !window.__TAURI__?.core?.invoke)return;
  inboxTimer=setTimeout(async()=>{
    inboxTimer=null;
    if(inboxBusy){scheduleInboxScan();return;}
    inboxBusy=true;
    try {
      const runs=await loadWorkflowRuns();
      for(const run of runs){trackWorkflow(run);if(run.team)paintTeamCards(run.id);}
      if(runs.some(run=>run.team))renderControls();
      watchTeams();
    } catch { /* A temporary backend disconnect must not interrupt chat. */ }
    finally {inboxBusy=false;}
  },wait);
}
// Уведомления без чата открывают свой раздел.
const noticePlaces={
  "Аккаунты":[tr("Выбор профиля"),()=>cliAccounts.open()], // i18n: источник хранится в истории уведомлений
  "Программы":[tr("Обязательные программы"),()=>openSetupWizard("check",{only:true})] // i18n: источник хранится в истории уведомлений
};
function openInbox(){
  const dialog=node("dialog","brain inbox-dialog");
  dialog.id="inbox-dialog";
  dialog.setAttribute("aria-label",tr("Центр уведомлений"));
  const head=node("div","brain-head"),controls=node("div","inbox-toolbar"),list=node("div","brain-body");
  const filter=settingsSelect([["",tr("Все")],["unread",tr("Непрочитанные")],["input",tr("Нужен ответ")],["error",tr("Ошибки")],["done",tr("Завершённые")],["stop",tr("Остановленные")]],"");
  filter.setAttribute("aria-label",tr("Отбор уведомлений"));
  const btn=(title,fn)=>settingsButton(title,fn,"bb-button");
  const mark=btn(tr("Прочитать все"),()=>{for(const n of notices)n.read=true;saveInbox();});
  controls.append(filter,mark);
  head.append(node("h2","",tr("Уведомления")),closeButton(()=>dialog.close()));
  dialog.append(head,controls,list);
  document.body.append(dialog);
  function draw(){
    list.replaceChildren();
    mark.disabled=!notices.some(n=>!n.read);
    for(const n of notices){
      if(filter.value && !(filter.value==="unread"?!n.read:filter.value===n.kind))continue;
      const room=rooms.get(n.room);
      const title=room?.title||noticePlaces[n.source]?.[0]||tr("Чат недоступен");
      const item=settingsButton("",async()=>{
        n.read=true;
        const dest=rooms.get(n.room);
        saveInbox();
        if(!dest){if(noticePlaces[n.source]){dialog.close();noticePlaces[n.source][1]();}return;}
        dialog.close();
        await selectRoom(n.room);
        window.mecodeViews?.revealChat();
      },"inbox-row");
      item.dataset.kind=n.kind;
      item.classList.toggle("unread",!n.read);
      const time=node("time","",new Date(n.at).toLocaleString(uiLocale,{day:"numeric",month:"short",hour:"2-digit",minute:"2-digit"}));
      item.append(node("strong","",(n.source?tr(n.source):names[n.agent]||tr("Агент"))+" · "+trCore(n.label)),time,node("span","",title));
      list.append(item);
    }
    if(!list.childElementCount)list.append(node("p","brain-scope",tr("Уведомлений пока нет.")));
  }
  dialog.onclose=()=>dialog.remove();
  filter.onchange=draw;
  dialog.addEventListener("inbox-change",draw);
  draw();
  dialog.showModal();
  scheduleInboxScan();
}
document.addEventListener("DOMContentLoaded",()=>{
  $("open-inbox").onclick=openInbox;
  saveInbox();
});
