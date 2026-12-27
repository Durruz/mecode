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

function messageTool(label, title, action) {
  const button = node("button", "chat-tool", label);
  button.type = "button";
  button.title = title;
  button.setAttribute("aria-label", title);
  button.addEventListener("click", async () => {
    button.disabled = true;
    try { await action(button); }
    catch (error) { showError("inline-error", error); }
    finally { button.disabled = false; }
  });
  return button;
}

const chatActionIcons = {
  [tr("Закрепить")]: "M9 3h6l-1 6 4 4v2H6v-2l4-4z M12 15v6",
  [tr("В запрос")]: "M12 5v14M5 12h14",
  [tr("Копировать")]: "M9 10a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-8a2 2 0 0 1-2-2z M15 5V4a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h1",
  [tr("Изображение")]: "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z M3 17l5-5 4 4 5-6 4 4 M10 8a1.5 1.5 0 1 1-3 0 1.5 1.5 0 1 1 3 0",
  [tr("Запомнить")]: "M6 21V5a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v16l-6-4z",
  [tr("Ветка")]: "M6 3v12 M9 17c5 0 9-3 9-8 M9 18a3 3 0 1 1-6 0 3 3 0 1 1 6 0 M21 6a3 3 0 1 1-6 0 3 3 0 1 1 6 0",
  [tr("Изменить")]: "m4 16 13-13 4 4-13 13-5 1z M14 6l4 4",
  [tr("Повторить")]: "M3 11a9 9 0 1 1 2 7 M3 5v6h6",
};

function chatAction(label, title, action) {
  const button = messageTool(label, title, action);
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(svg.namespaceURI, "path");
  path.setAttribute("d", chatActionIcons[label]);
  svg.append(path);
  button.replaceChildren(svg);
  return button;
}

async function copyChatText(text, button) {
  await navigator.clipboard.writeText(text);
  const icon = button.querySelector("svg");
  button.classList.add("copied");
  if (!icon) button.textContent = tr("Скопировано");
  setTimeout(() => {
    button.classList.remove("copied");
    if (!icon) button.textContent = tr("Копировать");
  }, 1400);
}

function messageTools(message) {
  const tools = node("div", "chat-tools");
  const id = activeId;
  if (message.text) tools.append(chatAction(tr("Копировать"), tr("Копировать исходный текст сообщения"), (button) => copyChatText(message.text, button)));
  if (message.kind !== "chat" || !message.seq || (message.room_id && message.room_id !== id)) return tools;
  if (window.__TAURI__?.core?.invoke && message.text && message.author !== "system") {
    if(message.author!=="user" && typeof proposeLocalImage==="function"){
      tools.append(chatAction(tr("Изображение"), tr("Открыть описание из ответа в ComfyUI"), ()=>proposeLocalImage(message.text)));
    }
    if(!rooms.get(id)?.workflow) {
      const pin=chatAction(tr("Закрепить"),tr("Сохранить цитату после сжатия контекста"), async btn=>{
        const enabled=btn.getAttribute("aria-pressed")!=="true";
        const pins=await settingInvoke("codex_request",{op:{action:"pin",id,seq:message.seq,enabled}});
        const room=rooms.get(id);
        if(room)room.context_pins=pins;
        btn.setAttribute("aria-pressed",String(enabled));
      });
      pin.setAttribute("aria-pressed",String(!!rooms.get(id)?.context_pins?.includes(message.seq)));
      tools.append(pin,chatAction(tr("В запрос"),tr("Добавить цитату в черновик"),()=>{
        if(id!==activeId||sending.has(id))return;
        const quote=tr("Цитата №")+message.seq+"\n"+message.text.split("\n").map(line=>"> "+line).join("\n");
        if(!draft.value.includes(quote)){
          draft.value=(draft.value?draft.value+"\n\n":"")+quote;
          draft.dispatchEvent(new Event("input"));
        }
        draft.focus();
      }));
    }
    tools.append(chatAction(tr("Запомнить"), tr("Сохранить заметку в памяти проекта"), () => openProjectMemory(id, message)));
  }
  if (message.author === "user" && message.text && !rooms.get(id)?.workflow) {
    tools.append(chatAction(tr("Изменить"), tr("Изменить текст в новой ветке"), () => editAsBranch(id, message)));
    if (!message.attachments?.length) tools.append(chatAction(tr("Повторить"), tr("Отправить текст снова в этот чат"), async () => {
      if (id !== activeId || sending.has(id) || !connected) return;
      if (hasRoomDraft(id) || resolvingFiles.has(id)) throw new Error(tr("Уже есть черновик. Отправьте или очистите его перед повтором."));
      if (!await confirmChatAction(tr("Повторить сообщение?"), tr("Текст будет отправлен с текущими настройками чата. Агент может снова выполнить действия."), tr("Повторить"))) return;
      if (id !== activeId || sending.has(id) || hasRoomDraft(id) || !connected) return;
      prepareDraft(id, message);
      if (!$("send").disabled) composer.requestSubmit();
    }));
  }
  tools.append(chatAction(tr("Ветка"), tr("Создать ветку до этого сообщения включительно"), () => branchFromMessage(message.seq)));
  return tools;
}

function prepareDraft(id, message) {
  drafts.set(id, message.text);
  if (message.plan) plannedRooms.add(id);
  if (id !== activeId) return;
  draft.value = message.text;
  draft.dispatchEvent(new Event("input", { bubbles: true }));
  draft.focus();
  draft.setSelectionRange(draft.value.length, draft.value.length);
}

async function editAsBranch(id, message) {
  if (id !== activeId || !rooms.has(id)) return;
  const note = message.attachments?.length ? tr(" Вложения нужно добавить заново.") : "";
  if (!await confirmChatAction(tr("Изменить в новой ветке?"), tr`Исходный чат не изменится. История будет скопирована до этой реплики. Текст откроется в черновике.${note}`, tr("Изменить"))) return;
  if (id !== activeId) return;
  const branch = await request(roomPath(id, "/branch"), "POST", { seq: message.seq, before: true });
  applyEvent({ type: "room_updated", room: branch });
  if (id === activeId) {
    desiredRoom = branch.id;
    selectRoom(branch.id);
  }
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

function previewDraftImage(file) {
  const files = (pendingFiles.get(activeId) || []).map((item) => item.file)
    .filter((item) => !item.local && isImageAttachment(item));
  let index = files.indexOf(file);
  if (index < 0) return;
  const dialog = node("dialog", "draft-gallery");
  dialog.setAttribute("aria-label", tr("Просмотр до отправки"));
  const title = node("strong");
  title.setAttribute("aria-live", "polite");
  const image = node("img");
  const controls = node("div", "gallery-controls");
  const show = (shift) => {
    index = (index + files.length + shift) % files.length;
    const selected = files[index];
    image.alt = selected.name;
    image.src = draftPreviewUrl(selected);
    title.textContent = `${index + 1} / ${files.length} · ${selected.name} · ${fileSize(selected.size)}`;
  };
  controls.append(title);
  if (files.length > 1) controls.append(
    messageTool("←", tr("Предыдущее изображение"), () => show(-1)),
    messageTool("→", tr("Следующее изображение"), () => show(1)));
  controls.append(messageTool("✕", tr("Закрыть просмотр"), () => dialog.close()));
  dialog.append(controls, image);
  dialog.addEventListener("keydown", (event) => {
    if (!["ArrowLeft", "ArrowRight"].includes(event.key)) return;
    event.preventDefault();
    show(event.key === "ArrowLeft" ? -1 : 1);
  });
  dialog.addEventListener("close", () => dialog.remove(), { once:true });
  document.body.append(dialog);
  show(0);
  dialog.showModal();
}
