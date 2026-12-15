'use strict';

// Collapse only the history groups the user chooses. Search always looks through all groups.
const collapsedHistory = new Set();
function sidebarGlyph(name) {
  const paths = {
    sort:'M4 6h11M4 11h7M4 16h4m10-9v12m-4-4 4 4 4-4',
    more:'M5 12h.1m6.9 0h.1m6.9 0h.1',
    branch:'M6 4v11m0 0a2.5 2.5 0 1 0 .1 0M18 3a3 3 0 1 0 .1 0M18 9q0 7-10 7',
    clock:'M12 3a9 9 0 1 0 .1 0M12 7v5l3 2',
    busy:'M3 13h4l3-9 4 16 3-10 2 3h2',
    down:'m6 9 6 6 6-6',
  };
  const svg = document.createElementNS('http://www.w3.org/2000/svg','svg');
  const path = document.createElementNS(svg.namespaceURI,'path');
  for(const [k,v] of Object.entries({viewBox:'0 0 24 24',width:16,height:16,'aria-hidden':true,fill:'none',stroke:'currentColor','stroke-width':name==='more'?3.4:1.9,'stroke-linecap':'round','stroke-linejoin':'round'})) svg.setAttribute(k,v);
  path.setAttribute('d',paths[name]);svg.append(path);return svg;
}
function appendRoomGroups(list, sorted, query, buildRow) {
  const pinnedLabel='Закреплённые';
  const groups = new Map([[pinnedLabel,[]]]);
  for (const room of sorted) {
    const name=pinnedRooms.has(room.id) ? pinnedLabel : roomDayGroup(roomStamp(room));
    if (!groups.has(name)) groups.set(name,[]);
    groups.get(name).push(room);
  }
  for (const [label,items] of groups) {
    if (!items.length) continue;
    const key=(showArchive?'archived:':'current:')+label;
    const heading=node(query?'div':'button','room-group-title');
    const group=node('div','history-stack');
    const count=node('span','history-total',String(items.length));
    if (label===pinnedLabel) {
      const marker=node('span','history-pinned');marker.innerHTML=PIN_ICON;heading.append(marker);
    }
    heading.append(node('span','history-group-label',label),count);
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
        toggle(expand);
      });
    } else for (const item of items) group.append(buildRow(item));
    list.append(heading,group);
  }
}
