'use strict';
function historyPage(messages, focus, includeBeforeClear) {
  const first = includeBeforeClear ? 0 : Math.max(0, messages.findLastIndex(m=>m.kind==='clear'));
  const index = focus == null ? -1 : messages.findIndex(m=>m.seq===focus);
  const start = Math.max(first, Math.min(messages.length-120,index<first ? messages.length : index-60));
  const end = Math.min(messages.length,start+120);
  return {rows:messages.slice(start,end),previous:start>first?messages[Math.max(first,start-60)].seq:null,
    next:end<messages.length?messages[Math.min(messages.length-1,end+60)].seq:null};
}
const historyPages = new Map();
let historyRequest = null;

// A WebSocket message may arrive after the server took the snapshot but before fetch resolves.
function updateHistoryPage(page, message) {
  if (!page || message.seq <= page.latest) return;
  page.latest = message.seq;
  const {kind, author} = message;
  if (kind === 'activity' || kind === 'error') {
    page.events.unshift(message);
    page.events.length = Math.min(page.events.length, 12);
  }
  if ((kind === 'activity' || kind === 'chat') && !page.authors.includes(author)) page.authors.push(author);
  if (kind !== 'chat') return;
  if (author === 'user' && message.plan) {
    page.plan = null;
    page.pending_plan = true;
  } else if (author !== 'user' && page.pending_plan) {
    page.plan = message;
    page.pending_plan = false;
  }
  if (page.timeline.length === 12) page.timeline.pop();
  page.timeline.push({seq:message.seq, author, text:message.text.slice(0,90)});
}

async function navigateHistory(focus, position) {
  const id = activeId;
  try {
    if (!await loadHistory(id, focus === null, focus)) return;
    if (position === 'jump') {
      const target = feed.querySelector(`[data-seq="${focus}"]`);
      if (target) jumpToChatMessage(target);
    } else feedScroll.scrollTop = position === 'bottom' ? feedScroll.scrollHeight : 0;
  } catch (error) {
    if (id === activeId) showError('inline-error',error);
  }
}
function showHistoryAt(seq) {
  const target = feed.querySelector(`[data-seq="${Number(seq)}"]`);
  if (target && !historyRequest) return jumpToChatMessage(target);
  return navigateHistory(Number(seq),'jump');
}
function pageControl(text,focus,bottom=false){
  const button=node('button','bb-button',text);
  button.onclick=()=>navigateHistory(focus,bottom || focus===null ? 'bottom' : 'top');
  feed.append(button);
}
function showProjectOmissions(report,result){
  report.replaceChildren();
  report.open=false;
  report.hidden=!result?.omissions?.length;
  if(report.hidden)return;
  report.append(node('summary','',`Не вошло в копию: ${result.skipped}`));
  const list=node('ul','');
  for(const [path,reason] of result.omissions){
    const item=node('li','');
    item.append(node('bdi','',path),node('span','settings-note',` — ${reason}`));
    list.append(item);
  }
  report.append(list);
  const extra=result.skipped-result.omissions.length;
  if(extra>0)report.append(node('p','settings-note',`Ещё ${extra} не показано. Список ограничен первыми 100 записями.`));
}
function showBackupCheck(status,report,result){
  const {checked,failed,issues}=result;
  report.replaceChildren();
  report.hidden=!failed;
  report.open=!!failed;
  status.textContent=checked ? `Проверено копий: ${checked}. Исправных: ${checked-failed}. Ошибок: ${failed}.` : 'Сохранённых копий чатов и настроек пока нет.';
  if(!failed)return;
  report.append(node('summary','',`Проблемные копии: ${failed}`));
  const list=node('ul','');
  for(const {file,error} of issues){
    const item=node('li','');
    item.append(node('bdi','',file),node('span','settings-note',` — ${error}`));
    list.append(item);
  }
  report.append(list);
  if(failed>issues.length)report.append(node('p','settings-note',`Показаны первые ${issues.length} ошибок.`));
}
function recoveryPanel(page){
  const status=configsStatus(),details=node('div','configs-preview');
  const auto=configsCheck('При запуске и затем каждый час, пока Mecode открыт',false);
  const copies=node('select','settings-select');copies.setAttribute('aria-label','Версия чата');copies.style.maxWidth='100%';
  const controls=node('div','panel-tools');controls.style.flexWrap='wrap';
  const button=(text,handler)=>settingsButton(text,()=>execute(handler),'bb-button');
  const invoke=(action,arg='',id='')=>settingInvoke('recovery',{action,arg,id});
  const filters=[{name:'Переписка Mecode',extensions:['mchat']}];
  const restore=async path=>{if(!path)return;const {id}=await invoke('restore',path);status.textContent=`Новая копия добавлена в историю · ${id}`;};
  const backup=button('Создать копии',async()=>draw(await invoke('backup')));
  const save=button('Экспорт чата…',async()=>{
    const id=activeId;if(!id)throw Error('Сначала откройте чат');
    const path=await window.__TAURI__.dialog.save({defaultPath:`chat-${id}.mchat`,filters});
    if(path){const result=await invoke('export',path,id);status.textContent=`Сохранено ${result.bytes} байт`;}
  });
  const load=button('Импорт чата…',async()=>restore(await window.__TAURI__.dialog.open({multiple:false,filters})));
  const recover=button('Восстановить как новый чат',()=>restore(copies.value));
  const projectFilters=[{name:'Проект Mecode',extensions:['mworkspace']}];
  const report=node('details','project-omissions');report.hidden=true;
  const pack=button('Экспорт проекта…',async()=>{
    const id=activeId;if(!id)throw Error('Сначала откройте чат проекта');
    const path=await window.__TAURI__.dialog.save({defaultPath:`project-${id}.mworkspace`,filters:projectFilters});
    if(!path)return;
    const r=await invoke('pack',path,id);
    status.textContent=`Экспортировано файлов: ${r.files}, чатов: ${r.chats} · ${(r.bytes/1048576).toFixed(2)} МиБ. Пропущено файлов и папок: ${r.skipped}.`;
    showProjectOmissions(report,r);
  });
  const unpack=button('Импорт проекта…',async()=>{
    const path=await window.__TAURI__.dialog.open({multiple:false,filters:projectFilters});
    if(!path)return;
    const r=await invoke('unpack',path);
    status.textContent=`Восстановлено файлов: ${r.files}, чатов: ${r.chats}. Новая папка: ${r.workspace}`;
    try{await settingInvoke('projects_register',{workspace:r.workspace,name:null});await refreshProjects();}
    catch{status.textContent+=' · Добавьте папку в список проектов вручную.';}
  });
  const checkReport=node('details','project-omissions');checkReport.hidden=true;
  const verify=button('Проверить копии',async()=>{
    status.textContent='Проверяю чаты, вложения и настройки…';
    showBackupCheck(status,checkReport,await invoke('verify'));
  });
  controls.append(backup,verify,save,load,button('Обновить диагностику',async()=>draw(await invoke('status'))));
  const projectTools=node('div','panel-tools');projectTools.style.flexWrap='wrap';projectTools.append(pack,unpack);
  const card=bbCard('Копии и диагностика',node('p','settings-note','До трёх версий каждого чата с вложениями и три версии общих настроек. Файлы не шифруются: текст и вложения могут содержать секреты. Копии сохраняются и после удаления чата. Принимайте файлы только из доверенных источников.'),auto.wrapper,controls,status,checkReport,copies,recover,details,node('p','settings-note','Перенос проекта · до 128 МиБ. Включает файлы и все чаты из папки активного чата. Ссылки, .git, зависимости и часть секретных файлов пропускаются. Архив не шифруется и может содержать секреты. Импортируйте только доверенные проекты.'),projectTools,report);
  page.append(card);
  let busy=false;
  async function execute(fn){
    if(busy)return;busy=true;status.textContent='';showProjectOmissions(report,null);
    checkReport.hidden=true;checkReport.replaceChildren();
    const inputs=[...card.querySelectorAll('button,input,select')];inputs.forEach(el=>el.disabled=true);
    try{await fn();}catch(e){status.textContent=String(e?.message||e);}
    finally{busy=false;inputs.forEach(el=>el.disabled=false);recover.disabled=!copies.value;}
  }
  function draw(data){
    auto.input.checked=data.auto;
    copies.replaceChildren(...data.copies.map(item=>{
      const s=item.stamp;const opt=node('option','',`${item.title} · ${s.slice(6,8)}.${s.slice(4,6)}.${s.slice(0,4)} ${s.slice(9,11)}:${s.slice(11,13)} UTC`);opt.value=item.path;return opt;
    }));copies.hidden=recover.hidden=!data.copies.length;
    const last=data.last;
    status.textContent=last?`${new Date(last.time).toLocaleString()} · обработано чатов: ${last.count}. ${last.problems.join(' · ')}`:'Копии пока не создавались';
    details.replaceChildren(node('p','settings-note',`Mecode ${data.version} · сервер: ${connected?'подключён':'нет связи'} · чатов: ${data.rooms} · снимков: ${data.copies.length} (${(data.bytes/1048576).toFixed(1)} МиБ) · конфигов: ${data.settings.length}`),node('p','settings-note',`Папка: ${data.directory} · настройки — в _settings. Для восстановления выберите JSON в разделе «Импорт» ниже. Автокопии не включают рабочие файлы, ключи, сессии и плагины.`));details.style.overflowWrap='anywhere';
    if(data.history)details.append(node('p','settings-note',`Ядро · сообщений в активной памяти: ${data.history.resident_messages} · сжатых чатов: ${data.history.compressed_chats} · кеш: ${(data.history.packed_bytes/1048576).toFixed(2)} МиБ · чатов с недоступной папкой: ${data.unavailable}`));
  }
  auto.input.onchange=()=>execute(async()=>{try{draw(await invoke(auto.input.checked?'enable':'disable'));}catch(e){auto.input.checked=!auto.input.checked;throw e;}});
  void execute(async()=>draw(await invoke('status')));
}
