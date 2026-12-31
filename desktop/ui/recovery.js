'use strict';
const historyPageSize = 120;
const historyPages = new Map();
let historyRequest = null;

// Подписка живёт ровно столько, сколько лента. При быстром возврате в тот же
// чат старые фрагменты уже в пути, поэтому у каждого открытия свой номер.
let previewSocket = null;
let previewGeneration = 0;
const previewRooms = new Map();

function watchPreviews(id) {
  if (!id || !previewSocket || previewSocket.readyState !== WebSocket.OPEN || previewRooms.has(id)) return;
  const generation = ++previewGeneration;
  previewRooms.set(id, generation);
  previewSocket.send(JSON.stringify({type:"watch", room_id:id, generation}));
}

function receivePreview(event) {
  const {room_id:id, agent} = event;
  if (!previewRooms.has(id) || previewRooms.get(id) !== event.generation) return;
  if (event.type === "previews") {
    const snapshot = new Map(Object.entries(event.texts));
    // После переподключения черновик может прийти раньше первого нового
    // фрагмента. Снимок не отменяет текущее действие и не обнуляет паузу.
    for (const author of snapshot.keys()) {
      const entry = turnEntry(id, author);
      if (entry && !entry.action && !entry.reply) entry.writing = true;
    }
    const pane = paneFor(id);
    const previous = streams.get(id);
    if (snapshot.size) streams.set(id, snapshot);
    else streams.delete(id);
    if (previous || snapshot.size) {
      if (id === activeId) scheduleStreams(true);
      pane?.scheduleStreams(true);
    }
    return;
  }
  const previous = streams.get(id)?.get(agent);
  if (event.append && previous === undefined) {
    // Потеряли начало. Попросим целый снимок, не показывая обрывок.
    previewRooms.delete(id);
    watchPreviews(id);
    return;
  }
  updatePreview(id, agent, event.append ? previous + event.text : event.text);
}

// Если человек читает конец, старую страницу убираем целиком. Следующие 120
// сообщений добавятся по одному, без повторной сборки всей ленты на каждом шаге.
function trimHistoryRows(page, rows) {
  if (rows.size <= 2 * historyPageSize) return false;
  const remove = rows.size - historyPageSize;
  let index = 0;
  for (const seq of rows.keys()) {
    if (page && index === remove - historyPageSize / 2) page.previous = seq;
    rows.delete(seq);
    if (++index === remove) break;
  }
  return true;
}

function releaseHistory(id) {
  if (previewRooms.delete(id) && previewSocket?.readyState === WebSocket.OPEN) {
    previewSocket.send(JSON.stringify({type:"unwatch", room_id:id}));
  }
  history.delete(id);
  historyPages.delete(id);
  streams.delete(id);
}

function historyQuery(focus) {
  const query = new URLSearchParams({before_clear: String(!!settingsPreferences.showBeforeClear), compact: "true", streamed: "true"});
  if (focus !== null) query.set("focus", String(focus));
  return query;
}

// Текст в фоне хранит ядро. В окне он нужен только открытым лентам.
function updatePreview(id, agent, text) {
  const resumed = text !== undefined && turnSignal(id, agent);
  const pane = paneFor(id);
  if (id !== activeId && !pane) return;
  let current = streams.get(id);
  if (text === undefined) {
    current?.delete(agent);
    if (!current?.size) streams.delete(id);
    return;
  }
  if (!current) streams.set(id, current = new Map());
  const first = !current.has(agent);
  current.set(agent, text);
  if (id === activeId) scheduleStreams(first || resumed);
  pane?.scheduleStreams(first);
}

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
  report.append(node('summary','',tr`Не вошло в копию: ${result.skipped}`));
  const list=node('ul','');
  for(const [path,reason] of result.omissions){
    const item=node('li','');
    item.append(node('bdi','',path),node('span','settings-note',` — ${reason}`));
    list.append(item);
  }
  report.append(list);
  const extra=result.skipped-result.omissions.length;
  if(extra>0)report.append(node('p','settings-note',tr`Ещё ${extra} не показано. Список ограничен первыми 100 записями.`));
}
function showBackupCheck(status,report,result){
  const {checked,failed,issues}=result;
  report.replaceChildren();
  report.hidden=!failed;
  report.open=!!failed;
  status.textContent=checked ? tr`Проверено копий: ${checked}. Исправных: ${checked-failed}. Ошибок: ${failed}.` : tr('Сохранённых копий чатов и настроек пока нет.');
  if(!failed)return;
  report.append(node('summary','',tr`Проблемные копии: ${failed}`));
  const list=node('ul','');
  for(const {file,error} of issues){
    const item=node('li','');
    item.append(node('bdi','',file),node('span','settings-note',` — ${error}`));
    list.append(item);
  }
  report.append(list);
  if(failed>issues.length)report.append(node('p','settings-note',tr`Показаны первые ${issues.length} ошибок.`));
}
function recoveryPanel(page){
  const status = configsStatus();
  const chatStatus = configsStatus();
  const projectStatus = configsStatus();
  const lastCopy = node('span', 'cfg-last', tr('Загрузка…'));
  const auto = node('input', 'bb-switch');
  auto.type = 'checkbox';
  auto.setAttribute('role', 'switch');
  auto.setAttribute('aria-label', tr('Автоматические копии'));
  const copies = node('select', 'settings-select');
  copies.setAttribute('aria-label', tr('Версия чата'));
  const button = (text, handler, target = status) =>
    settingsButton(text, () => execute(handler, target), 'bb-button');
  const invoke=(action,arg='',id='')=>settingInvoke('recovery',{action,arg,id});
  const filters=[{name:tr('Переписка Mecode'),extensions:['mchat']}];
  const restore=async path=>{if(!path)return;const {id}=await invoke('restore',path);chatStatus.textContent=tr`Новая копия добавлена в историю · ${id}`;};
  const backup=button(tr('Создать копии'),async()=>draw(await invoke('backup')));
  const save=button(tr('Экспорт чата…'),async()=>{
    const id=activeId;if(!id)throw Error(tr('Сначала откройте чат'));
    const path=await window.__TAURI__.dialog.save({defaultPath:`chat-${id}.mchat`,filters});
    if(path){const result=await invoke('export',path,id);chatStatus.textContent=tr`Сохранено ${result.bytes} байт`;}
  },chatStatus);
  const load=button(tr('Импорт чата…'),async()=>restore(await window.__TAURI__.dialog.open({multiple:false,filters})),chatStatus);
  const recover=button(tr('Восстановить как новый чат'),()=>restore(copies.value),chatStatus);
  const projectFilters=[{name:tr('Проект Mecode'),extensions:['mworkspace']}];
  const report=node('details','project-omissions');report.hidden=true;
  const pack=button(tr('Экспорт проекта…'),async()=>{
    const id=activeId;if(!id)throw Error(tr('Сначала откройте чат проекта'));
    const path=await window.__TAURI__.dialog.save({defaultPath:`project-${id}.mworkspace`,filters:projectFilters});
    if(!path)return;
    const r=await invoke('pack',path,id);
    projectStatus.textContent=tr`Экспортировано файлов: ${r.files}, чатов: ${r.chats} · ${(r.bytes/1048576).toFixed(2)} МиБ. Пропущено файлов и папок: ${r.skipped}.`;
    showProjectOmissions(report,r);
  },projectStatus);
  const unpack=button(tr('Импорт проекта…'),async()=>{
    const path=await window.__TAURI__.dialog.open({multiple:false,filters:projectFilters});
    if(!path)return;
    const r=await invoke('unpack',path);
    projectStatus.textContent=tr`Восстановлено файлов: ${r.files}, чатов: ${r.chats}. Новая папка: ${r.workspace}`;
    try{await settingInvoke('projects_register',{workspace:r.workspace,name:null});await refreshProjects();}
    catch{projectStatus.textContent+=tr(' · Добавьте папку в список проектов вручную.');}
  },projectStatus);
  const checkReport=node('details','project-omissions');checkReport.hidden=true;
  const verify=button(tr('Проверить копии'),async()=>{
    status.textContent=tr('Проверяю чаты, вложения и настройки…');
    showBackupCheck(status,checkReport,await invoke('verify'));
  });
  const restoreRow = node('div', 'cfg-restore');
  restoreRow.hidden = true;
  restoreRow.append(copies, recover);
  const diagnostics = node('details', 'cfg-diagnostics');
  const summary = node('summary');
  const server = node('span', 'cfg-server');
  summary.append(sidebarGlyph('busy'), node('strong', '', tr('Диагностика')), server, sidebarGlyph('down'));
  const metrics = node('dl', 'cfg-metrics');
  const folder = node('code', 'cfg-path');
  const refresh = button(tr('Обновить диагностику'), async () => draw(await invoke('status')));
  diagnostics.append(summary, metrics, node('strong', '', tr('Папка копий')), folder,
    node('p', 'cfg-note', tr('Файлы настроек находятся в _settings. Для восстановления выберите JSON в разделе «Импорт настроек». Рабочие файлы, ключи, сессии и плагины в автокопии не входят.')), refresh);
  const backupActions = node('div', 'cfg-actions');
  backup.classList.add('cfg-primary');
  backupActions.append(backup, verify);
  const backupRow = bbRow(tr('Копии на этом компьютере'), '', backupActions);
  backupRow.firstChild.append(lastCopy);
  const backupCard = bbCard(tr('Резервные копии'), backupRow, status, checkReport,
    bbRow(tr('Автоматические копии'), tr('При запуске и затем каждый час, пока Mecode открыт.'), auto),
    node('p', 'cfg-note', tr('Хранятся три последние версии каждого чата с вложениями и три версии настроек. Копии не зашифрованы и остаются после удаления чата.')), diagnostics);

  function transferRow(icon, title, caption, exp, imp) {
    const actions = node('div', 'cfg-actions');
    for (const [btn,label] of [[exp,tr('Экспорт…')], [imp,tr('Импорт…')]]) {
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
  const transferCard = bbCard(tr('Перенос данных'),
    transferRow('community', tr('Чат · .mchat'), tr('Переписка и копии вложений. Файлы по пути не включаются.'), save, load),
    restoreRow, chatStatus,
    transferRow('projects', tr('Проект · .mworkspace'), tr('Файлы и чаты текущей папки до 128 МиБ. Без .git, зависимостей и ссылок.'), pack, unpack),
    projectStatus, report,
    node('p', 'cfg-note', tr('Архивы не зашифрованы и могут содержать секреты. Импортируйте файлы только из доверенных источников.')));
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
      target.textContent = errorText(e);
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
    lastCopy.textContent = last ? tr`Последняя копия: ${new Date(last.time).toLocaleString(uiLocale)} · чатов: ${last.count}` : tr('Копии ещё не создавались');
    if (last?.problems.length) {
      status.textContent = last.problems.join(' · ');
      status.classList.add('cfg-error');
    }
    server.textContent = connected ? tr('Сервер подключён') : tr('Нет связи');
    server.classList.toggle('cfg-offline', !connected);
    folder.textContent = data.directory;
    const mib = bytes => tr`${(bytes / 1048576).toFixed(2)} МиБ`;
    const entries = [[tr('Версия Mecode'), data.version], [tr('Чаты'), data.rooms], [tr('Копии чатов'), data.copies.length],
      [tr('Копии настроек'), data.settings.length], [tr('Объём копий'), mib(data.bytes)], [tr('Без доступа к папке'), data.unavailable]];
    if (data.history) entries.push([tr('Сообщения в памяти'), data.history.resident_messages],
      [tr('Сжатые чаты'), data.history.compressed_chats], [tr('Кеш'), mib(data.history.packed_bytes)]);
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
