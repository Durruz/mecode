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

function modelEntry(agent, id) {
  const entries = modelCatalog?.[agent] || [];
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

function composerAgentSettings(room) {
  if (!room) return null;
  return room.agents?.[composerAgent] || (!agents.includes(composerAgent) ? acpDefaults : null);
}

function renderComposerControls(room) {
  const settings = composerAgentSettings(room);
  const hasModels = providerInfo.get(composerAgent)?.capabilities.models ?? agents.includes(composerAgent);
  const effective = effectivePermission(settings, room);
  const effort = settings?.effort || "";
  $("model-dot").className = `agent-dot ${composerAgent}`;
  $("model-current").textContent = `${names[composerAgent]} · ${modelLabel(composerAgent, settings?.model || "")}`;
  const effortLabel = effortLabels[effort] || effort || "Авто";
  $("effort-current").textContent = effortLabel;
  const modelSummary = [$("model-current").textContent, effortLabel].filter(Boolean).join(" · ");
  $("model-toggle").title = `Выбрать модель и уровень рассуждения. Сейчас: ${modelSummary}`;
  $("model-toggle").hidden = !hasModels;
  $("model-toggle").disabled = !hasModels || !settings || room.workflow || !connected;
  if (!hasModels && composerPanel === "model-toggle") closeComposerPopover();
  $("permission-toggle").disabled = !settings || room.workflow || !connected;
  $("permission-toggle").classList.toggle("full-access", effective === "full");
  $("permission-current").textContent = permissionLabel(composerAgent, effective);
  $("permission-toggle").title = `Выбрать режим доступа. Сейчас: ${$("permission-current").textContent}`;
  if (composerPanel === "permission-toggle") {
    if (permissionAgent === composerAgent) renderPermissionPicker(settings);
    else closeComposerPopover();
  }
  $("context-toggle").disabled = !room;
  $("tools-toggle").disabled = !room || room.workflow || !connected;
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
      : (agent === "claude" && claudePermissionDescriptions[mode]) || permissions[mode][1];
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
  if (!room?.agents?.[agent]) return;
  const edit = { id: activeId, agent, ...room.agents[agent], loading: true, handoff };
  modelEdit = edit;
  showError("model-error", null);
  renderModelPicker();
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
  const entries = [...(modelCatalog?.[edit.agent] || [])];
  if (!entries.some((entry) => entry.id === "")) entries.unshift({ id: "", name: "По умолчанию" });
  if (edit.model && !entries.some((entry) => entry.id === edit.model)) entries.push({ id: edit.model, name: edit.model });
  const search = $("model-search").value.trim().toLowerCase();
  const busy = edit.loading || agentWritePending || handoffPending;
  $("handoff-mode").hidden = !edit.handoff;
  $("cancel-handoff").disabled = handoffPending;
  $("handoff").hidden = edit.handoff;
  $("confirm-handoff").hidden = !edit.handoff;
  $("confirm-handoff").disabled = busy || !connected;
  for (const tab of document.querySelectorAll("[data-picker-agent]")) {
    tab.setAttribute("aria-pressed", String(tab.dataset.pickerAgent === edit.agent));
    tab.disabled = agentWritePending || handoffPending;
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
    const check = node("span", "model-check", edit.model === entry.id ? "✓" : "");
    check.setAttribute("aria-hidden", "true");
    item.append(node("span", "", entry.name), check);
    item.addEventListener("click", () => {
      if (edit.model !== entry.id) {
        void changeModelSettings({ model: entry.id, effort: "", fast: Boolean(edit.fast && entry.fast) }, item);
      }
    });
    list.append(item);
  }
  list.scrollTop = scrollTop;
  levels.replaceChildren();
  const efforts = new Set(["", ...(activeModel?.efforts || [])]);
  if (edit.effort) efforts.add(edit.effort);
  for (const value of efforts) {
    const defaultName = effortLabels[activeModel?.default_effort] || activeModel?.default_effort;
    const label = value ? (effortLabels[value] || value) : "Авто";
    const chip = node("button", "reason-chip", label);
    if (!value && defaultName) chip.title = `По умолчанию: ${defaultName}`;
    chip.type = "button";
    chip.disabled = busy;
    chip.dataset.effort = value;
    chip.setAttribute("aria-pressed", String(edit.effort === value));
    chip.addEventListener("click", () => {
      if (edit.effort !== value) void changeModelSettings({ effort: value }, chip);
    });
    levels.append(chip);
  }
  $("fast-option").hidden = !activeModel?.fast || !settingsPreferences.allowFast;
  $("fast-mode").disabled = busy;
  $("fast-mode").checked = Boolean(edit.fast && activeModel?.fast);
  $("handoff").disabled = busy || !connected;
}

async function changeModelSettings(change, trigger) {
  const edit = modelEdit;
  if (!edit || edit.loading || agentWritePending || handoffPending || !connected) return;
  const { id, agent } = edit;
  const current = rooms.get(id)?.agents?.[agent];
  if (!current) return;
  const parent = trigger.parentElement;
  const dataKey = trigger.dataset.model !== undefined ? "model" : "effort";
  const value = trigger.dataset[dataKey];
  const restoreFocus = () => {
    if (value === undefined) $("fast-mode").focus({ preventScroll: true });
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
    Object.assign(edit, rooms.get(id)?.agents?.[agent] || current);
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

function attachmentChip(file, remove) {
  const chip = node("span", "attachment-chip");
  const name = node("span", "file-name", file.name);
  name.title = file.name;
  chip.append(node("span", "", "↗"), name, node("span", "file-size", fileSize(file.size)));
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
    button.addEventListener("click", remove);
    chip.append(button);
  }
  return chip;
}

function renderDraftFiles() {
  const id = activeId;
  const container = $("draft-files");
  const files = pendingFiles.get(id) || [];
  container.replaceChildren();
  container.hidden = !files.length;
  for (const entry of files) {
    container.append(attachmentChip(entry.file, () => {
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
  if (!rooms.has(id) || sending.has(id)) return;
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
  if (!id || !rooms.has(id) || rooms.get(id).workflow || sending.has(id)) return;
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
  if (!activeId || sending.has(activeId)) return;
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
  for (const key of Object.keys(composerPanels)) $(key).addEventListener("click", () => showComposerPopover(key));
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
  for (const button of document.querySelectorAll("[data-picker-agent]")) {
    button.addEventListener("click", () => {
      const agent = button.dataset.pickerAgent;
      if (!modelEdit || modelEdit.agent === agent) return;
      if (!modelEdit.handoff) {
        composerAgent = agent;
        renderControls();
      }
      switchModelEditor(agent, modelEdit.handoff);
    });
  }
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
