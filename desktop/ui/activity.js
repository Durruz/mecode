"use strict";

// Only provider events are shown. No guess about completion time or hidden reasoning.
// Match a single shell invocation without interpreting or evaluating its arguments.
function bareCommand(cmd) {
  return cmd.replace(/^(?:"[^"]*[\\/](?:powershell|pwsh|bash)(?:\.exe)?"|(?:[^\s]*[\\/])?(?:powershell|pwsh|bash|sh|zsh)(?:\.exe)?)\s+(?:(?:-NoProfile|-NonInteractive|-NoLogo|-ExecutionPolicy\s+\S+)\s+)*-(?:command|lc|c)\s+/i,"")
    .replace(/^(["'])([^]*)\1$/,"$2").trim();
}
function commandPurpose(cmd, neutral=false) {
  const body=bareCommand(cmd);
  for (const [pattern,live,history] of [
    [/^(?:cargo (?:\+\S+ )?test|npm (?:run )?test|pytest|node --test|python -m pytest)\b/i,tr("Запускает тесты"),tr("Запуск тестов")],
    [/^(?:rg|grep|findstr|Select-String)\s/i,tr("Ищет по проекту"),tr("Поиск по проекту")],
    [/^(?:cat|type|Get-Content|head|tail)\s/i,tr("Читает файл"),tr("Чтение файла")],
    [/^(?:ls|dir|Get-ChildItem|tree)\b/i,tr("Изучает структуру проекта"),tr("Структура проекта")],
    [/^git\s+(?:diff|status|show|log)\b/i,tr("Проверяет изменения Git"),tr("Изменения Git")],
    [/^(?:cargo build|npm run build|pnpm build|yarn build)\b/i,tr("Собирает проект"),tr("Сборка проекта")],
    [/^(?:cargo (check|clippy)|npm run lint|eslint)\b/i,tr("Проверяет код"),tr("Проверка кода")],
  ]) if (pattern.test(body)) return neutral?history:live;
  return "";
}

// Прячем только настоящие значения. Само слово token встречается в именах файлов и в обычных командах.
const secretValue=/(?:password|passwd|secret|token|api[_-]?key|authorization)["']?\s*[=:]\s*\S|--(?:token|password|passwd|secret|api-key|auth)[= ]+\S|\bbearer\s+\S{6}|private key|(?:\bsk-|ghp_|github_pat_)[\w-]{12,}|:\/\/[^/\s]+:[^/\s]+@/i;

// ---- План агента: пока он работает, приходит событием, потом лежит в истории записью «План» (см. plan.rs) ----
const planMarks={" ":"pending","~":"in_progress",x:"completed"};
function parsePlan(text) {
  const [head,...lines]=String(text||"").split("\n");
  const title=/^План(?:: (.+))?$/.exec(head);
  const steps=lines.map(line=>/^\[([ ~x])\] (.+)$/.exec(line));
  if (!title || !steps.length || steps.some(step=>!step)) return null;
  return {note:title[1]||"",steps:steps.map(step=>({text:step[2],state:planMarks[step[1]]}))};
}
const planCount=steps=>steps.filter(step=>step.state==="completed").length+tr(" из ")+steps.length;
function planStateName(state,live) {
  if (state==="completed") return tr("Готово");
  if (state==="in_progress") return live?tr("Выполняется"):tr("Не закончено");
  return live?tr("Ожидает"):tr("Не начато");
}
function planNode() {
  const box=node("section","agent-plan"),head=node("div","plan-head"),list=node("div","plan-steps");
  box.setAttribute("aria-label",tr("План агента"));
  list.setAttribute("role","list");
  head.append(node("strong","plan-note"),node("span","plan-count"));
  box.append(head,list);
  return box;
}
// Строки обновляются на месте: кружок текущего шага крутится без рывков, а прокрутка не прыгает.
function paintPlan(box,plan,live) {
  const [note,count]=box.querySelectorAll(".plan-head > *"),list=box.querySelector(".plan-steps");
  note.textContent=plan.note||tr("План");
  count.textContent=planCount(plan.steps);
  box.classList.toggle("is-live",live);
  plan.steps.forEach((step,i)=>{
    let row=list.children[i];
    if (!row) {
      row=node("div","plan-step");
      row.setAttribute("role","listitem");
      const mark=node("span","plan-mark");
      mark.setAttribute("role","img");
      row.append(mark,node("span","plan-text"));
      list.append(row);
    }
    const [mark,text]=row.children,name=planStateName(step.state,live);
    if (text.textContent!==step.text) text.textContent=step.text;
    if (row.dataset.state!==step.state) row.dataset.state=step.state;
    mark.setAttribute("aria-label",name);
    mark.title=name;
  });
  while (list.children.length>plan.steps.length) list.lastElementChild.remove();
  return box;
}
// В длинном плане виден текущий шаг. Список двигается только при смене шага, поэтому листать его можно.
function followPlan(box,plan) {
  const list=box.querySelector(".plan-steps"),running=plan.steps.findIndex(step=>step.state==="in_progress");
  const at=running>=0?running:plan.steps.findLastIndex(step=>step.state==="completed");
  // Пока карточка скрыта, высоты нет: прокрутим, когда она появится.
  if (at<0 || list.dataset.at===String(at) || !list.clientHeight) return;
  list.dataset.at=at;
  const row=list.children[at];
  list.scrollTop=row.offsetTop-(list.clientHeight-row.offsetHeight)/2;
}

// «↳ » в начале ставит ядро: действие выполнил помощник агента.
// Слова, которыми пишет ядро: по ним узнаём действие, показываем свои.
const coreThinking="Размышление",coreFiles="файлы",coreCommand="Выполняет команду"; // i18n: слова ядра
function describeActivity(raw, starting=false) {
  const full=String(raw || "").trim();
  if (full.startsWith("↳ ")) return {...describeActivity(full.slice(2),starting),helper:true};
  const plan=parsePlan(full);
  if (plan) return {label:tr("План"),detail:planCount(plan.steps),kind:"plan"};
  const value=full;
  const lines = value.split(/\r?\n/);
  const first = lines[0];
  if (!first || first === coreThinking) return {label:tr("Обдумывает задачу"), detail:"", kind:"think"};
  if (parseChanges(value)) return {label:tr("Изменения файлов"),detail:first.replace(/^[^:]+: /,""),kind:"changes"};
  if (starting && progressPhases.has(value)) return {label:trCore(value),phase:value,detail:"",kind:"progress"};
  const file=first.match(/^(Read|NotebookRead|Edit|MultiEdit|NotebookEdit|Write|файлы):\s*(.*)/i);
  if (file) {
    const read=/read/i.test(file[1]);
    const changes=file[2].replace(/(^|, )(update|add|delete|edit) /g,(_,p,k)=>p+({update:"~ ",add:"+ ",delete:"− ",edit:"~ "})[k]);
    const batch=file[1]===coreFiles&&!starting;
    const write=/^write$/i.test(file[1]);
    return {label:read?tr("Читает файл"):batch?tr("Изменения файлов"):write?tr("Пишет файл"):tr("Редактирует файлы"),
      detail:changes,note:trCore((lines[1]||"").trim().slice(0,60)),read,write,batch,kind:"file"};
  }
  if (secretValue.test(value)) return {label:tr("Действие с закрытыми данными"), detail:tr("Параметры скрыты"), kind:"hidden"};
  if (/^(Grep|Glob|ToolSearch|WebSearch|WebFetch|поиск):/i.test(first)) {
    const web=/^Web|^поиск/i.test(first);
    return {label:web?tr("Ищет в интернете"):/^ToolSearch/i.test(first)?tr("Подбирает инструменты"):tr("Ищет по проекту"),web,
      detail:first.slice(first.indexOf(":")+1).trim(),note:(lines[1]||"").trim().slice(0,120),kind:"search"};
  }
  // Запись ядра о том, что ушло агенту с доски (hub/canvas.rs).
  const linked=first.match(/^По проводам: (.+)/); // i18n: слова ядра
  if (linked) return {label:tr("Читает связанное на доске"),detail:trCore(first).replace(/^[^:]+: /,""),kind:"linked"};
  const helper=first.match(/^(?:Agent|Task):\s*(.*)/);
  if (helper) return {label:tr("Поручает помощнику"),detail:helper[1],kind:"agent"};
  const skill=first.match(/^Skill:\s*(.*)/);
  if (skill) return {label:tr("Открывает навык"),detail:skill[1],kind:"skill"};
  if (/^(?:Bash:|PowerShell:|\$ )/i.test(first)) {
    // В старых записях многострочного скрипта вторая строка может содержать код.
    const shell=/^(Bash|PowerShell):/i.test(first);
    const cmd=(shell?first:value).replace(/^(?:Bash:|PowerShell:|\$ )\s*/i,"");
    const result=cmd.match(/ → (-?\d+)$/);
    const detail=bareCommand(cmd.replace(/ → -?\d+$/,""));
    if (result) {
      const exitCode=Number(result[1]);
      return {label:exitCode===0?tr("Команда завершена · код 0"):tr("Команда завершилась с кодом ")+exitCode,detail,exitCode,failed:exitCode!==0,kind:"command"};
    }
    const noteText=shell && lines.length===2 ? lines[1].trim().slice(0,120) : "";
    return {label:noteText||commandPurpose(detail)||tr("Выполняет команду"),detail,note:noteText,kind:"command",shell};
  }
  const mcp=first.match(/^mcp__(.+?)__([\w-]+)/);
  if (mcp) return {label:tr("Вызывает инструмент"),detail:mcp[2].replaceAll("_"," ")+" · "+mcp[1].replaceAll("_"," "),kind:"tool"};
  return {label:tr("Действие агента"),detail:trCore(first.slice(0,240)),kind:"other"};
}

// Фазы, о которых сообщает ядро, пока действие ещё не началось.
const progressPhases=new Set(["Готовит вызов инструмента","Выполняет инструмент","Выполняет команду","Ждёт ответа модели","Готовит команду","Пишет файл", "Готовит правку файла","Открывает файл","Ищет по проекту","Ищет в интернете","Готовит задание помощнику","Обновляет план","Сжимает контекст","Сжимает контекст…"]); // i18n: слова ядра

function activityBasename(value) {
  return String(value||"").trim().split(/[\\/]+/).filter(Boolean).pop()||"";
}

function activityFileNames(detail) {
  return [...new Set(String(detail||"").split(/,\s*/).map(part=>activityBasename(part.replace(/^(?:update|add|delete|edit)\s+/i,"").replace(/^[~+−-]\s*/,""))).filter(Boolean))];
}

// Compact neutral preview. Never exposes raw shell, unknown output or hidden reasoning.
function activityPreview(raw, starting=false) {
  const value=String(raw||"").trim();
  const info=describeActivity(value,starting);
  const label=String(info.label||"");
  const detail=String(info.detail||"").trim();
  if (info.kind==="think") return {text:tr("Размышление"),think:true,failed:false};
  if (info.kind==="plan") return {text:tr("План · ")+detail,think:false,failed:false};
  if (info.kind==="hidden") return {text:tr("Действие с закрытыми данными"),think:false,failed:false};
  if (info.kind==="changes") return {text:tr("Изменения файлов")+" · "+detail,think:false,failed:false};
  if (info.kind==="command") {
    const name=info.note||commandPurpose(detail,true)||tr("Команда ")+shortCommand(detail);
    if (info.exitCode!==undefined) return {text:name+(info.exitCode===0?"":tr(" · код ")+info.exitCode),think:false,failed:info.exitCode!==0};
    return {text:name,think:false,failed:false};
  }
  if (info.kind==="file") {
    if (info.read) {
      const name=activityBasename(detail);
      return {text:(name?tr("Чтение ")+name:tr("Чтение файла"))+(info.note?" · "+info.note:""),think:false,failed:false};
    }
    const names=activityFileNames(detail).slice(0,2);
    return {text:(names.length?(info.batch?tr("Изменения "):tr("Правка "))+names.join(", "):(info.batch?tr("Изменения файлов"):tr("Правка файлов")))
      +(info.note?" · "+info.note:""),think:false,failed:false};
  }
  if (info.kind==="search") {
    const what=detail.replace(/\s+/g," ").slice(0,60);
    if (label===tr("Подбирает инструменты")) return {text:tr("Подбор инструментов"),think:false,failed:false};
    return {text:(info.web?(what?tr`Поиск в интернете «${what}»`:tr("Поиск в интернете")):what?tr`Поиск «${what}»`:tr("Поиск по проекту")),think:false,failed:false};
  }
  if (info.kind==="linked") return {text:tr`С доски: ${detail}`,think:false,failed:false};
  if (info.kind==="agent") return {text:tr("Помощник")+(detail?": "+detail:""),think:false,failed:false};
  if (info.kind==="skill") return {text:tr("Навык ")+detail,think:false,failed:false};
  if (info.kind==="tool") return {text:tr("Инструмент ")+detail,think:false,failed:false};
  return {text:tr("Действие агента"),think:false,failed:false};
}

// Первая содержательная часть команды: переход в папку и обёртка оболочки только мешают.
function shortCommand(command) {
  const line=String(command||"").split(/\r?\n/)[0].replace(/^(?:cd|Set-Location)\s+(?:"[^"]*"|'[^']*'|\S+)\s*(?:&&|;)\s*/i,"").replace(/\s+/g," ").trim();
  // Скрипт из нескольких строк в подпись не помещается, видно только, чем он запущен.
  const script=line.replace(/\s+-?\s*<<-?\s*["']?\w+["']?.*$/,"");
  if (script!==line) return script+tr(" · скрипт");
  return line.length>70?line.slice(0,69)+"…":line;
}

// Что сделано между двумя репликами, одной строкой: «Изменил 8 файлов, создал 2 файла, выполнено 2 команды», плюс строки и картинки.
const pictureFile=/\.(?:png|jpe?g|gif|webp|avif|bmp|svg)$/i;
function stepsSummary(texts) {
  const changed=new Map(), created=new Map(), deleted=new Map(), read=new Map(), pictures=new Map(), skills=new Set(), linked=new Set();
  const count={command:0,search:0,agent:0,tool:0,other:0};
  let added=0, removed=0, thoughts=0;
  const key=path=>path.trim().replace(/\\/g,"/").toLowerCase();
  const see=path=>{ if (pictureFile.test(path)) pictures.set(key(path),path.trim()); };
  for (const raw of texts) {
    const info=describeActivity(raw);
    if (info.kind==="file") {
      const [,plus,minus]=/^\+(\d+)(?: −(\d+))?$/.exec(info.note||"")||[];
      if (!info.read) { added+=Number(plus||0); removed+=Number(minus||0); }
      for (const part of info.batch?info.detail.split(/,\s*/):[info.detail]) {
        const [,mark,path]=/^([~+−])\s(.*)$/.exec(part)||[,"",part], id=key(path), name=activityBasename(path);
        if (!name) continue;
        see(path);
        if (info.read) read.set(id,name);
        else if (mark==="−") { deleted.set(id,name); changed.delete(id); created.delete(id); }
        // Целиком агент пишет новый файл. Если он его уже открывал или правил, файл не новый.
        else if (mark==="+" || info.write&&!read.has(id)&&!changed.has(id)) created.set(id,name);
        else if (!created.has(id)) changed.set(id,name);
      }
    } else if (info.kind==="skill") skills.add(info.detail);
    else if (info.kind==="linked") linked.add(info.detail);
    else if (info.kind==="think") thoughts++;
    else if (info.kind in count) count[info.kind]++;
    else if (!["progress","plan","changes"].includes(info.kind)) count.other++;
  }
  // Файл, который потом правили, ещё раз среди прочитанных не называем.
  for (const id of [...changed.keys(),...created.keys()]) read.delete(id);
  const files=map=>map.size===1?[...map.values()][0]:`${map.size} ${tr.count(map.size,"файл|файла|файлов")}`;
  const parts=[
    changed.size&&tr`изменил ${files(changed)}`, created.size&&tr`создал ${files(created)}`, deleted.size&&tr`удалил ${files(deleted)}`,
    count.command&&`${tr.count(count.command,"выполнена|выполнено|выполнено")} ${count.command} ${tr.count(count.command,"команда|команды|команд")}`,
    read.size&&tr`прочитал ${files(read)}`,
    count.search&&tr`сделал ${`${count.search} ${tr.count(count.search,"поиск|поиска|поисков")}`}`,
    skills.size&&tr`открыл ${skills.size===1?tr`навык ${[...skills][0]}`:`${skills.size} ${tr.count(skills.size,"навык|навыка|навыков")}`}`,
    count.agent&&tr`поручил помощникам ${`${count.agent} ${tr.count(count.agent,"задачу|задачи|задач")}`}`,
    count.tool&&tr`вызвал ${`${count.tool} ${tr.count(count.tool,"инструмент|инструмента|инструментов")}`}`,
    count.other&&`${count.other} ${tr.count(count.other,"действие|действия|действий")}`
  ].filter(Boolean);
  const text=parts.join(", ")||(thoughts&&!linked.size?tr("Размышление"):"");
  // Что агент получил по проводам доски, видно и в свёрнутой строке.
  const board=linked.size?tr`С доски: ${[...linked].join(", ")}`:"";
  return {text:[board,text.charAt(0).toLocaleUpperCase(uiLocale)+text.slice(1)].filter(Boolean).join(" · "),added,removed,pictures:[...pictures.values()]};
}

// Safe compact context for the live card; raw tool detail stays in the recent list.
function activityContext(action) {
  if (!action) return "";
  const detail=String(action.detail||"").trim();
  if (action.kind==="hidden") return tr("Параметры скрыты");
  if (action.kind==="file") {
    if (action.read) return [activityBasename(detail),action.note].filter(Boolean).join(" · ");
    return String(detail).split(/,\s*/).map(part=>{
      const marker=part.match(/^([~+−])\s*(.*)$/);
      return marker?marker[1]+" "+activityBasename(marker[2]):activityBasename(part);
    }).filter(Boolean).join(", ")+(action.note?" · "+action.note:"");
  }
  if (action.kind==="search") return detail.replace(/\s+/g," ").slice(0,60)+(action.note?" · "+activityBasename(action.note):"");
  if (action.kind==="command") return shortCommand(detail);
  if (["agent","skill","tool","linked"].includes(action.kind)) return detail.slice(0,120);
  return "";
}

function liveTurn(room, agent, now=Date.now()) {
  const entry=turnEntry(room.id,agent);
  if(!room.busy?.includes(agent))return {label:tr("В очереди"),detail:"",context:"",elapsed:"",warn:false};
  const action=entry?.action;
  const phase=entry?.writing ? {label:tr("Пишет ответ"),detail:""} : action || {label:entry?.reply?tr("Завершает работу"):tr("Начинает работу"),detail:""};
  const idle=entry?Math.max(0,Math.floor((now-entry.last)/1000)):0;
  const waiting=phase.shell && idle>=STALL_SECONDS;
  // Пока модель рассуждает, событий нет: несколько минут тишины здесь обычное дело.
  const warn=idle>=(phase.kind==="think"?THINK_SECONDS:STALL_SECONDS);
  return {...phase,context:entry?.writing?"":activityContext(action),elapsed:entry?formatElapsed(now-entry.start):"",warn,
    warning:waiting?tr("Ждём результат команды · без обновлений ")+formatElapsed(now-entry.last):warn?tr("Нет новых событий ")+idle+tr(" с"):""};
}

// Последний сделанный шаг. На высоком уровне рассуждений агент молчит минутами, и по нему видно, что он не завис.
function lastStep(room, agent) {
  return turnEntry(room.id,agent)?.recent?.at(-1)?.text||"";
}

const RECENT_LIMIT=60;
function rememberAction(entry,text,starting,now=Date.now()) {
  entry.writing=false;
  if(starting && text===coreCommand && entry.action?.shell)return;
  entry.lastAction=(entry.lastAction||0)+1;
  entry.action=describeActivity(text,starting);
  const event=entry.action;
  const recent=entry.recent ||= [];
  const prev=recent.at(-1);
  // Следующее событие означает, что прежний шаг закончен.
  if (prev && prev.took===undefined) prev.took=Math.max(0,now-prev.at);
  if (!event.detail) return;
  const same=prev?.starting && !starting && prev.detail===event.detail;
  if(same) recent.pop();
  else entry.steps=(entry.steps||0)+1;
  const step={...event,starting,text:activityPreview(text,starting).text,at:same?prev.at:now};
  // Codex сообщает о команде уже после её конца, Claude — перед началом.
  if(event.exitCode!==undefined) step.took=now-step.at;
  recent.push(step);
  if(recent.length>RECENT_LIMIT) recent.shift();
}

// Соседние чтения и правки одного файла складываются в строку: длинный ход остаётся обозримым.
function groupSteps(steps) {
  const rows=[];
  for (const step of steps) {
    const last=rows.at(-1);
    const names=step.kind==="file"?activityFileNames(step.detail):[];
    const key=step.kind==="file"&&step.read?"read":step.kind==="file"&&names.length===1?"edit:"+step.detail:"";
    if (key && last?.key===key && !!last.helper===!!step.helper) {
      last.count++;
      last.took=last.took===undefined||step.took===undefined?undefined:last.took+step.took;
      if (key==="read") {
        for (const name of names) if (!last.names.includes(name)) last.names.push(name);
        last.text=last.names.length===1?tr("Чтение ")+last.names[0]
          :tr("Чтение ")+last.names.slice(0,3).join(", ")+(last.names.length>3?tr(" и ещё ")+(last.names.length-3):"");
      } else {
        const sizes=[last.note,step.note].map(text=>/^\+(\d+)(?: −(\d+))?$/.exec(text||""));
        last.note=sizes.every(Boolean)?`+${sizes[0][1]*1+sizes[1][1]*1} −${(sizes[0][2]||0)*1+(sizes[1][2]||0)*1}`:"";
        last.text=tr("Правка ")+last.names[0]+(last.note?" · "+last.note:"");
      }
      continue;
    }
    rows.push({key,names:[...names],count:1,text:step.text,note:step.note,took:step.took,failed:!!step.failed,helper:!!step.helper,kind:step.kind,detail:step.detail});
  }
  return rows;
}

// Исходная запись действия для подробностей: слова ядра переводим, команду агента оставляем как есть.
function activityRaw(text) {
  const own=/^(файлы|поиск|картинка|Размышление|План)(:|$)/; // i18n: слова ядра
  return String(text).split("\n").map((line,i)=>i||own.test(line)?trCore(line):line).join("\n");
}
function stepRow(step, full=false) {
  const row=node("li",step.failed?"is-failed":"");
  if (step.helper) row.classList.add("is-helper");
  row.dataset.kind=step.kind;
  row.append(node("span","turn-step-text",step.text));
  if (step.detail && step.kind!=="hidden") row.title=activityRaw(step.detail.slice(0,600));
  if (step.took>=1000) row.append(node("time","",formatElapsed(step.took)));
  // В полном списке виден и исходный путь или команда, в коротком он в подсказке.
  if (full && step.count===1 && step.detail && ["file","command","other"].includes(step.kind)) row.append(node("code","turn-step-raw",activityRaw(step.detail.split(/\r?\n/)[0])));
  return row;
}

function activeParticipants(source, allRooms) {
  const result=[];
  const append=(room,team)=>{
    for(const agent of new Set([...(room.busy||[]),...(room.queued||[])])){
      result.push({room,agent,team});
    }
  };
  append(source,null);
  for(const child of allRooms.values()){
    if(!child.workflow || child.id===source.id || (!child.busy?.length&&!child.queued?.length))continue;
    const parent=allRooms.get(child.parent_id);
    if(parent?.workflow && (parent.id===source.id || parent.parent_id===source.id))append(child,parent);
  }
  return result;
}

// Один таймер на все видимые счётчики. При печати частые события не сдвигают
// следующий тик. Скрытое окно сверит время с началом хода при возвращении.
let turnClock = 0;
function scheduleTurnClock() {
  if (!turnClock && !document.hidden) turnClock = setTimeout(tickLiveTurns, 1000);
}
function tickLiveTurns() {
  clearTimeout(turnClock);
  turnClock = 0;
  if (connected && !document.hidden) refreshLiveTurns();
}

const VISIBLE_STEPS=4;
function refreshLiveTurns(){
  const mount=$("turn-activity");
  const source=rooms.get(activeId);
  // Кто работает в режиме, того уже видно в карточке режима. Шаги открывает «Шаги агента».
  const rows=source&&connected?activeParticipants(source,rooms).filter(row=>!modeCoversTurn(source,row.room,row.agent)):[];
  if (rows.some(({room,agent}) => room.busy?.includes(agent)) ||
      (turnInfo.size && window.mecodeCanvas?.isOpen())) scheduleTurnClock();
  renderModeRuns(source);
  for(const pane of chatPanes)if(pane.id)pane.paintModes();
  if (mount.hidden !== !rows.length) mount.hidden = !rows.length;
  const ids=new Set();
  for(const {room,agent,team} of rows){
    const id=room.id+"/"+agent;
    ids.add(id);
    let card=Array.from(mount.children).find(el=>el.dataset.id===id);
    if(!card){
      card=node("section","turn-card");card.dataset.id=id;
      const head=node("div","turn-head");
      const spinner=node("span","agent-spinner");spinner.setAttribute("aria-hidden","true");
      head.append(spinner,node("strong","turn-name",names[agent]||agent),node("span","turn-phase"),node("time","turn-time"));
      if(!team && !room.workflow && agent==="claude"){
        const ask=node("button","turn-board turn-ask",tr("Спросить без очереди"));
        ask.type="button";
        ask.title=tr("Задать вопрос отдельно, пока идёт работа. Ответ не попадёт в историю.");
        ask.onclick=()=>prepareAside(agent);
        head.append(ask);
      }
      if (!team && terminalSupported()) {
        const terminal = node("button", "turn-board turn-terminal", ">_");
        terminal.type = "button";
        terminal.title = tr("Открыть терминал агента");
        terminal.setAttribute("aria-label", terminal.title);
        terminal.onclick = () => openTerminalPanel("agent");
        head.append(terminal);
      }
      const recent=node("details","turn-recent");
      recent.append(node("summary"),node("ol"));
      const log=node("ol","turn-log");log.setAttribute("aria-label",tr("Последние шаги"));
      card.append(head,node("code","turn-detail"),node("small","turn-warning"),node("small","turn-queued"),planNode(),log,recent);
      mount.append(card);
    }
    const state=liveTurn(room,agent),entry=turnEntry(room.id,agent);
    const set=(cls,text)=>{
      const el=card.querySelector(cls);
      if(el.textContent!==text)el.textContent=text;
      if (el.hidden !== !text) el.hidden = !text;
    };
    const phase=state.kind==="think"?"think":state.warn?"stalled":entry?.writing?"writing":"working";
    if (card.dataset.phase !== phase) card.dataset.phase = phase;
    set(".turn-phase",(team?room.title+" · ":"")+state.label);
    set(".turn-detail",state.context);
    set(".turn-time",state.elapsed);
    set(".turn-warning",state.warning||"");
    const busy=room.busy?.includes(agent);
    const ask=card.querySelector(".turn-ask");
    if(ask && ask.hidden !== !busy) ask.hidden = !busy;
    set(".turn-queued",busy && room.queued?.includes(agent)?tr("Следующее сообщение в очереди до конца текущей задачи"):"");
    card.classList.toggle("turn-failed",!!state.failed);
    const plan=entry?.plan?.steps?.length?entry.plan:null,planBox=card.querySelector(".agent-plan");
    if (planBox.hidden !== !plan) planBox.hidden = !plan;
    if(plan&&planBox.shown!==plan){
      planBox.shown=plan;
      paintPlan(planBox,plan,true);
    }
    if(plan)followPlan(planBox,plan);
    const details=card.querySelector("details"),log=card.querySelector(".turn-log");
    // Текущее действие уже стоит в заголовке, в списке только законченные.
    const steps=(entry?.recent||[]).filter(step=>step.took!==undefined);
    const mark=(entry?.lastAction||0)+":"+steps.length+":"+!!plan;
    if(card.dataset.changes!==mark){
      card.dataset.changes=mark;
      // План важнее отдельных действий: они остаются под «Все шаги».
      const rows=groupSteps(steps),shown=plan?[]:rows.slice(-VISIBLE_STEPS);
      const known=log.lastElementChild?.textContent;
      log.replaceChildren(...shown.map(step=>stepRow(step)));
      if(shown.length&&log.lastElementChild.textContent!==known)uiMotion.arrive(log.lastElementChild,4);
      const earlier=plan?rows:rows.slice(0,-VISIBLE_STEPS);
      details.querySelector("summary").textContent=tr("Все шаги · ")+(entry?.steps||steps.length);
      details.querySelector("ol").replaceChildren(...(earlier.length?rows.map(step=>stepRow(step,true)):[]));
      details.hidden=!earlier.length;
      log.hidden=!shown.length;
    }
  }
  for(const card of Array.from(mount.children))if(!ids.has(card.dataset.id))card.remove();
  window.mecodeCanvas?.tick();
}

function restoreLiveTurns(room) {
  if(!room.busy?.length)return;
  const pending=new Map(room.busy.map(agent=>[agent,turnEntry(room.id,agent,true)]));
  void request(roomPath(room.id,"/runs?limit=50")).then(runs=>{
    for(const run of runs){
      const entry=pending.get(run.agent);
      if(run.status!=="running"||!entry||turnEntry(room.id,run.agent)!==entry)continue;
      entry.start=Date.parse(run.created)||entry.start;
      if(!entry.action&&!entry.writing&&!entry.reply){
        for(const text of run.activities||[])rememberAction(entry,text,false);
      }
    }
    refreshLiveTurns();
  }).catch(()=>{});
}
