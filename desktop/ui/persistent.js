"use strict";
// Экспериментальная «Непрерывная работа»: ручной запуск ограниченного цикла раундов в одном чате.
// Цикл, лимиты и паузы ведёт ядро; здесь только настройка, форма запуска, статус и остановка.

const persistentStatusNames = {
  active: tr("Работает"),
  done: tr("Завершено"),
  stopped: tr("Остановлено"),
  paused: tr("На паузе")
};

// В непрерывной работе участвуют только обычные неархивные чаты.
function persistentChats(rooms) {
  return (rooms || []).filter((room) => room && !room.archived && !room.workflow);
}

function persistentAgentChoices(providers) {
  return (providers || [])
    .filter((provider) => provider && provider.enabled !== false)
    .map((provider) => [provider.id, provider.name || provider.alias || provider.id]);
}

function persistentAgentLabel(providers, id) {
  const found = (providers || []).find((provider) => provider && provider.id === id);
  if (found?.name) return found.name;
  return typeof names !== "undefined" && names[id] ? names[id] : String(id || "");
}

function persistentStatusName(status) {
  return persistentStatusNames[status] || String(status || "");
}

function persistentClock(value) {
  const time = Date.parse(value || "");
  if (!Number.isFinite(time)) return "";
  try {
    return new Date(time).toLocaleString(uiLocale, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
  } catch {
    return new Date(time).toLocaleString(uiLocale);
  }
}

function persistentPickAgent(providers, room) {
  const choices = persistentAgentChoices(providers).map(([id]) => id);
  const target = room?.default_target;
  if (choices.includes(target)) return target;
  return choices.includes("claude") ? "claude" : choices[0] || "";
}

// Разбирает текст синтетического раунда `<mecode_persistent_round>` для компактной строки в ленте.
function persistentRoundInfo(text) {
  const value = String(text || "");
  const round = /(?:Раунд|Round):\s*(\d+)\s*\/\s*(\d+)/.exec(value);
  const budget = /(?:Бюджет|Budget):\s*(\d+)\s*(?:мин|min)/.exec(value);
  const goal = /(?:Цель|Goal):\s*("(?:[^"\\]|\\.)*")/.exec(value);
  let objective = "";
  if (goal) {
    try { objective = JSON.parse(goal[1]); } catch { objective = ""; }
  }
  return {
    round: round ? Number(round[1]) : null,
    total: round ? Number(round[2]) : null,
    minutes: budget ? Number(budget[1]) : null,
    objective
  };
}

// В ленте раунд показывается обычным системным разделителем, а не полным текстом инструкции.
function persistentRoundNode(message) {
  const info = persistentRoundInfo(message.text);
  const label = info.round && info.total
    ? tr`Непрерывная работа · раунд ${info.round} из ${info.total}`
    : tr("Раунд непрерывной работы");
  const divider = node("div", "context-clear persistent-round", label);
  const title = info.objective ? tr`Цель: ${info.objective}` : tr("Раунд запущен автоматически");
  divider.title = title.length > 600 ? `${title.slice(0, 600)}…` : title;
  return divider;
}

function persistentByteLength(text) {
  if (typeof TextEncoder === "function") return new TextEncoder().encode(text).length;
  return encodeURIComponent(text).replace(/%[0-9A-F]{2}/gi, "x").length;
}

async function renderPersistentSettings(page) {
  const [config, roomList, providers] = await Promise.all([
    request("/api/settings"),
    request("/api/rooms"),
    request("/api/providers").catch(() => [])
  ]);
  if (page && page.isConnected === false) return;
  const chats = persistentChats(roomList);
  const roomById = new Map(chats.map((room) => [room.id, room]));
  let chatId = roomById.has(activeId) ? activeId : chats[0]?.id || "";
  let run = null;
  let loadTicket = 0;
  let pollTimer = 0;
  const dialog = typeof document !== "undefined" && typeof document.getElementById === "function"
    ? document.getElementById("settings-dialog") : null;

  // Выключатель хранится в настройках Mecode; ядро само ставит активные циклы на паузу,
  // когда функция выключена.
  const enable = node("input", "bb-switch");
  enable.type = "checkbox";
  enable.setAttribute("role", "switch");
  enable.setAttribute("aria-label", tr("Разрешить непрерывную работу"));
  enable.checked = Boolean(config.persistent_mode_enabled);

  const chatSelect = node("select", "bb-select");
  chatSelect.setAttribute("aria-label", tr("Чат для непрерывной работы"));
  for (const room of chats) addOption(chatSelect, room.id, room.title || tr("Без названия"));
  chatSelect.value = chatId;
  chatSelect.disabled = !chats.length;

  const agents = persistentAgentChoices(providers);
  const agentSelect = node("select", "bb-select");
  agentSelect.setAttribute("aria-label", tr("Агент непрерывной работы"));
  for (const [id, label] of agents) addOption(agentSelect, id, label);
  agentSelect.value = persistentPickAgent(providers, roomById.get(chatId));
  agentSelect.disabled = !agents.length;

  const objective = node("textarea");
  objective.rows = 4;
  objective.maxLength = 16000;
  objective.placeholder = tr("Например: довести тесты до зелёного — запускай проверку, чини падения и проверяй результат");
  objective.setAttribute("aria-label", tr("Цель непрерывной работы"));

  const rounds = node("input", "bb-input");
  rounds.type = "number";
  rounds.min = "1";
  rounds.max = "500";
  rounds.required = true;
  rounds.value = "50";
  rounds.setAttribute("aria-label", tr("Максимум раундов"));

  const minutes = node("input", "bb-input");
  minutes.type = "number";
  minutes.min = "1";
  minutes.max = "1440";
  minutes.required = true;
  minutes.value = "120";
  minutes.setAttribute("aria-label", tr("Максимум минут"));

  const budget=node("input","bb-input");
  budget.type="text";budget.inputMode="numeric";budget.placeholder=tr("Без ограничения");
  const queue=node("textarea");
  queue.rows=3;queue.placeholder=tr("Каждая следующая цель с новой строки");
  const done = node("p", "settings-status");
  done.setAttribute("role", "status");

  // Строка состояния последнего запуска выбранного чата.
  const runText = node("div", "bb-row-text");
  const runTitle = node("strong", "");
  const runFacts = node("small", "");
  const runReason = node("small", "");
  runText.append(runTitle, runFacts, runReason);
  const stop = settingsButton(tr("Остановить"), () => void stopRun(), "bb-button");
  const refresh = settingsButton(tr("Обновить"), () => void refreshRun(), "bb-button");
  const runActions = node("div", "settings-row");
  const pause=settingsButton(tr("Пауза"),async()=>{
    const room=chatId;
    const action=run?.status==="paused"?"resume":"pause";
    pause.disabled=true;
    try{
      const changed=await request("/api/rooms/"+encodeURIComponent(room)+"/persistent/"+action,"POST");
      if(room===chatId){run=changed;paintRun();schedulePoll();}
    }catch(error){showError("settings-error",error);}
    finally{pause.disabled=false;}
  },"bb-button");
  const report=node("details","desk-log");
  runActions.append(pause,stop,refresh);
  const runRow = node("div", "bb-row");
  runRow.append(runText, runActions);

  function paintRun() {
    pause.hidden=!run||!["active","paused"].includes(run.status);
    pause.textContent=run?.status==="paused"?tr("Продолжить"):tr("Пауза");
    report.hidden=!run;
    if(run){
      report.replaceChildren(node("summary","",tr("Отчёт и очередь")));
      for(const entry of run.completed||[])report.append(node("p","",entry));
      if(run.status!=="done")report.append(node("p","",tr("Текущая цель · ")+run.objective));
      for(const entry of run.queue||[])report.append(node("p","",tr("Далее · ")+entry));
      if(run.reason)report.append(node("p","",trCore(run.reason)));
    }
    if (!run) {
      runTitle.textContent = tr("Запусков ещё не было");
      runFacts.textContent = chats.length
        ? tr("Запустите цикл формой ниже.")
        : tr("Нет подходящих чатов: создайте обычный неархивный чат без сценария.");
      runReason.textContent = "";
      runReason.hidden = true;
      stop.hidden = true;
      return;
    }
    runTitle.textContent = `${persistentStatusName(run.status)} · ${run.objective}`;
    const facts = [
      tr`Агент: ${persistentAgentLabel(providers, run.agent)}`,
      tr`Раунд: ${run.rounds} из ${run.max_rounds}`,
      tr`Лимит: ${run.max_minutes} мин`
    ];
    if(run.spent!=null)facts.push((run.estimated?"≈":"")+run.spent+(run.max_tokens?tr(" из ")+run.max_tokens:"")+tr(" ток."));
    if(run.queue?.length)facts.push(tr("В очереди ")+run.queue.length);
    const started = persistentClock(run.started_at);
    if (started) facts.push(tr`начат ${started}`);
    runFacts.textContent = facts.join(" · ");
    runReason.textContent = trCore(run.reason || "");
    runReason.hidden = !run.reason;
    stop.hidden = false;
    stop.disabled = run.status !== "active";
    stop.title = run.status === "active" ? tr("Остановить цикл и отменить его ход") : tr("Остановка доступна только для активного цикла");
  }

  function alive() {
    return (page ? page.isConnected !== false : true) && (!dialog || dialog.open !== false);
  }

  function schedulePoll() {
    if (pollTimer) clearTimeout(pollTimer);
    pollTimer = 0;
    if (!alive() || !run || run.status !== "active" || typeof setTimeout !== "function") return;
    pollTimer = setTimeout(() => {
      pollTimer = 0;
      if (!alive()) return;
      void refreshRun({ quiet: true });
    }, 2000);
    pollTimer?.unref?.();
  }

  async function refreshRun({ quiet = false } = {}) {
    const id = chatId;
    const ticket = ++loadTicket;
    if (!id) {
      run = null;
      paintRun();
      return;
    }
    try {
      const current = await request(`/api/rooms/${encodeURIComponent(id)}/persistent`);
      if (ticket !== loadTicket) return;
      run = current || null;
    } catch (error) {
      if (ticket !== loadTicket) return;
      if (!quiet) showError("settings-error", error);
    }
    paintRun();
    schedulePoll();
  }

  // Ядро может само поставить цикл на паузу (лимит, новое сообщение, отключение агента),
  // поэтому пока цикл активен, строка статуса обновляется опросом.
  async function stopRun() {
    const id = chatId;
    if (!id || !run) return;
    stop.disabled = true;
    showError("settings-error", null);
    done.textContent = "";
    try {
      const stoppedRun = await request(`/api/rooms/${encodeURIComponent(id)}/persistent/stop`, "POST");
      if (id !== chatId) return;
      run = stoppedRun;
      done.textContent = tr("Цикл остановлен, его раунд в очереди снят.");
    } catch (error) {
      if (id !== chatId) return;
      showError("settings-error", error);
    }
    paintRun();
    schedulePoll();
  }

  enable.addEventListener("change", async () => {
    enable.disabled = true;
    showError("settings-error", null);
    done.textContent = "";
    try {
      await saveCoreSettings({ persistent_mode_enabled: enable.checked });
      done.textContent = enable.checked
        ? tr("Функция включена. Теперь цикл можно запустить.")
        : tr("Функция выключена. Активные циклы приостановлены, их раунды в очереди сняты.");
    } catch (error) {
      enable.checked = !enable.checked;
      showError("settings-error", error);
    } finally {
      enable.disabled = false;
    }
    void refreshRun({ quiet: true });
  });

  chatSelect.addEventListener("change", () => {
    chatId = chatSelect.value;
    run = null;
    done.textContent = "";
    showError("settings-error", null);
    const agent = persistentPickAgent(providers, roomById.get(chatId));
    if (agent) agentSelect.value = agent;
    paintRun();
    void refreshRun();
  });

  page.append(
    bbCard(tr("Непрерывная работа"),
      bbRow(tr("Разрешить непрерывную работу"),
        tr("Экспериментальная функция для обычных чатов. Пока выключена, ядро отклоняет запуск и ставит активные циклы на паузу."),
        enable),
      bbRow(tr("Чат"),
        chats.length
          ? tr("Цикл идёт в выбранном чате: после каждого хода агент получает следующий раунд с той же целью.")
          : tr("Нет подходящих чатов: создайте обычный неархивный чат без сценария."),
        chatSelect),
      bbRow(tr("Агент"), tr("Кто получает раунды. Сменить агента во время запуска нельзя — остановите цикл и запустите заново."), agentSelect)),
    bbCard(tr("Текущий запуск"), runRow, report));

  settingsForm(page, [
    settingsField(tr("Цель работы"), objective),
    settingsField(tr("Очередь следующих целей"), queue),
    settingsField(tr("Бюджет токенов на весь запуск"), budget),
    settingsField(tr("Максимум раундов (1–500)"), rounds),
    settingsField(tr("Максимум минут (1–1440)"), minutes),
    node("p", "settings-note", tr("Лимиты общие для всех целей. Расход проверяется между раундами и может превысить бюджет за один ход. При отсутствии точных данных используется оценка."))
  ], tr("Запустить"), async () => {
    done.textContent = "";
    showError("settings-error", null);
    const goal = objective.value.trim();
    if (!goal) throw new Error(tr("Опишите цель работы."));
    if (persistentByteLength(goal) > 16000) throw new Error(tr("Цель — не больше 16 000 байт."));
    const maxRounds = Number(rounds.value);
    const maxMinutes = Number(minutes.value);
    if (!Number.isInteger(maxRounds) || maxRounds < 1 || maxRounds > 500) throw new Error(tr("Число раундов — от 1 до 500."));
    if (!Number.isInteger(maxMinutes) || maxMinutes < 1 || maxMinutes > 1440) throw new Error(tr("Время — от 1 до 1440 минут."));
    if (!chatId) throw new Error(tr("Нет подходящего чата: создайте обычный неархивный чат."));
    if (!agentSelect.value) throw new Error(tr("Выберите агента."));
    const maxTokens=Number(budget.value||0);
    if(budget.value&&(!Number.isInteger(maxTokens)||maxTokens<1||maxTokens>1e9))throw Error(tr("Бюджет — от 1 до 1 000 000 000 токенов."));
    const goals=(queue.value||"").split(/\r?\n/).map(s=>s.trim()).filter(Boolean);
    const started = await request(`/api/rooms/${encodeURIComponent(chatId)}/persistent`, "POST", {
      objective: goal,
      agent: agentSelect.value,
      max_rounds: maxRounds,
      ...(maxTokens?{max_tokens:maxTokens}:{}),
      ...(goals.length?{queue:goals}:{}),
      max_minutes: maxMinutes
    });
    run = started;
    done.textContent = tr("Цикл запущен. Первый раунд появится в выбранном чате.");
    paintRun();
    schedulePoll();
    return false;
  });

  page.append(done,
    node("p", "settings-note", tr("Завершение объявляет сам агент: перед выводом, что цель достигнута, проверьте результат и файлы.")),
    node("p", "settings-note", tr("После перезапуска цикл остаётся на паузе. Нажмите «Продолжить» после проверки состояния. Новое сообщение пользователя или вопрос агента тоже останавливают цикл.")));

  paintRun();
  await refreshRun({ quiet: true });
}
