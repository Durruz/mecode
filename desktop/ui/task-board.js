"use strict";
const boardStages = new Map([['todo',tr('К выполнению')],['doing',tr('В работе')],['done',tr('Готово')]]);
function boardStorageKey(room) {
  const path = String(room.workspace || '').replaceAll('\\','/').replace(/\/+$/, '');
  return 'mecode.board.v1.' + (path || room.id);
}
function boardItems(items, stage, query) {
  const text = query.trim().toLocaleLowerCase();
  return items.filter(t => (!stage || t.stage === stage) && t.title.toLocaleLowerCase().includes(text))
    .sort((a,b) => Number(a.stage==='done')-Number(b.stage==='done') || (a.date || '9999').localeCompare(b.date || '9999'));
}
function renderTaskBoard(room) {
  const card = bbCard(shortWorkspace(room.workspace));
  card.classList.add('plan-board');
  card.title = room.workspace || '';
  const key = boardStorageKey(room);
  let items;
  try {
    items = JSON.parse(localStorage.getItem(key) || '[]');
    if (!Array.isArray(items) || !items.every(t => t && typeof t.title==='string' && typeof t.id==='string' && typeof t.date==='string' && boardStages.has(t.stage))) throw Error();
  } catch {
    card.append(node('p','task-error',tr('Не удалось прочитать план. Исходные данные не изменены.')));
    return card;
  }
  const summary = node('p','metric-sub');
  summary.setAttribute('aria-live','polite');
  const progress = node('progress');
  progress.setAttribute('aria-label',tr('Выполнено задач'));
  const form = node('form','plan-form');
  function input(type, label) {
    const el = node('input','bb-input');
    el.type=type;
    el.placeholder=label;
    el.setAttribute('aria-label', label);
    return el;
  }
  const title = input('text',tr('Что нужно сделать?'));
  title.maxLength=220;
  title.required=true;
  const date = input('date',tr('Срок'));
  const submit = node('button','bb-button',tr('Добавить'));
  const cancel = settingsButton(tr('Отмена'), reset, 'bb-button');
  const query = input('search',tr('Поиск по плану'));
  const filter = settingsSelect([['',tr('Все этапы')], ...boardStages], '');
  filter.setAttribute('aria-label',tr('Фильтр задач'));
  const error = node('p','task-error');
  error.setAttribute('role','alert');
  const list = node('div','tasks-list');
  const tools = node('div','panel-tools');
  tools.append(query,filter);
  form.append(title, date, submit, cancel);
  card.append(summary,progress,form,tools,error,list);
  let editing = null;
  function reset() {
    editing=null;
    title.value=date.value='';
    submit.textContent=tr('Добавить');
    cancel.hidden=true;
  }
  function save(next) {
    try { localStorage.setItem(key,JSON.stringify(next)); }
    catch { error.textContent=tr('Не удалось сохранить план. Проверьте место в хранилище.'); return false; }
    items=next;
    error.textContent='';
    draw();
    return true;
  }
  function draw() {
    list.replaceChildren();
    const done = items.filter(t=>t.stage==='done').length;
    summary.textContent=tr`Готово ${done} из ${items.length} · хранится на этом устройстве`;
    tools.hidden = !items.length;
    progress.hidden = !items.length;
    summary.hidden = !items.length;
    progress.max=items.length || 1;
    progress.value=done;
    const today = new Date();
    today.setHours(0,0,0,0);
    const visible = boardItems(items,filter.value,query.value);
    if (!visible.length) list.append(node('p','metric-sub',items.length?tr('Нет совпадений'):tr('План хранится на этом устройстве.')));
    for (const task of visible) {
      const row=node('article',`task-card plan-${task.stage}`);
      row.append(node('strong','',task.title));
      if (task.date) {
        const due=new Date(task.date+'T00:00:00');
        const late=task.stage!=='done' && due<today;
        row.append(node('small',late?'task-error':'metric-sub',(late?tr('Просрочено · '):tr('Срок · '))+due.toLocaleDateString(uiLocale)));
      }
      const actions=node('div','task-actions');
      const stage=settingsSelect([...boardStages],task.stage);
      stage.setAttribute('aria-label',tr`Этап: ${task.title}`);
      stage.onchange=()=>{ if (!save(items.map(t=>t.id===task.id?{...t,stage:stage.value}:t))) stage.value=task.stage; };
      actions.append(stage,settingsButton(tr('Изменить'),()=>{
        editing=task.id;
        title.value=task.title;
        date.value=task.date;
        cancel.hidden=false;
        submit.textContent=tr('Сохранить');
        title.focus();
      },'bb-button'),settingsButton(tr('Удалить'),async()=>{
        if (await confirmChatAction(tr('Удалить задачу?'),task.title,tr('Удалить')) && save(items.filter(t=>t.id!==task.id)) && editing===task.id) reset();
      },'bb-button'));
      row.append(actions);
      list.append(row);
    }
  }
  form.onsubmit=event=>{
    event.preventDefault();
    const fields={title:title.value.trim(),date:date.value};
    if(!fields.title) {title.focus();return;}
    const next=editing?items.map(t=>t.id===editing?{...t,...fields}:t):[...items,{...fields,id:crypto.randomUUID(),stage:'todo'}];
    if(save(next)) {reset();query.value=filter.value='';draw();title.focus();}
  };
  query.oninput=filter.onchange=draw;
  reset();
  draw();
  return card;
}
