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

function providerIssue(text, author = "") {
  const t = String(text || "").toLowerCase();
  if (t.includes("песочница codex не запустилась")) { // i18n: текст ядра
    return { id: "sandbox", label: tr("Песочница Codex не запустилась"),
      hint: tr("В настройках Codex выбрана песочница с правами администратора, но Windows её не подготовила. Поэтому Codex не может выполнять команды и читать файлы. Обычной песочнице такие права не нужны: она тоже ограничивает запись, но слабее закрывает сеть.") };
  }
  const program = /не удалось запустить `([^`]+)`/.exec(t)?.[1];
  if (program) {
    const agent = /(?:^|[\\/])(claude|codex)(?:\.exe|\.cmd)?(?: app-server)?$/.exec(program)?.[1] || (cliNames[author] ? author : undefined);
    return { id: "missing", agent, label: agent ? tr`${cliNames[agent]} не найден` : tr("Программа агента не найдена"),
      hint: agent ? tr("Mecode может установить его сам.") : tr("Проверьте команду запуска в настройках подключения.") };
  }
  if (t.includes("request blocked before it reached anthropic") && /\b403\b/.test(t)) {
    return { id: "network", label: tr("Anthropic отклонил запрос из этой сети"), code: "HTTP 403",
      hint: tr("Проверьте сеть и настройки VPN или прокси. Повторный вход не поможет.") };
  }
  if (/\b403\b/.test(t)) {
    return { id: "forbidden", label: tr("Провайдер отклонил запрос"), code: "HTTP 403",
      hint: tr("Проверьте доступ к выбранной модели. Причина отказа указана в ответе провайдера.") };
  }
  if (/\b401\b|unauthori[sz]ed|unauthenticated|not logged in|login required|sign in|invalid api key|invalid_api_key|expired token|token expired|авторизац|войдите|истёк|api-ключ не найден/.test(t)) {
    return { id: "auth", label: tr("Нужен вход"), hint: tr("Провайдер не принял вход или ключ. Войдите заново, и Mecode повторит запрос.") };
  }
  if (/\b429\b|rate.?limit|usage.?limit|quota|too many requests|limit reached|hit your [\w -]*limit|insufficient_quota|лимит/.test(t)) {
    return { id: "limit", label: tr("Лимит исчерпан"), hint: tr("Дождитесь обновления лимита или продолжите с другим агентом.") };
  }
  if (/\b529\b|overloaded|service unavailable|internal server error|bad gateway|gateway timeout|high demand|(?:http|status|error)[\s:]*(?:code[\s:]*)?5\d\d\b/.test(t)) {
    return { id: "overloaded", label: tr("Сервис перегружен"), hint: tr("Это временно. Подождите минуту и повторите.") };
  }
  if (/enotfound|econnrefused|econnreset|etimedout|eai_again|fetch failed|getaddrinfo|dns error|connection error|connection refused|connection reset|unable to connect|error sending request|stream disconnected|network error|timed out|превышено время/.test(t)) {
    return { id: "offline", label: tr("Нет связи с сервисом"), hint: tr("Проверьте интернет, VPN или прокси и повторите.") };
  }
  if (/interrupted|aborted|cancell?ed|прерван|оборван/.test(t)) {
    return { id: "interrupted", label: tr("Ход прерван"), hint: tr("Агент не закончил ответ. Его можно запустить заново с того же сообщения.") };
  }
  return null;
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
      try { await run(); status.textContent = ""; }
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
  }, tr("Устанавливаем. Обычно это занимает пару минут, Windows может попросить разрешение.")];
  const resume = [tr("Продолжить"), () => {
    const alias = providerInfo.get(agent)?.alias || agent;
    return request(roomPath(roomId, "/messages"), "POST", {text: tr`@${alias} Продолжай с того места, на котором остановился.`});
  }];
  const waits = roomResume(roomId, agent), reset = limitReset(quotas?.[agent]);
  const wait = on => request(roomPath(roomId, "/resume"), "PUT", {agent, wait: on});
  const later = waits ? [tr("Не продолжать"), () => wait(false)] : reset && [tr`Продолжить ${resumeTime(reset * 1000)}`, () => wait(true)];
  const other = [...messageAgents].find(id => id !== agent && providerInfo.get(id)?.enabled && !disabledAgentMap[id]);
  const handoff = other && [tr`Продолжить с ${names[other]}`, () => {
    const alias = providerInfo.get(other)?.alias || other;
    return request(roomPath(roomId, "/messages"), "POST", {text: tr`@${alias} продолжи задачу: ${names[agent]} упёрся в лимит.`});
  }];
  const plain = own && [tr("Включить обычную"), async () => {
    await saveCoreSettings({provider_options: {codex_plain_sandbox: true}});
    await request(roomPath(roomId, "/messages"), "POST", {text: tr`@${providerInfo.get(agent)?.alias || agent} песочница теперь запускается. Повтори команды, которые не выполнились.`});
  }];
  offer({
    sandbox: [plain || retry],
    missing: issue.agent ? [install || retry] : [connection, retry],
    auth: own ? [signIn, retry] : [connection, retry],
    limit: [resume, later, handoff, own && [tr("Аккаунты"), () => cliAccounts.open(agent)], !waits && retry],
    forbidden: [[tr("Выбрать модель"), () => { composerAgent = agent; renderControls(); showComposerPopover("model-toggle"); }], retry],
    network: [retry, proxy],
    offline: [retry, proxy],
  }[issue.id] || [retry]);
  card.append(row);
}
