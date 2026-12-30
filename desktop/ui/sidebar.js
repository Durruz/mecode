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
let historyCompact = localStorage.getItem("mecode.history.compact")==="true";
document.addEventListener("DOMContentLoaded", () => {
  const projects=$("history-projects"), compact=$("history-compact");
  function sync() {
    projects.setAttribute("aria-pressed",String(historyProjects));
    compact.setAttribute("aria-pressed",String(historyCompact));
    $("room-list").classList.toggle("compact-history",historyCompact);
  }
  projects.onclick=()=>{
    historyProjects=!historyProjects;
    localStorage.setItem("mecode.history.projects",String(historyProjects));
    sync(); renderRooms();
  };
  compact.onclick=()=>{
    historyCompact=!historyCompact;
    localStorage.setItem("mecode.history.compact",String(historyCompact));
    sync();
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
  };
  const svg = document.createElementNS('http://www.w3.org/2000/svg','svg');
  const path = document.createElementNS(svg.namespaceURI,'path');
  for(const [k,v] of Object.entries({viewBox:'0 0 24 24',width:16,height:16,'aria-hidden':true,fill:'none',stroke:'currentColor','stroke-width':name==='more'?3.4:1.9,'stroke-linecap':'round','stroke-linejoin':'round'})) svg.setAttribute(k,v);
  path.setAttribute('d',paths[name]);svg.append(path);return svg;
}
// Строки списка живут между перерисовками: каждое событие чата меняет одну-две, а не все.
let shownRooms={shape:"",rows:new Map()};
function paintRoomGroups(list, sorted, query, buildRow) {
  const today=new Date().toDateString(), rows=new Map();
  const fresh=room=>{
    const key=roomRowKey(room,today), known=shownRooms.rows.get(room.id)||rows.get(room.id);
    const entry=known?.key===key?known:{key,row:buildRow(room)};
    rows.set(room.id,entry);
    return entry;
  };
  const pinned=(window.mecodeDesk?.get("folders",[])||[]).join();
  const shape=JSON.stringify([query,showArchive,historyProjects,pinned,today,[...collapsedHistory],sorted.map(room=>[room.id,pinnedRooms.has(room.id),
    historyProjects?workspaceKey(room.workspace)+(projectForWorkspace(room.workspace)?.name||""):query?"":roomDayGroup(roomStamp(room))])]);
  if (shape===shownRooms.shape && list.childElementCount) {
    for (const room of sorted) {
      const known=shownRooms.rows.get(room.id);
      if (!known) continue; // группа свёрнута, строки ещё нет
      const next=fresh(room);
      if (next!==known) known.row.replaceWith(next.row);
    }
    shownRooms.rows=rows;
    return;
  }
  list.replaceChildren();
  if (!sorted.length) list.append(node("p","rooms-empty",query?tr("Чаты не найдены"):showArchive?tr("Архив пуст"):tr("Чатов пока нет")));
  appendRoomGroups(list,sorted,query,room=>fresh(room).row);
  shownRooms={shape,rows};
}
function appendRoomGroups(list, sorted, query, buildRow) {
  const pinnedLabel=tr('Закреплённые');
  const groups = new Map([[pinnedLabel,[]]]);
  for (const room of sorted) {
    const name=pinnedRooms.has(room.id) ? pinnedLabel : historyProjects ? "path:"+workspaceKey(room.workspace) : roomDayGroup(roomStamp(room));
    if (!groups.has(name)) groups.set(name,[]);
    groups.get(name).push(room);
  }
  const pinnedFolders=new Set(window.mecodeDesk?.get("folders",[])||[]);
  const rank=([k,list])=>k===pinnedLabel?0:k.startsWith("path:")&&pinnedFolders.has(list[0]?.workspace)?1:2;
  for (const [label,items] of [...groups].sort((a,b)=>rank(a)-rank(b))) {
    if (!items.length) continue;
    const key=(showArchive?'archived:':'current:')+label;
    const heading=node(query?'div':'button','room-group-title');
    const group=node('div','history-stack');
    const count=node('span','history-total',String(items.length));
    if (label===pinnedLabel) {
      const marker=node('span','history-pinned');marker.innerHTML=PIN_ICON;heading.append(marker);
    }
    const path=label.startsWith("path:") && items[0].workspace;
    const title=path ? projectForWorkspace(path)?.name || workspaceName(path) :
      label.startsWith("path:") ? tr("Без проекта") : label;
    heading.append(node('span','history-group-label',title),count);
    // The heading already names the project, so its rows need no second line.
    group.classList.toggle('one-project',label.startsWith('path:'));
    if(path) {
      if(pinnedFolders.has(path))heading.prepend(sidebarGlyph("pin"));
      heading.title=path;
      historyDropTarget(heading,path);
      historyDropTarget(group,path);
    }
    if (!query) {
      heading.type='button';heading.append(sidebarGlyph('down'));
      function toggle(expand) {
        heading.setAttribute('aria-expanded',String(expand));
        if (expand) {
          const rows=document.createDocumentFragment();
          for (const item of items) rows.append(buildRow(item));
          group.replaceChildren(rows);
        } else group.replaceChildren();
        group.hidden=!expand;
      }
      toggle(!collapsedHistory.has(key));
      heading.addEventListener('click',()=>{
        const expand=group.hidden;
        if (expand) collapsedHistory.delete(key);else collapsedHistory.add(key);
        localStorage.setItem("mecode.history.collapsed",JSON.stringify([...collapsedHistory]));
        toggle(expand);
      });
    } else for (const item of items) group.append(buildRow(item));
    list.append(heading,group);
  }
}
