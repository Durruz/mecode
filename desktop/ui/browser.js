"use strict";

function browserLocal(url) {
  return ["127.0.0.1","localhost"].includes(url.hostname);
}
function browserAddress(input) {
  const raw = String(input).trim();
  if (!raw || raw.length > 2048 || /[\\\0-\x1f]/.test(raw)) throw Error(tr("Проверьте адрес страницы."));
  const text = /^(localhost|127\.0\.0\.1)(?:[:/?#]|$)/i.test(raw) ? "http://"+raw : raw;
  let url;
  try { url = new URL(text); } catch { throw Error(tr("Введите localhost с портом или полный адрес HTTPS.")); }
  if (!/^https?:\/\//i.test(text) || url.username || url.password || ["tauri.localhost","ipc.localhost"].includes(url.hostname)
      || (url.protocol !== "https:" && !(url.protocol === "http:" && browserLocal(url)))) {
    throw Error(tr("Разрешены HTTPS и локальные HTTP-адреса без логина и пароля."));
  }
  return url;
}
function browserHistory() {
  const entries = [];
  let pos = -1;
  return {
    add(href) {
      if (entries[pos] === href) return;
      entries.splice(pos+1,entries.length,href);
      if (entries.length > 60) entries.shift();
      pos = entries.length-1;
    },
    get current() { return entries[pos]; },
    get back() { return pos>0; },
    get forward() { return pos+1<entries.length; },
    move(offset) {
      if (entries[pos+offset]) pos+=offset;
      return entries[pos];
    }
  };
}
function browserHex(value) {
  const rgb = /^rgba?\((\d+),\s*(\d+),\s*(\d+)(?:,\s*[\d.]+)?\)$/.exec(value);
  return rgb ? "#"+rgb.slice(1).map(n=>Number(n).toString(16).padStart(2,"0")).join("") : "#000000";
}
function browserSelector(value) {
  return typeof value === "string" && value.length <= 512 &&
    /^(?:#[\w-]+|[a-z][\w-]*(?::nth-of-type\(\d+\))?)(?: > [a-z][\w-]*(?::nth-of-type\(\d+\))?)*$/i.test(value);
}
function browserDraft(url,selector,css,width) {
  if (!browserSelector(selector) || !browserLocal(url)) throw Error(tr("Выберите элемент локальной страницы."));
  const lines = Object.entries(css).map(([name,value])=> "  "+name+": "+value+";");
  const place = url.origin+url.pathname;
  const target = width ? tr(" при ширине ")+width+" px" : "";
  return [tr("Страница ")+place+target, tr("Элемент ")+selector,
    lines.length ? tr("Перенеси примеренные стили в исходный код проекта и проверь результат.\n")+selector+" {\n"+lines.join("\n")+"\n}" : tr("Что изменить в этом элементе?")].join("\n");
}

function projectBrowser(room) {
  const root = node("section","project-browser");
  const history = browserHistory();
  let channel, timeout, picking = false, selection = "", changes = {}, stopped = false;
  const bar = node("div","browser-nav"), tools=node("div","browser-tools");
  const status=node("p","browser-status"), editor=node("div","browser-editor");
  status.setAttribute("role","status");
  const viewport=node("div","preview-viewport");
  const frame=node("iframe","preview-frame");
  frame.setAttribute("sandbox","allow-scripts allow-same-origin allow-forms");
  frame.referrerPolicy="no-referrer";
  frame.title=tr("Страница проекта");
  frame.hidden=viewport.hidden=editor.hidden=true;
  viewport.append(frame);
  const address=node("input","bb-input browser-address");
  address.placeholder=tr("localhost:3000 или https://…");
  address.setAttribute("aria-label",tr("Адрес страницы"));
  address.spellcheck=false;
  address.autocomplete="off";
  const button=(label,title,fn)=>{
    const el=settingsButton(label,fn,"bb-button");
    el.title=title;
    el.setAttribute("aria-label",title);
    return el;
  };
  const iconButton=(icon,title,fn)=>{
    const el=button("",title,fn);
    el.append(inspectorGlyph(icon));
    return el;
  };
  const back=iconButton("back",tr("Назад"),()=>navigate(history.move(-1)));
  const forward=iconButton("forward",tr("Вперёд"),()=>navigate(history.move(1)));
  const reload=iconButton("reload",tr("Обновить страницу"),()=>navigate(history.current));
  const go=button(tr("Открыть"),tr("Открыть страницу"),()=>navigate(address.value));
  address.onkeydown=e=>{
    if(e.key==="Enter") { e.preventDefault(); go.click(); }
    if(e.key==="Escape") address.value=history.current||"";
  };
  const width=settingsSelect([["",tr("По ширине")],["390",tr("Телефон · 390")],["768",tr("Планшет · 768")],["1280",tr("Ноутбук · 1280")]],"");
  width.setAttribute("aria-label",tr("Ширина предпросмотра"));
  const widthKey="mecode.browser.width."+room.id;
  const savedWidth=localStorage.getItem(widthKey);
  if(["390","768","1280"].includes(savedWidth)) width.value=savedWidth;
  function fit() { frame.style.width=width.value ? width.value+"px" : "100%"; }
  fit();
  width.onchange=()=>{ fit(); localStorage.setItem(widthKey,width.value); };
  const pick=button(tr("Выбрать элемент"),tr("Выбрать элемент"),()=>{
    if(picking) { reset(); return; }
    reset();
    picking=true;
    pick.textContent=tr("Отменить выбор");
    pick.setAttribute("aria-pressed","true");
    status.textContent=tr("Нажмите на элемент страницы. Esc отменяет выбор.");
    channel?.postMessage({type:"pick"});
  });
  const external=iconButton("external",tr("Открыть в системном браузере"),async()=>{
    try {
      const url=browserAddress(history.current);
      await settingInvoke(browserLocal(url)?"preview_open":"settings_open_url",{url:url.href});
    } catch (e) { status.textContent=errorText(e); }
  });
  const close=iconButton("close",tr("Закрыть страницу"),()=>unload());
  bar.append(address,go);
  tools.append(back,forward,reload,width,external,close);
  const action=node("div","browser-action");
  action.append(pick,status);
  const empty=node("div","browser-empty");
  empty.append(node("strong","",tr("Откройте страницу проекта")),node("p","ins-help",tr("Введите адрес работающего сайта или запустите сервер ниже. Выбор элементов доступен на localhost и 127.0.0.1.")));
  root.append(bar,tools,empty,action,viewport,editor);
  function sync() {
    back.disabled=!history.back;
    forward.disabled=!history.forward;
    external.disabled=reload.disabled=!history.current;
    close.disabled=frame.hidden;
    tools.hidden=!history.current;
    empty.hidden=!frame.hidden;
    pick.hidden=frame.hidden;
    pick.disabled=!channel || !browserLocal(browserAddress(history.current));
  }
  function reset() {
    channel?.postMessage({type:"reset"});
    picking=false;
    selection="";
    changes={};
    editor.hidden=true;
    editor.replaceChildren();
    pick.textContent=tr("Выбрать элемент");
    pick.setAttribute("aria-pressed","false");
    status.textContent="";
  }
  function disconnect() {
    clearTimeout(timeout);
    reset();
    channel?.close();
    channel=null;
  }
  function unload() {
    disconnect();
    frame.hidden=viewport.hidden=true;
    frame.removeAttribute("src");
    sync();
  }
  let attempts=0;
  function navigate(text, retries=0) {
    if(stopped) return;
    attempts=retries;
    let url;
    try { url=browserAddress(text); }
    catch (e) { status.textContent=errorText(e); return; }
    disconnect();
    history.add(url.href);
    address.value=url.href;
    frame.hidden=viewport.hidden=false;
    status.textContent=tr("Открываю страницу…");
    frame.src=url.href;
    sync();
    timeout=setTimeout(noResponse,10000);
  }
  function noResponse() {
    if(attempts>0 && !frame.hidden && !stopped && browserLocal(browserAddress(history.current))) {
      navigate(history.current,attempts-1);
      status.textContent=tr("Ожидаю запуска локального сервера…");
      return;
    }
    status.textContent=tr("Страница не ответила или запретила показ в окне. Обновите её или откройте через ↗.");
  }
  frame.onload=()=>{
    if (stopped || frame.hidden || !history.current) return;
    disconnect();
    sync();
    const bridge=new MessageChannel();
    const origin=browserAddress(history.current).origin;
    const port=channel=bridge.port1;
    timeout=setTimeout(noResponse,2500);
    port.onmessage=({data})=>{
      if (!data || stopped || port!==channel || !root.isConnected || toolRoom()!==room.id) return;
      if(data.type==="page") {
        let url;
        try { url=browserAddress(data.url); } catch { return; }
        if(url.origin!==origin) return;
        clearTimeout(timeout);
        attempts=0;
        reset();
        history.add(url.href);
        address.value=url.href;
        sync();
        if (!browserLocal(url)) status.textContent=tr("Внешняя страница · только просмотр");
      } else if(data.type==="element" && picking && browserSelector(data.selector)) {
        resetEditor(data);
      } else if(data.type==="ambiguous" || (data.type==="element" && picking)) {
        reset();
        status.textContent=tr("Не удалось однозначно определить элемент. Выберите его контейнер.");
      } else if(data.type==="cancel" || data.type==="lost") {
        reset();
        if(data.type==="lost") status.textContent=tr("Страница изменилась. Выберите элемент заново.");
      }
    };
    frame.contentWindow.postMessage("mecode-browser-connect",origin,[bridge.port2]);
  };
  function resetEditor(info) {
    picking=false;
    pick.textContent=tr("Выбрать другой");
    pick.setAttribute("aria-pressed","false");
    selection=info.selector;
    const px=n=>Number.isSafeInteger(n)&&n>=0&&n<=100000 ? n : "—";
    status.textContent=px(info.width)+" × "+px(info.height)+" px";
    const grid=node("div","browser-fields");
    const fields=[
      ["color",tr("Текст")],["background-color",tr("Фон")],
      ["font-size",tr("Шрифт, px"),1],["border-radius",tr("Радиус, px"),0]
    ];
    const preview=node("pre","browser-css");
    preview.hidden=true;
    const note=node("p","ins-help",tr("Правки видны только здесь до сброса или перезагрузки."));
    for(const [key,label,min] of fields) {
      const field=node("input","bb-input");
      const value=typeof info.styles?.[key]==="string" ? info.styles[key].slice(0,60) : "";
      if(min===undefined) {
        field.type="color";
        field.value=browserHex(value);
      } else {
        field.type="number";field.min=min;field.max=999;
        field.value=String(Math.round(parseFloat(value)||0));
      }
      field.oninput=()=>{
        if(!field.checkValidity() || !field.value) return;
        const css=min===undefined ? field.value : Number(field.value)+"px";
        changes[key]=css;
        preview.hidden=false;
        preview.textContent=Object.entries(changes).map(([k,v])=>k+": "+v+";").join("\n");
        channel?.postMessage({type:"style",key,value:css});
        note.textContent=tr`Примерено · ${Object.keys(changes).length}. Файлы проекта не изменены.`;
      };
      field.dataset.css=key;
      grid.append(settingsField(label,field));
    }
    const actions=node("div","browser-buttons");
    let lastDraft=null;
    const add=button(tr("В черновик"),tr("Добавить в черновик чата"),()=>{
      // На доске у каждого окна своё поле ввода.
      const field=room.id===activeId ? draft : paneFor(room.id)?.input;
      if(toolRoom()!==room.id || !field || !selection) return;
      const text=browserDraft(browserAddress(history.current),selection,changes,width.value);
      if(lastDraft===text && field.value.endsWith(text)) {
        note.textContent=tr("Эти изменения уже есть в черновике.");
        return;
      }
      lastDraft=text;
      field.value=[field.value,text].filter(Boolean).join("\n\n");
      field.dispatchEvent(new Event("input",{bubbles:true}));
      if(narrowInspector.matches) setPanelVisibility($("inspector"),false);
      field.focus();
      field.setSelectionRange(field.value.length,field.value.length);
      note.textContent=tr("Добавлено в черновик. Проверьте текст перед отправкой.");
    });
    add.classList.add("ins-primary");
    actions.append(button(tr("Сбросить"),tr("Сбросить стили и выбор"),reset),add);
    editor.replaceChildren(node("code","browser-selector",selection),grid,preview,note,actions);
    editor.hidden=false;
    editor.scrollIntoView({block:"nearest"});
  }
  sync();
  return {root, navigate, get current(){return frame.hidden ? null : history.current;},
    unload, dispose(){stopped=true;unload();}};
}
