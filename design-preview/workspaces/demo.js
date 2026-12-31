const $ = selector => document.querySelector(selector);
const app = $('#app');
const dialog = $('dialog');
const modes = [
  ['chat', 'dialog', 'Диалог'],
  ['project', 'split', 'Проект'],
  ['review', 'review', 'Ревью'],
];
const theme = { chat: 'dark', project: 'light', review: 'dark' };
const panels = { chat: 'preview', project: 'preview', review: 'diff' };
const folded = new Set();
const drafts = {}, attachments = {}, messages = {};
const pinned = new Set();
const wide = matchMedia('(min-width: 1000px)');
const medium = matchMedia('(min-width: 780px)');
let mode = modes.find(([id]) => id === location.hash.slice(1))?.[0] || 'chat';
let room = 0, selectedFile = 0, project = 'Tempo', search = '';
let nav = false, editor = mode !== 'chat', hiddenSide = false, grouped = false, narrow = false;
let decision = '', permission = 'Разрешать правки', model = 'Codex', activity = false;
let stepsOpen;
let log = 'terminal', terminal = true;
const timer = { left: 1500, duration: 1500, until: 0, day: null };
const esc = text => String(text).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
const btn = (act, body, cls = '', label = '', attrs = '') =>
  `<button type="button" class="${cls}" data-act="${act}" ${label ? `title="${esc(label)}" aria-label="${esc(label)}"` : ''} ${attrs}>${body}</button>`;
const ib = (act, name, label, cls = '', size = 18) => btn(act, icon(name, size), 'icon ' + cls, label);
const pressed = value => `aria-pressed="${!!value}"`;
const current = () => room < 0 ? 'Новый чат' : rooms[room][0];
const activeProject = () => room < 0 ? project : rooms[room][1];
const hasSide = () => (mode === 'chat' && wide.matches && !hiddenSide) || nav;
const hasTools = () => editor;
const aggregate = files.flatMap(file => file.diff);
function counts(rows = aggregate) {
  const signs = ['+', '-'].map(mark => rows.filter(line => line.startsWith(mark)).length);
  return `<span class="counts"><span class="good">+${signs[0]}</span>${signs[1] ? `<span class="bad">−${signs[1]}</span>` : ''}</span>`;
}
function header() {
  const dark = theme[mode] === 'dark';
  return `<header class="titlebar">
    <div class="brand"><img src="../../desktop/ui/ribbon.svg" width="29" height="26" alt=""><b>Mecode</b>
      ${ib('nav','sidebar','Панель чатов', 'toggle-side')}
    </div>
    <nav class="tabs modes" aria-label="Варианты дизайна">${modes.map(([id, name, label], i) =>
      btn('mode:'+id, icon(name,17) + label, '', label + ' · Alt+' + (i+1), pressed(id === mode))).join('')}</nav>
    <div class="tools">${ib('new','plus','Новый чат', 'quick-new')}
      ${ib('search','search','Поиск чатов · Ctrl+K','quick-search')}
      ${!editor && room===0 ? ib('tools:diff','files','Изменённые файлы','extra')+
        ib('tools:terminal','terminal','Терминал','extra')+
        ib('tools:preview','pc','Предпросмотр проекта','extra')+'<i></i>' : ''}
      ${ib('theme',dark?'sun':'moon',dark?'Светлая тема':'Тёмная тема')}
      ${ib('settings','gear','Настройки макета','extra')}
    </div></header>`;
}
function sidebar() {
  return `<aside class="side" aria-label="Чаты">
    <div class="new-line">${btn('new',icon('plus',19)+'Новый чат<kbd>Ctrl N</kbd>','primary new-chat')}
    ${ib('nav','close','Закрыть список','close-list')}</div>
    <label class="search">${icon('search',17)}<input type="search" value="${esc(search)}" placeholder="Поиск чатов" aria-label="Поиск чатов"><kbd>Ctrl K</kbd></label>
    <div class="history"></div>
    <div class="side-footer">${btn('group',icon(grouped?'time':'folder',17)+(grouped?'По времени':'По проектам'))}
    ${btn('archive',icon('archive',17)+'Архив')}</div>
  </aside>`;
}
function historyList() {
  if (!$('.history')) return;
  const list = {};
  rooms.forEach(([title, folder], index) => {
    if (index === 8 || ![title,folder].join(' ').toLowerCase().includes(search.toLowerCase().trim())) return;
    const group = pinned.has(index) ? 'Закреплены' : grouped ? folder :
      index < 3 || index >= 9 ? 'Сегодня' : index < 6 ? 'Вчера' : 'На этой неделе';
    (list[group] ||= []).push(index);
  });
  const keys = Object.keys(list).sort((a,b) => Number(b === 'Закреплены') - Number(a === 'Закреплены'));
  $('.history').innerHTML = keys.map(key => {
    const collapsed = folded.has(key);
    const chats = list[key].sort((a,b)=>a>=9 || b>=9 ? b-a : a-b).map(id => {
      const [title, folder, time] = rooms[id];
      return btn('room:'+id, `<span class="row-title">${esc(title)}</span><small><span class="dot ${folder}"></span>${folder}<time>${time}</time></small>`,
        'room', title, id === room ? 'aria-current="true"' : '');
    });
    return `<section>${btn('fold:'+key,icon(collapsed?'next':'down',14)+key, 'group', '', `aria-expanded="${!collapsed}"`)}
      ${collapsed ? '' : chats.join('')}</section>`;
  }).join('') || '<p class="muted">Чаты не найдены</p>';
}
function rail() {
  return `<nav class="rail" aria-label="Панели">
    ${ib('new','plus','Новый чат','primary',21)}
    ${ib('nav','chats','История чатов',nav?'chosen':'',21)}
    ${ib('search','search','Поиск чатов','',21)}
    ${ib('grouped','folder','Проекты','',21)}
    ${ib('archive','archive','Архив','',20)}
    <div class="spacer"></div>${ib('help','info','О макете','',21)}
  </nav>`;
}
function preview(large = false) {
  const day = timer.day ?? theme[mode] === 'light';
  const playing = !!timer.until;
  return `<div class="scene ${large ? 'large' : 'inline'} ${day?'day':'night'}">
    <div class="landscape"></div>
    <div class="scene-top"><strong>${icon('watch',21)}Tempo</strong>
      <div class="tabs period">${['sun','moon'].map((name,i)=>btn('sky:'+i,icon(name,16),'',i?'Ночной фон':'Дневной фон',pressed(i === (day?0:1)))).join('')}</div>
    </div>
    <div class="dial">
      ${large ? `<div class="tabs duration">${[1500,300].map((s,i)=>btn('duration:'+s,i?'Перерыв':'Фокус','','',pressed(timer.duration === s))).join('')}</div>` : ''}
      <div class="digits" role="timer">${timeLeft()}</div>
      <div class="transport">${btn('start',icon(playing?'pause':'play',16)+(playing?'Пауза':'Старт'),'start')}
        ${ib('reset','reset','Сбросить таймер','restart',17)}</div>
    </div>
    ${large?'':ib('expand','expand','Развернуть предпросмотр','enlarge',17)}
  </div>`;
}
function fileList() {
  return `<div class="file-list">${files.map(({path,diff},i) =>
    btn('file:'+i,`<span class="file-type f${i}">${['JS','#','JS'][i]}</span><span class="filename">${path}</span>${counts(diff)}`,
      'file',path,pressed(hasTools() && panels[mode]==='diff' && selectedFile===i))).join('')}</div>`;
}
function result() {
  const list = mode === 'project';
  const opened = list ? (stepsOpen ?? matchMedia('(min-width:1100px) and (min-height:755px)').matches) : activity;
  return `<article class="answer">
    <div class="author"><span class="avatar">${icon('codex',21)}</span><b>Codex</b><time>14:32</time>
      ${btn('activity',icon('ok',15)+'Готово за 38 с'+icon(opened?'down':'next',13),'progress','',`aria-expanded="${opened}"`)}
    </div>
    ${opened ? `<ol class="steps">${steps.map(step=>`<li>${icon('check',15)}${step}</li>`).join('')}</ol>`:''}
    <p>${answer}</p>
    ${mode==='chat' ? preview() : ''}
    ${list ? `<div class="changes"><div class="summary">Изменения ${counts()}</div>${fileList()}</div>` : ''}
    <div class="results">${list?'':btn('tools:diff',icon('git',16)+'3 файла '+counts()+icon('next',14),'diff-link')}
      ${btn('tools:checks',icon('ok',16)+'4 теста пройдены','tested')}
      ${ib('copy','copy','Скопировать ответ','copy',16)}</div>
    ${mode === 'review' ? btn('tools:preview',icon('eye',17)+'Посмотреть таймер'+icon('arrow',15),'see-preview') : ''}
  </article>`;
}
function conversation() {
  const crumb = btn('grouped',icon('folder',17)+activeProject(),'crumb','Чаты по проектам');
  const prompt = room === 0 ? question : rooms[room]?.[3];
  const reply = rooms[room]?.[4];
  return `<main class="conversation">
    <div class="pane-head chat-head">${mode === 'chat'?crumb+'<span class="slash">/</span>':''}
      <h1>${esc(current())}</h1>
      ${room>=0 ? ib('pin','pin',pinned.has(room)?'Открепить чат':'Закрепить чат',pinned.has(room)?'chosen pin':'pin',16) : ''}
      <div class="spacer"></div>
      ${mode==='review' ? ib('new','plus','Новый чат') : ''}
      ${btn('toggle',icon('split',17)+'<span>Панель проекта</span>', 'panel-toggle','Панель проекта · Ctrl+J',pressed(hasTools()))}
    </div>
    <div class="feed"><div class="thread">
      ${room<0 ? `<div class="empty"><img src="../../desktop/ui/ribbon.svg" width="52" alt=""><h2>Над чем работаем?</h2>
        ${btn('room:0',icon('time',17)+'Вернуться к таймеру','quiet')}</div>` : ''}
      ${prompt?`<div class="user">${esc(prompt)}</div>`:''}
      ${room===0 ? result() : reply? `<article class="answer"><div class="author"><span class="avatar">${icon('codex',21)}</span><b>Codex</b></div><p>${esc(reply)}</p></article>`:''}
      ${(messages[room]||[]).map(t=>`<div class="user">${esc(t)}</div><p class="muted receipt">Сообщение осталось в макете</p>`).join('')}
    </div></div>
    ${composer()}
  </main>`;
}
function composer() {
  return `<div class="composer-wrap"><div class="composer">
    <div class="attachments">${(attachments[room]||[]).map((name,i)=>btn('remove:'+i,icon('clip',14)+`<span>${esc(name)}</span>`+icon('close',13),'attachment','Убрать '+name)).join('')}</div>
    <textarea placeholder="Опишите задачу или задайте вопрос…" rows="2" aria-label="Сообщение">${esc(drafts[room]||'')}</textarea>
    <div class="composer-actions">${ib('attach','plus','Прикрепить файлы','attach',20)}
      ${btn('model',icon(model==='Codex'?'codex':'code',17)+model+icon('down',13),'model')}
      ${btn('access',icon('shield',16)+`<span>${permission}</span>`+icon('down',13),'permission',permission)}
      ${btn('send',icon('up',21),'primary icon send','Отправить в макет · Enter')}
    </div></div>
    <div class="under">${btn('grouped',icon('folder',15)+activeProject()+icon('down',12),'','Чаты по проектам')}
    <span>${icon('git',14)}main</span>
    <div class="spacer"></div>${btn('density',icon('list',15)+(document.body.classList.contains('compact')?'Компактно':'Обычный вид'),'','Изменить плотность интерфейса')}</div>
  </div>`;
}
function codePane() {
  const file = files[selectedFile];
  let prev = file.start, next = prev;
  const lines = file.diff.map(line => {
    const sign = line[0], add = sign === '+', del = sign === '-';
    const src = esc(line.slice(1)).replace(/(&quot;.*?&quot;|\b(?:export|const|function|return|new|import|from)\b|\b\d+\b|\b\w+(?=\())/g,
      word => `<span class="${word.startsWith('&')?'str':/^\d/.test(word)?'num':/^(export|const|function|return|new|import|from)$/.test(word)?'kw':'fn'}">${word}</span>`);
    return `<div class="line ${add?'add':del?'del':''}"><span>${add?'':prev++}</span><span>${del?'':next++}</span><b>${sign}</b><code>${src}</code></div>`;
  }).join('');
  return `<div class="diff">
    <div class="file-tabs">${files.map(({path},i)=>btn('file:'+i,`<span class="file-type f${i}">${i===1?'#':'JS'}</span>${path.split('/')[1]}`,'',path,pressed(i===selectedFile))).join('')}</div>
    <div class="code-info">${icon('git',15)} main ${icon('next',13)} <b>${file.path}</b>${counts(file.diff)}</div>
    <div class="code-scroll"><div class="source">${lines}</div></div>
  </div>`;
}
function testLog(type) {
  return type==='checks' ?
    `<div class="checks"><strong>${icon('ok',19)}4 из 4 тестов пройдены</strong>
    ${checks.map(v => `<div>${icon('check',16)}${v}</div>`).join('')}</div>` :
    `<pre><span class="muted">PS D:\\Tempo&gt;</span> npm test

<span class="good"> ✓</span> tests/theme.test.js <span class="muted">(4 tests)  8ms</span>
   Tests   <span class="good">4 passed</span> (4)
   Duration   312ms</pre>`;
}
function bottomPanel() {
  return terminal ? `<section class="bottom">
    <div class="logs">${btn('log:terminal',icon('terminal',16)+'Терминал','','',pressed(log==='terminal'))}
    ${btn('log:checks',icon('ok',15)+'Проверка','','',pressed(log==='checks'))}
    <div class="spacer"></div>${ib('hide-log','close','Свернуть панель','',16)}</div>
    ${testLog(log)}
  </section>`:'';
}
function verdict() {
  if (decision) return `<div class="decision made">${icon('ok',16)}${decision}${decision==='На доработку'?ib('feedback','edit','Открыть замечание'):''}${btn('undo','Отменить','quiet')}</div>`;
  return `<div class="decision">${btn('feedback','На доработку','secondary')+btn('approve',icon('check',17)+'Принять','primary')}</div>`;
}
function changesSide() {
  return `<aside class="changes-side">
    <div class="pane-head"><b>${icon('folder',18)}Tempo</b>${ib('nav','chats','История чатов')}</div>
    <div class="branch">${icon('git',16)}main</div>
    <div class="file-block"><strong>Изменённые файлы <small>3</small></strong>${fileList()}</div>
    <div class="check-block"><strong>Проверка</strong>${steps.map(step=>`<div>${icon('ok',15)}${step}</div>`).join('')}</div>
    <div class="spacer"></div>
    <div class="overall">Итого ${counts()}</div>
  </aside>`;
}
function inspector() {
  if(room !== 0) return `<section class="inspector">
    <div class="pane-head"><b>${activeProject()}</b><div class="spacer"></div>${ib('toggle','close','Закрыть панель')}</div>
    <div class="empty"><p>В этом чате нет изменений</p>${btn('room:0','Вернуться к таймеру','quiet')}</div>
  </section>`;
  const tab = panels[mode];
  const inReview = mode==='review';
  const tabs = [['preview','eye','Просмотр'],['diff','code','Код'],['checks','ok','Проверка'],['terminal','terminal','Терминал']];
  if(inReview) [tabs[0],tabs[1]] = [tabs[1],tabs[0]];
  return `<section class="inspector" aria-label="Панель проекта">
    <div class="pane-head">
      <nav class="tool-tabs" aria-label="Инструменты Tempo">${tabs.map(([id,n,label])=>btn('tools:'+id,icon(n,16)+`<span>${label}</span>`,'',label,pressed(tab===id))).join('')}</nav>
      <div class="spacer"></div>
      ${ib('toggle','close','Закрыть панель','panel-close')}
    </div>
    ${tab === 'preview' ? `<div class="browser">
      <div class="browser-bar">${icon('pc',16)}<span>localhost:5173</span>
        <div class="spacer"></div>
        ${ib('screen',narrow?'pc':'phone',narrow?'Широкий экран':'Экран телефона','',16)}
        ${ib('expand','expand','Развернуть предпросмотр','',16)}
      </div>
      <div class="viewport ${narrow?'phone':''}">${preview(true)}</div>
    </div>` : tab==='diff' ? codePane()+(inReview?bottomPanel():'') : `<div class="log">${testLog(tab)}</div>`}
    ${verdict()}
  </section>`;
}
function render() {
  const old = $('.feed')?.scrollTop || 0;
  const codeTop = $('.code-scroll')?.scrollTop || 0;
  document.body.dataset.mode = mode;
  document.body.dataset.theme = theme[mode];
  const wideReview = room===0 && mode === 'review' && hasTools() && matchMedia('(min-width:1120px)').matches;
  const drawer = hasSide() && (mode!=='chat' || !wide.matches);
  app.innerHTML = header() + `<div class="workspace ${hasTools()?'with-tools':''}">
    ${drawer?btn('nav','','scrim','Скрыть историю'):''}
    ${hasSide()?sidebar():''}
    ${mode==='project'?rail():''}
    ${wideReview?changesSide():''}
    ${conversation()}
    ${hasTools()?inspector():''}
  </div>
  <footer>
    ${btn('help',icon('info',15)+'Деморежим','','О макете')}
    <span class="status-divider"></span><span class="footer-guide">Ctrl + K &nbsp; Поиск чатов</span>
    <div class="spacer"></div>
    <span class="footer-guide">Alt + 1 / 2 / 3 &nbsp; Сменить вид</span>
    <span class="status-divider"></span><span class="local"><i></i>Локально</span>
  </footer>`;
  historyList();
  $('.feed').scrollTop = old;
  if ($('.code-scroll')) $('.code-scroll').scrollTop = codeTop;
}
function changeMode(id) {
  if (!modes.some(([name])=>name===id)) return;
  nav = false;
  hiddenSide = false;
  editor = id !== 'chat';
  mode = id;
  history.replaceState(null,'','#'+id);
  render();
  if (messages[room]?.length) $('.feed').scrollTop = $('.feed').scrollHeight;
}
function showTools(id) {
  panels[mode]=id;
  editor = true;
  nav = false;
  render();
}
function toggleNav(force=false) {
  if (mode==='chat' && wide.matches) hiddenSide = force ? false : !hiddenSide;
  else nav = force || !nav;
  render();
}
function selectRoom(id) {
  room = id;
  search = '';
  nav = false;
  editor = id === 0 && mode !== 'chat' && medium.matches;
  render();
  $('.feed').scrollTop = messages[id]?.length ? $('.feed').scrollHeight : 0;
  if (room<0) $('textarea').focus();
}
function showDialog(title, body, cls = '') {
  dialog.className=cls;
  dialog.innerHTML = `<div class="dialog-head"><h2 id="dialog-title">${title}</h2>${ib('close','close','Закрыть')}</div>${body}`;
  if (!dialog.open) dialog.showModal();
}
let timeout;
function notify(msg) {
  clearTimeout(timeout);
  $('#toast').textContent = msg;
  timeout = setTimeout(()=>$('#toast').textContent='',2900);
}
function send() {
  const text = drafts[room]?.trim();
  if(!text && !attachments[room]?.length) {
    $('.composer textarea').focus();
    return notify('Напишите сообщение или прикрепите файл');
  }
  if(room === -1) {
    const time = new Date().toLocaleTimeString('ru-RU',{hour:'2-digit',minute:'2-digit'});
    const title = text?.slice(0,42) || attachments[-1][0];
    room = rooms.push([title,project,time])-1;
    drafts[room] = drafts[-1];
    attachments[room] = attachments[-1];
    delete drafts[-1];
    delete attachments[-1];
  }
  (messages[room] ||= []).push([text, ...(attachments[room]||[])].filter(Boolean).join('\n'));
  drafts[room]='';
  attachments[room]=[];
  render();
  $('.feed').scrollTop = $('.feed').scrollHeight;
  $('.composer textarea').focus();
}
function timeLeft() {
  const n = timer.left;
  return [Math.floor(n/60),n%60].map(i=>String(i).padStart(2,'0')).join(':');
}
function refreshScene() {
  document.querySelectorAll('.scene').forEach(el => {el.outerHTML=preview(el.classList.contains('large'))});
}
function tick() {
  if (!timer.until) return;
  timer.left = Math.max(0,Math.ceil((timer.until-Date.now())/1000));
  document.querySelectorAll('.digits').forEach(el => el.textContent=timeLeft());
  if(!timer.left) {timer.until = 0; refreshScene()}
}
setInterval(tick,250);
function choose(title,action,options,selected) {
  showDialog(title, options.map((v,i)=>btn(action+':'+i,v+(selected===v?icon('check'):''),'option')).join(''));
}
const models = ['Codex','Claude','FreeHand'];
const permissions = ['Разрешать правки','Только чтение','Спрашивать'];

document.addEventListener('click',async e=>{
  if(e.target === dialog) {
    const {left,right,top,bottom}=dialog.getBoundingClientRect();
    if(e.clientX<left||e.clientX>right||e.clientY<top||e.clientY>bottom) dialog.close();
  }
  const button = e.target.closest('[data-act]');
  if(!button) return;
  const [action,value] = button.dataset.act.split(':');
  const i = Number(value);
  switch(action) {
    case 'mode': return changeMode(value);
    case 'theme': theme[mode]=theme[mode]==='dark'?'light':'dark'; break;
    case 'nav': return toggleNav();
    case 'new': dialog.close(); project = activeProject(); return selectRoom(-1);
    case 'room': dialog.close(); return selectRoom(i);
    case 'search': toggleNav(true); $('.search input').focus(); return;
    case 'grouped': grouped=true; return toggleNav(true);
    case 'group': grouped=!grouped; break;
    case 'fold': if (folded.has(value)) folded.delete(value); else folded.add(value); return historyList();
    case 'pin': if(pinned.has(room)) pinned.delete(room); else pinned.add(room); break;
    case 'archive': return showDialog('Архив',btn('room:8', icon('chat')+rooms[8][0]+icon('next'),'option'));
    case 'activity': if(mode==='project') stepsOpen=button.getAttribute('aria-expanded')!=='true'; else activity=!activity; break;
    case 'tools': return showTools(value);
    case 'log': log=value; break;
    case 'hide-log': terminal=false; break;
    case 'file': selectedFile=i; showTools('diff'); $('.code-scroll').scrollTop=0; return;
    case 'toggle': editor=!editor; break;
    case 'screen': narrow=!narrow; break;
    case 'expand': return showDialog('Tempo',preview(true),'fullscreen');
    case 'sky': timer.day=i===0; return refreshScene();
    case 'start':
      if (timer.until) {tick();timer.until=0}
      else {if(!timer.left)timer.left=timer.duration;timer.until=Date.now()+timer.left*1000}
      return refreshScene();
    case 'reset': case 'duration':
      if (action==='duration') timer.duration=i;
      timer.until=0; timer.left=timer.duration; return refreshScene();
    case 'copy':
      try {await navigator.clipboard.writeText(room===0?answer:rooms[room][4]); notify('Ответ скопирован')}
      catch {showDialog('Текст ответа',`<p>${answer}</p>`)}
      return;
    case 'attach': return $('#attachment').click();
    case 'remove': attachments[room].splice(i,1); break;
    case 'model': return choose('Кому отправить','model-set',models,model);
    case 'model-set': model=models[i]; dialog.close(); break;
    case 'access': return choose('Доступ к проекту','permission-set',permissions,permission);
    case 'permission-set': permission=permissions[i]; dialog.close(); break;
    case 'send': return send();
    case 'approve': decision='Принято в макете'; break;
    case 'undo': decision=''; comment=''; break;
    case 'feedback':
      showDialog('На доработку',`<textarea rows="4" placeholder="Что нужно исправить?" aria-label="Замечание">${esc(comment)}</textarea>${btn('save','Сохранить замечание','primary')}`);
      $('dialog textarea').focus();return;
    case 'save':
      comment=$('dialog textarea').value.trim();
      if(!comment){$('dialog textarea').focus();$('dialog textarea').placeholder='Добавьте замечание перед сохранением';return}
      decision='На доработку'; dialog.close(); break;
    case 'help': return showDialog('Варианты Mecode',`<p>Alt + 1 — переписка с результатом в чате.<br>Alt + 2 — проект рядом с чатом.<br>Alt + 3 — сравнение кода и проверка.</p>
      <p>Tempo — пример проекта. Таймер можно запустить. Сообщения, тесты и решения о правках демонстрационные. Файлы не загружаются. Перезагрузка сбрасывает макет.</p>`);
    case 'settings':
      return showDialog('Настройки макета',
        btn('theme',icon(theme[mode]==='dark'?'sun':'moon')+(theme[mode]==='dark'?'Светлая тема':'Тёмная тема'),'option')+
        btn('density',icon('list')+($('body').classList.contains('compact')?'Обычные отступы':'Компактные отступы'),'option')+
        btn('help',icon('info')+'О демонстрации','option'));
    case 'density': document.body.classList.toggle('compact'); break;
    case 'close': return dialog.close();
  }
  dialog.close();
  render();
  if(e.detail === 0) [...app.querySelectorAll('button')].find(el=>el.dataset.act===button.dataset.act&&el.offsetWidth)?.focus();
});
let comment = '';
document.addEventListener('input',e=>{
  if(e.target.matches('.composer textarea')) drafts[room] = e.target.value;
  if(e.target.matches('.search input')) {search=e.target.value;historyList()}
});
$('#attachment').addEventListener('change',e=>{
  (attachments[room] ||= []).push(...[...e.target.files].map(f=>f.name));
  e.target.value='';
  render();
});
document.addEventListener('keydown',e=>{
  if(dialog.open||e.isComposing)return;
  if(e.altKey && ['1','2','3'].includes(e.key)) {e.preventDefault();return changeMode(modes[Number(e.key)-1][0])}
  if(e.ctrlKey && ['KeyK','KeyJ','KeyN'].includes(e.code)) {
    e.preventDefault();
    $(e.code==='KeyK'?'.quick-search':e.code==='KeyJ'?'.panel-toggle':'.quick-new').click();
  }
  if(e.key==='Escape') {
    if(nav) nav=false;
    else if(editor) editor=false;
    else if(search) search='';
    else return;
    render();
  }
  if(e.key==='Enter'&&!e.shiftKey&&e.target.matches('.composer textarea')) {e.preventDefault();send()}
});
for (const mq of [wide,medium,matchMedia('(min-width:1120px)'),matchMedia('(min-width:1100px) and (min-height:755px)')]) {
  mq.addEventListener('change',()=>{nav=false;render()});
}
render();
