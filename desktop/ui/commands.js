"use strict";
// Команды чата: «/имя» и необязательный текст после него. Список открывается по «/» над полем ввода.
// Незнакомые команды уходят агенту как есть: у Claude Code и Codex есть свои навыки с такими именами.

const chatCommands = [
  { name: "clear", alias: "очистить", about: tr("Очистить контекст всех агентов"), run: ({ id }) => clearRoomContext(id) },
  { name: "compact", alias: "сжать", hint: tr("что сохранить"), about: tr("Сжать контекст"), run: compactCommand },
  { name: "reset", alias: "забыть", hint: tr("агент"), about: tr("Очистить контекст одного агента"), run: resetCommand },
  { name: "btw", alias: "кстати", hint: tr("вопрос"), needs: tr("Допишите вопрос: /btw какой порт у сервера?"), about: tr("Спросить, не занимая контекст"), run: asideCommand },
  { name: "review", alias: "ревью", hint: tr("что проверить"), about: tr("Найти ошибки в последних изменениях"),
    prompt: tr("Проверь последние изменения в проекте: незакоммиченные правки, а если их нет, последний коммит. Ищи ошибки, которые сломают работу: неверную логику, потерю данных, уязвимости, забытые случаи. Для каждой назови файл, строку и пример, когда она проявится. Начни с самых серьёзных. Файлы не меняй. Если ошибок нет, так и напиши.") },
  { name: "second", alias: "мнение", hint: tr("на что смотреть"), about: tr("Дать последний ответ на проверку другому агенту"), text: secondOpinion },
  { name: "test", alias: "тест", hint: tr("что запустить"), about: tr("Запустить тесты и исправить упавшее"),
    prompt: tr("Запусти тесты проекта. Если какие-то падают, найди причину и исправь код. Тест меняй, только если он проверяет неверное поведение, и объясни почему. Потом запусти тесты снова и покажи итог.") },
  { name: "simplify", alias: "упростить", hint: tr("что упростить"), about: tr("Упростить код, не меняя поведения"),
    prompt: tr("Упрости код, который менялся последним: убери повторы, лишние слои и мёртвый код. Поведение не меняй. После правок запусти тесты и коротко перечисли, что стало проще.") },
  { name: "commit", alias: "коммит", hint: tr("уточнение"), about: tr("Описать правки и сделать коммит"),
    prompt: tr("Сделай коммит текущих изменений. Сначала посмотри, что изменилось, и убедись, что в коммит не попадут секреты, временные и чужие файлы. Сообщение напиши в стиле прошлых коммитов этого проекта. На сервер не отправляй.") },
  { name: "continue", alias: "продолжить", hint: tr("уточнение"), about: tr("Продолжить с места остановки"),
    prompt: tr("Продолжай с того места, на котором остановился.") },
  { name: "status", alias: "статус", about: tr("Что сделано, что осталось, что мешает"),
    prompt: tr("Коротко напиши, где мы сейчас: что сделано, что осталось и что мешает. Ничего не меняй и новую работу не начинай.") },
  { name: "init", alias: "правила", hint: tr("уточнение"), about: tr("Записать правила проекта в CLAUDE.md и AGENTS.md"),
    prompt: tr("Изучи проект и запиши правила для агентов в файлы CLAUDE.md и AGENTS.md в корне: что это за проект, как его собрать, запустить и проверить, как устроены папки, какие есть соглашения и подводные камни. Если файлы уже есть, дополни их и сохрани всё, что написал пользователь. Пиши только то, что проверил в проекте.") },
  { name: "copy", alias: "копировать", about: tr("Скопировать всю переписку"), run: copyCommand },
  { name: "help", alias: "команды", about: tr("Показать все команды"), home: true, run: openCommandMenu }
];
const compactingAgents = ["claude", "codex"]; // сжимают свою сессию сами и отвечают на /btw

function parseCommand(text) {
  const match = /^\/([a-zа-яё]+)(?:\s+([\s\S]*))?$/i.exec(text);
  if (!match) return null;
  const word = match[1].toLowerCase();
  return { word, command: chatCommands.find(({ name, alias }) => name === word || alias === word), rest: (match[2] || "").trim() };
}

// Лишняя, пропущенная, неверная буква и перестановка соседних считаются одной ошибкой.
function editDistance(a, b) {
  const rows = [Array.from({ length: b.length + 1 }, (_, i) => i)];
  for (let i = 1; i <= a.length; i++) {
    rows[i] = [i];
    for (let j = 1; j <= b.length; j++) {
      rows[i][j] = Math.min(rows[i - 1][j] + 1, rows[i][j - 1] + 1, rows[i - 1][j - 1] + (a[i - 1] !== b[j - 1]));
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) rows[i][j] = Math.min(rows[i][j], rows[i - 2][j - 2] + 1);
    }
  }
  return rows[a.length][b.length];
}

// Опечатка, а не чужая команда: одна ошибка в коротком слове, две в длинном.
function similarCommand(word) {
  const near = chatCommands.flatMap(({ name, alias }) => [name, alias]).map((name) => [editDistance(word, name), name])
    .filter(([distance, name]) => distance <= (name.length > 5 ? 2 : 1)).sort((a, b) => a[0] - b[0]);
  return near[0]?.[1] || null;
}

// Подходящие команды, пока в поле набрано только начало имени.
function commandOptions(text, caret) {
  const typed = /^\/([a-zа-яё]*)$/i.exec(text)?.[1].toLowerCase();
  if (typed === undefined || caret !== text.length) return null;
  const russian = /^[а-яё]/.test(typed);
  return chatCommands.filter(({ name, alias }) => name.startsWith(typed) || alias.startsWith(typed))
    .map((command) => ({ command, token: "/" + (russian ? command.alias : command.name), label: command.about, hint: command.hint }));
}

function enabledAgents() {
  return messageAgents.filter((agent) => !disabledAgentMap[agent] && (agent !== "acp" || providerInfo.get("acp")?.enabled));
}

function agentToken(agent) {
  return "@" + (acpProfiles.find((profile) => profile.id === agent)?.alias || agent);
}

function agentByName(name) {
  const typed = name.replace(/^@/, "").replace(/[.,:;!?]+$/, "").toLowerCase();
  const wanted = { "клод": "claude", "кодекс": "codex" }[typed] || typed; // i18n: имена, которые набирает человек
  return enabledAgents().find((agent) => [agent, names[agent], agentToken(agent).slice(1)].some((value) => value?.toLowerCase() === wanted));
}

// «@codex остальное» → агент и остальной текст.
function leadingAgent(rest) {
  const word = /^@\S+/.exec(rest)?.[0];
  const agent = word && agentByName(word);
  return agent ? { agent, rest: rest.slice(word.length).trim() } : { agent: null, rest };
}

function lastAnswerAuthor(id) {
  return [...messagesFor(id).values()].reverse().find((message) => message.kind === "chat" && messageAgents.includes(message.author))?.author || null;
}

// Кому адресован чат, если выбран один агент.
function chosenAgent(id) {
  const target = id ? rooms.get(id)?.default_target : homeTarget;
  return target && target !== "all" ? target : null;
}

// Задание достаётся одному агенту: двое одновременно правили бы одни и те же файлы.
function addressed(id, prompt, raw) {
  const { agent: named, rest } = leadingAgent(raw);
  const text = rest ? tr`${prompt}\n\nУточнение: ${rest}` : prompt;
  if (named) return `${agentToken(named)} ${text}`;
  const mentioned = (rest.match(/@[\p{L}\p{N}_-]+/gu) || []).some((word) => /^@(all|both|все|оба)$/i.test(word) || agentByName(word));
  if (chosenAgent(id) || mentioned) return text;
  const last = id && lastAnswerAuthor(id);
  const agent = enabledAgents().includes(last) ? last : enabledAgents()[0];
  return agent ? `${agentToken(agent)} ${text}` : text;
}

function secondOpinion(id, raw) {
  const author = id && lastAnswerAuthor(id);
  if (!author) throw new Error(tr("В этом чате ещё нет ответа, который можно проверить."));
  const { agent: named, rest } = leadingAgent(raw);
  const others = enabledAgents().filter((agent) => agent !== author);
  const reviewer = named || compactingAgents.find((agent) => others.includes(agent)) || others[0];
  if (!reviewer) throw new Error(tr("Включите второго агента в настройках: проверять ответ некому."));
  if (reviewer === author) throw new Error(tr("Выберите другого агента: ") + names[author] + tr(" проверил бы сам себя."));
  return tr`${agentToken(reviewer)} Проверь последний ответ ${names[author]} в этом чате. Сверь его с кодом и фактами, назови ошибки и пропущенное, предложи, что сделать иначе. Если всё верно, так и напиши. Файлы не меняй.`
    + (rest ? tr`\n\nОбрати внимание: ${rest}` : "");
}

async function compactCommand({ id, rest: raw }) {
  const { agent: named, rest: wish } = leadingAgent(raw);
  const agent = named || chosenAgent(id);
  const sessions = Object.keys(rooms.get(id)?.sessions || {});
  const own = agent ? compactingAgents.includes(agent) : !sessions.length || sessions.some((key) => compactingAgents.includes(key));
  // Остальные агенты сами не сжимают: для них Mecode готовит сводку, её можно поправить.
  if (!own) return compactRoomContext(id, wish);
  applyEvent({ type: "room_updated", room: await request(roomPath(id, "/compact-sessions"), "POST", { agent, wish }) });
}

async function resetCommand({ id, rest }) {
  const agent = rest ? agentByName(rest) : chosenAgent(id);
  if (!agent) {
    throw new Error(tr("Укажите агента: ") + enabledAgents().map((item) => "/reset " + agentToken(item).slice(1)).join(", ") + ".");
  }
  if (!await confirmChatAction(tr`${names[agent]} забудет этот разговор?`, tr("История останется в чате, остальные агенты продолжат как были."), tr("Забыть"))) return;
  applyEvent({ type: "room_updated", room: await request(roomPath(id, `/agents/${encodeURIComponent(agent)}/reset`), "POST") });
}

async function copyCommand({ id, note }) {
  const messages = (await request(roomPath(id, "/messages"))).filter((message) => message.kind === "chat" && message.text.trim());
  if (!messages.length) throw new Error(tr("В чате пока нет сообщений."));
  const when = new Intl.DateTimeFormat(uiLocale, { dateStyle: "medium", timeStyle: "short" });
  await navigator.clipboard.writeText([`# ${rooms.get(id)?.title || tr("Чат")}`,
    ...messages.map((message) => `**${names[message.author] || message.author}** · ${when.format(new Date(message.ts))}\n\n${message.text.trim()}`)].join("\n\n---\n\n") + "\n");
  note(tr`Переписка скопирована: ${messages.length} ${tr.count(messages.length, "сообщение|сообщения|сообщений")}.`);
}

function openCommandMenu({ id }) {
  const { input, suggestions: list } = paneFor(id) || { input: draft, suggestions };
  input.value = "/";
  input.focus();
  input.setSelectionRange(1, 1);
  list.changed();
  list.render(true);
}

// ---- Вопрос в сторону: карточка над полем ввода, в историю чата не попадает ----
const asideCards = new Map(); // id чата -> карточка

// Карточка отнимает место у ленты: если был виден конец переписки, он и остаётся на виду.
function keepBottom(id, change) {
  const scroll = id === activeId ? feedScroll : paneFor(id)?.scroll;
  const follow = scroll && scroll.scrollHeight - scroll.clientHeight - scroll.scrollTop < 80;
  change();
  if (follow) scroll.scrollTop = scroll.scrollHeight;
}

function placeAsideCards() {
  for (const [id, { card }] of asideCards) {
    const form = id === activeId ? composer : paneFor(id)?.el("split-form");
    if (!form) card.remove();
    else if (card.nextElementSibling !== form) keepBottom(id, () => form.before(card));
  }
}

function closeAside(id) {
  const open = asideCards.get(id);
  if (!open) return;
  open.stop.abort();
  open.card.remove();
  asideCards.delete(id);
}

function asideCard(id, title, body, stop) {
  closeAside(id);
  const card = node("section", "aside-card");
  card.setAttribute("aria-label", title);
  const heading = node("header");
  const tools = node("div", "aside-tools");
  const close = settingsButton("×", () => closeAside(id));
  close.setAttribute("aria-label", tr("Закрыть"));
  tools.append(close);
  heading.append(node("strong", "", title), tools);
  card.append(heading, body);
  asideCards.set(id, { card, stop });
  placeAsideCards();
  return { card, tools };
}

function note(id, text) {
  const { card } = asideCard(id, text, node("div"), new AbortController());
  card.classList.add("aside-note");
  card.setAttribute("role", "status");
  setTimeout(() => { if (asideCards.get(id)?.card === card) closeAside(id); }, 4000);
}

// Кнопка меняет только черновик. Отправка по-прежнему требует Enter.
function prepareAside(agent) {
  const parsed = parseCommand(draft.value);
  const text = parsed?.command?.name === "btw" ? parsed.rest : draft.value;
  const addressed = leadingAgent(text);
  draft.value = `/btw ${agentToken(agent)} ${addressed.agent === agent ? addressed.rest : text}`;
  draft.dispatchEvent(new Event("input"));
  draft.focus();
  draft.setSelectionRange(draft.value.length, draft.value.length);
}

async function readAside(response, preview) {
  if (!response.ok || !response.headers.get("content-type")?.includes("application/x-ndjson")) {
    const result = await response.json().catch(() => ({}));
    if (!response.ok || !result.answer) throw new Error(result.error || tr`Ошибка сервера (${response.status})`);
    return result.answer;
  }
  const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
  let pending = "";
  for (;;) {
    const {value, done} = await reader.read();
    if (done) throw new Error(tr("Поток ответа прервался."));
    const lines = (pending + value).split("\n");
    pending = lines.pop();
    for (const line of lines) {
      const event = JSON.parse(line);
      if (event.error) throw new Error(event.error);
      if (event.answer !== undefined) return event.answer;
      if (event.preview !== undefined) preview(event.preview);
    }
  }
}

function asideCommand({ id, rest: raw }) {
  const { agent: named, rest: question } = leadingAgent(raw);
  if (!question) throw new Error(tr("Допишите вопрос после имени агента."));
  const target = named || [chosenAgent(id), lastAnswerAuthor(id), ...compactingAgents].find((agent) => compactingAgents.includes(agent) && !disabledAgentMap[agent]);
  if (!compactingAgents.includes(target)) throw new Error(tr("На вопрос в сторону отвечают только Claude и Codex."));
  const stop = new AbortController();
  const body = node("div", "aside-body");
  const answer = node("div", "aside-answer", tr("Думает…"));
  answer.setAttribute("role", "status");
  body.append(node("p", "aside-question", question), answer, node("small", "", tr("Ответ не сохранится в чате и не займёт контекст.")));
  const { card, tools } = asideCard(id, tr`${names[target]} · вопрос в сторону`, body, stop);
  card.dataset.agent = target;
  // Агент отвечает минутами, поэтому команда не ждёт: поле ввода сразу свободно.
  void (async () => {
    try {
      const response = await fetch(apiBase + roomPath(id, "/aside"), { method: "POST", signal: stop.signal,
        headers: { "Content-Type": "application/json", "X-Mecode-Token": apiKeys.api },
        body: JSON.stringify({ agent: target, question, stream: target === "claude" }) });
      const text = await readAside(response, (value) => keepBottom(id, () => { answer.textContent = value; }));
      keepBottom(id, () => {
        answer.classList.add("markdown");
        answer.innerHTML = markdown.render(text);
      });
      tools.prepend(settingsButton(tr("Копировать"), (event) => void copyChatText(text, event.currentTarget)));
    } catch (error) {
      if (stop.signal.aborted) return;
      answer.className = "aside-answer inline-error";
      answer.textContent = errorText(error);
    }
  })();
}

// Текст для агента или null, если отправлять нечего: команда выполнена или в ней ошибка.
// `setInput` меняет набранное: команда очищает поле, а после ошибки текст возвращается.
async function commandText(id, raw, setInput) {
  const parsed = parseCommand(raw);
  if (!parsed) return raw;
  const { word, command, rest } = parsed;
  let cleared = false;
  try {
    if (!command) {
      const near = similarCommand(word);
      if (!near) return raw;
      throw new Error(tr`Команды /${word} нет. Возможно, вы имели в виду /${near}. Чтобы отправить текст агенту как есть, поставьте пробел перед «/».`);
    }
    if (command.needs && !rest) throw new Error(command.needs);
    if (command.text) return command.text(id, rest);
    if (command.prompt) return addressed(id, command.prompt, rest);
    if (!id && !command.home) throw new Error(tr("Сначала откройте чат: команде нужен разговор."));
    if (id) showChatError(id, null);
    setInput("");
    cleared = true;
    await command.run({ id, rest, note: (text) => note(id, text) });
  } catch (error) {
    if (cleared && !drafts.get(id)) setInput(raw);
    if (id) showChatError(id, error);
    else showError("inline-error", error);
  }
  return null;
}
