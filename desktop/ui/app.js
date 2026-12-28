"use strict";

const apiBase = window.MECODE_API;
// Меняются при каждом запуске. `files` открывает только файлы чата: он виден в адресах картинок и страниц.
const apiKeys = window.MECODE_KEYS || { api: "", files: "" };
const agents = ["claude", "codex"];
const messageAgents = [...agents, "acp"];
const names = { user: tr("Вы"), claude: "Claude", codex: "Codex", acp: "ACP", system: tr("Система") };
const initials = { user: tr("В"), claude: "Cl", codex: "Cx", acp: "Ac", system: "·" };
const mentions = [
  { token: "@claude", label: "Claude" },
  { token: "@codex", label: "Codex" },
  { token: "@acp", label: tr("ACP-агент") },
  { token: "@all", label: tr("Все агенты") }
];
let acpProfiles = [];
let providerInfo = new Map();
let profileTargetSignature = "";
let agentStopsSignature = "";

async function loadAcpProfiles() {
  const providers = await request("/api/providers");
  providerInfo = new Map(providers.map((provider) => [provider.id, provider]));
  acpProfiles = providers.filter((provider) => provider.adapter === "acp" && provider.id !== "acp");
  messageAgents.splice(0, messageAgents.length, ...agents, "acp");
  if (composerAgent.startsWith("acp-") && !providerInfo.has(composerAgent)) {
    composerAgent = agents.find(id => providerInfo.get(id)?.enabled) || agents[0];
  }
  for (const profile of acpProfiles) {
    names[profile.id] = profile.name;
    initials[profile.id] = Array.from(profile.name).slice(0, 2).join("");
    if (!messageAgents.includes(profile.id)) messageAgents.push(profile.id);
  }
  applyDisabledAgents(providers.filter((provider) => !provider.enabled).map((provider) => provider.id));
  // Новые API-профили должны сразу получить фильтр в панели лимитов.
  if (typeof renderLimitTabs === "function") renderLimitTabs();
  if (typeof renderLimits === "function") renderLimits();
}

async function refreshProjectPermissions(id) {
  const snapshot = id ? [await request(roomPath(id))] : await request("/api/rooms");
  for (const updated of snapshot) {
    const room = rooms.get(updated.id);
    if (room?.workspace === updated.workspace) room.project_permissions = updated.project_permissions;
  }
  renderControls();
}

function renderProfileTargets(target, disabled) {
  const inline = $("profile-targets");
  const overflow = $("profile-overflow");
  const popup = $("profile-overflow-options");
  const profiles = [{ id: "acp", name: "ACP", enabled: !disabledAgentMap.acp }, ...acpProfiles];
  const options = profiles.filter((profile) => profile.enabled || profile.id === target).map(({ id, name, alias, enabled, visible_models }) => ({
    id, name, alias, enabled, label: visible_models && name.includes("/") ? name.split("/").at(-1) : name,
  }));
  const collapse = options.length > 2;
  const signature = JSON.stringify(options);
  if (signature !== profileTargetSignature) {
    profileTargetSignature = signature;
    inline.replaceChildren();
    popup.replaceChildren();
    for (const profile of options) {
      const label = node("label");
      label.title = profile.alias ? `${profile.name} (@${profile.alias})` : profile.name;
      const radio = node("input");
      radio.type = "radio";
      radio.name = "target";
      radio.value = profile.id;
      radio.dataset.unavailable = String(!profile.enabled);
      const chip = node("span", "target-chip");
      const dot = node("i", "agent-dot profile-dot");
      dot.setAttribute("aria-hidden", "true");
      chip.append(dot, node("span", "target-name", profile.enabled ? profile.label : tr`${profile.label} (отключён)`));
      label.append(radio, chip);
      (collapse ? popup : inline).append(label);
    }
  }
  inline.hidden = collapse || !options.length;
  overflow.hidden = !collapse;
  const selected = options.find((profile) => profile.id === target);
  overflow.classList.toggle("current", Boolean(selected));
  $("profile-overflow-label").textContent = selected?.label || tr("Агенты");
  const summary = overflow.querySelector("summary");
  summary.title = selected?.name || tr("Выбрать агента");
  summary.setAttribute("aria-disabled", String(disabled));
  if (disabled || !collapse) overflow.open = false;
  for (const radio of document.querySelectorAll('#profile-targets input, #profile-overflow-options input')) {
    radio.checked = radio.value === target;
    radio.disabled = disabled || radio.dataset.unavailable === "true";
  }
}

function renderAgentStops(room) {
  const active = [...new Set([...(room?.busy || []), ...(room?.queued || [])])];
  const signature = JSON.stringify([room?.id, connected, active.map((id) => [id, names[id]])]);
  if (signature === agentStopsSignature) return;
  agentStopsSignature = signature;
  const group = $("agent-stops");
  group.hidden = active.length < 2;
  group.replaceChildren();
  if (group.hidden) return;
  for (const id of active) {
    const button = node("button", "", tr`Стоп · ${names[id] || id}`);
    button.type = "button";
    button.disabled = !connected;
    button.addEventListener("click", async () => {
      button.disabled = true;
      try {
        await request(roomPath(room.id, `/agents/${encodeURIComponent(id)}/stop`), "POST");
      } catch (error) {
        showError("inline-error", error);
        button.disabled = false;
      }
    });
    group.append(button);
  }
}
let disabledAgentMap = {};
function applyDisabledAgents(list) {
  disabledAgentMap = Object.fromEntries((list || []).map((agent) => [agent, true]));
  document.documentElement.dataset.disabledAgents = (list || []).join(" ");
}
const $ = (id) => document.getElementById(id);
const rooms = new Map();
const history = new Map();
const drafts = textDrafts();
const streams = new Map();
// Состояние хода для карточки в чате: когда начался, что агент делает, когда последний раз подавал признаки жизни.
const turnInfo = new Map();
const STALL_SECONDS = 30;

function turnEntry(roomId, agent, create = false) {
  let byAgent = turnInfo.get(roomId);
  if (!byAgent) {
    if (!create) return null;
    byAgent = new Map();
    turnInfo.set(roomId, byAgent);
  }
  let entry = byAgent.get(agent);
  if (!entry && create) {
    entry = { start: Date.now(), last: Date.now() };
    byAgent.set(agent, entry);
  }
  return entry || null;
}

function turnSignal(roomId, agent, activity) {
  const entry = turnEntry(roomId, agent);
  if (!entry) return;
  entry.last = Date.now();
  // Итоговый план приходит в самом конце хода и действием не считается.
  if (activity && parsePlan(activity)) return;
  entry.writing = activity === undefined;
  if (activity) rememberAction(entry,activity,false);
  else if(activity==="")entry.action=null;
}

function formatElapsed(ms) {
  const total = Math.max(0, Math.floor(ms / 1000));
  return total < 60 ? tr`${total} с` : tr`${Math.floor(total / 60)} мин ${total % 60} с`;
}

function agentStatusText(room, agent) {
  const state=liveTurn(room,agent);
  return {text:[state.label,state.context,state.elapsed,state.warning].filter(Boolean).join(" · "),warn:state.warn};
}
setInterval(refreshLiveTurns, 1000);
const sending = new Set();
const savingTarget = new Map();
const stopping = new Set();
// Чат → агент, который ещё не прочитал сообщение, отправленное посреди работы.
const passedMessages = new Map();
const drawerTriggers = new Map();
const narrowInspector = matchMedia("(max-width: 940px)");
const narrowSidebar = matchMedia("(max-width: 650px)");
const panelLayouts = {
  sidebar: { narrow: narrowSidebar, toggle: $("navigation-toggle") },
  inspector: { narrow: narrowInspector, toggle: $("inspector-toggle") }
};
// Доступное имя кнопки описывает действие, а не только панель: скрыть/показать.
const panelToggleLabels = {
  sidebar: { open: tr("Скрыть панель чатов"), closed: tr("Показать панель чатов") },
  inspector: { open: tr("Скрыть панель контекста"), closed: tr("Показать панель контекста") }
};
const permissions = {
  read: [tr("Только чтение"), tr("Файлы можно читать. Запись заблокирована песочницей.")],
  edits: [tr("Разрешать правки"), tr("Правки внутри рабочей папки разрешены. Доступ за её пределами регулируется настройками агента.")],
  auto: [tr("Автопроверка"), tr("Правки в рабочей папке разрешены. Запросы на расширение доступа проверяются автоматически.")],
  full: [tr("Полный доступ"), tr("Агент запускает команды без песочницы и запросов подтверждения.")]
};
const tokenNumber = new Intl.NumberFormat("en", { notation: "compact", maximumFractionDigits: 1 });
const radios = [...document.querySelectorAll('input[name="target"]')];
const composer = $("composer");
const draft = $("draft");
const feed = $("feed");
const feedScroll = $("feed-scroll");
const dialog = $("room-dialog");
const roomForm = $("room-form");
const markdown = window.markdownit({ breaks: true, html: false });
installCodeBlocks(markdown);
const clock = new Intl.DateTimeFormat(uiLocale, { hour: "2-digit", minute: "2-digit" });
const date = new Intl.DateTimeFormat(uiLocale, { day: "numeric", month: "long", year: "numeric" });
let activeId = null;
let homeTarget = "all";
let defaultWorkspace = localStorage.getItem("mecode.default-workspace") || "";
let newChatWorkspace = null;
let creatingRoom = false;
let choosingWorkspace = false;
let desiredRoom = window.MECODE_OPEN_ROOM || localStorage.getItem("mecode.room");
window.addEventListener("mecode-open-room", () => {
  const id = window.MECODE_OPEN_ROOM;
  window.MECODE_OPEN_ROOM = null;
  if (rooms.has(id)) {
    selectRoom(id);
    window.mecodeViews?.revealChat();
  } else desiredRoom = id;
});
let health = null;
let connected = false;
let connectedOnce = false;
let historySync = null;
let panel = savedDesign()==='studio'?'changes':'activity';
let roomAction = null;
let dialogTrigger = null;
let modelCatalog = null;
let modelCatalogLoadedAt = 0;
let catalogRequest = null;
let quotas = null;
let quotaRequest = false;
let searchingMessages = false;
let searchGeneration = 0;
let searchDelay = 0;
let messageMatches = null;
let messageSearchError = "";

// Agent output stays in the chat. Render link text and image captions without loading remote content.
function markdownWorkspacePath(href) {
  let path;
  try { path = decodeURIComponent(href); } catch { return ""; }
  // Markdown links may encode an absolute Windows drive as /D:/project/file.
  path = path.replace(/^\/(?=[a-z]:[\\/])/i, "");
  if (!/^(?:[a-z]:[\\/]|\/(?!\/))/i.test(path) || /[\u0000-\u001f]/.test(path)) return "";
  return path.replace(/:\d+$/, "");
}

// Картинка на этом компьютере. Адреса сайтов и сетевые папки остаются подписью:
// сама их загрузка сообщила бы чужому серверу, что чат открыт.
function markdownPicturePath(href) {
  let path;
  try { path = decodeURIComponent(href); } catch { return ""; }
  path = path.replace(/^\/(?=[a-z]:[\\/])/i, "");
  if (/^[a-z][a-z\d+.-]+:/i.test(path) || /^[\\/]{2}/.test(path) || /[\u0000-\u001f]/.test(path)) return "";
  return /\.(?:apng|png|jpe?g|gif|webp|bmp|avif|svg)$/i.test(path) ? path : "";
}

function pictureAttribute(href) {
  const path = markdownPicturePath(href);
  return path && ` data-picture="${markdown.utils.escapeHtml(path)}"`;
}

// CLI часто оставляет пробелы и скобки в путях Windows без угловых скобок.
// Расширяем только разбор адреса ссылки, сохраняя блоки кода и обычный Markdown.
const parseDestination = markdown.helpers.parseLinkDestination;
markdown.helpers = { ...markdown.helpers, parseLinkDestination(source, start, end) {
  const normal = parseDestination(source, start, end);
  if (!/^\/?[a-z]:[\\/]/i.test(source.slice(start, start + 4))) return normal;
  if (normal.ok && source[normal.pos] === ")") return normal;
  let depth = 0;
  for (let pos = start; pos < end && pos - start < 32768; pos++) {
    const ch = source[pos];
    if (/[\u0000-\u001f<>"|]/.test(ch)) break;
    if (ch === "(") depth++;
    if (ch === ")") {
      if (depth === 0) return {ok: true, pos, str: source.slice(start, pos).trimEnd()};
      depth--;
    }
  }
  return normal;
}};

markdown.renderer.rules.link_open = (tokens, index) => {
  const href = tokens[index].attrGet("href") || "";
  const url = markdown.utils.escapeHtml(href);
  const path = window.__TAURI__ && markdownWorkspacePath(href);
  const open = /^https?:\/\//i.test(href) ? ` data-href="${url}" role="link" tabindex="0"`
    : path ? ` data-workspace-path="${markdown.utils.escapeHtml(path)}" role="link" tabindex="0"` : "";
  const title = path ? markdown.utils.escapeHtml(path) : url;
  return `<span class="markdown-link" title="${title}"${open}${pictureAttribute(href)}>`;
};
markdown.renderer.rules.link_close = () => "</span>";
markdown.renderer.rules.image = (tokens, index) => {
  const label = markdown.utils.escapeHtml(tokens[index].content);
  const picture = pictureAttribute(tokens[index].attrGet("src") || "");
  return picture ? `<span class="markdown-picture"${picture}>${label}</span>` : label;
};

function node(tag, className, value) {
  const element = document.createElement(tag);
  if (className) element.className = className;
  // Простая раскрывающаяся строка: её шеврон рисует icons.css.
  if (tag === "summary" && value !== undefined && !className) element.className = "fold";
  if (value !== undefined) {
    if (tag === "button") setLabel(element, value);
    else element.textContent = value;
  }
  return element;
}

function showError(id, error) {
  if (error) window.dispatchEvent(new Event("mecode-operation-error"));
  const element = $(id);
  element.textContent = error ? trCore(error.message || String(error)) : "";
  element.hidden = !error;
}

async function request(path, method = "GET", body, contentType = "application/json") {
  const init = { method, headers: { "X-Mecode-Token": apiKeys.api } };
  // Only short local reads. Model generation, uploads and mutations have
  // separate lifetimes and must never be replayed by connection recovery.
  if (method === "GET" && (path === "/api/rooms" || path === "/api/providers" || path.includes("/history?"))) {
    init.signal = AbortSignal.timeout(30000);
  }
  if (body !== undefined) {
    init.headers["Content-Type"] = contentType;
    init.body = contentType === "application/json" ? JSON.stringify(body) : body;
  }
  const response = await fetch(apiBase + path, init);
  if (!response.ok) {
    const answer = await response.json().catch(() => ({}));
    throw new Error(answer.error || tr`Ошибка сервера (${response.status})`);
  }
  return response.json();
}

function roomPath(id, suffix = "") {
  return `/api/rooms/${encodeURIComponent(id)}${suffix}`;
}

function avatar(author) {
  const element = node("span", `avatar ${author}`, initials[author]);
  element.setAttribute("aria-hidden", "true");
  if (author === "codex" || author === "claude") {
    const logo = document.querySelector(`#limits-tabs [data-filter="${author}"] svg`);
    if (logo) {
      if (!logo.id) logo.id = `provider-logo-${author}`;
      const icon = document.createElementNS(logo.namespaceURI, "svg");
      const use = document.createElementNS(logo.namespaceURI, "use");
      use.setAttribute("href", "#" + logo.id);
      icon.append(use);
      icon.classList.add("orbit-agent");
      element.append(icon);
    }
  }
  return element;
}

function splitAgentQuestion(text) {
  const match = /(?:^|\n)```mecode-question[ \t]*\r?\n([\s\S]{1,2500}?)\r?\n```[ \t]*\s*$/.exec(text);
  if (!match) return { text };
  try {
    const { question, options } = JSON.parse(match[1]);
    if (typeof question !== "string" || !question.trim() || question.length > 600 || !Array.isArray(options)
      || options.length < 2 || options.length > 4
      || options.some((option) => typeof option !== "string" || !option.trim() || option.length > 240)) return { text };
    return { text: text.slice(0, match.index).trimEnd(), question, options };
  } catch {
    return { text };
  }
}

function agentAnswerButtons() {
  return localStorage.getItem('mecode.agent-answers') !== 'text';
}
function showAgentQuestion(card, author, roomId = activeId) {
  const input = roomId === activeId ? draft : paneFor(roomId)?.input;
  const question = node("div", "agent-question");
  const options = node("div", "settings-row");
  const profile = acpProfiles.find(({ id }) => id === author);
  for (const option of card.options) {
    if (!agentAnswerButtons() || rooms.get(roomId)?.workflow || (author.startsWith("acp-") && !profile?.enabled)) {
      options.append(node("span", "", option));
      continue;
    }
    options.append(settingsButton(option, () => {
      const alias = profile?.alias || author;
      const text = `@${alias} ${option}`;
      input.value = [input.value, text].filter(Boolean).join("\n\n");
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.focus();
    }));
  }
  question.append(node("p", "", card.question), options);
  return question;
}


// ---- Группы действий агента: «Изучено · 2 поиска · 1 файл», размышления с длительностью ----
const THINKING_TEXT = tr("Размышление");
const activityLabels = {
  search: count => tr.count(count, "поиск|поиска|поисков"),
  file: count => tr.count(count, "файл|файла|файлов"),
  command: count => tr.count(count, "команда|команды|команд"),
  edit: count => tr.count(count, "правка|правки|правок"),
  think: count => tr.count(count, "размышление|размышления|размышлений"),
  other: count => tr.count(count, "действие|действия|действий")
};
const activityOrder = ["think", "search", "file", "command", "edit", "other"];

function activityCategory(text) {
  const line = text.trim().replace(/^↳ /, "");
  if (line === coreThinking) return "think";
  if (/^(Read|NotebookRead)\b/.test(line)) return "file";
  if (/^(Grep|Glob|WebSearch|WebFetch|ToolSearch)\b|^поиск:/.test(line)) return "search";
  if (/^(Bash|PowerShell)\b|^\$ /.test(line)) return "command";
  if (/^(Edit|Write|MultiEdit|NotebookEdit)\b|^файлы:/.test(line)) return "edit";
  return "other";
}

function activityCountText(count, category) {
  return `${count} ${activityLabels[category](count)}`;
}

function activityItem(message, previousTs) {
  const [firstLine, description] = message.text.split("\n");
  const details = node("details", "activity-details");
  if (activityCategory(firstLine) === "think") {
    const seconds = previousTs ? Math.round((new Date(message.ts) - new Date(previousTs)) / 1000) : 0;
    const row = node("div", "activity-thought", seconds >= 1 ? tr`${THINKING_TEXT} · ${seconds} с` : THINKING_TEXT);
    return row;
  }
  const described = settingsPreferences.commandDescriptions || !description?.trim() || !/^(?:↳ )?Bash:/.test(firstLine);
  const step = settingsPreferences.summarizeShell && described ? activityPreview(message.text) : null;
  // «Действие агента» ничего не объясняет: тогда честнее показать исходную строку.
  const known = step && step.text !== tr("Действие агента");
  const summary = node("summary", "", known ? step.text : summarizeCommand(firstLine));
  if (firstLine.startsWith("↳ ")) details.classList.add("is-helper");
  if (step?.failed) details.classList.add("is-failed");
  details.append(summary, node("pre", "", activityRaw(message.text)));
  return details;
}

function previousMessageTs(message) {
  const known = history.get(message.room_id || activeId);
  if (!known) return null;
  for (let seq = message.seq - 1; seq > 0 && seq > message.seq - 60; seq--) {
    const previous = known.get(seq);
    if (previous) return previous.ts;
  }
  return null;
}

// В сохранённой истории нет ID хода. Объединяем только соседние записи
// одного агента с действиями между репликами, не меняя сами сообщения.
const replyGroups = new WeakMap();
function canExtendReply(group, message, day) {
  return Boolean(group && !group.complete && group.author === message.author && group.day === day
    && group.lastSeq + 1 === message.seq && !message.plan
    && (message.kind === "activity" || (message.kind === "chat" && group.lastKind === "activity")));
}

function updateStepPreview(group, text) {
  const list = appendActivityPreview(group.previewEntries ||= [], text);
  group.previewEl.replaceChildren(...list.map((entry, index) => {
    const item = node("span", "step-preview-item", entry.text);
    if (entry.failed) item.classList.add("is-failed");
    if (index === list.length - 1) item.classList.add("is-latest");
    return item;
  }));
  group.previewEl.hidden = !list.length;
}

// Шаги между двумя репликами агента. Реплики остаются в ленте на своих местах, поэтому блоков в ответе несколько.
function openStepBlock(group, content, message) {
  const steps = node("details", "reply-steps");
  steps.dataset.first = message.seq;
  steps.open = (message.author === "claude" && !settingsPreferences.collapseClaude)
    || (message.author === "codex" && !settingsPreferences.collapseCodex);
  const summary = node("summary");
  Object.assign(group, {
    steps, counts: new Map(), previewEntries: [],
    breakdown: node("span", "step-count"),
    previewEl: node("span", "step-preview"),
    items: node("div", "activity-items")
  });
  summary.append(group.breakdown, group.previewEl);
  steps.append(summary, group.items);
  steps.addEventListener("toggle", () => {
    if (!steps.open) steps.classList.remove("search-reveal");
  });
  content.append(steps);
}

function appendReplyPart(article, group, message) {
  const content = article.querySelector(".message-content");
  const plan = message.kind === "activity" && parsePlan(message.text);
  if (plan) {
    const box = paintPlan(planNode(), plan, false);
    box.dataset.seq = message.seq;
    content.append(box);
    group.steps = null;
  } else if (message.kind === "activity") {
    if (!group.steps) openStepBlock(group, content, message);
    const item = activityItem(message, previousMessageTs(message));
    item.title = clock.format(new Date(message.ts));
    item.dataset.seq = message.seq;
    const category = activityCategory(message.text.split("\n")[0]);
    item.dataset.category = category;
    group.items.append(item);
    group.counts.set(category, (group.counts.get(category) || 0) + 1);
    // Что сделано, а не сколько раз модель задумалась. Размышления считаем, только если больше ничего не было.
    const done = activityOrder.filter(key => group.counts.has(key) && (key !== "think" || group.counts.size === 1));
    // Одно размышление между репликами — не список, хватит слова.
    const thought = done.length === 1 && done[0] === "think";
    group.breakdown.textContent = thought ? THINKING_TEXT : done.map(key => activityCountText(group.counts.get(key), key)).join(" · ");
    updateStepPreview(group, message.text);
    if (thought) group.previewEl.hidden = true;
  } else {
    const checked = splitPairBlock(message.text);
    const answer = splitAgentQuestion(checked.text);
    const part = node("div", "reply-part");
    part.dataset.seq = message.seq;
    let inText = new Set();
    if (answer.text) {
      const body = node("div", "markdown");
      body.innerHTML = markdown.render(answer.text);
      decorateCodeBlocks(body);
      inText = decorateMessageMedia(body, message.room_id, message.attachments);
      part.append(body);
    }
    if (checked.kind) part.append(pairBlockNode(checked, message.room_id || activeId));
    if (answer.question) part.append(showAgentQuestion(answer, message.author, message.room_id));
    appendMessageFiles(part, message, inText);
    part.append(messageTools(checked.kind ? { ...message, text: checked.text } : message));
    content.append(part);
    group.answer = part;
    // Следующий шаг откроет новый блок под этой репликой.
    group.steps = null;
    group.complete = Boolean(answer.question || message.attachments?.length || message.plan);
    article.classList.add("chat");
    const time = content.querySelector(".message-meta time");
    time.dateTime = message.ts;
    time.textContent = clock.format(new Date(message.ts));
  }
  group.lastKind = message.kind;
  group.lastSeq = message.seq;
  article.dataset.lastSeq = message.seq;
}

function appendMessageFiles(parent, message, inText = new Set()) {
  const roomId = message.room_id || activeId;
  const files = node("div", "attachment-list");
  for (const item of message.attachments || []) {
    if (inText.has(item.name)) continue;
    // Картинка в ответе агента и есть ответ, поэтому она крупная. Вложения пользователя остаются миниатюрами.
    if (message.author !== "user" && item.is_image && item.path && !item.local) {
      parent.append(chatPicture(roomId, item.path, tr`Картинка от ${names[message.author] || message.author}`,
        () => attachmentChip(item, undefined, roomId)));
    } else files.append(attachmentPreview(item, roomId));
  }
  if (files.childElementCount) parent.append(files);
}

function messageNode(message, day) {
  const agentReply = (message.kind === "chat" || message.kind === "activity")
    && (messageAgents.includes(message.author) || message.author.startsWith("acp-"));
  // Задача режима в ленте — обычное сообщение человека.
  const kind = isModeTask(message) ? "chat" : message.kind;
  const article = node("article", `message ${message.author} ${agentReply ? "agent-reply" : kind}`);
  const content = node("div", "message-content");
  const meta = node("div", "message-meta");
  const label = node("strong", "", names[message.author] || tr("Удалённое подключение"));
  const time = node("time", "", clock.format(new Date(message.ts)));
  time.dateTime = message.ts;
  time.title = date.format(new Date(message.ts));
  meta.append(label, time);
  if (message.plan) meta.append(node("span", "plan-chip", tr("План")));
  article.append(avatar(message.author), content);
  content.append(meta);

  if (message.kind === "clear" || message.kind === "compact") {
    const divider = node("div", "context-clear", trCore(message.text));
    divider.dataset.day = date.format(new Date(message.ts));
    return divider;
  }
  if (kind === "persistent") return pilotMessageNode(message);
  if (kind === "pair") return pairMessageNode(message);
  if (teamNote(message)) return node("div", "context-clear mode-divider", teamNote(message));
  if (agentReply) {
    const group = {author:message.author, day};
    replyGroups.set(article, group);
    appendReplyPart(article, group, message);
    return article;
  }
  if (message.text) {
    const issue = message.kind === "error" && providerIssue(message.text, message.author);
    const body = issue ? providerDiagnostic(issue, message.text, message) : node("p", "message-body", message.kind === "error" || message.author === "system" ? trCore(message.text) : message.text);
    content.append(body);
    if (message.kind === "error" && !issue && message.author !== "system") appendIssueActions(content, {id: "other"}, message);
  }
  appendMessageFiles(content, message);
  if (kind === "error" || (kind === "chat" && message.author === "user")) meta.append(messageTools(message));
  else if (kind === "chat") content.append(messageTools(message));
  return article;
}

function messagesFor(id) {
  if (!history.has(id)) history.set(id, new Map());
  return history.get(id);
}

function updateJumpButton() {
  $("jump-latest").hidden = !activeId || (historyPages.get(activeId)?.next == null && nearBottom());
}
// Лента держится конца, пока человек сам не отлистал вверх. Карточка хода, очередь и растущее поле ввода
// уменьшают высоту ленты: события прокрутки при этом нет, поэтому это не считается отлистыванием.
function followEnd(scroll) {
  const state = {end: true};
  const update = () => {
    if (scroll.clientHeight) state.end = scroll.scrollHeight - scroll.clientHeight - scroll.scrollTop < 80;
  };
  scroll.addEventListener("scroll", update, { passive: true });
  // Раскрыли длинные шаги в конце ленты — значит, их читают.
  scroll.addEventListener("toggle", update, true);
  new ResizeObserver(() => { if (state.end) scroll.scrollTop = scroll.scrollHeight; }).observe(scroll);
  return state;
}
const feedFollow = followEnd(feedScroll);
feedScroll.addEventListener("scroll", updateJumpButton, { passive: true });
$("jump-latest").addEventListener("click", () => {
  if (historyPages.get(activeId)?.next != null) void navigateHistory(null, "bottom");
  else feedScroll.scrollTop = feedScroll.scrollHeight;
});
new ResizeObserver(updateJumpButton).observe(feed);

function nearBottom() {
  return feedFollow.end || feedScroll.scrollHeight - feedScroll.clientHeight - feedScroll.scrollTop < 80;
}

function renderFeed(scrollToEnd = false, focus = null) {
  const messages = [...(history.get(activeId)?.values() || [])].sort((a, b) => a.seq - b.seq);
  const expanded = new Map(feed.dataset.room === activeId
    ? [...feed.querySelectorAll(".reply-steps")].map(el => [el.dataset.first, el.open]) : []);
  feed.dataset.room = activeId || "";
  feed.replaceChildren();
  renderedMessages = 0;
  if (!messages.length) {
    renderStartScreen();
  }
  const local = historyPage(messages,focus,settingsPreferences.showBeforeClear);
  const page = historyPages.get(activeId);
  const rows = local.rows;
  const previous = local.previous ?? page?.previous ?? null;
  const next = local.next ?? page?.next ?? null;
  if(previous!==null)pageControl(tr('← Предыдущие сообщения'),previous,true);
  for(const message of rows)appendMessage(message);
  if (expanded.size) for (const steps of feed.querySelectorAll(".reply-steps")) {
    steps.open = expanded.get(steps.dataset.first) ?? steps.open;
  }
  if(next!==null){pageControl(tr('Следующие сообщения →'),next);pageControl(tr('К последним ↓'),null);}
  renderChatTimeline();
  renderStreams();
  if (!messages.length) feedScroll.scrollTop = 0;
  else if (scrollToEnd) feedScroll.scrollTop = feedScroll.scrollHeight;
  feedFollow.end = !messages.length || feedScroll.scrollHeight - feedScroll.clientHeight - feedScroll.scrollTop < 80;
  updateJumpButton();
}

let startPeriod = 7;
let startTokenPeriod = 7;

let showStartStats = false;
function toggleStartStats(open) {
  const screen = feed.querySelector('.start-screen');
  if (!screen) return;
  showStartStats = open;
  screen.remove();
  renderStartScreen();
  $('feed-scroll').scrollTop = 0;
  feed.querySelector('.stats-back')?.focus();
}
function updateResumeChat() {
  const button = $('resume-chat');
  const candidates = [...rooms.values()].filter(room => room.id !== activeId && !room.archived && isListedRoom(room));
  const recent = candidates.reduce((latest, room) => !latest || roomActivityAt(room) > roomActivityAt(latest) ? room : latest, null);
  button.hidden = !recent;
  button.querySelector('strong').textContent = recent?.title || '';
  button.onclick = recent ? () => selectRoom(recent.id) : null;
  if (savedDesign() === 'orbit') {
    renderOrbitHome(candidates);
    renderOrbitWidgets();
  }
}
initializeOrbitHome();
$('orbit-actions').addEventListener('click', event => {
  const target = event.target.closest('button[data-action]');
  if (target) $(target.dataset.action).click();
});
const homeStatsButton = document.querySelector('[data-quick=stats]');
homeStatsButton.title = tr('Статистика');
homeStatsButton.onclick = () => toggleStartStats(true);
function renderStartScreen() {
  const loading = activeId && historySync === activeId;
  if (loading) {
    const empty = node("div", "empty-feed");
    empty.append(node("h2", "", tr("Загружаем историю…")));
    feed.append(empty);
    return;
  }

  if (chatPanes.some(pane => pane.id)) return;
  const screen = node("div", "start-screen");

  if (!showStartStats) {
    screen.classList.add("home-idle");
    updateResumeChat();
    feed.append(screen);
    return;
  }
  const back = node('button', 'stats-back', tr('← К новому запросу'));
  back.type = 'button';
  back.onclick = () => { toggleStartStats(false); draft.focus(); };
  screen.replaceChildren(back);

  // === Unified container: tabs + content area ===
  const container = node("div", "start-container");

  // Tabs row — compact, width by content
  const tabs = node("div", "stats-tabs");
  const tabOverview = node("button", "stats-tab", tr("Обзор"));
  const tabModels = node("button", "stats-tab", tr("Модели"));
  const tabQuotas = node("button", "stats-tab", tr("Лимиты"));
  tabOverview.type = tabModels.type = tabQuotas.type = "button";

  const contentArea = node("div", "start-content");
  const filters = node("div", "stats-tabs");
  filters.setAttribute("aria-label", tr("Период создания чатов"));
  for (const days of [7, 30, 90]) {
    const filter = node("button", "stats-tab", tr`${days} д.`);
    filter.type = "button";
    filter.setAttribute("aria-pressed", String(days === startPeriod));
    filter.addEventListener("click", () => {
      if (startPeriod === days) return;
      startPeriod = days;
      for (const button of filters.children) button.setAttribute("aria-pressed", String(button === filter));
      switchTab(tabOverview, true);
    });
    filters.append(filter);
  }
  const toolbar = node("div", "stats-toolbar");

  function switchTab(activeTab, refresh = false) {
    if (!refresh && activeTab.getAttribute("aria-pressed") === "true") return;
    for (const tab of tabs.children) {
      tab.setAttribute("aria-pressed", String(tab === activeTab));
    }
    const panel = node("div", "stats-panel");
    contentArea.replaceChildren(panel);
    filters.hidden = activeTab !== tabOverview;

    if (activeTab === tabOverview) {
      renderOverviewContent(panel, startPeriod);
    } else if (activeTab === tabModels) {
      renderModelsContent(panel);
    } else {
      renderQuotasContent(panel);
    }
  }

  tabOverview.addEventListener("click", () => switchTab(tabOverview));
  tabModels.addEventListener("click", () => switchTab(tabModels));
  tabQuotas.addEventListener("click", () => switchTab(tabQuotas));
  tabs.append(tabOverview, tabModels, tabQuotas);
  toolbar.append(tabs, filters);
  container.append(toolbar, contentArea);

  // Render Overview by default
  switchTab(tabOverview);
  screen.append(container);

  feed.append(screen);
}

function renderOverviewContent(area, period) {
  const chats = [...rooms.values()].filter((room) => !room.archived && !room.team_task);
  const dayFormat = new Intl.DateTimeFormat(uiLocale, { day: "numeric", month: "short" });
  const dayKey = (day) => day.toDateString();
  const dayCounts = new Map();
  for (const room of chats) {
    const key = dayKey(new Date(room.created));
    dayCounts.set(key, (dayCounts.get(key) ?? 0) + 1);
  }
  const today = new Date();
  const firstDay = new Date(today);
  firstDay.setDate(today.getDate() - period + 1);
  const days = Array.from({ length: period }, (_, index) => {
    const day = new Date(firstDay);
    day.setDate(firstDay.getDate() + index);
    return { label: dayFormat.format(day), day: day.getDate(), count: dayCounts.get(dayKey(day)) ?? 0 };
  });
  const periodTotal = days.reduce((total, day) => total + day.count, 0);
  const metrics = node("div", "metrics-grid");
  const metricItems = [
    [tr("Всего чатов"), chats.length],
    [tr("Новые за период"), periodTotal],
    [tr("Дни с новыми чатами"), days.filter((day) => day.count > 0).length],
    [tr("Рабочие папки"), new Set(chats.map((room) => room.workspace).filter(Boolean)).size],
    [tr("Ходы в работе"), chats.reduce((total, room) => total + (room.busy?.length ?? 0), 0)],
    [tr("Провайдеры"), providerInfo.size ? [...providerInfo.values()].filter((provider) => provider.enabled).length : "—"],
  ];
  for (const [label, value] of metricItems) {
    const card = node("div", "metric-card");
    card.append(node("span", "metric-label", label), node("span", "metric-value", String(value)));
    metrics.append(card);
  }
  area.append(metrics);
  const tokenSection = node("section", "start-token-card");
  area.append(tokenSection);
  void fillTokenOverview(tokenSection, period);

  const chart = node("div", "chart-area");
  const heading = node("div", "chart-heading");
  heading.append(
    node("span", "chart-title", tr("Новые чаты")),
    node("span", "metric-sub", `${days[0].label} — ${days.at(-1).label}`),
  );
  chart.append(heading);
  if (!periodTotal) {
    chart.append(node("p", "chart-empty", tr("В этом периоде не создано ни одного чата.")));
    area.append(chart);
    return;
  }
  const peak = Math.max(1, ...days.map((day) => day.count));
  if (period === 7) {
    const week = node("div", "chart-week");
    for (const { label, day, count } of days) {
      const column = node("div", "chart-week-day");
      column.setAttribute("role", "img");
      column.setAttribute("aria-label", `${label}: ${count}`);
      column.title = `${label}: ${count}`;
      const track = node("span", "chart-week-track");
      const bar = node("span", "chart-week-bar");
      bar.style.setProperty("--day-height", `${count / peak * 100}%`);
      track.append(bar);
      column.append(node("span", "chart-week-count", count ? String(count) : ""), track, node("span", "chart-week-date", String(day)));
      week.append(column);
    }
    chart.append(week);
    area.append(chart);
    return;
  }
  const heatmap = node("div", "chart-heatmap");
  const leadingDays = (firstDay.getDay() + 6) % 7;
  heatmap.style.setProperty("--calendar-columns", String(Math.ceil((leadingDays + days.length) / 7)));
  for (let index = 0; index < leadingDays; index++) heatmap.append(node("span"));
  for (const { label, count } of days) {
    const cell = node("span", "chart-heat-cell");
    const description = `${label}: ${count}`;
    cell.title = description;
    cell.setAttribute("aria-label", description);
    cell.setAttribute("role", "img");
    cell.style.setProperty("--heat", `${count ? 25 + count / peak * 75 : 0}%`);
    heatmap.append(cell);
  }
  chart.append(heatmap);
  area.append(chart);
}

async function renderModelsContent(area, period = startTokenPeriod) {
  area.replaceChildren();
  const filters = node("div", "stats-tabs");
  filters.setAttribute("aria-label", tr("Период расхода токенов"));
  for (const days of [7, 30, 90]) {
    const filter = node("button", "stats-tab", tr`${days} д.`);
    filter.type = "button";
    filter.dataset.days = String(days);
    filter.setAttribute("aria-pressed", String(days === period));
    filter.addEventListener("click", () => {
      if (period === days) return;
      startTokenPeriod = days;
      void renderModelsContent(area, days).then(() => {
        area.querySelector(`.stats-tabs [data-days="${days}"]`)?.focus({ preventScroll: true });
      });
    });
    filters.append(filter);
  }
  area.append(filters);
  const status = node("p", "metric-sub", connected ? tr("Загружаем расход токенов…") : tr("Локальный сервер недоступен."));
  area.append(status);
  if (!connected) return;
  let summary;
  try {
    summary = await loadTokenSummary(period);
  } catch (error) {
    status.textContent = tr`Не удалось загрузить расход токенов: ${errorText(error)}`;
    return;
  }
  if (!status.isConnected) return;
  if (!summary.groupList.length) {
    status.textContent = tr`За последние ${period} дней нет записей о расходе токенов.`;
    return;
  }
  const colors = ["#8898ff", "#59b6d2", "#ac86df", "#e7a37f", "#84bd9c", "#d2c46e", "#c98bb8", "#73c2b4"];
  const groupList = summary.groupList;
  const ids = groupList.map((group) => group.key);
  const peak = Math.max(1, ...[...summary.days.values()].map((day) => day.total));
  const chart = node("div", "chart-area");
  chart.append(node("span", "chart-title", tr`Токены по провайдерам и моделям · ${period} дней`));
  const plot = node("div", "model-usage-plot");
  plot.style.gap = period > 7 ? "2px" : "5px";
  const dayList = [...summary.days.values()];
  const labelEvery = period > 7 ? Math.ceil(period / 7) : 1;
  for (const day of dayList) {
    const column = node("div", "model-usage-column");
    const stack = node("div", "model-usage-stack");
    stack.title = `${day.label}: ${day.total.toLocaleString(uiLocale)}`;
    for (const [groupIndex, key] of ids.entries()) {
      const count = day.groups.get(key);
      if (!count) continue;
      const slice = node("span", "model-usage-slice");
      slice.style.height = `${100 * count / peak}%`;
      slice.style.background = colors[groupIndex % colors.length];
      stack.append(slice);
    }
    column.append(stack);
    if (labelEvery === 1) column.append(node("span", "metric-sub", day.label));
    plot.append(column);
  }
  const trend = node("canvas", "model-usage-trend");
  trend.width = 700;
  trend.height = 152;
  trend.setAttribute("aria-hidden", "true");
  const context = trend.getContext("2d");
  if (context) {
    context.strokeStyle = "#b0c9ff";
    context.lineWidth = 2;
    for (const [index, day] of dayList.entries()) {
      const x = (index + 0.5) * 700 / period;
      const y = 149 - 146 * day.total / peak;
      if (index === 0) context.moveTo(x, y);
      else context.lineTo(x, y);
    }
    context.stroke();
    plot.append(trend);
  }
  chart.append(plot);
  if (labelEvery > 1) {
    const axis = node("div", "model-usage-axis");
    const marks = [...new Set([0, Math.round((period - 1) / 3), Math.round(2 * (period - 1) / 3), period - 1])];
    for (const mark of marks) axis.append(node("span", "", dayList[mark].label));
    chart.append(axis);
  }
  const legendCount = Math.min(groupList.length, 8);
  for (let index = 0; index < legendCount; index++) {
    const group = groupList[index];
    const row = node("div", "model-usage-legend");
    const key = node("span", "model-usage-key");
    key.style.background = colors[index % colors.length];
    const label = node("span", "", group.model ? `${group.provider} · ${group.model}` : tr`${group.provider} · модель не указана`);
    if (!group.model) label.title = tr("Старая запись журнала: провайдер не сообщил модель.");
    row.append(key, label, node("span", "", `${group.estimated ? "≈ " : ""}${group.total.toLocaleString(uiLocale)}`));
    chart.append(row);
  }
  if (groupList.length > legendCount) {
    chart.append(node("small", "metric-sub", tr`Ещё ${groupList.length - legendCount} групп — в журнале расхода.`));
  }
  if (summary.estimated) {
    chart.append(node("small", "metric-sub", tr`≈ ${summary.estimated} из ${summary.turns} ходов — оценка по тексту: провайдер не прислал usage.`));
  }
  status.remove();
  area.replaceChildren(filters, chart, usageDetails(summary));
}

async function fillTokenOverview(container, period) {
  container.replaceChildren();
  const heading = node("div", "chart-heading");
  heading.append(node("span", "chart-title", tr`Расход токенов · ${period} дн.`));
  container.append(heading);
  if (!connected) {
    // Стартовый экран рисуется до открытия WebSocket: первое подключение
    // ещё не ошибка, о недоступности говорим только после обрыва.
    const message = connectedOnce || !apiBase ? tr("Локальный сервер недоступен.") : tr("Подключаемся к локальному серверу…");
    container.append(node("p", "chart-empty", message));
    return;
  }
  const status = node("p", "metric-sub", tr("Загружаем расход…"));
  container.append(status);
  let summary;
  try {
    summary = await loadTokenSummary(period);
  } catch (error) {
    status.textContent = tr`Не удалось загрузить расход: ${errorText(error)}`;
    return;
  }
  if (!status.isConnected) return;
  status.remove();
  if (!summary.turns) {
    container.append(node("p", "chart-empty", tr`За ${period} дн. нет учтённых ходов.`));
    return;
  }
  const metrics = node("div", "metrics-grid token-metrics");
  for (const [label, value] of [[tr("Токены"), summary.total], [tr("Вход"), summary.input], [tr("Выход"), summary.output]]) {
    const card = node("div", "metric-card");
    card.append(node("span", "metric-label", label), node("span", "metric-value", Number(value).toLocaleString(uiLocale)));
    metrics.append(card);
  }
  container.append(metrics);
  if (summary.cached) {
    container.append(node("small", "metric-sub", tr`Из них из кэша: ${summary.cached.toLocaleString(uiLocale)} (входит во вход, отдельно не суммируется).`));
  }
  if (summary.estimated) {
    container.append(node("small", "metric-sub", tr`≈ ${summary.estimated} из ${summary.turns} ходов — оценка по тексту: провайдер не прислал usage.`));
  }
  for (const [provider, total] of summary.providerList.slice(0, 4)) {
    const row = node("div", "token-provider-row");
    row.append(node("span", "", provider), node("span", "", Number(total).toLocaleString(uiLocale)));
    container.append(row);
  }
}

function renderQuotasContent(area) {
  const heading = node("div", "start-quota-heading");
  const refresh = node("button", "stats-tab", tr("Обновить"));
  refresh.type = "button";
  refresh.disabled = !connected;
  refresh.addEventListener("click", async () => {
    refresh.disabled = true;
    await loadLimits(true);
    refresh.disabled = !connected;
  });
  heading.append(node("span", "chart-title", tr("Лимиты провайдеров")), refresh);
  const cards = node("div", "start-quota-cards");
  renderQuotaCards(cards, limitAgentIds());
  area.append(heading, cards);
}

let renderedMessages = 0;
// В старых журналах Claude один отказ записан как ответ, ошибка и код выхода.
// Сохраняем номера всех записей для поиска и переходов без изменения истории.
const legacyDiagnostics = new WeakMap();
function mergeClaudeDiagnostic(last, message) {
  const previous = legacyDiagnostics.get(last);
  if (!previous || message.kind !== "error" || message.author !== previous.author
      || message.seq !== previous.seq + 1 || message.attachments?.length) return false;
  const text = message.text.trim();
  const exit = /^`(?:[^`]*[\\/])?claude(?:\.exe)?` завершился с кодом Some\(\d+\)$/i.test(text);
  if (!exit && (previous.kind !== "chat" || text !== previous.text)) return false;
  const anchor = node("span", "diagnostic-anchor");
  anchor.dataset.seq = message.seq;
  last.querySelector(".message-meta").append(anchor);
  last.dataset.lastSeq = message.seq;
  if (exit) legacyDiagnostics.delete(last);
  else {
    previous.seq = message.seq;
    previous.kind = message.kind;
  }
  return true;
}

function appendMessage(message, destination = feed) {
  if (destination === feed) renderedMessages++;
  const day = date.format(new Date(message.ts));
  retireIssueActions(destination, message);
  const last = destination.lastElementChild;
  if (mergeClaudeDiagnostic(last, message)) return;
  const diagnostic = (message.author === "claude" || message.author.startsWith("acp-"))
    && (message.kind === "chat" || message.kind === "error")
    && message.text.startsWith("API Error: Request blocked before it reached Anthropic");
  const group = replyGroups.get(last);
  if (!diagnostic && canExtendReply(group, message, day)) {
    appendReplyPart(last, group, message);
    return;
  }
  if (last?.dataset.day !== day) destination.append(node("div", "day-divider", day));
  const article = messageNode(diagnostic ? {...message, kind: "error"} : message, day);
  if (diagnostic) legacyDiagnostics.set(article, {author: message.author, seq: message.seq, kind: message.kind, text: message.text.trim()});
  article.dataset.day = day;
  if (replyGroups.has(article)) article.dataset.firstSeq = message.seq;
  else article.dataset.seq = message.seq;
  destination.append(article);
}

let streamFrame = 0;
const renderedStreams = new WeakMap();

function renderStreamBody(body, output) {
  if (renderedStreams.get(body) === output) return;
  body.innerHTML = markdown.render(hidePairBlock(output));
  renderedStreams.set(body, output);
}

function scheduleStreams(first = false) {
  const paint = () => {
    const follow = nearBottom();
    renderStreams();
    if (follow) feedScroll.scrollTop = feedScroll.scrollHeight;
  };
  // WebView2 can defer animation frames during layout or window activation.
  // Put the first text in the DOM in this socket task. Batch later updates.
  if (first) paint();
  else if (!streamFrame) streamFrame = requestAnimationFrame(paint);
}

function renderStreams() {
  if (streamFrame) cancelAnimationFrame(streamFrame);
  streamFrame = 0;
  paintChatStreams(activeId, $("live-drafts"), () => feed.lastElementChild);
  refreshLiveTurns();
}

function paintChatStreams(roomId, live, lastMessage) {
  const current = streams.get(roomId);
  const existing = new Map([...live.children].map(el => [el.dataset.author,el]));
  for (const author of messageAgents) {
    const output = current?.get(author);
    if (output === undefined) continue;
    const tail = replyGroups.get(lastMessage());
    const continuing = tail?.author === author && tail.lastKind === "activity" && current.size === 1
      && (settingsPreferences.showActivity || tail.answer);
    const row = existing.get(author);
    if (row && row.dataset.room === roomId) {
      existing.delete(author);
      row.classList.toggle("reply-continuation", continuing);
      renderStreamBody(row.querySelector(".markdown"), output);
      continue;
    }
    const message = node("article", `message ${author} live-message`);
    message.classList.toggle("reply-continuation", continuing);
    message.dataset.author = author;
    message.dataset.room = roomId;
    const content = node("div", "message-content");
    const meta = node("div", "message-meta");
    meta.append(node("strong", "", names[author]), node("span", "destination", tr("печатает…")));
    const body = node("div", "markdown");
    renderStreamBody(body, output);
    content.append(meta, body);
    message.append(avatar(author), content);
    live.append(message);
  }
  for (const row of existing.values()) row.remove();
}

let showArchive = false;
async function notifyTurnFinished(roomId, agent, last) {
  const room = rooms.get(roomId), result = ["pair", "persistent"].includes(last?.kind);
  // Пока работает режим, важны только его итог и вопрос человеку. О команде сообщает её запуск.
  if (room?.team_task) return scheduleInboxScan();
  if (last && !result && Object.values(modes).some(mode => mode.holds?.(room)) && !splitAgentQuestion(last.text).question) return;
  if (last && !rooms.get(roomId)?.workflow) noteTurn(roomId,agent,last);
  if (rooms.get(roomId)?.workflow) scheduleInboxScan();
  const level = settingsPreferences.notifyLevel;
  if (!last || level === "off" || typeof Notification === "undefined" || Notification.permission !== "granted") return;
  if (document.hasFocus() && !document.hidden) return;
  const needsInput = last.kind === "error" || Boolean(splitAgentQuestion(last.text).question) || /\?\s*$/.test(last.text.trim());
  if (level === "input" && !needsInput) return;
  try {
    const title = rooms.get(roomId)?.title || "Mecode";
    const said = result ? modeResultTitle(last) : `${names[agent]}: ${splitPairBlock(last.text).text}`;
    const body = said.replace(/\s+/g, " ").trim().slice(0, 140);
    if (/Windows/.test(navigator.userAgent)
        && await settingInvoke("show_windows_notification", { title, body, roomId })) return;
    const popup = new Notification(title, { body, tag: `mecode-${roomId}-${agent}` });
    popup.onclick = () => {
      window.focus();
      selectRoom(roomId);
      popup.close();
    };
  } catch {
    // Уведомления не критичны.
  }
}

const commandSummaries = [
  [/^(?:cat|type|get-content|gc|head|tail|less|more|bat)\s+(?:-\S+\s+)*(.+)$/i, tr("Чтение")],
  [/^(?:ls|dir|get-childitem|gci|tree)\b\s*(.*)$/i, tr("Список файлов")],
  [/^(?:rg|grep|egrep|select-string|findstr|ag)\s+(?:-\S+\s+)*(.+)$/i, tr("Поиск")],
  [/^find\s+(.+)$/i, tr("Поиск файлов")],
  [/^(?:sed\s+-n\s+\S+|wc\s+-l)\s+(.+)$/i, tr("Чтение")]
];

function summarizeCommand(line) {
  if (/&&|\|\||;|\|/.test(line.slice(0, 400).replace(/^\w+:\s*/, ""))) return line;
  const text = line.trim().replace(/^(?:Bash|Shell|Command):\s*/i, "").replace(/^[$>]\s*/, "").replace(/^(?:bash|sh|pwsh|powershell)(?:\.exe)?\s+(?:-\w+\s+)*?(?:-\w*c|-command)\s+/i, "").replace(/^["']|["']$/g, "");
  for (const [pattern, label] of commandSummaries) {
    const match = pattern.exec(text);
    if (match) return `${label}${match[1] ? `: ${match[1].trim().slice(0, 80)}` : ""}`;
  }
  return line;
}

let projectViews = [];

function workspaceKey(path) {
  return String(path || "").replace(/^\\\\\?\\/, "").replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
}

function workspaceName(path) {
  return String(path || "").replace(/^\\\\\?\\/, "").split(/[\\/]/).filter(Boolean).at(-1) || tr("Без папки");
}

async function refreshProjects() {
  if (projectsOpen) paintProjects();
  if (window.__TAURI__?.core?.invoke) {
    try {
      projectViews = await window.__TAURI__.core.invoke("projects_list");
    } catch {
      projectViews = [];
    }
  } else {
    projectViews = [];
  }
  renderRooms();
  renderProjectContext();
  if (projectsOpen) paintProjects();
}

async function moveRoomToProject(roomId, workspace) {
  const room = rooms.get(roomId);
  if (!room || workspaceKey(room.workspace) === workspaceKey(workspace)) return;
  try {
    await window.__TAURI__.core.invoke("projects_move_room", { roomId, workspace });
    showError(projectsOpen ? "projects-error" : "inline-error", null);
    await refreshProjects();
  } catch (error) {
    showError(projectsOpen ? "projects-error" : "inline-error", error);
  }
}

const pinnedRooms = new Set(loadPinnedRooms());

function loadPinnedRooms() {
  try {
    const stored = JSON.parse(localStorage.getItem("mecode.pinned-rooms") || "[]");
    return Array.isArray(stored) ? stored.filter((id) => typeof id === "string") : [];
  } catch {
    return [];
  }
}

function savePinnedRooms() {
  try { localStorage.setItem("mecode.pinned-rooms", JSON.stringify([...pinnedRooms])); } catch { /* без хранилища */ }
}

function togglePinnedRoom(id) {
  if (pinnedRooms.has(id)) pinnedRooms.delete(id);
  else pinnedRooms.add(id);
  savePinnedRooms();
  renderRooms();
  // Строка переезжает между разделами; возвращаем фокус на ту же кнопку закрепления.
  const pin = [...$("room-list").querySelectorAll(".room-pin")].find((button) => button.dataset.room === id);
  pin?.focus();
}

let roomSort = localStorage.getItem("mecode.room-sort") === "created" ? "created" : "activity";

function roomActivityAt(room) {
  const value = Date.parse(room.last_activity || "");
  return Number.isFinite(value) ? value : Date.parse(room.created) || 0;
}

function roomCreatedAt(room) {
  return Date.parse(room.created) || 0;
}

function sortRooms(list) {
  const stamp = roomSort === "created" ? roomCreatedAt : roomActivityAt;
  return [...list].sort((a, b) => stamp(b) - stamp(a) || String(b.created).localeCompare(String(a.created)));
}

function renderRoomSort() {
  const button = $("room-sort");
  if (!button) return;
  const created = roomSort === "created";
  button.replaceChildren(sidebarGlyph('sort'), node('span','', created ? tr('По созданию') : tr('По активности')));
  button.title = created
    ? tr("Порядок: по дате создания. Нажмите, чтобы сортировать по последней активности.")
    : tr("Порядок: по последней активности. Нажмите, чтобы сортировать по дате создания.");
  button.setAttribute("aria-label", button.title);
}

const PIN_ICON = '<svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 17v5"/><path d="M9 11V4h6v7l3 2.2V15H6v-1.8L9 11z"/></svg>';
const ROOM_LINK_PROTOCOL = "dev.mecode.desktop";

function roomReadApi() {
  return typeof roomReadState !== "undefined" ? roomReadState : null;
}

function roomIsUnread(room) {
  try {
    return Boolean(roomReadApi()?.isUnread?.(room));
  } catch {
    return false;
  }
}

function markRoomRead(room) {
  if (!room) return;
  try {
    roomReadApi()?.markRead?.(room);
  } catch { /* состояние прочтения не критично для чата */ }
}

function roomDeepLink(id) {
  if (!window.__TAURI__ || !/^[0-9a-f]{12}$/i.test(id)) return null;
  return `${ROOM_LINK_PROTOCOL}://chat/${id}`;
}

function focusRoomAction(id, selector = ".room-more") {
  queueMicrotask(() => {
    const list = $("room-list");
    const target = [...list.querySelectorAll(selector)].find((element) => element.dataset.room === id);
    target?.focus();
  });
}

function focusAfterRoomChange(id) {
  queueMicrotask(() => {
    const list = $("room-list");
    const target = [...list.querySelectorAll(".room-more")].find((element) => element.dataset.room === id)
      || list.querySelector(".room-button")
      || $("room-search");
    target?.focus();
  });
}

const roomMenu = node("div", "room-menu");
roomMenu.id = "room-menu";
roomMenu.hidden = true;
roomMenu.setAttribute("role", "menu");
document.body.append(roomMenu);
let roomMenuTarget = null;
let roomMenuTrigger = null;

function addRoomMenuItem(label, action, { danger = false, disabled = false } = {}) {
  const item = node("button", `room-menu-item${danger ? " danger" : ""}`, label);
  item.type = "button";
  item.setAttribute("role", "menuitem");
  item.tabIndex = -1;
  item.disabled = disabled;
  item.addEventListener("click", action);
  roomMenu.append(item);
  return item;
}

function closeRoomMenu({ restoreFocus = true } = {}) {
  if (roomMenu.hidden) return;
  const trigger = roomMenuTrigger;
  const hadFocus = roomMenu.contains(document.activeElement);
  roomMenu.hidden = true;
  roomMenu.replaceChildren();
  roomMenuTarget = null;
  roomMenuTrigger = null;
  if (trigger?.isConnected) {
    trigger.setAttribute("aria-expanded", "false");
    if (restoreFocus) trigger.focus();
  } else if (restoreFocus && hadFocus) {
    focusAfterRoomChange(null);
  }
}

function placeRoomMenu(trigger, point) {
  roomMenu.style.left = "0px";
  roomMenu.style.top = "0px";
  const box = roomMenu.getBoundingClientRect();
  const margin = 8;
  let left = point ? point.x : trigger.getBoundingClientRect().right - box.width;
  let top = point ? point.y : trigger.getBoundingClientRect().bottom + 4;
  left = Math.min(Math.max(margin, left), window.innerWidth - box.width - margin);
  if (top + box.height > window.innerHeight - margin) {
    const anchor = point ? point.y : trigger.getBoundingClientRect().top;
    top = Math.max(margin, anchor - box.height - 4);
  }
  top = Math.max(margin, Math.min(top, window.innerHeight - box.height - margin));
  roomMenu.style.left = `${Math.round(left)}px`;
  roomMenu.style.top = `${Math.round(top)}px`;
}

function openRoomMenu(roomId, { trigger, point = null } = {}) {
  const room = rooms.get(roomId);
  if (!room) return;
  closeRoomMenu({ restoreFocus: false });
  roomMenuTarget = roomId;
  roomMenuTrigger = trigger || null;
  roomMenu.setAttribute("aria-label", tr`Действия с чатом «${room.title}»`);
  const title = node("div", "room-menu-title", room.title);
  title.title = room.title;
  title.setAttribute("role", "presentation");
  roomMenu.append(title);

  if (activeId && roomId !== activeId && !room.workflow && !room.archived) {
    addRoomMenuItem(tr("Открыть рядом"), () => {
      closeRoomMenu({ restoreFocus: false });
      setDrawer($("sidebar"), false);
      splitChat.open(roomId);
    });
  }
  const pinned = pinnedRooms.has(roomId);
  addRoomMenuItem(pinned ? tr("Открепить") : tr("Закрепить"), () => {
    closeRoomMenu({ restoreFocus: false });
    togglePinnedRoom(roomId);
  });

  const read = roomReadApi();
  if (read?.markRead && read?.markUnread) {
    const unread = roomIsUnread(room);
    addRoomMenuItem(unread ? tr("Отметить прочитанным") : tr("Отметить непрочитанным"), () => {
      try {
        if (unread) read.markRead(room);
        else read.markUnread(room);
      } catch (error) {
        showError("inline-error", error);
      }
      closeRoomMenu({ restoreFocus: false });
      renderRooms();
      focusRoomAction(roomId);
    });
  }

  addRoomMenuItem(tr("Переименовать"), () => {
    closeRoomMenu({ restoreFocus: false });
    openRoomDialog("rename", roomId, trigger);
  });

  addRoomMenuItem(room.archived ? tr("Вернуть из архива") : tr("Архивировать"), async () => {
    closeRoomMenu({ restoreFocus: false });
    await setRoomArchived(roomId, !room.archived);
    focusAfterRoomChange(roomId);
  });

  const link = roomDeepLink(roomId);
  if (link && navigator.clipboard?.writeText) {
    let copyItem = null;
    copyItem = addRoomMenuItem(tr("Копировать ссылку"), async () => {
      try {
        await navigator.clipboard.writeText(link);
        copyItem.textContent = tr("Ссылка скопирована");
        copyItem.disabled = true;
        setTimeout(() => { if (roomMenuTarget === roomId) closeRoomMenu(); }, 900);
      } catch {
        copyItem.textContent = tr("Не удалось скопировать");
      }
    });
  }

  addRoomMenuItem(tr("Новый чат в этой папке"), () => {
    closeRoomMenu({ restoreFocus: false });
    if (activeId) drafts.set(activeId, draft.value);
    void createQuickChat(room.workspace);
  }, { disabled: !connected || creatingRoom || !room.workspace });

  const separator = node("div", "room-menu-sep");
  separator.setAttribute("role", "separator");
  roomMenu.append(separator);
  addRoomMenuItem(tr("Удалить чат"), () => {
    closeRoomMenu({ restoreFocus: false });
    openRoomDialog("delete", roomId, trigger);
  }, { danger: true });

  roomMenu.hidden = false;
  if (trigger) trigger.setAttribute("aria-expanded", "true");
  placeRoomMenu(trigger || roomMenu, point);
  roomMenu.querySelector('[role="menuitem"]')?.focus();
}

roomMenu.addEventListener("keydown", (event) => {
  const items = [...roomMenu.querySelectorAll('[role="menuitem"]:not([disabled])')];
  const current = items.indexOf(document.activeElement);
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    const step = event.key === "ArrowDown" ? 1 : -1;
    items[(current + step + items.length) % items.length]?.focus();
  } else if (event.key === "Home" || event.key === "End") {
    event.preventDefault();
    items[event.key === "Home" ? 0 : items.length - 1]?.focus();
  } else if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    closeRoomMenu();
  } else if (event.key === "Tab") {
    event.preventDefault();
    closeRoomMenu();
  }
});

document.addEventListener("pointerdown", (event) => {
  if (roomMenu.hidden || roomMenu.contains(event.target)) return;
  if (event.target.closest?.(".room-more")) return;
  closeRoomMenu({ restoreFocus: false });
});
document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || roomMenu.hidden || document.querySelector("dialog[open]")) return;
  event.preventDefault();
  event.stopPropagation();
  closeRoomMenu();
}, true);
document.addEventListener("scroll", () => closeRoomMenu({ restoreFocus: false }), true);
window.addEventListener("resize", () => closeRoomMenu({ restoreFocus: false }));

function roomStamp(room) {
  return roomSort === 'created' ? roomCreatedAt(room) : roomActivityAt(room);
}
function roomDayGroup(stamp, now = new Date()) {
  if (!stamp) return tr('Без даты');
  const day = new Date(stamp);
  const midnight = d => Date.UTC(d.getFullYear(), d.getMonth(), d.getDate());
  const age = (midnight(now) - midnight(day)) / 86400000;
  return age <= 0 ? tr('Сегодня') : age === 1 ? tr('Вчера') : age < 7 ? tr('За неделю') : age < 30 ? tr('За месяц') : tr('Ранее');
}
function shortWorkspace(path) {
  return String(path || '').split(/[\\/]/).filter(Boolean).pop() || tr('Без папки');
}

function renderRoomRow(room, focusId, focusPinId = null, focusMoreId = null) {
  const row = node("div", "room-row");
  const unread = roomIsUnread(room);
  row.classList.toggle("unread", unread);
  const button = node("button", "room-button");
  button.type = "button";
  button.dataset.room = room.id;
  button.title = room.title;
  button.setAttribute("aria-label", unread ? tr`${room.title}, есть непрочитанные сообщения` : room.title);
  button.draggable = Boolean(window.__TAURI__?.core?.invoke);
  button.setAttribute("aria-current", String(room.id === activeId));
  const copy = node('span', 'history-copy');
  const details = node('span', 'history-details');
  const badge = node("span", "room-draft", tr("Черновик"));
  badge.hidden = !hasRoomDraft(room.id);
  details.append(badge);
  if (room.branch) {
    const origin = node("span", "room-origin");
    origin.append(sidebarGlyph("branch"));
    origin.title = tr`Ветка: ${rooms.get(room.branch.room)?.title || tr("исходный чат")} · №${room.branch.seq}`;
    details.append(origin);
  }
  const folder = node('span','history-folder',shortWorkspace(room.workspace));
  folder.title = room.workspace || tr('Без папки');
  const dot = node("i", "history-dot");
  dot.title = folder.title;
  dot.style.setProperty("--project-hue", projectHue(room.workspace));
  details.append(dot, folder);
  const stamp = roomStamp(room);
  if (stamp) {
    const when = new Date(stamp);
    const label = roomDayGroup(stamp) === tr('Сегодня') ? clock.format(when) : when.toLocaleDateString(uiLocale, {day:'numeric', month:'short'});
    const time = node('time', '', label);
    time.dateTime = when.toISOString();
    details.append(time);
  }
  copy.append(node('span', 'room-name', room.title), details);
  button.append(copy);
  button.title = [room.title, room.workspace].filter(Boolean).join(' · ');
  button.setAttribute('aria-label', button.getAttribute('aria-label') + ', ' + shortWorkspace(room.workspace));
  // Команда работает в своих чатах, а ждать решения человека режим может и без единого занятого агента.
  const run = modeState(room);
  if (run || room.busy.length || room.queued?.length) {
    const state = node('span', run?.asks ? 'room-working is-asking' : 'room-working');
    state.title = run?.title || (room.busy.length ? tr('Агент работает') : tr('В очереди'));
    state.setAttribute('aria-label',state.title);
    state.append(sidebarGlyph(run?.asks ? 'ask' : run || room.busy.length ? 'busy' : 'clock'));
    button.append(state);
  }
  if (unread) {
    const mark = node("span", "room-unread-dot");
    mark.setAttribute("aria-hidden", "true");
    mark.title = tr("Непрочитанные сообщения");
    button.append(mark);
  }
  button.addEventListener("dragstart", (event) => {
    event.dataTransfer.setData("text/mecode-room", room.id);
    event.dataTransfer.effectAllowed = "move";
    button.classList.add("dragging");
  });
  button.addEventListener("dragend", () => button.classList.remove("dragging"));
  const pinned = pinnedRooms.has(room.id);
  const pin = node("button", "room-pin");
  pin.type = "button";
  pin.dataset.room = room.id;
  pin.setAttribute("aria-pressed", String(pinned));
  pin.title = pinned ? tr("Открепить чат") : tr("Закрепить чат");
  pin.setAttribute("aria-label", `${pin.title}: ${room.title}`);
  pin.innerHTML = PIN_ICON;
  pin.addEventListener("click", () => togglePinnedRoom(room.id));
  const more = node("button", "room-more");
  more.append(sidebarGlyph("more"));
  more.type = "button";
  more.dataset.room = room.id;
  more.title = tr("Действия с чатом");
  more.setAttribute("aria-label", tr`Действия с чатом «${room.title}»`);
  more.setAttribute("aria-haspopup", "menu");
  more.setAttribute("aria-controls", "room-menu");
  more.setAttribute("aria-expanded", String(roomMenuTarget === room.id && !roomMenu.hidden));
  more.addEventListener("click", (event) => {
    event.stopPropagation();
    if (roomMenuTarget === room.id && !roomMenu.hidden) closeRoomMenu();
    else openRoomMenu(room.id, { trigger: more });
  });
  row.addEventListener("contextmenu", (event) => {
    event.preventDefault();
    openRoomMenu(room.id, { trigger: more, point: { x: event.clientX, y: event.clientY } });
  });
  row.append(button, pin, more);
  if (focusPinId === room.id) queueMicrotask(() => pin.focus());
  else if (focusMoreId === room.id) queueMicrotask(() => more.focus());
  else if (focusId === room.id) queueMicrotask(() => button.focus());
  return row;
}

let projectToOpen = null;

function hasRoomDraft(id) {
  return Boolean(drafts.get(id)?.trim() || pendingFiles.get(id)?.length);
}

function isListedRoom(room) {
  // Чаты участников команды открываются из карточки запуска.
  if (room.team_task && room.id !== activeId) return false;
  return Boolean(room.id === activeId || pinnedRooms.has(room.id) || roomIsUnread(room) || room.last_activity || room.busy?.length || room.queued?.length || room.workflow || hasRoomDraft(room.id));
}

function renderRooms() {
  updatePaperTabs();
  window.mecodeStudio?.sync();
  chatPanes.forEach(pane => pane.updateRooms());
  if (feed.querySelector(".home-idle")) updateResumeChat();
  const list = $("room-list");
  if (searchingMessages) {
    renderMessageMatches(list);
    return;
  }
  const focusElement = list.contains(document.activeElement) ? document.activeElement : null;
  const focusId = focusElement?.dataset.room || null;
  const focusPinId = focusElement?.classList.contains("room-pin") ? focusId : null;
  const focusMoreId = focusElement?.classList.contains("room-more") ? focusId : null;
  const query = $("room-search").value.trim().toLocaleLowerCase();
  list.replaceChildren();
  const sorted = sortRooms([...rooms.values()]
    .filter(isListedRoom)
    .filter((room) => Boolean(room.archived) === showArchive)
    .filter((room) => !query || room.title.toLocaleLowerCase().includes(query) || room.workspace.toLocaleLowerCase().includes(query)));
  if (!sorted.length) list.append(node("p", "rooms-empty", query ? tr("Чаты не найдены") : showArchive ? tr("Архив пуст") : tr("Чатов пока нет")));
  appendRoomGroups(list, sorted, query, (room) => renderRoomRow(room, focusId, focusPinId, focusMoreId));
  if (!roomMenu.hidden && roomMenuTarget) {
    roomMenuTrigger = [...list.querySelectorAll(".room-more")].find((element) => element.dataset.room === roomMenuTarget) || null;
    roomMenuTrigger?.setAttribute("aria-expanded", "true");
  }
  renderRoomSort();
}

let projectsOpen = false;
let projectDialogFiles = [];

function setProjectsView(open) {
  if (open) window.mecodeViews?.close();
  projectsOpen = open;
  document.body.classList.toggle("projects-open", open);
  const view = $("projects-view");
  if (view) view.hidden = !open;
  $("nav-projects").setAttribute("aria-pressed", String(open));
  if (open) {
    window.mecodeCloud?.close();
    if (typeof closeComposerPopover === "function") closeComposerPopover(true);
    if (window.__TAURI__?.core?.invoke) void refreshProjects();
    else paintProjects();
  }
}

function paintProjects() {
  const list = $("projects-list");
  if (!list) return;
  list.replaceChildren();
  showError("projects-error", null);
  if (!window.__TAURI__?.core?.invoke) {
    list.append(node("p", "projects-empty", tr("Проекты доступны в приложении Mecode.")));
    return;
  }
  if (!projectViews.length) {
    const empty = node("div", "projects-empty");
    empty.append(
      icon("folder", 40),
      node("p", "", tr("Проектов пока нет")),
      node("small", "", tr("Создайте проект: выберите существующую папку или оставьте поле пустым — Mecode подготовит отдельную папку."))
    );
    const create = node("button", "send", tr("＋ Создать проект"));
    create.type = "button";
    create.addEventListener("click", openProjectDialog);
    empty.append(create);
    list.append(empty);
    return;
  }
  for (const project of projectViews) list.append(renderProjectCard(project));
}

function chatCountLabel(count) {
  return tr.count(count, "чат|чата|чатов");
}

// Чаты проекта считаем по текущему списку комнат, а не по room_ids из projects_list:
// новый чат появляется сразу, без переподключения WebSocket.
function projectRooms(project) {
  const key = workspaceKey(project.workspace);
  return sortRooms([...rooms.values()].filter((room) => isListedRoom(room) && workspaceKey(room.workspace) === key));
}

function renderProjectCard(project) {
  const projectChats = projectRooms(project);
  const card = node("article", "projects-card");
  card.dataset.project = project.id;
  const head = node("div", "projects-card-head");
  head.append(node("h3", "", project.name));
  head.append(node("span", "projects-count", `${projectChats.length} ${chatCountLabel(projectChats.length)}`));
  card.append(head);
  if (project.description) card.append(node("p", "projects-description", project.description));
  card.append(node("p", "projects-path", project.workspace));
  if (!project.available) card.append(node("p", "projects-note", tr("Папка недоступна: чаты откроются, когда папка вернётся.")));
  if (project.context_files?.length) {
    const files = node("div", "projects-files");
    files.append(node("span", "projects-files-title", tr("Контекст:")));
    for (const file of project.context_files) {
      const chip = node("span", "projects-file", workspaceName(file));
      chip.title = file;
      files.append(chip);
    }
    card.append(files);
  }
  const chats = node("div", "projects-chats");
  for (const room of projectChats) {
    const open = node("button", "projects-chat");
    open.type = "button";
    open.append(node("span", "chat-icon"), node("span", "room-name", room.title));
    open.addEventListener("click", () => selectRoom(room.id));
    chats.append(open);
  }
  if (chats.childElementCount) card.append(chats);
  const actions = node("div", "projects-actions");
  const create = node("button", "projects-action", tr("＋ Новый чат"));
  create.type = "button";
  create.disabled = !connected || !project.available;
  create.addEventListener("click", async () => {
    const id = await createQuickChat(project.workspace);
    if (!id) return;
    paintProjects();
    renderRooms();
  });
  const settings = node("button", "projects-action", tr("Настройки"));
  settings.type = "button";
  settings.addEventListener("click", () => {
    projectToOpen = project.workspace;
    openSettings("projects");
  });
  actions.append(create, settings);
  if (project.context_files?.length) {
    const attach = node("button", "projects-action", tr("Приложить контекст"));
    attach.type = "button";
    attach.addEventListener("click", () => void attachProjectContext(project));
    actions.append(attach);
  }
  card.append(actions);
  card.addEventListener("dragover", (event) => {
    if (!event.dataTransfer.types.includes("text/mecode-room")) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "move";
    card.classList.add("drop-over");
  });
  card.addEventListener("dragleave", (event) => {
    if (!card.contains(event.relatedTarget)) card.classList.remove("drop-over");
  });
  card.addEventListener("drop", (event) => {
    event.preventDefault();
    card.classList.remove("drop-over");
    const id = event.dataTransfer.getData("text/mecode-room");
    if (id) void moveRoomToProject(id, project.workspace);
  });
  return card;
}

function projectForWorkspace(workspace) {
  const key = workspaceKey(workspace);
  return projectViews.find((project) => workspaceKey(project.workspace) === key) || null;
}

function renderProjectContext() {
  const button = $("attach-project-context");
  if (!button) return;
  const project = projectForWorkspace(rooms.get(activeId)?.workspace);
  button.hidden = !project?.context_files?.length;
  button.title = project?.context_files?.length
    ? tr`Приложить файлы контекста проекта «${project.name}»`
    : tr("У этого чата нет проекта с файлами контекста");
}

const attachmentMimes = {
  png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp",
  bmp: "image/bmp", svg: "image/svg+xml", avif: "image/avif", ico: "image/x-icon",
  pdf: "application/pdf", txt: "text/plain", md: "text/markdown", json: "application/json",
  csv: "text/csv", html: "text/html", htm: "text/html", xml: "application/xml", yml: "text/yaml",
  yaml: "text/yaml", log: "text/plain"
};

function attachmentMime(name) {
  const dot = String(name).lastIndexOf(".");
  const ext = dot > 0 ? String(name).slice(dot + 1).toLowerCase() : "";
  return attachmentMimes[ext] || "application/octet-stream";
}

async function attachProjectContext(project) {
  if (!project?.context_files?.length || !window.__TAURI__?.core?.invoke) return;
  let target = rooms.get(activeId);
  if (!target || workspaceKey(target.workspace) !== workspaceKey(project.workspace)) {
    const id = await createQuickChat(project.workspace);
    target = rooms.get(id);
    if (!target) return;
  }
  const files = pendingFiles.get(target.id) || [];
  // Дедупликация по полному пути: файлы с одинаковыми именами из разных папок — разные вложения.
  const attached = new Set(files.map((entry) => entry.sourcePath && workspaceKey(entry.sourcePath)).filter(Boolean));
  for (let index = 0; index < project.context_files.length; index++) {
    const path = project.context_files[index];
    const key = workspaceKey(path);
    if (attached.has(key)) continue;
    const name = workspaceName(path);
    try {
      const buffer = await window.__TAURI__.core.invoke("projects_context_file", { projectId: project.id, index });
      const type = attachmentMime(name);
      const blob = new Blob([new Uint8Array(buffer)], { type });
      if (blob.size > fileLimit) {
        showError("inline-error", tr`Файл контекста больше 100 МиБ: ${name}`);
        continue;
      }
      files.push({ file: new File([blob], name, { type }), sourcePath: path });
      attached.add(key);
    } catch (error) {
      showError("inline-error", error);
    }
  }
  pendingFiles.set(target.id, files);
  setProjectsView(false);
  if (activeId !== target.id) selectRoom(target.id);
  else {
    renderDraftFiles();
    renderControls();
  }
  if (typeof closeComposerPopover === "function") closeComposerPopover(true);
  draft.focus();
}

function openProjectDialog() {
  projectDialogFiles = [];
  $("project-form").reset();
  $("project-form-workspace").value = "";
  showError("project-form-error", null);
  drawProjectDialogFiles();
  $("project-dialog").showModal();
  $("project-form-name").focus();
}

function drawProjectDialogFiles() {
  const list = $("project-form-files");
  list.replaceChildren();
  for (const path of projectDialogFiles) {
    const chip = node("span", "project-form-file");
    const name = node("span", "", workspaceName(path));
    name.title = path;
    const remove = node("button", "", "×");
    remove.type = "button";
    remove.setAttribute("aria-label", tr`Убрать ${workspaceName(path)}`);
    remove.addEventListener("click", () => {
      const index = projectDialogFiles.indexOf(path);
      if (index >= 0) projectDialogFiles.splice(index, 1);
      drawProjectDialogFiles();
    });
    chip.append(name, remove);
    list.append(chip);
  }
  if (!projectDialogFiles.length) list.append(node("small", "", tr("Файлы не выбраны.")));
}

$("nav-projects").addEventListener("click", () => setProjectsView(!projectsOpen));
$("projects-close").addEventListener("click", () => {
  setProjectsView(false);
  $("nav-projects").focus();
});
$("projects-create").addEventListener("click", openProjectDialog);
$("room-sort").addEventListener("click", () => {
  roomSort = roomSort === "activity" ? "created" : "activity";
  try { localStorage.setItem("mecode.room-sort", roomSort); } catch { /* без хранилища */ }
  renderRooms();
});
$("close-project-dialog").addEventListener("click", () => $("project-dialog").close());
$("project-form-cancel").addEventListener("click", () => $("project-dialog").close());
$("project-form-pick-workspace").addEventListener("click", async () => {
  const open = window.__TAURI__?.dialog?.open;
  if (!open) return;
  const folder = await open({ directory: true, multiple: false, title: tr("Выберите папку проекта") });
  if (typeof folder === "string") $("project-form-workspace").value = folder;
});
$("project-form-pick-files").addEventListener("click", async () => {
  const open = window.__TAURI__?.dialog?.open;
  if (!open) return;
  const picked = await open({ multiple: true, title: tr("Файлы контекста проекта") });
  const paths = Array.isArray(picked) ? picked : typeof picked === "string" ? [picked] : [];
  const known = new Set(projectDialogFiles.map(workspaceKey));
  for (const path of paths) {
    const key = workspaceKey(path);
    if (known.has(key)) continue;
    known.add(key);
    projectDialogFiles.push(path);
  }
  if (projectDialogFiles.length > 8) {
    projectDialogFiles = projectDialogFiles.slice(0, 8);
    showError("project-form-error", tr("Можно выбрать до 8 файлов контекста"));
  }
  drawProjectDialogFiles();
});
$("project-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const name = $("project-form-name").value.trim();
  if (!name) {
    showError("project-form-error", tr("Укажите название проекта"));
    $("project-form-name").focus();
    return;
  }
  const button = $("project-form-submit");
  button.disabled = true;
  showError("project-form-error", null);
  try {
    projectViews = await window.__TAURI__.core.invoke("projects_register", {
      workspace: $("project-form-workspace").value.trim() || null,
      name,
      description: $("project-form-description").value.trim() || null,
      contextFiles: [...projectDialogFiles]
    });
    $("project-dialog").close();
    if (!projectsOpen) setProjectsView(true);
    else paintProjects();
    renderRooms();
    renderProjectContext();
  } catch (error) {
    showError("project-form-error", error);
  } finally {
    button.disabled = false;
  }
});
$("attach-project-context").addEventListener("click", () => void attachProjectContext(projectForWorkspace(rooms.get(activeId)?.workspace)));
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && projectsOpen && !document.querySelector("dialog[open]")) {
    setProjectsView(false);
    $("nav-projects").focus();
  }
});

function renderMessageMatches(list) {
  const focused = list.contains(document.activeElement) ? document.activeElement : null;
  const roomId = focused?.dataset.room;
  const seq = focused?.dataset.seq;
  list.replaceChildren();
  if (!messageMatches?.length) {
    const description = messageSearchError || (messageMatches
      ? tr("Сообщения не найдены")
      : $("room-search").value.trim().length < 2 ? tr("Введите хотя бы два символа") : tr("Поиск сообщений…"));
    list.append(node("p", "rooms-empty", description));
    return;
  }
  for (const match of messageMatches.filter((item) => Boolean(rooms.get(item.room_id)?.archived) === showArchive)) {
    const button = node("button", "room-button message-match");
    button.type = "button";
    button.dataset.room = match.room_id;
    button.dataset.seq = String(match.seq);
    button.append(node("strong", "room-name", match.room_title),
      node("small", "", `${names[match.author]} · ${match.excerpt}`));
    list.append(button);
    if (roomId === button.dataset.room && seq === button.dataset.seq) button.focus();
  }
}

function scheduleMessageSearch() {
  clearTimeout(searchDelay);
  const generation = ++searchGeneration;
  messageMatches = null;
  messageSearchError = "";
  renderRooms();
  const query = $("room-search").value.trim();
  if (!searchingMessages || query.length < 2) return;
  searchDelay = setTimeout(async () => {
    try {
      const result = await request("/api/search/messages?" + new URLSearchParams({ q: query }));
      if (generation === searchGeneration) messageMatches = result;
    } catch (error) {
      if (generation === searchGeneration) messageSearchError = errorText(error);
    }
    if (generation === searchGeneration) renderRooms();
  }, 200);
}

function renderControls() {
  window.mecodeViews?.sync();
  for (const pane of openPanes()) pane.renderControls();
  const room = rooms.get(activeId);
  const workflow = workflowRunsByRoom.get(activeId);
  const workspace = room?.workspace || newChatWorkspace || defaultWorkspace;
  const title = room?.title || tr("Чаты проекта");
  $("room-title").textContent = title;
  $("room-actions").hidden = !room;
  $("project-name").textContent = workspace?.replace(/^\\\\\?\\/, "").split(/[\\/]/).filter(Boolean).at(-1) || tr("Выбрать папку");
  $("change-workspace").title = workspace ? tr`Рабочая папка: ${workspace}\nВыбрать папку для новых чатов` : tr("Выбрать папку для новых чатов");
  $("change-workspace").setAttribute("aria-label", workspace ? tr`Выбрать папку. Сейчас: ${workspace}` : tr("Выбрать рабочую папку"));
  $("change-workspace").disabled = !connected || creatingRoom || choosingWorkspace || sending.has(activeId) || !window.__TAURI__?.dialog?.open;
  renderWorkspaceActions(rooms.get(toolRoom()));
  $("new-room").disabled = !connected || creatingRoom || choosingWorkspace;
  $("rename-room").disabled = !connected;
  $("archive-room").disabled = !connected;
  $("archive-room").textContent = rooms.get(activeId)?.archived ? tr("Вернуть из архива") : tr("Архивировать");
  $("continue-room").disabled = !connected;
  $("worktree-room").disabled = !connected || !room || worktreesInProgress.has(activeId) || !window.__TAURI__?.core?.invoke;
  $("delete-room").disabled = !connected;
  draft.disabled = room ? room.workflow : !connected || creatingRoom;
  const target = savingTarget.get(activeId) || (room ? room.default_target || "all" : homeTarget);
  const targetDisabled = Boolean(room?.workflow) || !connected || creatingRoom || sending.has(activeId) || savingTarget.has(activeId);
  for (const radio of radios) {
    radio.checked = radio.value === target;
    radio.disabled = targetDisabled;
  }
  renderProfileTargets(target, targetDisabled);
  if (!room && !activeId) renderOrbitWidgets();
  renderChatMode(shownMode(room) || (workflow?.team ? "team" : target === "all" ? "all" : "single"), targetDisabled || Object.values(modes).some(mode => mode.holds?.(room)));
  renderModes(room);
  const missingTarget = target.startsWith("acp-") && !providerInfo.has(target);
  $("missing-target").hidden = !missingTarget;
  for (const radio of composer.querySelectorAll('input[name="target"]')) {
    radio.parentElement.classList.toggle("target-running", Boolean(room?.busy.includes(radio.value)));
  }
  $("send").disabled = missingTarget || targetDisabled || resolvingFiles.has(activeId) || choosingWorkspace || (!draft.value.trim() && !pendingFiles.get(activeId)?.length);
  $("stop").hidden = !(room?.busy.length || room?.queued?.length || isActiveWorkflow(workflow));
  renderProjectContext();
  $("stop").disabled = !connected || stopping.has(activeId);
  $("queue-status").textContent = workflow ? workflowLabels[workflow.status] : passedMessages.has(activeId)
    ? tr`${names[passedMessages.get(activeId)] || tr("Агент")} прочтёт сообщение сразу после текущего действия` : "";
  renderSendNow($("send-now"), room, $("send").disabled);
  renderAgentStops(room);
  renderStarters(room);
  renderComposerControls(room);
}

// Пока агент работает, Enter ставит сообщение в очередь, а эта кнопка отправляет его сразу.
function renderSendNow(button, room, disabled) {
  button.hidden = !room?.busy?.length || Boolean(room.workflow) || pairRunning(room) || settingsPreferences.followup === "steer";
  button.disabled = disabled;
  button.title = tr("Отправить сразу") + (settingsPreferences.sendKey === "enter" ? " · Ctrl+Enter" : "")
    + tr("\nClaude и Codex прочтут сообщение, не прерывая работу. Другой агент остановится и начнёт с него.");
}

function contextSummary(context) {
  if (context?.used == null) return "—";
  const used = tokenNumber.format(context.used);
  return context.window > 0 ? `${used} / ${tokenNumber.format(context.window)}` : tr`${used} ток.`;
}

function meter(value, max, label) {
  const element = node("progress", "meter");
  element.max = max > 0 ? max : 1;
  element.value = value == null || !(max > 0) ? 0 : Math.min(max, Math.max(0, value));
  element.classList.toggle("unknown", value == null || !(max > 0));
  element.setAttribute("aria-label", label);
  if (value == null || !(max > 0)) element.setAttribute("aria-hidden", "true");
  return element;
}

function usedContextAgents(room) {
  if (!room) return [];
  const used = new Set(messageAgents.filter((agent) => room.sessions?.[agent] || room.context?.[agent]));
  for (const author of historyPages.get(room.id)?.authors || []) if (messageAgents.includes(author)) used.add(author);
  if (used.size < messageAgents.length) {
    for (const message of history.get(room.id)?.values() || []) {
      if ((message.kind === "chat" || message.kind === "activity") && messageAgents.includes(message.author)) {
        used.add(message.author);
        if (used.size === messageAgents.length) break;
      }
    }
  }
  return messageAgents.filter((agent) => used.has(agent));
}

const toolTitles = {activity:tr('Активность'), workspace:tr('О чате'), changes:tr('Изменения Git'), files:tr('Открыть файл'),
  terminal:tr('Терминал'), browse:tr('Просмотр'), plugins:tr('Плагины'), review:tr('Проверка'), preview:tr('Браузер проекта'),
  tasks:tr('Задачи'), 'project-files':tr('Файлы проекта')};
function renderContext() {
  const room = rooms.get(toolRoom());
  // На доске окон много: рядом с инструментом написано, чей он.
  $('tool-title').textContent = (toolTitles[panel] || tr('Просмотр')) + (room && !activeId ? ` · ${room.title}` : '');
  syncInspectorSection(panel);
  const used = usedContextAgents(room);
  renderContextPopover(room, used);
  for (const agent of agents) {
    const status = $("status-" + agent);
    status.parentElement.hidden = !used.includes(agent);
    status.textContent = contextSummary(room?.context?.[agent]);
  }
  const list = $("agent-list");
  list.replaceChildren();
  const isViewer = panel.startsWith("viewer:") || panel === "browse";
  renderViewerTabs();
  const isWorkspace = isViewer || ["workspace", "changes", "files", "terminal", "plugins", "review", "preview", "tasks", "project-files"].includes(panel);
  $("agent-list-title").hidden = list.hidden = !used.length || isWorkspace;
  for (const agent of used) {
    const card = node("div", `agent-card ${agent}`);
    const working = room.busy.includes(agent);
    const status = working ? tr("Работает") : room.queued?.includes(agent) ? tr("В очереди") : agents.includes(agent) && health && !health[agent] ? tr("CLI недоступен") : tr("Ожидает");
    const top = node("div", "agent-card-top");
    top.append(avatar(agent), node("strong", "", names[agent]), node("span", working ? "agent-state working" : "agent-state", status));
    card.append(top, contextLine(agent, room.context?.[agent], tr("Контекст")));
    const notes = room.memory?.[agent] || [];
    const folders = room.memory?.[`${agent}:folders`] || 0;
    const instructions = room.memory?.[`${agent}:instructions`];
    if (notes.length || folders || instructions) {
      const parts = [];
      if (notes.length) parts.push(tr`заметок: ${notes.length}`);
      if (folders) parts.push(tr`папок: ${folders}`);
      if (instructions) parts.push(tr("инструкции проекта"));
      const memory = node("p", "agent-memory", tr`Контекст проекта: ${parts.join(" · ")}`);
      memory.title = notes.length ? notes.join("\n") : tr("Заметок памяти нет");
      card.append(memory);
    }
    if (health?.[agent]) card.title = trCore(health[agent]);
    list.append(card);
  }
  const content = $("panel-content");
  if (panel === "terminal") {
    renderTerminalPanel(content, room);
    return;
  }
  if (panel === "browse") {
    renderBrowsePanel(content);
    return;
  }
  if (panel === "plugins") {
    if (!content.querySelector("#plugin-status")) renderPluginsPanel(content);
    return;
  }
  if (panel === "review") {
    renderRunReview(content, room);
    return;
  }
  if (panel === "preview") {
    renderPreviewPanel(content, room);
    return;
  }
  if (panel === "tasks") {
    if (content.firstElementChild?.dataset.taskRoom !== (room?.id || "")) renderTasksPanel(content);
    return;
  }
  if (panel === "project-files") {
    renderProjectFilesPanel(content);
    return;
  }
  if (panel.startsWith("viewer:")) {
    renderViewerPanel(content, panel.slice(7));
    return;
  }
  if (isWorkspace) {
    renderWorkspacePanel(content, room, panel);
    return;
  }
  content.replaceChildren();
  const events = historyPages.get(room?.id)?.events ?? [...(history.get(room?.id)?.values() || [])]
    .filter((message) => message.kind === "activity" || message.kind === "error")
    .sort((a, b) => b.seq - a.seq).slice(0, 12);
  if (!events.length) {
    content.append(node("p", "empty-panel", tr("Здесь появятся действия агентов и ошибки.")));
    return;
  }
  const timeline = node("ol", "events");
  for (const event of events) {
    const row = node("li", event.kind);
    const step = event.kind === "activity" ? activityPreview(event.text) : null;
    const known = step && step.text !== tr("Действие агента");
    const what = node("strong", "", known ? step.text : event.kind === "error" ? names[event.author] : activityRaw(event.text.split("\n")[0]));
    if (describeActivity(event.text).kind !== "hidden") what.title = event.kind === "error" ? trCore(event.text.slice(0, 600)) : activityRaw(event.text.slice(0, 600));
    const detail = node("small", "", event.kind === "error" ? trCore(event.text.split("\n")[0])
      : `${names[event.author]} · ${clock.format(new Date(event.ts))}`);
    if (step?.failed) row.classList.add("is-failed");
    row.append(what, detail);
    timeline.append(row);
  }
  content.append(timeline);
}

function resetText(epoch) {
  if (!(epoch > 0)) return "—";
  const minutes = Math.ceil((epoch * 1000 - Date.now()) / 60000);
  if (minutes <= 0) return tr("Истёк");
  const days = Math.floor(minutes / 1440);
  const hours = Math.floor(minutes % 1440 / 60);
  const rest = minutes % 60;
  if (days) return tr`${days}д ${hours}ч`;
  return [hours && tr`${hours}ч`, rest && tr`${rest}м`].filter(Boolean).join(" ");
}

function remainingPercent(used) {
  return Number.isFinite(used) ? Math.max(0, Math.min(100, 100 - used)) : null;
}

function expiredClaude(agent, limits) {
  return agent === "claude" && limits?.error === "Claude не вернул лимиты" && // i18n: текст ядра
    limits.windows?.length > 0 && limits.windows.every(w => w.resets_at > 0 && w.resets_at * 1000 <= Date.now());
}

function mergeQuotas(next) {
  quotas ||= {};
  // Профили приходят отдельной картой; подписки Claude/Codex — верхними полями.
  const sources = [{ ...(next || {}), profiles: undefined }, next?.profiles || {}];
  for (const source of sources) {
    for (const [agent, latest] of Object.entries(source)) {
      if (!latest || typeof latest !== "object" || !("windows" in latest)) continue;
      if (next?.owners?.[agent] && window.cliAccounts?.outdated(agent, next.owners[agent])) continue;
      const current = quotas[agent];
      const latestAt = latest.updated_at ? Date.parse(latest.updated_at) : NaN;
      const currentAt = current?.updated_at ? Date.parse(current.updated_at) : NaN;
      if (!current || !Number.isFinite(currentAt) || (!Number.isFinite(latestAt) || latestAt >= currentAt)) quotas[agent] = latest;
    }
  }
  const usage = agents.flatMap((agent) => {
    const balance=window.cliAccounts?.quota?.(agent,activeId,quotas[agent]) ?? quotas[agent];
    if (expiredClaude(agent, balance)) return [];
    const percent = remainingPercent( balance?.windows?.find((window) => window.id === "5h")?.used_percent);
    return Number.isFinite(percent) ? [`${initials[agent]} ${percent.toLocaleString(uiLocale,{maximumFractionDigits:2})}%`] : [];
  });
  $("status-limits").textContent = usage.length ? tr`Осталось за 5ч · ${usage.join(" / ")}` : "";
  renderLimits();
  window.cliAccounts?.schedule();
}

let limitsFilter = "all";
let failedLimitProviders = new Set();
let limitsRequestError = null;
const providerSvg = {
  claude: '<svg viewBox="0 0 149 149" width="16" height="16" fill="#d97757" aria-hidden="true"><path d="M29.05 98.54L58.19 82.19L58.68 80.77L58.19 79.98H56.77L51.9 79.68L35.25 79.23L20.81 78.63L6.82 77.88L3.3 77.13L0 72.78L0.340004 70.61L3.3 68.62L7.54 68.99L16.91 69.63L30.97 70.6L41.17 71.2L56.28 72.77H58.68L59.02 71.8L58.2 71.2L57.56 70.6L43.01 60.74L27.26 50.32L19.01 44.32L14.55 41.28L12.3 38.43L11.33 32.21L15.38 27.75L20.82 28.12L22.21 28.49L27.72 32.73L39.49 41.84L54.86 53.16L57.11 55.03L58.01 54.39L58.12 53.94L57.11 52.25L48.75 37.14L39.83 21.77L35.86 15.4L34.81 11.58C34.44 10.01 34.17 8.69 34.17 7.08L38.78 0.820007L41.33 0L47.48 0.820007L50.07 3.07001L53.89 11.81L60.08 25.57L69.68 44.28L72.49 49.83L73.99 54.97L74.55 56.54H75.52V55.64L76.31 45.1L77.77 32.16L79.19 15.51L79.68 10.82L82 5.2L86.61 2.16L90.21 3.88L93.17 8.12L92.76 10.86L91 22.3L87.55 40.22L85.3 52.22H86.61L88.11 50.72L94.18 42.66L104.38 29.91L108.88 24.85L114.13 19.26L117.5 16.6H123.87L128.56 23.57L126.46 30.77L119.9 39.09L114.46 46.14L106.66 56.64L101.79 65.04L102.24 65.71L103.4 65.6L121.02 61.85L130.54 60.13L141.9 58.18L147.04 60.58L147.6 63.02L145.58 68.01L133.43 71.01L119.18 73.86L97.96 78.88L97.7 79.07L98 79.44L107.56 80.34L111.65 80.56H121.66L140.3 81.95L145.17 85.17L148.09 89.11L147.6 92.11L140.1 95.93L129.98 93.53L106.36 87.91L98.26 85.89H97.14V86.56L103.89 93.16L116.26 104.33L131.75 118.73L132.54 122.29L130.55 125.1L128.45 124.8L114.84 114.56L109.59 109.95L97.7 99.94H96.91V100.99L99.65 105L114.12 126.75L114.87 133.42L113.82 135.59L110.07 136.9L105.95 136.15L97.48 124.26L88.74 110.87L81.69 98.87L80.83 99.36L76.67 144.17L74.72 146.46L70.22 148.18L66.47 145.33L64.48 140.72L66.47 131.61L68.87 119.72L70.82 110.27L72.58 98.53L73.63 94.63L73.56 94.37L72.7 94.48L63.85 106.63L50.39 124.82L39.74 136.22L37.19 137.23L32.77 134.94L33.18 130.85L35.65 127.21L50.39 108.46L59.28 96.84L65.02 90.13L64.98 89.16H64.64L25.49 114.58L18.52 115.48L15.52 112.67L15.89 108.06L17.31 106.56L29.08 98.46L29.04 98.5L29.05 98.54Z"/></svg>',
  codex: '<svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor" fill-rule="evenodd" aria-hidden="true"><path d="M22.2819 9.8211a5.9847 5.9847 0 0 0-.5157-4.9108 6.0462 6.0462 0 0 0-6.5098-2.9A6.0651 6.0651 0 0 0 4.9807 4.1818a5.9847 5.9847 0 0 0-3.9977 2.9 6.0462 6.0462 0 0 0 .7427 7.0966 5.98 5.98 0 0 0 .511 4.9107 6.051 6.051 0 0 0 6.5146 2.9001A5.9847 5.9847 0 0 0 13.2599 24a6.0557 6.0557 0 0 0 5.7718-4.2058 5.9894 5.9894 0 0 0 3.9977-2.9001 6.0557 6.0557 0 0 0-.7475-7.0729zm-9.022 12.6081a4.4755 4.4755 0 0 1-2.8764-1.0408l.1419-.0804 4.7783-2.7582a.7948.7948 0 0 0 .3927-.6813v-6.7369l2.02 1.1686a.071.071 0 0 1 .038.052v5.5826a4.504 4.504 0 0 1-4.4945 4.4944zm-9.6607-4.1254a4.4708 4.4708 0 0 1-.5346-3.0137l.142.0852 4.783 2.7582a.7712.7712 0 0 0 .7806 0l5.8428-3.3685v2.3324a.0804.0804 0 0 1-.0332.0615L9.74 19.9502a4.4992 4.4992 0 0 1-6.1408-1.6464zM2.3408 7.8956a4.485 4.485 0 0 1 2.3655-1.9728V11.6a.7664.7664 0 0 0 .3879.6765l5.8144 3.3543-2.0201 1.1685a.0757.0757 0 0 1-.071 0l-4.8303-2.7865A4.504 4.504 0 0 1 2.3408 7.8956zm16.5963 3.8558L13.1038 8.364 15.1192 7.2a.0757.0757 0 0 1 .071 0l4.8303 2.7913a4.4944 4.4944 0 0 1-.6765 8.1042v-5.6772a.79.79 0 0 0-.407-.667zm2.0107-3.0231l-.142-.0852-4.7735-2.7818a.7759.7759 0 0 0-.7854 0L9.409 9.2297V6.8974a.0662.0662 0 0 1 .0284-.0615l4.8303-2.7866a4.4992 4.4992 0 0 1 6.6802 4.66zM8.3065 12.863l-2.02-1.1638a.0804.0804 0 0 1-.038-.0567V6.0742a4.4992 4.4992 0 0 1 7.3757-3.4537l-.142.0805L8.704 5.459a.7948.7948 0 0 0-.3927.6813zm1.0976-2.3654l2.602-1.4998 2.6069 1.4998v2.9994l-2.5974 1.4997-2.6067-1.4997Z"/></svg>',
};
function providerLabel(agent) {
  return providerInfo.get(agent)?.name || names[agent] || String(agent).toUpperCase();
}
function providerIcon(agent) {
  const holder = document.createElement("span");
  holder.className = "provider-icon";
  if (providerSvg[agent]) holder.innerHTML = providerSvg[agent];
  else holder.append(node("span", "provider-letter", Array.from(providerLabel(agent))[0]?.toUpperCase() || "A"));
  return holder;
}
function limitAgentIds() {
  const ids = [...agents];
  for (const provider of providerInfo.values()) {
    // Профиль Claude API — единственный внешний провайдер с каталогом моделей.
    if (provider.visible_models && provider.enabled !== false && !ids.includes(provider.id)) ids.push(provider.id);
  }
  return ids;
}
function renderLimitTabs() {
  const tabs = $("limits-tabs");
  if (!tabs) return;
  // Фильтры API-профилей: только те, по которым есть учтённые ходы или которые
  // уже выбраны. Конфигурация «на будущее» не должна переполнять узкую панель.
  const profiles = limitAgentIds()
    .filter((id) => !agents.includes(id))
    .filter((id) => id === limitsFilter || (quotas?.[id]?.accounted?.turns ?? 0) > 0)
    // Один компактный фильтр: при 180px сайдбара ряд не должен уезжать за край.
    .slice(0, 1);
  const current = [...tabs.querySelectorAll("[data-profile]")].map((button) => button.dataset.filter);
  if (current.join("|") === profiles.join("|")) return;
  // Перестраиваем только при изменении набора, чтобы не терять фокус без нужды.
  const focused = document.activeElement?.dataset?.filter;
  for (const button of [...tabs.querySelectorAll("[data-profile]")]) button.remove();
  for (const id of profiles) {
    const button = node("button");
    button.type = "button";
    button.dataset.filter = id;
    button.dataset.profile = "1";
    button.setAttribute("role", "tab");
    button.setAttribute("aria-label", providerLabel(id));
    button.title = providerLabel(id);
    button.append(node("span", "limits-profile-chip", Array.from(providerLabel(id))[0]?.toUpperCase() || "A"));
    tabs.append(button);
  }
  if (focused) tabs.querySelector(`[data-filter="${CSS.escape(focused)}"]`)?.focus();
}

function renderLimits() {
  const content = $("limits-content");
  renderLimitTabs();
  const ids = limitAgentIds();
  if (limitsFilter !== "all" && !ids.includes(limitsFilter)) limitsFilter = "all";
  for (const tab of document.querySelectorAll("#limits-tabs [data-filter]")) {
    tab.setAttribute("aria-selected", String(tab.dataset.filter === limitsFilter));
  }
  const visibleProviders = ids.filter((agent) => limitsFilter === "all" || limitsFilter === agent);
  const failed = visibleProviders.filter((agent) => failedLimitProviders.has(agent) && !expiredClaude(agent, quotas?.[agent]));
  const exhausted = visibleProviders.filter((agent) => !expiredClaude(agent, quotas?.[agent]) &&
    quotas?.[agent]?.windows?.some((window) => Number.isFinite(window.used_percent) && window.used_percent >= 100));
  const warnings = [
    limitsRequestError?.message || limitsRequestError,
    failed.length && tr`Не удалось обновить лимиты: ${failed.map(providerLabel).join(", ")}.`,
    exhausted.length && tr`Лимит исчерпан: ${exhausted.map(providerLabel).join(", ")}.`,
  ].filter(Boolean);
  showError("limits-error", warnings.join(" "));
  renderQuotaCards(content, visibleProviders);
  const settingsCards = document.querySelector("#settings-content .prefs-quotas");
  if (settingsCards) {
    renderQuotaCards(settingsCards,ids);
    const refresh = $("settings-content").querySelector('[data-pane="usage"] .bb-button');
    if (refresh) refresh.disabled=quotaRequest || !connected;
  }
  const startCards = document.querySelector(".start-quota-cards");
  if (startCards) renderQuotaCards(startCards, ids);
}

function renderQuotaCards(content, providers) {
  content.replaceChildren();
  for (const agent of providers) {
    const limits = window.cliAccounts?.quota?.(agent,activeId,quotas?.[agent]) ?? quotas?.[agent];
    const info = providerInfo.get(agent);
    const isProfile = Boolean(info?.visible_models);
    const group = node("section", `quota-card ${agent}`);
    window.cliAccounts?.button(group, agent);
    const heading = node("div", "quota-heading");
    const title = node("strong", "quota-account", limits?.account || providerLabel(agent));
    title.prepend(providerIcon(agent));
    heading.append(title);
    if (expiredClaude(agent, limits)) {
      group.append(heading, node("small", "quota-last", tr("Подписка истекла")));
      content.append(group);
      continue;
    }
    if (!isProfile) {
      const plan = limits?.plan;
      heading.append(node("span", "quota-plan", plan ? plan.charAt(0).toUpperCase() + plan.slice(1) : "—"));
    }
    group.append(heading);
    if (isProfile) {
      renderProfileUsage(group, limits);
    } else if (!limits?.windows?.length) {
      group.append(node("p", "empty-panel", quotaRequest ? tr("Загружаем…") : tr("Данных пока нет")));
    } else {
      for (const id of ["5h", "7d"]) {
        const window = limits.windows.find((item) => item.id === id);
        const value = remainingPercent(window?.used_percent);
        const row = node("div", "quota-window");
        const used = node("span", "quota-used", value === null ? "—" : `${value.toLocaleString(uiLocale,{maximumFractionDigits:2})}%`);
        used.title = tr("Осталось");
        const reset = node("span", "quota-reset", resetText(window?.resets_at));
        reset.title = window?.resets_at ? tr`Сброс: ${new Date(window.resets_at * 1000).toLocaleString(uiLocale)}` : tr("Время сброса неизвестно");
        if (window?.resets_at) reset.dataset.reset = String(window.resets_at);
        row.append(node("span", "", id), meter(value, 100, tr`${providerLabel(agent)}, ${id}, осталось`), used, reset);
        group.append(row);
      }
    }
    if (!isProfile && limits?.updated_at) {
      const updated = new Date(limits.updated_at);
      if (!Number.isNaN(updated.getTime())) {
        const today = updated.toDateString() === new Date().toDateString();
        const label = today ? clock.format(updated) : `${date.format(updated)} · ${clock.format(updated)}`;
        const stale = Date.now() - updated.getTime() > 30 * 60 * 1000;
        const line = node("small", "quota-updated", stale ? tr`Устарело: обновлено ${label}` : tr`Обновлено ${label}`);
        if (stale) line.classList.add("quota-stale");
        group.append(line);
      }
    }
    if (limits?.error) {
      group.append(node("small", "quota-stale", tr`Ошибка обновления: ${trCore(String(limits.error)).slice(0, 300)}`));
    }
    content.append(group);
  }
}

// API-профиль: провайдер не отдаёт квоту через API, поэтому показываем честные
// локальные измерения и явное пояснение. Проценты, остаток и сброс не выдумываем.
function formatMoney(value, currency) {
  if (value == null || !Number.isFinite(Number(value))) return "—";
  const amount = Number(value);
  if (currency) {
    try {
      return new Intl.NumberFormat(uiLocale, { style: "currency", currency, maximumFractionDigits: 2 }).format(amount);
    } catch {
      // Неизвестная валюта — ниже покажем код рядом с числом.
    }
  }
  const text = amount.toLocaleString(uiLocale, { maximumFractionDigits: 2 });
  return currency ? `${text} ${currency}` : text;
}

function resetPeriod(label) {
  return { daily: tr("ежедневно"), weekly: tr("еженедельно"), monthly: tr("ежемесячно") }[label] || label || "";
}

// Денежный лимит ключа (OpenRouter) или баланс аккаунта (DeepSeek) — не токенная квота.
function renderProviderLimit(group, limit) {
  if (limit.kind === "balance") {
    const row = node("div", "quota-usage-row");
    row.append(node("span", "", tr("Баланс (не квота)")), node("span", "quota-usage-value", formatMoney(limit.remaining, limit.currency)));
    group.append(row);
    return;
  }
  if (limit.kind !== "key") return;
  const rows = [[tr("Лимит ключа"), limit.limit == null ? tr("Без лимита") : formatMoney(limit.limit, limit.currency)]];
  if (limit.remaining != null) rows.push([tr("Осталось"), formatMoney(limit.remaining, limit.currency)]);
  if (limit.used != null) rows.push([tr("Использовано"), formatMoney(limit.used, limit.currency)]);
  for (const [label, value] of rows) {
    const row = node("div", "quota-usage-row");
    row.append(node("span", "", label), node("span", "quota-usage-value", value));
    group.append(row);
  }
  if (limit.limit > 0 && limit.used != null) {
    const percent = remainingPercent((limit.used / limit.limit) * 100);
    group.append(meter(percent, 100, tr`Осталось ${Math.round(percent)}% лимита ключа`));
    group.append(node("small", "quota-last", tr`Осталось ${Math.round(percent)}% лимита ключа`));
  }
  const parts = [];
  const period = resetPeriod(limit.reset_label);
  if (period) parts.push(tr`Сброс ${period}`);
  const at = limit.resets_at ? new Date(limit.resets_at) : null;
  if (at && !Number.isNaN(at.getTime())) parts.push(tr`до ${date.format(at)} ${clock.format(at)}`);
  if (parts.length) group.append(node("small", "quota-last", parts.join(" · ")));
}

function renderProfileUsage(group, limits) {
  const providerLimit = limits?.provider;
  if (providerLimit) renderProviderLimit(group, providerLimit);
  const usage = limits?.accounted;
  if (!usage?.turns) {
    if (!providerLimit && !limits?.error) group.append(node("small", "quota-last", tr("Нет запросов")));
    return;
  }
  const format = n => Number(n || 0).toLocaleString(uiLocale);
  const total = Number(usage.input_tokens || 0) + Number(usage.output_tokens || 0);
  const row = node("div", "quota-usage-row");
  row.append(node("span", "", tr("Запросы · ") + format(usage.turns)),
    node("span", "quota-usage-value", (usage.estimated_turns ? "≈ " : "") + format(total) + tr(" ток.")));
  row.title = [
    tr("Вход: ") + format(usage.input_tokens),
    tr("Из кэша: ") + format(usage.cache_read_tokens),
    tr("Выход: ") + format(usage.output_tokens),
    usage.estimated_turns && tr("Запросов с оценкой: ") + format(usage.estimated_turns),
    usage.last_at && tr("Последний запрос: ") + new Date(usage.last_at).toLocaleString(uiLocale),
  ].filter(Boolean).join("\n");
  group.append(row);
}

async function loadLimits(refresh = false, filter = limitsFilter) {
  if (quotaRequest || (refresh && !connected)) return;
  if (refresh) {
    quotaRequest = true;
    $("refresh-limits").disabled = true;
    $("refresh-limits").classList.add("spinning");
    limitsRequestError = null;
    renderLimits();
  }
  try {
    if (refresh && filter !== "all") {
      // Обновляется только выбранный провайдер: проверка Claude тратит квоту,
      // а у API-профиля проверяется его собственный ключ и адрес.
      const isApiProfile = limitAgentIds().includes(filter) && !agents.includes(filter);
      const query = isApiProfile
        ? `?claude=false&codex=false&profile=${encodeURIComponent(filter)}`
        : filter === "claude" ? "?codex=false" : "?claude=false";
      const result = await request(`/api/limits/refresh${query}`, "POST");
      failedLimitProviders = new Set(result.failed ?? []);
      limitsRequestError = null;
      mergeQuotas(result);
    } else {
      if (refresh) {
        // Codex отвечает за доли секунды, Claude ~5 с (настоящий запрос к модели): показываем быстрое сразу.
        const partial = await request("/api/limits/refresh?claude=false", "POST");
        if (partial.failed?.includes("codex")) failedLimitProviders.add("codex");
        else failedLimitProviders.delete("codex");
        mergeQuotas(partial);
      }
      const path = refresh ? "/api/limits/refresh?claude=true" : "/api/limits";
      const result = await request(path, refresh ? "POST" : "GET");
      if (refresh) failedLimitProviders = new Set(result.failed ?? []);
      limitsRequestError = null;
      mergeQuotas(result);
      if (refresh) {
        // «Все» обновляет и API-профили: у каждого свой ключ и адрес.
        for (const id of limitAgentIds().filter((agent) => !agents.includes(agent))) {
          try {
            const one = await request(`/api/limits/refresh?claude=false&codex=false&profile=${encodeURIComponent(id)}`, "POST");
            if (one.failed?.includes(id)) failedLimitProviders.add(id);
            mergeQuotas(one);
          } catch {
            // Профиль мог быть удалён или переименован между запросами.
          }
        }
      }
    }
  } catch (error) {
    if (refresh || (!quotaRequest && !quotas)) {
      limitsRequestError = error;
      renderLimits();
    }
  } finally {
    if (refresh) {
      quotaRequest = false;
      $("refresh-limits").disabled = !connected;
      $("refresh-limits").classList.remove("spinning");
      renderLimits();
    }
  }
}

async function loadHistory(id, scrollToEnd = false, focus = null, restoreSocket = null) {
  if (!id || id !== activeId) return false;
  const pending = {id, updates: []};
  historyRequest = pending;
  historySync = id;
  try {
    const query = new URLSearchParams({before_clear: String(!!settingsPreferences.showBeforeClear)});
    if (focus !== null) query.set('focus', String(focus));
    const page = await request(roomPath(id, `/history?${query}`));
    if (historyRequest !== pending || activeId !== id || !rooms.has(id)) return false;
    if (restoreSocket && restoreSocket.readyState !== WebSocket.OPEN) return false;
    if (restoreSocket && page.previews) streams.set(id, new Map(Object.entries(page.previews)));
    if (page.plans) restorePlans(id, page.plans, restoreSocket);
    storeHistory(id, page, pending.updates);
    return true;
  } finally {
    if (historyRequest === pending) {
      historyRequest = null;
      historySync = null;
      if (activeId === id) {
        renderFeed(scrollToEnd || nearBottom());
        renderContext();
      }
    }
  }
}

// Окно открыли посреди хода: план пришёл вместе с историей. После обрыва связи он новее известного,
// а при простом переходе между чатами новее может быть уже полученное событие.
function restorePlans(id, plans, reconnected) {
  for (const [agent, plan] of Object.entries(plans)) {
    if (!rooms.get(id)?.busy?.includes(agent)) continue;
    const entry = turnEntry(id, agent, true);
    if (reconnected || !entry.plan) entry.plan = plan;
  }
  refreshLiveTurns();
}

function storeHistory(id, page, updates) {
  delete page.previews;
  delete page.plans;
  const messages = new Map(page.rows.map(m => [m.seq,m]));
  delete page.rows;
  for (const m of updates) {
    if (m.seq <= page.latest) continue;
    updateHistoryPage(page,m);
    if (page.next === null) {
      messages.set(m.seq,m);
      if (messages.size > 240) {
        page.previous = messages.keys().next().value;
        messages.delete(page.previous);
      }
    }
  }
  history.set(id,messages);
  historyPages.set(id,page);
}

function selectRoom(id, { load = true, syncing = false } = {}) {
  // Пока открыта доска, ленты чатов держит она. Любой переход к чату сначала её закрывает.
  if (id) window.mecodeViews?.leaveCanvas();
  for (const pane of chatPanes) if (pane.id && (!id || id === pane.id)) pane.close();
  showStartStats = false;
  if (projectsOpen) setProjectsView(false);
  if (!syncing) window.mecodeCloud?.close();
  closeComposerPopover();
  setLaunchMenu(false);
  const switchingChat = activeId !== id;
  if (switchingChat) {
    historyRequest = null;
    historySync = id && (load || syncing) ? id : null;
    history.delete(activeId);
    historyPages.delete(activeId);
  }
  activeId = id;
  markRoomRead(rooms.get(id));
  if(switchingChat)renderLimits();
  const target = rooms.get(id)?.default_target;
  if (messageAgents.includes(target)) composerAgent = target;
  else if (!agents.includes(composerAgent)) composerAgent = agents[0];
  if (id) localStorage.setItem("mecode.room", id);
  else localStorage.removeItem("mecode.room");
  draft.value = drafts.get(id) || "";
  placeAsideCards();
  window.codexPrompt?.paintEstimate?.();
  renderDraftFiles();
  setRoomMenu(false);
  showError("inline-error", null);
  suggestions.close();
  renderRooms();
  renderControls();
  renderFeed(true);
  renderContext();
  if (switchingChat && id) uiMotion.enter(feedScroll);
  // От каталога зависит кнопка ускорения рядом с моделью.
  if (connected && rooms.get(id)?.agents) void loadModels().catch(() => {});
  if (rooms.get(id)?.workflow) void loadWorkflowRuns().catch(() => {});
  if (id && load) loadHistory(id, true).catch((error) => {
    if (activeId === id) showError("inline-error", error);
  });
}

function forgetRoom(id) {
  if (typeof closeTerminalFor === "function") closeTerminalFor(id);
  if (roomMenuTarget === id) closeRoomMenu({ restoreFocus: false });
  try {
    roomReadApi()?.forget?.(id);
  } catch { /* состояние прочтения не критично */ }
  paneFor(id)?.close();
  rooms.delete(id);
  paperIds=paperIds.filter(key=>key!==id);
  localStorage.setItem("mecode.paper.tabs",JSON.stringify(paperIds));
  history.delete(id);
  historyPages.delete(id);
  streams.delete(id);
  turnInfo.delete(id);
  drafts.delete(id);
  forgetReviewNotes(id);
  pendingFiles.delete(id);
  plannedRooms.delete(id);
  setChatMode(id, "");
  if (pinnedRooms.delete(id)) savePinnedRooms();
  if (activeId === id) selectRoom([...rooms.values()].find((item) => isListedRoom(item) && Boolean(item.archived) === showArchive)?.id || null);
  else renderRooms();
  if (projectsOpen) paintProjects();
}

function applyEvent(event) {
  window.mecodeCanvas?.receive(event);
  const id = event.room_id;
  const room = rooms.get(id);
  if (event.type === "run_updated") updateOrbitRun(event.run);
  if(event.type==="run_updated" && event.run.status==="running"){
    const run=event.run;
    const entry=turnEntry(run.room_id,run.agent,true);
    entry.start=Date.parse(run.created)||entry.start;
    entry.last=Date.now();
  } else if(event.type==="agent_progress" && room?.busy.includes(event.agent)){
    const entry=turnEntry(id,event.agent,true);
    entry.last=Date.now();
    rememberAction(entry,event.text,true);
    refreshLiveTurns();
    if (activeId === id) renderContextPopover(room);
  } else if (event.type === "agent_plan" && room) {
    const entry = turnEntry(id, event.agent, true);
    entry.last = Date.now();
    entry.plan = event.plan;
    refreshLiveTurns();
  } else if (event.type === "context_updated" && room) {
    room.context = { ...room.context, [event.agent]: event.usage };
    if (event.report) keepContextReport(id, event.usage, event.report);
    if (activeId === id) renderContext();
  } else if (event.type === "project_permissions_changed") {
    void refreshProjectPermissions().catch((error) => showError("inline-error", error));
  } else if (event.type === "acp_profiles_changed") {
    void loadAcpProfiles().then(() => {
      renderFeed(false);
      renderStreams();
      renderControls();
      renderContext();
    }).catch((error) => showError("inline-error", error));
  } else if (event.type === "room_updated") {
    if(event.room.workflow) scheduleInboxScan();
    const previous = rooms.get(event.room.id);
    const sameWorkspace = previous?.workspace === event.room.workspace;
    rooms.set(event.room.id, {
      ...event.room,
      title: roomTitle(event.room),
      busy: previous?.busy || [],
      queued: previous?.queued || [],
      memory: previous?.memory || {},
      project_permissions: event.room.project_permissions || (sameWorkspace ? previous.project_permissions : {}),
      last_activity: event.room.last_activity || previous?.last_activity || null
    });
    if (!sameWorkspace) {
      void refreshProjectPermissions(event.room.id).catch(() => {});
    }
    if (!activeId && !window.mecodeCanvas?.isOpen()) selectRoom(event.room.id);
    else {
      renderRooms();
      renderControls();
      if (event.room.id === activeId) renderContext();
    }
  } else if (event.type === "limits" && limitAgentIds().includes(event.agent)) {
    if (window.cliAccounts?.managed(event.agent)) void cliAccounts.sync(event.agent);
    else if (event.limits) mergeQuotas({ [event.agent]: event.limits });
  } else if (event.type === "room_deleted") {
    forgetRoom(id);
  } else if (event.type === "agent_queued" && room) {
    const queued = new Set(room.queued);
    if (event.queued) queued.add(event.agent);
    else queued.delete(event.agent);
    room.queued = [...queued];
    paneFor(id)?.renderControls();
    refreshLiveTurns();
    renderRooms();
    if (activeId === id) {
      renderControls();
      renderStreams();
      renderContext();
    }
  } else if (event.type === "message_passed" && room) {
    if (event.read) passedMessages.delete(id);
    else passedMessages.set(id, event.agent);
    if (activeId === id) renderControls();
  } else if (event.type === "agent_status" && room) {
    if (!event.busy && passedMessages.get(id) === event.agent) passedMessages.delete(id);
    const busy = new Set(room.busy);
    if (event.busy) {
      busy.add(event.agent);
      turnEntry(id, event.agent, true);
    } else {
      busy.delete(event.agent);
      window.cliAccounts?.schedule();
      streams.get(id)?.delete(event.agent);
      const reply = turnEntry(id, event.agent)?.reply;
      turnInfo.get(id)?.delete(event.agent);
      void notifyTurnFinished(id, event.agent, reply);
      window.mecodeDesk?.finished(id,event.agent);
    }
    room.busy = [...busy];
    if (!!paneFor(id)) {
      for (const pane of openPanes()) pane.renderControls();
      paneFor(id).scheduleStreams();
    }
    refreshLiveTurns();
    renderRooms();
    if (activeId === id) {
      renderControls();
      renderStreams();
      renderContext();
    }
  } else if (event.type === "memory_used" && room) {
    room.memory = {
      ...(room.memory || {}),
      [event.agent]: event.notes || [],
      [`${event.agent}:folders`]: event.folders || 0,
      [`${event.agent}:instructions`]: Boolean(event.instructions)
    };
    if (activeId === id) renderContext();
  } else if (event.type === "delta" && room) {
    if (!streams.has(id)) streams.set(id, new Map());
    const first = !streams.get(id).has(event.agent);
    streams.get(id).set(event.agent, event.text);
    turnSignal(id, event.agent);
    if (activeId === id) scheduleStreams(first);
    paneFor(id)?.scheduleStreams(first);
  } else if (event.type === "message" && room) {
    const message = event.message;
    // The HTTP snapshot may already contain messages buffered by the socket.
    // Avoid replaying their activity, notifications and timeline entries.
    if ((activeId === id || !!paneFor(id)) && message.seq <= (historyPages.get(id)?.latest ?? -1)) {
      if (message.kind === "chat" || message.kind === "error") {
        streams.get(id)?.delete(message.author);
        if (paneFor(id)) paneFor(id).scheduleStreams();
        else scheduleStreams();
      }
      return;
    }
    if (message.kind !== "clear" && message.kind !== "compact") {
      const at = Date.parse(message.ts) || 0;
      if (at > (Date.parse(room.last_activity || "") || 0)) room.last_activity = message.ts;
      try {
        roomReadApi()?.noteActivity?.(room, id === activeId || (!!paneFor(id) && paneFor(id).inSight !== false));
      } catch { /* состояние прочтения не критично */ }
      if (roomSort === "activity" || id !== activeId) renderRooms();
    }
    const isReply = message.kind === "chat" || message.kind === "error";
    if (isReply) streams.get(id)?.delete(message.author);
    if (messageAgents.includes(message.author)) {
      turnSignal(id, message.author, message.kind === "activity" ? message.text : isReply ? "" : undefined);
      if (room.busy.includes(message.author) && isReply) {
        turnEntry(id, message.author, true).reply = message;
      }
    }
    if (message.kind === "pair" && pairResult(message.text)) void notifyTurnFinished(id, room.pair?.reviewer || "claude", message);
    if (message.kind === "persistent" && pilotResult(message.text)) void notifyTurnFinished(id, pilotResult(message.text).agent, message);
    paneFor(id)?.receive(message);
    if (activeId !== id) { if(room.workflow && message.kind==="activity")refreshLiveTurns(); return; }
    if (historyRequest?.id === id) historyRequest.updates.push(message);
    const page = historyPages.get(id);
    updateHistoryPage(page,message);
    if (message.kind === "clear") {
      void navigateHistory(null,"bottom");
      return;
    }
    if (page?.next != null) {
      renderChatTimeline();
      renderContext();
      renderStreams();
      return;
    }
    const messages = messagesFor(id);
    const exists = messages.has(message.seq);
    // Keep an older viewport stable when the agent produces a long run of actions.
    // The full history is available through the existing server-side pager.
    if (!exists && page && renderedMessages >= 240 && !nearBottom()) {
      page.next = message.seq;
      pageControl(tr("Следующие сообщения →"),page.next);
      pageControl(tr("К последним ↓"),null);
      updateJumpButton();
      renderChatTimeline();
      renderContext();
      renderStreams();
      return;
    }
    messages.set(message.seq, message);
    if (messages.size > 240) {
      const oldest = messages.keys().next().value;
      messages.delete(oldest);
      if (page) page.previous = oldest;
    }
    if (activeId === id) {
      const follow = nearBottom();
      if (!exists) {
        const tail = feed.lastElementChild?.dataset;
        const last = Number(tail?.lastSeq ?? tail?.seq);
        if (feed.lastElementChild?.matches("button")) {
          renderChatTimeline();
        } else if (renderedMessages >= 240) {
          renderFeed(true);
        } else if (last < message.seq) {
          const before = feed.lastElementChild;
          appendMessage(message);
          // Появляется только то, что пришло сейчас: новое сообщение целиком или новая часть ответа.
          if (follow || message.author === "user") uiMotion.arrive(feed.lastElementChild === before ? before?.querySelector(".message-content")?.lastElementChild : feed.lastElementChild);
          if (message.kind === "chat") renderChatTimeline();
        } else renderFeed();
      }
      renderStreams();
      if (message.kind !== "chat" || messageAgents.includes(message.author)) renderContext();
      if (follow) feedScroll.scrollTop = feedScroll.scrollHeight;
    }
  }
}

function setConnection(value) {
  const reconnected = value && !connected;
  if (reconnected) showError("inline-error", null);
  if (value) connectedOnce = true;
  connected = value;
  $("connection").classList.toggle("online", value);
  $("connection-text").textContent = value ? tr("Локально") : tr("Переподключение…");
  $("refresh-limits").disabled = !value || quotaRequest;
  renderControls();
  if (reconnected) refreshTokenSurfaces();
  if (value) window.mecodeCanvas?.connected();
}

// Перерисовывает только те блоки стартового экрана, которые зависят от связи.
function refreshTokenSurfaces() {
  if (!document.querySelector(".start-screen")) return;
  for (const card of document.querySelectorAll(".start-token-card")) void fillTokenOverview(card, startPeriod);
  const active = document.querySelector('.stats-tabs .stats-tab[aria-pressed="true"]');
  if (active?.textContent === tr("Модели")) {
    const panel = document.querySelector(".start-content .stats-panel");
    if (panel) void renderModelsContent(panel);
  }
}

function connect() {
  const socket = new WebSocket(`${apiBase.replace(/^http/, "ws")}/api/events?token=${apiKeys.api}`);
  let pendingEvents = null;
  const previews = new Map();
  const opening = setTimeout(() => {
    if (socket.readyState === WebSocket.CONNECTING) socket.close();
  }, 15000);
  async function sync() {
    if (pendingEvents) return;
    pendingEvents = [];
    try {
      const [snapshot] = await Promise.all([request("/api/rooms"), loadAcpProfiles()]);
      if (socket.readyState !== WebSocket.OPEN) return;
      rooms.clear();
      turnInfo.clear();
      for (const room of snapshot) {
        rooms.set(room.id, {...room, title: roomTitle(room)});
        restoreLiveTurns(room);
      }
      // Первый снимок задаёт стартовое состояние прочтения: неизвестные чаты считаются прочитанными.
      if (typeof roomReadState !== "undefined") {
        for (const room of snapshot) {
          try { roomReadState.isUnread(room); } catch { /* состояние не критично */ }
        }
      }
      const id = rooms.has(desiredRoom) ? desiredRoom
        : window.mecodeCanvas?.isOpen() ? null
        : rooms.has(activeId) ? activeId
        : newChatWorkspace !== null || hasRoomDraft(null) ? null
        : ([...rooms.values()].find(isListedRoom)?.id || null);
      desiredRoom = null;
      if (id !== activeId) {
        selectRoom(id, { load: false, syncing: true });
      }
      markRoomRead(rooms.get(id));
      streams.clear();
      restoreChatGrid();
      await Promise.all([
        id && loadHistory(id, true, null, socket),
        ...openPanes().map(pane => pane.load(null, socket))
      ]);
      if (socket.readyState !== WebSocket.OPEN) return;
      const queued = pendingEvents;
      previews.clear();
      pendingEvents = null;
      let resync = false;
      for (const event of queued) {
        if (!event) continue;
        if (event.type === "resync") resync = true;
        else applyEvent(event);
      }
      setConnection(true);
      scheduleInboxScan();
      refreshLiveTurns();
      void refreshProjects();
      renderRooms();
      renderContext();
      void loadLimits();
      if (rooms.get(activeId)?.agents) void loadModels().catch(() => {});
      if (resync) void sync();
    } catch (error) {
      if (socket.readyState !== WebSocket.OPEN) return;
      showError("inline-error", error);
      socket.close();
    } finally {
      if (socket.readyState !== WebSocket.OPEN) pendingEvents = null;
    }
  }
  socket.addEventListener("open", () => {
    clearTimeout(opening);
    void sync();
  });
  socket.addEventListener("close", () => {
    clearTimeout(opening);
    pendingEvents = null;
    previews.clear();
    setConnection(false);
    streams.clear();
    for (const pane of openPanes()) pane.scheduleStreams();
    turnInfo.clear();
    renderStreams();
    setTimeout(connect, 1500);
  });
  socket.addEventListener("message", ({ data }) => {
    if (socket.readyState !== WebSocket.OPEN) return;
    let event;
    try { event = JSON.parse(data); }
    catch { socket.close(); return; }
    if (pendingEvents) {
      // Deltas are cumulative. Preserve the position of the newest preview
      // relative to final messages, without retaining every earlier string.
      if (event.type === "delta") {
        const key = JSON.stringify([event.room_id, event.agent]);
        const old = previews.get(key);
        if (old !== undefined) pendingEvents[old] = null;
        previews.set(key, pendingEvents.length);
      }
      pendingEvents.push(event);
    }
    else if (event.type === "resync") void sync();
    else applyEvent(event);
  });
}

const suggestions = new SuggestionList({ input: draft, list: $("mention-list"), form: composer,
  changed: () => { drafts.set(activeId, draft.value); renderControls(); }, submit: () => composer.requestSubmit() });

draft.addEventListener("input", () => {
  drafts.set(activeId, draft.value);
  renderControls();
});
draft.addEventListener("keydown", (event) => {
  if (event.isComposing) return;
  if (suggestions.key(event)) return;
  if (event.key === "Enter" && !event.shiftKey && (settingsPreferences.sendKey === "enter" || event.ctrlKey)) {
    event.preventDefault();
    if (!$("send").disabled) {
      composer.dataset.invert = settingsPreferences.sendKey === "enter" && (event.ctrlKey || event.metaKey) ? "1" : "";
      composer.requestSubmit();
      composer.dataset.invert = "";
    }
  }
});

const profileOverflow = $("profile-overflow");
const profileSummary = profileOverflow.querySelector("summary");
profileSummary.addEventListener("click", (event) => {
  if (profileSummary.getAttribute("aria-disabled") === "true") event.preventDefault();
});
profileOverflow.addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || !profileOverflow.open) return;
  event.stopPropagation();
  profileOverflow.open = false;
  profileSummary.focus();
});
profileOverflow.addEventListener("toggle", () => {
  if (!profileOverflow.open) return;
  const first = [...profileOverflow.querySelectorAll('input[name="target"]')].find((radio) => !radio.disabled);
  first?.focus();
});
profileSummary.addEventListener("keydown", (event) => {
  if (event.key !== "ArrowDown" || profileOverflow.open) return;
  event.preventDefault();
  profileOverflow.open = true;
});
document.addEventListener("pointerdown", (event) => {
  if (!profileOverflow.contains(event.target)) profileOverflow.open = false;
});

composer.addEventListener("change", async (event) => {
  if (event.target.name !== "target") return;
  if (profileOverflow.contains(event.target) && profileOverflow.open) {
    profileOverflow.open = false;
    profileSummary.focus();
  }
  closeComposerPopover();
  await changeComposerTarget(event.target.value);
});

async function changeChatMode(mode) {
  if(modes[mode])return pickChatMode(mode);
  setChatMode(activeId,"");
  const single=[composerAgent,...messageAgents].find(id=>providerInfo.get(id)?.enabled);
  if(mode==='single'&&!single){renderControls();return showError('inline-error',tr('Включите агента в настройках.'));}
  await changeComposerTarget(mode==='all'?'all':single);
}
async function changeComposerTarget(target, id = activeId) {
  if (!id) {
    homeTarget = target;
    if (messageAgents.includes(target)) composerAgent = target;
    renderControls();
    return true;
  }
  if (savingTarget.has(id) || sending.has(id)) return false;
  savingTarget.set(id, target);
  renderControls();
  try {
    await request(roomPath(id, "/target"), "PUT", { target });
    if (rooms.has(id)) rooms.get(id).default_target = target;
    if (activeId === id) {
      if (messageAgents.includes(target)) composerAgent = target;
      else if (!agents.includes(composerAgent)) composerAgent = agents[0];
    }
    return true;
  } catch (error) {
    showChatError(id, error);
    return false;
  } finally {
    savingTarget.delete(id);
    renderControls();
  }
}

composer.addEventListener("submit", async (event) => {
  event.preventDefault();
  if ($("send").disabled) return;
  const raw = draft.value;
  const opened = activeId;
  const now = sendsNow(composer.dataset.invert === "1") || composer.dataset.now === "1";
  composer.dataset.invert = composer.dataset.now = "";
  suggestions.close();
  const text = await commandText(opened, raw, (value) => {
    drafts.set(opened, value);
    if (activeId !== opened) return;
    draft.value = value;
    renderControls();
  });
  if (text === null) return;
  const id = activeId || await createQuickChat(newChatWorkspace || defaultWorkspace, null, { fromComposer: true });
  if (!id) return;
  await sendChatMessage(id, raw, now, text);
});

$("send-now").addEventListener("click", () => {
  composer.dataset.now = "1";
  composer.requestSubmit();
  composer.dataset.now = "";
});

// Ctrl+Enter делает обратное выбранному в настройках поведению Enter.
function sendsNow(invert) {
  return (settingsPreferences.followup === "steer") !== invert;
}

function showChatError(id, error) {
  if (id === activeId) showError("inline-error", error);
  else if (id && !!paneFor(id)) showError(paneFor(id).el("split-error").id, error);
}

// `text` уходит агенту; `raw` — то, что набрано в поле и очищается после отправки.
async function sendChatMessage(id, raw, now, text = raw) {
  const files = pendingFiles.get(id) || [];
  const plan = plannedRooms.has(id);
  const busy = Boolean(rooms.get(id)?.busy?.length) && !rooms.get(id)?.workflow;
  // Во время проверки сообщение дополняет текущий ход: иначе оно бы её закончило.
  const steer = busy && (now || pairRunning(rooms.get(id)));
  const mode = !plan && id === activeId ? modeLauncher(id) : null;
  sending.add(id);
  if (activeId === id) uiMotion.launch($("send").querySelector("svg"));
  holiday?.shed(activeId === id ? $("composer") : paneFor(id)?.root.querySelector(".composer"));
  // Своё сообщение видно всегда, даже если лента была отлистана вверх.
  if (activeId === id && !$("jump-latest").hidden) $("jump-latest").click();
  else if (paneFor(id) && historyPages.get(id)?.next == null) paneFor(id).toEnd();
  if (activeId === id) renderDraftFiles();
  showChatError(id, null);
  renderControls();
  try {
    const payload = { text: text.trim() };
    if (files.length) {
      payload.attachments = await uploadFiles(id, files);
      if (!payload.attachments) return; // отмена передачи сохраняет текст и список файлов
    }
    if (plan) payload.plan = true;
    if (steer) payload.steer = true;
    await window.mecodeDesk?.before(id,busy);
    if (mode) await mode.start(id, payload.text, payload.attachments || []);
    else await request(roomPath(id, "/messages"), "POST", payload);
    pendingFiles.delete(id);
    if (plan) plannedRooms.delete(id);
    if (activeId === id) renderDraftFiles();
    if (drafts.get(id) === raw) {
      drafts.delete(id);
      if (activeId === id) {draft.value = "";window.codexPrompt?.paintEstimate?.();}
      if (!!paneFor(id)) paneFor(id).input.value = "";
    }
  } catch (error) {
    showChatError(id, error);
  } finally {
    sending.delete(id);
    if (activeId === id) renderDraftFiles();
    renderControls();
  }
}

$("stop").addEventListener("click", () => stopChat(activeId));

async function stopChat(id) {
  stopping.add(id);
  renderControls();
  try {
    const room = rooms.get(id), member = room && teamMember(room);
    if (member) await teamChange(member.run, "stop", member.index);
    else if (room?.workflow) {
      const run = await settingInvoke("cancel_workflow", { runId: id });
      workflowRunsByRoom.set(id, run);
    } else await request(roomPath(id, "/stop"), "POST");
  } catch (error) {
    showChatError(id, error);
  } finally {
    stopping.delete(id);
    renderControls();
  }
}

// Имя чата без сообщений приходит из ядра по-русски: показываем его на языке окна.
function roomTitle(room) { return room.title === "Новый чат" ? tr("Новый чат") : room.title; } // i18n: слово ядра

async function createQuickChat(workspace = defaultWorkspace || rooms.get(activeId)?.workspace || "", reuseEmpty = null, { fromComposer = false, beside = false } = {}) {
  if (!connected || creatingRoom) return;
  const origin = activeId;
  const target = homeTarget;
  let createdId;
  creatingRoom = true;
  renderControls();
  showError("inline-error", null);
  try {
    const room = await request("/api/rooms", "POST", { quick: true, workspace, reuse_empty: reuseEmpty });
    createdId = room.id;
    defaultWorkspace = room.workspace;
    localStorage.setItem("mecode.default-workspace", defaultWorkspace);
    if (fromComposer) {
      if (drafts.has(null)) {
        drafts.set(room.id, drafts.get(null));
        drafts.delete(null);
      }
      if (pendingFiles.has(null)) {
        pendingFiles.set(room.id, pendingFiles.get(null));
        pendingFiles.delete(null);
      }
      if (plannedRooms.delete(null)) plannedRooms.add(room.id);
      if (chatModes.has(null)) {
        setChatMode(room.id, chatModes.get(null));
        setChatMode(null, "");
      }
      newChatWorkspace = null;
    }
    applyEvent({ type: "room_updated", room });
    if (beside) {
      if (origin === activeId && !splitChat.id) splitChat.open(room.id);
      return room.id;
    }
    if ((activeId === origin || activeId === room.id) && (fromComposer || settingsPreferences.navigateOnCreate)) {
      selectRoom(room.id);
      if (!fromComposer) setDrawer($("sidebar"), false);
      if (!fromComposer) {
        requestAnimationFrame(() => {
          if (activeId === room.id) draft.focus();
        });
      }
    }
    if (fromComposer && target !== room.default_target) {
      await request(roomPath(room.id, "/target"), "PUT", { target });
      if (rooms.has(room.id)) rooms.get(room.id).default_target = target;
      if (activeId === room.id && messageAgents.includes(target)) composerAgent = target;
    }
    return room.id;
  } catch (error) {
    if (activeId === origin || activeId === createdId) showError("inline-error", error);
  } finally {
    creatingRoom = false;
    renderControls();
  }
}

async function chooseWorkspace() {
  if ($("change-workspace").disabled) return;
  const origin = activeId;
  choosingWorkspace = true;
  renderControls();
  try {
    const current = rooms.get(origin)?.workspace || newChatWorkspace || defaultWorkspace;
    const folder = await window.__TAURI__.dialog.open({
      directory: true,
      multiple: false,
      title: tr("Выберите рабочую папку"),
      defaultPath: current || undefined
    });
    if (typeof folder !== "string" || activeId !== origin) return;
    if (!origin || folder === rooms.get(origin)?.workspace) {
      if (!origin) newChatWorkspace = folder;
      defaultWorkspace = folder;
      localStorage.setItem("mecode.default-workspace", folder);
    } else {
      await createQuickChat(folder, origin);
    }
  } catch (error) {
    if (activeId === origin) showError("inline-error", error);
  } finally {
    choosingWorkspace = false;
    renderControls();
  }
}

function openRoomDialog(mode, roomId = activeId, trigger = $("room-actions-toggle")) {
  const room = rooms.get(roomId);
  if (!room) return;
  const deleting = mode === "delete";
  const titleInput = roomForm.elements.title;
  roomAction = { mode, id: room.id };
  dialogTrigger = trigger;
  setRoomMenu(false);
  roomForm.reset();
  titleInput.value = room.title;
  titleInput.closest("label").hidden = deleting;
  titleInput.required = mode === "rename";
  $("delete-warning").hidden = !deleting;
  if (deleting) $("delete-warning").textContent = tr`История чата «${room.title}» будет удалена. Работа агентов в этом чате остановится.`;
  $("room-dialog-title").textContent = deleting ? tr("Удалить чат?") : tr("Переименовать чат");
  $("save-room").textContent = deleting ? tr("Удалить чат") : tr("Сохранить");
  $("save-room").classList.toggle("danger", deleting);
  showError("room-error", null);
  dialog.showModal();
  if (deleting) $("cancel-room").focus();
  else titleInput.focus();
}

function openNewChatDraft() {
  if ($("new-room").disabled) return;
  if (window.mecodeCanvas?.isOpen()) return void window.mecodeCanvas.newChat();
  window.mecodeViews?.close();
  if (!hasRoomDraft(null)) newChatWorkspace = rooms.get(activeId)?.workspace || newChatWorkspace || defaultWorkspace;
  selectRoom(null, { load: false });
  setDrawer($("sidebar"), false);
  draft.focus();
}

$("new-room").addEventListener("click", openNewChatDraft);
$("change-workspace").addEventListener("click", () => void chooseWorkspace());
$("rename-room").addEventListener("click", () => openRoomDialog("rename"));
$("delete-room").addEventListener("click", () => openRoomDialog("delete"));
async function clearRoomContext(id = activeId) {
  if (!id || !rooms.get(id)) return;
  if (!await confirmChatAction(tr("Очистить контекст?"), tr("Агенты забудут разговор до этого места. История останется в чате."), tr("Очистить"))) return;
  try {
    const room = await request(roomPath(id, "/clear-context"), "POST");
    applyEvent({ type: "room_updated", room });
    if (!!paneFor(id)) await paneFor(id).load();
    else await loadHistory(id, true);
  } catch (error) {
    showChatError(id, error);
  }
}
$("clear-context").addEventListener("click", () => void clearRoomContext());

const compactDialog = $("compact-dialog");
const compactForm = $("compact-form");
const compactSummary = $("compact-summary");

async function compactRoomContext(id = activeId, keep = "") {
  if (!id || !rooms.get(id)) return;
  try {
    const { summary, up_to } = await request(roomPath(id, "/compact-preview"), "GET");
    compactSummary.value = keep ? tr`Обязательно сохранить: ${keep}\n\n${summary}` : summary;
    compactSummary.dataset.upTo = String(up_to || 0);
  } catch (error) {
    showChatError(id, error);
    return;
  }
  showError("compact-error", null);
  compactSummary.dataset.roomId = id;
  compactDialog.showModal();
  compactSummary.focus();
}

$("compact-context").addEventListener("click", () => {
  document.getElementById("room-action-list")?.setAttribute("hidden", "");
  void compactRoomContext();
});
$("cancel-compact").addEventListener("click", () => compactDialog.close());
compactForm.addEventListener("submit", async (event) => {
  event.preventDefault();
  const id = compactSummary.dataset.roomId;
  const summary = compactSummary.value.trim();
  if (!id || !summary) return;
  const button = $("save-compact");
  button.disabled = true;
  try {
    const upTo = Number(compactSummary.dataset.upTo || 0);
    const body = upTo > 0 ? { summary, up_to: upTo } : { summary };
    const room = await request(roomPath(id, "/compact"), "POST", body);
    compactDialog.close();
    applyEvent({ type: "room_updated", room });
    if (activeId === id) await loadHistory(id, true);
  } catch (error) {
    showError("compact-error", error);
  } finally {
    button.disabled = false;
  }
});

const codeDialog = $("code-dialog");
const codeOps = ["list_files", "read_file", "search", "count_lines"];
const codeOpLabels = { list_files: tr("Список файлов"), read_file: tr("Чтение файла"), search: tr("Поиск"), count_lines: tr("Число строк") };
const codeStatus = { ok: tr("Готово"), error: tr("Ошибка"), limit: tr("Лимит подзапросов"), timeout: tr("Тайм-аут"), canceled: tr("Отменено"), disabled: tr("Выполнение отключено") };

function initCodeOps() {
  const box = $("code-ops");
  for (const op of codeOps) {
    const label = node("label", "code-op");
    const input = document.createElement("input");
    input.type = "checkbox";
    input.value = op;
    input.checked = true;
    label.append(input, node("span", "", codeOpLabels[op] || op));
    box.append(label);
  }
}

function showCodeResult(record) {
  const output = $("code-output");
  const meta = $("code-meta");
  const text = [record.output, record.error].filter(Boolean).join("\n").trim();
  output.textContent = text || tr("Программа не вернула текст.");
  output.hidden = false;
  const parts = [
    codeStatus[record.status] || record.status,
    tr`${record.duration_ms} мс`,
    tr`подзапросов: ${record.subqueries}`,
    record.sandboxed ? tr("изоляция ОС") : tr("без изоляции")
  ];
  if (record.sandboxed === false) parts[parts.length - 1] = tr("без изоляции");
  if (record.truncated) parts.push(tr("результат обрезан"));
  meta.textContent = parts.join(" · ");
}

async function runCodeProgram() {
  const id = activeId;
  if (!id || !rooms.get(id)) return;
  const program = $("code-program").value;
  const ops = [...document.querySelectorAll("#code-ops input:checked")].map((input) => input.value);
  if (!program.trim()) return showError("code-error", new Error(tr("Введите программу")));
  if (!ops.length) return showError("code-error", new Error(tr("Выберите хотя бы одну операцию")));
  const run = $("code-run");
  const stop = $("code-cancel");
  showError("code-error", null);
  $("code-output").hidden = true;
  $("code-meta").textContent = "";
  run.disabled = true;
  stop.hidden = false;
  stop.disabled = false;
  try {
    const record = await request(roomPath(id, "/code"), "POST", { program, ops });
    showCodeResult(record);
    if (record.status === "disabled") showError("code-error", new Error(record.error || tr("выполнение отключено")));
  } catch (error) {
    showError("code-error", error);
  } finally {
    run.disabled = false;
    stop.hidden = true;
  }
}

async function cancelCodeProgram() {
  const id = activeId;
  if (!id) return;
  const stop = $("code-cancel");
  stop.disabled = true;
  try {
    await request(roomPath(id, "/code/cancel"), "POST");
  } catch (error) {
    showError("code-error", error);
  }
}

const researchDialog = $("research-dialog");
let researchSources = [];

function renderResearchSources(sources) {
  researchSources = sources;
  const list = $("research-list");
  list.replaceChildren();
  const insert = $("research-insert");
  const saveArtifact = $("research-save-artifact");
  const questionField = $("research-question-field");
  insert.hidden = saveArtifact.hidden = questionField.hidden = sources.length === 0;
  if (!sources.length) {
    list.append(node("p", "tokens-empty", tr("Ничего не нашлось. Уточните запрос.")));
    return;
  }
  for (const source of sources) {
    const row = node("label", "research-row");
    const box = document.createElement("input");
    box.type = "checkbox";
    box.checked = true;
    box.dataset.url = source.url;
    const body = node("span", "research-body");
    const link = node("a", "research-link", source.title || source.url);
    link.href = source.url;
    link.target = "_blank";
    link.rel = "noreferrer noopener";
    // Ссылку открывает системный браузер через обработчик ссылок интерфейса.
    link.addEventListener("click", (event) => event.stopPropagation());
    body.append(link, node("span", "research-url", source.url));
    if (source.snippet) body.append(node("span", "research-snippet", source.snippet));
    row.append(box, body);
    list.append(row);
  }
}

async function runResearchSearch(event) {
  event.preventDefault();
  const query = $("research-query").value.trim();
  if (!query) return;
  const button = $("research-run");
  button.disabled = true;
  showError("research-error", null);
  $("research-list").replaceChildren(node("p", "tokens-empty", tr("Ищу…")));
  try {
    const sources = await request("/api/research/search", "POST", { query, limit: 5 });
    renderResearchSources(sources);
  } catch (error) {
    $("research-list").replaceChildren();
    showError("research-error", error);
  } finally {
    button.disabled = false;
  }
}

function researchRequest() {
  const urls = [...document.querySelectorAll("#research-list input:checked")].map((box) => box.dataset.url);
  const question = $("research-question").value.trim() || $("research-query").value.trim();
  if (!urls.length) throw new Error(tr("Выберите хотя бы один источник"));
  if (!question) throw new Error(tr("Сформулируйте вопрос"));
  return { question, urls };
}

async function insertResearchMessage() {
  let query;
  try {
    query = researchRequest();
  } catch (error) {
    return showError("research-error", error);
  }
  const button = $("research-insert");
  button.disabled = true;
  button.textContent = tr("Открываю источники…");
  try {
    const { text } = await request("/api/research/message", "POST", query);
    const draft = $("draft");
    draft.value = text;
    draft.dispatchEvent(new Event("input"));
    researchDialog.close();
    draft.focus();
  } catch (error) {
    showError("research-error", error);
  } finally {
    button.disabled = false;
    button.textContent = tr("Вставить в сообщение");
  }
}

// Собирает читаемый отчёт: вопрос и по разделу на источник со ссылкой и выдержкой.
// Исходный текст — промпт для агента, его служебная строка «Отвечай по этим источникам» в отчёт не попадает.
function researchReport(question, text) {
  const start = text.indexOf("Источники:"); // i18n: текст ядра
  if (start < 0) return null;
  const tail = text.slice(start);
  const pattern = /\n\[(\d+)\]\s+(.+?)\s+—\s+(\S+)\n([\s\S]*?)(?=\n\[\d+\]|\nОтвечай по этим|$)/g;
  const parts = [];
  for (const match of tail.matchAll(pattern)) {
    const [, number, title, url, body] = match;
    const excerpt = body.trim().replace(/\s+/g, " ").slice(0, 900);
    parts.push(`### ${number}. [${title}](${url})\n\n${excerpt}`);
  }
  if (!parts.length) return null;
  return `# ${question}\n\n${parts.join("\n\n")}\n`;
}

async function saveResearchArtifact() {
  let query;
  try {
    query = researchRequest();
  } catch (error) {
    return showError("research-error", error);
  }
  const button = $("research-save-artifact");
  button.disabled = true;
  button.textContent = tr("Сохраняю…");
  try {
    const { text } = await request("/api/research/message", "POST", query);
    // Список источников ссылками: из отчёта можно открыть каждую страницу.
    const sources = query.urls
      .map((url) => researchSources.find((source) => source.url === url))
      .filter(Boolean)
      .map((source, index) => `${index + 1}. [${source.title || source.url}](${source.url})`)
      .join("\n");
    const report = researchReport(query.question, text)
      ?? tr`${text.trim()}\n\n## Источники\n\n${sources}`;
    await request(roomPath(activeId, "/artifacts"), "POST", { title: query.question, kind: "md", text: report });
    researchDialog.close();
    void openArtifacts();
  } catch (error) {
    showError("research-error", error);
  } finally {
    button.disabled = false;
    button.textContent = tr("Сохранить как результат");
  }
}

$("research-form").addEventListener("submit", (event) => void runResearchSearch(event));
$("research-insert").addEventListener("click", () => void insertResearchMessage());
$("research-save-artifact").addEventListener("click", () => void saveResearchArtifact());
$("close-research").addEventListener("click", () => researchDialog.close());
$("web-research").addEventListener("click", () => {
  document.getElementById("room-action-list")?.setAttribute("hidden", "");
  if (!activeId || !rooms.get(activeId)) return;
  showError("research-error", null);
  $("research-question").value = "";
  $("research-list").replaceChildren();
  $("research-insert").hidden = true;
  $("research-question-field").hidden = true;
  researchDialog.showModal();
  $("research-query").focus();
});

const runsDialog = $("runs-dialog");
const runStatuses = {
  running: tr("Выполняется"),
  ok: tr("Готово"),
  failed: tr("Сбой"),
  canceled: tr("Отменено"),
  interrupted: tr("Оборван перезапуском")
};

async function branchFromMessage(seq) {
  const id = activeId;
  const room = rooms.get(id);
  if (!room) return;
  const title = tr`${room.title} (ветка)`;
  if (!await confirmChatAction(tr("Создать ветку?"), tr("В новый чат попадёт история до выбранного сообщения включительно. Текущий чат не изменится."), tr("Создать ветку"))) return;
  if (id !== activeId) return;
  try {
    const branch = await request(roomPath(id, "/branch"), "POST", { seq, title });
    desiredRoom = branch.id;
    applyEvent({ type: "room_updated", room: branch });
    selectRoom(branch.id);
  } catch (error) {
    showError("inline-error", error);
  }
}

function renderRuns(runs) {
  const list = $("runs-list");
  list.replaceChildren();
  if (!runs.length) {
    list.append(node("p", "tokens-empty", tr("Запусков пока нет.")));
    return;
  }
  for (const run of runs) {
    const row = node("div", "run-row");
    const status = node("span", `run-status ${run.status}`, runStatuses[run.status] || run.status);
    const when = new Date(run.created);
    const head = node("div", "run-head");
    head.append(
      status,
      node("span", "run-agent", names[run.agent] || run.agent),
      node("span", "run-time", Number.isNaN(when.getTime()) ? "" : when.toLocaleString(uiLocale, { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" })),
      node("span", "run-duration", run.duration_ms === null || run.duration_ms === undefined ? "" : tr`${run.duration_ms} мс`),
      node("span", "run-first-text", run.first_text_ms === null || run.first_text_ms === undefined ? "" : tr`текст ${run.first_text_ms} мс`)
    );
    head.querySelector(".run-first-text")?.setAttribute("title", tr("Время от отправки до первого текста или действия агента"));
    row.append(head);
    const details = [];
    if (run.retry_of) details.push(tr("повтор сбойного запуска"));
    if (run.branch) details.push(tr("ветка"));
    if (details.length) row.append(node("p", "run-note", details.join(" · ")));
    if (run.activities?.length) {
      const activities = node("div", "run-activities");
      const testPattern = /(?:^|\s)(cargo test|npm (?:run )?test|pnpm test|yarn test|pytest|vitest|go test|dotnet test|mvn test)\b/i;
      const tests = run.activities.filter((line) => testPattern.test(line)).length;
      if (tests) {
        const badge = node("span", "run-tests", tests === 1 ? tr("тест") : tr`тестов: ${tests}`);
        badge.title = tr("В ходе запускались тесты");
        row.append(badge);
      }
      for (const line of run.activities) {
        const item = node("span", "run-activity", line);
        if (testPattern.test(line)) item.dataset.test = "1";
        activities.append(item);
      }
      row.append(activities);
    }
    if (run.error) row.append(node("p", "run-error", trCore(run.error)));
    if (["failed", "canceled", "interrupted"].includes(run.status)) {
      const retry = node("button", "run-retry", tr("Повторить"));
      retry.type = "button";
      retry.addEventListener("click", async () => {
        retry.disabled = true;
        try {
          await request(`/api/runs/${encodeURIComponent(run.id)}/retry`, "POST");
          runsDialog.close();
        } catch (error) {
          showError("runs-error", error);
          retry.disabled = false;
        }
      });
      const resume=node("button","run-retry",tr("Продолжить в черновике"));
      resume.type="button";
      resume.onclick=()=>{
        if(activeId!==run.room_id||!activeId)return;
        const task=messagesFor(activeId).get(run.prompt_seq)?.text;
        const note=tr("Продолжи прерванную задачу. Сначала проверь уже сделанные изменения и состояние файлов. Не повторяй завершённые действия. Если результат внешнего действия неизвестен, спроси меня перед повтором.")+
          (task?tr("\nИсходная задача\n")+task.slice(0,6000):"")+
          (run.activities?.length?tr("\nПоследние действия\n")+run.activities.slice(-5).join("\n").slice(0,1500):"");
        if(!draft.value.includes(note)){
          draft.value=(draft.value?draft.value+"\n\n":"")+note;
          draft.dispatchEvent(new Event("input"));
        }
        runsDialog.close();draft.focus();
      };
      row.append(resume,retry);
    }
    list.append(row);
  }
}

async function openRunJournal() {
  const id = activeId;
  if (!id || !rooms.get(id)) return;
  showError("runs-error", null);
  $("runs-list").replaceChildren(node("p", "tokens-empty", tr("Загружаю…")));
  runsDialog.showModal();
  try {
    const runs = await request(roomPath(id, "/runs?limit=50"));
    if (runsDialog.open) renderRuns(runs);
  } catch (error) {
    if (runsDialog.open) showError("runs-error", error);
  }
}

$("run-journal").addEventListener("click", () => {
  document.getElementById("room-action-list")?.setAttribute("hidden", "");
  void openRunJournal();
});
$("close-runs").addEventListener("click", () => runsDialog.close());

initCodeOps();
$("code-mode").addEventListener("click", () => {
  document.getElementById("room-action-list")?.setAttribute("hidden", "");
  if (!activeId || !rooms.get(activeId)) return;
  showError("code-error", null);
  codeDialog.showModal();
  $("code-program").focus();
});
$("close-code").addEventListener("click", () => codeDialog.close());
$("code-run").addEventListener("click", () => void runCodeProgram());
$("code-cancel").addEventListener("click", () => void cancelCodeProgram());

const tokensDialog = $("tokens-dialog");

function formatCount(value) {
  return new Intl.NumberFormat(uiLocale).format(Math.round(Number(value) || 0));
}

function turnsWord(count) {
  return tr.count(count, "ход|хода|ходов");
}

function tokensTotalsBlock(title, totals) {
  const block = node("div", "tokens-totals");
  block.append(node("h3", "", title));
  if (!totals || !totals.turns) {
    block.append(node("p", "tokens-empty", tr("Ходов пока нет")));
    return block;
  }
  block.append(node("p", "", tr`${formatCount(totals.turns)} ${turnsWord(totals.turns)} · запрос ${formatCount(totals.prompt_tokens)} · ответ ${formatCount(totals.response_tokens)}`));
  block.append(node("p", "tokens-average", tr`В среднем на ход: ${formatCount(totals.average_prompt_tokens)} токенов запроса`));
  return block;
}

function renderTokenReport({ entries, comparison }) {
  $("tokens-summary").replaceChildren(
    tokensTotalsBlock(tr("До сжатия"), comparison && comparison.before),
    tokensTotalsBlock(tr("После сжатия"), comparison && comparison.after)
  );
  const list = $("tokens-list");
  list.replaceChildren();
  if (!entries || !entries.length) {
    list.append(node("p", "tokens-empty", tr("Записей пока нет: журнал пополняется после ответов агентов.")));
    return;
  }
  for (const entry of entries) {
    const row = node("div", "tokens-row");
    const when = new Date(entry.ts);
    row.append(
      node("span", "tokens-when", Number.isNaN(when.getTime()) ? "" : when.toLocaleString(uiLocale, { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" })),
      node("span", "tokens-agent", names[entry.agent] || entry.agent),
      node("span", "tokens-numbers", tr`запрос ${formatCount(entry.prompt_tokens)} · ответ ${formatCount(entry.response_tokens)}`)
    );
    if (entry.context_used) {
      const window = entry.window ? tr` из ${formatCount(entry.window)}` : "";
      row.append(node("span", "tokens-context", tr`контекст ${formatCount(entry.context_used)}${window}`));
    }
    if (entry.after_compaction) row.append(node("span", "tokens-badge", tr("после сжатия")));
    list.append(row);
  }
}

async function openTokenReport() {
  const id = activeId;
  if (!id || !rooms.get(id)) return;
  showError("tokens-error", null);
  $("tokens-summary").replaceChildren();
  $("tokens-list").replaceChildren(node("p", "tokens-empty", tr("Загружаю…")));
  tokensDialog.showModal();
  try {
    const report = await request(`/api/tokens?room_id=${encodeURIComponent(id)}&limit=50`);
    if (tokensDialog.open) renderTokenReport(report);
  } catch (error) {
    if (tokensDialog.open) showError("tokens-error", error);
  }
}

$("token-report").addEventListener("click", () => {
  document.getElementById("room-action-list")?.setAttribute("hidden", "");
  void openTokenReport();
});
$("close-tokens").addEventListener("click", () => tokensDialog.close());
$("archive-toggle").addEventListener("click", () => {
  showArchive = !showArchive;
  $("archive-toggle").setAttribute("aria-pressed", String(showArchive));
  $("archive-toggle").title = showArchive ? tr("Вернуться к чатам") : tr("Показать архив");
  const heading = $("rooms-title");
  if (heading) heading.textContent = showArchive ? tr("Архив чатов") : tr("Чаты");
  setProjectsView(false);
  renderRooms();
});
async function setRoomArchived(id, archiving) {
  const room = rooms.get(id);
  if (!room) return;
  const children = [...rooms.values()].filter((item) => item.parent_id === id && !item.archived);
  if (archiving && settingsPreferences.archiveConfirm && children.length
    && !await confirmChatAction(tr`Архивировать «${room.title}»?`, tr`В чате есть неархивные дочерние чаты: ${children.length}. Они останутся в списке.`, tr("Архивировать"))) return;
  try {
    const updated = await request(roomPath(id, "/archive"), "PUT", { archived: archiving });
    applyEvent({ type: "room_updated", room: updated });
    if (archiving && activeId === id && !showArchive) {
      const next = [...rooms.values()].filter((item) => !item.archived).sort((a, b) => b.created.localeCompare(a.created))[0];
      if (next) selectRoom(next.id);
    }
  } catch (error) {
    showError("inline-error", error);
  }
}

$("archive-room").addEventListener("click", () => {
  const room = rooms.get(activeId);
  if (room) void setRoomArchived(room.id, !room.archived);
});
$("cancel-room").addEventListener("click", () => dialog.close());
dialog.addEventListener("close", () => {
  if (dialogTrigger?.getClientRects().length) dialogTrigger.focus();
  else if (roomAction && rooms.has(roomAction.id)) focusAfterRoomChange(roomAction.id);
  else if (roomAction) focusAfterRoomChange(null);
  else if ($("new-room").getClientRects().length) $("new-room").focus();
});
dialog.addEventListener("cancel", (event) => {
  if ($("save-room").disabled) event.preventDefault();
});
roomForm.addEventListener("submit", async (event) => {
  event.preventDefault();
  const { id, mode } = roomAction;
  const submit = $("save-room");
  const cancel = $("cancel-room");
  const title = roomForm.elements.title.value.trim();
  submit.disabled = cancel.disabled = true;
  showError("room-error", null);
  try {
    if (mode === "delete") {
      // Команда работает отдельно от чата, поэтому её останавливаем сами.
      for (const run of rooms.has(id) ? teamRunsFor(rooms.get(id)).filter(isActiveWorkflow) : []) await teamStop(run);
      await request(roomPath(id), "DELETE");
      forgetRoom(id);
    } else {
      const room = await request(roomPath(id), "PATCH", { title });
      applyEvent({ type: "room_updated", room });
    }
    dialog.close();
  } catch (error) {
    showError("room-error", error);
  } finally {
    submit.disabled = cancel.disabled = false;
  }
});

request("/api/settings").then((config) => {
  const removed = Object.entries(config.acp_profiles?.removed_names || {});
  for (const [id, name] of removed) {
    if (providerInfo.has(id)) continue;
    names[id] = name;
    initials[id] = Array.from(name).slice(0, 2).join("");
  }
  if (removed.length && activeId) renderFeed(false);
  acpDefaults = config.agent_defaults?.acp || acpDefaults;
  setDesktopPreference("allowFast", !config.provider_options?.codex_disable_fast);
  // Инструкции агентам и подписи в окнах Windows ядро пишет само: ему нужен язык окна.
  if (window.__TAURI__ && (config.language || "ru") !== uiLanguage) return request("/api/settings", "PATCH", {language: uiLanguage});
}).catch(() => {});

async function loadModels() {
  if (modelCatalog && Date.now() - modelCatalogLoadedAt < 600000) return modelCatalog;
  if (!catalogRequest) {
    const loading = request("/api/models").then((result) => {
      if (catalogRequest !== loading) return loadModels();
      for (const list of Object.values(result || {})) if (Array.isArray(list)) for (const model of list) {
        model.name = trCore(model.name);
        model.description = trCore(model.description);
      }
      modelCatalog = result;
      modelCatalogLoadedAt = Date.now();
      renderControls();
      return result;
    }).finally(() => { if (catalogRequest === loading) catalogRequest = null; });
    catalogRequest = loading;
  }
  return catalogRequest;
}

function addOption(select, value, label) {
  const element = node("option", "", label);
  element.value = value;
  select.append(element);
}

function panelIsDrawer(id) {
  const shell = document.querySelector(".shell");
  return panelLayouts[id].narrow.matches || shell.classList.contains(`effective-${id}-drawer`) ||
    (id === "sidebar" && shell.classList.contains("split-navigation"));
}
function syncPanelLayout(drawer) {
  const { toggle } = panelLayouts[drawer.id];
  const overlay = panelIsDrawer(drawer.id);
  const saved = localStorage.getItem(layoutKey(drawer.id));
  const collapsed = !overlay && (saved ?? panelDefault(drawer.id)) === "closed";
  const open = overlay ? drawer.classList.contains("is-open") : !collapsed;
  const containsFocus = drawer.contains(document.activeElement);
  document.querySelector(".shell").classList.toggle(`hide-${drawer.id}`, collapsed);
  if (!open && containsFocus) {
    const origin = drawerTriggers.get(drawer);
    (origin?.getClientRects().length ? origin : toggle).focus();
  }
  drawer.inert = !open;
  drawer.setAttribute("aria-hidden", String(!open));
  toggle.setAttribute("aria-expanded", String(open));
  const label = panelToggleLabels[drawer.id][open ? "open" : "closed"];
  toggle.setAttribute("aria-label", label);
  toggle.title = label;
  if (drawer.id === "inspector") {
    for (const [section,button] of Object.entries({changes:'open-changes',review:'open-run-review',preview:'open-preview',tasks:'open-tasks','project-files':'open-project-files'})) {
      $(button).setAttribute('aria-expanded', String(open && panel === section));
    }
  }
}

function setDrawer(drawer, open, trigger = null) {
  if (!panelIsDrawer(drawer.id)) return;
  const wasOpen = drawer.classList.contains("is-open");
  drawer.classList.toggle("is-open", open);
  if (open) {
    drawerTriggers.set(drawer, trigger);
    syncPanelLayout(drawer);
    drawer.querySelector("button")?.focus();
  } else {
    syncPanelLayout(drawer);
    drawerTriggers.delete(drawer);
    if (wasOpen && drawer.id === "sidebar" && document.querySelector(".shell").classList.contains("split-navigation")) {
      focusSplitDraft();
    }
  }
}

function setPanelVisibility(drawer, open, trigger) {
  if (drawer.id === 'inspector' && panel === 'preview') {
    if (open) renderContext();
    else window.dispatchEvent(new Event('mecode-preview-panel-closed'));
  }
  if (panelIsDrawer(drawer.id)) {
    if (open) setDrawer($(drawer.id === "sidebar" ? "inspector" : "sidebar"), false);
    setDrawer(drawer, open, trigger);
    return;
  }
  localStorage.setItem(layoutKey(drawer.id), open ? "open" : "closed");
  syncPanelLayout(drawer);
}

function setRoomMenu(open) {
  $("room-action-list").hidden = !open;
  $("room-actions-toggle").setAttribute("aria-expanded", String(open));
}

$("room-actions-toggle").addEventListener("click", () => setRoomMenu($("room-action-list").hidden));
$("worktree-room").addEventListener("click", () => {
  setRoomMenu(false);
  void createWorktreeChat(rooms.get(activeId));
});
$("continue-room").addEventListener("click", () => {
  setRoomMenu(false);
  void handoffComposer();
});
$("room-search").addEventListener("input", scheduleMessageSearch);
$("message-search-toggle").addEventListener("click", () => {
  searchingMessages = !searchingMessages;
  $("message-search-toggle").setAttribute("aria-pressed", String(searchingMessages));
  const query = $("room-search");
  const label = searchingMessages ? tr("Поиск сообщений") : tr("Поиск чатов");
  $("message-search-toggle").title = searchingMessages ? tr("Искать по названию чата") : tr("Искать в сообщениях");
  query.setAttribute("aria-label", label);
  query.placeholder = label + "…";
  query.focus();
  scheduleMessageSearch();
});
$("room-list").addEventListener("click", async (event) => {
  const button = event.target.closest("button[data-room]");
  if (!button) return;
  const { room, seq } = button.dataset;
  if (!rooms.has(room)) {
    scheduleMessageSearch();
    return;
  }
  if (window.mecodeCanvas?.isOpen() && !seq && window.mecodeCanvas.show(room)) {
    setDrawer($("sidebar"), false);
    return;
  }
  if (paneFor(room) && !seq) {
    window.mecodeViews?.close();
    setDrawer($("sidebar"), false);
    paneFor(room).input.focus();
    return;
  }
  const sameMain = room === activeId && !projectsOpen && !showStartStats && $("chat-panes").classList.contains("is-split");
  if (!sameMain || seq) selectRoom(room, { load: !seq });
  setDrawer($("sidebar"), false);
  if (!seq && $("chat-panes").classList.contains("is-split")) draft.focus({preventScroll:true});
  if (seq) {
    window.mecodeViews?.close();
    try {
      await navigateHistory(Number(seq), "jump");
    } catch (error) {
      if (activeId === room) showError("inline-error", error);
    }
  }
});
for (const [id, { narrow, toggle }] of Object.entries(panelLayouts)) {
  const drawer = $(id);
  toggle.addEventListener("click", () => {
    setPanelVisibility(drawer, toggle.getAttribute("aria-expanded") !== "true", toggle);
  });
  narrow.addEventListener("change", () => {
    drawer.classList.remove("is-open");
    drawerTriggers.delete(drawer);
    syncPanelLayout(drawer);
  });
  syncPanelLayout(drawer);
}
// CSS zoom changes usable layout width without changing the window media query.
// Switch to temporary drawers rather than overriding saved pinned widths.
function syncEffectiveDrawerLayouts() {
  const shell = document.querySelector(".shell");
  for (const [id, threshold] of [["sidebar", 650], ["inspector", 940]]) {
    const cls = `effective-${id}-drawer`;
    const next = !panelLayouts[id].narrow.matches && (shell.clientWidth <= threshold || shell.hasAttribute("data-work-view") || shell.hasAttribute("data-minimal"));
    if (shell.classList.contains(cls) === next) continue;
    shell.classList.toggle(cls, next);
    const drawer = $(id);
    drawer.classList.remove("is-open");
    drawerTriggers.delete(drawer);
    syncPanelLayout(drawer);
  }
}
new ResizeObserver(syncEffectiveDrawerLayouts).observe(document.querySelector(".shell"));
syncEffectiveDrawerLayouts();
requestAnimationFrame(() => document.querySelector(".shell").classList.add("panels-ready"));
document.querySelector(".panel-close").addEventListener("click", () => setPanelVisibility($("inspector"), false));
function selectPanel(next) {
  if (panel === "plugins" && next !== "plugins") cleanupPluginFrames();
  if (panel === "preview" && next !== "preview") window.dispatchEvent(new Event("mecode-preview-panel-closed"));
  const switching = panel !== next;
  if (switching) $("inspector").scrollTop = 0;
  panel = next;
  const shown = $("inspector-toggle").getAttribute("aria-expanded") === "true";
  $("open-changes").setAttribute("aria-expanded", String(shown && panel === "changes"));
  $("open-run-review")?.setAttribute("aria-expanded", String(shown && panel === "review"));
  $("open-preview")?.setAttribute("aria-expanded", String(shown && panel === "preview"));
  $("open-tasks")?.setAttribute("aria-expanded", String(shown && panel === "tasks"));
  $("open-project-files")?.setAttribute("aria-expanded", String(shown && panel === "project-files"));
  for (const tab of document.querySelectorAll("button[data-panel]")) {
    tab.setAttribute("aria-pressed", String(tab.dataset.panel === next));
  }
  renderContext();
  if (switching && shown) uiMotion.enter($("panel-content"));
}

for (const button of document.querySelectorAll("button[data-panel]")) {
  button.addEventListener("click", () => selectPanel(button.dataset.panel));
}
$("open-limits").addEventListener("click", () => {
  setPanelVisibility($("sidebar"), true, $("open-limits"));
  setLimitsCollapsed(false);
  $("refresh-limits").focus();
  void loadLimits(true);
});
$("refresh-limits").addEventListener("click", () => void loadLimits(true));
function setLimitsCollapsed(collapsed) {
  $("limits-body").hidden = collapsed;
  $("sidebar-limits").classList.toggle("collapsed", collapsed);
  const toggle = $("limits-collapse");
  toggle.setAttribute("aria-expanded", String(!collapsed));
  toggle.title = collapsed ? tr("Показать лимиты") : tr("Свернуть лимиты");
  toggle.setAttribute("aria-label", toggle.title);
}
$("limits-collapse").addEventListener("click", () => setLimitsCollapsed(!$("limits-body").hidden));
setLimitsCollapsed(true);
setInterval(() => {
  for (const element of document.querySelectorAll("[data-reset]")) {
    element.textContent = resetText(Number(element.dataset.reset));
  }
}, 30000);
setInterval(() => {
  if (rooms.get(activeId)?.workflow && isActiveWorkflow(workflowRunsByRoom.get(activeId))) {
    void loadWorkflowRuns().catch(() => {});
  }
}, 2000);
document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || event.defaultPrevented || document.querySelector("dialog[open]")) return;
  if (!$("room-action-list").hidden) {
    setRoomMenu(false);
    $("room-actions-toggle").focus();
  } else {
    setDrawer($("inspector"), false);
    setDrawer($("sidebar"), false);
  }
});
document.addEventListener("click", (event) => {
  if (!$("room-actions").contains(event.target)) setRoomMenu(false);
});

const chatPanes = createChatPanes();
const splitChat = chatPanes[0];
initChatGrid();
initializeComposer();
initializeSettings();
initWorkDesigns();
initializeWorkspaceUi();
$("limits-tabs").addEventListener("click", (event) => {
  const tab = event.target.closest("[data-filter]");
  if (!tab) return;
  limitsFilter = tab.dataset.filter;
  renderLimits();
});
renderLimits();
selectRoom(null, { load: false });
if (apiBase) {
  connect();
  request("/api/health").then((result) => {
    health = result;
    renderContext();
  }).catch(() => {});
} else {
  $("connection-text").textContent = tr("Сервер недоступен");
}

function revealChatFile(event) {
  const link = event.target.closest?.(".feed [data-workspace-path]");
  const roomId = link && (paneAt(link)?.id || activeId);
  if (!roomId || event.defaultPrevented || !window.__TAURI__) return;
  event.preventDefault();
  const path = link.dataset.workspacePath;
  if (roomId === activeId && window.mecodeViews?.isOpen()) return window.mecodeViews.preview(path);
  if (viewerKind(path) === "model") return openInViewer(path, null, roomId);
  settingInvoke("workspace_reveal_file", { roomId, path })
    .catch((error) => showChatError(roomId, error));
}

document.addEventListener("keydown", (event) => {
  if (event.key === "Enter" && !event.repeat) revealChatFile(event);
});
document.addEventListener("click", (event) => {
  revealChatFile(event);
  const link = event.target.closest?.(".feed [data-href]");
  if (!link || event.defaultPrevented) return;
  let url;
  try { url = new URL(link.dataset.href); } catch { return; }
  if (!["http:", "https:"].includes(url.protocol)) return;
  event.preventDefault();
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  const here = location.hostname;
  if (settingsPreferences.rewriteLocalhost && !window.__TAURI__ && local && here && !["localhost", "127.0.0.1", "[::1]", ""].includes(here)) url.hostname = here;
  if (window.__TAURI__) settingInvoke("settings_open_url", { url: url.href }).catch((error) => showError("inline-error", error));
  else window.open(url.href, "_blank", "noopener");
});

initializeFirstSetup();
void mecodeUpdates.init();
