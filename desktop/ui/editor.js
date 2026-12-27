"use strict";

const editorRooms = new Map();
function editorText(file) {
  return file.original.includes("\r\n") ? file.value.replace(/\n/g,"\r\n") : file.value;
}
function editorDiff(before, after) {
  const a=before.split("\n"), b=after.split("\n");
  let start=0, end=0;
  while(start<a.length && start<b.length && a[start]===b[start]) start++;
  if(start===a.length && start===b.length) return "";
  while(end<Math.min(a.length,b.length)-start && a[a.length-end-1]===b[b.length-end-1]) end++;
  return ["@@ "+(start+1)+" @@",...a.slice(start,a.length-end).map(s=>"- "+s),
    ...b.slice(start,b.length-end).map(s=>"+ "+s)].join("\n");
}

function openWorkspaceEditor(page, roomId, opened, back) {
  if (!editorRooms.has(roomId)) editorRooms.set(roomId,new Map());
  const files=editorRooms.get(roomId);
  const action=(label,fn)=>settingsButton(label,fn,"bb-button");
  const wrap=node("section","file-editor"), tabs=node("div","editor-actions");
  const tree=node("details","editor-tree"), status=node("p","editor-status");
  status.setAttribute("role","status");
  tree.append(node("summary","",tr("Дерево проекта")));
  const content=node("div","editor-content");
  wrap.append(action(tr("← В список файлов"),back),tree,tabs,content,status);
  page.replaceChildren(wrap);
  async function folder(parent,directory) {
    try {
      const {entries}=await settingInvoke("workspace_list",{roomId,directory});
      for (const item of entries) {
        if (item.kind==="directory") {
          const branch=node("details");
          branch.append(node("summary","",item.name));
          branch.ontoggle=()=>{
            if (branch.open && !branch.dataset.loaded) {
              branch.dataset.loaded="1"; void folder(branch,item.path);
            }
          };
          parent.append(branch);
        } else if (item.kind==="file") {
          parent.append(action(item.name,async()=>{
            try {
              const file=await settingInvoke("workspace_read_text",{roomId,path:item.path});
              if (!wrap.isConnected) return;
              tree.open=false; open(file);
            } catch(error) { status.textContent=errorText(error); }
          }));
        }
      }
    } catch (error) { status.textContent=errorText(error); delete parent.dataset.loaded; }
  }
  tree.ontoggle=()=>{
    if (tree.open && !tree.dataset.loaded) {tree.dataset.loaded="1";void folder(tree,"");}
  };
  function open(file) {
    if (!files.has(file.path) || !files.get(file.path).dirty) {
      files.set(file.path,{path:file.path,original:file.text,value:file.text.replace(/\r\n?/g,"\n"),dirty:false});
    }
    draw(files.get(file.path));
  }
  function draw(file) {
    status.textContent="";
    const renderTabs=()=>{
      tabs.replaceChildren();
      for (const item of files.values()) {
        const tab=action((item.dirty?"● ":"")+item.path.split(/[\\/]/).pop(),()=>draw(item));
        tab.title=item.path;
        tab.setAttribute("aria-pressed",String(item===file));
        tabs.append(tab);
      }
    };
    renderTabs();
    const area=node("textarea","editor-source"), controls=node("div","editor-actions");
    area.value=file.value; area.spellcheck=false; area.wrap="off";
    area.setAttribute("aria-label",tr("Текст файла ")+file.path);
    const preview=node("pre","editor-source"), search=node("input","bb-input"), replacement=node("input","bb-input");
    const decisions=node("div","editor-actions");
    preview.hidden=true;
    search.placeholder=tr("Найти");replacement.placeholder=tr("Заменить на");
    for (const field of [search,replacement]) field.setAttribute("aria-label",field.placeholder);
    function find() {
      if (!search.value) return search.focus();
      let pos=area.value.indexOf(search.value,area.selectionEnd);
      if(pos<0) pos=area.value.indexOf(search.value);
      if(pos<0) {status.textContent=tr("Совпадений нет");return;}
      status.textContent=""; edit();area.focus();area.setSelectionRange(pos,pos+search.value.length);
    }
    function edit() { decisions.replaceChildren();preview.hidden=true;area.hidden=false; }
    function show(source,lang) {
      decisions.replaceChildren();
      preview.innerHTML=codeHighlight(source,lang,markdown.utils.escapeHtml)||markdown.utils.escapeHtml(source);
      preview.hidden=false;area.hidden=true;
    }
    area.oninput=()=>{
      file.value=area.value;
      const dirty=file.value!==file.original.replace(/\r\n?/g,"\n");
      if(dirty!==file.dirty) {file.dirty=dirty;renderTabs();}
      save.disabled=!dirty || file.saving;
    };
    const save=action(tr("Сохранить"),async()=>{
      if(file.saving || !file.dirty) return;
      const text=editorText(file);
      file.saving=true;save.disabled=true;
      try {
        await settingInvoke("workspace_save_text",{roomId,path:file.path,expected:file.original,text});
        file.original=text;
        if(area.isConnected) status.textContent=tr("Сохранено");
      } catch(error) { if(area.isConnected) status.textContent=errorText(error); }
      finally {
        file.saving=false;
        file.dirty=file.value!==file.original.replace(/\r\n?/g,"\n");
        if(area.isConnected) {save.disabled=!file.dirty;renderTabs();}
      }
    });
    save.disabled=!file.dirty || !!file.saving;
    area.onkeydown=e=>{
      if(e.ctrlKey && e.code==="KeyS"){e.preventDefault();save.click();}
      if(e.ctrlKey && e.code==="KeyF"){e.preventDefault();search.focus();}
    };
    search.onkeydown=e=>{if(e.key==="Enter"){e.preventDefault();find();}};
    controls.append(search,replacement,action(tr("Далее"),find),action(tr("Заменить все"),()=>{
      if(!search.value) return search.focus();
      edit(); area.value=area.value.replaceAll(search.value,()=>replacement.value);area.oninput();
    }),action(tr("Текст"),edit),action(tr("Код"),()=>show(file.value,file.path.split(".").pop())),
    action(tr("Сравнить с диском"),async()=>{
      try {
        const latest=await settingInvoke("workspace_read_text",{roomId,path:file.path});
        const external=latest.text!==file.original;
        const diff=editorDiff(latest.text.replace(/\r\n?/g,"\n"),file.value);
        show(diff||tr("Нет различий"),"diff");
        status.textContent=external ? tr("Файл изменился извне. Минус — на диске, плюс — в редакторе.") : tr("Минус — на диске, плюс — в редакторе.");
        if (external) {
          decisions.append(action(tr("Принять версию с диска"),async()=>{
            if(file.dirty && !await confirmChatAction(tr("Заменить черновик?"), tr("Правки в редакторе будут заменены показанной версией с диска."), tr("Принять"))) return;
            if(!area.isConnected || file.saving) return;
            file.original=latest.text; area.value=latest.text; area.oninput(); edit();
            status.textContent=tr("Принята показанная версия с диска.");
          }),action(tr("Отклонить внешние правки"),async()=>{
            if(file.saving || !await confirmChatAction(tr("Заменить файл на диске?"), tr("В файл будет записана текущая версия из редактора. Более новые изменения заблокируют запись."), tr("Записать"))) return;
            if(!area.isConnected || file.saving) return;
            file.original=latest.text; area.oninput(); edit();
            if(file.dirty) save.click();
          }));
        }
      } catch(error) {status.textContent=errorText(error);}
    }),save,action(tr("Закрыть"),async()=>{
      if(file.saving || (file.dirty && !await confirmChatAction(tr("Закрыть без сохранения?"),file.path,tr("Отбросить правки")))) return;
      files.delete(file.path);
      if(files.size) draw(files.values().next().value); else back();
    }));
    content.replaceChildren(node("strong","",file.path),controls,area,preview,decisions);
  }
  open(opened);
}
window.addEventListener("beforeunload",event=>{
  if([...editorRooms.values()].some(files=>[...files.values()].some(file=>file.dirty))) {
    event.preventDefault();event.returnValue=true;
  }
});
