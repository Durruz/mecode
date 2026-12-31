'use strict';

// Collapse only the history groups the user chooses. Search always looks through all groups.
function historyKeys() {
  try {
    const saved=JSON.parse(localStorage.getItem("mecode.history.collapsed"));
    return new Set(Array.isArray(saved) ? saved.filter(k=>typeof k==="string") : []);
  } catch { return new Set(); }
}
const collapsedHistory = historyKeys();
let historyProjects = localStorage.getItem("mecode.history.projects")==="true";
// Обычно в строке одно название. С подробностями под ним видны папка и время.
let historyDetailed = localStorage.getItem("mecode.history.details")==="true";
document.addEventListener("DOMContentLoaded", () => {
  const projects=$("history-projects"), detailed=$("history-detailed");
  function sync() {
    projects.setAttribute("aria-pressed",String(historyProjects));
    detailed.setAttribute("aria-pressed",String(historyDetailed));
  }
  projects.onclick=()=>{
    historyProjects=!historyProjects;
    localStorage.setItem("mecode.history.projects",String(historyProjects));
    sync(); renderRooms();
  };
  detailed.onclick=()=>{
    historyDetailed=!historyDetailed;
    localStorage.setItem("mecode.history.details",String(historyDetailed));
    sync(); renderRooms();
  };
  sync();
});
function historyDropTarget(element,workspace) {
  element.addEventListener("dragover",event=>{
    if (!event.dataTransfer.types.includes("text/mecode-room")) return;
    event.preventDefault();
    event.dataTransfer.dropEffect="move";
    element.classList.add("drop-over");
  });
  element.addEventListener("dragleave",event=>{
    if (!element.contains(event.relatedTarget)) element.classList.remove("drop-over");
  });
  element.addEventListener("drop",event=>{
    element.classList.remove("drop-over");
    const id=event.dataTransfer.getData("text/mecode-room");
    if (!id || !rooms.has(id)) return;
    event.preventDefault(); event.stopPropagation();
    if (workspaceKey(rooms.get(id).workspace)!==workspaceKey(workspace)) void moveRoomToProject(id,workspace);
  });
}
// The same project keeps the same dot colour in every chat and after a restart.
function projectHue(workspace) {
  const hues=[22,48,148,178,222,258,298,345];
  let hash=7;
  for (const char of workspaceKey(workspace||"")) hash=(hash*31+char.codePointAt(0))>>>0;
  return hues[hash%hues.length];
}
function sidebarGlyph(name) {
  const paths = {
    pin:"M9 3h6l-1 6 4 4v2H6v-2l4-4z M12 15v6",
    tune:"M3 7h3m5 0h10M3 17h10m5 0h3M11 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0M18 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0",
    find:"M17 17l4 4M18 10.5A7.5 7.5 0 1 1 3 10.5a7.5 7.5 0 1 1 15 0",
    sort:'M4 6h11M4 11h7M4 16h4m10-9v12m-4-4 4 4 4-4',
    more:'M5 12h.1m6.9 0h.1m6.9 0h.1',
    branch:'M6 4v11m0 0a2.5 2.5 0 1 0 .1 0M18 3a3 3 0 1 0 .1 0M18 9q0 7-10 7',
    clock:'M12 3a9 9 0 1 0 .1 0M12 7v5l3 2',
    ask:'M12 3a9 9 0 1 0 .1 0M9.7 9.4a2.4 2.4 0 1 1 3.4 2.2c-.7.4-1.1.9-1.1 1.7M12 16.6h.1',
    busy:'M3 13h4l3-9 4 16 3-10 2 3h2',
    down:'m6 9 6 6 6-6',
    draft:'M4 20h4L19 9l-4-4L4 16zM13 7l4 4',
  };
  const svg = document.createElementNS('http://www.w3.org/2000/svg','svg');
  const path = document.createElementNS(svg.namespaceURI,'path');
  for(const [k,v] of Object.entries({viewBox:'0 0 24 24',width:16,height:16,'aria-hidden':true,fill:'none',stroke:'currentColor','stroke-width':name==='more'?3.4:1.9,'stroke-linecap':'round','stroke-linejoin':'round'})) svg.setAttribute(k,v);
  path.setAttribute('d',paths[name]);svg.append(path);return svg;
}
// Чат в отдельной ветке Git живёт в своей папке: <данные Mecode>/worktrees/<чат>-<время>.
function roomOwnBranch(room) {
  return /[\\/]worktrees[\\/][0-9a-z]+-[0-9a-f]{8,}(?=[\\/]|$)/i.test(room.workspace||"");
}
// Чат остановился и ждёт человека: режим просит решения или агент закончил вопросом, который ещё не открывали.
function roomAsks(room) {
  const run=modeState(room);
  if (run?.asks) return run.title;
  if (run || room.busy.length || room.queued?.length || !roomIsUnread(room)) return "";
  return notices.find(notice=>notice.room===room.id)?.kind==="input" ? tr("Нужен ответ") : "";
}
// Одно состояние на чат, самое важное: ждёт человека, работает, в очереди, есть новое, лежит в отдельной ветке.
const roomSignals=["ask","busy","queue","new","branch"];
function roomSignal(room) {
  const run=modeState(room), asks=roomAsks(room);
  if (asks) return {kind:"ask",title:asks};
  if (run || room.busy.length) return {kind:"busy",title:run?.title||tr("Агент работает")};
  if (room.queued?.length) return {kind:"queue",title:tr("В очереди")};
  if (roomIsUnread(room)) return {kind:"new",title:tr("Непрочитанные сообщения")};
  if (room.branch) return {kind:"branch",title:tr`Ветка: ${rooms.get(room.branch.room)?.title || tr("исходный чат")} · №${room.branch.seq}`};
  return roomOwnBranch(room) ? {kind:"branch",title:tr("Отдельная ветка Git")} : null;
}

let foldedRooms=new Set();
try { foldedRooms=new Set(JSON.parse(localStorage.getItem("mecode.history.folded"))||[]); } catch { /* список просто раскрыт */ }
// Чат, созданный из другого, лежит под ним. Семья стоит там, где стоял бы самый свежий её чат.
function roomFamilies(sorted) {
  const listed=new Map(sorted.map(room=>[room.id,room])), kids=new Map(), roots=new Map();
  const above=new Map(sorted.map(room=>{
    const line=new Set();
    for (let id=pinnedRooms.has(room.id) ? null : room.parent_id; id && !line.has(id); id=rooms.get(id)?.parent_id) line.add(id);
    // Архивный или спрятанный чат посередине семью не разрывает.
    return [room.id,line.has(room.id) ? null : [...line].find(id=>listed.has(id))||null];
  }));
  for (const room of sorted) {
    const parent=above.get(room.id);
    if (parent) kids.set(parent,[...(kids.get(parent)||[]),room]);
    let root=room.id;
    while (above.get(root)) root=above.get(root);
    if (!roots.has(root)) roots.set(root,{room:listed.get(root),lead:room});
  }
  return {roots:[...roots.values()],kids,above};
}
// Свёрнутый чат показывает и то, что происходит у спрятанных под ним.
function familySignal(room, kids) {
  let best=roomSignal(room);
  const rank=signal=>signal ? roomSignals.indexOf(signal.kind) : roomSignals.length;
  const look=id=>{
    for (const child of kids.get(id)||[]) {
      const signal=roomSignal(child);
      if (signal && signal.kind!=="branch" && rank(signal)<rank(best)) best={kind:signal.kind,title:`${child.title} · ${signal.title}`};
      look(child.id);
    }
  };
  if (foldedRooms.has(room.id)) look(room.id);
  return best;
}
function familySize(room, kids) {
  return (kids.get(room.id)||[]).reduce((sum,child)=>sum+1+familySize(child,kids),0);
}

// Всё, от чего зависит вид строки. Пока это прежнее, строка остаётся в списке нетронутой.
function roomRowKey(room, view, today) {
  return [room.title,room.workspace,Math.floor(roomStamp(room)/60000),today,roomIsUnread(room),room.id===activeId,hasRoomDraft(room.id),pinnedRooms.has(room.id),
    view.signal?.kind,view.signal?.title,view.kids,view.folded].join("\u0001");
}
function roomSignalMark(signal) {
  const mark=node("span",{ask:"room-working is-asking",busy:"room-working",queue:"room-working is-queued",new:"room-unread-dot",branch:"room-origin"}[signal.kind]);
  mark.title=signal.title;
  if (signal.kind==="new") mark.setAttribute("aria-hidden","true");
  else mark.setAttribute("aria-label",signal.title);
  if (signal.kind!=="new" && signal.kind!=="busy") mark.append(sidebarGlyph({ask:"ask",queue:"clock",branch:"branch"}[signal.kind]));
  return mark;
}
function renderRoomRow(room, view, focus={}) {
  const row=node("div","room-row"), unread=roomIsUnread(room), stamp=roomStamp(room);
  row.classList.toggle("unread",unread);
  const button=node("button","room-button");
  button.type="button";
  button.dataset.room=room.id;
  button.draggable=Boolean(window.__TAURI__?.core?.invoke);
  button.setAttribute("aria-current",String(room.id===activeId));
  const copy=node("span","history-copy"), details=node("span","history-details");
  const folder=node("span","history-folder",shortWorkspace(room.workspace)), dot=node("i","history-dot");
  dot.style.setProperty("--project-hue",projectHue(room.workspace));
  details.append(dot,folder);
  let when="";
  if (stamp) {
    const date=new Date(stamp), day=roomDayGroup(stamp);
    const label=day===tr("Сегодня") ? clock.format(date) : date.toLocaleDateString(uiLocale,{day:"numeric",month:"short"});
    const time=node("time","",label);
    time.dateTime=date.toISOString();
    details.append(time);
    when=day===tr("Сегодня") ? label : `${label}, ${clock.format(date)}`;
  }
  copy.append(node("span","room-name",room.title),details);
  // Папка, время и ветка видны при наведении: в строке стоит только название.
  button.title=[room.title,room.workspace||tr("Без папки"),when,view.signal?.title].filter(Boolean).join(" · ");
  button.setAttribute("aria-label",[unread?tr`${room.title}, есть непрочитанные сообщения`:room.title,shortWorkspace(room.workspace),view.signal?.kind!=="new"&&view.signal?.title].filter(Boolean).join(", "));
  const draft=node("span","room-draft");
  draft.append(sidebarGlyph("draft"));
  draft.title=tr("Черновик");
  draft.setAttribute("aria-label",draft.title);
  draft.hidden=!hasRoomDraft(room.id);
  button.append(copy,draft);
  if (view.signal) button.append(roomSignalMark(view.signal));
  button.addEventListener("dragstart",event=>{
    event.dataTransfer.setData("text/mecode-room",room.id);
    event.dataTransfer.effectAllowed="move";
    button.classList.add("dragging");
  });
  button.addEventListener("dragend",()=>button.classList.remove("dragging"));
  if (view.kids) {
    const fold=node("button","room-fold");
    fold.type="button";
    fold.title=view.folded ? tr`Показать чаты внутри: ${view.kids}` : tr("Свернуть чаты внутри");
    fold.setAttribute("aria-label",`${fold.title} · ${room.title}`);
    fold.setAttribute("aria-expanded",String(!view.folded));
    fold.append(sidebarGlyph("down"));
    fold.addEventListener("click",()=>{
      if (!foldedRooms.delete(room.id)) foldedRooms.add(room.id);
      localStorage.setItem("mecode.history.folded",JSON.stringify([...foldedRooms].filter(id=>rooms.has(id))));
      renderRooms();
      $("room-list").querySelector(`.room-button[data-room="${CSS.escape(room.id)}"]`)?.parentElement.querySelector(".room-fold")?.focus();
    });
    row.append(fold);
  }
  const pinned=pinnedRooms.has(room.id), pin=node("button","room-pin");
  pin.type="button";
  pin.dataset.room=room.id;
  pin.setAttribute("aria-pressed",String(pinned));
  pin.title=pinned ? tr("Открепить чат") : tr("Закрепить чат");
  pin.setAttribute("aria-label",`${pin.title}: ${room.title}`);
  pin.innerHTML=PIN_ICON;
  pin.addEventListener("click",()=>togglePinnedRoom(room.id));
  const more=node("button","room-more");
  more.append(sidebarGlyph("more"));
  more.type="button";
  more.dataset.room=room.id;
  more.title=tr("Действия с чатом");
  more.setAttribute("aria-label",tr`Действия с чатом «${room.title}»`);
  more.setAttribute("aria-haspopup","menu");
  more.setAttribute("aria-controls","room-menu");
  more.setAttribute("aria-expanded",String(roomMenuTarget===room.id && !roomMenu.hidden));
  more.addEventListener("click",event=>{
    event.stopPropagation();
    if (roomMenuTarget===room.id && !roomMenu.hidden) closeRoomMenu();
    else openRoomMenu(room.id,{trigger:more});
  });
  row.addEventListener("contextmenu",event=>{
    event.preventDefault();
    openRoomMenu(room.id,{trigger:more,point:{x:event.clientX,y:event.clientY}});
  });
  row.append(button,pin,more);
  const target=focus.pin===room.id ? pin : focus.more===room.id ? more : focus.button===room.id ? button : null;
  if (target) queueMicrotask(()=>target.focus());
  return row;
}

// Строки списка живут между перерисовками: каждое событие чата меняет одну-две, а не все.
let shownRooms={shape:"",rows:new Map()};
function paintRoomGroups(list, sorted, query, buildRow) {
  const today=new Date().toDateString(), rows=new Map();
  // Найденные чаты идут подряд: искали конкретный, а не семью.
  const families=query ? {roots:sorted.map(room=>({room,lead:room})),kids:new Map(),above:new Map()} : roomFamilies(sorted);
  const fresh=room=>{
    const view={signal:familySignal(room,families.kids),kids:familySize(room,families.kids),folded:foldedRooms.has(room.id)};
    const key=roomRowKey(room,view,today), known=shownRooms.rows.get(room.id)||rows.get(room.id);
    const entry=known?.key===key ? known : {key,row:buildRow(room,view)};
    rows.set(room.id,entry);
    return entry;
  };
  list.classList.toggle("detailed-history",historyDetailed||Boolean(query));
  const pinned=(window.mecodeDesk?.get("folders",[])||[]).join();
  const shape=JSON.stringify([query,showArchive,historyProjects,pinned,today,[...collapsedHistory],[...foldedRooms],
    families.roots.map(({room,lead})=>[room.id,pinnedRooms.has(room.id),
      historyProjects?workspaceKey(room.workspace)+(projectForWorkspace(room.workspace)?.name||""):query?"":roomDayGroup(roomStamp(lead))]),
    sorted.map(room=>[room.id,families.above.get(room.id)])]);
  if (shape===shownRooms.shape && list.childElementCount) {
    for (const room of sorted) {
      const known=shownRooms.rows.get(room.id);
      if (!known) continue; // группа или семья свёрнута, строки ещё нет
      const next=fresh(room);
      if (next!==known) known.row.replaceWith(next.row);
    }
    shownRooms.rows=rows;
    return;
  }
  list.replaceChildren();
  if (!sorted.length) list.append(node("p","rooms-empty",query?tr("Чаты не найдены"):showArchive?tr("Архив пуст"):tr("Чатов пока нет")));
  appendRoomGroups(list,families,query,room=>fresh(room).row);
  shownRooms={shape,rows};
}
function appendRoomGroups(list, {roots,kids}, query, buildRow) {
  const pinnedLabel=tr("Закреплённые"), groups=new Map([[pinnedLabel,[]]]);
  for (const {room,lead} of roots) {
    const name=pinnedRooms.has(room.id) ? pinnedLabel : historyProjects ? "path:"+workspaceKey(room.workspace) : roomDayGroup(roomStamp(lead));
    if (!groups.has(name)) groups.set(name,[]);
    groups.get(name).push(room);
  }
  function family(room) {
    const box=document.createDocumentFragment(), children=kids.get(room.id);
    box.append(buildRow(room));
    if (children && !foldedRooms.has(room.id)) {
      const nest=node("div","room-nest");
      for (const child of children) nest.append(family(child));
      box.append(nest);
    }
    return box;
  }
  const pinnedFolders=new Set(window.mecodeDesk?.get("folders",[])||[]);
  const rank=([k,list])=>k===pinnedLabel?0:k.startsWith("path:")&&pinnedFolders.has(list[0]?.workspace)?1:2;
  for (const [label,items] of [...groups].sort((a,b)=>rank(a)-rank(b))) {
    if (!items.length) continue;
    const key=(showArchive?"archived:":"current:")+label;
    const heading=node(query?"div":"button","room-group-title"), group=node("div","history-stack");
    const count=node("span","history-total",String(items.reduce((sum,room)=>sum+1+familySize(room,kids),0)));
    if (label===pinnedLabel) {
      const marker=node("span","history-pinned");marker.innerHTML=PIN_ICON;heading.append(marker);
    }
    const path=label.startsWith("path:") && items[0].workspace;
    const title=path ? projectForWorkspace(path)?.name || workspaceName(path) :
      label.startsWith("path:") ? tr("Без проекта") : label;
    heading.append(node("span","history-group-label",title),count);
    // Заголовок уже называет проект, в строках его не повторяем.
    group.classList.toggle("one-project",label.startsWith("path:"));
    if (path) {
      if (pinnedFolders.has(path)) heading.prepend(sidebarGlyph("pin"));
      heading.title=path;
      historyDropTarget(heading,path);
      historyDropTarget(group,path);
    }
    if (!query) {
      heading.type="button";heading.append(sidebarGlyph("down"));
      const toggle=expand=>{
        heading.setAttribute("aria-expanded",String(expand));
        group.replaceChildren(...(expand ? items.map(family) : []));
        group.hidden=!expand;
      };
      toggle(!collapsedHistory.has(key));
      heading.addEventListener("click",()=>{
        const expand=group.hidden;
        if (expand) collapsedHistory.delete(key);else collapsedHistory.add(key);
        localStorage.setItem("mecode.history.collapsed",JSON.stringify([...collapsedHistory]));
        toggle(expand);
      });
    } else group.append(...items.map(family));
    list.append(heading,group);
  }
}
