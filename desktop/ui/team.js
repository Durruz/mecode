'use strict';
function teamStage(run,index) {
  const state=run.steps[index]?.status;
  if (run.team?.tasks) {
    if(state==='completed')return 'done';
    if(state==='failed'||state==='canceled')return 'blocked';
    if(state==='running')return isActiveWorkflow(run)?'running':'blocked';
    return 'waiting';
  }
  if(index<run.completed_steps)return 'done';
  if(index>run.completed_steps)return 'waiting';
  if(['failed','canceled'].includes(run.status))return 'blocked';
  return state==='running'?'running':'waiting';
}
function teamDefaults(providers) {
  const choose=id=>(providers.find(p=>p.id===id)||providers[0]).id;
  return [
    {role:'Руководитель',target:choose('claude'),instruction:'Изучи проект, составь план и укажи критерии готовности. Не меняй файлы.'},
    {role:'Разработчик',target:choose('codex'),instruction:'Реализуй цель по плану предыдущего шага. Проверь изменения.'},
    {role:'Ревьюер',target:choose('claude'),instruction:'Проверь результат и критерии готовности. Не меняй файлы. Перечисли замечания.'}
  ];
}
function teamFiles(raw){return [...new Set(raw.split(/\r?\n/).map(s=>s.trim()).filter(Boolean))];}
function teamSummary(run){
  const n=run.completed_steps,total=run.total_steps,t=run.team;
  return [n+' / '+total+'  ·  '+Math.round(n*100/total)+'%',(t.turns||0)+' / '+(t.max_turns||16)+' ходов',
    (t.estimated?'≈ ':'')+(t.tokens||0).toLocaleString('ru')+(t.max_tokens?' / '+t.max_tokens:'')+' токенов'].join('     ·     ');
}
function pilotSteps(raw,target,settings) {
  const lines=raw.split(/\r?\n/).map(x=>x.trim()).filter(Boolean);
  if(!lines.length || lines.length>8 || lines.some(s=>s.length>2000)) throw Error("Укажите от 1 до 8 шагов до 2000 символов каждый.");
  return lines.map((instruction,i)=>({target,role:"Этап "+(i+1),instruction,settings:{...settings}}));
}
function openTeam(room,pilot=false) {
  if(!room?.workspace)return showError('inline-error','Сначала откройте чат в папке проекта.');
  closeComposerPopover();
  const dialog=node('dialog','brain team-dialog');dialog.id='team-dialog';
  const head=node('div','brain-head'),body=node('div','brain-body'),error=node('p','inline-error'),actions=node('div','brain-actions');
  const title=node('h2','','Команда');title.id='team-title';dialog.setAttribute('aria-labelledby',title.id);
  error.setAttribute('role','alert');
  const btn=(label,fn,cls='bb-button')=>settingsButton(label,fn,cls);
  const field=(label,control)=>{
    const box=node('label','team-field');box.append(node('span','',label),control);return box;
  };
  const number=(label,value,min,max)=>{
    const el=node('input');el.type='number';el.min=min;el.max=max;el.value=value;el.setAttribute('aria-label',label);
    return el;
  };
  function checkbox(text,checked=false){
    const el=node('input');el.type='checkbox';el.checked=checked;
    const label=node('label','team-check');label.append(el,document.createTextNode(text));return [label,el];
  }
  head.append(title,btn('Закрыть',()=>dialog.close()));
  dialog.append(head,node('p','brain-scope',room.workspace),error,body,actions);document.body.append(dialog);
  let boardId='',poll,busy=false,refreshing=false,revision=0,providers=[],last='',journal=false;
  function fail(e){error.textContent=e.message||String(e);}
  async function act(fn){
    if(busy)return;
    busy=true;revision++;error.textContent='';
    try{await fn();}catch(e){fail(e);}finally{busy=false;}
  }
  dialog.onclose=()=>{clearInterval(poll);dialog.remove();};dialog.showModal();
  const list=async()=> (await loadWorkflowRuns()).filter(r=>r.team && (r.workspace===room.workspace||r.team.tasks.some(t=>t.result?.room===room.id)));
  function reset(label){
    boardId='';body.replaceChildren();actions.replaceChildren();title.textContent=label;body.scrollTop=0;error.textContent='';
  }
  function taskEditor(row,i,controls=[],leader=false){
    const card=node('article','brain-card'),top=node('div','team-fields'),opts=node('div','team-options');
    const role=node('input','bb-input');role.placeholder='Название роли';role.setAttribute('aria-label','Роль '+(i+1));role.value=row.role;role.maxLength=60;role.oninput=()=>row.role=role.value;
    const who=settingsSelect(providers.map(p=>[p.id,p.name]),row.target);who.setAttribute('aria-label','Агент '+(i+1));
    const prompt=node('textarea','brain-text');prompt.setAttribute('aria-label','Задание '+(i+1));prompt.maxLength=2000;prompt.placeholder='Задание';prompt.value=row.instruction;prompt.oninput=()=>row.instruction=prompt.value;
    const files=node('textarea','brain-text team-files');files.placeholder='src/app.js\nsrc/style.css';files.value=(row.files||[]).join('\n');files.oninput=()=>row.files=teamFiles(files.value);
    const scope=node('details','team-scope');scope.open=Boolean(files.value);scope.append(node('summary','','Файлы для записи · проверка в Git Worktree'),files);
    function options(){
      const id=row.target=who.value;
      const cfg=row.settings={model:'',effort:'',permission:'read',fast:false,...(row.settings||composerAgentSettings(room,id))};
      const allowed=availablePermissions(id,room);
      if(!allowed.includes(cfg.permission))cfg.permission=allowed[0]||'read';
      if(leader)cfg.permission='read';
      const entries=modelEntries(id).map(m=>[m.id,m.name||m.id]);
      if(!entries.some(([id])=>!id))entries.unshift(['','По умолчанию']);
      if(!entries.some(([id])=>id===cfg.model))entries.push([cfg.model,cfg.model]);
      const model=settingsSelect(entries,cfg.model);model.onchange=()=>{cfg.model=model.value;cfg.effort='';options();};
      const levels=modelEntry(id,cfg.model)?.efforts||[];
      const effort=settingsSelect([['','Авто'],...[...new Set([...levels,cfg.effort].filter(Boolean))].map(l=>[l,effortLabels[l]||l])],cfg.effort);
      effort.disabled=!levels.length&&!cfg.effort;effort.onchange=()=>cfg.effort=effort.value;
      const perm=settingsSelect((leader?['read']:allowed).map(p=>[p,permissionLabel(id,p)]),cfg.permission);
      perm.disabled=leader;perm.onchange=()=>cfg.permission=perm.value;
      opts.replaceChildren(field('Модель',model),field('Рассуждение',effort),field('Доступ',perm));
    }
    who.onchange=()=>{row.settings=null;options();};options();
    top.append(node('strong','',String(i+1)),role,who,...controls);card.append(top,opts,prompt,scope);
    return card;
  }
  function validate(rows){
    if(rows.some(r=>!r.role.trim()||!r.instruction.trim()))throw Error('Заполните роль и задание каждого шага.');
    if(rows.some(r=>providerInfo.get(r.target)?.freehand && r.settings.permission!=='full'))throw Error('FreeHand требует полного доступа. Выберите его только для доверенного проекта или смените агента.');
  }
  function pilotEditor(){
    title.textContent="Автопилот · согласование плана";
    const goal=node("textarea","brain-text");
    goal.setAttribute("aria-label","Цель автопилота");
    goal.placeholder="Какой результат нужен?";
    goal.value=draft.value.slice(0,4000);
    goal.maxLength=4000;
    const steps=node("textarea","brain-text pilot-steps");
    steps.setAttribute("aria-label","Шаги автопилота");
    steps.value="Изучи проект и определи необходимые изменения.\nВыполни задачу в пределах разрешений.\nПроверь результат и перечисли изменения и ограничения.";
    const selected=providers.find(p=>p.id===composerAgent)||providers[0];
    const agent=settingsSelect(providers.map(p=>[p.id,p.name]),selected.id);
    agent.setAttribute("aria-label","Агент автопилота");
    const prefs=node("div","team-options");
    let settings;
    function configure(){
      const id=agent.value;
      settings={model:"",effort:"",fast:false,...composerAgentSettings(room,id)};
      const permissions=availablePermissions(id,room);
      if(!permissions.includes(settings.permission)) settings.permission=permissions[0]||"read";
      const permission=settingsSelect(permissions.map(k=>[k,permissionLabel(id,k)]),settings.permission);
      permission.onchange=()=>settings.permission=permission.value;
      prefs.replaceChildren(field("Исполнитель",agent),field("Модель чата",node("strong","",modelLabel(id,settings.model))),field("Доступ",permission));
    }
    agent.onchange=configure;configure();
    const [gitBox,git]=checkbox("Изолировать в Git Worktree",true);
    const turns=number("Ходы",8,1,40),tokens=number("Токены",0,0,100000000),minutes=number("Минут на шаг",30,1,1440);
    const limits=node("div","team-options");
    limits.append(field("Ходы с повторами",turns),field("Токены · 0 без лимита",tokens),field("Минут на шаг",minutes));
    body.append(field("Цель",goal),prefs,field("По одному шагу на строку · до 8",steps),limits,gitBox,
      node("p","brain-scope","Шаги выполняются по порядку. Вопрос, ошибка или достигнутый лимит остановят переход к следующему шагу. Бюджет проверяется между ходами. Изменения из Git переносятся только после просмотра."));
    const start=btn("Согласовать план",()=>act(async()=>{
      if(!goal.value.trim()) throw Error("Укажите цель автопилота.");
      if([turns,tokens,minutes].some(el=>!el.value||!el.reportValidity())) return;
      const tasks=pilotSteps(steps.value,agent.value,settings);
      validate(tasks);
      const team={autopilot:true,goal:goal.value.trim(),tasks,isolated:git.checked,max_turns:+turns.value,max_tokens:+tokens.value,minutes:+minutes.value};
      const review=[team.goal,(names[agent.value]||agent.value)+" · "+modelLabel(agent.value,settings.model)+" · "+permissionLabel(agent.value,settings.permission),
        ...tasks.map((t,i)=>(i+1)+". "+t.instruction),
        git.checked?"Изолированная копия Git.":"Прямая работа в папке проекта.",
        "До "+team.max_turns+" ходов, "+team.minutes+" мин на шаг. "+(team.max_tokens?"Бюджет "+team.max_tokens+" токенов.":"Расход токенов не ограничен."),
        settings.permission==="full"?"Полный доступ позволяет работать вне папки проекта.":""].join("\n");
      if(!await confirmChatAction("Запустить автопилот?",review,"Запустить"))return;
      if(dialog.open) board(await settingInvoke("start_team",{roomId:room.id,team}));
    }),"send");
    actions.append(start);
    goal.focus();
  }

  function editor(runs){
    reset('Команда · новый запуск');
    if(runs.length){
      const history=node('div','brain-actions');
      const select=settingsSelect(runs.map(r=>[r.id,workflowLabels[r.status]+' · '+(r.title||r.team.goal)]),runs[0].id);
      select.setAttribute('aria-label','Предыдущие запуски команды');
      history.append(select,btn('Доска',()=>board(runs.find(r=>r.id===select.value))));body.append(history);
    }
    if(room.workflow || !providers.length){body.append(node('p','brain-scope',room.workflow?'Для нового запуска откройте обычный чат проекта.':'Включите агента в настройках.'));return;}
    if(pilot)return pilotEditor();
    const goal=node("textarea","brain-text");goal.placeholder='Какой результат нужно получить?';goal.maxLength=4000;goal.setAttribute('aria-label','Общая цель');goal.value=draft.value.slice(0,4000);
    const cards=node('div','brain-list'),rows=teamDefaults(providers);
    const [iso,isolated]=checkbox('Git Worktree',true),[parallelBox,parallel]=checkbox('Параллельно'),[leaderBox,leader]=checkbox('Руководитель распределяет задания');
    const limits=node('div','team-options'),turns=number('Ходы',16,1,40),tokens=number('Токены',0,0,100000000),minutes=number('Минут на шаг',30,0,1440);
    limits.append(field('Ходы · до 40',turns),field('Токены · 0 без лимита',tokens),field('Минут на шаг · 0 без лимита',minutes));
    const switches=node('div','team-switches'),hint=node('small','brain-scope');switches.append(iso,parallelBox,leaderBox);
    function describe(){
      parallel.disabled=!isolated.checked||Number(tokens.value)>0;
      if(parallel.disabled)parallel.checked=false;
      hint.textContent=(isolated.checked?'Нужен чистый корень Git. Перенос после просмотра. ':'Изменения сразу в проекте. ')+(parallel.checked?'До 4 задач с разными списками файлов. Без списка — отдельный ход. ':'')+(Number(tokens.value)>0?'Бюджет проверяется между ходами, последний может превысить лимит. ':'')+(leader.checked?'Первый шаг только читает, затем вы проверяете план.':'');
    }
    isolated.onchange=parallel.onchange=tokens.oninput=describe;
    leader.onchange=()=>{describe();draw();};describe();
    body.append(node('h3','','Общая цель'),goal,switches,limits,hint,cards);
    const add=btn('+ Задача',()=>{rows.push({target:rows.at(-1).target,role:'',instruction:''});draw();cards.lastChild.querySelector('input').focus();});
    const start=btn('Проверить и запустить',()=>act(async()=>{
      if(!goal.value.trim()){goal.focus();throw Error('Опишите цель команды.');}
      validate(rows);
      if([turns,tokens,minutes].some(el=>!el.value||!el.reportValidity()))return;
      const team={goal:goal.value.trim(),tasks:rows,isolated:isolated.checked,parallel:parallel.checked,leader:leader.checked,max_turns:+turns.value,max_tokens:+tokens.value,minutes:+minutes.value};
      const summary=rows.map((r,i)=>(i+1)+'. '+r.role+' · '+(names[r.target]||r.target)+' · '+modelLabel(r.target,r.settings.model)+' · '+permissionLabel(r.target,r.settings.permission)).join('\n');
      if(!await confirmChatAction('Запустить команду?',summary+'\n'+(team.isolated?'Отдельные папки Git.':'Агенты меняют файлы прямо в проекте.')+' Полный доступ позволяет выйти за пределы папки. Расходуются токены.','Запустить'))return;
      if(dialog.open)board(await settingInvoke('start_team',{roomId:room.id,team}));
    }),'send');
    function draw(){
      add.disabled=rows.length>=8;cards.replaceChildren();
      rows.forEach((row,i)=>{
        const up=btn('↑',()=>{[rows[i],rows[i-1]]=[rows[i-1],rows[i]];draw();});up.disabled=i===0;up.setAttribute('aria-label','Поднять шаг');
        const remove=btn('×',()=>{rows.splice(i,1);draw();});remove.disabled=rows.length===1;remove.setAttribute('aria-label','Удалить шаг');
        cards.append(taskEditor(row,i,[up,remove],leader.checked&&i===0));
      });
    }
    draw();actions.append(add,node('span','brain-scope','До 8 задач'),start);goal.focus();
  }
  function change(run,action,index,payload={}){
    return settingInvoke('team_action',{runId:run.id,action,index,payload});
  }
  function editTask(run,i){
    const adding=i===undefined;
    const row=adding?{role:'',instruction:'',target:providers[0].id}:structuredClone(run.team.tasks[i]);
    delete row.result;
    reset(adding?'Новая задача':'Изменить задачу');
    body.append(taskEditor(row,i??run.total_steps,[],run.team.leader&&i===0));
    actions.append(btn('Назад',()=>board(run)),btn('Сохранить',()=>act(async()=>{
      validate([row]);
      if(row.settings.permission==='full'&&!await confirmChatAction('Полный доступ?','Агент сможет выполнять команды за пределами проекта.','Разрешить'))return;
      board(await change(run,adding?'add':'edit',i,{task:row,revision:run.team.revision}));
    }),'send'));
  }
  function limits(run){
    reset('Лимиты команды');
    const t=run.team,turns=number('Ходы',t.max_turns||16,1,40),tokens=number('Токены',t.max_tokens||0,0,100000000);
    body.append(node('p','',teamSummary(run)),field('Максимум ходов',turns),field('Бюджет токенов · 0 без лимита',tokens),node('p','brain-scope','Проверка между ходами. Уже начатый ход может превысить бюджет. При лимите токенов новые задания выполняются по одному.'));
    actions.append(btn('Назад',()=>board(run)),btn('Сохранить',()=>act(async()=>{
      if(turns.value&&tokens.value&&turns.reportValidity()&&tokens.reportValidity())board(await change(run,'limits',null,{turns:+turns.value,tokens:+tokens.value}));
    }),'send'));
  }
  async function review(run,index){
    const result=await settingInvoke('team_review',{runId:run.id,index});
    reset(index==null?'Изменения команды':run.team.tasks[index].role+' · изменения');
    const pre=node('pre','team-patch');
    for(const line of result.patch.split('\n'))pre.append(node('span',line.startsWith('+')?'plus':line.startsWith('-')?'minus':'',line+'\n'));
    body.append(node('p','',result.files.join(' · ')||'Нет изменений'),pre);
    actions.append(btn('Назад',()=>board(run)));
    if(index==null&&run.status==='completed'&&!run.team.applied&&result.files.length){
      actions.append(btn('Применить к проекту',()=>act(async()=>{
        if(await confirmChatAction('Перенести изменения?',run.workspace+' · файлов: '+result.files.length+'. Изменения останутся без коммита.','Применить'))board(await change(run,'apply',null,{head:result.head}));
      }),'send'));
    }
  }
  async function openChat(id){
    const snapshot=await request(roomPath(id));applyEvent({type:'room_updated',room:snapshot});dialog.close();selectRoom(id);
  }
  function showActivity(){
    for(const info of body.querySelectorAll('[data-team-activity]')){
      const child=rooms.get(info.dataset.teamActivity);
      if(!child)continue;
      const status=agentStatusText(child,info.dataset.agent);
      info.textContent=status.text;
      info.classList.toggle('inline-error',status.warn);
    }
  }
  function board(run){
    trackWorkflow(run);
    const t=run.team,active=isActiveWorkflow(run),editable=run.status!=='completed'&&providers.length;
    const scroll=boardId===run.id?body.scrollTop:0;
    boardId=run.id;last=JSON.stringify(run);workflowRunsByRoom.set(run.room_id,run);
    title.textContent=(t.autopilot?"Автопилот · ":"Команда · ")+(t.pause&&active?'Пауза после текущих шагов':workflowLabels[run.status]);
    const meter=node('progress');meter.value=run.completed_steps;meter.max=run.total_steps;meter.setAttribute('aria-label','Готово');
    body.replaceChildren(node('h3','team-goal',t.goal),node('p','brain-scope',teamSummary(run)),meter);
    if(run.error)body.append(node('p','inline-error',run.error));
    if(t.log?.length)body.append(node('small','team-latest',t.log.at(-1)));
    if(journal){
      const log=node('section','team-log');
      for(const line of t.log||[])log.append(node('p','',line));
      body.append(log);
    }
    const grid=node('div','team-grid');body.append(grid);
    for(const [stage,label] of [['waiting','Ожидает'],['running','В работе'],['done','Готово']]){
      const col=node('section','team-col');col.append(node('h3','',label));grid.append(col);
      t.tasks.forEach((row,i)=>{
        const state=teamStage(run,i);if((state==='blocked'?'waiting':state)!==stage)return;
        const card=node('article','brain-card team-'+state),tools=node('div','team-tools'),res=row.result;
        card.append(node('strong','',(i+1)+'. '+row.role),node('small','',(names[row.target]||row.target)+' · '+modelLabel(row.target,row.settings?.model)),node('p','',row.instruction));
        if(state==='running'&&res?.room){
          const activity=node('small','team-activity','Подготовка…');
          activity.dataset.teamActivity=res.room;activity.dataset.agent=row.target;card.append(activity);
        }
        if(state==='blocked')card.append(node('b','inline-error',run.steps[i].error||'Остановлено'));
        if(res?.answer){
          const details=node('details');details.append(node('summary','','Ответ'),node('p','',res.answer));card.append(details);
        }
        if(res?.room)tools.append(btn('Чат',()=>act(()=>openChat(res.room))));
        if(res?.end)tools.append(btn('Файлы · '+res.changed.length,()=>act(()=>review(run,i))));
        if(state==='running')tools.append(btn(res?.stopped?'Остановка…':'Остановить агента',()=>act(async()=>board(await change(run,'stop',i)))));
        if(stage==='waiting'&&editable&&!t.autopilot){
          tools.append(btn('Изменить',()=>editTask(run,i)));
          const move=from=>act(async()=>board(await change(run,'move',from,{to:i,revision:t.revision})));
          if(!t.leader||i>0){
            card.draggable=true;card.ondragstart=e=>e.dataTransfer.setData('application/x-mecode-task',String(i));
            card.ondragover=e=>e.preventDefault();
            card.ondrop=e=>{e.preventDefault();const raw=e.dataTransfer.getData('application/x-mecode-task');if(raw!==''&&Number(raw)!==i)move(Number(raw));};
            if(i>(t.leader?1:0)&&['waiting','blocked'].includes(teamStage(run,i-1)))tools.append(btn('↑',()=>move(i-1)));
          }
        }
        card.append(tools);col.append(card);
      });
      if(col.children.length===1)col.append(node('p','brain-scope','Нет задач'));
    }
    showActivity();body.scrollTop=scroll;
    actions.replaceChildren(btn('Открыть чат',()=>act(()=>openChat(run.room_id))),btn(journal?'Скрыть журнал':'Журнал',()=>{journal=!journal;board(run);}));
    if(editable&&!t.autopilot&&run.total_steps<8)actions.append(btn('+ Задача',()=>editTask(run)));
    if(editable)actions.append(btn('Лимиты',()=>limits(run)));
    if(!room.workflow)actions.append(btn('Другой запуск',()=>act(init)));
    if(t.isolated&&t.head!==t.base)actions.append(btn(t.applied?'Перенесено · просмотр':'Просмотреть изменения',()=>act(()=>review(run,null))));
    if(t.awaiting&&!active){
      const question=t.tasks[run.completed_steps]?.result?.answer||"Нужно уточнение";
      const reply=node("textarea","brain-text");reply.maxLength=2000;
      reply.setAttribute("aria-label","Ответ автопилоту");
      reply.placeholder="Ответьте, чтобы продолжить шаг";
      body.prepend(node("strong","","Требуется ваше решение"),node("p","",question.replace(/^MECODE_INPUT:\s*/,"")),reply);
      actions.append(btn("Сохранить ответ",()=>act(async()=>{
        if(!reply.value.trim())throw Error("Введите ответ.");
        board(await change(run,"answer",null,{answer:reply.value.trim(),revision:t.revision}));
      }),"send"));
      return;
    }
    if(active){
      if(!t.pause)actions.append(btn('Пауза',()=>act(async()=>board(await change(run,'pause')))));
      actions.append(btn('Остановить',()=>act(async()=>board(await settingInvoke('cancel_workflow',{runId:run.id})))));
    }else if(run.completed_steps<run.total_steps)actions.append(btn('Продолжить',()=>act(async()=>{
      if(await confirmChatAction(t.autopilot?"Продолжить автопилот?":"Продолжить команду?",'Незавершённые шаги запустятся заново. Проверьте задания, расходы и уже внесённые изменения.','Продолжить'))board(await settingInvoke('resume_workflow',{runId:run.id}));
    }),'send'));
  }
  async function init(){
    const runs=(await list()).filter(r=>room.workflow||Boolean(r.team.autopilot)===pilot);if(!dialog.open)return;
    providers=[...providerInfo.values()].filter(p=>p.enabled);
    const own=runs.find(r=>r.room_id===room.id||r.team.tasks.some(t=>t.result?.room===room.id));
    if(own)board(own);else editor(runs);
  }
  void act(init);
  poll=setInterval(async()=>{
    const id=boardId,epoch=revision;
    if(!id||busy||refreshing||!dialog.open||workflowRunsByRoom.get(id)?.status==='completed')return;
    showActivity();refreshing=true;
    try{
      const runs=await settingInvoke('list_workflow_runs');
      if(!dialog.open||boardId!==id||epoch!==revision)return;
      const current=runs.find(r=>r.id===id);
      if(!current)throw Error('Запуск не найден');
      if(JSON.stringify(current)!==last){board(current);if(activeId===id)renderControls();}
    }catch(e){if(epoch===revision)fail(e);}finally{refreshing=false;}
  },1250);
}
