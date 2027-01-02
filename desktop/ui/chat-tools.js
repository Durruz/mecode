"use strict";

// Только текст и только профиль этого окна. File, абсолютные пути вложений и авторизация не сериализуются.
const draftPrefix = "mecode.draft.v1.";
const draftSwitch = "mecode.keepDrafts";
function textDrafts(prefix = draftPrefix) {
  const data = new Map();
  const timers = new Map();
  const key = (id) => prefix + (id || "home");
  let enabled = false;
  try {
    enabled = localStorage.getItem(draftSwitch) !== "off";
    if (enabled) {
      for (let i = 0; i < localStorage.length; i++) {
        const name = localStorage.key(i);
        if (!name?.startsWith(prefix)) continue;
        const id = name.slice(prefix.length);
        const value = localStorage.getItem(name);
        if (value) data.set(id === "home" ? null : id, value);
      }
    }
  } catch { enabled = false; }
  function flush(id) {
    clearTimeout(timers.get(id));
    timers.delete(id);
    try {
      const text = data.get(id);
      if (enabled && text?.trim()) localStorage.setItem(key(id), text);
      else localStorage.removeItem(key(id));
    } catch {
      if (enabled) showError("inline-error", tr("Не удалось сохранить черновик на диске. Он доступен до закрытия окна."));
    }
  }
  function flushAll() { for (const id of timers.keys()) flush(id); }
  window.addEventListener("pagehide", flushAll);
  document.addEventListener("visibilitychange", () => { if (document.hidden) flushAll(); });
  function mark(id) {
    if (!id || prefix !== draftPrefix) return;
    const badge = document.querySelector(`.room-button[data-room="${CSS.escape(id)}"] .room-draft`);
    if (badge) badge.hidden = !hasRoomDraft(id);
  }
  return {
    get enabled() { return enabled; },
    keys: () => data.keys(),
    beforeUpdate() {
      if (!enabled && [...data.values()].some(value => value.trim())) {
        throw new Error(tr("Сохраните черновики или включите их сохранение перед обновлением"));
      }
      flushAll();
      if (enabled) for (const [id, value] of data) {
        if (value.trim() && localStorage.getItem(key(id)) !== value) {
          throw new Error(tr("Не удалось сохранить черновик. Обновление отложено."));
        }
      }
    },
    remember(value) {
      try { localStorage.setItem(draftSwitch, value ? "on" : "off"); }
      catch { showError("settings-error", tr("Локальное хранилище недоступно.")); return; }
      enabled = value;
      for (const id of data.keys()) flush(id);
    },
    get: (id) => data.get(id),
    has: (id) => data.has(id),
    set(id, text) {
      if (!text) { this.delete(id); return; }
      const changed = Boolean(data.get(id)?.trim()) !== Boolean(text.trim());
      data.set(id, text);
      if (enabled) {
        clearTimeout(timers.get(id));
        timers.set(id, setTimeout(() => flush(id), 280));
      }
      if (changed) mark(id);
    },
    delete(id) { data.delete(id); flush(id); mark(id); },
    mark,
  };
}

function rememberDraftsRow() {
  const control = node("input", "bb-switch");
  control.type = "checkbox";
  control.checked = drafts.enabled;
  control.setAttribute("role", "switch");
  control.setAttribute("aria-label", tr("Сохранять черновики"));
  control.addEventListener("change", () => {
    drafts.remember(control.checked);
    workspaceReviewNotes.remember(drafts.enabled);
    control.checked = drafts.enabled;
  });
  return bbRow(tr("Сохранять черновики"), tr("Только текст, локально на этом устройстве. Отключение стирает сохранённые копии, но не текущий текст в окне."), control);
}

// Явный ответ, в том числе при Escape: window.confirm в Tauri может вернуть Promise.
function confirmChatAction(title, text, label) {
  return new Promise((resolve) => {
    const dialog = node("dialog", "chat-confirm");
    dialog.setAttribute("aria-label", title);
    const actions = node("div", "chat-confirm-actions");
    const cancel = node("button", "chat-tool", tr("Отмена"));
    const accept = node("button", "send", label);
    cancel.type = accept.type = "button";
    cancel.addEventListener("click", () => dialog.close());
    accept.addEventListener("click", () => dialog.close("accept"));
    dialog.addEventListener("close", () => {
      dialog.remove();
      resolve(dialog.returnValue === "accept");
    }, { once: true });
    actions.append(cancel, accept);
    dialog.append(node("strong", "", title), node("p", "", text), actions);
    document.body.append(dialog);
    dialog.showModal();
    cancel.focus();
  });
}

// Небольшое меню у кнопки. items: {label, run, hint, danger, disabled}, пустые пропускаются.
function popMenu(trigger, items) {
  const menu = node("div", "pop-menu"), list = items.filter(Boolean);
  menu.setAttribute("popover", "auto");
  menu.setAttribute("role", "menu");
  for (const { label, run, hint, danger, disabled } of list) {
    const item = node("button", danger ? "is-danger" : "", label);
    item.type = "button";
    item.setAttribute("role", "menuitem");
    item.disabled = Boolean(disabled);
    if (hint) item.title = hint;
    item.addEventListener("click", () => { menu.hidePopover(); trigger.focus({ preventScroll: true }); void run(); });
    menu.append(item);
  }
  menu.addEventListener("keydown", (event) => {
    const open = [...menu.querySelectorAll("button:enabled")], at = open.indexOf(document.activeElement);
    const next = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: open.length - 1 }[event.key];
    if (event.key === "Escape") event.stopPropagation();
    if (next === undefined) return;
    event.preventDefault();
    open[(next + open.length) % open.length].focus();
  });
  menu.addEventListener("toggle", (event) => {
    if (event.newState !== "closed") return;
    trigger.style.anchorName = "";
    trigger.setAttribute("aria-expanded", "false");
    menu.remove();
  });
  trigger.style.anchorName = "--pop-menu";
  trigger.setAttribute("aria-haspopup", "menu");
  trigger.setAttribute("aria-expanded", "true");
  (trigger.closest("dialog") || document.body).append(menu);
  menu.showPopover();
  menu.querySelector("button:enabled")?.focus({ preventScroll: true });
}

function messageTool(label, title, action, roomId = activeId) {
  const button = node("button", "chat-tool", label);
  button.type = "button";
  button.title = title;
  button.setAttribute("aria-label", title);
  button.addEventListener("click", async () => {
    button.disabled = true;
    try { await action(button); }
    catch (error) { showChatError(roomId, error); }
    finally { button.disabled = false; }
  });
  return button;
}

function chatAction(icon, title, action, roomId) {
  const button = messageTool(undefined, title, action, roomId);
  button.dataset.icon = icon;
  return button;
}

async function copyChatText(text, button) {
  await navigator.clipboard.writeText(text);
  const icon = button.dataset.icon || button.querySelector("svg");
  button.classList.add("copied");
  if (!icon) button.textContent = tr("Скопировано");
  setTimeout(() => {
    button.classList.remove("copied");
    if (!icon) button.textContent = tr("Копировать");
  }, 1400);
}

function messageTools(message) {
  const tools = node("div", "chat-tools");
  const id = message.room_id ?? activeId;
  const action = (icon, title, run) => chatAction(icon, title, run, id);
  if (message.text) tools.append(action("copy", tr("Копировать исходный текст сообщения"), (button) => copyChatText(message.text, button)));
  if (message.kind !== "chat" || !message.seq || !rooms.has(id)) return tools;
  if (window.__TAURI__?.core?.invoke && message.text && message.author !== "system") {
    if(message.author!=="user" && typeof proposeLocalImage==="function"){
      tools.append(action("image", tr("Открыть описание из ответа в ComfyUI"), ()=>proposeLocalImage(message.text)));
    }
    if(!rooms.get(id)?.workflow) {
      const pin=action("pin",tr("Сохранить цитату после сжатия контекста"), async btn=>{
        const enabled=btn.getAttribute("aria-pressed")!=="true";
        const pins=await settingInvoke("codex_request",{op:{action:"pin",id,seq:message.seq,enabled}});
        const room=rooms.get(id);
        if(room)room.context_pins=pins;
        btn.setAttribute("aria-pressed",String(enabled));
      });
      pin.setAttribute("aria-pressed",String(!!rooms.get(id)?.context_pins?.includes(message.seq)));
      tools.append(pin,action("quote",tr("Добавить цитату в черновик"),()=>{
        const input = composerForRoom(id)?.input;
        if(!input||sending.has(id))return;
        const quote=tr("Цитата №")+message.seq+"\n"+message.text.split("\n").map(line=>"> "+line).join("\n");
        if(!input.value.includes(quote)){
          input.value=(input.value?input.value+"\n\n":"")+quote;
          input.dispatchEvent(new Event("input"));
        }
        input.focus();
      }));
    }
    tools.append(action("remember", tr("Сохранить заметку в памяти проекта"), () => openProjectMemory(id, message)));
  }
  if (message.author === "user" && message.text && !rooms.get(id)?.workflow) {
    tools.append(action("edit", tr("Изменить текст в новой ветке"), () => editAsBranch(id, message)));
    if (!message.attachments?.length) tools.append(action("retry", tr("Отправить текст снова в этот чат"), async () => {
      const place = composerForRoom(id);
      if (!place || sending.has(id) || !connected) return;
      if (hasRoomDraft(id) || resolvingFiles.has(id)) throw new Error(tr("Уже есть черновик. Отправьте или очистите его перед повтором."));
      if (!await confirmChatAction(tr("Повторить сообщение?"), tr("Текст будет отправлен с текущими настройками чата. Агент может снова выполнить действия."), tr("Повторить"))) return;
      if (composerForRoom(id) !== place || sending.has(id) || hasRoomDraft(id) || resolvingFiles.has(id) || !connected) return;
      prepareDraft(id, message);
      if (!place.part("send").disabled) place.form.requestSubmit();
    }));
  }
  tools.append(action("branch", tr("Создать ветку до этого сообщения включительно"), () => branchFromMessage(message.seq, id)));
  tools.dataset.actions = tools.childElementCount;
  return tools;
}

function prepareDraft(id, message) {
  drafts.set(id, message.text);
  if (message.plan) plannedRooms.add(id);
  const input = composerForRoom(id)?.input;
  if (!input) return;
  input.value = message.text;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  input.focus();
  input.setSelectionRange(input.value.length, input.value.length);
}

async function editAsBranch(id, message) {
  const place = composerForRoom(id);
  if (!place || !rooms.has(id)) return;
  const note = message.attachments?.length ? tr(" Вложения нужно добавить заново.") : "";
  if (!await confirmChatAction(tr("Изменить в новой ветке?"), tr`Исходный чат не изменится. История будет скопирована до этой реплики. Текст откроется в черновике.${note}`, tr("Изменить"))) return;
  if (composerForRoom(id) !== place) return;
  const branch = await request(roomPath(id, "/branch"), "POST", { seq: message.seq, before: true });
  applyEvent({ type: "room_updated", room: branch });
  showChatContinuation(id, branch.id, place);
  prepareDraft(branch.id, message);
}

function decorateCodeBlocks(body) {
  for (const code of body.querySelectorAll("pre > code")) {
    if (code.closest(".code-block")) continue; // у блока с ``` заголовок уже есть
    const pre = code.parentElement;
    const bar = node("div", "snippet-head");
    const language = [...code.classList].find((item) => item.startsWith("language-"))?.slice(9);
    bar.append(node("span", "", language || tr("Код")), messageTool(tr("Копировать"), tr("Копировать код"), (button) => copyChatText(code.textContent, button)));
    pre.before(bar);
    pre.classList.add("snippet-body");
  }
}

function previewDraftImage(file, roomId = activeId) {
  const files = (pendingFiles.get(roomId) || []).map((item) => item.file)
    .filter((item) => !item.local && isImageAttachment(item));
  let index = files.indexOf(file);
  if (index < 0) return;
  openGallery(files.map((item) => ({name: item.name, note: fileSize(item.size), src: () => draftPreviewUrl(item)})),
    index, tr("Просмотр до отправки"));
}

// Оригинал изображения поверх рабочего окна, со своим масштабом и прокруткой.
function openGallery(pictures, index, label) {
  const dialog = node("dialog", "draft-gallery");
  dialog.setAttribute("aria-label", label);
  const title = node("strong");
  title.setAttribute("aria-live", "polite");
  const viewport = node("div", "gallery-viewport"), frame = node("div", "gallery-frame");
  const image = node("img");
  image.draggable = false;
  const missing = node("p", "gallery-missing", tr("Не удалось показать изображение. Файл недоступен или находится вне папок чата."));
  const error = node("p", "gallery-error");
  error.setAttribute("role", "status");
  const controls = node("div", "gallery-controls"), tools = node("div", "gallery-tools"), magnify = node("div", "gallery-zoom");
  let scale = null, pan = null;
  const fitScale = () => Math.min(1, viewport.clientWidth / image.naturalWidth, viewport.clientHeight / image.naturalHeight);
  function paintZoom() {
    const ready = !image.hidden && Boolean(image.naturalWidth), fitted = ready ? fitScale() : 1;
    if (ready && scale !== null && scale <= fitted + .001) scale = null;
    const zoom = scale ?? fitted;
    if (ready) {
      image.style.width = `${image.naturalWidth * zoom}px`;
      image.style.height = `${image.naturalHeight * zoom}px`;
    }
    zoomOut.disabled = !ready || scale === null;
    zoomIn.disabled = !ready || zoom >= 8;
    fit.disabled = !ready;
    fit.textContent = ready ? `${Math.round(zoom * 100)}%` : "—";
    fit.setAttribute("aria-pressed", String(scale === null));
    viewport.toggleAttribute("data-pannable", viewport.scrollWidth > viewport.clientWidth || viewport.scrollHeight > viewport.clientHeight);
  }
  function zoomTo(value, point) {
    if (image.hidden || !image.naturalWidth) return;
    const fitted = fitScale(), before = image.getBoundingClientRect(), view = viewport.getBoundingClientRect();
    const {clientX, clientY} = point || {clientX: view.left + view.width / 2, clientY: view.top + view.height / 2};
    scale = value <= fitted + .001 ? null : Math.min(value, 8);
    paintZoom();
    if (scale === null) return viewport.scrollTo(0, 0);
    const after = image.getBoundingClientRect(), uiScale = viewport.currentCSSZoom || 1;
    const x = after.left + after.width * (clientX - before.left) / before.width;
    const y = after.top + after.height * (clientY - before.top) / before.height;
    viewport.scrollBy((x - clientX) / uiScale, (y - clientY) / uiScale);
  }
  const zoomBy = (factor, point) => zoomTo((scale ?? fitScale()) * factor, point);
  const button = (text, symbol, run, className = "") => {
    const control = settingsButton("", run, `gallery-button ${className}`);
    control.title = text;
    control.setAttribute("aria-label", text);
    if (symbol) control.append(icon(symbol));
    return control;
  };
  const zoomOut = button(tr("Отдалить"), null, () => zoomBy(1 / 1.25));
  zoomOut.textContent = "−";
  const zoomIn = button(tr("Приблизить"), "plus", () => zoomBy(1.25));
  const fit = button(tr("По размеру окна"), null, () => zoomTo(0), "gallery-fit");
  magnify.append(zoomOut, fit, zoomIn);
  const panel = button(tr("Открыть в панели чата"), "open", () => {
    const {roomId, path, name} = pictures[index];
    dialog.close();
    openInViewer(path, name, roomId);
  });
  const revealLabel = pictureRevealLabel();
  const reveal = button(revealLabel, "folder", async () => {
    const selected = pictures[index];
    error.textContent = "";
    reveal.disabled = true;
    try { await revealPicture(selected.roomId, selected.path); }
    catch (err) { if (pictures[index] === selected) error.textContent = errorText(err); }
    finally { reveal.disabled = false; }
  });
  reveal.append(node("span", "", revealLabel));
  const close = button(tr("Закрыть просмотр"), "close", () => dialog.close());
  close.autofocus = true;
  const show = shift => {
    index = (index + pictures.length + shift) % pictures.length;
    const selected = pictures[index];
    scale = null;
    image.hidden = missing.hidden = true;
    error.textContent = "";
    viewport.scrollTo(0, 0);
    image.alt = selected.name;
    image.src = selected.src();
    title.textContent = [pictures.length > 1 && `${index + 1} / ${pictures.length}`, selected.name, selected.note].filter(Boolean).join(" · ");
    title.title = title.textContent;
    panel.hidden = !selected.roomId || !selected.path;
    reveal.hidden = !canRevealPicture(selected.roomId, selected.path);
    paintZoom();
  };
  image.addEventListener("load", () => { image.hidden = false; paintZoom(); });
  image.addEventListener("error", () => { image.hidden = true; missing.hidden = false; paintZoom(); });
  image.addEventListener("dblclick", event => zoomTo(scale === null ? Math.max(1, fitScale() * 2) : 0, event));
  viewport.addEventListener("wheel", event => {
    event.preventDefault();
    const units = event.deltaMode === 1 ? 24 : event.deltaMode === 2 ? 300 : 1;
    zoomBy(Math.exp(-event.deltaY * units * .002), event);
  }, {passive: false});
  image.addEventListener("pointerdown", event => {
    if (event.pointerType !== "mouse" || event.button !== 0 || !viewport.hasAttribute("data-pannable")) return;
    pan = {id: event.pointerId, x: event.clientX, y: event.clientY, left: viewport.scrollLeft, top: viewport.scrollTop};
    image.setPointerCapture(event.pointerId);
    viewport.setAttribute("data-panning", "");
  });
  image.addEventListener("pointermove", event => {
    if (pan?.id !== event.pointerId) return;
    const uiScale = viewport.currentCSSZoom || 1;
    viewport.scrollTo(pan.left + (pan.x - event.clientX) / uiScale, pan.top + (pan.y - event.clientY) / uiScale);
  });
  image.addEventListener("lostpointercapture", () => { pan = null; viewport.removeAttribute("data-panning"); });
  if (pictures.length > 1) tools.append(
    button(tr("Предыдущее изображение"), "left", () => show(-1)),
    button(tr("Следующее изображение"), "right", () => show(1)));
  tools.append(magnify, panel, reveal, close);
  controls.append(title, tools);
  frame.append(image, missing);
  viewport.append(frame);
  dialog.append(controls, viewport, error);
  dialog.addEventListener("click", event => { if (event.target === dialog) dialog.close(); });
  dialog.addEventListener("keydown", event => {
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    if (["+", "="].includes(event.key)) zoomBy(1.25);
    else if (event.key === "-") zoomBy(1 / 1.25);
    else if (event.key === "0") zoomTo(0);
    else if (pictures.length > 1 && ["ArrowLeft", "ArrowRight"].includes(event.key)) show(event.key === "ArrowLeft" ? -1 : 1);
    else return;
    event.preventDefault();
  });
  const resize = new ResizeObserver(paintZoom);
  dialog.addEventListener("close", () => { resize.disconnect(); dialog.remove(); }, {once: true});
  document.body.append(dialog);
  dialog.showModal();
  show(0);
  resize.observe(viewport);
}
