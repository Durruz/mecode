'use strict';
// The desktop scheduler, not this window, owns execution and saved progress.
function teamStage(run,index) {
  if (index < run.completed_steps) return 'done';
  if (index > run.completed_steps) return 'waiting';
  if (run.status === 'failed' || run.status === 'canceled') return 'blocked';
  return run.steps[index]?.status === 'running' ? 'running' : 'waiting';
}
function teamDefaults(providers) {
  const choose = id => (providers.find(p => p.id === id) || providers[0]).id;
  return [
    {role:'Архитектор',target:choose('claude'),instruction:'Изучи проект. Не меняй файлы. Составь краткий план и укажи критерии готовности.'},
    {role:'Разработчик',target:choose('codex'),instruction:'Реализуй согласованную цель по плану предыдущего шага. Проверь изменения.'},
    {role:'Ревьюер',target:choose('claude'),instruction:'Проверь результат и критерии готовности. Не меняй файлы. Перечисли замечания или подтверди результат.'}
  ];
}
function openTeam(room) {
  if (!room || !room.workspace) return showError('inline-error','Сначала откройте чат в папке проекта.');
  closeComposerPopover();
  const dialog=node('dialog','brain team-dialog');dialog.id='team-dialog';
  const head=node('div','brain-head'),body=node('div','brain-body'),error=node('p','inline-error'),actions=node('div','brain-actions');
  const title=node('h2','','Команда');title.id='team-title';dialog.setAttribute('aria-labelledby',title.id);
  error.setAttribute('role','alert');
  const btn=(label,fn,cls='bb-button')=>settingsButton(label,fn,cls);
  head.append(title,btn('Закрыть',()=>dialog.close()));
  dialog.append(head,node('p','brain-scope',room.workspace),error,body,actions);document.body.append(dialog);
  let boardId='',poll,busy=false,refreshing=false,revision=0;
  function fail(e){error.textContent=e.message||String(e);}
  async function act(fn){
    if(busy)return;
    busy=true;revision++;error.textContent='';
    try{await fn();}catch(e){fail(e);}finally{busy=false;}
  }
  dialog.onclose=()=>{clearInterval(poll);dialog.remove();};dialog.showModal();
  const list=async()=> (await loadWorkflowRuns()).filter(r=>r.team && r.workspace===room.workspace);
  function editor(providers,runs){
    boardId='';body.replaceChildren();actions.replaceChildren();title.textContent='Команда · новый запуск';
    if(runs.length){
      const history=node('div','brain-actions');
      const select=settingsSelect(runs.map(r=>[r.id,`${workflowLabels[r.status]} · ${r.title}`]),runs[0].id);
      select.setAttribute('aria-label','Предыдущие запуски команды');
      history.append(select,btn('Доска',()=>board(runs.find(r=>r.id===select.value))));body.append(history);
    }
    if(room.workflow || !providers.length){body.append(node('p','brain-scope',room.workflow?'Для нового запуска откройте обычный чат проекта.':'Включите агента в настройках.'));return;}
    const goal=node('textarea','brain-text');goal.placeholder='Какой результат нужно получить?';goal.maxLength=4000;goal.setAttribute('aria-label','Общая цель');
    const cards=node('div','brain-list');
    const rows=teamDefaults(providers);
    body.append(node('h3','','Общая цель'),goal,node('p','brain-scope','Отдельный чат, общая папка, по одному ходу на шаг. Модели и доступ — из этого чата. Роли не ограничивают права на файлы.'),cards);
    const add=btn('+ Шаг',()=>{rows.push({target:rows.at(-1).target,role:'',instruction:''});draw();cards.lastChild.querySelector('input').focus();});
    const start=btn('Проверить и запустить',()=>act(async()=>{
      if(!goal.value.trim()){goal.focus();throw Error('Опишите цель команды.');}
      if(rows.some(r=>!r.role.trim()||!r.instruction.trim()))throw Error('Заполните роль и задание каждого шага.');
      const team={goal:goal.value.trim(),tasks:rows.map(r=>({...r}))};
      if(!(await confirmChatAction('Запустить команду?',`${rows.length} ходов в папке ${room.workspace}. ${rows.map((r,i)=>`${i+1}. ${r.role}: ${agentLabelForTeam(r.target)}`).join(' · ')}. Агенты могут менять файлы в пределах своих разрешений и расходовать токены.`,'Запустить')))return;
      if(!dialog.open)return;
      const run=await settingInvoke('start_team',{roomId:room.id,team});board(run);
    }),'send');
    function agentLabelForTeam(id){
      const cfg=composerAgentSettings(room,id),permission=cfg?.permission||'read';
      return `${names[id]||id} · ${modelLabel(id,cfg?.model)} · ${permissionLabel(id,permission)}`;
    }
    function draw(){
      add.disabled=rows.length>=8;cards.replaceChildren();
      rows.forEach((row,i)=>{
        const card=node('article','brain-card'),top=node('div','team-fields');
        const role=node('input','bb-input');role.placeholder='Название роли';role.setAttribute('aria-label',`Роль ${i+1}`);role.value=row.role;role.maxLength=60;role.oninput=()=>row.role=role.value;
        const who=settingsSelect(providers.map(p=>[p.id,p.name]),row.target);who.setAttribute('aria-label',`Агент ${i+1}`);
        const info=node('small','');const describe=()=>{row.target=who.value;info.textContent=agentLabelForTeam(row.target);};who.onchange=describe;describe();
        const prompt=node('textarea','brain-text');prompt.setAttribute('aria-label',`Задание ${i+1}`);prompt.maxLength=2000;prompt.placeholder='Задание';prompt.value=row.instruction;prompt.oninput=()=>row.instruction=prompt.value;
        const up=btn('↑',()=>{[rows[i],rows[i-1]]=[rows[i-1],rows[i]];draw();});up.disabled=i===0;up.setAttribute('aria-label','Поднять шаг');
        const remove=btn('×',()=>{rows.splice(i,1);draw();});remove.disabled=rows.length===1;remove.setAttribute('aria-label','Удалить шаг');
        top.append(node('strong','',String(i+1)),role,who,up,remove);card.append(top,info,prompt);cards.append(card);
      });
    }
    draw();actions.append(add,node('span','brain-scope','До 8 шагов'),start);goal.focus();
  }
  function board(run){
    boardId=run.id;body.dataset.last=run.status+':'+run.completed_steps;workflowRunsByRoom.set(run.room_id,run);title.textContent='Команда · '+workflowLabels[run.status];
    const scroll=boardId===body.dataset.run?body.scrollTop:0;body.dataset.run=run.id;
    const meter=node('progress');meter.value=run.completed_steps;meter.max=run.total_steps;meter.setAttribute('aria-label','Готово');
    body.replaceChildren(node('h3','team-goal',run.team.goal),node('p','brain-scope',`Готово ${run.completed_steps} из ${run.total_steps}`),meter);
    const grid=node('div','team-grid');body.append(grid);
    for(const [stage,label] of [['waiting','Ожидает'],['running','В работе'],['done','Готово']]){
      const col=node('section','team-col');col.append(node('h3','',label));grid.append(col);
      run.team.tasks.forEach((row,i)=>{
        const state=teamStage(run,i);if((state==='blocked'?'waiting':state)!==stage)return;
        const card=node('article',`brain-card team-${state}`);
        card.append(node('strong','',`${i+1}. ${row.role}`),node('small','',names[row.target]||row.target),node('p','',row.instruction));
        if(state==='blocked')card.append(node('b','inline-error',run.status==='failed'?'Ошибка':'Остановлено'));
        col.append(card);
      });
      if(col.children.length===1)col.append(node('p','brain-scope','Нет задач'));
    }
    if(run.error)body.append(node('p','inline-error',run.error));body.scrollTop=scroll;
    const chat=btn('Открыть чат',()=>act(async()=>{
      const snapshot=await request(roomPath(run.room_id));applyEvent({type:'room_updated',room:snapshot});dialog.close();selectRoom(run.room_id);
    }));
    actions.replaceChildren(chat,node('span'));
    if(!room.workflow)actions.append(btn('Другой запуск',()=>act(init)));
    if(isActiveWorkflow(run))actions.append(btn('Остановить',()=>act(async()=>board(await settingInvoke('cancel_workflow',{runId:run.id})))));
    else if(run.completed_steps<run.total_steps)actions.append(btn('Продолжить',()=>act(async()=>{
      if(await confirmChatAction('Продолжить команду?',`Начиная с шага ${run.completed_steps+1}. Незавершённый шаг может повторить уже внесённые изменения.`,'Продолжить'))board(await settingInvoke('resume_workflow',{runId:run.id}));
    }),'send'));
  }
  async function init(){
    const runs=await list();if(!dialog.open)return;
    const own=runs.find(r=>r.room_id===room.id);if(own){board(own);return;}
    editor([...providerInfo.values()].filter(p=>p.enabled),runs);
  }
  void act(init);
  poll=setInterval(async()=>{
    const id=boardId, epoch=revision;
    if(!id||busy||refreshing||!dialog.open||!isActiveWorkflow(workflowRunsByRoom.get(id)))return;
    refreshing=true;
    try{
      const runs=await settingInvoke('list_workflow_runs');
      if(!dialog.open || boardId!==id || epoch!==revision)return;
      const current=runs.find(r=>r.id===id);
      if(!current)throw Error('Запуск не найден');
      if(current.status+':'+current.completed_steps!==body.dataset.last){
        board(current);
        if(activeId===id)renderControls();
      }
    }catch(e){if(epoch===revision)fail(e);}finally{refreshing=false;}
  },1250);
}
