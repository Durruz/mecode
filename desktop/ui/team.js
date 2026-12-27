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
    {role:tr('Руководитель'),target:choose('claude'),instruction:tr('Изучи проект, составь план и укажи критерии готовности. Не меняй файлы.')},
    {role:tr('Разработчик'),target:choose('codex'),instruction:tr('Реализуй цель по плану предыдущего шага. Проверь изменения.')},
    {role:tr('Ревьюер'),target:choose('claude'),instruction:tr('Проверь результат и критерии готовности. Не меняй файлы. Перечисли замечания.')}
  ];
}
function teamFiles(raw){return [...new Set(raw.split(/\r?\n/).map(s=>s.trim()).filter(Boolean))];}
function teamPreset(providers,preferred){
  const candidates=providers.filter(p=>!p.freehand);
  const lead=candidates.find(p=>p.id===preferred)||candidates.find(p=>p.id==='claude')||candidates[0];
  if(!lead||providers.length<2)throw Error(tr('Нужны два разных агента, один с доступом на чтение.'));
  const others=providers.filter(p=>p.id!==lead.id);
  const first=others.find(p=>p.id==='codex')||others[0];
  const second=others.find(p=>p!==first)||first;
  return [
    {target:lead.id,role:tr('Руководитель'),instruction:tr('Изучи проект, разбей цель на две независимые части и укажи точные пути файлов для каждого исполнителя.')},
    {target:first.id,role:tr('Разработчик'),instruction:tr('Выполни основную часть задачи и проверь результат.')},
    {target:second.id,role:tr('Второй исполнитель'),instruction:tr('Выполни независимую часть задачи или добавь тесты в отдельных файлах.')},
    {target:lead.id,role:tr('Ревьюер'),instruction:tr('Сверь общий результат с целью, найди ошибки и проверь совместимость обеих правок.')}
  ];
}
function teamConflicts(rows){
  const conflicts=[];
  rows.forEach((row,i)=>{
    for(let j=0;j<i;j++){
      const path=(row.files||[]).find(file=>(rows[j].files||[]).some(other=>{
        const a=file.toLowerCase(),b=other.toLowerCase();
        return a===b||a.startsWith(b+'/')||b.startsWith(a+'/');
      }));
      if(path)conflicts.push(tr`Шаги ${j+1} и ${i+1} пересекаются по пути «${path}». Они пойдут по очереди.`);
    }
  });
  return conflicts;
}
function teamWarnings(t,remaining=t.tasks.length){
  const notes=teamConflicts(t.tasks);
  const left=(t.max_turns||16)-(t.turns||0);
  if(left<remaining)notes.push(tr`До завершения нужно ещё ${remaining} ходов. Осталось по лимиту ${Math.max(0,left)}. Команда приостановится.`);
  if(t.review) {
    const workers=t.tasks.slice(t.leader?1:0,-1);
    if(!workers.length)notes.push(tr('Добавьте исполнителя перед ревью.'));
    if(workers.some(w=>w.target===t.tasks.at(-1).target))notes.push(tr('Ревьюер не может проверять свою работу. Выберите другого агента.'));
  }
  return notes;
}
function teamNotice(parent,t,remaining){
  parent.replaceChildren(...teamWarnings(t,remaining).map(line=>node('p','team-warning',line)));
}
function teamFileList(parent,label,files,assigned=[]){
  if(!files?.length)return;
  const list=node('div','team-paths');
  list.append(node('strong','',label+' · '+(files.length>64?'64+':files.length)));
  const allowed=new Set(assigned.map(path=>path.toLowerCase()));
  for(const path of files.slice(0,64)){
    const outside=allowed.size&&!allowed.has(path.toLowerCase());
    list.append(node('code',outside?'team-warning':'',(outside?tr('Вне списка · '):'')+path));
  }
  parent.append(list);
}
function teamSummary(run){
  const n=run.completed_steps,total=run.total_steps,t=run.team;
  return [n+' / '+total+'  ·  '+Math.round(n*100/total)+'%',(t.turns||0)+' / '+(t.max_turns||16)+tr(' ходов'),
    (t.estimated?'≈ ':'')+(t.tokens||0).toLocaleString(uiLocale)+(t.max_tokens?' / '+t.max_tokens:'')+tr(' токенов')].join('     ·     ');
}
function pilotSteps(raw,target,settings) {
  const lines=raw.split(/\r?\n/).map(x=>x.trim()).filter(Boolean);
  if(!lines.length || lines.length>8 || lines.some(s=>s.length>2000)) throw Error(tr("Укажите от 1 до 8 шагов до 2000 символов каждый."));
  return lines.map((instruction,i)=>({target,role:tr("Этап ")+(i+1),instruction,settings:{...settings}}));
}
function openTeam(room,pilot=false) {
  if(!room?.workspace)return showError('inline-error',tr('Сначала откройте чат в папке проекта.'));
  closeComposerPopover();
  const dialog=node('dialog','brain team-dialog');dialog.id='team-dialog';
  const head=node('div','brain-head'),body=node('div','brain-body'),error=node('p','inline-error'),actions=node('div','brain-actions');
  const title=node('h2','',tr('Команда'));title.id='team-title';dialog.setAttribute('aria-labelledby',title.id);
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
  head.append(title,closeButton(()=>dialog.close()));
  dialog.append(head,node('p','brain-scope',room.workspace),error,body,actions);document.body.append(dialog);
  let boardId='',poll,busy=false,refreshing=false,revision=0,providers=[],last='',finished=false,journal=false;
  function fail(e){error.textContent=errorText(e);}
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
  function taskEditor(row,i,controls=[],lockedRole=''){
    const card=node('article','brain-card'),top=node('div','team-fields'),opts=node('div','team-options');
    const role=node('input','bb-input');role.placeholder=tr('Название роли');role.setAttribute('aria-label',tr('Роль ')+(i+1));role.value=row.role;role.maxLength=60;role.oninput=()=>row.role=role.value;
    const who=settingsSelect(providers.map(p=>[p.id,p.name]),row.target);who.setAttribute('aria-label',lockedRole||tr('Агент ')+(i+1));
    const prompt=node('textarea','brain-text');prompt.setAttribute('aria-label',tr('Задание ')+(i+1));prompt.maxLength=2000;prompt.placeholder=tr('Задание');prompt.value=row.instruction;prompt.oninput=()=>row.instruction=prompt.value;
    const files=node('textarea','brain-text team-files');files.placeholder='src/app.js\nsrc/style.css';files.value=(row.files||[]).join('\n');files.oninput=()=>row.files=teamFiles(files.value);
    files.setAttribute('aria-label',tr('Файлы шага ')+(i+1));
    const scope=node('details','team-scope');scope.open=Boolean(files.value);scope.append(node('summary','',tr('Файлы для записи · по одному пути на строку')),files);
    function options(){
      const id=row.target=who.value;
      const cfg=row.settings={model:'',effort:'',permission:'read',fast:false,...(row.settings||composerAgentSettings(room,id))};
      const allowed=availablePermissions(id,room);
      if(!allowed.includes(cfg.permission))cfg.permission=allowed[0]||'read';
      if(lockedRole)cfg.permission='read';
      const entries=modelEntries(id).map(m=>[m.id,m.name||m.id]);
      if(!entries.some(([id])=>!id))entries.unshift(['',tr('По умолчанию')]);
      if(!entries.some(([id])=>id===cfg.model))entries.push([cfg.model,cfg.model]);
      const model=settingsSelect(entries,cfg.model);model.onchange=()=>{cfg.model=model.value;cfg.effort='';options();};
      const levels=modelEntry(id,cfg.model)?.efforts||[];
      const effort=settingsSelect([['',tr('Авто')],...[...new Set([...levels,cfg.effort].filter(Boolean))].map(l=>[l,effortLabels[l]||l])],cfg.effort);
      effort.disabled=!levels.length&&!cfg.effort;effort.onchange=()=>cfg.effort=effort.value;
      const perm=settingsSelect((lockedRole?['read']:allowed).map(p=>[p,permissionLabel(id,p)]),cfg.permission);
      perm.disabled=Boolean(lockedRole);perm.onchange=()=>cfg.permission=perm.value;
      opts.replaceChildren(field(tr('Модель'),model),field(tr('Рассуждение'),effort),field(tr('Доступ'),perm));
    }
    who.onchange=()=>{row.settings=null;options();};options();
    if(lockedRole)card.append(node('small','team-role',lockedRole+tr(' · только чтение')));
    top.append(node('strong','',String(i+1)),role,who,...controls);card.append(top,opts,prompt);
    if(!lockedRole)card.append(scope);
    return card;
  }
  function validate(rows){
    if(rows.some(r=>!r.role.trim()||!r.instruction.trim()))throw Error(tr('Заполните роль и задание каждого шага.'));
    if(rows.some(r=>providerInfo.get(r.target)?.freehand && r.settings.permission!=='full'))throw Error(tr('FreeHand требует полного доступа. Выберите его только для доверенного проекта или смените агента.'));
  }
  function pilotEditor(){
    title.textContent=tr("Автопилот · согласование плана");
    const goal=node("textarea","brain-text");
    goal.setAttribute("aria-label",tr("Цель автопилота"));
    goal.placeholder=tr("Какой результат нужен?");
    goal.value=draft.value.slice(0,4000);
    goal.maxLength=4000;
    const steps=node("textarea","brain-text pilot-steps");
    steps.setAttribute("aria-label",tr("Шаги автопилота"));
    steps.value=tr("Изучи проект и определи необходимые изменения.\nВыполни задачу в пределах разрешений.\nПроверь результат и перечисли изменения и ограничения.");
    const selected=providers.find(p=>p.id===composerAgent)||providers[0];
    const agent=settingsSelect(providers.map(p=>[p.id,p.name]),selected.id);
    agent.setAttribute("aria-label",tr("Агент автопилота"));
    const prefs=node("div","team-options");
    let settings;
    function configure(){
      const id=agent.value;
      settings={model:"",effort:"",fast:false,...composerAgentSettings(room,id)};
      const permissions=availablePermissions(id,room);
      if(!permissions.includes(settings.permission)) settings.permission=permissions[0]||"read";
      const permission=settingsSelect(permissions.map(k=>[k,permissionLabel(id,k)]),settings.permission);
      permission.onchange=()=>settings.permission=permission.value;
      prefs.replaceChildren(field(tr("Исполнитель"),agent),field(tr("Модель чата"),node("strong","",modelLabel(id,settings.model))),field(tr("Доступ"),permission));
    }
    agent.onchange=configure;configure();
    const [gitBox,git]=checkbox(tr("Изолировать в Git Worktree"),true);
    const turns=number(tr("Ходы"),8,1,40),tokens=number(tr("Токены"),0,0,100000000),minutes=number(tr("Минут на шаг"),30,1,1440);
    const limits=node("div","team-options");
    limits.append(field(tr("Ходы с повторами"),turns),field(tr("Токены · 0 без лимита"),tokens),field(tr("Минут на шаг"),minutes));
    body.append(field(tr("Цель"),goal),prefs,field(tr("По одному шагу на строку · до 8"),steps),limits,gitBox,
      node("p","brain-scope",tr("Шаги выполняются по порядку. Вопрос, ошибка или достигнутый лимит остановят переход к следующему шагу. Бюджет проверяется между ходами. Изменения из Git переносятся только после просмотра.")));
    const start=btn(tr("Согласовать план"),()=>act(async()=>{
      if(!goal.value.trim()) throw Error(tr("Укажите цель автопилота."));
      if([turns,tokens,minutes].some(el=>!el.value||!el.reportValidity())) return;
      const tasks=pilotSteps(steps.value,agent.value,settings);
      validate(tasks);
      const team={autopilot:true,goal:goal.value.trim(),tasks,isolated:git.checked,max_turns:+turns.value,max_tokens:+tokens.value,minutes:+minutes.value};
      const review=[team.goal,(names[agent.value]||agent.value)+" · "+modelLabel(agent.value,settings.model)+" · "+permissionLabel(agent.value,settings.permission),
        ...tasks.map((t,i)=>(i+1)+". "+t.instruction),
        git.checked?tr("Изолированная копия Git."):tr("Прямая работа в папке проекта."),
        tr`До ${team.max_turns} ходов, ${team.minutes} мин на шаг.`+" "+(team.max_tokens?tr`Бюджет ${team.max_tokens} токенов.`:tr("Расход токенов не ограничен.")),
        settings.permission==="full"?tr("Полный доступ позволяет работать вне папки проекта."):""].join("\n");
      if(!await confirmChatAction(tr("Запустить автопилот?"),review,tr("Запустить")))return;
      if(dialog.open) board(await settingInvoke("start_team",{roomId:room.id,team}));
    }),"send");
    actions.append(start);
    goal.focus();
  }

  function editor(runs){
    reset(tr('Команда · новый запуск'));
    if(runs.length){
      const history=node('div','brain-actions');
      const select=settingsSelect(runs.map(r=>[r.id,workflowLabels[r.status]+' · '+(r.title||r.team.goal)]),runs[0].id);
      select.setAttribute('aria-label',tr('Предыдущие запуски команды'));
      history.append(select,btn(tr('Доска'),()=>board(runs.find(r=>r.id===select.value))));body.append(history);
    }
    if(room.workflow || !providers.length){body.append(node('p','brain-scope',room.workflow?tr('Для нового запуска откройте обычный чат проекта.'):tr('Включите агента в настройках.')));return;}
    if(pilot)return pilotEditor();
    const goal=node("textarea","brain-text");goal.placeholder=tr('Какой результат нужно получить?');goal.maxLength=4000;goal.setAttribute('aria-label',tr('Общая цель'));goal.value=draft.value.slice(0,4000);
    const cards=node('div','brain-list'),rows=teamDefaults(providers);
    const [iso,isolated]=checkbox('Git Worktree',true),[parallelBox,parallel]=checkbox(tr('Параллельно')),[leaderBox,leader]=checkbox(tr('Руководитель распределяет задания'));
    const limits=node('div','team-options'),turns=number(tr('Ходы'),16,1,40),tokens=number(tr('Токены'),0,0,100000000),minutes=number(tr('Минут на шаг'),30,0,1440);
    limits.append(field(tr('Ходы · до 40'),turns),field(tr('Токены · 0 без лимита'),tokens),field(tr('Минут на шаг · 0 без лимита'),minutes));
    const [reviewBox,reviewer]=checkbox(tr('Финальное ревью'));
    const switches=node('div','team-switches'),hint=node('small','brain-scope'),notes=node('div','team-notices');
    notes.setAttribute('aria-live','polite');
    switches.append(iso,parallelBox,leaderBox,reviewBox);
    const locked=i=>leader.checked&&i===0?tr('Руководитель'):reviewer.checked&&i===rows.length-1?tr('Ревьюер'):'';
    const plan=()=>({goal:goal.value.trim(),tasks:rows.map((row,i)=>locked(i)?{...row,files:[]}:row),
      isolated:isolated.checked,parallel:parallel.checked,leader:leader.checked,review:reviewer.checked,
      max_turns:+turns.value,max_tokens:+tokens.value,minutes:+minutes.value});
    const warn=()=>teamNotice(notes,plan());
    function describe(){
      reviewer.disabled=!isolated.checked;
      if(reviewer.disabled)reviewer.checked=false;
      parallel.disabled=!isolated.checked||Number(tokens.value)>0;
      if(parallel.disabled)parallel.checked=false;
      hint.textContent=(isolated.checked?tr('Нужен чистый корень Git. Перенос после просмотра. '):tr('Изменения сразу в проекте. '))+(parallel.checked?tr('До 4 задач с разными списками файлов. Без списка — отдельный ход. '):'')+(Number(tokens.value)>0?tr('Бюджет проверяется между ходами, последний может превысить лимит. '):'')+(leader.checked?tr('Первый шаг только читает, затем вы проверяете план.'):'');
      if(reviewer.checked)hint.textContent+=tr(' Последний агент получает общий diff. Перенос доступен только после одобрения.');
      warn();
    }
    parallel.onchange=tokens.oninput=describe;
    turns.oninput=warn;
    let modified=false;
    cards.oninput=cards.onchange=()=>{modified=true;warn();};
    isolated.onchange=leader.onchange=reviewer.onchange=()=>{describe();draw();};
    const preset=btn(tr('Собрать команду'),()=>act(async()=>{
      const next=teamPreset(providers,composerAgent);
      if(modified&&!await confirmChatAction(tr('Заменить задания?'),tr('Цель и лимиты сохранятся. Текущие роли, задания и списки файлов будут заменены.'),tr('Заменить')))return;
      rows.splice(0,rows.length,...next);
      isolated.checked=leader.checked=reviewer.checked=parallel.checked=true;
      describe();draw();modified=false;
    }));
    const intro=node('div','team-launch');
    intro.append(node('small','',tr('Руководитель, два исполнителя и итоговое ревью. Состав можно изменить.')),preset);
    body.append(node('h3','',tr('Общая цель')),goal,intro,switches,limits,hint,notes,cards);
    const add=btn(tr('+ Задача'),()=>{
      const at=rows.length-Number(reviewer.checked);
      rows.splice(at,0,{target:rows[Math.max(0,at-1)].target,role:'',instruction:''});
      modified=true;draw();cards.children[at].querySelector('input').focus();
    });
    const start=btn(tr('Проверить и запустить'),()=>act(async()=>{
      if(!goal.value.trim()){goal.focus();throw Error(tr('Опишите цель команды.'));}
      validate(rows);
      if([turns,tokens,minutes].some(el=>!el.value||!el.reportValidity()))return;
      const team=plan();
      if(rows.length<=Number(team.leader)+Number(team.review))throw Error(tr('Добавьте исполнителя.'));
      if(team.review&&rows.slice(team.leader?1:0,-1).some(r=>r.target===rows.at(-1).target))throw Error(tr('Выберите независимого ревьюера.'));
      const summary=[...rows.map((r,i)=>(i+1)+'. '+r.role+' · '+(names[r.target]||r.target)+' · '+modelLabel(r.target,r.settings.model)+' · '+permissionLabel(r.target,r.settings.permission)),
        ...teamWarnings(team),tr`Лимит ходов: ${team.max_turns}. Токены: ${team.max_tokens||tr('без лимита')}. Время на шаг: ${team.minutes?tr`${team.minutes} мин`:tr('без лимита')}.`,
        team.review?tr`Итоговый diff получит ${names[rows.at(-1).target]||rows.at(-1).target}.`:''].filter(Boolean).join('\n');
      if(!await confirmChatAction(tr('Запустить команду?'),summary+'\n'+(team.isolated?tr('Отдельные папки Git.'):tr('Агенты меняют файлы прямо в проекте.'))+tr(' Полный доступ позволяет выйти за пределы папки. Расходуются токены.'),tr('Запустить')))return;
      if(dialog.open)board(await settingInvoke('start_team',{roomId:room.id,team}));
    }),'send');
    function draw(){
      add.disabled=rows.length>=8;cards.replaceChildren();
      rows.forEach((row,i)=>{
        const up=btn('',()=>{[rows[i],rows[i-1]]=[rows[i-1],rows[i]];modified=true;draw();});up.disabled=i===0||Boolean(locked(i)||locked(i-1));up.setAttribute('aria-label',tr('Поднять шаг'));up.title=tr('Поднять шаг');up.append(inspectorGlyph('up'));
        const remove=btn('',()=>{rows.splice(i,1);modified=true;draw();});remove.disabled=Boolean(locked(i))||rows.length<=1+Number(leader.checked)+Number(reviewer.checked);remove.setAttribute('aria-label',tr('Удалить шаг'));remove.title=tr('Удалить шаг');remove.append(inspectorGlyph('close'));
        cards.append(taskEditor(row,i,[up,remove],locked(i)));
      });
      warn();
    }
    describe();draw();actions.append(add,node('span','brain-scope',tr('До 8 задач')),start);goal.focus();
  }
  function change(run,action,index,payload={}){
    return settingInvoke('team_action',{runId:run.id,action,index,payload});
  }
  function editTask(run,i){
    const adding=i===undefined;
    const at=i??(run.total_steps-Number(Boolean(run.team.review)));
    const row=adding?{role:'',instruction:'',target:run.team.tasks[Math.max(0,at-1)].target}:structuredClone(run.team.tasks[i]);
    delete row.result;
    reset(adding?tr('Новая задача'):tr('Изменить задачу'));
    const fixed=run.team.leader&&i===0?tr('Руководитель'):run.team.review&&i===run.total_steps-1?tr('Ревьюер'):'';
    const editor=taskEditor(row,at,[],fixed),notes=node('div','team-notices');
    const update=()=>{
      const tasks=run.team.tasks.slice();tasks.splice(at,adding?0:1,row);
      teamNotice(notes,{...run.team,tasks},tasks.length-run.completed_steps);
    };
    editor.oninput=editor.onchange=update;update();
    body.append(editor,notes);
    actions.append(btn(tr('Назад'),()=>board(run)),btn(tr('Сохранить'),()=>act(async()=>{
      validate([row]);
      if(row.settings.permission==='full'&&!await confirmChatAction(tr('Полный доступ?'),tr('Агент сможет выполнять команды за пределами проекта.'),tr('Разрешить')))return;
      board(await change(run,adding?'add':'edit',i,{task:row,revision:run.team.revision}));
    }),'send'));
  }
  function limits(run){
    reset(tr('Лимиты команды'));
    const t=run.team,turns=number(tr('Ходы'),t.max_turns||16,1,40),tokens=number(tr('Токены'),t.max_tokens||0,0,100000000);
    body.append(node('p','',teamSummary(run)),field(tr('Максимум ходов'),turns),field(tr('Бюджет токенов · 0 без лимита'),tokens),node('p','brain-scope',tr('Проверка между ходами. Уже начатый ход может превысить бюджет. При лимите токенов новые задания выполняются по одному.')));
    actions.append(btn(tr('Назад'),()=>board(run)),btn(tr('Сохранить'),()=>act(async()=>{
      if(turns.value&&tokens.value&&turns.reportValidity()&&tokens.reportValidity())board(await change(run,'limits',null,{turns:+turns.value,tokens:+tokens.value}));
    }),'send'));
  }
  async function review(run,index){
    const result=await settingInvoke('team_review',{runId:run.id,index});
    reset(index==null?tr('Изменения команды'):run.team.tasks[index].role+tr(' · изменения'));
    const pre=node('pre','team-patch');
    for(const line of result.patch.split('\n'))pre.append(node('span',line.startsWith('+')?'plus':line.startsWith('-')?'minus':'',line+'\n'));
    body.append(node('p','',result.files.join(' · ')||tr('Нет изменений')),pre);
    actions.append(btn(tr('Назад'),()=>board(run)));
    if(index==null&&run.status==='completed'&&!run.team.applied&&result.files.length){
      actions.append(btn(tr('Применить к проекту'),()=>act(async()=>{
        if(await confirmChatAction(tr('Перенести изменения?'),tr`${run.workspace} · файлов: ${result.files.length}. Изменения останутся без коммита.`,tr('Применить')))board(await change(run,'apply',null,{head:result.head}));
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
  let readingFiles=false;
  async function liveFiles(run){
    if(readingFiles||!run.team.isolated||!run.steps.some(s=>s.status==='running'))return;
    readingFiles=true;
    try{
      const byRoom=await settingInvoke('team_live_files',{runId:run.id});
      if(boardId!==run.id||!dialog.open)return;
      for(const slot of body.querySelectorAll('[data-team-files]')){
        const row=run.team.tasks.find(t=>t.result?.room===slot.dataset.teamFiles);
        if(!row)continue;
        const files=byRoom[slot.dataset.teamFiles];
        slot.replaceChildren();
        if(files?.length)teamFileList(slot,tr('Изменено сейчас'),files,row.files);
        else slot.textContent=files?tr('Изменений в Git пока нет'):tr('Статус Git недоступен');
      }
    }catch{
      if(boardId===run.id)for(const slot of body.querySelectorAll('[data-team-files]'))slot.textContent=tr('Статус Git недоступен');
    }finally{readingFiles=false;}
  }
  function board(run){
    trackWorkflow(run);
    const t=run.team,active=isActiveWorkflow(run),editable=run.status!=='completed'&&providers.length;
    const scroll=boardId===run.id?body.scrollTop:0;
    boardId=run.id;last=JSON.stringify(run);finished=run.status==='completed';workflowRunsByRoom.set(run.room_id,run);
    title.textContent=(t.autopilot?tr("Автопилот · "):tr("Команда · "))+(t.pause&&active?tr('Пауза после текущих шагов'):workflowLabels[run.status]);
    const meter=node('progress');meter.value=run.completed_steps;meter.max=run.total_steps;meter.setAttribute('aria-label',tr('Готово'));
    body.replaceChildren(node('h3','team-goal',t.goal),node('p','brain-scope',teamSummary(run)),meter);
    if(!t.autopilot&&run.status!=='completed'){
      const notes=node('div','team-notices');
      teamNotice(notes,t,run.total_steps-run.completed_steps-run.steps.filter(s=>s.status==='running').length);
      body.append(notes);
    }
    if(run.error)body.append(node('p','inline-error',trCore(run.error)));
    if(t.log?.length)body.append(node('small','team-latest',trCore(t.log.at(-1))));
    if(journal){
      const log=node('section','team-log');
      for(const line of t.log||[])log.append(node('p','',trCore(line)));
      body.append(log);
    }
    const grid=node('div','team-grid');body.append(grid);
    for(const [stage,label] of [['waiting',tr('Ожидает')],['running',tr('В работе')],['done',tr('Готово')]]){
      const col=node('section','team-col');col.append(node('h3','',label));grid.append(col);
      t.tasks.forEach((row,i)=>{
        const state=teamStage(run,i);if((state==='blocked'?'waiting':state)!==stage)return;
        const card=node('article','brain-card team-'+state),tools=node('div','team-tools'),res=row.result;
        const reviewing=t.review&&i===t.tasks.length-1;
        if(reviewing||t.leader&&i===0)card.append(node('small','team-role',reviewing?(state==='done'?tr('Ревью пройдено'):tr('Финальное ревью')):tr('Планирование')));
        card.append(node('strong','',(i+1)+'. '+row.role),node('small','',(names[row.target]||row.target)+' · '+modelLabel(row.target,row.settings?.model)),node('p','',row.instruction));
        if(!t.autopilot)teamFileList(card,tr('Назначено'),row.files);
        if(res?.changed?.length)teamFileList(card,tr('Изменено'),res.changed,row.files);
        if(reviewing&&state==='waiting')card.append(node('small','brain-scope',tr('После завершения всех исполнителей')));
        if(state==='running'&&res?.room){
          const activity=node('small','team-activity',tr('Подготовка…'));
          activity.dataset.teamActivity=res.room;activity.dataset.agent=row.target;card.append(activity);
          if(t.isolated){
            const slot=node('div','team-live',tr('Читаю статус Git…'));
            slot.dataset.teamFiles=res.room;card.append(slot);
          }
        }
        if(state==='blocked')card.append(node('b','inline-error',trCore(run.steps[i].error)||tr('Остановлено')));
        if(res?.answer){
          const details=node('details');details.append(node('summary','',tr('Ответ')),node('p','',res.answer));card.append(details);
        }
        if(res?.room)tools.append(btn(tr('Чат'),()=>act(()=>openChat(res.room))));
        if(res?.end)tools.append(btn(tr('Файлы · ')+res.changed.length,()=>act(()=>review(run,i))));
        if(state==='running')tools.append(btn(res?.stopped?tr('Остановка…'):tr('Остановить агента'),()=>act(async()=>board(await change(run,'stop',i)))));
        if(stage==='waiting'&&editable&&!t.autopilot){
          tools.append(btn(tr('Изменить'),()=>editTask(run,i)));
          const move=from=>act(async()=>board(await change(run,'move',from,{to:i,revision:t.revision})));
          if(!reviewing&&(!t.leader||i>0)){
            card.draggable=true;card.ondragstart=e=>e.dataTransfer.setData('application/x-mecode-task',String(i));
            card.ondragover=e=>e.preventDefault();
            card.ondrop=e=>{e.preventDefault();const raw=e.dataTransfer.getData('application/x-mecode-task');if(raw!==''&&Number(raw)!==i)move(Number(raw));};
            if(i>(t.leader?1:0)&&['waiting','blocked'].includes(teamStage(run,i-1)))tools.append(btn('↑',()=>move(i-1)));
          }
        }
        card.append(tools);col.append(card);
      });
      if(col.children.length===1)col.append(node('p','brain-scope',tr('Нет задач')));
    }
    showActivity();void liveFiles(run);body.scrollTop=scroll;
    actions.replaceChildren(btn(tr('Открыть чат'),()=>act(()=>openChat(run.room_id))),btn(journal?tr('Скрыть журнал'):tr('Журнал'),()=>{journal=!journal;board(run);}));
    if(editable&&!t.autopilot&&run.total_steps<8&&(!t.review||run.steps.at(-1).status!=='running'))actions.append(btn(t.review?tr('+ Перед ревью'):tr('+ Задача'),()=>editTask(run)));
    if(editable)actions.append(btn(tr('Лимиты'),()=>limits(run)));
    if(!room.workflow)actions.append(btn(tr('Другой запуск'),()=>act(init)));
    if(t.isolated&&t.head!==t.base)actions.append(btn(t.applied?tr('Перенесено · просмотр'):tr('Просмотреть изменения'),()=>act(()=>review(run,null))));
    if(t.awaiting&&!active){
      const question=t.tasks[run.completed_steps]?.result?.answer||tr("Нужно уточнение");
      const reply=node("textarea","brain-text");reply.maxLength=2000;
      reply.setAttribute("aria-label",tr("Ответ автопилоту"));
      reply.placeholder=tr("Ответьте, чтобы продолжить шаг");
      body.prepend(node("strong","",tr("Требуется ваше решение")),node("p","",question.replace(/^MECODE_INPUT:\s*/,"")),reply);
      actions.append(btn(tr("Сохранить ответ"),()=>act(async()=>{
        if(!reply.value.trim())throw Error(tr("Введите ответ."));
        board(await change(run,"answer",null,{answer:reply.value.trim(),revision:t.revision}));
      }),"send"));
      return;
    }
    if(active){
      if(!t.pause)actions.append(btn(tr('Пауза'),()=>act(async()=>board(await change(run,'pause')))));
      actions.append(btn(tr('Остановить'),()=>act(async()=>board(await settingInvoke('cancel_workflow',{runId:run.id})))));
    }else if(run.completed_steps<run.total_steps)actions.append(btn(tr('Продолжить'),()=>act(async()=>{
      if(await confirmChatAction(t.autopilot?tr("Продолжить автопилот?"):tr("Продолжить команду?"),tr('Незавершённые шаги запустятся заново. Проверьте задания, расходы и уже внесённые изменения.'),tr('Продолжить')))board(await settingInvoke('resume_workflow',{runId:run.id}));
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
    // Общий список обновляет и чат: завершение там не значит, что доска его уже показала.
    if(!id||busy||refreshing||!dialog.open||finished)return;
    showActivity();refreshing=true;
    try{
      const runs=await settingInvoke('list_workflow_runs');
      if(!dialog.open||boardId!==id||epoch!==revision)return;
      const current=runs.find(r=>r.id===id);
      if(!current)throw Error(tr('Запуск не найден'));
      if(JSON.stringify(current)!==last){board(current);if(activeId===id)renderControls();}
      else void liveFiles(current);
    }catch(e){if(epoch===revision)fail(e);}finally{refreshing=false;}
  },1250);
}
