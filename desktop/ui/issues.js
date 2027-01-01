"use strict";
// Установлены ли Claude Code и Codex, выполнен ли вход, и что делать с ошибкой прямо из чата.

const cliNames = {claude: "Claude Code", codex: "Codex"};
const agentSetup = {items: null, checking: false, problem: "", work: new Map(), errors: new Map()};
const desktopWindow = () => Boolean(window.__TAURI__?.core?.invoke);

function agentState(id) {
  const work = agentSetup.work.get(id);
  if (work) return work;
  const item = agentSetup.items?.[id];
  if (!item) return agentSetup.checking ? "checking" : "unknown";
  if (!item.version) return "missing";
  return item.signed_in === false ? "signed-out" : "ready";
}
function updateAgentSetup(values = {}) {
  Object.assign(agentSetup, values);
  document.dispatchEvent(new Event("agents-ready"));
}
async function checkAgents() {
  updateAgentSetup({checking: true, problem: ""});
  try { agentSetup.items = await request("/api/agents/ready"); }
  catch (error) { agentSetup.problem = errorText(error); }
  updateAgentSetup({checking: false});
}
async function agentWork(id, stage, run) {
  if (agentSetup.work.has(id)) throw new Error(tr("Дождитесь окончания предыдущего действия."));
  agentSetup.work.set(id, stage);
  agentSetup.errors.delete(id);
  updateAgentSetup();
  try { return await run(); }
  catch (error) { agentSetup.errors.set(id, errorText(error)); throw error; }
  finally { agentSetup.work.delete(id); updateAgentSetup(); }
}
function installAgent(id) {
  return agentWork(id, "installing", async () => {
    // Два установщика сразу Windows не запустит.
    if (setupPrograms.installing) await setupPrograms.installing;
    await settingInvoke("setup_tool", {key: id, upgrade: false});
    await checkAgents();
    if (!agentSetup.items?.[id]?.version) throw new Error(tr`${cliNames[id]} установлен, но не запускается. Перезапустите Mecode.`);
    refreshModelCatalog();
  });
}
// false: вход не начинали, человек передумал или выбран дополнительный аккаунт.
function signInAgent(id) {
  return agentWork(id, "signing", async () => {
    const done = await cliAccounts.signIn(id, agentSetup.items?.[id]?.signed_in !== false);
    if (done) await checkAgents();
    return done;
  });
}
function refreshModelCatalog() {
  modelCatalog = null;
  modelCatalogLoadedAt = 0;
  catalogRequest = null;
  void loadModels().catch(() => {});
}

// Что случилось, решает ядро (issue.rs) и присылает вместе с ошибкой: {id, agent}. Здесь подписи и подсказки.
const issueTexts = {
  sandbox: [tr("Песочница Codex не запустилась"), tr("В настройках Codex выбрана песочница с правами администратора, но Windows её не подготовила. Поэтому Codex не может выполнять команды и читать файлы. Обычной песочнице такие права не нужны: она тоже ограничивает запись, но слабее закрывает сеть.")],
  missing: [tr("Программа агента не найдена"), tr("Проверьте команду запуска в настройках подключения.")],
  network: [tr("Anthropic отклонил запрос из этой сети"), tr("Проверьте сеть и настройки VPN или прокси. Повторный вход не поможет."), "HTTP 403"],
  forbidden: [tr("Провайдер отклонил запрос"), tr("Проверьте доступ к выбранной модели. Причина отказа указана в ответе провайдера."), "HTTP 403"],
  auth: [tr("Нужен вход"), tr("Провайдер не принял вход или ключ. Войдите заново, и Mecode повторит запрос.")],
  limit: [tr("Лимит исчерпан"), tr("Дождитесь обновления лимита или продолжите с другим агентом.")],
  rejected: [tr("Сервис не принял запрос"), tr("Он ответил отказом. Причина, если он её назвал, указана в подробностях. Попробуйте ещё раз или выберите другую модель."), "HTTP 400"],
  overloaded: [tr("Сервис перегружен"), tr("Это временно. Подождите минуту и повторите.")],
  offline: [tr("Нет связи с сервисом"), tr("Проверьте интернет, VPN или прокси и повторите.")],
  interrupted: [tr("Ход прерван"), tr("Агент не закончил ответ. Его можно запустить заново с того же сообщения.")]
};
function providerIssue(issue) {
  const [label, hint, code] = issueTexts[issue?.id] || [];
  if (!label) return null;
  if (issue.id === "missing" && cliNames[issue.agent]) return {...issue, label: tr`${cliNames[issue.agent]} не найден`, hint: tr("Mecode может установить его сам.")};
  return {...issue, label, hint, code};
}

// Когда обновится исчерпанный лимит. Без точных данных ничего не обещаем.
function limitReset(limits, now = Date.now()) {
  const spent = (limits?.windows || []).filter(w => w.used_percent >= 99 && w.resets_at * 1000 > now);
  return spent.length ? Math.max(...spent.map(w => w.resets_at)) : 0;
}

// Время, когда чат продолжит сам (`room.resume`): «в 21:10» или «1 янв. в 09:00».
function resumeTime(at, now = new Date()) {
  const when = new Date(at), time = clock.format(when);
  if (when - now < 60000) return tr("через минуту");
  if (when.toDateString() === now.toDateString()) return tr`в ${time}`;
  return tr`${new Intl.DateTimeFormat(uiLocale, {day: "numeric", month: "short"}).format(when)} в ${time}`;
}
function roomResume(roomId, agent) {
  const resume = rooms.get(roomId)?.resume;
  return resume && (!agent || resume.agent === agent) ? resume : null;
}
// Ожидание началось или его отменили: карточка говорит уже другое.
function refreshLimitCards(roomId) {
  for (const card of document.querySelectorAll('.provider-diagnostic[data-issue="limit"]')) {
    if (card.source?.roomId === roomId && card.querySelector(".issue-actions")) card.replaceWith(providerDiagnostic(card.source.issue, card.source.text, card.source.message));
  }
}

function providerDiagnostic(issue, text, message = null) {
  const card = node("div", "provider-diagnostic");
  card.dataset.issue = issue.id;
  if (message) card.source = {issue, text, message, roomId: message.room_id || activeId};
  const heading = node("div", "diagnostic-heading");
  heading.append(node("strong", "", issue.label));
  if (issue.code) heading.append(node("span", "diagnostic-code", issue.code));
  const details = node("details");
  details.append(node("summary", "", tr("Технические подробности")), node("pre", "", trCore(text)));
  details.addEventListener("toggle", () => {
    const scroll = card.closest(".feed-scroll");
    if (!details.open || !scroll) return;
    const bounds = scroll.getBoundingClientRect();
    const overflow = card.getBoundingClientRect().bottom - bounds.bottom + 8;
    const room = details.getBoundingClientRect().top - bounds.top - 8;
    scroll.scrollTop += Math.max(0, Math.min(overflow, room));
  });
  let hint = issue.hint;
  const reset = issue.id === "limit" && message ? limitReset(quotas?.[message.author]) : 0;
  if (reset) hint = tr`Лимит обновится через ${resetText(reset)}. Можно продолжить с другим агентом.`;
  const waits = issue.id === "limit" && message && !issueIsPast([...(history.get(card.source.roomId)?.values() || [])], message) && roomResume(card.source.roomId, message.author);
  if (waits) hint = tr`Продолжу сам ${resumeTime(waits.at)}. Делать ничего не нужно.`;
  card.append(heading, node("p", "", hint));
  if (message) appendIssueActions(card, issue, message);
  card.append(details);
  return card;
}

// Ошибка уже в прошлом, если после неё писал человек или ответил тот же агент.
function issueIsPast(messages, message) {
  return messages.some(next => next.seq > message.seq && next.kind === "chat" && (next.author === "user" || next.author === message.author));
}
function retireIssueActions(destination, message) {
  if (message.kind !== "chat" && message.kind !== "error") return;
  for (const row of destination.querySelectorAll(".issue-actions"))
    if (message.author === "user" || row.dataset.agent === message.author) row.remove();
}

// Чат переходит к другому агенту целиком: сначала меняется получатель, потом уходит просьба. Получатель не сменился — просьбы нет.
async function handOver(roomId, from, to) {
  await moveChatTarget(roomId, to, from);
  // Режим прежнего агента мог ждать его лимита: без отмены ответили бы оба.
  if (roomResume(roomId, from)) await request(roomPath(roomId, "/resume"), "PUT", {agent: from, wait: false});
  if (modeCalls(roomId, from)) setChatMode(roomId, "");
  const alias = providerInfo.get(to)?.alias || to;
  await request(roomPath(roomId, "/messages"), "POST", {text: tr`@${alias} продолжи задачу: ${names[from]} упёрся в лимит.`});
}
// Лимит прежнего агента снова есть. Пока проценты старые или провайдер отказывает, ничего не обещаем.
function limitIsBack(agent, roomId) {
  const limits = window.cliAccounts?.quota?.(agent, roomId, quotas?.[agent]) ?? quotas?.[agent];
  if (!limits?.windows?.length || limits.error || window.cliAccounts?.refused?.(agent, roomId)) return false;
  const now = Date.now(), age = now - Date.parse(limits.updated_at);
  if (limits.updated_at != null && !(age >= -60000 && age <= 900000)) return false;
  return limits.windows.every(w => Number.isFinite(w.used_percent) && w.used_percent >= 0 && w.used_percent < 99
    && (w.resets_at == null || w.resets_at * 1000 > now));
}
// Чат ушёл к другому агенту из-за лимита, а лимит вернулся: предлагаем прежнего. Сам чат обратно не переходит.
function renderReturnOffer(place) {
  const room = rooms.get(place.id), from = room?.moved_from, bar = offerBar(place, "return-offer");
  if (!from || room.workflow || room.default_target === from || !providerInfo.get(from)?.enabled || disabledAgentMap[from] || !limitIsBack(from, room.id)) return bar?.remove();
  const key = room.id + "/" + from;
  if (bar?.dataset.key === key) return;
  const next = node("div", "auto-offer return-offer"), text = node("p");
  next.dataset.key = key;
  next.setAttribute("role", "status");
  text.append(node("strong", "", tr`Лимит ${names[from]} обновился.`), " " + tr`Сейчас отвечает ${names[room.default_target] || tr("другой агент")}.`);
  const move = target => async () => {
    for (const button of next.querySelectorAll("button")) button.disabled = true;
    if (!await changeComposerTarget(target, room.id)) for (const button of next.querySelectorAll("button")) button.disabled = false;
  };
  next.append(text, settingsButton(tr`Вернуть ${names[from]}`, move(from), "auto-take"), settingsButton(tr("Не надо"), move(room.default_target), "auto-change"));
  showOffer(place, next, "return-offer");
}
// Что сказать, когда свободный аккаунт сам не нашёлся.
function limitWay(way) {
  if (way?.kind === "offer") {
    const left = Math.floor(way.left);
    return way.pinned ? tr`Чат закреплён за аккаунтом, где лимит кончился. На «${way.name}» осталось ${left}%.` : tr`Автопереключение выключено. На «${way.name}» осталось ${left}%.`;
  }
  if (way?.kind !== "wait") return "";
  const unknown = (way.unknown || []).filter(Boolean);
  // Часть запасных не проверили: говорить, что свободных нет, рано.
  if (unknown.length) {
    const first = way.at ? `${way.name} · ${tr`Лимит обновится ${resumeTime(way.at * 1000)}.`}` : tr("Лимит ещё не обновился, а когда обновится, провайдер не сообщил.");
    return `${first} ${unknown.join(", ")}${tr(" · Не удалось проверить лимиты. Проверьте вход в настройках аккаунта.")}`;
  }
  if (!way.at) return tr("Лимит ещё не обновился, а когда обновится, провайдер не сообщил.");
  const time = resumeTime(way.at * 1000);
  return way.several ? tr`Свободных аккаунтов нет. Первым обновится «${way.name}»: ${time}.` : tr`Лимит обновится ${time}.`;
}

async function retryFailedTurn(roomId, agent) {
  const runs = await request(roomPath(roomId, "/runs?limit=50"));
  const run = runs.find(run => run.agent === agent);
  if (!run || !["failed", "interrupted", "canceled"].includes(run.status)) throw new Error(tr("Повторять нечего: последний ход агента закончился без ошибки."));
  await request(`/api/runs/${encodeURIComponent(run.id)}/retry`, "POST");
}

function appendIssueActions(card, issue, message) {
  const roomId = message.room_id || activeId, agent = message.author;
  if (!rooms.has(roomId) || rooms.get(roomId).workflow || issueIsPast([...(history.get(roomId)?.values() || [])], message)) return;
  const row = node("div", "issue-actions");
  row.dataset.agent = agent;
  const buttons = node("div", "issue-buttons"), status = node("span", "issue-status");
  status.setAttribute("role", "status");
  row.append(buttons, status);
  const offer = list => buttons.replaceChildren(...list.filter(Boolean).map(([label, run, busy = ""], index) => {
    const button = node("button", index ? "issue-button" : "issue-button issue-main", label);
    button.type = "button";
    button.addEventListener("click", async () => {
      for (const item of buttons.children) item.disabled = true;
      status.classList.remove("is-error");
      status.textContent = busy;
      try { const told = await run(); status.textContent = typeof told === "string" ? told : ""; }
      catch (error) { status.textContent = errorText(error); status.classList.add("is-error"); }
      finally { for (const item of buttons.children) item.disabled = false; }
    });
    return button;
  }));
  const own = Boolean(cliNames[agent]) && desktopWindow();
  const retry = [tr("Повторить"), () => retryFailedTurn(roomId, agent)];
  const proxy = desktopWindow() && [tr("Настроить прокси"), () => openSettingsPage("environment", tr("Переменные окружения недоступны"))];
  const connection = desktopWindow() && [tr("Открыть подключение"), () => openSettingsPage("connections", tr("Подключения недоступны"))];
  const signIn = own && [tr("Войти"), async () => {
    // Вход мог просто закончиться: тогда спрашивать о смене аккаунта не нужно.
    await checkAgents();
    if (await signInAgent(agent)) await retryFailedTurn(roomId, agent);
  }, tr("Завершите вход в браузере.")];
  const install = own && [tr`Установить ${cliNames[agent]}`, async () => {
    await installAgent(agent);
    if (agentState(agent) !== "signed-out") return retryFailedTurn(roomId, agent);
    card.querySelector("strong").textContent = tr`${cliNames[agent]} установлен`;
    card.querySelector("p").textContent = tr("Осталось войти в аккаунт. После входа Mecode повторит запрос.");
    offer([signIn]);
  }, globalThis.MECODE_OS==="linux"?tr("Агенты устанавливаются через npm в ~/.local без прав администратора."):tr("Устанавливаем. Обычно это занимает пару минут, Windows может попросить разрешение.")];
  const checking = tr("Проверяю лимиты аккаунтов…");
  // Сначала свежие лимиты всех аккаунтов, потом свободный. Без согласия аккаунт не меняется, если автопереключение выключено или чат закреплён.
  const goOn = async account => {
    if (!window.cliAccounts?.managed?.(agent)) {
      const alias = providerInfo.get(agent)?.alias || agent;
      return request(roomPath(roomId, "/messages"), "POST", {text: tr`@${alias} Продолжай с того места, на котором остановился.`});
    }
    const way = await window.cliAccounts.goOn(agent, roomId, account);
    if (way?.kind === "offer") offer([[tr`Продолжить на «${way.name}»`, () => goOn(way.id), checking], ...limited().slice(1)]);
    else if (way?.kind === "wait") {
      // Старое ядро не присылает список непроверенных аккаунтов вместе с результатом.
      if (!Array.isArray(way.unknown)) {
        const book = await window.cliAccounts.sync?.(agent);
        way.unknown = (book?.profiles || []).filter(p => p.ready && p.margin === null).map(p => p.name);
      }
      offer(limited());
    }
    return limitWay(way);
  };
  const waits = roomResume(roomId, agent);
  const wait = on => request(roomPath(roomId, "/resume"), "PUT", {agent, wait: on});
  const other = [...messageAgents].find(id => id !== agent && providerInfo.get(id)?.enabled && !disabledAgentMap[id]);
  // После проверки лимитов время обновления уточняется, поэтому кнопки собираются заново.
  const limited = () => {
    const reset = limitReset(quotas?.[agent]);
    return [[tr("Продолжить"), () => goOn(null), checking],
      waits ? [tr("Не продолжать"), () => wait(false)] : reset && [tr`Продолжить ${resumeTime(reset * 1000)}`, () => wait(true)],
      other && [tr`Продолжить с ${names[other]}`, () => handOver(roomId, agent, other)],
      own && [tr("Аккаунты"), () => cliAccounts.open(agent)],
      providerInfo.get(agent)?.visible_models?.length > 1 && [tr("Другая модель"), () => openModelPicker(agent, roomId)], !waits && retry];
  };
  const plain = own && [tr("Включить обычную"), async () => {
    await saveCoreSettings({provider_options: {codex_plain_sandbox: true}});
    await request(roomPath(roomId, "/messages"), "POST", {text: tr`@${providerInfo.get(agent)?.alias || agent} песочница теперь запускается. Повтори команды, которые не выполнились.`});
  }];
  offer({
    sandbox: [plain || retry],
    missing: issue.agent ? [install || retry] : [connection, retry],
    auth: own ? [signIn, retry] : [connection, retry],
    limit: limited(),
    forbidden: [[tr("Выбрать модель"), () => openModelPicker(agent, roomId)], retry],
    rejected: [retry, [tr("Выбрать модель"), () => openModelPicker(agent, roomId)]],
    network: [retry, proxy],
    offline: [retry, proxy],
  }[issue.id] || [retry]);
  card.append(row);
}
