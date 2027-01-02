"use strict";

const pendingFiles = new Map();
const plannedRooms = new Set();
const fileLimit = 100 * 1024 * 1024;
const resolvingFiles = new Map();
const effortLabels = {
  none: tr("Выключено"), minimal: tr("Минимальное"), low: tr("Низкое"), medium: tr("Среднее"), high: tr("Высокое"),
  xhigh: tr("Очень высокое"), max: tr("Максимум"), ultra: tr("Ультра"), ultracode: tr("Ультракод"), persistent:"Persistent"
};
const composerPanels = {
  "chat-mode": "chat-mode-menu",
  "tools-toggle": "composer-tools-panel",
  "model-toggle": "composer-model-panel",
  "permission-toggle": "composer-permission-panel",
  "mode-role": "composer-role-panel",
  "context-toggle": "composer-context-panel"
};
let composerAgent = "claude";
let composerPanel = null;
let composerPlace = null; // где открыто меню: главное поле ввода, второй чат или окно доски (modes.js)
let modelEdit = null;
let agentWritePending = false;
let permissionAgent = null;
let handoffPending = false;
let pickedForRoom = null;
let promptRoom = null;
let promptsBusy = false;

function composerForRoom(id) {
  return id === mainPlace.id ? mainPlace : paneFor(id);
}

function showChatContinuation(source, next, place) {
  if (!place || composerForRoom(source) !== place) return;
  const canvas = window.mecodeCanvas;
  const onBoard = canvas?.paneFor(source) === place;
  if (onBoard && canvas.current() !== source) return;
  if (onBoard && canvas.show(next)) canvas.paneFor(next)?.input.focus({preventScroll: true});
  else if (place === mainPlace || onBoard) {
    selectRoom(next);
    draft.focus();
  } else place.open(next);
}

function bindComposerDraft(place, refresh, createRoom) {
  const { input, form } = place;
  const save = () => {
    drafts.set(place.id, input.value);
    refresh();
  };
  async function send(now) {
    const opened = place.id;
    if ((!opened && !createRoom) || place.part("send").disabled) return;
    const raw = input.value;
    suggestions.close();
    const text = await commandText(opened, raw, (value) => {
      drafts.set(opened, value);
      if (place.id === opened) {
        input.value = value;
        refresh();
      }
    });
    if (text === null) return;
    const id = opened || await createRoom?.();
    if (id) await sendChatMessage(id, raw, now, text);
  }
  const suggestions = new SuggestionList({input, list: place.part("mention-list"), form, changed: save,
    submit: () => void send(sendsNow(false))});
  input.addEventListener("input", save);
  input.addEventListener("paste", event => handleDraftPaste(event, place.id));
  input.addEventListener("keydown", event => {
    if (event.isComposing || suggestions.key(event) || event.key !== "Enter" || event.shiftKey) return;
    const modified = event.ctrlKey || event.metaKey;
    if (settingsPreferences.sendKey !== "enter" && !modified) return;
    event.preventDefault();
    void send(sendsNow(settingsPreferences.sendKey === "enter" && modified));
  });
  form.addEventListener("submit", event => {
    event.preventDefault();
    void send(sendsNow(false));
  });
  place.sendNowButton.onclick = () => void send(true);
  return suggestions;
}

function modelEntries(agent, roomId = activeId) {
  const provider = providerInfo.get(agent);
  const visible = provider?.visible_models;
  if (provider?.chat_api || provider?.claude_api) {
    return visible.map((id, i) => ({
      id, name: provider.model_names?.[id] || id, is_default: i === 0,
      efforts: provider.chat_api ? chatEfforts(provider, id) : []
    }));
  }
  if (provider?.freehand) {
    const edit = modelEdit?.agent === agent ? modelEdit : null;
    return freehandEntries(visible, edit?.catalog, edit?.model);
  }
  return visible ? visible.map((id, index) => ({ id, name: id, is_default: index === 0, efforts: ["low", "medium", "high"] })) : window.cliAccounts?.catalog?.(agent,roomId,modelCatalog?.[agent]||[]) ?? modelCatalog?.[agent] ?? [];
}

// Ядро учитывает и каталог, и сохранённую настройку. Пустой список оставляет только «Авто».
function chatEfforts(provider, id) {
  const levels = provider.model_efforts?.[id];
  return Array.isArray(levels) ? levels : ["low", "medium", "high"];
}

// Профиль подключения модели: OpenAI Chat Completions или Anthropic Messages.
// У обоих в чате одинаковые режимы: текст, файлы проекта, полный доступ.
function isModelApi(agent) {
  const provider = providerInfo.get(agent);
  return Boolean(provider?.chat_api || provider?.claude_api);
}

function modelEntry(agent, id, roomId = activeId) {
  const entries = modelEntries(agent, roomId);
  return entries.find((entry) => entry.id === id) || (!id ? entries.find((entry) => entry.is_default) : null);
}

function canUseFast(agent, entry) {
  return entry?.fast === true && (agent === "claude" || (agent === "codex" && settingsPreferences.allowFast));
}

// Что даёт ускорение и чем за него платят: одинаково для кнопки у поля ввода и в списке моделей.
function fastText(agent, entry) {
  return [tr("Ускорение") + (entry?.fast_speed ? ` ${entry.fast_speed}` : ""),
    agent === "claude" ? tr("Возможна отдельная оплата кредитами") : tr("Повышенный расход лимита")];
}

// «Ультракод» есть только у самого Claude Code и у моделей с уровнем «Очень высокое».
function canUltracode(agent, entry) {
  return agent === "claude" && Boolean(entry?.efforts?.includes("xhigh"));
}
function ultracodeText(on) {
  return tr("Ультракод") + (on ? tr(" включён") : "") + ". " + tr("Claude сам делит задачу между помощниками. Уровень рассуждения прежний, лимит тратится быстрее.");
}

function regularEfforts(entry) {
  return [...new Set(["", ...(entry?.efforts || []).filter(v => v !== "persistent")])];
}

function rememberedEffort(edit, save = false) {
  const key = "mecode.prePersistent." + edit.id + "." + edit.model;
  try {
    if (save && edit.effort !== "persistent") localStorage.setItem(key, edit.effort || "");
    const level = localStorage.getItem(key) || "";
    if (regularEfforts(modelEntry(edit.agent,edit.model,edit.id)).includes(level)) return level;
  } catch { /* Storage is optional. Auto is a valid fallback. */ }
  return "";
}

function modelLabel(agent, id) {
  if (id === AUTO_MODEL && agents.includes(agent)) return autoModelName;
  return modelEntry(agent, id)?.name || id || tr("По умолчанию");
}

let acpDefaults = { permission: "edits" };
const permissionLevels = ["read", "edits", "auto", "full"];

function providerPermissions(agent) {
  return providerInfo.get(agent)?.capabilities.permissions || (agents.includes(agent) ? permissionLevels : ["read", "edits"]);
}

function permissionLabel(agent, mode) {
  if (isModelApi(agent)) {
    if (mode === "text" || (mode === "read" && !providerPermissions(agent).includes("edits"))) return tr("Только текст");
    return {read:tr("Только чтение"), edits:tr("Разрешать правки"), auto:tr("Автопроверка"), full:tr("Полный доступ")}[mode] || tr("Доступ");
  }
  if (providerInfo.get(agent)?.freehand && mode === "read") return tr("Запуск запрещён");
  return !providerPermissions(agent).includes("full") && mode === "edits"
    ? tr("Разрешать запросы") : permissions[mode]?.[0] || tr("Доступ");
}

function availablePermissions(agent, room) {
  const maximum = room?.project_permissions?.[agent] || "full";
  return providerPermissions(agent).filter((mode) => permissionLevels.indexOf(mode) <= permissionLevels.indexOf(maximum));
}

function effectivePermission(settings, room, agent = composerAgent) {
  if (!settings) return null;
  if (settings.enable_files === false && isModelApi(agent)) return "text";
  const level = permissionLevels.indexOf(settings.permission);
  return availablePermissions(agent, room).filter((mode) => permissionLevels.indexOf(mode) <= level).at(-1);
}

function composerAgentSettings(room, agent = composerAgent) {
  if (!room) return null;
  const provider = providerInfo.get(agent);
  const settings = room.agents?.[agent] || (!agents.includes(agent) ? acpDefaults : null);
  const visible = provider?.visible_models;
  if (!visible || !settings) return settings;
  // Выбор в текущем чате может быть из живого каталога, не из сохранённых ID профиля.
  const selected = settings.model && (provider.freehand || visible.includes(settings.model));
  if (provider.chat_api || provider.claude_api) {
    const enabled = !!room.chat_tools?.includes(agent);
    const full = enabled && settings.permission === "full";
    const access = providerPermissions(agent).includes("edits") ? {enable_files:enabled} : {};
    const model = selected ? settings.model : visible[0];
    const allowed = provider.chat_api ? chatEfforts(provider, model).includes(settings.effort) : full;
    return {...settings, ...access, model, effort:allowed ? settings.effort || "" : "", permission:enabled?settings.permission:"read", fast:false};
  }
  return { ...settings, model: selected ? settings.model : visible[0], effort: settings.effort || "", fast: false };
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
  writeText($("model-current"), custom ? currentModel.split("/").at(-1) : `${agentName} · ${currentModel}`);
  const effortLabel = effortLabels[effort] || effort || tr("Авто");
  const entry = modelEntry(composerAgent, settings?.model || "");
  const showFast = Boolean(room && settings) && canUseFast(composerAgent, entry);
  const fast = showFast && settings.fast;
  writeText($("effort-current"), effortLabel);
  // Уровень подберётся вместе с моделью: «Авто» рядом читалось бы как второй выбор.
  const automatic = settings?.model === AUTO_MODEL;
  $("effort-current").hidden = automatic;
  const modelSummary = [$("model-current").textContent,automatic ? "" : effortLabel,fast ? tr("Ускорение") : ""].filter(Boolean).join(" · ");
  $("model-toggle").title = custom ? tr`Модель агента ${agentName} · ${currentModel}` : tr`Выбрать модель и уровень рассуждения. Сейчас: ${modelSummary}`;
  $("model-toggle").setAttribute("aria-label", custom ? tr`Выбрать модель агента ${agentName}` : tr("Выбрать модель и уровень рассуждения"));
  $("model-toggle").hidden = !hasModels;
  const canEdit = connected && !creatingRoom && !room?.workflow;
  $("model-toggle").disabled = !hasModels || !canEdit || Boolean(room && !settings);
  if (!hasModels && composerPanel === "model-toggle" && composerPlace === mainPlace) closeComposerPopover();
  const [speed, cost] = fastText(composerAgent, entry);
  $("fast-toggle").hidden = !showFast;
  $("fast-toggle").disabled = !canEdit;
  $("fast-toggle").setAttribute("aria-pressed", String(fast));
  $("fast-toggle").title = `${speed}${fast ? tr(" включено") : ""}. ${cost}`;
  const showUltra = Boolean(room && settings) && canUltracode(composerAgent, entry);
  $("ultracode-toggle").hidden = !showUltra;
  $("ultracode-toggle").disabled = !canEdit;
  $("ultracode-toggle").setAttribute("aria-pressed", String(Boolean(showUltra && settings.ultracode)));
  $("ultracode-toggle").title = ultracodeText(showUltra && settings.ultracode);
  $("permission-toggle").disabled = !canEdit || Boolean(room && !settings);
  $("permission-toggle").classList.toggle("full-access", effective === "full");
  writeText($("permission-current"), permissionLabel(composerAgent, effective));
  $("permission-toggle").title = tr`Выбрать режим доступа. Сейчас: ${$("permission-current").textContent}`;
  if (composerPanel === "permission-toggle") {
    if (permissionAgent === composerAgent) renderPermissionPicker(settings);
    else closeComposerPopover();
  }
  renderContextPopover(room);
  renderComposerTools(mainPlace, !canEdit);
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
    heading.append(node("strong", "", tr`${percentage}% занято`));
    block.append(meter(usage.used, usage.window, tr`Контекст ${names[agent]}`));
  }
  const stats = node("div", "context-line-stats");
  const fmt = n => contextCount.format(n);
  if (usage?.used == null) stats.append(node("span", "", tr("Нет данных о токенах")));
  else if (percentage === null) stats.append(node("span", "", tr`${fmt(usage.used)} ток.`), node("span", "", tr("Размер окна неизвестен")));
  else stats.append(node("span", "", tr`${fmt(usage.used)} из ${fmt(usage.window)} ток.`),
    node("span", "", tr`Свободно ${fmt(Math.max(0, usage.window - usage.used))}`));
  block.append(stats);
  return block;
}

const CONTEXT_NEARLY_FULL = 85;
const contextCount = new Intl.NumberFormat(uiLocale);

// Each row is disjoint. A missing subset means "unknown", not zero.
function contextRows(usage) {
  const b = usage?.breakdown;
  const count = n => Number.isSafeInteger(n) && n >= 0;
  if (!b || !count(b.input) || !count(b.output) || b.input + b.output !== usage.used) return [];
  const rows = [];
  if (count(b.cached) && b.cached <= b.input) {
    rows.push([tr("Ввод из кэша"), b.cached, "cache"], [tr("Ввод без кэша"), b.input - b.cached, "input"]);
  } else rows.push([tr("Входные данные"), b.input, "input"]);
  if (count(b.reasoning) && b.reasoning <= b.output) {
    rows.push([tr("Рассуждения"), b.reasoning, "reason"], [tr("Ответ и команды"), b.output - b.reasoning, "output"]);
  } else rows.push([tr("Вывод модели"), b.output, "output"]);
  return rows;
}

const contextShort = new Intl.NumberFormat(uiLocale, { notation: "compact", maximumFractionDigits: 1 });
const contextShare = new Intl.NumberFormat(uiLocale, { style: "percent", minimumFractionDigits: 1, maximumFractionDigits: 1 });

// Разделы окна Claude: название и цвет. Незнакомый раздел новой версии CLI остаётся под своим именем.
const claudeContextParts = {
  messages: [tr("Сообщения"), "messages"],
  mcp_tools: [tr("Инструменты MCP"), "mcp"],
  system_tools: [tr("Системные инструменты"), "tools"],
  system_prompt: [tr("Системный промпт"), "prompt"],
  skills: ["Skills", "other"],
  mcp_instructions: [tr("Инструкции MCP-сервера"), "other"],
  memory_files: [tr("CLAUDE.md и память"), "memory"],
  custom_agents: [tr("Помощники"), "agents"],
  mcp_tools_deferred: [tr("Инструменты MCP (отложенная загрузка)"), "later"],
  system_tools_deferred: [tr("Системные инструменты (отложенная загрузка)"), "later"]
};
const contextPart = (id, name) => Object.hasOwn(claudeContextParts, id) ? claudeContextParts[id] : [name, "other"];

// Разбивка считается не на каждый запрос. Между подсчётами меняется только переписка,
// поэтому её размер выводится из точного размера всего контекста.
function claudeContextRows(report, used = report.used) {
  const fixed = report.parts.filter(({ id }) => id !== "messages").reduce((sum, part) => sum + part.tokens, 0);
  const talk = used === report.used ? report.parts.find(({ id }) => id === "messages")?.tokens || 0 : Math.max(0, used - fixed);
  const parts = report.parts.filter(({ id }) => id !== "messages");
  if (talk) parts.push({ id: "messages", name: "Messages", tokens: talk });
  return parts.map(({ id, name, tokens }) => {
    const [label, kind] = contextPart(id, name);
    return [label, tokens, kind];
  }).sort((a, b) => b[1] - a[1]);
}

const claudeCompactReserve = 33000;
// Сколько окна остаётся до автосжатия. Порог 0 означает «решает Claude Code»: он сжимает у самого конца окна.
function contextLimit(windowSize, chosen) {
  const automatic = windowSize - claudeCompactReserve;
  return chosen > 0 ? Math.min(Math.max(chosen, 67000), automatic) : automatic;
}

function contextSwatchRow(label, tokens, share, kind) {
  const name = node("dt", "context-" + kind);
  name.append(node("i"), node("span", "", label));
  name.title = label;
  const count = node("dd", "context-count", contextShort.format(tokens));
  count.title = contextCount.format(tokens) + tr(" токенов");
  return [name, count, node("dd", "context-share", share)];
}

// Последний подсчёт для открытого чата: { room, used, loading, data, error }.
let contextReport = null;
// Порог автосжатия из настроек; null, пока не прочитан.
let contextCompactAt = null;
const openContextLists = new Set();

function contextPlace() {
  return composerPanel === "context-toggle" ? composerPlace : null;
}

function renderOpenContext() {
  const place = contextPlace();
  if (place) renderContextPopover(rooms.get(place.id), place);
}

function keepContextReport(id, usage, data) {
  if (id === (contextPlace()?.id ?? activeId)) contextReport = { room: id, used: usage.used, loading: false, data, error: null };
}

async function loadContextCompactAt() {
  try {
    const value = Number((await request("/api/settings")).provider_options?.claude_compact_at) || 0;
    if (value === contextCompactAt) return;
    contextCompactAt = value;
    renderOpenContext();
  } catch { /* Без настройки панель покажет порог, который назвал сам Claude Code. */ }
}

// Подсчёт идёт при открытии панели и после каждого ответа, пока она открыта, но не на каждом шаге агента.
async function loadContextReport(again = false) {
  const id = contextPlace()?.id;
  const used = rooms.get(id)?.context?.claude?.used;
  if (!used || !connected) return;
  const known = contextReport?.room === id ? contextReport : null;
  if (known?.loading || known?.used === used && !again) return;
  const report = contextReport = { room: id, used, loading: true, data: known?.data || null, error: null };
  const show = () => { if (contextReport === report && contextPlace()?.id === id) renderOpenContext(); };
  show();
  try {
    report.data = await request(roomPath(id, "/context"));
  } catch (error) {
    report.data = null;
    report.error = errorText(error);
  }
  report.loading = false;
  show();
}

function contextCompactSelect(windowSize) {
  const select = node("select", "context-compact-at");
  select.setAttribute("aria-label", tr("Автосжатие при"));
  const values = [200000, 300000, 400000, 600000, 800000].filter((value) => value < windowSize);
  const current = contextCompactAt > 0 && contextCompactAt < windowSize ? contextCompactAt : 0;
  if (current && !values.includes(current)) values.push(current);
  for (const value of values.sort((a, b) => a - b)) addOption(select, String(value), contextShort.format(value));
  addOption(select, "0", contextShort.format(windowSize));
  select.value = String(current);
  select.title = tr("Для всех чатов с Claude, со следующего сообщения");
  select.disabled = contextCompactAt === null;
  select.addEventListener("change", async () => {
    const roomId = contextPlace()?.id;
    const before = contextCompactAt;
    contextCompactAt = Number(select.value);
    renderOpenContext();
    try {
      await saveCoreSettings({ provider_options: { claude_compact_at: contextCompactAt } });
    } catch (error) {
      contextCompactAt = before;
      renderOpenContext();
      showChatError(roomId, error);
    }
  });
  return select;
}

function contextList(list) {
  const details = node("details", "context-list");
  details.open = openContextLists.has(list.id);
  details.addEventListener("toggle", () => {
    if (details.open) openContextLists.add(list.id);
    else openContextLists.delete(list.id);
  });
  const summary = node("summary");
  summary.append(node("span", "", contextPart(list.id, list.id)[0]), node("span", "", contextCount.format(list.items.length)));
  const items = node("ul");
  for (const { name, tokens } of list.items) {
    const item = node("li");
    const label = node("span", "", name);
    label.title = name;
    item.append(label, node("span", "", tokens ? contextShort.format(tokens) : "—"));
    items.append(item);
  }
  details.append(summary, items);
  return details;
}

function appendPromptParts(block, agent, usage) {
  const parts = usage.prompt_chars;
  if (Array.isArray(parts) && parts.length === 6 && parts.every(n => Number.isSafeInteger(n) && n >= 0)) {
    const labels = [tr("Сообщения"), tr("Ваши инструкции"), tr("Проект и память"), tr("Пути вложений"), tr("Правила и разметка"), tr("Сводка и цитаты")];
    const estimate = n => Math.ceil(n / 3);
    const details = node("details", "context-list context-prompt");
    details.open = openContextLists.has(agent + "-prompt");
    details.addEventListener("toggle", () => openContextLists[details.open ? "add" : "delete"](agent + "-prompt"));
    const summary = node("summary");
    summary.append(node("span", "", tr("Что отправил Mecode")), node("span", "", "≈ " + contextShort.format(estimate(parts.reduce((a, b) => a + b, 0)))));
    const items = node("ul");
    parts.forEach((value, i) => {
      if (!value) return;
      const item = node("li");
      item.append(node("span", "", labels[i]), node("span", "", "≈ " + contextCount.format(estimate(value))));
      items.append(item);
    });
    details.append(summary, items);
    details.title = tr("Текст и пути уже входят во ввод. Содержимое вложений здесь не учитывается.");
    const group = node("div", "context-lists");
    group.append(details);
    block.append(group);
  }
}

function contextAgentPanel(agent, usage, titled, report) {
  const block = node("section", `context-agent ${agent}`);
  if (titled) block.append(node("h3", "", names[agent]));
  if (usage?.used == null) {
    block.append(node("p", "context-note", tr("Нет данных о токенах. Они появятся после следующего ответа.")));
    return block;
  }
  const { used, window: size } = usage;
  const total = node("div", "context-total");
  if (!(size > 0)) {
    total.append(node("span", "", tr`Использовано: ${contextShort.format(used)}`), node("span", "", tr("Размер окна неизвестен")));
    block.append(total);
    appendPromptParts(block, agent, usage);
    return block;
  }
  const share = (value) => contextShare.format(value / size);
  const data = report?.data;
  const limit = agent === "claude" ? contextLimit(size, contextCompactAt ?? data?.compact_at ?? 0) : size;
  const rows = data ? claudeContextRows(data, used) : agent === "codex" ? contextRows(usage) : [];
  const reserve = Math.max(0, size - Math.max(limit, used));
  const free = Math.max(0, limit - used);

  total.append(node("span", "", tr`Использовано: ${contextPercent(usage)} %`),
    node("span", "", `${contextShort.format(used)} / ${contextShort.format(size)}`));
  total.lastChild.title = tr`${contextCount.format(used)} из ${contextCount.format(size)} токенов`;
  const bar = node("div", "context-bar");
  bar.setAttribute("role", "img");
  bar.setAttribute("aria-label", tr`Занято ${contextPercent(usage)} % окна`);
  for (const [, value, kind] of rows.length ? rows : [["", used, "messages"]]) {
    const segment = node("span", "context-" + kind);
    segment.style.flexGrow = String(value);
    bar.append(segment);
  }
  for (const [value, kind] of [[free, "free"], [reserve, "reserve"]]) {
    if (!value) continue;
    const segment = node("span", "context-" + kind);
    segment.style.flexGrow = String(value);
    bar.append(segment);
  }
  block.append(total, bar);

  if (agent === "claude") {
    const auto = node("div", "context-auto");
    auto.append(node("span", "", tr("Автосжатие при")), contextCompactSelect(size));
    block.append(auto, node("p", "context-note", tr("Чем ниже значение, тем меньше расходуется лимит. Claude раньше создаёт сводку старых сообщений.")));
  }
  if (used >= limit) block.append(node("p", "context-note context-warning", tr("Порог пройден: Claude сожмёт старую переписку со следующим сообщением.")));
  else if (contextPercent(usage) >= CONTEXT_NEARLY_FULL) {
    block.append(node("p", "context-note context-warning", tr("Место заканчивается. Сожмите контекст или продолжите в новом чате.")));
  }

  const list = node("dl", "context-rows");
  for (const [label, value, kind] of rows) list.append(...contextSwatchRow(label, value, share(value), kind));
  if (rows.length) list.append(node("div", "context-gap"));
  if (reserve) list.append(...contextSwatchRow(tr("Буфер автосжатия"), reserve, share(reserve), "reserve"));
  list.append(...contextSwatchRow(tr("Свободное место"), free, share(free), "free"));
  if (data?.deferred?.length) {
    list.append(node("div", "context-gap"));
    for (const part of [...data.deferred].sort((a, b) => b.tokens - a.tokens)) {
      list.append(...contextSwatchRow(contextPart(part.id, part.name)[0], part.tokens, "—", "later"));
    }
  }
  block.append(list);

  if (report?.loading && !data) block.append(node("p", "context-note", tr("Считаем, чем занято окно…")));
  if (report?.error) {
    const failed = node("p", "context-note", report.error + " ");
    const button = node("button", "context-refresh", tr("Повторить"));
    button.type = "button";
    button.addEventListener("click", () => { void loadContextReport(true); });
    failed.append(button);
    block.append(failed);
  }
  // На телефоне этого раздела настроек нет.
  if (!window.MECODE_PHONE) {
    const heavy = [["memory_files", tr("CLAUDE.md и память")], ["skills", tr("Навыки")]]
      .map(([id, name]) => [name, data?.parts?.find(part => part.id === id)?.tokens || 0]).filter(([, tokens]) => tokens > 5000);
    const tip = node("p", "context-note", heavy.length ? heavy.map(([name, tokens]) => tr`${name}: ${contextShort.format(tokens)} токенов в каждом запросе.`).join(" ") + " " : "");
    const open = node("button", "context-refresh", heavy.length ? tr("Как сократить") : tr("Настройки расхода"));
    open.type = "button";
    open.addEventListener("click", () => { closeComposerPopover(true); bbOpenSettingsPage("context"); });
    tip.append(open);
    block.append(tip);
  }
  if (agent === "codex" && !rows.length) block.append(node("p", "context-note", tr("Для этого ответа Codex не передал разбивку токенов.")));
  const order = ["mcp_tools", "skills", "mcp_tools_deferred", "memory_files", "custom_agents"];
  const lists = [...(data?.lists || [])].sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id));
  if (lists.length) {
    const group = node("div", "context-lists");
    group.append(...lists.map(contextList));
    block.append(group);
  }
  appendPromptParts(block, agent, usage);
  return block;
}

let contextPanelKey;
function renderContextPopover(room, place = mainPlace, used = usedContextAgents(room)) {
  const toggle = place.contextButton, [ring, indicator] = toggle.children;
  const target = place.agent;
  const measured = used.map((agent) => ({ agent, percent: contextPercent(room.context?.[agent]) }))
    .filter(({ percent }) => percent !== null);
  const largest = measured.reduce((max, entry) => !max || entry.percent > max.percent ? entry : max, null);
  const selected = used.includes(target) ? target : largest?.agent || used[0];
  const usage = room?.context?.[selected];
  const percent = contextPercent(usage);
  indicator.hidden = usage?.used == null;
  indicator.textContent = percent != null ? `${percent}%` : usage?.used != null ? tokenNumber.format(usage.used) : "";
  ring.className = percent != null ? `context-ring known ${selected}` : "context-ring";
  ring.style.setProperty("--used", `${percent ?? 0}%`);
  ring.classList.toggle("nearly-full", percent >= CONTEXT_NEARLY_FULL);
  const summary = used.map((agent) => `${names[agent]}: ${contextSummary(room.context?.[agent])}`).join(" · ");
  toggle.disabled = !room;
  toggle.title = summary ? tr`Контекст: ${summary}` : tr("Окно контекста");
  toggle.setAttribute("aria-label", toggle.title);
  if (contextPlace() !== place) return;
  // Keep the disclosure, focus and scroll position across unrelated room events.
  const busy = Boolean(room?.busy.length || room?.queued?.length);
  const report = contextReport?.room === room?.id ? contextReport : null;
  // Пока панель открыта, она следит за контекстом сама: после ответа и после сжатия.
  const stale = room?.context?.claude?.used && report?.used !== room.context.claude.used;
  if (stale && !report?.loading && !room.busy.includes("claude")) {
    queueMicrotask(() => { if (contextPlace()?.id === room.id) void loadContextReport(); });
  }
  const compacting = busy && room.busy.some((agent) => /^Сжимает контекст/.test(turnEntry(room.id, agent)?.action?.phase || ""));
  const key = JSON.stringify([room?.id, selected, used.map(agent => [agent, names[agent], room?.context?.[agent]]), busy, compacting, contextCompactAt,
    report && [report.used, report.loading, report.error, report.data?.used]]);
  if (key === contextPanelKey) return;
  contextPanelKey = key;
  $("context-actions").hidden = !used.length || Boolean(room?.workflow);
  $("context-compact").disabled = busy;
  $("context-compact").textContent = compacting ? tr("Сжимаем…") : tr("Сжать сейчас");
  $("context-compact").title = busy ? tr("Сначала дождитесь ответа агентов") : tr("Старую переписку заменит краткая сводка. История чата останется.");
  const focused = $("composer-context").contains(document.activeElement);
  // Выбранный агент первым: чаще всего смотрят именно его.
  const shown = [...used].sort((a, b) => (b === selected) - (a === selected));
  const contents = used.length
    ? shown.map((agent) => contextAgentPanel(agent, room.context?.[agent], used.length > 1, agent === "claude" ? report : null))
    : [node("p", "context-empty", tr("Контекст появится после первого ответа агента."))];
  $("composer-context").replaceChildren(...contents);
  if (focused) $("composer-context-panel").focus({ preventScroll: true });
}

// Position footer menus against the actual pane, not the entire desktop. DOMRects
// include the interface zoom; positioning properties use unscaled CSS pixels.
let stopComposerFit = null;
// Окно роли открывает карточка агента: она перерисовывается, поэтому каждый раз ищем её заново.
function composerOpener(key) {
  if (key === "context-toggle") return composerPlace.contextButton;
  if (key === "tools-toggle") return composerPlace.toolsButton;
  return key === "mode-role" ? modeRoleCard() : key === "chat-mode" ? composerPlace.modeButton : key === "model-toggle" ? composerPlace.modelButton : $(key);
}

function fitComposerPopover(key) {
  // На доске меню лежит поверх холста: внутри окна его обрезал бы край, а масштаб холста сделал бы нечитаемым.
  const menu = $(composerPanels[key]), form = menu.closest("form") || menu.parentElement, pane = menu.closest(".conversation") || form;
  // Панель контекста длиннее меню, а главное действие у неё внизу.
  const limit = key === "context-toggle" ? 700 : 480;
  const place = () => {
    const button = composerOpener(key);
    if (menu.hidden || !menu.isConnected || !button) return;
    const rect = pane.getBoundingClientRect(), trigger = button.getBoundingClientRect();
    const box = form.getBoundingClientRect();
    const scale = form.currentCSSZoom || box.width / form.offsetWidth || 1;
    const top = Math.max(0, rect.top) + 6 * scale;
    const bottom = Math.min(innerHeight, rect.bottom) - 6 * scale;
    const gap = 5 * scale;
    const above = Math.min(bottom, trigger.top - gap);
    const below = Math.max(top, trigger.bottom + gap);
    // Меню режима и окно роли должны быть видны целиком: выбираем сторону, где помещаются.
    const whole = key === "chat-mode" || key === "mode-role";
    const upward = above - top >= Math.min((whole ? menu.scrollHeight + 2 : 196) * scale,bottom - below);
    const anchor = upward ? above : below;
    menu.style.top = upward ? "auto" : (anchor - box.top) / scale - form.clientTop + "px";
    menu.style.bottom = upward ? (box.bottom - anchor) / scale - form.clientTop + "px" : "auto";
    menu.style.maxHeight = Math.max(0,Math.min(limit,(upward ? anchor - top : bottom - anchor) / scale)) + "px";
    menu.classList.toggle("below", !upward);
    // Меню режима и окно роли стоят под своей кнопкой, а не у края поля. На доске у поля своего края нет, там так стоит и панель модели.
    if (whole || composerPlace !== mainPlace) {
      const wide = menu.offsetWidth, room = box.width / scale;
      menu.style.left = Math.max(6, Math.min(room - wide - 8, (trigger.left - box.left) / scale)) + "px";
    }
  };
  place();
  const observer = new ResizeObserver(place);
  for (const item of [menu,form,pane]) observer.observe(item);
  const onScroll = e => { if (!menu.contains(e.target)) place(); };
  window.addEventListener("scroll",onScroll,true);
  window.addEventListener("resize",place);
  return () => {
    observer.disconnect();
    window.removeEventListener("scroll",onScroll,true);
    window.removeEventListener("resize",place);
    for (const name of ["top","bottom","max-height","left"]) menu.style.removeProperty(name);
  };
}

function closeComposerPopover(restoreFocus = false) {
  if (!composerPanel) return;
  const opener = composerOpener(composerPanel), menu = $(composerPanels[composerPanel]), models = composerPanel === "model-toggle" && composerPlace === mainPlace;
  // Скрытое меню теряет фокус и просит закрыть себя ещё раз: к этому времени оно уже закрыто.
  composerPanel = composerPlace = null;
  modelEdit = null;
  permissionAgent = null;
  menu.hidden = true;
  opener?.setAttribute("aria-expanded", "false");
  stopComposerFit?.();
  stopComposerFit = null;
  if (menu.parentElement !== composer) composer.append(menu);
  if (restoreFocus) opener?.focus({ preventScroll: true });
  if (models && followChatTarget()) renderComposerControls(rooms.get(activeId));
}

function markChatMode(mode) {
  for (const option of $("chat-mode-menu").querySelectorAll("[data-mode]")) option.setAttribute("aria-checked", String(option.dataset.mode === mode));
}
function renderChatMode(mode, disabled, place = mainPlace) {
  const trigger = place.modeButton, opened = composerPanel === "chat-mode" && composerPlace === place;
  trigger.disabled = disabled;
  if (disabled && opened) closeComposerPopover();
  const option = $("chat-mode-menu").querySelector(`[data-mode="${mode}"]`), name = option.querySelector("strong").textContent;
  trigger.dataset.mode = mode;
  writeText(trigger.firstElementChild, !modes[mode] && place.plainMode || option.dataset.short || name);
  trigger.setAttribute("aria-label", tr("Режим чата · ") + name);
  // Меню одно на все чаты: отмечаем в нём режим того, где оно открыто, а закрытое показывает главный.
  if (opened || place === mainPlace && composerPanel !== "chat-mode") markChatMode(mode);
}

function initializeModeButton(place) {
  const trigger = place.modeButton, menu = $("chat-mode-menu");
  trigger.addEventListener("click", () => showComposerPopover("chat-mode", place));
  trigger.addEventListener("keydown", event => {
    if (!["ArrowDown", "ArrowUp"].includes(event.key)) return;
    event.preventDefault();
    if (composerPanel !== "chat-mode") showComposerPopover("chat-mode", place);
    const options = [...menu.querySelectorAll("[data-mode]")];
    options[event.key === "ArrowDown" ? 0 : options.length - 1].focus({ preventScroll: true });
  });
  trigger.addEventListener("focusout", event => {
    if (composerPanel === "chat-mode" && composerPlace === place && !menu.contains(event.relatedTarget)) closeComposerPopover();
  });
}

function initializeChatMode() {
  const menu = $("chat-mode-menu");
  const options = [...menu.querySelectorAll("[data-mode]")];
  initializeModeButton(mainPlace);
  menu.addEventListener("click", event => {
    const item = event.target.closest("[data-mode]"), place = composerPlace;
    if (!item || !place || place.modeButton.disabled) return;
    closeComposerPopover(true);
    void changeChatMode(item.dataset.mode, place);
  });
  menu.addEventListener("keydown", event => {
    const open = options.filter(option => !option.disabled);
    const index = open.indexOf(event.target);
    const next = { ArrowDown: index + 1, ArrowUp: index - 1, Home: 0, End: open.length - 1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    open[(next + open.length) % open.length].focus({ preventScroll: true });
  });
  menu.addEventListener("focusout", event => {
    if (composerPanel === "chat-mode" && event.relatedTarget !== composerPlace.modeButton && !menu.contains(event.relatedTarget)) closeComposerPopover();
  });
}

function showComposerPopover(key, place = mainPlace) {
  const togglingOff = composerPanel === key && composerPlace === place;
  if (agentWritePending && !togglingOff && (key === "model-toggle" || key === "permission-toggle")) return;
  closeComposerPopover(togglingOff);
  if (togglingOff) return;
  suggestions.close();
  composerPanel = key;
  composerPlace = place;
  const opened = $(composerPanels[key]);
  if (opened.parentElement !== place.panels) place.panels.append(opened);
  if (key === "mode-role") renderModeRole();
  if (key === "chat-mode") markChatMode(place.modeButton.dataset.mode);
  composerOpener(key)?.setAttribute("aria-expanded", "true");
  opened.hidden = false;
  stopComposerFit = fitComposerPopover(key);
  if (key === "chat-mode") {
    const menu = $("chat-mode-menu");
    (menu.querySelector('[aria-checked="true"]') || menu.firstElementChild).focus({preventScroll:true});
  } else if (key === "model-toggle") {
    $("model-search").value = "";
    loadModelEditor();
    $("model-search").focus({preventScroll:true});
  } else if (key === "permission-toggle") {
    permissionAgent = composerAgent;
    $("permission-confirm").hidden = true;
    showError("permission-error", null);
    renderPermissionPicker(composerAgentSettings(rooms.get(activeId)));
    ($("permission-options").querySelector('[aria-pressed="true"]') || $("permission-options").firstElementChild)?.focus();
  } else if (key === "context-toggle") {
    renderOpenContext();
    void loadContextReport();
    void loadContextCompactAt();
    $("composer-context-panel").focus({ preventScroll: true });
  } else if (key === "mode-role") {
    ($("composer-role-panel").querySelector('[aria-pressed="true"]') || $("composer-role-panel").querySelector("button"))?.focus({ preventScroll: true });
  } else if (key === "tools-toggle") {
    renderComposerTools(place, place.toolsButton.disabled);
    renderProjectContext();
    $("attach-files").focus({preventScroll:true});
  }
}

async function persistAgent(id, agent, settings) {
  const result = await request(roomPath(id, `/agents/${agent}`), "PUT", settings);
  const room = rooms.get(id);
  if (room) {
    room.agents = { ...room.agents, [agent]: result.agents[agent] };
    room.chat_tools = result.chat_tools;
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
  $("permission-title").textContent = tr`Разрешения · ${names[agent]}`;
  $("permission-project-limit").hidden = !maximum;
  $("permission-project-limit").textContent = maximum ? tr`Предел проекта · ${permissionLabel(agent, maximum)}` : "";
  if (!available.includes("full")) $("permission-confirm").hidden = true;
  const disabled = !settings || !connected || agentWritePending;
  for (const button of $("permission-options").children) {
    const mode = button.dataset.permission;
    const textOnly = mode === "text" && isModelApi(agent) && providerPermissions(agent).includes("edits");
    button.hidden = !textOnly && !providerPermissions(agent).includes(mode);
    if (button.hidden) { button.disabled = true; continue; }
    button.querySelector("strong").textContent = permissionLabel(agent, mode);
    button.setAttribute("aria-pressed", String(effective === mode));
    button.querySelector(".permission-description").textContent = isModelApi(agent)
      ? ({
          text:tr("Только переписка. Файлы проекта и команды недоступны."),
          read:providerPermissions(agent).includes("edits") ? tr("Модель может просматривать папки и читать текстовые файлы проекта. Без записи.") : tr("Только переписка."),
          edits:tr("Чтение и запись текстовых файлов внутри проекта. Без команд и MCP."),
          auto:tr("Правки и проверенные команды просмотра: pwd, ls, cat, wc -l. Остальные команды отклоняются."),
          full:tr("FreeHand запускает команды и MCP с вашими правами, без песочницы.")
        })[mode]
      : providerInfo.get(agent)?.freehand
      ? (mode === "read" ? tr("FreeHand не поддерживает режим только для чтения.") : permissions[mode][1])
      : external
      ? (mode === "read" ? tr("Отклоняет запросы разрешения от агента.") : tr("Принимает запросы разрешения от агента."))
      : permissions[mode][1];
    button.disabled = disabled || (!textOnly && !available.includes(mode));
  }
  $("confirm-full-permission").disabled = disabled;
  $("cancel-full-permission").disabled = agentWritePending;
}

function cancelFullPermission() {
  $("permission-confirm").hidden = true;
  $("permission-options").querySelector('[data-permission="full"]').focus();
}

async function persistPermission(id, agent, current, mode, isCurrent) {
  if (mode === "full" && providerInfo.get(agent)?.chat_api && window.__TAURI__) {
    await settingInvoke("freehand_setup", {login:false});
    if (!isCurrent()) return;
  }
  const next = { ...current, permission: mode === "text" ? "read" : mode };
  if (isModelApi(agent) && providerPermissions(agent).includes("edits")) {
    next.enable_files = mode !== "text";
    if (mode !== "full" && !providerInfo.get(agent)?.chat_api) next.effort = "";
  }
  await persistAgent(id, agent, next);
}

async function savePermission(mode) {
  const id = activeId;
  const agent = composerAgent;
  const current = composerAgentSettings(rooms.get(id));
  const apiFiles = isModelApi(agent) && providerPermissions(agent).includes("edits");
  const textOnly = apiFiles && mode === "text";
  if (!current || (!textOnly && !availablePermissions(agent, rooms.get(id)).includes(mode))
      || !connected || agentWritePending || composerPanel !== "permission-toggle" || permissionAgent !== agent) return;
  if ((current.enable_files === false ? "text" : current.permission) === mode) {
    closeComposerPopover(true);
    return;
  }
  const isCurrent = () => activeId === id && composerAgent === agent && composerPanel === "permission-toggle";
  agentWritePending = true;
  renderPermissionPicker(current);
  showError("permission-error", null);
  try {
    await persistPermission(id, agent, current, mode, isCurrent);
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

// Избранное принадлежит профилю агента, а не сеансу или конкретной рабочей папке.
// Недоступные ID из localStorage никогда не дополняют каталог провайдера.
const pinnedModelCache = new Map();
function pinnedModels(agent) {
  if (!pinnedModelCache.has(agent)) {
    let saved;
    try { saved = JSON.parse(localStorage.getItem(`mecode.model-pins.${agent}`) || "[]"); } catch { /* только в памяти */ }
    const valid = Array.isArray(saved) ? saved.filter((id) => typeof id === "string" && id.length > 0) : [];
    pinnedModelCache.set(agent, new Set(valid));
  }
  return pinnedModelCache.get(agent);
}

function toggleModelPin(agent, id) {
  const pins = pinnedModels(agent);
  if (pins.has(id)) pins.delete(id);
  else pins.add(id);
  try { localStorage.setItem(`mecode.model-pins.${agent}`, JSON.stringify([...pins])); } catch { /* только в памяти */ }
}

function matchingModels(entries, query, pins) {
  const terms = query.toLowerCase().trim().split(/\s+/);
  const matches = entries.filter(({ id, name }) => {
    const text = `${name} ${id}`.toLowerCase();
    return terms.every((term) => text.includes(term));
  });
  // Точный ID из поиска всегда выигрывает у похожего избранного при выборе по Enter.
  const rank = ({ id }) => id && id.toLowerCase() === query ? 0 : pins.has(id) ? 1 : 2;
  return matches.sort((a, b) => rank(a) - rank(b));
}

async function refreshChatModels(edit, force = false) {
  if (edit !== modelEdit || edit.fetching) return;
  edit.fetching = true;
  showError("model-error", null);
  renderModelPicker();
  try {
    edit.catalog = await loadFreehandCatalog(edit.id, force);
  } catch (error) {
    if (modelEdit === edit) showError("model-error", error);
  } finally {
    edit.fetching = false;
    if (modelEdit === edit) renderModelPicker();
  }
}

function modelPinButton(edit, entry, pinned) {
  const star = node("button", "model-pin", pinned ? "★" : "☆");
  star.type = "button";
  star.dataset.pin = entry.id;
  star.title = pinned ? tr("Убрать из избранного") : tr("В избранное");
  star.setAttribute("aria-label", `${star.title}: ${entry.name}`);
  star.setAttribute("aria-pressed", String(pinned));
  star.addEventListener("click", () => {
    toggleModelPin(edit.agent, entry.id);
    renderModelPicker();
    const list = $("model-options");
    const next = [...list.querySelectorAll(".model-pin")].find((button) => button.dataset.pin === entry.id);
    if (next) {
      next.focus({ preventScroll: true });
      next.scrollIntoView({ block: "nearest" });
    }
  });
  return star;
}

async function loadModelEditor(agent = composerPlace.agent, handoff = false) {
  const {id} = composerPlace;
  const settings = composerAgentSettings(rooms.get(id), agent);
  if (!settings) return;
  const localCatalog = Boolean(providerInfo.get(agent)?.visible_models);
  const provider = providerInfo.get(agent);
  const freehand = provider?.freehand;
  const edit = { id, agent, ...settings, loading: !localCatalog, handoff };
  modelEdit = edit;
  $("model-options").scrollTop = 0;
  if (freehand) return refreshChatModels(edit);
  showError("model-error", null);
  renderModelPicker();
  if (localCatalog) return;
  try {
    await loadModels();
  } catch {
    if (modelEdit === edit) showError("model-error", tr("Каталог моделей недоступен."));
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
  const activeModel = modelEntry(edit.agent, edit.model, edit.id);
  const custom = Boolean(providerInfo.get(edit.agent)?.visible_models);
  const externalTabs = $("picker-custom-providers");
  externalTabs.replaceChildren();
  for (const profile of acpProfiles.filter((item) => item.visible_models && item.enabled)) {
    const button = node("button", "", profile.name);
    button.type = "button";
    button.dataset.pickerAgent = profile.id;
    externalTabs.append(button);
  }
  const entries = [...modelEntries(edit.agent, edit.id)];
  if (!custom) {
    if (!entries.some((entry) => entry.id === "")) entries.unshift({ id: "", name: tr("По умолчанию") });
    if (edit.model && edit.model !== AUTO_MODEL && !entries.some((entry) => entry.id === edit.model)) entries.push({ id: edit.model, name: edit.model });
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
  const pins = pinnedModels(edit.agent);
  const matches = matchingModels(entries, search, pins);
  const pinnedCount = matches.filter((entry) => pins.has(entry.id)).length;
  $("model-list-title").textContent = edit.fetching || edit.loading ? tr("Загружаем модели…")
    : tr`Модели · ${matches.length}` + (pinnedCount ? `   ★ ${pinnedCount}` : "");
  const provider = providerInfo.get(edit.agent);
  $("model-refresh").hidden = !provider?.freehand;
  $("model-refresh").disabled = Boolean(edit.fetching || busy);
  if (!custom && !search) list.append(autoModelOption(edit, busy));
  if (!matches.length && !edit.fetching && !edit.loading) list.append(node("p", "empty-panel", tr("Модели не найдены")));
  for (const entry of matches) {
    const item = node("button", "model-option");
    item.title = entry.description || entry.name;
    item.type = "button";
    item.disabled = busy;
    item.dataset.model = entry.id;
    item.setAttribute("aria-pressed", String(edit.model === entry.id));
    const dot = node("span", "model-provider-dot");
    const providerColors = { claude: "#cc7833", codex: "#6c8ae8", gemini: "#a8e06c" };
    dot.style.background = providerColors[edit.agent] || "#6688ee";
    const check = node("span", "model-check", "✓");
    check.setAttribute("aria-hidden", "true");
    if (providerInfo.get(edit.agent)?.freehand && entry.name !== entry.id) item.title = entry.id;
    item.append(dot, node("span", "", entry.name));
    if (canUseFast(edit.agent, entry)) {
      const mark = node("span", "model-fast");
      mark.setAttribute("role", "img");
      mark.setAttribute("aria-label", tr("Есть ускорение"));
      mark.title = tr("Есть ускорение");
      mark.append(icon("bolt", 14));
      item.append(mark);
    }
    item.append(check);
    item.addEventListener("click", () => {
      if (edit.model !== entry.id) {
        void changeModelSettings({ model: entry.id, effort: "", fast: Boolean(edit.fast && canUseFast(edit.agent,entry)), ultracode: Boolean(edit.ultracode && canUltracode(edit.agent,entry)) }, item);
      }
    });
    const row = node("div", "model-row");
    row.append(item);
    if (entry.id) row.append(modelPinButton(edit, entry, pins.has(entry.id)));
    list.append(row);
  }
  list.scrollTop = scrollTop;
  const allEfforts = regularEfforts(activeModel);
  const supportsPersistent = edit.agent === "codex" && activeModel?.persistent === true;
  const persistent = supportsPersistent && edit.effort === "persistent";
  const unavailable = !edit.loading && edit.effort === "persistent" && !supportsPersistent;
  $("reset-effort").hidden = !unavailable;
  $("reset-effort").disabled = busy;
  const showFast = canUseFast(edit.agent,activeModel);
  const fast = $("fast-mode");
  $("fast-option").hidden = !showFast;
  fast.disabled = busy || !showFast;
  fast.setAttribute("aria-pressed",String(Boolean(showFast && edit.fast)));
  const [speed, cost] = fastText(edit.agent, activeModel);
  $("fast-hint").firstElementChild.textContent = speed;
  $("fast-hint").lastElementChild.textContent = cost;
  // Новому чату настройки достаются от этого: там кнопка только запутала бы.
  const showUltra = !edit.handoff && canUltracode(edit.agent, activeModel);
  $("ultracode-option").hidden = !showUltra;
  $("ultracode-mode").disabled = busy || !showUltra;
  $("ultracode-mode").setAttribute("aria-pressed", String(Boolean(showUltra && edit.ultracode)));
  $("persistent-option").hidden = !supportsPersistent;
  $("persistent-mode").disabled = busy || !supportsPersistent;
  $("persistent-mode").setAttribute("aria-pressed",String(persistent));
  levels.classList.toggle("is-persistent",persistent);
  const slider = $("reasoning-slider");
  slider.max = allEfforts.length - 1;
  slider.value = persistent ? slider.max : Math.max(0, allEfforts.indexOf(edit.effort));
  const automatic = edit.model === AUTO_MODEL;
  slider.disabled = busy || persistent || automatic || allEfforts.length < 2;
  // Температура, длина ответа и остальное — в карточке подключения, у каждой модели своё.
  $("tune-model").hidden = !provider?.chat_api || !desktopWindow();
  $("tune-model").onclick = () => {
    connectionToTune = {id: edit.agent, model: provider.model_names?.[edit.model] || edit.model || provider.visible_models?.[0]};
    openSettingsPage("connections", tr("Подключения недоступны"));
  };
  const currentLbl = $("reasoning-current");
  // Деления шкалы стоят ровно на уровнях выбранной модели.
  levels.style.setProperty("--effort-steps", String(Math.max(1, allEfforts.length - 1)));
  const updateLevel = () => {
    const index = slider.valueAsNumber;
    const v = persistent ? "persistent" : allEfforts[index];
    currentLbl.textContent = automatic ? tr("Подберётся с моделью") : unavailable && index === 0 ? tr("Persistent недоступен") : v ? (effortLabels[v] || v) : tr("Авто");
    slider.setAttribute("aria-valuetext", currentLbl.textContent);
    levels.style.setProperty("--effort-position", String(index / Math.max(1, allEfforts.length - 1)));
  };
  updateLevel();
  slider.oninput = updateLevel;
  slider.onchange = () => {
    if (slider.disabled) return;
    const v = allEfforts[slider.valueAsNumber];
    if (edit.effort !== v) void changeModelSettings({ effort: v }, slider);
  };
  $("handoff").disabled = busy || !connected;
}

async function changeModelSettings(change, trigger) {
  const edit = modelEdit;
  if (!edit || edit.loading || agentWritePending || handoffPending || !connected) return;
  const { id, agent } = edit;
  const current = composerAgentSettings(rooms.get(id), agent);
  if (!current) return;
  const parent = $("model-options");
  const dataKey = trigger.dataset.model !== undefined ? "model" : "effort";
  const value = trigger.dataset[dataKey];
  const restoreFocus = () => {
    if (trigger.id === "reasoning-slider") $("reasoning-slider")?.focus({ preventScroll: true });
    else if (value === undefined) trigger.focus({ preventScroll: true });
    else [...parent.querySelectorAll(".model-option")].find((button) => button.dataset[dataKey] === value)?.focus({ preventScroll: true });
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
      ...current, model: edit.model, effort: edit.effort, fast: edit.fast, ultracode: Boolean(edit.ultracode)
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

// Кнопки у поля ввода: включают ускорение и ультракод, не открывая список моделей.
async function toggleModelOption(key, can) {
  const id = activeId;
  const agent = composerAgent;
  const settings = composerAgentSettings(rooms.get(id), agent);
  if (!settings || !connected || agentWritePending || !can(agent, modelEntry(agent, settings.model))) return;
  agentWritePending = true;
  try {
    await persistAgent(id, agent, { ...settings, [key]: !settings[key] });
  } catch (error) {
    if (activeId === id) showError("inline-error", error);
  } finally {
    agentWritePending = false;
  }
}

function switchModelEditor(agent, handoff) {
  $("model-search").value = "";
  $("model-options").scrollTop = 0;
  void loadModelEditor(agent, handoff);
}

async function handoffComposer(edit = null, place = edit ? composerPlace : mainPlace) {
  const id = place?.id;
  if (!id || (edit && edit.id !== id) || !connected || handoffPending) return;
  const canvas = window.mecodeCanvas?.paneFor(id) === place ? window.mecodeCanvas : null;
  const sourceOpen = () => place.id === id && (!canvas || canvas.current() === id);
  const body = edit ? { model: { agent: edit.agent, model: edit.model, effort: edit.effort, fast: edit.fast } } : {};
  handoffPending = true;
  renderModelPicker();
  showError("model-error", null);
  try {
    if (edit) {
      const brief = await handoffBrief(id, edit.agent);
      if (brief === false || !sourceOpen()) return;
      if (brief) body.brief = brief;
    }
    const room = await request(roomPath(id, "/handoff"), "POST", body);
    applyEvent({ type: "room_updated", room });
    if (!sourceOpen()) return;
    if (composerPlace === place) closeComposerPopover();
    showChatContinuation(id, room.id, place);
  } catch (error) {
    if (!sourceOpen()) return;
    if (composerPanel === "model-toggle" && composerPlace === place) showError("model-error", error);
    else showChatError(id, error);
  } finally {
    handoffPending = false;
    renderModelPicker();
  }
}

function fileSize(bytes) {
  if (bytes < 1024) return tr`${bytes} Б`;
  const unit = bytes >= 1024 ** 3 ? [1024 ** 3, tr("ГиБ")] : bytes < 1024 ** 2 ? [1024, tr("КиБ")] : [1024 ** 2, tr("МиБ")];
  return `${new Intl.NumberFormat(uiLocale, { maximumFractionDigits: 1 }).format(bytes / unit[0])} ${unit[1]}`;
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

function attachmentChip(file, remove, roomId = activeId) {
  const image = !file.local && isImageAttachment(file);
  const chip = node("span", "attachment-chip");
  const mark = icon(file.local === "folder" ? "folder" : "open", 14);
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
        chip.prepend(mark);
      });
      chip.classList.add("has-image");
      chip.append(thumb);
    }
  }
  if (!thumb) chip.append(mark);
  if (file.local) {
    chip.classList.add("local-reference");
    chip.title = name.title = tr`Оригинал на компьютере, без копирования: ${file.path}`;
  }
  const size = file.local === "folder" ? tr("Папка") : fileSize(file.size);
  chip.append(name, node("span", "file-size", file.local ? tr`${size} · По пути` : size));
  if (file.local) {
    const copy = messageTool("⧉", tr`Копировать путь: ${file.name}`, async (button) => {
      await navigator.clipboard.writeText(file.path);
      setLabel(button, "✓");
      setTimeout(() => setLabel(button, "⧉"), 1400);
    });
    chip.append(copy);
  }
  if (!remove && file.path && !file.local) {
    chip.classList.add("attachment-open");
    chip.tabIndex = 0;
    chip.setAttribute("role", "button");
    chip.title = tr`Открыть ${file.name} в панели`;
    const open = () => openInViewer(file.path, file.name, roomId);
    chip.addEventListener("click", open);
    chip.addEventListener("keydown", (event) => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); open(); } });
  }
  if (remove) {
    const button = node("button", "", "×");
    button.type = "button";
    button.setAttribute("aria-label", tr`Убрать ${file.name}`);
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      remove();
    });
    chip.append(button);
  }
  return chip;
}

function attachmentPreview(file, roomId, remove) {
  if (file.local) return attachmentChip(file, remove, roomId);
  const kind = file.is_image ? "image" : viewerKind(file.name);
  if (!["image", "video", "audio"].includes(kind) || (!remove && (!roomId || !file.path))) {
    return attachmentChip(file, remove, roomId);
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
  media.addEventListener("error", () => card.replaceWith(attachmentChip(file, remove, roomId)), { once: true });
  if (kind === "image") {
    const open = node("button", "attachment-image-button");
    open.type = "button";
    open.setAttribute("aria-label", tr`Открыть крупно: ${file.name}`);
    open.addEventListener("click", () => remove ? previewDraftImage(file, roomId) : openChatPicture(roomId, file.path, file.name));
    open.append(media);
    card.append(open);
  } else {
    card.append(media);
  }
  if (remove) {
    const button = node("button", "attachment-remove", "×");
    button.type = "button";
    button.setAttribute("aria-label", tr`Убрать ${file.name}`);
    button.addEventListener("click", remove);
    card.append(button);
    media.src = draftPreviewUrl(file);
  } else {
    media.src = viewerSource(roomId, file.path, kind);
  }
  return card;
}

function renderDraftFiles(place = mainPlace) {
  const {id, filesList: container} = place;
  const files = pendingFiles.get(id);
  if (container.shownDraft?.id !== id || container.shownDraft?.files !== files) {
    container.shownDraft = {id, files};
    container.hidden = !files?.length;
    drafts.mark(id);
    pruneDraftPreviewUrls();
    container.replaceChildren();
    for (const entry of files || []) {
      container.append(attachmentPreview(entry.file, id, () => {
        if (sending.has(id)) return;
        pendingFiles.set(id, (pendingFiles.get(id) || []).filter(item => item !== entry));
        renderDraftFiles(place);
        renderControls();
      }));
    }
  }
  renderDraftBar(place);
  for (const button of container.querySelectorAll("button")) button.disabled = sending.has(id);
}

// Состояние отправки принадлежит чату: при переключении комнат чужой прогресс не виден.
const draftTransfers = new Map();
function attachmentSummary(files) {
  const links = files.filter(({ file }) => file.local).length;
  const bytes = files.reduce((total, { file }) => total + (file.local ? 0 : file.size), 0);
  return [tr`Вложения: ${files.length}`, bytes && tr`Копии: ${fileSize(bytes)}`, links && tr`По пути: ${links}`]
    .filter(Boolean).join(" · ");
}

function renderDraftBar(place) {
  const id = place.id;
  const transfer = draftTransfers.get(id);
  const files = pendingFiles.get(id) || [];
  const progress = place.part("draft-progress");
  const action = place.part("draft-action");
  const caption = place.part("draft-caption");
  place.part("draft-bar").hidden = !files.length;
  action.hidden = !transfer && (files.length < 2 || sending.has(id));
  action.textContent = transfer ? tr("Отменить") : tr("Убрать все");
  action.disabled = Boolean(transfer?.cancelled);
  action.title = transfer ? tr("Отменить отправку и оставить черновик") : tr("Убрать все вложения из черновика");
  progress.hidden = !transfer;
  if (transfer) {
    const { total, done, loaded, current, index } = transfer;
    const fraction = total ? (done + loaded) / total : index / files.length;
    progress.value = Math.min(1, fraction);
    caption.textContent = transfer.cancelled ? tr("Отменяем отправку…") :
      tr`${index + 1} из ${files.length} · ${Math.floor(progress.value * 100)}% · ${current.name}`;
  } else {
    caption.textContent = attachmentSummary(files);
  }
  caption.title = caption.textContent;
}

function paintDraftTransfer(id) {
  const place = composerForRoom(id);
  if (place) renderDraftBar(place);
}

function draftAttachmentAction(place = mainPlace) {
  const id = place.id;
  const transfer = draftTransfers.get(id);
  if (transfer) {
    transfer.cancelled = true;
    transfer.request?.abort();
    renderDraftBar(place);
  } else if (!sending.has(id)) {
    pendingFiles.delete(id);
    renderDraftFiles(place);
    renderControls();
    place.input.focus();
  }
}

// В отличие от fetch, XMLHttpRequest даёт прогресс передачи тела без чтения File в JS-память.
function uploadCopy(id, file, transfer, key) {
  return new Promise((resolve, reject) => {
    const query = new URLSearchParams({ name: file.name, key });
    const xhr = new XMLHttpRequest();
    transfer.request = xhr;
    xhr.open("POST", apiBase + roomPath(id, `/attachments?${query}`));
    xhr.responseType = "json";
    xhr.setRequestHeader("Content-Type", "application/octet-stream");
    xhr.setRequestHeader("X-Mecode-Token", apiKeys.api);
    xhr.upload.onprogress = (event) => {
      if (transfer.request !== xhr) return;
      transfer.loaded = Math.min(file.size, event.loaded);
      paintDraftTransfer(id);
    };
    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300 && xhr.response?.id) resolve(xhr.response);
      else reject(new Error(xhr.response?.error || tr`Ошибка сервера (${xhr.status})`));
    };
    xhr.onerror = () => reject(new Error(tr("Не удалось загрузить файл. Проверьте подключение.")));
    xhr.onabort = () => reject(new DOMException(tr("Отправка отменена"), "AbortError"));
    xhr.send(file);
  });
}

async function uploadFiles(id, files) {
  const total = files.reduce((size, { file, id: sent }) => size + (sent || file.local ? 0 : file.size), 0);
  const transfer = { total, done: 0, loaded: 0, cancelled: false };
  draftTransfers.set(id, transfer);
  try {
    for (const [index, entry] of files.entries()) {
      if (entry.id) continue;
      const file = entry.file;
      Object.assign(transfer, { current: file, index, loaded: 0, request: null });
      paintDraftTransfer(id);
      if (file.local) {
        const response = await settingInvoke("attach_local_reference", { roomId: id, path: file.path });
        entry.id = response.id;
      } else {
        // Отмена могла прийти между записью файла на диск и получением ответа.
        if (entry.uploadKey) {
          const query = new URLSearchParams({ key: entry.uploadKey });
          entry.id = await request(roomPath(id, `/attachments?${query}`));
          if (transfer.cancelled) return null;
        } else entry.uploadKey = crypto.randomUUID();
        if (!entry.id) entry.id = (await uploadCopy(id, file, transfer, entry.uploadKey)).id;
      }
      if (transfer.cancelled) return null;
      if (!file.local) transfer.done += file.size;
    }
    return files.map((entry) => entry.id);
  } catch (error) {
    if (transfer.cancelled) return null;
    throw new Error(`${transfer.current.name}: ${errorText(error)}`);
  } finally {
    draftTransfers.delete(id);
    paintDraftTransfer(id);
  }
}

function addPickedFiles(event) {
  const files = [...event.target.files];
  event.target.value = "";
  const id = pickedForRoom;
  pickedForRoom = null;
  addDraftFiles(id, files);
}

function canAttachFiles(id) {
  return !sending.has(id) && (id === null || (rooms.has(id) && !rooms.get(id).workflow));
}

// HTML5 отдаёт File без абсолютного пути. WebView2 возвращает путь только для
// объектов, переданных пользователем через Проводник или диалог выбора файлов.
function selectedFilePaths(files, paste = false) {
  if (globalThis.MECODE_OS === "linux") {
    return settingInvoke("linux_file_paths", { names: files.map(file => file.name), paste });
  }
  const bridge = window.chrome?.webview;
  if (!bridge?.postMessageWithAdditionalObjects) {
    return Promise.reject(new Error(tr("Для локальных ссылок нужен актуальный WebView2 в Mecode для Windows.")));
  }
  return new Promise((resolve, reject) => {
    const id = crypto.randomUUID();
    const fail = () => {
      finish();
      reject(new Error(tr("Не удалось получить путь. Выберите локальный файл или папку через «+».")));
    };
    function receive({ data }) {
      if (data?.mecodePaths !== id) return;
      if (data.paths?.length !== files.length || !data.paths.every(Boolean)) return fail();
      finish();
      resolve(data.paths);
    }
    function finish() {
      clearTimeout(timer);
      bridge.removeEventListener("message", receive);
    }
    const timer = setTimeout(fail, 5000);
    bridge.addEventListener("message", receive);
    try { bridge.postMessageWithAdditionalObjects(`mecode:paths:${id}`, files); }
    catch { fail(); }
  });
}

function localDraftItem(path, local, size = 0) {
  const name = path.split(/[\\/]/).filter(Boolean).at(-1) || path;
  return { name, path, local, size };
}

function appendDraftItems(id, files) {
  if (!canAttachFiles(id)) return;
  const entries = [...(pendingFiles.get(id) || [])];
  for (const file of files) {
    if (file.local) {
      if (!entries.some((entry) => entry.file.local && entry.file.path === file.path)) entries.push({ file });
      continue;
    }
    const name = uniqueAttachmentName(entries, file.name);
    entries.push({ file: name === file.name ? file : new File([file], name, { type: file.type, lastModified: file.lastModified }) });
  }
  if (entries.length) pendingFiles.set(id, entries);
  if (activeId === id) renderDraftFiles();
  renderControls();
}

async function addDraftFiles(id, files, folders = new Set(), paste = false) {
  if (!canAttachFiles(id)) return;
  if (activeId === id) showError("inline-error", null);
  const links = files.filter((file) => file.size > fileLimit || folders.has(file));
  if (!links.length) return appendDraftItems(id, files);
  resolvingFiles.set(id, (resolvingFiles.get(id) || 0) + 1);
  renderControls();
  try {
    const paths = await selectedFilePaths(links, paste);
    const items = new Map(links.map((file, i) => [file,
      localDraftItem(paths[i], folders.has(file) ? "folder" : "file", file.size)]));
    appendDraftItems(id, files.map((file) => items.get(file) || file));
  } catch (error) {
    appendDraftItems(id, files.filter((file) => !links.includes(file)));
    showChatError(id, error);
  } finally {
    const remaining = resolvingFiles.get(id) - 1;
    if (remaining) resolvingFiles.set(id, remaining);
    else resolvingFiles.delete(id);
    renderControls();
  }
}

async function pickDraftFolder(id) {
  if (!canAttachFiles(id)) return;
  closeComposerPopover(true);
  try {
    const paths = await window.__TAURI__.dialog.open({ directory: true, multiple: true, title: tr("Прикрепить папки по пути") });
    if (paths) appendDraftItems(id, [paths].flat().map((path) => localDraftItem(path, "folder")));
  } catch (error) { showChatError(id, error); }
}

function initializeFileDrop() {
  const chat = document.querySelector("main.conversation");
  const clear = () => chat.classList.remove("file-drop-active");
  const dropRoom = event => {
    if (!$("projects-view").hidden || document.querySelector("dialog[open]")) return undefined;
    if (chat.contains(event.target) && !draft.disabled && canAttachFiles(activeId)) return activeId;
    const pane = event.target.closest?.('[data-part="split-chat"]') && paneAt(event.target);
    if (pane?.id && canAttachFiles(pane.id)) return pane.id;
    return undefined;
  };
  const hasFiles = (event) => event.dataTransfer?.types.includes("Files");
  // Не открываем файл вместо приложения, даже если его бросили за пределами чата.
  const hover = (event) => {
    if (!hasFiles(event)) return;
    event.preventDefault();
    const allowed = dropRoom(event) !== undefined;
    event.dataTransfer.dropEffect = allowed ? "copy" : "none";
    chat.classList.toggle("file-drop-active", allowed && chat.contains(event.target));
  };
  document.addEventListener("dragenter", hover);
  document.addEventListener("dragover", hover);
  document.addEventListener("dragleave", (event) => {
    if (!chat.contains(event.relatedTarget)) clear();
  });
  document.addEventListener("dragend", clear);
  window.addEventListener("blur", clear);
  document.addEventListener("drop", (event) => {
    clear();
    if (!hasFiles(event)) return;
    event.preventDefault();
    const roomId = dropRoom(event);
    if (roomId === undefined) return;
    const data = event.dataTransfer;
    const items = [...data.items].filter((item) => item.kind === "file");
    const folders = new Set();
    const files = items.map((item, index) => {
      const file = item.getAsFile() || data.files[index];
      if (file && item.webkitGetAsEntry?.()?.isDirectory) folders.add(file);
      return file;
    }).filter(Boolean);
    void addDraftFiles(roomId, items.length ? files : [...data.files], folders);
    (roomId === activeId ? draft : paneFor(roomId)?.input || draft).focus();
  });
}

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

function handleDraftPaste(event, id = activeId) {
  if (!canAttachFiles(id)) return;
  const data = event.clipboardData;
  if (!data) return;
  const pastedFiles = [...(data.files || [])];
  const text = data.getData("text/plain") || "";
  // Текст любой длины остаётся в поле: его видно и можно поправить. Прикрепляются только файлы.
  if (!pastedFiles.length) return;
  event.preventDefault();
  if (text) document.execCommand("insertText", false, text);
  const added = [];
  for (const file of pastedFiles) {
    if (file.size > fileLimit) { added.push(file); continue; }
    const wanted = file.name && file.name !== "image.png" ? file.name : file.type.startsWith("image/") ? `image.${file.type.slice(6) || "png"}` : "file";
    added.push(file.name === wanted ? file : new File([file], wanted, { type: file.type }));
  }
  void addDraftFiles(id, added, new Set(), true);
}


// ---- Навыки, автоматизации и плагины из меню «＋» ----
let skillsCache = null;
let skillRoom = null;

function drawSkills() {
  const list = $("skills-list");
  const query = $("skills-search").value.trim().toLocaleLowerCase();
  list.replaceChildren();
  const labels = { claude: "Claude", codex: "Codex", project: tr("Проект"), mecode:"Mecode" };
  const matches = (skillsCache || []).filter((skill) => !query || `${skill.name} ${skill.description}`.toLocaleLowerCase().includes(query));
  for (const skill of matches) {
    const button = node("button", "skill-item");
    button.type = "button";
    button.append(node("strong", "", skill.name), node("small", "", labels[skill.source] || skill.source));
    if (skill.description) button.append(node("span", "skill-description", skill.description));
    button.addEventListener("click", () => {
      const input = composerForRoom(skillRoom)?.input;
      if (!input) return;
      const text = skill.source==="mecode" ? skill.text+"\n" : tr`Используй навык «${skill.name}»: `;
      input.value = input.value ? `${input.value.trimEnd()}\n${text}` : text;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      $("skills-dialog").close();
      input.focus();
    });
    list.append(button);
  }
  if (!matches.length) list.append(node("p", "settings-empty", skillsCache?.length ? tr("Ничего не найдено.") : tr("Навыков не найдено. Они ищутся в ~/.claude/skills, ~/.codex/skills и .claude/skills проекта.")));
}

async function openSkills(id) {
  skillRoom = id;
  skillsCache = null;
  closeComposerPopover();
  showError("skills-error", null);
  $("skills-search").value = "";
  $("skills-dialog").showModal();
  $("skills-list").replaceChildren(node("p", "settings-empty", tr("Загружаем…")));
  try {
    const skills = await request(`/api/skills${id ? `?room=${encodeURIComponent(id)}` : ""}`);
    const own=await settingInvoke("list_library",{kind:"skill"});
    if (skillRoom !== id || !$("skills-dialog").open) return;
    skillsCache = [...own.map(entry=>({name:entry.title,description:entry.text.slice(0,120),text:entry.text,source:"mecode"})), ...skills];
    drawSkills();
  } catch (error) {
    if (skillRoom !== id || !$("skills-dialog").open) return;
    $("skills-list").replaceChildren();
    showError("skills-error", error);
  }
}

function openSettingsPage(id, missing) {
  const roomId = (toolsPlace() || mainPlace).id;
  closeComposerPopover();
  if (typeof settingsSections === "undefined" || !settingsSections.some(([key]) => key === id)) {
    showChatError(roomId, missing);
    return;
  }
  openSettings(id);
}

function toolsPlace() {
  return composerPanel === "tools-toggle" ? composerPlace : null;
}

function renderComposerTools(place, disabled) {
  const {id, planChip, toolsButton} = place;
  toolsButton.disabled = disabled;
  const planned = plannedRooms.has(id), sendingDraft = sending.has(id);
  planChip.hidden = !planned;
  planChip.disabled = sendingDraft;
  if (place === (toolsPlace() || mainPlace)) {
    $("attach-files").disabled = $("attach-folder").disabled = !canAttachFiles(id);
    $("toggle-plan").disabled = sendingDraft;
    $("toggle-plan").setAttribute("aria-pressed", String(planned));
  }
  paintComputerToggle(place);
}

function togglePlan(place = mainPlace) {
  const {id, input} = place;
  if (sending.has(id)) return;
  if (plannedRooms.has(id)) plannedRooms.delete(id);
  else plannedRooms.add(id);
  closeComposerPopover();
  renderControls();
  input.focus();
}

function insertPromptText(text, dialog) {
  const input = composerForRoom(promptRoom)?.input;
  if (!input) return;
  input.setRangeText(text, input.selectionStart, input.selectionEnd, "end");
  input.dispatchEvent(new Event("input", { bubbles: true }));
  dialog.close();
  input.focus();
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
  list.replaceChildren(node("p", "empty-panel", tr("Загружаем…")));
  try {
    const [entries, history, plugins] = await Promise.all([
      request("/api/prompts"),
      request("/api/prompts/history").catch(() => []),
      installedPluginPrompts()
    ]);
    if (!dialog.open) return;
    list.replaceChildren();

    const saved = promptSection(tr("Сохранённые"));
    if (!entries.length) saved.append(node("p", "empty-panel", tr("Пока нет. Напишите текст в поле чата и нажмите «Сохранить текущий текст» ниже.")));
    for (const entry of entries) {
      const row = node("div", "prompt-row");
      const insert = node("button", "prompt-insert", entry.title);
      const remove = node("button", "icon-button prompt-remove", "×");
      insert.title = entry.text;
      remove.setAttribute("aria-label", tr`Удалить промпт ${entry.title}`);
      insert.type = remove.type = "button";
      insert.addEventListener("click", () => insertPromptText(entry.text, dialog));
      remove.addEventListener("click", () => confirmPromptRemoval(row, entry, remove));
      row.append(insert, remove);
      saved.append(row);
    }
    list.append(saved);

    if (plugins.length) {
      const fromPlugins = promptSection(tr("Из плагинов"));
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
      const hint = promptSection(tr("Из плагинов"));
      hint.append(node("p", "empty-panel", tr("Установите плагины в меню «＋» → Плагины, и их шаблоны появятся здесь.")));
      list.append(hint);
    }

    if (history.length) {
      const recent = promptSection(tr("Недавние"));
      for (const item of history.slice(0, 15)) {
        const row = node("div", "prompt-row");
        const insert = node("button", "prompt-insert", item.text.replace(/\s+/g, " ").slice(0, 90));
        insert.type = "button";
        insert.title = `${item.room_title}\n\n${item.text}`;
        insert.addEventListener("click", () => insertPromptText(item.text, dialog));
        const star = node("button", "icon-button prompt-remove", "☆");
        star.type = "button";
        star.title = tr("Сохранить в список");
        star.setAttribute("aria-label", tr("Сохранить в список"));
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
  const confirm = node("button", "icon-button prompt-confirm", tr("Удалить"));
  const cancel = node("button", "icon-button", tr("Отмена"));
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
  initializeChatMode();
  for (const key of Object.keys(composerPanels).filter(key => key !== "mode-role" && key !== "chat-mode")) {
    $(key).addEventListener("click", async () => {
      const id = activeId || await createQuickChat(newChatWorkspace || defaultWorkspace, null, { fromComposer: true });
      if (id && activeId === id) showComposerPopover(key);
    });
  }
  for (const [mode, [label]] of Object.entries({text:[tr("Только текст")], ...permissions})) {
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
  $("model-refresh").addEventListener("click", () => {
    if (modelEdit) void refreshChatModels(modelEdit, true);
  });
  $("model-search").addEventListener("keydown", (event) => {
    if (event.isComposing || !["Enter", "ArrowDown", "ArrowUp"].includes(event.key)) return;
    event.preventDefault();
    const options = $("model-options").querySelectorAll(".model-option:enabled");
    if (event.key === "Enter") options[0]?.click();
    else options[event.key === "ArrowUp" ? options.length - 1 : 0]?.focus();
  });
  $("model-options").addEventListener("keydown", (event) => {
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    const options = [...$("model-options").querySelectorAll(".model-option:enabled")];
    const index = options.indexOf(event.target);
    if (index < 0) return;
    event.preventDefault();
    const next = { ArrowDown: index + 1, ArrowUp: index - 1, Home: 0, End: options.length - 1 }[event.key];
    (options[next] || $("model-search")).focus();
  });
  $("fast-toggle").append(icon("bolt"));
  $("fast-toggle").addEventListener("click", () => { void toggleModelOption("fast", canUseFast); });
  $("ultracode-toggle").addEventListener("click", () => { void toggleModelOption("ultracode", canUltracode); });
  // Claude и Codex сжимают свою сессию сами. Панель остаётся открытой: видно, сколько места освободилось.
  $("context-compact").addEventListener("click", () => {
    const id = contextPlace()?.id;
    if (!id) return;
    const sessions = Object.keys(rooms.get(id)?.sessions || {});
    if (!sessions.length || sessions.some((agent) => !compactingAgents.includes(agent))) closeComposerPopover();
    compactCommand({ id, rest: "" }).catch((error) => {
      if (contextPlace()?.id === id) closeComposerPopover();
      showChatError(id, error);
    });
  });
  $("fast-mode").append(icon("bolt", 17));
  $("fast-mode").addEventListener("click", (event) => {
    if (!modelEdit || !canUseFast(modelEdit.agent,modelEntry(modelEdit.agent,modelEdit.model,modelEdit.id))) return;
    void changeModelSettings({fast: !modelEdit.fast},event.currentTarget);
  });
  $("ultracode-mode").addEventListener("click", (event) => {
    if (!modelEdit || !canUltracode(modelEdit.agent,modelEntry(modelEdit.agent,modelEdit.model,modelEdit.id))) return;
    void changeModelSettings({ultracode: !modelEdit.ultracode},event.currentTarget);
  });
  $("persistent-mode").addEventListener("click", (event) => {
    const edit = modelEdit;
    if (edit?.agent !== "codex" || !modelEntry(edit.agent,edit.model,edit.id)?.persistent) return;
    const enabled = edit.effort === "persistent";
    const previous = rememberedEffort(edit,!enabled);
    void changeModelSettings({effort:enabled ? previous : "persistent"},event.currentTarget);
  });
  $("reset-effort").addEventListener("click", () => {
    void changeModelSettings({effort:"",fast:false},$("reasoning-slider"));
  });
  $("handoff").addEventListener("click", () => {
    if (!modelEdit) return;
    switchModelEditor(modelEdit.agent, true);
    $("model-search").focus({preventScroll:true});
  });
  $("cancel-handoff").addEventListener("click", () => {
    if (!composerPlace) return;
    switchModelEditor(composerPlace.agent, false);
    $("model-search").focus({preventScroll:true});
  });
  $("confirm-handoff").addEventListener("click", () => {
    if (modelEdit?.handoff) void handoffComposer(modelEdit);
  });
  $("composer-model-panel").addEventListener("click", async (event) => {
    const tab = event.target.closest("[data-picker-agent]");
    const agent = tab?.dataset.pickerAgent;
    const edit = modelEdit;
    if (!agent || !edit || tab.disabled || edit.agent === agent || savingTarget.has(edit.id)) return;
    if (!edit.handoff) {
      // Один получатель меняется вместе с моделью: иначе сверху был бы один агент, а внизу модель другого.
      const target = edit.id ? rooms.get(edit.id)?.default_target : homeTarget;
      const external = providerInfo.get(agent)?.visible_models || providerInfo.get(edit.agent)?.visible_models;
      if ((external || messageAgents.includes(target)) && !await changeComposerTarget(agent, edit.id)) return;
      if (modelEdit !== edit) return;
      if (composerPlace === mainPlace) {
        composerAgent = agent;
        renderControls();
      }
    }
    switchModelEditor(agent, edit.handoff);
    $("model-search").focus({preventScroll:true});
  });
  $("toggle-plan").addEventListener("click", () => togglePlan(toolsPlace() || mainPlace));
  $("plan-chip").addEventListener("click", () => togglePlan());
  $("toggle-computer").addEventListener("click", () => void toggleComputer(toolsPlace() || mainPlace));
  $("computer-chip").addEventListener("click", () => void toggleComputer());
  $("draft-action").addEventListener("click", () => draftAttachmentAction());
  $("open-brain").hidden = !window.__TAURI__?.core?.invoke;
  $("open-brain").addEventListener("click", () => openProjectMemory((toolsPlace() || mainPlace).id));
  $("attach-files").addEventListener("click", () => {
    pickedForRoom = (toolsPlace() || mainPlace).id;
    if (!canAttachFiles(pickedForRoom)) return;
    closeComposerPopover(true);
    $("attachments-picker").click();
  });
  $("attach-folder").hidden = !window.__TAURI__?.dialog?.open;
  $("attach-folder").addEventListener("click", () => void pickDraftFolder((toolsPlace() || mainPlace).id));
  initializeFileDrop();
  $("attachments-picker").addEventListener("change", addPickedFiles);
  $("open-skills").addEventListener("click", () => void openSkills((toolsPlace() || mainPlace).id));
  $("close-skills").addEventListener("click", () => $("skills-dialog").close());
  $("skills-search").addEventListener("input", drawSkills);
  $("open-automations").addEventListener("click", () => openSettingsPage("automations", tr("Автоматизации пока недоступны")));
  $("open-plugins").addEventListener("click", () => openSettingsPage("ai-plugins", tr("Плагины для ИИ недоступны")));
  $("open-speech").addEventListener("click", () => window.openSpeechSettings?.(toolsPlace() || mainPlace));
  $("open-prompts").addEventListener("click", () => {
    const place = toolsPlace() || mainPlace;
    closeComposerPopover();
    promptRoom = place.id;
    const form = $("prompt-form");
    form.reset();
    $("save-prompt").disabled = !place.input.value.trim();
    $("prompts-dialog").showModal();
    void renderPrompts();
  });
  $("close-prompts").addEventListener("click", () => $("prompts-dialog").close());
  $("prompt-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const text = composerForRoom(promptRoom)?.input.value.trim();
    if (promptsBusy || !text) return;
    const submit = $("save-prompt");
    promptsBusy = submit.disabled = true;
    showError("prompt-error", null);
    try {
      await request("/api/prompts", "POST", { title: event.target.elements.title.value.trim(), text });
      event.target.reset();
      await renderPrompts();
    } catch (error) {
      showError("prompt-error", error);
    } finally {
      promptsBusy = submit.disabled = false;
    }
  });
  document.addEventListener("pointerdown", (event) => {
    if (composerPanel && !(composerOpener(composerPanel)?.contains(event.target) || $(composerPanels[composerPanel]).contains(event.target))) {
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
