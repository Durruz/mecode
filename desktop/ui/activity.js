"use strict";

// Only provider events are shown. No guess about completion time or hidden reasoning.
// Match a single shell invocation without interpreting or evaluating its arguments.
function bareCommand(cmd) {
  let text=cmd.replace(/^(?:"[^"]*[\\/](?:powershell|pwsh|bash)(?:\.exe)?"|(?:[^\s]*[\\/])?(?:powershell|pwsh|bash|sh|zsh)(?:\.exe)?)\s+(?:(?:-NoProfile|-NonInteractive|-NoLogo|-ExecutionPolicy\s+\S+)\s+)*-(?:command|lc|c)\s+/i,"")
    .replace(/^(["'])([^]*)\1$/,"$2").trim();
  for (let known; (known=shellSetup.find(pattern=>pattern.test(text)));) text=text.replace(known,"");
  return text;
}
// Подготовку перед командой ядро убирает само (agents/shell.rs). Здесь — для записей, сделанных раньше:
// переводы строк в них уже стали пробелами, поэтому разделителя может не быть.
const shellSetup=[
  /^(?:cd|chdir|pushd|sl|Set-Location|Push-Location)\s+(?:(?:\/d|-LiteralPath|-Path)\s+)*(?:"[^"]*"|'[^']*'|[^\s;&|]+)\s*(?:&&|;|&|\s)\s*(?=\S)/i,
  /^\$(?:(?:ErrorAction|Progress|Warning|Information|Verbose)Preference|OutputEncoding|env:\w+)\s*=\s*(?:"[^"]*"|'[^']*'|[^\s;]+)\s*;?\s*(?=\S)/i,
  /^\[(?:System\.)?Console\]::(?:Out|In)putEncoding\s*=\s*[^\s;]+(?:\([^)]*\))?\s*;?\s*(?=\S)/i,
  /^chcp\s+\d+\s*(?:>\s*\S+\s*)?[&;]+\s*(?=\S)/i,
  /^set\s+-[a-z]+(?:\s+pipefail)?\s*(?:&&|;|\s)\s*(?=\S)/,
  /^&\s+(?=\S)/,
  /^(?:export\s+)?[A-Z_][A-Z0-9_]*=(?:"[^"]*"|'[^']*'|[^\s;&]*)\s*(?:&&|;|\s)\s*(?=\S)/
];
// Имя файла или искомое слово из первой части команды.
const commandWords=text=>[...text.split(/\s\|\s|;/)[0].matchAll(/"([^"]*)"|'([^']*)'|[^\s]+/g)].slice(1).map(m=>m[1]??m[2]??m[0]).filter(word=>word&&!/^-/.test(word));
const commandFile=text=>activityBasename(commandWords(text).find(word=>/[\\/]|\.\w{1,8}$/.test(word)&&!/^\d+(?:,\d+)?p$/.test(word))||"");
const commandKinds=[
  [/^(?:cargo (?:\+\S+ )?test|npm (?:run )?test|pytest|node --test|python -m (?:pytest|unittest)|go test|dotnet test|ctest)\b/i,tr("Запускает тесты"),tr("Запуск тестов")],
  [/^(?:rg|grep|findstr|Select-String|git grep|ag)\s/i,tr("Ищет по проекту"),tr("Поиск по проекту"),body=>{const what=commandWords(body.replace(/^git /i,""))[0];return what&&tr`Поиск «${what.slice(0,60)}»`;}],
  [/^(?:cat|type|Get-Content|gc|head|tail|less|more|sed\s+-n)\s/i,tr("Читает файл"),tr("Чтение файла"),body=>{const name=commandFile(body);return name&&tr("Чтение ")+name;}],
  [/^(?:ls|dir|Get-ChildItem|gci|tree|find)\b/i,tr("Изучает структуру проекта"),tr("Структура проекта")],
  [/^git\s+(?:diff|status|show|log|blame)\b/i,tr("Проверяет изменения Git"),tr("Изменения Git")],
  [/^git\s+(?:add|commit)\b/i,tr("Сохраняет правки в Git"),tr("Сохранение в Git")],
  [/^git\s+push\b/i,tr("Отправляет правки в Git"),tr("Отправка в Git")],
  [/^git\s+(?:pull|fetch|clone)\b/i,tr("Получает правки из Git"),tr("Получение из Git")],
  [/^git\s+(?:checkout|switch|branch|merge|rebase|stash|restore|reset|worktree|cherry-pick)\b/i,tr("Работает с ветками Git"),tr("Ветки Git")],
  [/^(?:cargo build|(?:npm|pnpm|yarn)(?: run)? build|make|cmake|msbuild|dotnet build|go build|tsc)\b/i,tr("Собирает проект"),tr("Сборка проекта")],
  [/^(?:cargo (?:check|clippy|fmt)|(?:npm|pnpm|yarn)(?: run)? lint|(?:npx )?(?:eslint|prettier)|ruff|black|mypy)\b/i,tr("Проверяет код"),tr("Проверка кода")],
  [/^(?:(?:npm|pnpm|yarn)(?: (?:i|ci|install|add))\b|(?:python -m )?pip3? install|uv (?:pip|sync|add)|cargo (?:add|fetch|install)|winget install|(?:sudo )?apt(?:-get)? install)/i,tr("Ставит пакеты"),tr("Установка пакетов")],
  [/^(?:cargo run|npm (?:start|run (?:dev|start))|(?:python3?|py|node|deno|bun|ruby|php|go run|Rscript|perl)\s)/i,tr("Запускает программу"),tr("Запуск программы"),body=>{const name=/^(?:python3?|py|node|deno|bun|ruby|php|Rscript|perl)\s+[^-\s]/i.test(body)&&commandFile(body);return name&&tr("Запуск ")+name;}],
  [/^(?:mkdir|md|New-Item|ni|touch)\b/i,tr("Создаёт файлы"),tr("Создание файлов")],
  [/^(?:rm|del|erase|rmdir|rd|Remove-Item|ri)\b/i,tr("Удаляет файлы"),tr("Удаление файлов")],
  [/^(?:cp|copy|xcopy|robocopy|Copy-Item|mv|move|Move-Item|ren|Rename-Item)\b/i,tr("Переносит файлы"),tr("Перенос файлов")],
  [/^(?:curl|wget|iwr|irm|Invoke-WebRequest|Invoke-RestMethod)\b/i,tr("Обращается к сети"),tr("Запрос в сеть")],
  [/^(?:sleep|Start-Sleep|timeout)\b/i,tr("Ждёт"),tr("Ожидание")],
  [/^(?:Test-Path|Get-Item|Resolve-Path|stat|file|where|which|Get-Command|wc|Measure-Object|du)\b/i,tr("Проверяет файлы"),tr("Проверка файлов")],
  [/^(?:tasklist|Get-Process|ps|top|netstat|lsof)\b/i,tr("Смотрит процессы"),tr("Просмотр процессов")]
];
function commandPurpose(cmd, neutral=false) {
  const body=bareCommand(cmd), kind=commandKinds.find(([pattern])=>pattern.test(body));
  return !kind ? "" : neutral ? kind[3]?.(body)||kind[2] : kind[1];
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
// Само действие в ленте уже есть, потом ядро сообщило, что оно не удалось.
const coreFailed="Не удалось: "; // i18n: слова ядра
function failedActivity(raw) {
  const line=String(raw||"").replace(/^↳ /,"").split("\n")[0];
  return line.startsWith(coreFailed) ? line.slice(coreFailed.length).replace(/…$/,"") : "";
}
const activityKey=raw=>String(raw||"").replace(/^↳ /,"").split("\n")[0];
function describeActivity(raw, starting=false) {
  const full=String(raw || "").trim();
  if (failedActivity(full)) return {...describeActivity(full.replace(coreFailed,""),starting),failed:true};
  if (full.startsWith("↳ ")) return {...describeActivity(full.slice(2),starting),helper:true};
  const plan=parsePlan(full);
  if (plan) return {label:tr("План"),detail:planCount(plan.steps),kind:"plan"};
  const value=full;
  const lines = value.split(/\r?\n/);
  const first = lines[0];
  if (!first || first === coreThinking) return {label:tr("Обдумывает задачу"), detail:"", kind:"think"};
  if (parseChanges(value)) return {label:tr("Изменения файлов"),detail:first.replace(/^[^:]+: /,""),kind:"changes"};
  if (starting && progressPhases.has(value)) return {label:trCore(value),phase:value,detail:"",kind:"progress"};
  if (starting && crewPhase.test(value)) return {label:trCore(value),phase:"crew",detail:"",kind:"progress"};
  const wait=starting && paceWait.exec(value);
  if (wait) return {label:tr("Ждёт лимит"),until:Number(wait[1]),refused:Number(wait[2]||0),detail:"",kind:"pace"};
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
  // Ультракод: Claude раздал работу помощникам, их действия придут следом.
  const crew=first.match(/^Workflow:\s*(.*)/);
  if (crew) return {label:tr("Раздаёт работу помощникам"),detail:crew[1]==="задача"?"":crew[1],kind:"agent"}; // i18n: слово ядра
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
      // Поиск, который ничего не нашёл, заканчивается кодом 1. Это ответ, а не ошибка.
      const failed=exitCode!==0&&!(exitCode===1&&/^(?:rg|grep|findstr|git (?:grep|diff))\b/i.test(detail));
      return {label:failed?tr("Команда завершилась с кодом ")+exitCode:commandPurpose(detail,true)||tr("Команда завершена"),detail,exitCode,failed,kind:"command"};
    }
    const noteText=shell && lines.length===2 ? lines[1].trim().slice(0,120) : "";
    return {label:noteText||commandPurpose(detail)||tr("Выполняет команду"),detail,note:noteText,kind:"command",shell};
  }
  const mcp=first.match(/^mcp__(.+?)__([\w-]+)/);
  if (mcp) return {label:tr("Вызывает инструмент"),detail:mcp[2].replaceAll("_"," ")+" · "+mcp[1].replaceAll("_"," "),kind:"tool"};
  return {label:tr("Действие агента"),detail:trCore(first.slice(0,240)),kind:"other"};
}

// Очередь к сервису: до какого времени ждать и сколько раз подряд он отказал (pace.rs). Секунды считает окно.
const paceWait=/^Ждёт лимит до (\d+)(?:, отказ (\d+))?$/; // i18n: слова ядра
const paceLeft=(action,now)=>action.until>now?tr`Ждёт лимит, ${formatElapsed(Math.ceil((action.until-now)/1000)*1000)}`:action.label;
// Ультракод: сколько помощников уже закончили. Число меняется, фаза та же.
const crewPhase=/^Помощники: готово \d+ из \d+$/; // i18n: слова ядра
// Фазы, о которых сообщает ядро, пока действие ещё не началось.
const progressPhases=new Set(["Готовит вызов инструмента","Выполняет инструмент","Выполняет команду","Ждёт ответа модели","Готовит команду","Пишет файл", "Готовит правку файла","Открывает файл","Ищет по проекту","Ищет в интернете","Готовит задание помощнику","Раздаёт задания помощникам","Обновляет план","Сжимает контекст","Сжимает контекст…"]); // i18n: слова ядра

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
    return {text:name+(info.failed&&info.exitCode!==undefined?tr(" · код ")+info.exitCode:""),think:false,failed:Boolean(info.failed)};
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

// Что сделано между двумя репликами, одной строкой: «Выполнено 8 команд, изменено 2 файла, 1 ошибка», плюс строки и картинки.
const pictureFile=/\.(?:png|jpe?g|gif|webp|avif|bmp|svg)$/i;
function stepsSummary(texts) {
  const changed=new Map(), created=new Map(), deleted=new Map(), read=new Map(), pictures=new Map(), skills=new Set(), linked=new Set();
  const count={command:0,search:0,agent:0,tool:0,other:0};
  let added=0, removed=0, thoughts=0, failures=0;
  const key=path=>path.trim().replace(/\\/g,"/").toLowerCase();
  const see=path=>{ if (pictureFile.test(path)) pictures.set(key(path),path.trim()); };
  for (const raw of texts) {
    const info=describeActivity(raw);
    if (info.failed) failures++;
    // О сбое сказано отдельной записью, а само действие уже посчитано.
    if (failedActivity(raw)) continue;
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
  const say=(n,word)=>n?`${n} ${word}`:"";
  // Единственный файл назван по имени, несколько — числом.
  const files=(map,one,verb)=>map.size&&(map.size===1?one([...map.values()][0]):`${verb} ${say(map.size,tr.count(map.size,"файл|файла|файлов"))}`);
  const parts=[
    count.command&&`${tr.count(count.command,"выполнена|выполнено|выполнено")} ${say(count.command,tr.count(count.command,"команда|команды|команд"))}`,
    files(changed,name=>tr`изменён ${name}`,tr.count(changed.size,"изменён|изменено|изменено")),
    files(created,name=>tr`создан ${name}`,tr.count(created.size,"создан|создано|создано")),
    files(deleted,name=>tr`удалён ${name}`,tr.count(deleted.size,"удалён|удалено|удалено")),
    files(read,name=>tr`прочитан ${name}`,tr.count(read.size,"прочитан|прочитано|прочитано")),
    say(count.search,tr.count(count.search,"поиск|поиска|поисков")),
    skills.size===1?tr`навык ${[...skills][0]}`:say(skills.size,tr.count(skills.size,"навык|навыка|навыков")),
    say(count.agent,tr.count(count.agent,"задача помощнику|задачи помощникам|задач помощникам")),
    say(count.tool,tr.count(count.tool,"вызов инструмента|вызова инструментов|вызовов инструментов")),
    say(count.other,tr.count(count.other,"действие|действия|действий")),
    say(failures,tr.count(failures,"ошибка|ошибки|ошибок"))
  ].filter(Boolean);
  const text=parts.join(", ")||(thoughts&&!linked.size?tr("Размышление"):"");
  // Что агент получил по проводам доски, видно и в свёрнутой строке.
  const board=linked.size?tr`С доски: ${[...linked].join(", ")}`:"";
  return {text:[board,text.charAt(0).toLocaleUpperCase(uiLocale)+text.slice(1)].filter(Boolean).join(" · "),added,removed,failures,pictures:[...pictures.values()]};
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
  // Сама команда нужна, только если по названию не понять, что происходит. Остальные видны под «Все шаги».
  if (action.kind==="command") return !action.failed&&(action.note||commandPurpose(detail))?"":shortCommand(detail);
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
  return {...phase,label:phase.kind==="pace"?paceLeft(phase,now):phase.label,context:entry?.writing?"":activityContext(action),elapsed:entry&&phase.kind!=="pace"?formatElapsed(now-entry.start):"",warn,
    warning:waiting?tr("Ждём результат команды · без обновлений ")+formatElapsed(now-entry.last):warn?tr("Нет новых событий ")+idle+tr(" с"):""};
}

// Последний сделанный шаг. На высоком уровне рассуждений агент молчит минутами, и по нему видно, что он не завис.
function lastStep(room, agent) {
  return turnEntry(room.id,agent)?.recent?.at(-1)?.text||"";
}

const RECENT_LIMIT=60;
function rememberAction(entry,text,starting,now=Date.now()) {
  const failure=failedActivity(text);
  if (failure) {
    const step=entry.recent?.findLast(step=>step.raw.startsWith(failure)&&!step.failed);
    if (step) step.failed=true;
    entry.lastAction=(entry.lastAction||0)+1;
    return;
  }
  entry.writing=false;
  if(starting && text===coreCommand && entry.action?.shell)return;
  entry.lastAction=(entry.lastAction||0)+1;
  entry.action=describeActivity(text,starting);
  const event=entry.action;
  // Ждать дольше минуты или сервис отказал снова: окно предложит не ждать (pace.js). Число — сколько отказов.
  entry.stuck=event.kind!=="pace"?0:event.refused>1?event.refused:entry.stuck||Number(event.until-now>60000);
  const recent=entry.recent ||= [];
  const prev=recent.at(-1);
  // Следующее событие означает, что прежний шаг закончен.
  if (prev && prev.took===undefined) prev.took=Math.max(0,now-prev.at);
  if (!event.detail) return;
  const same=prev?.starting && !starting && prev.detail===event.detail;
  if(same) recent.pop();
  else entry.steps=(entry.steps||0)+1;
  const step={...event,starting,raw:event.kind==="hidden"?"":activityKey(text),text:activityPreview(text,starting).text,at:same?prev.at:now};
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

// Четыре бегущие точки. Меняются только прозрачность и масштаб: их ведёт видеокарта.
function turnDots() {
  const dots=node("span","turn-dots");
  dots.setAttribute("aria-hidden","true");
  dots.append(node("i"),node("i"),node("i"),node("i"));
  return dots;
}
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
      // Одна строка, как в Claude Code: бегущие точки, что делает агент, сколько времени. Шаги и кнопки — под стрелкой.
      card=node("section","turn-card");card.dataset.id=id;
      const recent=node("details","turn-recent"),line=node("summary","turn-line"),more=node("div","turn-more"),tools=node("div","turn-tools");
      line.append(turnDots(),node("strong","turn-name",names[agent]||agent),node("span","turn-phase"),node("span","turn-detail"),node("time","turn-time"),node("small","turn-warning"));
      tools.append(node("span","turn-count"));
      if(!team && !room.workflow && agent==="claude"){
        const ask=node("button","turn-board turn-ask",tr("Спросить без очереди"));
        ask.type="button";
        ask.title=tr("Задать вопрос отдельно, пока идёт работа. Ответ не попадёт в историю.");
        ask.onclick=()=>prepareAside(agent);
        tools.append(ask);
      }
      if (!team && terminalSupported()) {
        const terminal = node("button", "turn-board turn-terminal", tr("Открыть терминал агента"));
        terminal.type = "button";
        terminal.onclick = () => openTerminalPanel("agent");
        tools.append(terminal);
      }
      more.append(tools,node("ol"));
      recent.append(line,more);
      card.append(planNode(),recent,node("small","turn-queued"));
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
    // Имя нужно, только когда работает не один агент.
    const name=card.querySelector(".turn-name");
    if (name.hidden !== (rows.length<2)) name.hidden = rows.length<2;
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
    // Законченные шаги свёрнуты: строка о них уже есть в ленте.
    const list=card.querySelector(".turn-more ol"),steps=(entry?.recent||[]).filter(step=>step.took!==undefined);
    const mark=(entry?.lastAction||0)+":"+steps.length;
    if(card.dataset.changes!==mark){
      card.dataset.changes=mark;
      set(".turn-count",steps.length?tr("Все шаги · ")+(entry?.steps||steps.length):"");
      list.replaceChildren(...groupSteps(steps).map(step=>stepRow(step,true)));
      list.hidden=!steps.length;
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
