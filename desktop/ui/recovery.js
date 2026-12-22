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
  const status = configsStatus();
  const chatStatus = configsStatus();
  const projectStatus = configsStatus();
  const lastCopy = node('span', 'cfg-last', 'Загрузка…');
  const auto = node('input', 'bb-switch');
  auto.type = 'checkbox';
  auto.setAttribute('role', 'switch');
  auto.setAttribute('aria-label', 'Автоматические копии');
  const copies = node('select', 'settings-select');
  copies.setAttribute('aria-label', 'Версия чата');
  const button = (text, handler, target = status) =>
    settingsButton(text, () => execute(handler, target), 'bb-button');
  const invoke=(action,arg='',id='')=>settingInvoke('recovery',{action,arg,id});
  const filters=[{name:'Переписка Mecode',extensions:['mchat']}];
  const restore=async path=>{if(!path)return;const {id}=await invoke('restore',path);chatStatus.textContent=`Новая копия добавлена в историю · ${id}`;};
  const backup=button('Создать копии',async()=>draw(await invoke('backup')));
  const save=button('Экспорт чата…',async()=>{
    const id=activeId;if(!id)throw Error('Сначала откройте чат');
    const path=await window.__TAURI__.dialog.save({defaultPath:`chat-${id}.mchat`,filters});
    if(path){const result=await invoke('export',path,id);chatStatus.textContent=`Сохранено ${result.bytes} байт`;}
  },chatStatus);
  const load=button('Импорт чата…',async()=>restore(await window.__TAURI__.dialog.open({multiple:false,filters})),chatStatus);
  const recover=button('Восстановить как новый чат',()=>restore(copies.value),chatStatus);
  const projectFilters=[{name:'Проект Mecode',extensions:['mworkspace']}];
  const report=node('details','project-omissions');report.hidden=true;
  const pack=button('Экспорт проекта…',async()=>{
    const id=activeId;if(!id)throw Error('Сначала откройте чат проекта');
    const path=await window.__TAURI__.dialog.save({defaultPath:`project-${id}.mworkspace`,filters:projectFilters});
    if(!path)return;
    const r=await invoke('pack',path,id);
    projectStatus.textContent=`Экспортировано файлов: ${r.files}, чатов: ${r.chats} · ${(r.bytes/1048576).toFixed(2)} МиБ. Пропущено файлов и папок: ${r.skipped}.`;
    showProjectOmissions(report,r);
  },projectStatus);
  const unpack=button('Импорт проекта…',async()=>{
    const path=await window.__TAURI__.dialog.open({multiple:false,filters:projectFilters});
    if(!path)return;
    const r=await invoke('unpack',path);
    projectStatus.textContent=`Восстановлено файлов: ${r.files}, чатов: ${r.chats}. Новая папка: ${r.workspace}`;
    try{await settingInvoke('projects_register',{workspace:r.workspace,name:null});await refreshProjects();}
    catch{projectStatus.textContent+=' · Добавьте папку в список проектов вручную.';}
  },projectStatus);
  const checkReport=node('details','project-omissions');checkReport.hidden=true;
  const verify=button('Проверить копии',async()=>{
    status.textContent='Проверяю чаты, вложения и настройки…';
    showBackupCheck(status,checkReport,await invoke('verify'));
  });
  const restoreRow = node('div', 'cfg-restore');
  restoreRow.hidden = true;
  restoreRow.append(copies, recover);
  const diagnostics = node('details', 'cfg-diagnostics');
  const summary = node('summary');
  const server = node('span', 'cfg-server');
  summary.append(sidebarGlyph('busy'), node('strong', '', 'Диагностика'), server, sidebarGlyph('down'));
  const metrics = node('dl', 'cfg-metrics');
  const folder = node('code', 'cfg-path');
  const refresh = button('Обновить диагностику', async () => draw(await invoke('status')));
  diagnostics.append(summary, metrics, node('strong', '', 'Папка копий'), folder,
    node('p', 'cfg-note', 'Файлы настроек находятся в _settings. Для восстановления выберите JSON в разделе «Импорт настроек». Рабочие файлы, ключи, сессии и плагины в автокопии не входят.'), refresh);
  const backupActions = node('div', 'cfg-actions');
  backup.classList.add('cfg-primary');
  backupActions.append(backup, verify);
  const backupRow = bbRow('Копии на этом компьютере', '', backupActions);
  backupRow.firstChild.append(lastCopy);
  const backupCard = bbCard('Резервные копии', backupRow, status, checkReport,
    bbRow('Автоматические копии', 'При запуске и затем каждый час, пока Mecode открыт.', auto),
    node('p', 'cfg-note', 'Хранятся три последние версии каждого чата с вложениями и три версии настроек. Копии не зашифрованы и остаются после удаления чата.'), diagnostics);

  function transferRow(icon, title, caption, exp, imp) {
    const actions = node('div', 'cfg-actions');
    for (const [btn,label] of [[exp,'Экспорт…'], [imp,'Импорт…']]) {
      btn.title = btn.textContent;
      btn.setAttribute('aria-label', btn.title);
      btn.textContent = label;
      actions.append(btn);
    }
    const row = bbRow(title, caption, actions);
    row.prepend(preferenceIcon(icon));
    row.classList.add('cfg-transfer');
    return row;
  }
  const transferCard = bbCard('Перенос данных',
    transferRow('community', 'Чат · .mchat', 'Переписка и копии вложений. Файлы по пути не включаются.', save, load),
    restoreRow, chatStatus,
    transferRow('projects', 'Проект · .mworkspace', 'Файлы и чаты текущей папки до 128 МиБ. Без .git, зависимостей и ссылок.', pack, unpack),
    projectStatus, report,
    node('p', 'cfg-note', 'Архивы не зашифрованы и могут содержать секреты. Импортируйте файлы только из доверенных источников.'));
  page.append(backupCard, transferCard);
  let busy = false;
  async function execute(fn, target = status) {
    if (busy) return;
    busy = true;
    target.textContent = '';
    target.classList.remove('cfg-error');
    if (target === projectStatus) showProjectOmissions(report, null);
    if (target === status) checkReport.hidden = true;
    const inputs = [backupCard, transferCard].flatMap(card => [...card.querySelectorAll('button,input,select')]);
    inputs.forEach(el => el.disabled = true);
    try { await fn(); }
    catch (e) {
      target.classList.add('cfg-error');
      target.textContent = String(e?.message || e);
    } finally {
      busy = false;
      inputs.forEach(el => el.disabled = false);
      recover.disabled = !copies.value;
    }
  }
  function draw(data) {
    auto.checked = data.auto;
    const selected = copies.value;
    copies.replaceChildren(...data.copies.map(item => {
      const s = item.stamp;
      return new Option(`${item.title} · ${s.slice(6,8)}.${s.slice(4,6)}.${s.slice(0,4)} ${s.slice(9,11)}:${s.slice(11,13)} UTC`, item.path);
    }));
    if (data.copies.some(item => item.path === selected)) copies.value = selected;
    restoreRow.hidden = !data.copies.length;
    const last = data.last;
    lastCopy.textContent = last ? `Последняя копия: ${new Date(last.time).toLocaleString()} · чатов: ${last.count}` : 'Копии ещё не создавались';
    if (last?.problems.length) {
      status.textContent = last.problems.join(' · ');
      status.classList.add('cfg-error');
    }
    server.textContent = connected ? 'Сервер подключён' : 'Нет связи';
    server.classList.toggle('cfg-offline', !connected);
    folder.textContent = data.directory;
    const mib = bytes => `${(bytes / 1048576).toFixed(2)} МиБ`;
    const entries = [['Версия Mecode', data.version], ['Чаты', data.rooms], ['Копии чатов', data.copies.length],
      ['Копии настроек', data.settings.length], ['Объём копий', mib(data.bytes)], ['Без доступа к папке', data.unavailable]];
    if (data.history) entries.push(['Сообщения в памяти', data.history.resident_messages],
      ['Сжатые чаты', data.history.compressed_chats], ['Кеш', mib(data.history.packed_bytes)]);
    metrics.replaceChildren(...entries.map(([label, value]) => {
      const cell = node('div');
      cell.append(node('dt', '', label), node('dd', '', String(value ?? '—')));
      return cell;
    }));
  }
  auto.onchange = () => execute(async () => {
    try { draw(await invoke(auto.checked ? 'enable' : 'disable')); }
    catch (e) { auto.checked = !auto.checked; throw e; }
  });
  void execute(async () => draw(await invoke('status')));
}
