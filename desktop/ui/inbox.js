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
const noticeKinds=[["",tr("Все")],["unread",tr("Новые")],["input",tr("Нужен ответ")],["error",tr("Ошибки")],["done",tr("Завершённые")]];
let shownNotices="";
function inboxMenu(){
  let menu=$("inbox-dialog");
  if(menu)return menu;
  menu=node("div","inbox-menu");
  menu.id="inbox-dialog";
  menu.setAttribute("popover","auto");
  menu.setAttribute("aria-label",tr("Уведомления"));
  const head=node("div","inbox-head"),filter=node("div","inbox-filter"),list=node("div","inbox-list");
  const mark=settingsButton(tr("Прочитать все"),()=>{for(const n of notices)n.read=true;saveInbox();},"inbox-read");
  head.append(node("h2","",tr("Уведомления")),mark);
  filter.setAttribute("role","group");filter.setAttribute("aria-label",tr("Отбор уведомлений"));
  for(const [kind,label] of noticeKinds){
    const chip=settingsButton(label,()=>{shownNotices=kind;draw();},"");
    chip.dataset.kind=kind;filter.append(chip);
  }
  menu.append(head,filter,list);
  document.body.append(menu);
  const day=time=>{
    const at=new Date(time),today=new Date();today.setHours(0,0,0,0);
    const days=Math.round((today-new Date(time).setHours(0,0,0,0))/86400000);
    return days===0?tr("Сегодня"):days===1?tr("Вчера"):at.toLocaleDateString(uiLocale,{weekday:"long",day:"numeric",month:"long"});
  };
  function draw(){
    const focused=list.contains(document.activeElement)&&[...list.querySelectorAll(".inbox-row")].indexOf(document.activeElement);
    mark.disabled=!notices.some(n=>!n.read);
    for(const chip of filter.children)chip.setAttribute("aria-pressed",String(chip.dataset.kind===shownNotices));
    list.replaceChildren();
    let heading="",last=null;
    for(const n of notices){
      if(shownNotices&&!(shownNotices==="unread"?!n.read:shownNotices===n.kind))continue;
      const when=day(n.at),room=rooms.get(n.room),key=[when,n.room,n.kind,n.source||n.agent,n.label].join("\n");
      // Подряд одно и то же из одного чата: одна строка со счётчиком.
      if(last?.key===key){last.same.push(n);last.badge.textContent="×"+last.same.length;last.badge.hidden=false;continue;}
      if(when!==heading){heading=when;list.append(node("h3","",when));}
      const same=[n],badge=node("b"),text=node("span"),row=settingsButton("",async()=>{
        for(const one of same)one.read=true;
        saveInbox();
        const place=noticePlaces[n.source];
        if(rooms.has(n.room)){menu.hidePopover();await selectRoom(n.room);window.mecodeViews?.revealChat();}
        else if(place){menu.hidePopover();place[1]();}
      },"inbox-row");
      row.dataset.kind=n.kind;row.classList.toggle("unread",!n.read);badge.hidden=true;
      text.append(node("strong","",(n.source?tr(n.source):names[n.agent]||tr("Агент"))+" · "+trCore(n.label)),
        node("small","",room?roomTitle(room):noticePlaces[n.source]?.[0]||tr("Чат недоступен")));
      row.append(node("i","inbox-dot"),text,badge,node("time","",new Date(n.at).toLocaleTimeString(uiLocale,{hour:"2-digit",minute:"2-digit"})));
      list.append(row);last={key,badge,same};
    }
    if(!list.childElementCount)list.append(node("p","inbox-empty",notices.length?tr("Таких уведомлений нет."):tr("Здесь появятся ответы агентов, проверки и ошибки.")));
    if(focused!==false&&focused>=0)list.querySelectorAll(".inbox-row")[focused]?.focus();
  }
  menu.addEventListener("inbox-change",()=>{if(menu.matches(":popover-open"))draw();});
  menu.addEventListener("beforetoggle",event=>{if(event.newState==="open")draw();});
  menu.addEventListener("toggle",event=>$("open-inbox").setAttribute("aria-expanded",String(event.newState==="open")));
  return menu;
}
function openInbox(){
  inboxMenu().togglePopover();
  scheduleInboxScan();
}
document.addEventListener("DOMContentLoaded",()=>{
  // Кнопка — хозяин списка: повторное нажатие закрывает его, а не открывает снова.
  $("open-inbox").popoverTargetElement=inboxMenu();
  $("open-inbox").addEventListener("click",()=>scheduleInboxScan());
  saveInbox();
});
