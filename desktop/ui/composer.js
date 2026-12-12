"use strict";

const pendingFiles = new Map();
const plannedRooms = new Set();
const fileLimit = 25 * 1024 * 1024;
const effortLabels = {
  low: "Низкое", medium: "Среднее", high: "Высокое",
  xhigh: "Очень высокое", max: "Максимум", ultra: "Ультра", ultracode: "Ультракод"
};
const composerPanels = {
  "tools-toggle": "composer-tools-panel",
  "model-toggle": "composer-model-panel",
  "permission-toggle": "composer-permission-panel",
  "context-toggle": "composer-context-panel"
};
let composerAgent = "claude";
let composerPanel = null;
let modelEdit = null;
let agentWritePending = false;
let permissionAgent = null;
let handoffPending = false;
let pickedForRoom = null;
let promptRoom = null;
let promptsBusy = false;

function modelEntries(agent) {
  const visible = providerInfo.get(agent)?.visible_models;
  return visible ? visible.map((id, index) => ({ id, name: id, is_default: index === 0, efforts: ["low", "medium", "high"] })) : modelCatalog?.[agent] || [];
}

function modelEntry(agent, id) {
  const entries = modelEntries(agent);
  return entries.find((entry) => entry.id === id) || (!id ? entries.find((entry) => entry.is_default) : null);
}

function modelLabel(agent, id) {
  return modelEntry(agent, id)?.name || id || "По умолчанию";
}

let acpDefaults = { permission: "edits" };
const permissionLevels = ["read", "edits", "auto", "full"];

function providerPermissions(agent) {
  return providerInfo.get(agent)?.capabilities.permissions || (agents.includes(agent) ? permissionLevels : ["read", "edits"]);
}

function permissionLabel(agent, mode) {
  return !providerPermissions(agent).includes("full") && mode === "edits"
    ? "Разрешать запросы" : permissions[mode]?.[0] || "Доступ";
}

function availablePermissions(agent, room) {
  const maximum = room?.project_permissions?.[agent] || "full";
  return providerPermissions(agent).filter((mode) => permissionLevels.indexOf(mode) <= permissionLevels.indexOf(maximum));
}

function effectivePermission(settings, room) {
  if (!settings) return null;
  const level = permissionLevels.indexOf(settings.permission);
  return availablePermissions(composerAgent, room).filter((mode) => permissionLevels.indexOf(mode) <= level).at(-1);
}

function composerAgentSettings(room, agent = composerAgent) {
  if (!room) return null;
  const settings = room.agents?.[agent] || (!agents.includes(agent) ? acpDefaults : null);
  const visible = providerInfo.get(agent)?.visible_models;
  return visible && settings ? {
    ...settings, model: visible.includes(settings.model) ? settings.model : visible[0], effort: settings.effort || "", fast: false,
  } : settings;
}

function renderComposerControls(room) {
  const settings = composerAgentSettings(room);
  const provider = providerInfo.get(composerAgent);
  const hasModels = provider?.capabilities.models ?? agents.includes(composerAgent);
  const custom = Boolean(provider?.visible_models);
  const effective = effectivePermission(settings, room);
  const effort = settings?.effort || "";
  $("model-dot").className = `agent-dot ${custom ? "profile-dot" : composerAgent}`;
  const currentModel = modelLabel(composerAgent, settings?.model || "");
  const agentName = names[composerAgent];
  $("model-current").textContent = custom ? currentModel.split("/").at(-1) : `${agentName} · ${currentModel}`;
  const effortLabel = effortLabels[effort] || effort || "Авто";
  $("effort-current").textContent = effortLabel;
  $("effort-current").hidden = false;
  const modelSummary = [$("model-current").textContent, effortLabel].filter(Boolean).join(" · ");
  $("model-toggle").title = custom ? `Модель агента ${agentName} · ${currentModel}` : `Выбрать модель и уровень рассуждения. Сейчас: ${modelSummary}`;
  $("model-toggle").setAttribute("aria-label", custom ? `Выбрать модель агента ${agentName}` : "Выбрать модель и уровень рассуждения");
  $("model-toggle").hidden = !hasModels;
  const canEdit = connected && !creatingRoom && !room?.workflow;
  $("model-toggle").disabled = !hasModels || !canEdit || Boolean(room && !settings);
  if (!hasModels && composerPanel === "model-toggle") closeComposerPopover();
  $("permission-toggle").disabled = !canEdit || Boolean(room && !settings);
  $("permission-toggle").classList.toggle("full-access", effective === "full");
  $("permission-current").textContent = permissionLabel(composerAgent, effective);
  $("permission-toggle").title = `Выбрать режим доступа. Сейчас: ${$("permission-current").textContent}`;
  if (composerPanel === "permission-toggle") {
    if (permissionAgent === composerAgent) renderPermissionPicker(settings);
    else closeComposerPopover();
  }
  $("context-toggle").disabled = !room;
  $("tools-toggle").disabled = !canEdit;
  $("attach-files").disabled = sending.has(activeId);
  $("toggle-plan").disabled = sending.has(activeId);
  const planned = plannedRooms.has(activeId);
  $("plan-chip").hidden = !planned;
  $("plan-chip").disabled = sending.has(activeId);
  $("toggle-plan").setAttribute("aria-pressed", String(planned));
}

function contextPercent(usage) {
  return usage?.window > 0 && usage.used != null
    ? Math.min(100, Math.max(0, Math.round(usage.used / usage.window * 100))) : null;
}

function contextLine(agent, usage, label = names[agent]) {
  const percentage = contextPercent(usage);
  const block = node("div", `context-line ${agent}`);
  const heading = node("div", "context-line-heading");
  heading.append(node("span", "context-line-label", label));
  block.append(heading);
  if (percentage !== null) {
    heading.append(node("strong", "", `${percentage}% занято`));
    block.append(meter(usage.used, usage.window, `Контекст ${names[agent]}`));
  }
  const stats = node("div", "context-line-stats");
  const tokens = usage?.window > 0 ? `${contextSummary(usage)} ток.` : contextSummary(usage);
  stats.append(node("span", "", usage?.used == null ? "Нет данных о токенах" : tokens));
  if (percentage !== null) stats.append(node("span", "", `${100 - percentage}% свободно`));
  block.append(stats);
  return block;
}

function renderContextPopover(room, used = usedContextAgents(room)) {
  const measured = used.map((agent) => ({ agent, percent: contextPercent(room.context?.[agent]) }))
    .filter(({ percent }) => percent !== null);
  const largest = measured.reduce((max, entry) => !max || entry.percent > max.percent ? entry : max, null);
  const ring = $("context-ring");
  ring.className = largest ? `known ${largest.agent}` : "";
  ring.style.setProperty("--used", `${largest?.percent ?? 0}%`);
  const summary = measured.map(({ agent, percent }) => `${names[agent]} ${percent}%`).join(" · ");
  const toggle = $("context-toggle");
  toggle.title = summary ? `Контекст: ${summary}` : "Окно контекста";
  toggle.setAttribute("aria-label", toggle.title);
  if (composerPanel !== "context-toggle") return;
  const contents = used.length
    ? used.map((agent) => contextLine(agent, room.context?.[agent]))
    : [node("p", "context-empty", "Контекст появится после первого ответа агента.")];
  $("composer-context").replaceChildren(...contents);
}

function closeComposerPopover(restoreFocus = false) {
  if (!composerPanel) return;
  const opener = $(composerPanel);
  $(composerPanels[composerPanel]).hidden = true;
  opener.setAttribute("aria-expanded", "false");
  composerPanel = null;
  modelEdit = null;
  permissionAgent = null;
  if (restoreFocus) opener.focus();
}

function showComposerPopover(key) {
  const togglingOff = composerPanel === key;
  if (agentWritePending && !togglingOff && (key === "model-toggle" || key === "permission-toggle")) return;
  closeComposerPopover(togglingOff);
  if (togglingOff) return;
  closeMentions();
  composerPanel = key;
  $(key).setAttribute("aria-expanded", "true");
  $(composerPanels[key]).hidden = false;
  if (key === "model-toggle") {
    $("model-search").value = "";
    loadModelEditor();
    $("model-search").focus();
  } else if (key === "permission-toggle") {
    permissionAgent = composerAgent;
    $("permission-confirm").hidden = true;
    showError("permission-error", null);
    renderPermissionPicker(composerAgentSettings(rooms.get(activeId)));
    ($("permission-options").querySelector('[aria-pressed="true"]') || $("permission-options").firstElementChild)?.focus();
  } else if (key === "context-toggle") {
    renderContextPopover(rooms.get(activeId));
    $("composer-context-panel").focus({ preventScroll: true });
  } else {
    $("attach-files").focus();
  }
}

async function persistAgent(id, agent, settings) {
  const result = await request(roomPath(id, `/agents/${agent}`), "PUT", settings);
  const room = rooms.get(id);
  if (room) {
    room.agents = { ...room.agents, [agent]: result.agents[agent] };
    renderControls();
  }
}

function renderPermissionPicker(settings) {
  const agent = composerAgent;
  const external = providerInfo.get(agent)?.adapter === "acp" || !agents.includes(agent);
  const room = rooms.get(activeId);
  const maximum = room?.project_permissions?.[agent];
  const available = availablePermissions(agent, room);
  const effective = effectivePermission(settings, room);
  $("permission-title").textContent = `Разрешения · ${names[agent]}`;
  $("permission-project-limit").hidden = !maximum;
  $("permission-project-limit").textContent = maximum ? `Предел проекта · ${permissionLabel(agent, maximum)}` : "";
  if (!available.includes("full")) $("permission-confirm").hidden = true;
  const disabled = !settings || !connected || agentWritePending;
  for (const button of $("permission-options").children) {
    const mode = button.dataset.permission;
    button.hidden = !providerPermissions(agent).includes(mode);
    button.querySelector("strong").textContent = permissionLabel(agent, mode);
    button.setAttribute("aria-pressed", String(effective === mode));
    button.querySelector(".permission-description").textContent = external
      ? (mode === "read" ? "Отклоняет запросы разрешения от агента." : "Принимает запросы разрешения от агента.")
      : permissions[mode][1];
    button.disabled = disabled || !available.includes(mode);
  }
  $("confirm-full-permission").disabled = disabled;
  $("cancel-full-permission").disabled = agentWritePending;
}

function cancelFullPermission() {
  $("permission-confirm").hidden = true;
  $("permission-options").querySelector('[data-permission="full"]').focus();
}

async function savePermission(mode) {
  const id = activeId;
  const agent = composerAgent;
  const current = composerAgentSettings(rooms.get(id));
  if (!current || !availablePermissions(agent, rooms.get(id)).includes(mode)
      || !connected || agentWritePending || composerPanel !== "permission-toggle" || permissionAgent !== agent) return;
  if (current.permission === mode) {
    closeComposerPopover(true);
    return;
  }
  const isCurrent = () => activeId === id && composerAgent === agent && composerPanel === "permission-toggle";
  agentWritePending = true;
  renderPermissionPicker(current);
  showError("permission-error", null);
  try {
    await persistAgent(id, agent, { ...current, permission: mode });
    if (isCurrent()) closeComposerPopover(true);
  } catch (error) {
    if (isCurrent()) showError("permission-error", error);
  } finally {
    agentWritePending = false;
    if (isCurrent()) {
      renderPermissionPicker(composerAgentSettings(rooms.get(id)));
      if (document.activeElement === document.body) {
        const button = $("permission-confirm").hidden
          ? $("permission-options").querySelector(`[data-permission="${mode}"]`)
          : $("confirm-full-permission");
        button.focus();
      }
    }
  }
}

async function loadModelEditor(agent = composerAgent, handoff = false) {
  const room = rooms.get(activeId);
  const settings = composerAgentSettings(room, agent);
  if (!settings) return;
  const localCatalog = Boolean(providerInfo.get(agent)?.visible_models);
  const edit = { id: activeId, agent, ...settings, loading: !localCatalog, handoff };
  modelEdit = edit;
  showError("model-error", null);
  renderModelPicker();
  if (localCatalog) return;
  try {
    await loadModels();
  } catch {
    if (modelEdit === edit) showError("model-error", "Каталог моделей недоступен.");
  } finally {
    if (modelEdit === edit) {
      edit.loading = false;
      renderModelPicker();
    }
  }
}

function renderModelPicker() {
  const edit = modelEdit;
  if (!edit) return;
  const list = $("model-options");
  const scrollTop = list.scrollTop;
  const levels = $("reasoning-options");
  const activeModel = modelEntry(edit.agent, edit.model);
  const custom = Boolean(providerInfo.get(edit.agent)?.visible_models);
  const externalTabs = $("picker-custom-providers");
  externalTabs.replaceChildren();
  for (const profile of acpProfiles.filter((item) => item.visible_models && item.enabled)) {
    const button = node("button", "", profile.name);
    button.type = "button";
    button.dataset.pickerAgent = profile.id;
    externalTabs.append(button);
  }
  const entries = [...modelEntries(edit.agent)];
  if (!custom) {
    if (!entries.some((entry) => entry.id === "")) entries.unshift({ id: "", name: "По умолчанию" });
    if (edit.model && !entries.some((entry) => entry.id === edit.model)) entries.push({ id: edit.model, name: edit.model });
  }
  const search = $("model-search").value.trim().toLowerCase();
  const busy = edit.loading || agentWritePending || handoffPending;
  $("handoff-mode").hidden = !edit.handoff;
  $("cancel-handoff").disabled = handoffPending;
  $("handoff").hidden = edit.handoff;
  $("confirm-handoff").hidden = !edit.handoff;
  $("confirm-handoff").disabled = busy || !connected;
  for (const tab of document.querySelectorAll("[data-picker-agent]")) {
    tab.setAttribute("aria-pressed", String(tab.dataset.pickerAgent === edit.agent));
    tab.disabled = agentWritePending || handoffPending || savingTarget.has(edit.id);
  }
  list.replaceChildren();
  const matches = entries.filter((entry) => `${entry.name} ${entry.id}`.toLowerCase().includes(search));
  if (!matches.length) list.append(node("p", "empty-panel", "Модели не найдены"));
  for (const entry of matches) {
    const item = node("button", "model-option");
    if (entry.description) item.title = entry.description;
    item.type = "button";
    item.disabled = busy;
    item.dataset.model = entry.id;
    item.setAttribute("aria-pressed", String(edit.model === entry.id));
    const dot = node("span", "model-provider-dot");
    const providerColors = { claude: "#cc7833", codex: "#6c8ae8", gemini: "#a8e06c" };
    dot.style.background = providerColors[edit.agent] || "#6688ee";
    const check = node("span", "model-check", "✓");
    check.setAttribute("aria-hidden", "true");
    item.append(dot, node("span", "", entry.name), check);
    item.addEventListener("click", () => {
      if (edit.model !== entry.id) {
        void changeModelSettings({ model: entry.id, effort: "", fast: Boolean(edit.fast && entry.fast) }, item);
      }
    });
    list.append(item);
  }
  list.scrollTop = scrollTop;
  const allEfforts = [...new Set(["", ...(activeModel?.efforts || [])])];
  if (edit.effort && !allEfforts.includes(edit.effort)) allEfforts.push(edit.effort);
  const slider = $("reasoning-slider");
  slider.max = allEfforts.length - 1;
  slider.value = Math.max(0, allEfforts.indexOf(edit.effort));
  slider.disabled = busy || allEfforts.length < 2;
  const currentLbl = $("reasoning-current");
  const updateLevel = () => {
    const index = slider.valueAsNumber;
    const v = allEfforts[index];
    currentLbl.textContent = v ? (effortLabels[v] || v) : "Авто";
    slider.setAttribute("aria-valuetext", currentLbl.textContent);
    levels.style.setProperty("--effort-position", String(index / Math.max(1, allEfforts.length - 1)));
  };
  updateLevel();
  slider.oninput = updateLevel;
  slider.onchange = () => {
    const v = allEfforts[slider.valueAsNumber];
    if (edit.effort !== v) void changeModelSettings({ effort: v }, slider);
  };
  $("fast-option").hidden = !activeModel?.fast || !settingsPreferences.allowFast;
  $("fast-mode").disabled = busy;
  $("fast-mode").checked = Boolean(edit.fast && activeModel?.fast);
  $("handoff").disabled = busy || !connected;
}

async function changeModelSettings(change, trigger) {
  const edit = modelEdit;
  if (!edit || edit.loading || agentWritePending || handoffPending || !connected) return;
  const { id, agent } = edit;
  const current = composerAgentSettings(rooms.get(id), agent);
  if (!current) return;
  const parent = trigger.parentElement;
  const dataKey = trigger.dataset.model !== undefined ? "model" : "effort";
  const value = trigger.dataset[dataKey];
  const restoreFocus = () => {
    if (trigger.id === "reasoning-slider") $("reasoning-slider")?.focus({ preventScroll: true });
    else if (value === undefined) $("fast-mode").focus({ preventScroll: true });
    else [...parent.children].find((button) => button.dataset[dataKey] === value)?.focus({ preventScroll: true });
  };
  Object.assign(edit, change);
  showError("model-error", null);
  if (edit.handoff) {
    renderModelPicker();
    restoreFocus();
    return;
  }
  agentWritePending = true;
  renderModelPicker();
  try {
    await persistAgent(id, agent, {
      ...current, model: edit.model, effort: edit.effort, fast: edit.fast
    });
  } catch (error) {
    Object.assign(edit, composerAgentSettings(rooms.get(id), agent) || current);
    if (modelEdit === edit) showError("model-error", error);
  } finally {
    agentWritePending = false;
    if (modelEdit === edit) {
      renderModelPicker();
      if (document.activeElement === document.body) restoreFocus();
    }
  }
}

function switchModelEditor(agent, handoff) {
  $("model-search").value = "";
  $("model-options").scrollTop = 0;
  void loadModelEditor(agent, handoff);
}

async function handoffComposer(edit = null) {
  if (!activeId || !connected || handoffPending) return;
  const id = activeId;
  const body = edit ? { model: { agent: edit.agent, model: edit.model, effort: edit.effort, fast: edit.fast } } : {};
  handoffPending = true;
  renderModelPicker();
  showError("model-error", null);
  try {
    const room = await request(roomPath(id, "/handoff"), "POST", body);
    applyEvent({ type: "room_updated", room });
    if (activeId === id) {
      selectRoom(room.id);
      draft.focus();
    }
  } catch (error) {
    if (activeId === id) showError(composerPanel === "model-toggle" ? "model-error" : "inline-error", error);
  } finally {
    handoffPending = false;
    renderModelPicker();
  }
}

function fileSize(bytes) {
  if (bytes < 1024) return `${bytes} Б`;
  const unit = bytes < 1024 ** 2 ? [1024, "КиБ"] : [1024 ** 2, "МиБ"];
  return `${new Intl.NumberFormat("ru", { maximumFractionDigits: 1 }).format(bytes / unit[0])} ${unit[1]}`;
}

const draftPreviewUrls = new Map(); // File -> blob: URL; один URL на файл, пока он в черновике
const imageFileName = /\.(png|jpe?g|gif|webp|bmp|svg|avif|ico)$/i;

function isImageAttachment(file) {
  if (!file) return false;
  if (file.is_image) return true;
  if (typeof file.type === "string" && file.type.startsWith("image/")) return true;
  return imageFileName.test(file.name || "");
}

function draftPreviewUrl(file) {
  let url = draftPreviewUrls.get(file);
  if (!url) {
    url = URL.createObjectURL(file);
    draftPreviewUrls.set(file, url);
  }
  return url;
}

function draftFileIsLive(file) {
  for (const entries of pendingFiles.values()) {
    if (entries.some((entry) => entry.file === file)) return true;
  }
  return false;
}

// Черновики нельзя открыть в панели (у них ещё нет пути), поэтому URL живёт только пока файл в черновике.
function pruneDraftPreviewUrls() {
  for (const [file, url] of draftPreviewUrls) {
    if (draftFileIsLive(file)) continue;
    URL.revokeObjectURL(url);
    draftPreviewUrls.delete(file);
  }
}

function attachmentChip(file, remove) {
  // Чип принадлежит чату, который был активен при построении: активный чат может смениться до клика.
  const roomId = activeId;
  const image = isImageAttachment(file);
  const chip = node("span", "attachment-chip");
  const icon = node("span", "", "↗");
  const name = node("span", "file-name", file.name);
  name.title = file.name;
  let thumb = null;
  if (image) {
    const source = remove
      ? draftPreviewUrl(file)
      : file.path && roomId ? viewerSource(roomId, file.path, "image") : "";
    if (source) {
      thumb = node("img", "attachment-thumb");
      thumb.alt = "";
      thumb.decoding = "async";
      thumb.loading = "lazy";
      thumb.src = source;
      thumb.addEventListener("error", () => {
        thumb.remove();
        chip.classList.remove("has-image");
        chip.prepend(icon);
      });
      chip.classList.add("has-image");
      chip.append(thumb);
    }
  }
  if (!thumb) chip.append(icon);
  chip.append(name, node("span", "file-size", fileSize(file.size)));
  if (!remove && file.path) {
    chip.classList.add("attachment-open");
    chip.tabIndex = 0;
    chip.setAttribute("role", "button");
    chip.title = `Открыть ${file.name} в панели`;
    const open = () => openInViewer(file.path, file.name);
    chip.addEventListener("click", open);
    chip.addEventListener("keydown", (event) => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); open(); } });
  }
  if (remove) {
    const button = node("button", "", "×");
    button.type = "button";
    button.setAttribute("aria-label", `Убрать ${file.name}`);
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      remove();
    });
    chip.append(button);
  }
  return chip;
}

function attachmentPreview(file, roomId, remove) {
  const kind = file.is_image ? "image" : viewerKind(file.name);
  if (!["image", "video", "audio"].includes(kind) || (!remove && (!roomId || !file.path))) {
    return attachmentChip(file, remove);
  }
  const card = node("div", `attachment-preview attachment-preview-${kind}`);
  const media = node({ image: "img", video: "video", audio: "audio" }[kind]);
  if (kind === "image") {
    media.alt = file.name;
    media.loading = "lazy";
  } else {
    media.controls = true;
    media.preload = "metadata";
    media.setAttribute("aria-label", file.name);
    if (kind === "video") media.playsInline = true;
  }
  media.addEventListener("error", () => card.replaceWith(attachmentChip(file, remove)), { once: true });
  if (kind === "image" && !remove) {
    const open = node("button", "attachment-image-button");
    open.type = "button";
    open.setAttribute("aria-label", `Открыть ${file.name} в панели`);
    open.addEventListener("click", () => openInViewer(file.path, file.name));
    open.append(media);
    card.append(open);
  } else {
    card.append(media);
  }
  if (remove) {
    const button = node("button", "attachment-remove", "×");
    button.type = "button";
    button.setAttribute("aria-label", `Убрать ${file.name}`);
    button.addEventListener("click", remove);
    card.append(button);
    const url = URL.createObjectURL(file);
    draftMediaUrls.push(url);
    media.src = url;
  } else {
    media.src = viewerSource(roomId, file.path, kind);
  }
  return card;
}

const draftMediaUrls = [];

function renderDraftFiles() {
  const id = activeId;
  const container = $("draft-files");
  const files = pendingFiles.get(id) || [];
  pruneDraftPreviewUrls();
  container.replaceChildren();
  for (const url of draftMediaUrls.splice(0)) URL.revokeObjectURL(url);
  container.hidden = !files.length;
  for (const entry of files) {
    container.append(attachmentPreview(entry.file, id, () => {
      if (sending.has(id)) return;
      pendingFiles.set(id, files.filter((item) => item !== entry));
      renderDraftFiles();
      renderControls();
    }));
  }
  for (const button of container.querySelectorAll("button")) button.disabled = sending.has(id);
}

async function uploadFiles(id, files) {
  const ids = [];
  for (const entry of files) {
    if (!entry.id) {
      const query = new URLSearchParams({ name: entry.file.name });
      const response = await request(roomPath(id, `/attachments?${query}`), "POST", entry.file, "application/octet-stream");
      entry.id = response.id;
    }
    ids.push(entry.id);
  }
  return ids;
}

function addPickedFiles(event) {
  const id = pickedForRoom;
  const files = [...event.target.files];
  event.target.value = "";
  pickedForRoom = null;
  if ((id !== null && !rooms.has(id)) || sending.has(id)) return;
  const accepted = files.filter((file) => file.size <= fileLimit);
  const previous = pendingFiles.get(id) || [];
  pendingFiles.set(id, [...previous, ...accepted.map((file) => ({ file }))]);
  if (activeId === id) {
    const rejected = files.filter((file) => file.size > fileLimit);
    showError("inline-error", rejected.length ? `Файлы больше 25 МиБ: ${rejected.map((file) => file.name).join(", ")}` : null);
    renderDraftFiles();
    renderControls();
  }
}

// Длинный вставленный текст не раздувает поле ввода, а прикрепляется файлом paste.txt (как в bb).
const PASTE_MIN_CHARS = 1000;
const PASTE_MIN_LINES = 15;

function uniqueAttachmentName(files, wanted) {
  const taken = new Set(files.map((entry) => entry.file.name));
  if (!taken.has(wanted)) return wanted;
  const dot = wanted.lastIndexOf(".");
  const stem = dot > 0 ? wanted.slice(0, dot) : wanted;
  const ext = dot > 0 ? wanted.slice(dot) : "";
  for (let index = 2; ; index++) {
    const candidate = `${stem}-${index}${ext}`;
    if (!taken.has(candidate)) return candidate;
  }
}

function handleDraftPaste(event) {
  const id = activeId;
  if ((id !== null && (!rooms.has(id) || rooms.get(id).workflow)) || sending.has(id)) return;
  const data = event.clipboardData;
  if (!data) return;
  const pastedFiles = [...(data.files || [])];
  const text = data.getData("text/plain") || "";
  const longText = text.length >= PASTE_MIN_CHARS || text.split("\n").length >= PASTE_MIN_LINES;
  if (!pastedFiles.length && !longText) return;
  event.preventDefault();
  const current = pendingFiles.get(id) || [];
  const added = [];
  const rejected = [];
  for (const file of pastedFiles) {
    if (file.size > fileLimit) { rejected.push(file.name || "файл"); continue; }
    const wanted = file.name && file.name !== "image.png" ? file.name : file.type.startsWith("image/") ? `image.${file.type.slice(6) || "png"}` : "file";
    added.push({ file: new File([file], uniqueAttachmentName([...current, ...added], wanted), { type: file.type }) });
  }
  if (longText) {
    const blob = new File([text], uniqueAttachmentName([...current, ...added], "paste.txt"), { type: "text/plain" });
    if (blob.size > fileLimit) rejected.push("paste.txt");
    else added.push({ file: blob });
  }
  pendingFiles.set(id, [...current, ...added]);
  showError("inline-error", rejected.length ? `Больше 25 МиБ: ${rejected.join(", ")}` : null);
  renderDraftFiles();
  renderControls();
}


// ---- Навыки, автоматизации и плагины из меню «＋» ----
let skillsCache = null;

function drawSkills() {
  const list = $("skills-list");
  const query = $("skills-search").value.trim().toLocaleLowerCase();
  list.replaceChildren();
  const labels = { claude: "Claude", codex: "Codex", project: "Проект" };
  const matches = (skillsCache || []).filter((skill) => !query || `${skill.name} ${skill.description}`.toLocaleLowerCase().includes(query));
  for (const skill of matches) {
    const button = node("button", "skill-item");
    button.type = "button";
    button.append(node("strong", "", skill.name), node("small", "", labels[skill.source] || skill.source));
    if (skill.description) button.append(node("span", "skill-description", skill.description));
    button.addEventListener("click", () => {
      const text = `Используй навык «${skill.name}»: `;
      draft.value = draft.value ? `${draft.value.trimEnd()}\n${text}` : text;
      draft.dispatchEvent(new Event("input", { bubbles: true }));
      $("skills-dialog").close();
      draft.focus();
    });
    list.append(button);
  }
  if (!matches.length) list.append(node("p", "settings-empty", skillsCache?.length ? "Ничего не найдено." : "Навыков не найдено. Они ищутся в ~/.claude/skills, ~/.codex/skills и .claude/skills проекта."));
}

async function openSkills() {
  closeComposerPopover();
  showError("skills-error", null);
  $("skills-search").value = "";
  $("skills-dialog").showModal();
  $("skills-list").replaceChildren(node("p", "settings-empty", "Загружаем…"));
  try {
    skillsCache = await request(`/api/skills${activeId ? `?room=${encodeURIComponent(activeId)}` : ""}`);
    drawSkills();
  } catch (error) {
    $("skills-list").replaceChildren();
    showError("skills-error", error);
  }
}

function openSettingsPage(id, missing) {
  closeComposerPopover();
  if (typeof settingsSections === "undefined" || !settingsSections.some(([key]) => key === id)) {
    showError("inline-error", missing);
    return;
  }
  openSettings(id);
}

function togglePlan() {
  if (sending.has(activeId)) return;
  if (plannedRooms.has(activeId)) plannedRooms.delete(activeId);
  else plannedRooms.add(activeId);
  closeComposerPopover();
  renderControls();
  draft.focus();
}

function insertPromptText(text, dialog) {
  if (promptRoom !== activeId) return;
  const start = draft.selectionStart;
  const end = draft.selectionEnd;
  draft.setRangeText(text, start, end, "end");
  drafts.set(activeId, draft.value);
  dialog.close();
  renderControls();
  draft.focus();
}

function promptSection(title) {
  const section = node("section", "prompt-section");
  section.append(node("h3", "prompt-section-title", title));
  return section;
}

async function installedPluginPrompts() {
  const invoke = window.__TAURI__?.core?.invoke;
  if (!invoke) return [];
  try {
    const snapshot = await invoke("extensions_list");
    return snapshot.installed
      .filter((entry) => entry.enabled)
      .flatMap((entry) => entry.plugin.prompts.map((prompt) => ({ ...prompt, plugin: entry.plugin.name })));
  } catch {
    return [];
  }
}

async function renderPrompts() {
  const dialog = $("prompts-dialog");
  showError("prompt-error", null);
  const list = $("prompt-list");
  list.replaceChildren(node("p", "empty-panel", "Загружаем…"));
  try {
    const [entries, history, plugins] = await Promise.all([
      request("/api/prompts"),
      request("/api/prompts/history").catch(() => []),
      installedPluginPrompts()
    ]);
    if (!dialog.open) return;
    list.replaceChildren();

    const saved = promptSection("Сохранённые");
    if (!entries.length) saved.append(node("p", "empty-panel", "Пока нет. Напишите текст в поле чата и нажмите «Сохранить текущий текст» ниже."));
    for (const entry of entries) {
      const row = node("div", "prompt-row");
      const insert = node("button", "prompt-insert", entry.title);
      const remove = node("button", "icon-button prompt-remove", "×");
      insert.title = entry.text;
      remove.setAttribute("aria-label", `Удалить промпт ${entry.title}`);
      insert.type = remove.type = "button";
      insert.addEventListener("click", () => insertPromptText(entry.text, dialog));
      remove.addEventListener("click", () => confirmPromptRemoval(row, entry, remove));
      row.append(insert, remove);
      saved.append(row);
    }
    list.append(saved);

    if (plugins.length) {
      const fromPlugins = promptSection("Из плагинов");
      for (const prompt of plugins) {
        const row = node("div", "prompt-row");
        const insert = node("button", "prompt-insert", prompt.title);
        insert.type = "button";
        insert.title = prompt.text;
        insert.append(node("small", "prompt-source", prompt.plugin));
        insert.addEventListener("click", () => insertPromptText(prompt.text, dialog));
        row.append(insert);
        fromPlugins.append(row);
      }
      list.append(fromPlugins);
    } else if (window.__TAURI__?.core?.invoke) {
      const hint = promptSection("Из плагинов");
      hint.append(node("p", "empty-panel", "Установите плагины в меню «＋» → Плагины, и их шаблоны появятся здесь."));
      list.append(hint);
    }

    if (history.length) {
      const recent = promptSection("Недавние");
      for (const item of history.slice(0, 15)) {
        const row = node("div", "prompt-row");
        const insert = node("button", "prompt-insert", item.text.replace(/\s+/g, " ").slice(0, 90));
        insert.type = "button";
        insert.title = `${item.room_title}\n\n${item.text}`;
        insert.addEventListener("click", () => insertPromptText(item.text, dialog));
        const star = node("button", "icon-button prompt-remove", "☆");
        star.type = "button";
        star.title = "Сохранить в список";
        star.setAttribute("aria-label", "Сохранить в список");
        star.addEventListener("click", async () => {
          star.disabled = true;
          try {
            await request("/api/prompts", "POST", { title: item.text.replace(/\s+/g, " ").slice(0, 60), text: item.text });
            if (dialog.open) await renderPrompts();
          } catch (error) {
            star.disabled = false;
            showError("prompt-error", error);
          }
        });
        row.append(insert, star);
        recent.append(row);
      }
      list.append(recent);
    }
  } catch (error) {
    list.replaceChildren();
    showError("prompt-error", error);
  }
}

function confirmPromptRemoval(row, entry, remove) {
  if (row.querySelector(".prompt-confirm")) return;
  const confirm = node("button", "icon-button prompt-confirm", "Удалить");
  const cancel = node("button", "icon-button", "Отмена");
  confirm.type = cancel.type = "button";
  remove.hidden = true;
  row.append(confirm, cancel);
  cancel.focus();
  cancel.addEventListener("click", () => {
    confirm.remove();
    cancel.remove();
    remove.hidden = false;
    remove.focus();
  });
  confirm.addEventListener("click", async () => {
    if (promptsBusy) return;
    promptsBusy = confirm.disabled = cancel.disabled = true;
    try {
      await request(`/api/prompts/${encodeURIComponent(entry.id)}`, "DELETE");
      await renderPrompts();
    } catch (error) {
      showError("prompt-error", error);
    } finally {
      promptsBusy = confirm.disabled = cancel.disabled = false;
    }
  });
}

function initializeComposer() {
  for (const key of Object.keys(composerPanels)) {
    $(key).addEventListener("click", async () => {
      const id = activeId || await createQuickChat(newChatWorkspace || defaultWorkspace, null, { fromComposer: true });
      if (id && activeId === id) showComposerPopover(key);
    });
  }
  for (const [mode, [label]] of Object.entries(permissions)) {
    const button = node("button", `permission-option ${mode}`);
    const check = node("span", "permission-check", "✓");
    check.setAttribute("aria-hidden", "true");
    button.type = "button";
    button.dataset.permission = mode;
    button.append(node("strong", "", label), check, node("span", "permission-description"));
    button.addEventListener("click", () => {
      const current = composerAgentSettings(rooms.get(activeId))?.permission;
      if (mode === "full" && current !== mode) {
        showError("permission-error", null);
        $("permission-confirm").hidden = false;
        $("cancel-full-permission").focus();
      } else {
        $("permission-confirm").hidden = true;
        void savePermission(mode);
      }
    });
    $("permission-options").append(button);
  }
  $("permission-options").addEventListener("keydown", (event) => {
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    const options = [...$("permission-options").querySelectorAll("button:enabled:not([hidden])")];
    const index = options.indexOf(event.target);
    if (index < 0) return;
    const positions = { ArrowDown: (index + 1) % options.length, ArrowUp: (index + options.length - 1) % options.length, Home: 0, End: options.length - 1 };
    event.preventDefault();
    options[positions[event.key]].focus();
  });
  $("cancel-full-permission").addEventListener("click", cancelFullPermission);
  $("confirm-full-permission").addEventListener("click", () => {
    if (!$("permission-confirm").hidden) void savePermission("full");
  });
  $("model-search").addEventListener("input", () => {
    $("model-options").scrollTop = 0;
    renderModelPicker();
  });
  $("model-search").addEventListener("keydown", (event) => {
    if (event.isComposing || !["Enter", "ArrowDown"].includes(event.key)) return;
    event.preventDefault();
    const first = $("model-options").querySelector("button:enabled");
    if (event.key === "Enter") first?.click();
    else first?.focus();
  });
  $("fast-mode").addEventListener("change", (event) => {
    void changeModelSettings({ fast: event.target.checked }, event.target);
  });
  $("handoff").addEventListener("click", () => {
    switchModelEditor(composerAgent, true);
    $("model-search").focus();
  });
  $("cancel-handoff").addEventListener("click", () => {
    switchModelEditor(composerAgent, false);
    $("model-search").focus();
  });
  $("confirm-handoff").addEventListener("click", () => {
    if (modelEdit?.handoff) void handoffComposer(modelEdit);
  });
  $("composer-model-panel").addEventListener("click", async (event) => {
    const agent = event.target.closest("[data-picker-agent]")?.dataset.pickerAgent;
    const edit = modelEdit;
    if (!agent || !edit || edit.agent === agent) return;
    if (!edit.handoff) {
      const external = providerInfo.get(agent)?.visible_models || providerInfo.get(edit.agent)?.visible_models;
      if (external && !await changeComposerTarget(agent)) return;
      if (modelEdit !== edit) return;
      composerAgent = agent;
      renderControls();
    }
    switchModelEditor(agent, edit.handoff);
  });
  $("toggle-plan").addEventListener("click", togglePlan);
  $("plan-chip").addEventListener("click", togglePlan);
  $("attach-files").addEventListener("click", () => {
    pickedForRoom = activeId;
    closeComposerPopover(true);
    $("attachments-picker").click();
  });
  $("attachments-picker").addEventListener("change", addPickedFiles);
  draft.addEventListener("paste", handleDraftPaste);
  $("open-skills").addEventListener("click", () => void openSkills());
  $("close-skills").addEventListener("click", () => $("skills-dialog").close());
  $("skills-search").addEventListener("input", drawSkills);
  $("open-automations").addEventListener("click", () => openSettingsPage("automations", "Автоматизации пока недоступны"));
  $("open-plugins").addEventListener("click", async () => {
    let page = "extensions";
    try {
      const snapshot = await window.__TAURI__.core.invoke("extensions_list");
      if (!snapshot.installed.length) page = "marketplaces";
    } catch { /* откроем список установленных */ }
    openSettingsPage(page, "Раздел плагинов недоступен");
  });
  $("open-prompts").addEventListener("click", () => {
    closeComposerPopover();
    promptRoom = activeId;
    const form = $("prompt-form");
    form.reset();
    $("save-prompt").disabled = !draft.value.trim();
    $("prompts-dialog").showModal();
    void renderPrompts();
  });
  $("close-prompts").addEventListener("click", () => $("prompts-dialog").close());
  $("prompt-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    if (promptsBusy || promptRoom !== activeId || !draft.value.trim()) return;
    const submit = $("save-prompt");
    promptsBusy = submit.disabled = true;
    showError("prompt-error", null);
    try {
      await request("/api/prompts", "POST", { title: event.target.elements.title.value.trim(), text: draft.value.trim() });
      event.target.reset();
      await renderPrompts();
    } catch (error) {
      showError("prompt-error", error);
    } finally {
      promptsBusy = submit.disabled = false;
    }
  });
  document.addEventListener("pointerdown", (event) => {
    if (composerPanel && !($(composerPanel).contains(event.target) || $(composerPanels[composerPanel]).contains(event.target))) {
      closeComposerPopover();
    }
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && composerPanel) {
      if (composerPanel === "permission-toggle" && !$("permission-confirm").hidden && !agentWritePending) cancelFullPermission();
      else closeComposerPopover(true);
      event.preventDefault();
    }
  });
}
const companionComposer = document.getElementById("composer");
const companionConversation = companionComposer.closest(".conversation");
const companionDock = companionComposer.querySelector(".composer-companions");
let companionDrag;

companionDock.addEventListener("pointerdown", (event) => {
  const companion = event.target.closest(".composer-companion");
  if (!companion || !event.isPrimary || event.button !== 0 || companionDrag) return;
  const frame = companionComposer.getBoundingClientRect();
  const bounds = companion.getBoundingClientRect();
  const previous = Number(companion.dataset.offset || 0);
  companionDrag = {
    companion, id: event.pointerId, x: event.clientX, y: event.clientY,
    previous, offset: previous,
    min: previous + frame.left - bounds.left + 5,
    max: previous + frame.right - bounds.right - 5,
  };
  companion.setPointerCapture(event.pointerId);
  companion.classList.add("dragging");
  event.preventDefault();
});

companionDock.addEventListener("pointermove", (event) => {
  const drag = companionDrag;
  if (!drag || drag.id !== event.pointerId) return;
  drag.offset = Math.max(drag.min, Math.min(drag.max, drag.previous + event.clientX - drag.x));
  drag.companion.style.setProperty("--companion-x", `${drag.offset}px`);
  drag.companion.style.setProperty("--companion-y", `${Math.min(16, event.clientY - drag.y)}px`);
});

for (const type of ["pointerup", "pointercancel", "lostpointercapture"]) {
  companionDock.addEventListener(type, (event) => {
    const drag = companionDrag;
    if (!drag || drag.id !== event.pointerId) return;
    companionDrag = null;
    const offset = type === "pointerup" ? drag.offset : drag.previous;
    drag.companion.dataset.offset = String(offset);
    drag.companion.style.setProperty("--companion-x", `${offset}px`);
    drag.companion.classList.remove("dragging");
    drag.companion.style.removeProperty("--companion-y");
  });
}

new ResizeObserver(() => {
  const frame = companionComposer.getBoundingClientRect();
  for (const companion of companionDock.children) {
    if (companion === companionDrag?.companion || !companion.dataset.offset) continue;
    const bounds = companion.getBoundingClientRect();
    const correction = Math.max(0, frame.left + 5 - bounds.left)
      - Math.max(0, bounds.right - frame.right + 5);
    if (!bounds.width || !correction) continue;
    const offset = Number(companion.dataset.offset) + correction;
    companion.dataset.offset = String(offset);
    companion.style.setProperty("--companion-x", `${offset}px`);
  }
}).observe(companionComposer);

let rippleFrame = 0;
let ripplePointer;
const reducedComposerMotion = matchMedia("(prefers-reduced-motion: reduce)");
const rippleCanvas = companionConversation.querySelector(".home-ripple");
const rippleContext = rippleCanvas.getContext("2d");
const rippleBase = document.createElement("canvas");
const rippleBaseContext = rippleBase.getContext("2d");
const rippleWaves = [];
const rippleGlyphs = "0123456789abcdefghjkmnpqrstuvwxyz";
const rippleColumnWidth = 7;
const rippleRowHeight = 15;
let ripplePaint = 0;
let ripplePalette;
let lastRippleTime = 0;
let lastRipplePoint;
let rippleDistance = 0;
let rippleLight;

function prepareRippleContext(context, scale, color) {
  context.setTransform(scale, 0, 0, scale, 0, 0);
  context.font = '10px "Cascadia Mono", Consolas, monospace';
  context.textBaseline = "middle";
  context.fillStyle = color;
}

function drawRippleGlyph(context, column, row, phase, opacity) {
  const index = (column * 23 + row * 17 + (column * row) % 29 + phase) % rippleGlyphs.length;
  context.globalAlpha = opacity;
  context.fillText(rippleGlyphs[index], column * rippleColumnWidth, row * rippleRowHeight + 5);
}

function paintRippleBase(width, height, scale, color, phase) {
  rippleBase.width = rippleCanvas.width;
  rippleBase.height = rippleCanvas.height;
  prepareRippleContext(rippleBaseContext, scale, color);
  const columns = Math.ceil(width / rippleColumnWidth);
  const rows = Math.ceil(height / rippleRowHeight);
  for (let row = 0; row < rows; row++) {
    for (let column = 0; column < columns; column++) {
      const patch = Math.sin(column * .16 + row * .1 + Math.sin(phase * .22) * .55)
        * Math.cos(row * .31 - column * .09 + Math.cos(phase * .18) * .45);
      if (patch < -.25) continue;
      const feather = Math.min(1, column / 9, (columns - column) / 9, (rows - row) / 5);
      const glyphPhase = (column + row * 3) % 17 < 3 ? phase : 0;
      drawRippleGlyph(rippleBaseContext, column, row, glyphPhase, feather * (.025 + .082 * Math.max(0, patch)));
    }
  }
}

function paintHomeRipple(now) {
  ripplePaint = 0;
  const width = rippleCanvas.clientWidth;
  const height = rippleCanvas.clientHeight;
  if (!width || !height || reducedComposerMotion.matches || !rippleContext || !rippleBaseContext) {
    rippleWaves.length = 0;
    rippleLight = null;
    rippleContext?.clearRect(0, 0, rippleCanvas.width, rippleCanvas.height);
    return;
  }
  const scale = Math.min(1.5, devicePixelRatio || 1);
  const lightMode = document.documentElement.dataset.mode === "light";
  const color = lightMode ? "#315a95" : "#a8cfed";
  if (rippleCanvas.width !== Math.round(width * scale) || rippleCanvas.height !== Math.round(height * scale) || ripplePalette !== color) {
    rippleCanvas.width = Math.round(width * scale);
    rippleCanvas.height = Math.round(height * scale);
    ripplePalette = color;
    paintRippleBase(width, height, scale, color, Math.floor(now / 650));
  }
  prepareRippleContext(rippleContext, scale, color);
  rippleContext.clearRect(0, 0, width, height);
  rippleContext.drawImage(rippleBase, 0, 0, width, height);
  if (rippleLight) {
    const glow = rippleContext.createRadialGradient(rippleLight.x, rippleLight.y, 0, rippleLight.x, rippleLight.y, 215);
    glow.addColorStop(0, lightMode ? "#6597ce14" : "#6fbcf324");
    glow.addColorStop(1, "#6fbcf300");
    rippleContext.fillStyle = glow;
    rippleContext.fillRect(0, 0, width, height);
    rippleContext.fillStyle = color;
  }
  for (let index = rippleWaves.length - 1; index >= 0; index--) {
    const wave = rippleWaves[index];
    const progress = (now - wave.start) / wave.duration;
    if (progress >= 1) {
      rippleWaves.splice(index, 1);
      continue;
    }
    const radius = 8 + wave.reach * (1 - (1 - Math.max(0, progress)) ** 1.65);
    const band = wave.reach * .25;
    const extent = radius + band;
    const firstColumn = Math.max(0, Math.floor((wave.x - extent) / rippleColumnWidth));
    const lastColumn = Math.min(Math.ceil(width / rippleColumnWidth), Math.ceil((wave.x + extent) / rippleColumnWidth));
    const firstRow = Math.max(0, Math.floor((wave.y - extent * .8) / rippleRowHeight));
    const lastRow = Math.min(Math.ceil(height / rippleRowHeight), Math.ceil((wave.y + extent * .8) / rippleRowHeight));
    for (let row = firstRow; row < lastRow; row++) {
      for (let column = firstColumn; column < lastColumn; column++) {
        const x = column * rippleColumnWidth;
        const y = row * rippleRowHeight;
        const distance = Math.hypot(x - wave.x, (y - wave.y) / .8);
        const envelope = Math.max(0, 1 - Math.abs(distance - radius) / band);
        if (envelope < .12) continue;
        drawRippleGlyph(rippleContext, column, row, Math.floor(progress * 6), envelope * (1 - progress) ** 1.7 * wave.strength);
      }
    }
  }
  rippleContext.globalAlpha = 1;
  if (rippleWaves.length) ripplePaint = requestAnimationFrame(paintHomeRipple);
}

function scheduleRipplePaint() {
  if (!ripplePaint) ripplePaint = requestAnimationFrame(paintHomeRipple);
}

new ResizeObserver(scheduleRipplePaint).observe(rippleCanvas);
new MutationObserver(scheduleRipplePaint).observe(document.documentElement, {
  attributes: true, attributeFilter: ["data-mode"],
});
reducedComposerMotion.addEventListener("change", scheduleRipplePaint);
setInterval(() => {
  if (document.hidden || reducedComposerMotion.matches || !rippleCanvas.clientWidth || !ripplePalette) return;
  const scale = Math.min(1.5, devicePixelRatio || 1);
  paintRippleBase(rippleCanvas.clientWidth, rippleCanvas.clientHeight, scale, ripplePalette, Math.floor(performance.now() / 650));
  scheduleRipplePaint();
}, 650);

function addHomeRipple(x, y, press = false) {
  if (!rippleContext || reducedComposerMotion.matches || !rippleCanvas.clientWidth) return;
  const now = performance.now();
  const distance = lastRipplePoint ? Math.hypot(x - lastRipplePoint.x, y - lastRipplePoint.y) : 0;
  const speed = 1000 * distance / Math.max(4, now - lastRippleTime);
  lastRippleTime = now;
  lastRipplePoint = { x, y };
  rippleLight = lastRipplePoint;
  scheduleRipplePaint();
  if (!press) {
    rippleDistance = speed >= 220 ? rippleDistance + distance : rippleDistance * .8;
    if (rippleDistance < 42) return;
    rippleDistance %= 42;
  }
  if (rippleWaves.length >= 12) rippleWaves.shift();
  rippleWaves.push({ x, y, start: now, duration: press ? 970 : 540, reach: press ? 235 : 110, strength: press ? .44 : Math.min(.25, .10 + speed / 10000) });
}

companionConversation.addEventListener("pointermove", (event) => {
  if (reducedComposerMotion.matches || !companionConversation.querySelector(".start-screen")) return;
  ripplePointer = { x: event.clientX, y: event.clientY };
  if (rippleFrame) return;
  rippleFrame = requestAnimationFrame(() => {
    rippleFrame = 0;
    const bounds = companionConversation.getBoundingClientRect();
    const composerBounds = companionComposer.getBoundingClientRect();
    const { x, y } = ripplePointer;
    addHomeRipple(x - bounds.left, y - bounds.top);
    const reflection = Math.max(0, Math.min(1, (x - composerBounds.left) / composerBounds.width));
    const overComposer = x >= composerBounds.left && x <= composerBounds.right
      && y >= composerBounds.top - 22 && y <= composerBounds.bottom;
    if (overComposer) companionComposer.style.setProperty("--composer-pointer-x", `${reflection * 100}%`);
    companionComposer.classList.toggle("reflection-active", overComposer);
  });
});
companionConversation.addEventListener("pointerdown", (event) => {
  if (event.button !== 0 || !event.isPrimary) return;
  const bounds = companionConversation.getBoundingClientRect();
  addHomeRipple(event.clientX - bounds.left, event.clientY - bounds.top, true);
});
companionConversation.addEventListener("pointerleave", () => {
  cancelAnimationFrame(rippleFrame);
  rippleFrame = 0;
  lastRipplePoint = null;
  rippleDistance = 0;
  rippleLight = null;
  scheduleRipplePaint();
  companionComposer.classList.remove("reflection-active");
});
