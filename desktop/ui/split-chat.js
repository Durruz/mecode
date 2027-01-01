"use strict";

// Состояние панели живёт до её закрытия. Данные чатов и соединение общие для окна.
class SplitChat {
  id = null;
  pending = null;
  frame = 0;
  writing = new Set();
  constructor(root, suffix) {
    this.root = root;
    this.el = key => document.getElementById(key + suffix);
    this.input = this.el("split-draft");
    this.feed = this.el("split-feed");
    this.scroll = this.el("split-scroll");
    this.follow = followEnd(this.scroll);
    this.picker = this.el("split-room");

    if (!suffix) $("split-toggle").onclick = () => {
      if (this.id) this.close();
      else if (this.picker.value) this.open(this.picker.value);
      else void createQuickChat(rooms.get(activeId)?.workspace, null, {beside: true});
    };
    this.el("split-close").onclick = () => this.close();
    this.picker.onchange = () => this.open(this.picker.value);
    this.input.oninput = () => {
      drafts.set(this.id, this.input.value);
      this.updateSend();
    };
    this.suggestions = new SuggestionList({ input: this.input, list: this.el("split-mention-list"), form: this.el("split-form"),
      changed: () => { drafts.set(this.id, this.input.value); this.updateSend(); }, submit: () => void this.send(sendsNow(false)) });
    this.input.onpaste = event => handleDraftPaste(event, this.id);
    this.input.onkeydown = event => {
      if (this.suggestions.key(event)) return;
      if (event.isComposing || event.key !== "Enter" || event.shiftKey) return;
      if (settingsPreferences.sendKey !== "enter" && !event.ctrlKey) return;
      event.preventDefault();
      void this.send(sendsNow(settingsPreferences.sendKey === "enter" && (event.ctrlKey || event.metaKey)));
    };
    this.el("split-form").onsubmit = event => {
      event.preventDefault();
      void this.send(sendsNow(false));
    };
    this.el("split-now").onclick = () => void this.send(true);
    this.el("split-stop").onclick = () => stopChat(this.id);
    this.el("split-target").onchange = event => changeComposerTarget(event.target.value, this.id);
    this.modelButton.onclick = () => showComposerPopover("model-toggle", this);
    this.el("split-permission").onchange = event => this.allow(event.target.value);
    initializeModeButton(this);
    const files = this.el("split-picker");
    this.el("split-attach").onclick = () => {
      const roomId = this.id;
      files.onchange = () => {
        void addDraftFiles(roomId, [...files.files]);
        files.value = "";
      };
      files.click();
    };
  }

  // Место, где выбирают режим и модель (modes.js, composer.js): второй чат и окно доски устроены как главное поле ввода.
  get form() { return this.el("split-form"); }
  get panels() { return this.form; }
  get modeButton() { return this.el("split-mode"); }
  get modeSetup() { return this.el("split-mode-setup"); }
  get modelButton() { return this.el("split-model"); }
  get agent() {
    const target = rooms.get(this.id)?.default_target;
    return messageAgents.includes(target) ? target : "";
  }

  updateRooms() {
    const choices = [...rooms.values()].filter(room => room.id !== activeId && (!paneFor(room.id) || room.id === this.id) && !room.archived && !room.workflow);
    if (this.id && !choices.some(room => room.id === this.id)) this.close();
    const toggle = $("split-toggle");
    toggle.hidden = !activeId;
    if (!activeId) return;
    const entries = sortRooms(choices).map(room => [room.id, room.title + " · " + shortWorkspace(room.workspace)]);
    const last = entries.find(([id]) => id === this.lastId);
    this.options(this.picker, entries, this.id || last?.[0] || entries[0]?.[0]);
    this.updateToggle();
  }

  options(select, choices, value) {
    // Не сбрасываем открытый список при фоновых событиях и вводе в соседнем чате.
    const signature = JSON.stringify(choices);
    if (select.shownChoices !== signature) {
      select.replaceChildren();
      for (const [id, label] of choices) addOption(select, id, label);
      select.shownChoices = signature;
    }
    if (select.value !== value) select.value = value ?? "";
    select.title = select.selectedOptions[0]?.textContent || "";
  }

  open(id, restore = false) {
    if (!activeId || !rooms.has(id) || id === activeId || rooms.get(id).workflow || rooms.get(id).archived) return;
    if (paneFor(id) && paneFor(id)!==this) return;
    if (projectsOpen) setProjectsView(false);
    if (id !== this.id) {
      this.reset();
      this.id = id;
      this.lastId = id;
      this.picker.value = id;
      this.input.value = drafts.get(id) || "";
      this.setVisible(true);
      this.renderControls();
      markRoomRead(rooms.get(id));
      renderRooms();
      if (!restore) void this.load();
    }
    if (!restore) this.input.focus();
  }

  setVisible(open) {
    this.el("split-chat").hidden = !open;
    syncChatGrid();

    this.updateToggle();
    if (!history.get(activeId)?.size) renderFeed();
    renderViewerTabs();
    if (panel.startsWith("viewer:")) renderContext();
  }

  updateToggle() {
    if (this !== splitChat) return;
    const toggle = $("split-toggle");
    toggle.title = this.id ? tr("Закрыть вторую панель") : this.picker.value ? tr("Открыть второй чат") : tr("Создать чат рядом");
    toggle.setAttribute("aria-label", toggle.title);
  }

  reset() {
    if (composerPlace === this) closeComposerPopover();
    if (this.id) releaseHistory(this.id);
    this.id = null;
    this.pending = null;
    cancelAnimationFrame(this.frame);
    this.frame = 0;
    this.paintModes();
    renderModes(this);
    this.feed.replaceChildren();
    this.el("split-live").replaceChildren();
    this.el("split-files").replaceChildren();
    this.files = null;
    this.input.value = "";
    this.suggestions.close();
    showError(this.el("split-error").id, null);
  }

  close() {
    const focused = this.root.contains(document.activeElement) || document.activeElement === $("split-toggle");
    this.reset();
    this.setVisible(false);
    for (const pane of chatPanes) if (pane !== this && pane.id) pane.updateRooms();
    if (focused && !draft.disabled) draft.focus({preventScroll:true});
  }

  async load(focus = null, socket = null, bottom = true) {
    const id = this.id;
    if (!id || !rooms.has(id)) return;
    watchPreviews(id);
    const pending = {updates: []};
    this.pending = pending;
    if (!this.feed.children.length) this.feed.textContent = tr("Загружаем историю…");
    try {
      const page = await request(roomPath(id, "/history?" + historyQuery(focus)));
      if (this.pending !== pending || !rooms.has(id) || (socket && socket.readyState !== WebSocket.OPEN)) return;
      storeHistory(id, page, pending);
      this.renderHistory(bottom);
      showError(this.el("split-error").id, null);
    } catch (error) {
      if (this.pending !== pending) return;
      showChatError(id, error);
      const retry = node("button", "bb-button", tr("Повторить загрузку истории"));
      retry.onclick = () => this.load(focus, null, bottom);
      this.feed.replaceChildren(retry);
    } finally {
      if (this.pending === pending) this.pending = null;
    }
  }

  pageButton(label, seq, bottom) {
    const button = node("button", "bb-button", label);
    button.onclick = () => this.load(seq, null, bottom);
    this.feed.append(button);
  }

  append(message) {
    appendMessage({...message, room_id: this.id}, this.feed);
  }

  renderHistory(bottom) {
    const page = historyPages.get(this.id);
    this.feed.replaceChildren();
    if (page.previous != null) this.pageButton(tr("← Предыдущие сообщения"), page.previous, true);
    for (const message of history.get(this.id).values()) this.append(message);
    if (page.next != null) this.more(page.next);
    this.paintStreams();
    if (bottom) this.toEnd();
    else {
      this.scroll.scrollTop = 0;
      this.follow.end = false;
    }
  }

  more(next) {
    this.pageButton(tr("Следующие сообщения →"), next, false);
    this.pageButton(tr("К последним ↓"), null, true);
  }

  receive(message) {
    this.pending?.updates.push(message);
    const page = historyPages.get(this.id);
    if (message.kind === "clear") {
      void this.load();
      return;
    }
    this.scheduleStreams();
    if (!page) return;
    updateHistoryPage(page, message);
    if (page.next != null) return;
    const follow = this.nearBottom();
    const rows = history.get(this.id);
    if (rows.has(message.seq)) return;
    if (rows.size >= 2 * historyPageSize && !follow) {
      page.next = message.seq;
      this.more(page.next);
      return;
    }
    rows.set(message.seq, message);
    if (trimHistoryRows(page, rows)) {
      this.renderHistory(true);
    } else {
      this.append(message);
      if (follow) this.follow.afterAppend(message.kind);
    }
  }

  toEnd() {
    this.follow.toEnd();
  }

  nearBottom() {
    return this.follow.end || this.scroll.scrollHeight - this.scroll.clientHeight - this.scroll.scrollTop < 80;
  }

  paintStreams() {
    paintChatStreams(this.id, this.el("split-live"), () => this.feed.lastElementChild);
  }

  scheduleStreams(first = false) {
    const paint = () => {
      this.frame = 0;
      this.paintStreams();
    };
    if (first) {
      if (this.frame) cancelAnimationFrame(this.frame);
      paint();
    } else if (!this.frame) this.frame = requestAnimationFrame(paint);
  }

  updateSend() {
    const id = this.id;
    this.el("split-send").disabled = !connected || !id || sending.has(id) || savingTarget.has(id)
      || this.writing.has(id) || resolvingFiles.has(id) || !this.el("split-target").value
      || (!this.input.value.trim() && !pendingFiles.get(id)?.length);
    renderSendNow(this.el("split-now"), rooms.get(id), this.el("split-send").disabled);
  }

  renderFiles() {
    const id = this.id;
    const files = pendingFiles.get(id);
    const container = this.el("split-files");
    if (this.files !== files) {
      this.files = files;
      container.hidden = !files?.length;
      container.replaceChildren();
      drafts.mark(id);
      pruneDraftPreviewUrls();
      for (const entry of files || []) {
        container.append(attachmentChip(entry.file, () => {
          if (sending.has(id)) return;
          pendingFiles.set(id, files.filter(item => item !== entry));
          this.renderControls();
        }, id));
      }
    }
    for (const button of container.querySelectorAll("button")) button.disabled = sending.has(id);
  }

  // Ход работы «С проверкой», «Команды» и «Автопилота»: план и вопросы видны и в этом чате.
  paintModes() {
    renderModeRuns(rooms.get(this.id), this.el("split-mode-run"));
  }

  renderControls() {
    if (this === splitChat) $("split-toggle").disabled = !this.id && (!connected || creatingRoom);
    const id = this.id;
    const room = rooms.get(id);
    if (!id || !room) return;
    this.paintModes();
    const target = savingTarget.get(id) || room.default_target || "all";
    const choices = [...agents, ...acpProfiles.map(profile => profile.id)].filter(agent => !disabledAgentMap[agent]);
    this.options(this.el("split-target"), [["all", tr("Всем")], ...choices.map(agent => [agent, names[agent]])], target);
    const disabled = !connected || savingTarget.has(id) || sending.has(id) || this.writing.has(id);
    this.el("split-target").disabled = disabled;
    const workspace = this.el("split-workspace");
    workspace.textContent = shortWorkspace(room.workspace);
    workspace.title = room.workspace || "";
    const settings = target === "all" ? null : composerAgentSettings(room, target);
    const permission = this.el("split-permission");
    permission.hidden = !settings || !this.el("split-target").value;
    this.renderModel(permission.hidden ? null : settings, target, disabled);
    if (!permission.hidden) {
      const modes = availablePermissions(target, room);
      if (isModelApi(target) && providerPermissions(target).includes("edits")) modes.unshift("text");
      this.options(permission, modes.map(mode => [mode, permissionLabel(target, mode)]), effectivePermission(settings, room, target));
      permission.disabled = disabled;
    }
    this.el("split-stop").hidden = !room.busy.length && !room.queued?.length;
    this.el("split-stop").disabled = !connected || stopping.has(id);
    this.el("split-attach").disabled = sending.has(id);
    renderChatMode(shownMode(room) || (target === "all" ? "all" : "single"), disabled || Object.values(modes).some(mode => mode.holds?.(room)), this);
    renderModes(this);
    this.renderFiles();
    this.updateSend();
  }

  // Кнопка «модель · рассуждения»: открывает ту же панель, что и у главного поля ввода.
  renderModel(settings, agent, disabled) {
    const button = this.modelButton, [name, fast, level] = button.children;
    button.hidden = !settings || !modelEntries(agent, this.id).length;
    button.disabled = disabled;
    if (button.hidden || disabled) {
      if (composerPanel === "model-toggle" && composerPlace === this) closeComposerPopover();
      if (button.hidden) return;
    }
    const entry = modelEntry(agent, settings.model || "", this.id), {effort = ""} = settings;
    // У моделей через API в имени стоит ещё и поставщик, места на него здесь нет.
    const full = entry?.name || settings.model || tr("По умолчанию");
    name.textContent = providerInfo.get(agent)?.visible_models ? full.split("/").at(-1) : full;
    fast.hidden = !settings.fast || !canUseFast(agent, entry);
    const ultra = settings.ultracode && canUltracode(agent, entry) ? tr("Ультракод") : "";
    level.textContent = [effortLabels[effort] || effort || tr("Авто"), ultra].filter(Boolean).join(" · ");
    // У модели без уровней выбирать нечего, слово «Авто» только сбивало бы.
    level.hidden = !effort && regularEfforts(entry).length < 2;
    const summary = [full, level.hidden ? "" : level.textContent, fast.hidden ? "" : tr("Ускорение")].filter(Boolean).join(" · ");
    button.title = tr`Выбрать модель и уровень рассуждения. Сейчас: ${summary}`;
  }

  async allow(value) {
    const id = this.id;
    const agent = this.el("split-target").value;
    const current = composerAgentSettings(rooms.get(id), agent);
    if (!current || !connected || this.writing.has(id)) return;
    const isCurrent = () => this.id === id && rooms.get(id)?.default_target === agent;
    this.writing.add(id);
    this.renderControls();
    showChatError(id, null);
    try {
      if (value === "full" && !await confirmChatAction(tr("Разрешить полный доступ?"), permissions.full[1], tr("Разрешить"))) return;
      if (!isCurrent()) return;
      await persistPermission(id, agent, current, value, isCurrent);
    } catch (error) {
      showChatError(id, error);
    } finally {
      this.writing.delete(id);
      this.renderControls();
    }
  }

  async send(now) {
    if (!this.id || this.el("split-send").disabled) return;
    const id = this.id;
    const raw = this.input.value;
    this.suggestions.close();
    const text = await commandText(id, raw, (value) => {
      drafts.set(id, value);
      if (this.id !== id) return;
      this.input.value = value;
      this.updateSend();
    });
    if (text !== null) await sendChatMessage(id, raw, now, text);
  }
}

const gridKey = "mecode.chatGrid.v1";
let gridStored;
try { gridStored = JSON.parse(localStorage.getItem(gridKey)); } catch {}
let gridRestored=false, gridVertical=!!gridStored?.vertical;
let gridRatio=Math.max(25,Math.min(75,Number(gridStored?.ratio)||50));
// Окна доски — такие же панели чатов, только лежат на холсте.
// Чат сбоку от комнаты «Штаба» — ещё одна такая панель.
function deskPane() { return window.mecodeShtab?.pane?.() || null; }
function paneFor(id) { return id && (chatPanes.find(pane=>pane.id===id) || (deskPane()?.id===id ? deskPane() : null) || window.mecodeCanvas?.paneFor(id)); }
function paneAt(element) { return chatPanes.find(pane=>pane.root.contains(element)) || (deskPane()?.root.contains(element) ? deskPane() : null) || window.mecodeCanvas?.paneAt(element); }
// Чат, с которым работают инструменты справа и кнопка рабочей папки: открытый, а на доске — выбранное окно.
function toolRoom() { return activeId || window.mecodeCanvas?.current() || null; }
function openPanes() { return [...chatPanes.filter(pane=>pane.id),...(deskPane()?.id ? [deskPane()] : []),...(window.mecodeCanvas?.panes() || [])]; }
function createChatPanes() {
  const template=$("split-chat");
  SplitChat.template=template.cloneNode(true); // чистая разметка для окон доски
  const roots=[template,template.cloneNode(true),template.cloneNode(true)];
  return roots.map((root,i)=>{
    const suffix=i ? "-"+(i+2) : "";
    for(const element of [root,...root.querySelectorAll("[id]")]) {
      element.dataset.part=element.id;
      element.id+=suffix;
    }
    if(i) {
      root.setAttribute("aria-label",tr("Чат ")+(i+2));
      root.querySelector("select").setAttribute("aria-label",tr("Выбрать чат ")+(i+2));
      root.querySelector("textarea").setAttribute("aria-label",tr("Сообщение в чат ")+(i+2));
      root.querySelector("[role=log]").setAttribute("aria-label",tr("История чата ")+(i+2));
      root.querySelector("button").title=tr("Закрыть панель");
      root.querySelector("button").setAttribute("aria-label",tr("Закрыть панель ")+(i+2));
      root.querySelector("[type=submit]").setAttribute("aria-label",tr("Отправить в чат ")+(i+2));
      $("chat-panes").append(root);
    }
    return new SplitChat(root,suffix);
  });
}
function saveChatGrid() {
  if(!gridRestored) return;
  const ids=chatPanes.filter(p=>p.id).sort((a,b)=>Number(a.root.style.order)-Number(b.root.style.order)).map(p=>p.id);
  const mainOrder=Number(document.querySelector("main.conversation").style.order);
  const mainIndex=chatPanes.filter(p=>p.id && Number(p.root.style.order)<mainOrder).length;
  try { localStorage.setItem(gridKey,JSON.stringify({ids,mainIndex,vertical:gridVertical,ratio:gridRatio})); } catch {}
}
function restoreChatGrid() {
  if(gridRestored) return;
  gridRestored=true;
  const ids=Array.isArray(gridStored?.ids)?gridStored.ids:[];
  for(const id of new Set(ids)) {
    if(!activeId || id===activeId || !rooms.has(id)) continue;
    chatPanes.find(p=>!p.id)?.open(id,true);
  }
  const mainIndex=Math.min(chatPanes.filter(p=>p.id).length,Math.max(0,Number(gridStored?.mainIndex)||0));
  document.querySelector("main.conversation").style.order=mainIndex;
  chatPanes.forEach((pane,i)=>pane.root.style.order=i<mainIndex ? i : i+1);
  syncChatGrid();
}
// In a narrow Orbit split use the existing navigation button as a temporary
// drawer. Never overwrite the user's pinned-sidebar preference.
const compactSplitWindow = matchMedia("(max-width: 940px)");
let lastSplitDraft = null;
function focusSplitDraft() {
  const input = lastSplitDraft?.getClientRects().length && !lastSplitDraft.disabled ? lastSplitDraft : draft;
  if (!input.disabled) input.focus({preventScroll:true});
}
function syncSplitNavigation() {
  const shell = document.querySelector(".shell");
  const compact = savedDesign() === "orbit" && compactSplitWindow.matches && $("chat-panes").classList.contains("is-split");
  if (shell.classList.contains("split-navigation") !== compact) {
    shell.classList.toggle("split-navigation",compact);
    $("sidebar").classList.remove("is-open");
    drawerTriggers.delete($("sidebar"));
    syncPanelLayout($("sidebar"));
  }
}
function autoStackChats(grid) {
  return (grid.clientHeight >= 650 && grid.clientWidth < 720) ||
    (grid.dataset.count === "2" && document.querySelector(".shell").classList.contains("split-navigation"));
}
function syncChatGrid() {
  const grid=$("chat-panes"), count=chatPanes.filter(p=>p.id).length+1;
  const split=count>1;
  grid.classList.toggle("is-split",split);
  grid.dataset.count=count;
  syncSplitNavigation();
  const autoStack=autoStackChats(grid);
  const stacked=gridVertical || autoStack;
  grid.classList.toggle("stacked",stacked);
  const ordered=[grid.querySelector("main"),...chatPanes.filter(p=>p.id).map(p=>p.root)]
    .sort((a,b)=>Number(a.style.order)-Number(b.style.order));
  for(const item of ordered) item.classList.toggle("pane-leading",item===ordered[0]);
  grid.style.setProperty("--chat-ratio",gridRatio+"%");
  $("split-toggle").setAttribute("aria-expanded",String(!!splitChat.id));
  $("pane-add").hidden=!split || count>=4;
  $("pane-direction").hidden=!split || count>2;
  $("pane-direction").setAttribute("aria-pressed",String(stacked));
  $("pane-direction").disabled=autoStack;
  $("pane-resize").hidden=!split;
  $("pane-resize").setAttribute("aria-valuenow",String(Math.round(gridRatio)));
  for(const item of grid.querySelectorAll(".pane-max")) item.hidden=!split;
  grid.classList.remove("solo");
  grid.querySelectorAll(".maximized").forEach(el=>el.classList.remove("maximized"));
  saveChatGrid();
}
function initChatGrid() {
  const grid=$("chat-panes"), main=grid.querySelector("main");
  function action(parent,id,text,label,click) {
    const button=node("button","icon-button pane-action",text);
    if(id) button.id=id;
    button.type="button"; button.title=label; button.setAttribute("aria-label",label);
    button.onclick=click; parent.prepend(button); return button;
  }
  const header=main.querySelector(".header-actions");
  action(header,"pane-add","+",tr("Открыть ещё один чат"), async ()=>{
    const pane=chatPanes.find(p=>!p.id);
    if(!pane || !activeId) return;
    pane.updateRooms();
    const origin=activeId;
    const id=pane.picker.value || await createQuickChat(rooms.get(origin)?.workspace,null,{beside:true});
    if(id && origin===activeId && !pane.id) pane.open(id);
  });
  action(header,"pane-direction","⇅",tr("Расположить чаты друг под другом"),()=>{
    gridVertical=!gridVertical; syncChatGrid();
  });
  for (const root of [main,...chatPanes.map(p=>p.root)]) {
    const bar=root.querySelector(".conversation-header");
    const max=action(root===main?header:bar,null,"⛶",tr("Развернуть или вернуть панель"),()=>{
      const enter=!root.classList.contains("maximized");
      grid.classList.toggle("solo",enter);
      root.classList.toggle("maximized",enter);
    });
    max.classList.add("pane-max");
    const handle=action(root===main?header:bar,null,"⠿",tr("Поменять панели местами или перетащить"),()=> {
      const open=[main,...chatPanes.filter(p=>p.id).map(p=>p.root)];
      if(open.length>1) swap(root,open[(open.indexOf(root)+1)%open.length]);
    });
    handle.draggable=true;
    handle.classList.add("pane-grip");
    handle.ondragstart=e=>{e.dataTransfer.setData("text/mecode-pane",root===main?"main":root.id);e.dataTransfer.effectAllowed="move";};
    bar.ondragover=e=>{if(e.dataTransfer.types.includes("text/mecode-pane")) e.preventDefault();};
    bar.ondrop=e=>{
      const key=e.dataTransfer.getData("text/mecode-pane");
      const source=key==="main" ? main : chatPanes.find(p=>p.id && p.root.id===key)?.root;
      if(source) {e.preventDefault();swap(source,root);}
    };
  }
  function swap(a,b) {
    if(a===b) return;
    [a.style.order,b.style.order]=[b.style.order,a.style.order];
    syncChatGrid();
  }
  chatPanes.forEach((p,i)=>p.root.style.order=i+1);
  main.style.order=0;
  const divider=node("div","pane-divider");
  divider.id="pane-resize"; divider.tabIndex=0;
  divider.setAttribute("role","separator"); divider.setAttribute("aria-label",tr("Размер панелей"));
  divider.setAttribute("aria-valuemin","25");divider.setAttribute("aria-valuemax","75");
  grid.append(divider);
  function resize(value) {
    gridRatio=Math.min(75,Math.max(25,value));
    grid.style.setProperty("--chat-ratio",gridRatio+"%");
    divider.setAttribute("aria-valuenow",String(Math.round(gridRatio)));
    saveChatGrid();
  }
  divider.onpointerdown=e=>divider.setPointerCapture(e.pointerId);
  divider.onpointermove=e=>{
    if(!divider.hasPointerCapture(e.pointerId)) return;
    const rect=grid.getBoundingClientRect();
    resize(100*(grid.classList.contains("stacked") && grid.dataset.count==="2" ? (e.clientY-rect.top)/rect.height : (e.clientX-rect.left)/rect.width));
  };
  divider.onkeydown=e=>{
    if(!["ArrowUp","ArrowLeft","ArrowRight","ArrowDown"].includes(e.key)) return;
    e.preventDefault(); resize(gridRatio+(/Up|Left/.test(e.key)?-5:5));
  };
  grid.addEventListener("focusin",event=>{
    if (event.target === draft || paneAt(event.target)?.input === event.target) lastSplitDraft=event.target;
  });
  compactSplitWindow.addEventListener("change",syncSplitNavigation);
  window.addEventListener("resize",syncSplitNavigation);
  new ResizeObserver(()=>{
    const narrow=autoStackChats(grid);
    grid.classList.toggle("stacked",narrow || gridVertical);
    $("pane-direction").disabled=narrow;
    $("pane-direction").setAttribute("aria-pressed",String(narrow || gridVertical));
  }).observe(grid);
  syncChatGrid();
}
