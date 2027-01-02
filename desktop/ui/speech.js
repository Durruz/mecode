"use strict";
// Dictation for every agent: the text goes to the draft and is never sent on its own.

const speechModels={
  small:[tr("Быстрая"),tr("Подходит большинству компьютеров.")],
  turbo:[tr("Точная"),tr("Лучше разбирает имена, термины и шум. Если процессор слабый или занят, ждать дольше.")]
};
const speechLanguages={ru:tr("Русский"),en:tr("Английский"),uk:tr("Украинский"),de:tr("Немецкий"),es:tr("Испанский"),fr:tr("Французский"),auto:tr("Определять автоматически")};
function speechSize(bytes){return Math.max(1,Math.round(bytes/1e6)).toLocaleString(uiLocale)+tr(" МБ");}
// The preferred model if it is on disk, otherwise any downloaded one.
function chooseSpeechModel(status,preferred){
  const ready=status.models.filter(m=>m.installed).map(m=>m.id);
  return ready.includes(preferred)?preferred:ready[0]||null;
}
function speechDownloadSize(status,id){
  const model=status.models.find(m=>m.id===id);
  return model.bytes-Math.min(model.partial,model.bytes)+status.engine_bytes;
}
function speechProgress(job){
  const percent=job.total?Math.min(100,Math.floor(job.done/job.total*100)):0;
  return {percent,text:percent===100?tr("Проверка файла…"):percent+"% · "+speechSize(job.done)+tr(" из ")+speechSize(job.total)};
}

function speechInput(id){
  return {audio:id?{deviceId:{exact:id}}:true};
}

function speechMeter(stream,bar,signal){
  if(typeof AudioContext==="undefined")return;
  let ctx,frame,quietSince=performance.now(),silent=false;
  const close=()=>{
    cancelAnimationFrame(frame);
    bar.hidden=true;
    bar.style.removeProperty("--level");
    ctx?.close().catch(()=>{});
  };
  try{
    ctx=new AudioContext();
    const analyzer=ctx.createAnalyser();
    analyzer.fftSize=1024;
    ctx.createMediaStreamSource(stream).connect(analyzer);
    ctx.resume().catch(()=>{});
    const samples=new Float32Array(analyzer.fftSize);
    bar.hidden=false;
    const tick=now=>{
      analyzer.getFloatTimeDomainData(samples);
      let energy=0;
      for(const sample of samples)energy+=sample*sample;
      const rms=Math.sqrt(energy/samples.length);
      bar.style.setProperty("--level",Math.min(100,Math.sqrt(rms)*230)+"%");
      if(rms>0.004)quietSince=now;
      const quiet=now-quietSince>5000;
      if(quiet!==silent){silent=quiet;signal(quiet);}
      frame=requestAnimationFrame(tick);
    };
    frame=requestAnimationFrame(tick);
    return close;
  }catch{close();}
}

function installSpeech(){
  const main={
    room:()=>activeId,input:draft,button:$("voice-input"),note:$("voice-note"),meter:$("voice-meter"),
    cancel:$("voice-cancel"),change:$("voice-switch"),error:$("inline-error")
  };
  const panes=new WeakMap();
  const dialog=$("speech-dialog"),list=$("speech-models"),language=$("speech-language");
  const preferred=()=>localStorage.getItem("mecode.speech.model")||"small";
  const linuxSpeech=globalThis.MECODE_OS==="linux";
  if(linuxSpeech){
    for(const id of ["speech-claude-use","speech-windows-use"]) $(id).closest(".speech-model").hidden=true;
  }
  const claudeVoice=()=>!linuxSpeech&&localStorage.getItem("mecode.speech.provider")==="claude-quick-write";
  const codexVoice=()=>localStorage.getItem("mecode.speech.provider")==="codex-rtc";
  const windowsVoice=()=>!linuxSpeech&&localStorage.getItem("mecode.speech.provider")==="windows";
  const online=()=>localStorage.getItem("mecode.speech.provider")==="openai";
  const spoken=()=>localStorage.getItem("mecode.local.language")||"ru";
  let session=null,status=null,polling=0,installing=false,settingsTarget=null;

  const device=$("speech-device"),signal=$("speech-signal");
  const deviceKey="mecode.speech.device";
  let preview=null,revision=0;
  function endPreview(){
    revision++;
    preview?.meter?.();
    preview?.stream.getTracks().forEach(t=>t.stop());
    preview=null;
  }
  async function checkInput(){
    endPreview();
    if(!dialog.open)return;
    const token=revision;
    const id=localStorage.getItem(deviceKey)||"";
    signal.textContent=tr("Проверяем микрофон…");
    try{
      const stream=await navigator.mediaDevices.getUserMedia(speechInput(id));
      if(token!==revision||!dialog.open){stream.getTracks().forEach(t=>t.stop());return;}
      preview={stream};
      const ready=tr("Говорите, чтобы проверить уровень звука.");
      signal.textContent=ready;
      preview.meter=speechMeter(stream,$("speech-meter"),quiet=>{
        signal.textContent=quiet?tr("Почти не слышно. Проверьте микрофон и громкость."):ready;
      });
      if(!preview.meter)signal.textContent=tr("Микрофон подключён. Индикатор недоступен.");
    }catch(e){
      if(token!==revision)return;
      signal.textContent=["OverconstrainedError","NotFoundError"].includes(e.name)
        ?tr("Микрофон недоступен. Выберите другое устройство.")
        :tr("Не удалось открыть микрофон. Проверьте разрешения системы.");
    }
    const devices=await navigator.mediaDevices?.enumerateDevices().catch(()=>[])||[];
    if(token!==revision||!dialog.open)return;
    device.replaceChildren(new Option(tr("По умолчанию"),""));
    for(const input of devices.filter(d=>d.kind==="audioinput"&&d.deviceId&&d.deviceId!=="default")){
      device.append(new Option(input.label||tr("Микрофон ")+device.length,input.deviceId));
    }
    if(id&&![...device.options].some(o=>o.value===id))device.append(new Option(tr("Выбранный микрофон недоступен"),id));
    device.value=id;
  }
  device.onchange=()=>{localStorage.setItem(deviceKey,device.value);void checkInput();};
  window.addEventListener("pagehide",endPreview);
  if(typeof navigator!=="undefined")navigator.mediaDevices?.addEventListener?.("devicechange",()=>{if(dialog.open)void checkInput();});

  function show({note,cancel,change},message,canCancel=false,canChange=false){
    note.hidden=!message;
    note.querySelector("span").textContent=message;
    cancel.hidden=!canCancel;
    change.hidden=!canChange;
  }
  const current=({view,room})=>view.room()===room&&view.input.isConnected!==false;
  const usable=target=>current(target)&&target.view.input.checkVisibility?.({visibilityProperty:true})!==false
    &&!target.view.input.disabled&&canAttachFiles(target.room);
  const available=s=>s===session&&usable(s);
  function report(target,error){
    if(current(target))showError(target.view.error.id,error);
  }
  function insert({view:{input}},text){
    input.value+=(input.value&&!/\s$/.test(input.value)?" ":"")+text;
    input.dispatchEvent(new Event("input",{bubbles:true}));
    input.focus();
  }
  function finish(s){
    const {button,label}=s.view;
    clearTimeout(s.timer);
    clearTimeout(s.flush);
    if(s.pc){s.pc.close();s.pc=null;}
    s.meter?.();s.meter=null;
    if(s.recorder?.state==="recording")s.recorder.stop();
    s.stream?.getTracks().forEach(track=>track.stop());
    button.setAttribute("aria-pressed","false");
    button.title=label;
  }
  function discard(){
    const s=session;
    if(!s)return;
    session=null;
    if(s.working && s.model && s.model!=="openai")settingInvoke("speech_cancel",{download:false}).catch(()=>{});
    finish(s);show(s.view,"");s.view.button.disabled=false;
  }
  window.addEventListener("pagehide",discard);

  async function startCodexVoice(s){
    const {view}=s,{button,meter}=view;
    const pc=s.pc=new RTCPeerConnection();
    const track=s.stream.getAudioTracks()[0];
    track.enabled=false;
    pc.addTrack(track,s.stream);
    const channel=pc.createDataChannel("oai-events");
    const seen=new Set();
    s.transcript="";
    show(view,tr("Подключаем Codex Voice…"),true);
    function done(error){
      if(session!==s)return;
      const text=s.transcript.trim();
      const receive=available(s)&&text;
      discard();
      if(receive)insert(s,text);
      if(error||!text)report(s,Error(error||tr("Речь не распознана.")));
    }
    function stop(){
      if(session!==s||s.stopping)return;
      s.stopping=true;
      track.enabled=false;
      track.stop();
      s.meter?.();s.meter=null;
      button.disabled=true;
      show(view,tr("Завершаем диктовку…"),true);
      s.flush=setTimeout(()=>done(),2300);
    }
    s.stopVoice=stop;
    const lost=()=>done(tr("Голосовая связь с Codex прервалась."));
    channel.onclose=()=>{if(session===s) s.stopping?done():lost();};
    pc.onconnectionstatechange=()=>{if(pc.connectionState==="failed")lost();};
    channel.onmessage=async event=>{
      if(session!==s)return;
      let msg;
      try{msg=JSON.parse(event.data);}catch{return;}
      if(msg.type==="error"){lost();return;}
      if(msg.type==="session.started"&&!s.ready&&!s.stopping){
        if(!available(s)){discard();return;}
        s.ready=true;clearTimeout(s.timer);
        // Let the audio path stabilize while the outbound track still sends silence.
        await new Promise(resolve=>setTimeout(resolve,1600));
        if(session!==s||s.stopping)return;
        if(!available(s)){discard();return;}
        track.enabled=true;
        const hint=tr("Говорите · нажмите микрофон для завершения");
        show(view,hint,true);
        button.disabled=false;button.title=tr("Остановить диктовку");
        button.setAttribute("aria-pressed","true");
        s.meter=speechMeter(s.stream,meter,quiet=>{
          if(session===s&&!s.stopping)show(view,quiet?tr("Почти не слышно. Проверьте микрофон."):s.transcript.slice(-95)||hint,true);
        });
        s.timer=setTimeout(stop,599000);
      }
      // Never insert the voice assistant's replies into the user's draft.
      if(msg.type!=="input_transcript.added"||typeof msg.item?.text!=="string")return;
      if(msg.item.id&&seen.has(msg.item.id))return;
      if(msg.item.id)seen.add(msg.item.id);
      s.transcript+=msg.item.text;
      if(!s.stopping)show(view,s.transcript.slice(-95),true);
      else{clearTimeout(s.flush);s.flush=setTimeout(()=>done(),1500);}
    };
    s.timer=setTimeout(()=>done(tr("Codex Voice не подключился. Проверьте вход ChatGPT и сеть.")),55000);
    const offer=await pc.createOffer();
    await pc.setLocalDescription(offer);
    if(session!==s)return;
    const answer=await settingInvoke("speech_codex_offer",{room:s.room,offer:offer.sdp});
    if(session===s)await pc.setRemoteDescription({type:"answer",sdp:answer});
  }

  async function recognize(s){
    if(session!==s)return;
    const {view}=s,{button}=view;
    finish(s);
    button.disabled=true;
    try{
      if(!available(s))throw Error(tr("Чат изменился. Диктовка отменена."));
      show(view,tr("Подготовка записи…"),true);
      const audio=await prepareSpeech(new Blob(s.chunks,{type:s.recorder.mimeType}));
      if(session!==s)return;
      show(view,s.model==="openai"?tr("OpenAI распознаёт запись…"):tr("Распознаём речь…"),true);
      s.working=true;
      const text=s.model
        ?await settingInvoke("speech_transcribe",{model:s.model,language:s.language,audio})
        :await settingInvoke("whisper_request",{address:s.address,language:s.language,audio});
      if(session!==s)return;
      if(!available(s))throw Error(tr("Чат изменился. Текст в другой чат не вставлен."));
      insert(s,text);show(view,"");
    }catch(e){
      if(session===s){show(view,"");report(s,Error(errorText(e)));}
    }finally{
      if(session===s){session=null;button.disabled=false;}
    }
  }

  let holdingClaude=false,claudeHint,hintTarget=null;
  function clearClaudeHint(){
    if(!hintTarget)return;
    clearTimeout(claudeHint);
    show(hintTarget.view,"");
    hintTarget=null;
  }
  function showClaudeHint(target){
    clearClaudeHint();
    hintTarget=target;
    show(target.view,tr("Claude Desktop · удерживайте микрофон или правый Ctrl, пока говорите."),false,true);
    claudeHint=setTimeout(clearClaudeHint,12000);
  }
  // Claude Desktop не сообщает, включена ли его диктовка. Единственный признак — текст в поле.
  function awaitClaude(target,before){
    const {view}=target;
    hintTarget=target;
    show(view,tr("Ждём текст от Claude Desktop…"));
    const until=Date.now()+8000;
    const check=()=>{
      if(hintTarget!==target)return;
      if(!current(target)||view.input.value!==before){clearClaudeHint();return;}
      if(Date.now()<until){claudeHint=setTimeout(check,200);return;}
      show(view,tr("Claude Desktop не вставил текст: в нём не включена диктовка Dictate anywhere или он закрыт."),false,true);
    };
    claudeHint=setTimeout(check,200);
  }
  async function press(target,event){
    const {view,room}=target,{input,button,meter}=view;
    if(claudeVoice()){
      if(!event?.detail&&!holdingClaude&&usable(target)){input.focus();showClaudeHint(target);}
      return;
    }
    if(session?.view===view&&session.room===room){
      if(session.stopVoice){session.stopVoice();return;}
      if(session.recorder?.state==="recording"){button.disabled=true;finish(session);}
      return;
    }
    if(holdingClaude||!usable(target))return;
    if(session)discard();
    clearClaudeHint();
    if(windowsVoice()){
      input.focus();
      if(document.activeElement!==input)return;
      try{await settingInvoke("speech_windows");}
      catch(e){report(target,Error(errorText(e)));}
      return;
    }
    const s=session={...target,chunks:[],language:spoken(),address:localStorage.getItem("mecode.local.whisper-url")||"http://127.0.0.1:8085"};
    button.disabled=true;report(target,null);
    try{
      status=await settingInvoke("speech_status");
      if(!available(s)){if(session===s)discard();return;}
      if(online()&&!status.cloudReady){discard();await openSpeechDialog(target);return;}
      s.model=codexVoice()?"codex-rtc":online()?"openai":chooseSpeechModel(status,preferred());
      if(!s.model){
        // A whisper.cpp server that the user already runs keeps working without a download.
        const running=await settingInvoke("whisper_request",{address:s.address,language:s.language,audio:null}).then(()=>true,()=>false);
        if(session!==s)return;
        if(!running){discard();await openSpeechDialog(target);return;}
      }
      if(!available(s)){if(session===s)discard();return;}
      try{s.stream=await navigator.mediaDevices.getUserMedia(speechInput(localStorage.getItem(deviceKey)));}
      catch(e){
        throw Error(e.name==="OverconstrainedError"?tr("Выбранный микрофон недоступен. Нажмите правой кнопкой на микрофон и выберите другой."):e.name==="NotFoundError"?tr("Микрофон не найден. Подключите его и попробуйте снова.")
          :linuxSpeech?tr("Не удалось открыть микрофон. Проверьте разрешения системы."):tr("Нет доступа к микрофону. Разрешите его в Параметрах Windows: Конфиденциальность → Микрофон."));
      }
      if(!available(s)){s.stream.getTracks().forEach(track=>track.stop());if(session===s)discard();return;}
      if(s.model==="codex-rtc"){await startCodexVoice(s);return;}
      s.recorder=voiceRecorder(s.stream);
      s.recorder.ondataavailable=event=>s.chunks.push(event.data);
      s.recorder.onstop=()=>recognize(s);
      s.recorder.onerror=()=>{if(session===s){discard();report(s,Error(tr("Не удалось записать аудио.")));}};
      s.recorder.start();
      const recording=(s.model==="openai"?"OpenAI · ":"")+tr("Идёт запись. Нажмите микрофон ещё раз, чтобы получить текст");
      s.meter=speechMeter(s.stream,meter,quiet=>{
        if(session===s)show(view,quiet?tr("Почти не слышно. Проверьте микрофон. Запись продолжается."):recording,true);
      });
      s.timer=setTimeout(()=>{if(session===s)finish(s);},599000);
      button.disabled=false;
      button.title=tr("Остановить и распознать");
      button.setAttribute("aria-pressed","true");
      show(view,recording,true);
    }catch(e){
      if(session===s){discard();report(s,Error(errorText(e)));}
    }
  }
  setInterval(()=>{
    if(session&&!current(session))discard();
    if(hintTarget&&!current(hintTarget))clearClaudeHint();
  },400);

  // ---- Setup ----
  function message(text,failed=false){
    const el=$("speech-message");
    el.textContent=text;el.hidden=!text;
    el.classList.toggle("failed",failed);
  }
  function draw(){
    const job=status.job;
    const current=online()||windowsVoice()||codexVoice()||claudeVoice()?null:chooseSpeechModel(status,preferred());
    $("speech-windows-state").textContent=windowsVoice()?tr("Выбрано"):"";
    $("speech-windows-off").hidden=!windowsVoice();
    $("speech-codex-state").textContent=codexVoice()?tr("Выбрано"):"";
    $("speech-codex-off").hidden=!codexVoice();
    $("speech-claude-state").textContent=claudeVoice()?tr("Выбрано"):"";
    $("speech-claude-off").hidden=!claudeVoice();
    language.disabled=windowsVoice()||codexVoice()||claudeVoice();
    $("speech-online-state").textContent=online()?(status.cloudReady?tr("Выбрано"):tr("Нужен ключ")):"";
    $("speech-offline-use").hidden=!online();
    $("speech-key").placeholder=status.cloudReady?tr("Ключ задан · введите новый для замены"):tr("API-ключ OpenAI на время работы Mecode");
    list.replaceChildren();
    for(const model of status.models){
      const [name,about]=speechModels[model.id];
      const row=node("div","speech-model"),text=node("div");
      const head=node("strong","",name);
      if(model.id===current)head.append(node("span","speech-current",tr("Используется")));
      text.append(head,node("p","",about+" "+speechSize(model.bytes)+"."));
      const actions=node("div","speech-actions");
      const act=(title,run,primary)=>{
        const b=node("button",primary?"send":"icon-button",title);
        b.type="button";b.disabled=!!job;b.setAttribute("aria-label",title+" · "+name);b.onclick=run;
        actions.append(b);
      };
      if(model.installed){
        if(model.id!==current)act(tr("Выбрать"),async()=>{await disableCloud();localStorage.setItem("mecode.speech.model",model.id);draw();});
        act(tr("Удалить"),()=>remove(model.id));
      }else act((model.partial?tr("Продолжить · "):tr("Скачать · "))+speechSize(speechDownloadSize(status,model.id)),()=>install(model.id),model.id==="small"&&!current);
      row.append(text,actions);list.append(row);
    }
    $("speech-progress").hidden=!job;
    if(job){
      const p=speechProgress(job);
      $("speech-bar").value=p.percent;
      $("speech-progress-text").textContent=speechModels[job.model][0]+": "+p.text;
    }
  }
  async function refresh(){
    try{status=await settingInvoke("speech_status");draw();}
    catch(e){message(errorText(e),true);}
  }
  function poll(){
    clearInterval(polling);
    polling=setInterval(async()=>{
      await refresh();
      if(!status?.job && !installing)clearInterval(polling);
    },500);
  }
  async function install(id){
    if(installing)return;
    const target=settingsTarget;
    installing=true;message("");
    const started=settingInvoke("speech_install",{model:id});
    poll();
    try{
      await started;
      localStorage.setItem("mecode.speech.model",id);
      message(online()||windowsVoice()||codexVoice()||claudeVoice()?tr("Модель скачана. Нажмите «Выбрать» для перехода на неё."):tr("Готово. Нажмите микрофон у поля ввода и говорите."));
    }catch(e){
      const canceled=(e?.message||String(e))==="Отменено",text=errorText(e); // i18n: текст ядра
      message(canceled?tr("Загрузка остановлена. Её можно продолжить позже."):text,!canceled);
      if(!dialog.open&&!canceled&&target)report(target,Error(text));
    }finally{
      installing=false;await refresh();
    }
  }
  async function remove(id){
    try{await settingInvoke("speech_remove",{model:id});message(tr("Модель удалена."));}
    catch(e){message(errorText(e),true);}
    await refresh();
  }
  async function disableCloud(){
    await settingInvoke("speech_cloud_key",{key:""});
    localStorage.removeItem("mecode.speech.provider");
    $("speech-key").value="";
    await refresh();
  }
  $("speech-offline-use").onclick=async()=>{
    try{await disableCloud();$("speech-offline").open=true;message(tr("Облачная диктовка отключена."));}
    catch(e){message(errorText(e),true);}
  };
  $("speech-claude-open").onclick=async()=>{
    try{await settingInvoke("speech_claude_open");}
    catch(e){message(errorText(e),true);}
  };
  $("speech-claude-off").onclick=$("speech-offline-use").onclick;
  $("speech-claude-use").onclick=()=>{
    const target=settingsTarget;
    localStorage.setItem("mecode.speech.provider","claude-quick-write");
    dialog.close();
    if(target&&current(target))target.view.input.focus();
  };
  $("speech-codex-off").onclick=$("speech-offline-use").onclick;
  $("speech-codex-use").onclick=()=>{
    localStorage.setItem("mecode.speech.provider","codex-rtc");
    dialog.close();
  };
  $("speech-windows-off").onclick=$("speech-offline-use").onclick;
  $("speech-windows-use").onclick=()=>{
    localStorage.setItem("mecode.speech.provider","windows");
    dialog.close();
  };
  $("speech-online-use").onclick=async()=>{
    const key=$("speech-key").value.trim();
    if(!key&&!status.cloudReady){message(tr("Введите API-ключ OpenAI. Он хранится в памяти до выхода из Mecode."),true);return;}
    try{
      if(key)await settingInvoke("speech_cloud_key",{key});
      localStorage.setItem("mecode.speech.provider","openai");
      dialog.close();
    }catch(e){message(errorText(e),true);}
  };
  async function openSpeechDialog(target){
    if(session||!current(target))return;
    message("");
    status=await settingInvoke("speech_status");
    if(session||!current(target))return;
    settingsTarget=target;
    $("speech-offline").open=!!status.job||!online()&&!windowsVoice()&&!codexVoice()&&!claudeVoice();
    language.value=spoken();
    draw();
    if(status.job)poll();
    if(!dialog.open)dialog.showModal();
    void checkInput();
  }
  for(const [value,name] of Object.entries(speechLanguages))language.append(new Option(name,value));
  language.onchange=()=>localStorage.setItem("mecode.local.language",language.value);
  $("speech-stop").onclick=()=>settingInvoke("speech_cancel",{download:true}).catch(()=>{});
  $("speech-close").onclick=()=>dialog.close();
  // The download continues in the background, only its display stops.
  dialog.onclose=()=>{
    const view=settingsTarget?.view;
    settingsTarget=null;
    if(view)view.button.title=claudeVoice()?tr("Claude · удерживайте микрофон или правый Ctrl"):view.label;
    endPreview();$("speech-key").value="";if(!installing)clearInterval(polling);
  };

  const targetFor=view=>({view,room:view.room()});
  const settingsFor=target=>openSpeechDialog(target).catch(error=>report(target,error));
  function bind(view){
    const {button,input,cancel,change}=view;
    view.label=button.getAttribute("aria-label");
    cancel.onclick=()=>{if(session?.view===view)discard();};
    button.onclick=event=>press(targetFor(view),event);
    button.oncontextmenu=event=>{event.preventDefault();void settingsFor(targetFor(view));};
    button.onkeydown=event=>{if(event.shiftKey&&event.key==="F10")button.oncontextmenu(event);};
    // Запись в самом Mecode не зависит от других программ.
    change.onclick=async()=>{
      const target=hintTarget?.view===view?hintTarget:targetFor(view);
      clearClaudeHint();
      if(!current(target))return;
      try{
        await disableCloud();
        if(chooseSpeechModel(status,preferred())){await press(target);return;}
        await openSpeechDialog(target);
        message(tr("Осталось скачать модель. После этого диктовка заработает от одного нажатия."));
      }catch(e){report(target,Error(errorText(e)));}
    };
    button.onpointerdown=async event=>{
      const target=targetFor(view);
      if(event.button!==0||!claudeVoice()||session||holdingClaude||!usable(target))return;
      event.preventDefault();
      input.focus();
      if(document.activeElement!==input)return;
      if(event.pointerType!=="mouse"){showClaudeHint(target);return;}
      holdingClaude=true;
      const start=Date.now(),before=input.value;
      let failed=false;
      clearClaudeHint();
      show(view,tr("Claude · удерживайте до конца фразы, затем отпустите"));
      button.setAttribute("aria-pressed","true");
      try{await settingInvoke("speech_claude_hold");}
      catch(e){failed=true;report(target,Error(errorText(e)));}
      finally{
        holdingClaude=false;
        button.setAttribute("aria-pressed","false");
        if(failed||!current(target))show(view,"");
        else if(Date.now()-start<700)showClaudeHint(target);
        else awaitClaude(target,before);
      }
    };
  }
  window.bindPaneSpeech=pane=>{
    if(panes.has(pane))return;
    const view={
      room:()=>pane.id,input:pane.input,button:pane.el("split-voice"),note:pane.el("split-voice-note"),
      meter:pane.el("split-voice-meter"),cancel:pane.el("split-voice-cancel"),
      change:pane.el("split-voice-switch"),error:pane.el("split-error")
    };
    if(!view.button)return;
    panes.set(pane,view);
    bind(view);
  };
  window.openSpeechSettings=place=>settingsFor(targetFor(panes.get(place)||main));
  bind(main);
  if(typeof chatPanes!=="undefined")for(const pane of chatPanes)window.bindPaneSpeech(pane);
}
if(typeof document!=="undefined")installSpeech();
