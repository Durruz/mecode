"use strict";

const runtimeDefinitions={
  llama:["llama.cpp",8080,"llama-server.exe","Выберите файл GGUF. Для работы на CPU укажите 0 слоёв GPU. Размер контекста влияет на расход памяти."],
  ollama:["Ollama",11434,"ollama.exe","После запуска перейдите к подключению и выберите установленную модель. Ollama загружает её по первому запросу."],
  lmstudio:["LM Studio",1234,"lms.exe","Управление через lms. Выберите модель в LM Studio. Сервер LM Studio продолжит работу после выхода из Mecode, если вы не остановите его здесь."],
  vllm:["vLLM",8000,"vllm.exe","Для локального vllm.exe укажите config.json из папки модели или GGUF. Сервер в WSL запустите в Linux и подключите через localhost."],
  comfy:["ComfyUI",8188,"python.exe","Укажите Python из установки ComfyUI и файл ComfyUI\\main.py. Используйте доверенные расширения. Модель выбирается во вкладке «Изображения»."],
  whisper:["whisper.cpp",8085,"whisper-server.exe","Выберите модель ggml-*.bin. Для русского языка нужна мультиязычная модель. Для диктовки нажмите «К подключению»."]
};
function runtimeSize(bytes){
  if(typeof bytes!=="number"||!Number.isFinite(bytes))return "нет данных";
  const large=bytes>=1073741824;
  return (bytes/(large?1073741824:1048576)).toLocaleString("ru",{maximumFractionDigits:2})+(large?" ГиБ":" МиБ");
}
function runtimeAccepts(kind,path){
  return kind==="llama"?/\.gguf$/i.test(path):kind==="whisper"?/\.bin$/i.test(path):kind==="vllm"?/(\.gguf|config\.json)$/i.test(path):false;
}
function runtimeConfig(kind,inventory,stored){
  const paths=Object.keys(inventory.models);
  const initial={program:inventory.programs[kind]?.[0]||"",port:runtimeDefinitions[kind][1],
    model:paths.find(p=>runtimeAccepts(kind,p))||"",script:inventory.scripts[0]||"",context:4096,layers:kind==="whisper"?1:32,threads:2,gpu:75};
  const spec={kind};
  for(const [key,value] of Object.entries(initial)){
    spec[key]=typeof stored?.[key]===typeof value && stored[key]!==""?stored[key]:value;
  }
  return spec;
}

function installRuntimeManager(){
  const get=id=>byId("runtime-"+id);
  const kinds=Object.keys(runtimeDefinitions);
  let current="llama",inventory=null,specs={},state={},hardware=null,checking=false,busy=false;
  const key="mecode.runtime.config.v1";
  function save(){localStorage.setItem(key,JSON.stringify(specs));}
  function message(text,error=false){report("runtime",text,error);}
  function choose(kind){
    if(busy||!inventory)return;
    current=kind;
    message("");
    draw();
  }
  function controls(){
    const spec=specs[current];
    get("paths").replaceChildren();
    get("options").replaceChildren();
    function pathField(field,label,values){
      const row=node("div","runtime-path");
      const control=node("input");
      control.id="runtime-"+field;
      control.value=spec[field];
      control.placeholder="Выберите файл на этом ПК";
      control.title=control.value;
      control.autocomplete="off";
      const paths=node("datalist");
      paths.id=control.id+"-list";
      for(const path of values)paths.append(new Option(path,path));
      control.setAttribute("list",paths.id);
      control.oninput=()=>{
        spec[field]=control.value.trim();control.title=spec[field];save();update();
      };
      const browse=settingsButton("Обзор…",async()=>{
        const kind=current;
        try{
          const path=await settingInvoke("runtime_pick",{field});
          if(!path||kind!==current)return;
          control.value=path;
          control.oninput();
        }catch(e){message(String(e),true);}
      });
      row.append(settingsField(label,control),paths,browse);
      get("paths").append(row);
    }
    function numeric(field,label,min,max){
      const f=node("input");
      Object.assign(f,{id:"runtime-"+field,type:"number",min,max,step:1,required:true,value:spec[field]});
      f.oninput=()=>{spec[field]=Number(f.value);save();update();};
      if(field==="port")f.onchange=()=>refresh();
      get("options").append(settingsField(label,f));
    }
    const binaries=inventory.programs[current]||[];
    pathField("program","Программа · "+runtimeDefinitions[current][2],binaries);
    if(binaries.length>1){
      const variants=node("select");
      variants.setAttribute("aria-label","Найденные установки");
      variants.append(new Option("Найденные установки · "+binaries.length,""));
      for(const path of binaries)variants.append(new Option(path,path));
      variants.onchange=()=>{if(variants.value){get("program").value=variants.value;get("program").oninput();}};
      get("paths").append(variants);
    }
    if(["llama","whisper","vllm"].includes(current)){
      pathField("model",current==="whisper"?"Модель · BIN":current==="llama"?"Модель · GGUF":"Модель · config.json или GGUF",Object.keys(inventory.models).filter(p=>runtimeAccepts(current,p)));
    }
    if(current==="comfy")pathField("script","Точка входа · main.py",inventory.scripts);
    numeric("port","Порт",1024,65535);
    if(["llama","vllm","ollama"].includes(current))numeric("context","Контекст",512,262144);
    if(current==="llama")numeric("layers","Слоёв GPU",0,999);
    if(current==="vllm")numeric("gpu","Доля GPU, %",10,95);
    if(current==="whisper")numeric("layers","GPU (0 / 1)",0,1);
    if(["whisper","llama"].includes(current))numeric("threads","Потоков CPU",1,64);
  }
  function draw(){
    get("name").textContent=runtimeDefinitions[current][0];
    get("hint").textContent=runtimeDefinitions[current][3];
    controls();
    update();
    library();
  }
  function update(){
    if(!inventory)return;
    for(const kind of kinds){
      const button=get("list").querySelector('[data-kind="'+kind+'"]');
      const s=state[kind], owned=!!s?.spec, up=s?.listening && (owned||s.port===specs[kind].port);
      button.setAttribute("aria-pressed",String(kind===current));
      button.dataset.up=up?"yes":"no";
      button.querySelector("small").textContent=owned?(up?"Запущен":"Запускается…"):up?"Порт занят":s?.error?"Ошибка":inventory.programs[kind]?.length?"Найден":specs[kind].program?"Путь указан":"Укажите путь";
      button.disabled=busy;
    }
    const live=state[current],config=specs[current],running=!!live?.spec;
    const occupied=live?.listening && (running||live.port===config.port);
    get("live").textContent=running?"Порт "+live.port+(live.pid?" · PID "+live.pid:""):occupied?"Порт "+live.port+" занят другим процессом":"";
    get("start").hidden=running;
    get("start").disabled=busy||occupied||!config.program;
    for(const name of ["stop","restart"]){get(name).hidden=!running;get(name).disabled=busy;}
    get("link").disabled=busy;
    get("refresh").disabled=busy;
    get("options").disabled=busy;
    get("paths").querySelectorAll("input,button,select").forEach(f=>f.disabled=busy);
    get("failure").hidden=!live?.error;
    get("failure").querySelector("pre").textContent=live?.error||"";
    const memory=[];
    if(config.model && inventory.models[config.model] && !/config\.json$/i.test(config.model))memory.push("На диске · "+runtimeSize(inventory.models[config.model]));
    if(running && live.pid)memory.push("VRAM процесса · "+runtimeSize(live.vram));
    if(running && JSON.stringify(runtimeConfig(current,inventory,live.spec))!==JSON.stringify(config))memory.push("Изменения вступят в силу после перезапуска");
    get("footprint").textContent=memory.join("   •   ");
  }
  function library(){
    if(!inventory)return;
    const q=get("filter").value.trim().toLowerCase();
    const rows=get("files");rows.replaceChildren();
    function add(name,detail,label,fn){
      if(!name.toLowerCase().includes(q))return;
      const row=node("div","runtime-file"),body=node("div");
      body.append(node("strong","",name.split(/[\\/]/).pop()),node("p","",detail));
      row.title=name;row.append(body);
      if(fn)row.append(settingsButton(label,fn));
      rows.append(row);
    }
    for(const m of state.ollama?.models||[]){
      if(typeof m.name==="string")add(m.name,"Ollama · "+runtimeSize(m.size)+(m.vram!=null?" · VRAM "+runtimeSize(m.vram):" · не загружена"),"Выбрать",()=>link("ollama",m.name));
    }
    for(const [path,size] of Object.entries(inventory.models)){
      const kind=runtimeAccepts(current,path)?current:kinds.find(k=>runtimeAccepts(k,path));
      const active=Object.values(state).find(s=>s.spec?.model===path);
      const note=path.endsWith("config.json")?"Конфигурация":runtimeSize(size);
      add(path,note+(active?" · VRAM процесса "+runtimeSize(active.vram):"")+" · "+path.slice(0,Math.max(path.lastIndexOf("\\"),path.lastIndexOf("/"))),kind?runtimeDefinitions[kind][0]:"",kind?()=>{
        if(busy)return;
        specs[kind].model=path;save();choose(kind);get("name").scrollIntoView({block:"center"});
      }:null);
    }
    if(!rows.childElementCount)rows.append(node("p","","Нет совпадений. Для нестандартной папки выберите модель через «Обзор…»."));
  }
  function gpu(){
    const box=get("gpu");box.replaceChildren();
    for(const card of hardware?.gpus||[]){
      const row=node("div");
      row.append(node("strong","",card.name));
      if(card.memory){
        const [used,total]=card.memory;
        const bar=node("progress");bar.max=total;bar.value=used;
        bar.setAttribute("aria-label","Использование видеопамяти");
        row.append(bar,node("span","","VRAM · "+runtimeSize(used*1048576)+" из "+runtimeSize(total*1048576)));
      }
      box.append(row);
    }
    if(!box.childElementCount)box.append(node("p","","Показания GPU недоступны."));
  }
  async function refresh(){
    if(checking || busy || !inventory || byId("servers").hidden)return;
    checking=true;
    try{
      const ports=Object.fromEntries(kinds.map(k=>[k,Number.isInteger(specs[k].port)&&specs[k].port>=1024&&specs[k].port<=65535?specs[k].port:0]));
      state=await settingInvoke("runtime_status",{ports});
      update();library();
      hardware=await settingInvoke("resource_snapshot");
      gpu();
    }catch(e){message(String(e),true);}
    finally{checking=false;}
  }
  async function discover(){
    if(busy)return;
    busy=true;get("refresh").disabled=true;
    try{
      let stored={};
      try{stored=JSON.parse(localStorage.getItem(key))||{};}catch{}
      inventory=await settingInvoke("runtime_inventory");
      for(const kind of kinds)specs[kind]=runtimeConfig(kind,inventory,stored[kind]);
      get("summary").textContent="Найдено сервисов · "+Object.keys(inventory.programs).length+" из 6   /   Файлов моделей · "+Object.keys(inventory.models).length;
      message("");draw();
    }catch(e){message(String(e),true);get("summary").textContent="Не удалось завершить поиск";}
    finally{busy=false;get("refresh").disabled=false;update();}
    await refresh();
  }
  function link(kind,model=""){
    if(!inventory||busy)return;
    const port=state[kind]?.spec?.port??specs[kind].port;
    if(!Number.isInteger(port)||port<1024||port>65535)return message("Проверьте порт.",true);
    const base="http://127.0.0.1:"+port;
    const tab=kind==="comfy"?"images":kind==="whisper"?"speech":"models";
    if(tab==="models" && !byId("models").configureServer)return message("Подождите загрузки профилей.",true);
    if(tab!=="models"){
      const field=kind==="comfy"?comfy:whisper;
      if(field.disabled)return message("Дождитесь завершения текущего запроса.",true);
      field.value=base;field.oninput();address(field);
    }else{
      byId("models").configureServer(modelServices.findIndex(s=>s[2]===kind),base+"/v1",model);
    }
    document.querySelector('[data-target="'+tab+'"]').click();
    window.scrollTo(0,0);
  }
  async function manage(action){
    if(busy||!inventory)return;
    const spec={...specs[current]};
    if(action!=="stop" && ![...get("options").querySelectorAll("input")].every(f=>f.reportValidity()))return;
    const name=runtimeDefinitions[current][0];
    const label=get(action).textContent;
    const info=action==="stop"?"Открытые запросы прервутся.":spec.program+"\n"+(spec.model||spec.script||"")+"\n127.0.0.1:"+spec.port+"\nЗапускайте только доверенные программы и модели."+(action==="restart"?" Открытые запросы прервутся.":"");
    if(!await confirmChatAction(label+" "+name+"?",info,label))return;
    busy=true;update();message("Выполняю команду…");
    try{
      await settingInvoke("runtime_manage",{action,spec:action==="stop"?state[current].spec:spec});
      save();
      message(action==="stop"?"Сервер остановлен.":"Процесс запущен. После загрузки модели проверьте подключение.");
    }catch(e){message(String(e),true);}
    finally{busy=false;update();await refresh();}
  }
  for(const kind of kinds){
    const button=settingsButton("",()=>choose(kind));
    button.dataset.kind=kind;
    button.append(node("strong","",runtimeDefinitions[kind][0]),node("small","","…"));
    get("list").append(button);
  }
  get("link").onclick=()=>link(current);
  get("filter").oninput=library;
  get("refresh").onclick=discover;
  for(const action of ["start","restart","stop"])get(action).onclick=()=>manage(action);
  document.querySelector("[data-target=servers]").addEventListener("click",()=>inventory?refresh():discover());
  setInterval(()=>{if(!document.hidden)refresh();},4000);
}
if(typeof document!=="undefined")installRuntimeManager();
