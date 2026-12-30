"use strict";
// Карточка под ответом: какие файлы изменились, на сколько строк, и кнопка «Отменить». Записывает её ядро (hub/turn_changes.rs):
// первая строка — «Изменения: +120 −30», дальше снимки папок и файлы, по одному в строке.

function parseChanges(text) {
  const lines=String(text||"").split("\n"), head=/^Изменения: \+(\d+) −(\d+)$/.exec(lines[0]); // i18n: слова ядра
  if (!head) return null;
  const parts=[], files=[];
  let total=0;
  for (const line of lines.slice(1)) {
    const part=/^@ [0-9a-f]{40,64} [0-9a-f]{40,64} (\d+) (.+)$/.exec(line);
    if (part) { parts.push(part[2]); total+=Number(part[1]); continue; }
    const row=/^([AMD]) (\d+|-) (\d+|-) (.+)$/.exec(line);
    if (!row || !parts.length) return null;
    files.push({kind:row[1],added:row[2]==="-"?null:Number(row[2]),removed:row[3]==="-"?null:Number(row[3]),path:row[4],part:parts.length-1});
  }
  return files.length?{added:Number(head[1]),removed:Number(head[2]),parts,files,total}:null;
}
// Сначала то, где изменилось больше всего.
function changesOrder(files) {
  const size=file=>(file.added||0)+(file.removed||0);
  return [...files].sort((a,b)=>size(b)-size(a));
}
// Полоска из двух частей. Длина растёт медленнее числа строк: иначе рядом с большим файлом маленький не виден.
function changesBar(file,most) {
  const lines=(file.added||0)+(file.removed||0);
  if (!lines) return [0,0];
  const width=Math.max(5,Math.round(34*Math.sqrt(lines/Math.max(most,1)))), green=file.added?Math.max(2,Math.round(width*file.added/lines)):0;
  return [green,file.removed?Math.max(2,width-green):0];
}
const changesNumber=value=>value.toLocaleString(uiLocale);

function changesCounts(added,removed) {
  const box=node("span","change-counts");
  if (added) box.append(node("span","change-plus","+"+changesNumber(added)));
  if (removed) box.append(node("span","change-minus","−"+changesNumber(removed)));
  return box;
}

function changesDiff(text) {
  const box=node("pre","change-diff");
  const body=text.split("\n").filter(line=>!/^(?:diff --git|index |--- |\+\+\+ |new file|deleted file|old mode|new mode|\\ No newline)/.test(line));
  if (!body.some(line=>line.trim())) { box.textContent=tr("Показать разницу построчно нельзя: файл двоичный или пустой."); return box; }
  for (const line of body.slice(0,600)) {
    if (!line && line===body.at(-1)) continue;
    const kind=line.startsWith("@@")?"is-place":line[0]==="+"?"is-added":line[0]==="-"?"is-removed":"";
    box.append(node("span",kind,(kind==="is-place"?line.replace(/^@@ [^@]+ @@ ?/,"⋯ "):line)+"\n"));
  }
  if (body.length>600) box.append(node("span","is-place",tr`Показаны первые 600 строк из ${body.length}`));
  return box;
}

const SHOWN_CHANGES=3;
function changesCard(message) {
  const roomId=message.room_id||activeId, data=parseChanges(message.text), root=rooms.get(roomId)?.workspace||"";
  const card=node("section","changes-card"), head=node("header"), list=node("div","change-list");
  card.dataset.seq=message.seq;
  card.setAttribute("aria-label",tr("Изменения этого ответа"));
  const undo=settingsButton("",async()=>{
    const undone=rooms.get(roomId)?.undone?.includes(message.seq);
    if (!undone && !await confirmChatAction(tr("Отменить правки этого ответа?"),tr("Файлы станут такими, какими были до него. Правки можно будет вернуть."),tr("Отменить правки"))) return;
    undo.disabled=true;
    note.hidden=true;
    try { await request(roomPath(roomId,`/changes/${message.seq}`),"PUT",{undo:!undone}); }
    catch(error) { note.textContent=errorText(error); note.hidden=false; }
    finally { undo.disabled=false; paint(); }
  },"change-undo");
  const note=node("p","inline-error");
  note.hidden=true;
  note.setAttribute("role","alert");
  head.append(node("strong","",`${tr.count(data.total,"Изменён|Изменено|Изменено")} ${data.total} ${tr.count(data.total,"файл|файла|файлов")}`),changesCounts(data.added,data.removed),undo);
  function paint() {
    const undone=Boolean(rooms.get(roomId)?.undone?.includes(message.seq));
    card.classList.toggle("is-undone",undone);
    undo.textContent=undone?tr("Вернуть"):tr("Отменить¦правки");
    undo.title=undone?tr("Вернуть правки этого ответа"):tr("Вернуть файлы как было до этого ответа");
  }
  card.paint=paint;
  const files=changesOrder(data.files), most=Math.max(...files.map(file=>(file.added||0)+(file.removed||0)));
  // В общей папке одинаковые имена бывают в разных проектах: показываем, чей это файл.
  const place=file=>{
    const plain=text=>String(text).replace(/^\\\\\?\\/,"").replace(/\\/g,"/").replace(/\/$/,""), own=plain(root), part=plain(data.parts[file.part]);
    const inside=part.toLowerCase().startsWith(own.toLowerCase()+"/")?part.slice(own.length+1)+"/":"";
    return inside+file.path;
  };
  function row(file) {
    const box=node("div","change-file"), path=place(file), name=path.split("/").at(-1), folder=path.slice(0,-name.length).replace(/\/$/,"");
    const button=settingsButton("",async()=>{
      const old=box.querySelector(".change-diff");
      button.setAttribute("aria-expanded",String(!old));
      if (old) return old.remove();
      const wait=node("pre","change-diff",tr("Загрузка…"));
      box.append(wait);
      try { wait.replaceWith(changesDiff((await request(roomPath(roomId,`/changes/${message.seq}?part=${file.part}&path=${encodeURIComponent(file.path)}`))).diff)); }
      catch(error) { wait.textContent=errorText(error); }
    },"change-row");
    button.setAttribute("aria-expanded","false");
    button.title=path;
    const label=node("span","change-name",name), counts=changesCounts(file.added||0,file.removed||0), bar=node("span","change-bar"), [green,red]=changesBar(file,most);
    if (file.kind==="D") label.classList.add("is-deleted");
    for (const [kind,width] of [["is-added",green],["is-removed",red]]) if (width) { const part=node("i",kind); part.style.width=width+"px"; bar.append(part); }
    bar.setAttribute("aria-hidden","true");
    const state=file.kind==="A"?tr("новый"):file.kind==="D"?tr("удалён"):file.added===null?tr("двоичный"):"";
    button.append(icon("code",15),label,node("small","",[folder,state].filter(Boolean).join(" · ")),counts,bar);
    box.append(button);
    return box;
  }
  list.append(...files.slice(0,SHOWN_CHANGES).map(row));
  if (data.total>SHOWN_CHANGES) {
    const more=settingsButton(tr`Показать ещё: ${data.total-SHOWN_CHANGES}`,()=>{
      more.remove();
      list.append(...files.slice(SHOWN_CHANGES).map(row));
      if (data.total>files.length) list.append(node("p","change-rest",tr`И ещё ${data.total-files.length}. Все видны в «Ревью».`));
    },"change-more");
    list.append(more);
  }
  paint();
  card.append(head,list,note);
  return card;
}
function refreshChangeCards(roomId) {
  for (const pane of [roomId===activeId?$("feed"):null,paneFor(roomId)?.feed]) for (const card of pane?.querySelectorAll(".changes-card")||[]) card.paint?.();
}
