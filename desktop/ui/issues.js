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
  catch (error) { agentSetup.problem = error.message || String(error); }
  updateAgentSetup({checking: false});
}
async function agentWork(id, stage, run) {
  if (agentSetup.work.has(id)) throw new Error("Дождитесь окончания предыдущего действия.");
  agentSetup.work.set(id, stage);
  agentSetup.errors.delete(id);
  updateAgentSetup();
  try { return await run(); }
  catch (error) { agentSetup.errors.set(id, error.message || String(error)); throw error; }
  finally { agentSetup.work.delete(id); updateAgentSetup(); }
}
function installAgent(id) {
  return agentWork(id, "installing", async () => {
    // Два установщика сразу Windows не запустит.
    if (setupPrograms.installing) await setupPrograms.installing;
    await settingInvoke("setup_tool", {key: id, upgrade: false});
    await checkAgents();
    if (!agentSetup.items?.[id]?.version) throw new Error(`${cliNames[id]} установлен, но не запускается. Перезапустите Mecode.`);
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
  if (t.includes("песочница codex не запустилась")) {
    return { id: "sandbox", label: "Песочница Codex не запустилась",
      hint: "В настройках Codex выбрана песочница с правами администратора, но Windows её не подготовила. Поэтому Codex не может выполнять команды и читать файлы. Обычной песочнице такие права не нужны: она тоже ограничивает запись, но слабее закрывает сеть." };
  }
  const program = /не удалось запустить `([^`]+)`/.exec(t)?.[1];
  if (program) {
    const agent = /(?:^|[\\/])(claude|codex)(?:\.exe|\.cmd)?(?: app-server)?$/.exec(program)?.[1] || (cliNames[author] ? author : undefined);
    return { id: "missing", agent, label: agent ? `${cliNames[agent]} не найден` : "Программа агента не найдена",
      hint: agent ? "Mecode может установить его сам." : "Проверьте команду запуска в настройках подключения." };
  }
  if (t.includes("request blocked before it reached anthropic") && /\b403\b/.test(t)) {
    return { id: "network", label: "Anthropic отклонил запрос из этой сети", code: "HTTP 403",
      hint: "Проверьте сеть и настройки VPN или прокси. Повторный вход не поможет." };
  }
  if (/\b403\b/.test(t)) {
    return { id: "forbidden", label: "Провайдер отклонил запрос", code: "HTTP 403",
      hint: "Проверьте доступ к выбранной модели. Причина отказа указана в ответе провайдера." };
  }
  if (/\b401\b|unauthori[sz]ed|unauthenticated|not logged in|login required|sign in|invalid api key|invalid_api_key|expired token|token expired|авторизац|войдите|истёк|api-ключ не найден/.test(t)) {
    return { id: "auth", label: "Нужен вход", hint: "Провайдер не принял вход или ключ. Войдите заново, и Mecode повторит запрос." };
  }
  if (/\b429\b|rate.?limit|usage.?limit|quota|too many requests|limit reached|hit your limit|insufficient_quota|лимит/.test(t)) {
    return { id: "limit", label: "Лимит исчерпан", hint: "Дождитесь обновления лимита или продолжите с другим агентом." };
  }
  if (/\b529\b|overloaded|service unavailable|internal server error|bad gateway|gateway timeout|high demand|(?:http|status|error)[\s:]*(?:code[\s:]*)?5\d\d\b/.test(t)) {
    return { id: "overloaded", label: "Сервис перегружен", hint: "Это временно. Подождите минуту и повторите." };
  }
  if (/enotfound|econnrefused|econnreset|etimedout|eai_again|fetch failed|getaddrinfo|dns error|connection error|connection refused|connection reset|unable to connect|error sending request|stream disconnected|network error|timed out|превышено время/.test(t)) {
    return { id: "offline", label: "Нет связи с сервисом", hint: "Проверьте интернет, VPN или прокси и повторите." };
  }
  if (/interrupted|aborted|cancell?ed|прерван|оборван/.test(t)) {
    return { id: "interrupted", label: "Ход прерван", hint: "Агент не закончил ответ. Его можно запустить заново с того же сообщения." };
  }
  return null;
}

// Когда обновится исчерпанный лимит. Без точных данных ничего не обещаем.
function limitReset(limits, now = Date.now()) {
  const spent = (limits?.windows || []).filter(w => w.used_percent >= 99 && w.resets_at * 1000 > now);
  return spent.length ? Math.max(...spent.map(w => w.resets_at)) : 0;
}

function providerDiagnostic(issue, text, message = null) {
  const card = node("div", "provider-diagnostic");
  card.dataset.issue = issue.id;
  const heading = node("div", "diagnostic-heading");
  heading.append(node("strong", "", issue.label));
  if (issue.code) heading.append(node("span", "diagnostic-code", issue.code));
  const details = node("details");
  details.append(node("summary", "", "Технические подробности"), node("pre", "", text));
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
  if (reset) hint = `Лимит обновится через ${resetText(reset)}. Можно продолжить с другим агентом.`;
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
  if (!run || !["failed", "interrupted", "canceled"].includes(run.status)) throw new Error("Повторять нечего: последний ход агента закончился без ошибки.");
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
      catch (error) { status.textContent = error.message || String(error); status.classList.add("is-error"); }
      finally { for (const item of buttons.children) item.disabled = false; }
    });
    return button;
  }));
  const own = Boolean(cliNames[agent]) && desktopWindow();
  const retry = ["Повторить", () => retryFailedTurn(roomId, agent)];
  const proxy = desktopWindow() && ["Настроить прокси", () => openSettingsPage("environment", "Переменные окружения недоступны")];
  const connection = desktopWindow() && ["Открыть подключение", () => openSettingsPage("connections", "Подключения недоступны")];
  const signIn = own && ["Войти", async () => {
    // Вход мог просто закончиться: тогда спрашивать о смене аккаунта не нужно.
    await checkAgents();
    if (await signInAgent(agent)) await retryFailedTurn(roomId, agent);
  }, "Завершите вход в браузере."];
  const install = own && [`Установить ${cliNames[agent]}`, async () => {
    await installAgent(agent);
    if (agentState(agent) !== "signed-out") return retryFailedTurn(roomId, agent);
    card.querySelector("strong").textContent = `${cliNames[agent]} установлен`;
    card.querySelector("p").textContent = "Осталось войти в аккаунт. После входа Mecode повторит запрос.";
    offer([signIn]);
  }, "Устанавливаем. Обычно это занимает пару минут, Windows может попросить разрешение."];
  const other = [...messageAgents].find(id => id !== agent && providerInfo.get(id)?.enabled && !disabledAgentMap[id]);
  const handoff = other && [`Продолжить с ${names[other]}`, () => {
    const alias = providerInfo.get(other)?.alias || other;
    return request(roomPath(roomId, "/messages"), "POST", {text: `@${alias} продолжи задачу: ${names[agent]} упёрся в лимит.`});
  }];
  const plain = own && ["Включить обычную", async () => {
    await saveCoreSettings({provider_options: {codex_plain_sandbox: true}});
    await request(roomPath(roomId, "/messages"), "POST", {text: `@${providerInfo.get(agent)?.alias || agent} песочница теперь запускается. Повтори команды, которые не выполнились.`});
  }];
  offer({
    sandbox: [plain || retry],
    missing: issue.agent ? [install || retry] : [connection, retry],
    auth: own ? [signIn, retry] : [connection, retry],
    limit: [handoff, own && ["Аккаунты", () => cliAccounts.open(agent)], retry],
    forbidden: [["Выбрать модель", () => { composerAgent = agent; renderControls(); showComposerPopover("model-toggle"); }], retry],
    network: [retry, proxy],
    offline: [retry, proxy],
  }[issue.id] || [retry]);
  card.append(row);
}
