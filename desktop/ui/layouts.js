'use strict';
const workDesigns = {
  clay:['Clay',tr('Спокойный графит и терракотовый акцент, в духе Claude')],
  classic:['Mecode',tr('Исходный вид и ваша палитра')],
  orbit:['Orbit',tr('Ночная обсерватория и недавние чаты')],
  studio:['Studio',tr('Инструменты и изменения Git')],
  paper:['Paper',tr('Светлая тема и вкладки чатов')],
  focus:['Focus',tr('Тёплый спокойный фон и янтарный акцент')],
  terminal:['Terminal',tr('Консоль с мягким зелёным акцентом')]
};
// Оба вида есть не у всех: Paper всегда светлый, Studio и Terminal — тёмные.
const designModes = {paper:['light'],studio:['dark'],terminal:['dark']};
function designPreview(key) {
  const box=node('span','design-preview');
  box.setAttribute('aria-hidden','true');
  for(const mode of designModes[key] || ['light','dark']) {
    const half=node('span','design-half'), shot=node('span','design-shot');
    shot.dataset.look=`${key}-${mode}`;
    half.append(shot); box.append(half);
  }
  return box;
}
function savedDesign() {
  const key=localStorage.getItem('mecode.design');
  if(Object.hasOwn(workDesigns,key)) return key;
  // Палитры есть только у исходного вида: кто её настроил, тот продолжает видеть свою.
  return ownPalette() ? 'classic' : 'clay';
}
function ownPalette() {
  try {
    const {palette='default',theme='graphite'}=JSON.parse(localStorage.getItem('mecode.desktop.preferences')) || {};
    return palette!=='default' || theme!=='graphite';
  } catch { return false; }
}
function layoutKey(name) {
  const key=savedDesign();
  // Clay занял место исходного вида: открытые панели остаются как были.
  return `mecode.panel.${name}`+(['classic','clay'].includes(key)?'':'.'+key);
}
function panelDefault(name) {
  const design=savedDesign();
  return (name==='sidebar' ? !['paper','studio'].includes(design) : design==='studio')?'open':'closed';
}
function chooseDesign(key) {
  if(!Object.hasOwn(workDesigns,key)) return;
  localStorage.setItem('mecode.design',key);
  applySettingsPreferences();
  if (key === 'orbit' && feed.querySelector('.home-idle')) updateResumeChat();
  for(const id of ['sidebar','inspector']) syncPanelLayout($(id));
  if(key==='studio' && ['activity','events'].includes(panel)) selectPanel('changes');
  else if(panel==='preview' && $('inspector').inert) window.dispatchEvent(new Event('mecode-preview-panel-closed'));
  else if(!$('inspector').inert) renderContext();
  updatePaperTabs();
  window.dispatchEvent(new Event('resize'));
  document.querySelectorAll('[data-design-choice]').forEach(b=>markDesign(b,key===b.dataset.designChoice));
}
// Нажатие на другую тему ставит её, нажатие на выбранную меняет светлый вид на тёмный и обратно.
function pickDesign(key) {
  if(savedDesign()!==key) return chooseDesign(key);
  if(designModes[key]) return;
  setDesktopPreference('colorMode',document.documentElement.dataset.mode==='light'?'dark':'light');
  for(const select of document.querySelectorAll('[data-preference=colorMode]')) select.value=settingsPreferences.colorMode;
}
// Вид, который даст настройка «Тема», даже если у открытого дизайна он только один.
function preferredMode() {
  const mode=settingsPreferences.colorMode;
  return mode!=='system' ? mode : matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
}
// Подсказка на выбранной карточке: что сделает следующее нажатие.
function markDesign(card,selected) {
  card.setAttribute('aria-pressed',String(selected));
  card.title=selected && !designModes[card.dataset.designChoice] ? tr('Нажмите ещё раз, чтобы сменить светлый и тёмный вид') : '';
}
function readOrbitPins() {
  try {
    const saved = JSON.parse(localStorage.getItem('mecode.orbit.pins') || '[]');
    return new Set(Array.isArray(saved) ? saved.filter(key => typeof key === 'string') : []);
  } catch { return new Set(); }
}
const orbitPins = readOrbitPins();
const orbitRuns = new Map();
let orbitView = localStorage.getItem('mecode.orbit.view');
if (!['recent', 'projects', 'work'].includes(orbitView)) orbitView = 'recent';
let orbitFolded = localStorage.getItem('mecode.orbit.folded') === 'true';
let orbitLoaded = false, orbitLoading = false, orbitLoadFailed = false;
let lastOrbitRows = '', lastOrbitProjects = '', lastOrbitWork = '';

function initializeOrbitHome() {
  $('orbit-views').addEventListener('click', event => {
    const button = event.target.closest('button[data-view]');
    if (!button) return;
    orbitView = button.dataset.view;
    orbitFolded = false;
    localStorage.setItem('mecode.orbit.view', orbitView);
    localStorage.setItem('mecode.orbit.folded', 'false');
    updateResumeChat();
  });
  $('orbit-fold').onclick = () => {
    orbitFolded = !orbitFolded;
    localStorage.setItem('mecode.orbit.folded', String(orbitFolded));
    updateResumeChat();
  };
}

function renderOrbitHome(candidates) {
  for (const button of $('orbit-views').children) {
    button.setAttribute('aria-pressed', String(!orbitFolded && button.dataset.view === orbitView));
  }
  const fold = $('orbit-fold');
  fold.title = orbitFolded ? tr('Показать списки') : tr('Скрыть списки');
  fold.setAttribute('aria-label', fold.title);
  fold.setAttribute('aria-expanded', String(!orbitFolded));
  for (const key of ['recent','projects','work']) {
    $('orbit-' + key).hidden = orbitFolded || key !== orbitView;
  }
  $('orbit-actions').hidden = true;
  if (orbitFolded) return;
  candidates.sort((a,b) => roomActivityAt(b) - roomActivityAt(a));
  if (orbitView === 'projects') renderOrbitProjects(candidates);
  else if (orbitView === 'work') renderOrbitWork(candidates);
  else renderOrbitRecent(candidates);
}

function orbitButton(label, className, action) {
  const button = node('button', className, label);
  button.type = 'button';
  button.onclick = action;
  return button;
}

function renderOrbitProjects(candidates) {
  const list = $('orbit-projects');
  const folders = new Map();
  for (const room of candidates) {
    const key = workspaceKey(room.workspace);
    if (!key) continue;
    if (!folders.has(key)) folders.set(key, {path: room.workspace, count: 0});
    folders.get(key).count++;
  }
  for (const project of projectViews) {
    const key = workspaceKey(project.workspace);
    if (key) folders.set(key, {path: project.workspace, name: project.name,
      count: folders.get(key)?.count || 0, unavailable: project.available === false});
  }
  const rows = [...folders].map(([key, folder]) => ({
    ...folder, key, pinned: orbitPins.has(key), title: folder.name || workspaceName(folder.path)
  })).sort((a,b) => Number(b.pinned) - Number(a.pinned));
  const signature = JSON.stringify(rows);
  if (signature === lastOrbitProjects) return;
  lastOrbitProjects = signature;
  const focusKey = document.activeElement?.dataset.orbitPin;
  const scroll = list.scrollTop;
  list.replaceChildren();
  for (const row of rows) {
    const item = node('div', 'orbit-project');
    const open = orbitButton('', 'orbit-open', () => {
      if ($('change-workspace').disabled) return;
      if (activeId) openNewChatDraft();
      newChatWorkspace = row.path;
      renderControls();
      draft.focus();
    });
    open.disabled = Boolean(row.unavailable);
    open.title = row.path;
    open.setAttribute('aria-label', tr('Выбрать проект ') + row.title + ' · ' + row.path);
    const copy = node('span','orbit-project-copy');
    copy.append(node('strong','',row.title), node('small','',row.path));
    open.append(node('span','folder-icon'), copy, node('span','orbit-count',
      row.unavailable ? tr('Недоступен') : row.count + ' ' + chatCountLabel(row.count)));
    const pin = orbitButton('', 'orbit-pin', () => {
      if (row.pinned) orbitPins.delete(row.key);
      else orbitPins.add(row.key);
      localStorage.setItem('mecode.orbit.pins', JSON.stringify([...orbitPins]));
      updateResumeChat();
    });
    pin.dataset.orbitPin = row.key;
    pin.innerHTML = PIN_ICON;
    pin.title = (row.pinned ? tr('Открепить ') : tr('Закрепить ')) + row.title;
    pin.setAttribute('aria-label', pin.title);
    pin.setAttribute('aria-pressed', String(row.pinned));
    item.append(open, pin);
    list.append(item);
  }
  if (!rows.length) list.append(node('p','orbit-empty',tr('Здесь появятся проекты и папки из ваших чатов.')));
  list.append(orbitButton(tr('Все проекты и настройки'), 'orbit-more', () => setProjectsView(true)));
  list.scrollTop = scroll;
  if (focusKey) [...list.querySelectorAll('.orbit-pin')].find(el => el.dataset.orbitPin === focusKey)?.focus();
}

function updateOrbitRun(run) {
  if (!orbitLoaded && !orbitLoading) return;
  orbitRuns.set(run.room_id, run.status);
  if (orbitView === 'work' && feed.querySelector('.home-idle')) updateResumeChat();
}

async function loadOrbitWork() {
  orbitLoading = true;
  orbitLoadFailed = false;
  try {
    const tasks = await settingInvoke('tasks_overview', {compact: true});
    // Live notifications received while the overview was loading take precedence.
    for (const task of tasks) if (!orbitRuns.has(task.room_id)) orbitRuns.set(task.room_id, task.status);
  } catch { orbitLoadFailed = true; }
  finally {
    orbitLoaded = true;
    orbitLoading = false;
    if (feed.querySelector('.home-idle')) updateResumeChat();
  }
}

function renderOrbitWork(candidates) {
  if (!orbitLoaded && !orbitLoading && window.__TAURI__?.core?.invoke) void loadOrbitWork();
  const rows = [];
  for (const room of candidates) {
    const status = room.busy?.length ? tr('В работе') : room.queued?.length ? tr('В очереди')
      : hasRoomDraft(room.id) ? tr('Черновик') : ({failed:tr('Ошибка'), interrupted:tr('Прервано')})[orbitRuns.get(room.id)];
    if (status) rows.push({id:room.id, title:room.title || tr('Новый чат'), folder:workspaceName(room.workspace), status});
  }
  const signature = JSON.stringify([rows, orbitLoading, orbitLoadFailed]);
  if (lastOrbitWork === signature) return;
  lastOrbitWork = signature;
  const list = $('orbit-work');
  const focused = document.activeElement?.dataset.resume;
  const scroll = list.scrollTop;
  list.replaceChildren();
  for (const row of rows) {
    const open = orbitButton('', 'orbit-resume', () => {
      selectRoom(row.id);
      if (!draft.disabled) draft.focus();
    });
    open.dataset.resume = row.id;
    open.title = row.title;
    const text = node('span', 'orbit-project-copy');
    text.append(node('strong','',row.title), node('small','',row.folder + ' · ' + row.status));
    const live = row.status === tr('В работе') || row.status === tr('В очереди');
    open.append(sidebarGlyph(live ? 'busy' : 'clock'), text, node('span', 'orbit-go', live ? tr('Открыть') : tr('Продолжить')));
    list.append(open);
  }
  if (orbitLoadFailed) list.append(orbitButton(tr('Не удалось загрузить журнал. Повторить'), 'orbit-more', () => {
    if (!orbitLoading) void loadOrbitWork();
  }));
  else if (!rows.length) list.append(node('p', 'orbit-empty', orbitLoading ? tr('Загружаем задачи…') : tr('Нет незавершённых задач и черновиков.')));
  list.scrollTop = scroll;
  if (focused) [...list.children].find(el => el.dataset.resume === focused)?.focus({preventScroll:true});
}

function renderOrbitRecent(candidates) {
  const list = $('orbit-recent');
  const recent = candidates.slice(0, 3);
  $('orbit-actions').hidden = Boolean(recent.length);
  list.hidden = !recent.length;
  const rows = recent.map(room => {
    const stamp = roomActivityAt(room);
    const day = roomDayGroup(stamp);
    const when = !stamp ? '' : day === tr('Сегодня') ? clock.format(stamp)
      : day === tr('Вчера') ? day : new Date(stamp).toLocaleDateString(uiLocale, {day:'numeric', month:'short'});
    const status = room.busy?.length ? tr('В работе') : room.queued?.length ? tr('В очереди')
      : hasRoomDraft(room.id) ? tr('Черновик') : '';
    return {id:room.id, title:room.title || tr('Новый чат'), folder:shortWorkspace(room.workspace), when, status};
  });
  const signature = JSON.stringify(rows);
  if (lastOrbitRows === signature) return;
  lastOrbitRows = signature;
  const focused = list.contains(document.activeElement) && document.activeElement.dataset.recent;
  list.replaceChildren(...rows.map(row => {
    const button = node('button','orbit-recent-row');
    button.type = 'button';
    button.dataset.recent = row.id;
    button.title = [row.title,row.folder].join(' · ');
    button.append(sidebarGlyph(row.status === tr('В работе') ? 'busy' : 'clock'),
      node('span','orbit-title',row.title), node('span','orbit-folder',row.folder),
      node('span',row.status ? 'orbit-status' : 'orbit-time',row.status || row.when));
    button.onclick = () => selectRoom(row.id);
    return button;
  }));
  if (focused) [...list.children].find(button => button.dataset.recent === focused)?.focus({preventScroll:true});
}
function designPicker() {
  const row=node('div','design-options');
  for(const [key,[name,label]] of Object.entries(workDesigns)) {
    const b=settingsButton('',()=>{
      if(savedDesign()!==key || !designModes[key]) uiMotion.reveal(()=>pickDesign(key));
    },'design-choice');
    b.dataset.designChoice=key;
    markDesign(b,savedDesign()===key);
    b.append(designPreview(key),node('strong','',name),node('small','',label));
    row.append(b);
  }
  return bbCard(tr('Рабочее пространство'),row,node('p','design-hint',tr('Нажмите на выбранную тему ещё раз, и светлый вид сменится тёмным или наоборот. Для своей палитры выберите Mecode: смена дизайна не сбрасывает ваши цвета.')));
}
function readPaperTabs() {
  try {const ids=JSON.parse(localStorage.getItem('mecode.paper.tabs'));if(Array.isArray(ids))return [...new Set(ids.filter(id=>typeof id==='string'))];} catch {}
  return [];
}
let paperIds=readPaperTabs(), lastPaperState='';
function updatePaperTabs() {
  const bar=$('paper-tabs');
  if(!bar || savedDesign()!=='paper')return;
  if(activeId && rooms.has(activeId) && !paperIds.includes(activeId)) paperIds.push(activeId);
  const ids=paperIds.filter(id=>rooms.has(id));
  const sig=JSON.stringify([activeId,ids.map(id=>[id,rooms.get(id).title])]);
  if(lastPaperState===sig)return;
  lastPaperState=sig;
  localStorage.setItem('mecode.paper.tabs',JSON.stringify(paperIds));
  const list=node('div','paper-list');
  for(const id of ids){
    const room=rooms.get(id), title=room.title || tr('Новый чат');
    const tab=node('div','paper-tab');
    const open=settingsButton(title,()=>selectRoom(id),'paper-open');
    open.title=[title,room.workspace].filter(Boolean).join(' · ');
    if(id===activeId) open.setAttribute('aria-current','page');
    const close=settingsButton('×',()=>{
      const pos=ids.indexOf(id);
      paperIds=paperIds.filter(x=>x!==id);
      if(activeId===id) selectRoom(ids[pos+1]||ids[pos-1]||null);
      else updatePaperTabs();
    },'paper-close');
    close.title=tr('Закрыть вкладку: ')+title;
    close.setAttribute('aria-label',close.title);
    tab.append(open,close); list.append(tab);
  }
  const plus=settingsButton('+',openNewChatDraft,'paper-plus');plus.title=tr('Новый чат');plus.setAttribute('aria-label',plus.title);
  bar.replaceChildren(list,plus);
  list.querySelector('[aria-current]')?.parentElement.scrollIntoView({block:'nearest',inline:'nearest'});
}
function initWorkDesigns(){
  const tabs=node('nav','paper-tabs');tabs.id='paper-tabs';tabs.setAttribute('aria-label',tr('Вкладки чатов'));
  const brand=document.querySelector('.brand');brand.after(tabs);
  const picker=settingsButton('',()=>openSettings('appearance'),'icon-button design-switch');
  picker.title=tr('Дизайн рабочего пространства');picker.setAttribute('aria-label',picker.title);
  picker.append(node('span','design-icon'));brand.after(picker);
  const tools=node('nav','studio-rail');tools.setAttribute('aria-label',tr('Инструменты Studio'));
  for(const id of ['new-room','open-project-files','open-changes','open-run-review','open-tasks','open-preview','terminal','sidebar-settings-toggle']) {
    const terminal=id==='terminal';
    const source=terminal?document.querySelector('button[data-panel=terminal]'):$(id);
    const button=settingsButton('',()=>{
      if(!terminal)return source.click();
      setPanelVisibility($('inspector'),true,button);selectPanel('terminal');
    },'icon-button studio-action');
    const title=source.title || source.getAttribute('aria-label') || source.textContent.trim();
    button.title=title;button.setAttribute('aria-label',title);button.dataset.command=id;
    const icon=source.querySelector('svg');
    if(icon)button.append(icon.cloneNode(true));else setLabel(button,terminal?'>_':'⚙');
    const refresh=()=>{button.disabled=source.disabled;button.setAttribute('aria-pressed',source.getAttribute('aria-expanded')||source.getAttribute('aria-pressed')||'false');};
    new MutationObserver(refresh).observe(source,{attributes:true,attributeFilter:['disabled','aria-expanded','aria-pressed']});refresh();tools.append(button);
  }
  document.querySelector('.shell').before(tools);
  updatePaperTabs();
  trackTopbarHeight();
}
// The Paper design wraps the topbar to two rows on narrow windows; drawers must start below the real header.
function trackTopbarHeight(){
  const bar=document.querySelector('.topbar');
  if(!bar)return;
  const apply=()=>{
    const height=Math.round(bar.getBoundingClientRect().height);
    document.documentElement.style.setProperty('--topbar-live', height > 0 ? height+'px' : '');
  };
  if(typeof ResizeObserver==='function'){
    new ResizeObserver(apply).observe(bar);
  }
  window.addEventListener?.('resize',apply);
  apply();
}
