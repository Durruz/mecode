"use strict";
// Раздел «Оптимизация контекста»: всё, от чего зависит размер запросов и расход лимита, сразу для всех агентов.
// Числа в описаниях взяты из живых замеров 31.12.2026: Claude Code 2.1.356 и Codex 0.180.
window.contextSettings = (() => {
  const agents = {claude: "Claude Code", codex: "Codex"};
  const call = op => settingInvoke("context_request", {op});
  const short = new Intl.NumberFormat(uiLocale, {notation: "compact", maximumFractionDigits: 1});
  const rows = {
    claude: [
      ["claude_short_skills", tr("Короткий список навыков"), tr("Claude видит названия всех навыков, а описания только у самых нужных. В замере запрос стал короче на 4,9 тыс. токенов, нужный навык Claude выбирал так же.")],
      ["claude_disable_subagents", tr("Отключить субагентов провайдера"), tr("Claude Code делает всю работу сам, без помощников. Запрос короче примерно на 2,6 тыс. токенов.")],
      ["claude_disable_memory", tr("Отключить память Claude Code"), tr("Claude Code не читает и не пишет собственную автопамять в чатах Mecode. Запрос короче примерно на 900 токенов.")],
      ["claude_disable_1m", tr("Отключить контекст 1M"), tr("Окно 200 тыс. токенов вместо миллиона: сжатие начнётся раньше. Описания навыков тоже сокращаются, запрос короче на 4,9 тыс. токенов.")],
      ["claude_disable_workflow", tr("Отключить инструмент Workflow"), tr("Запрос короче примерно на 2 тыс. токенов. На тарифе Pro инструмент и так выключен, пока вы не включили его в самом Claude Code.")]
    ],
    codex: [
      ["codex_disable_subagents", tr("Отключить субагентов провайдера"), tr("Codex делает всю работу сам, без помощников. Запрос короче примерно на 1,4 тыс. токенов.")],
      ["codex_memories", tr("Память Codex"), tr("Codex вспоминает прошлые чаты Mecode и создаёт новые записи. Запрос длиннее примерно на 1,3 тыс. токенов.")]
    ]
  };
  // От этих настроек зависит размер самого запроса: после их смены прежний замер устарел.
  const shape = {
    claude: ["claude_disable_memory", "claude_disable_subagents", "claude_disable_workflow", "claude_disable_1m", "claude_short_skills", "claude_chrome", "claude_mecode_servers_only"],
    codex: ["codex_memories", "codex_disable_subagents"]
  };
  const saved = {
    get all() { try { return JSON.parse(localStorage.getItem("mecode.context.measured")) || {}; } catch { return {}; } },
    put(agent, value) { localStorage.setItem("mecode.context.measured", JSON.stringify({...this.all, [agent]: value})); }
  };
  const stamp = (agent, options) => shape[agent].map(key => Number(Boolean(options[key]))).join("");

  // Переключатель, который сам сохраняет свою настройку. Им же пользуются страницы провайдеров.
  function toggle(options, [key, title, description]) {
    const input = node("input", "bb-switch");
    input.type = "checkbox";
    input.setAttribute("role", "switch");
    input.setAttribute("aria-label", title);
    input.dataset.option = key;
    input.checked = Boolean(options[key]);
    input.addEventListener("change", () => save(options, key, input.checked, input, () => { input.checked = !input.checked; }));
    return bbRow(title, description, input);
  }
  function choice(options, key, title, description, choices) {
    const known = choices.some(([value]) => value === String(options[key] ?? ""));
    const select = settingsSelect(known ? choices : [...choices, [String(options[key]), String(options[key])]], String(options[key] ?? ""));
    select.className = "bb-select";
    select.dataset.option = key;
    select.setAttribute("aria-label", title);
    const number = typeof options[key] === "number";
    select.addEventListener("change", () => {
      const before = String(options[key] ?? "");
      return save(options, key, number ? Number(select.value) : select.value, select, () => { select.value = before; });
    });
    return bbRow(title, description, select);
  }
  async function save(options, key, value, control, undo) {
    control.disabled = true;
    try {
      await saveCoreSettings({provider_options: {[key]: value}});
      options[key] = value;
      showError("settings-error", null);
    } catch (error) {
      undo();
      showError("settings-error", error);
    } finally {
      control.disabled = false;
      control.dispatchEvent(new Event("context-saved", {bubbles: true}));
    }
  }

  // Размер одного запроса: полоска «заводские настройки» против полоски «сейчас».
  function measureRow(agent, options) {
    const run = settingsButton(tr("Измерить"), measure, "bb-button");
    const row = bbRow(agents[agent], " ", run), text = row.querySelector("small"), bars = node("div", "ctx-bars");
    row.dataset.agent = agent;
    text.setAttribute("role", "status");
    text.before(bars);
    function paint() {
      const last = saved.all[agent];
      bars.replaceChildren();
      run.textContent = last ? tr("Измерить снова") : tr("Измерить");
      if (!last) {
        text.textContent = tr("Покажет, сколько токенов занимает запрос без вашего текста: инструкции, инструменты и навыки. Уйдёт до шести коротких запросов к самой лёгкой модели.");
        return;
      }
      const percent = Math.round(100 * (last.before - last.after) / last.before), most = Math.max(last.before, last.after);
      for (const [name, value, kind] of last.same ? [[tr("Сейчас"), last.after, "now"]] : [[tr("Заводские"), last.before, "was"], [tr("Сейчас"), last.after, "now"]]) {
        const line = node("div", "ctx-bar"), track = node("i");
        track.style.setProperty("--part", 100 * value / most + "%");
        line.dataset.kind = kind;
        line.append(node("span", "", name), track, node("b", "", short.format(value)));
        bars.append(line);
      }
      const result = last.same ? tr("Настройки заводские, сравнивать пока не с чем.")
        : percent > 0 ? tr`Каждый запрос короче на ${percent}%.` : percent < 0 ? tr`Каждый запрос длиннее на ${-percent}%.` : tr("Размер запроса не изменился.");
      const when = new Date(last.at).toLocaleString(uiLocale, {day: "numeric", month: "long", hour: "2-digit", minute: "2-digit"});
      text.textContent = [result, tr`Три прогона на ${last.model}, ${when}.`, last.stamp !== stamp(agent, options) && tr("С тех пор настройки изменились.")].filter(Boolean).join(" ");
    }
    async function measure() {
      run.disabled = true;
      text.textContent = tr("Измеряю: три прогона, около 15 секунд…");
      const at = stamp(agent, options);
      try {
        saved.put(agent, {...await call({action: "measure", agent}), at: Date.now(), stamp: at});
        paint();
      } catch (error) {
        paint();
        text.textContent = errorText(error);
      } finally { run.disabled = false; }
    }
    row.paint = paint;
    paint();
    return row;
  }

  function savingsCard() {
    const list = node("div", "ctx-saved"), periods = [tr("Сегодня"), tr("За 7 дней"), tr("За 30 дней")];
    list.setAttribute("role", "table");
    list.setAttribute("aria-label", tr("Сэкономленные токены"));
    const line = (cells, role) => {
      const row = node("div");
      row.setAttribute("role", "row");
      row.append(...cells.map((cell, i) => {
        const box = node("span", "", cell);
        box.setAttribute("role", role || (i ? "cell" : "rowheader"));
        return box;
      }));
      return row;
    };
    const note = node("small", "ctx-note", tr("Mecode не повторяет инструкции и заметки, которые агент уже знает, и сокращает длинные ответы других агентов. Текст пересчитан в токены: у Claude это 2,5 символа, у Codex 3,9."));
    list.append(line(["", ...periods], "columnheader"));
    void call({action: "savings"}).then(values => {
      for (const agent of ["claude", "codex"]) {
        const row = line([agents[agent], ...values[agent].map(([turns, spared]) => turns ? short.format(spared) : "—")]);
        values[agent].forEach(([turns, spared, sent], i) => {
          row.children[i + 1].title = tr`${periods[i]}: ответов ${turns}, отправлено ${short.format(sent)}, сэкономлено ${short.format(spared)} токенов`;
        });
        list.append(row);
      }
    }).catch(error => { note.textContent = errorText(error); });
    const body = node("div");
    body.append(list, note);
    return bbCard(tr("Сэкономил Mecode, токенов"), body);
  }

  // CLAUDE.md и AGENTS.md уходят в каждом запросе. О длинных лучше знать заранее.
  async function filesCard(slot) {
    if (!activeId || !rooms.has(activeId)) return;
    const report = await call({action: "files", id: activeId}).catch(() => null);
    if (!report || !slot.isConnected) return;
    const found = Object.keys(agents).filter(agent => report[agent].files.length).map(agent => {
      const {files, tokens, long} = report[agent];
      const names = files.map(file => `${file.path.split(/[\\/]/).at(-1)} · ${short.format(file.tokens)}`).join(", ");
      const row = bbRow(agents[agent], names, node("strong", "ctx-tokens", tr`${short.format(tokens)} ток.`));
      row.title = files.map(file => file.path).join("\n");
      row.classList.toggle("is-long", long);
      if (long) row.querySelector(".bb-row-text").append(node("small", "ctx-long", tr("Это много: файлы уходят агенту в каждом запросе. Оставьте в них то, что нужно всегда, а подробности вынесите в отдельные документы и дайте на них ссылку.")));
      return row;
    });
    if (found.length) slot.replaceChildren(bbCard(tr`Инструкции проекта «${workspaceName(rooms.get(activeId).workspace)}»`, ...found));
  }

  function sharedCard(options, policy) {
    const budget = [...new Set([0, 1000, 2000, 4000, 8000, 16000, 32000, options.handoff_chars ?? 4000])].sort((a, b) => a - b)
      .map(n => [String(n), n ? tr`${contextCount.format(n)} симв.` : tr("Полный текст")]);
    options.handoff_chars ??= 4000;
    const handoff = choice(options, "handoff_chars", tr("Ответы других агентов"), tr("Лимит цитат на ход для всех агентов. Длинные ответы для Codex и Claude сохраняются во вложениях чата. Ваши сообщения не сокращаются."), budget);
    handoff.querySelector("select").id = "handoff-budget";
    const steps = [...new Set([50, 65, 75, 80, 85, 90, 95, policy.auto_percent].filter(Boolean))].sort((a, b) => a - b);
    const auto = settingsSelect([["off", tr("Выключено")], ...steps.map(v => [String(v), tr`${v}% окна`])], policy.safety_gate && policy.auto_percent ? String(policy.auto_percent) : "off");
    auto.id = "cp-threshold";
    auto.className = "bb-select";
    let kept = auto.value;
    auto.onchange = async () => {
      auto.disabled = true;
      try {
        const next = {...policy, safety_gate: auto.value !== "off", auto_percent: auto.value === "off" ? null : Number(auto.value)};
        await saveCoreSettings({context_compaction: next});
        Object.assign(policy, next);
        kept = auto.value;
      } catch (error) { auto.value = kept; showError("settings-error", error); }
      finally { auto.disabled = false; }
    };
    return bbCard(tr("Для всех агентов"), handoff,
      bbRow(tr("Автосжатие во всех чатах"), tr("При заполнении окна Mecode сохранит сводку. Значок булавки у сообщения сохранит его текст. Полная история останется в чате."), auto));
  }

  function controlCards(options, policy) {
    const helper = choice(options, "claude_subagent_model", tr("Модель субагентов"),
      tr("Кому Claude поручает поиск и чтение файлов. В замере Sonnet с субагентом на Haiku справился так же полно, а задача стоила в 2,3 раза меньше."),
      [["", tr("Как у главного агента")], ["haiku", "Haiku"], ["sonnet", "Sonnet"]]);
    return [sharedCard(options, policy),
      bbCard("Claude Code", claudeCompactRow(options), toggle(options, rows.claude[0]), helper, ...rows.claude.slice(1).map(row => toggle(options, row))),
      bbCard("Codex", window.codexPrompt.modeRow(options), ...rows.codex.map(row => toggle(options, row)), window.codexPrompt.previewRow())];
  }
  async function render(page) {
    const config = await request("/api/settings");
    if (!page.isConnected) return;
    const options = {...config.provider_options}, policy = {...config.context_compaction};
    const root = node("div", "ctx-page"), controls = node("div", "ctx-page"), files = node("div", "ctx-slot");
    const sizes = Object.keys(agents).map(agent => measureRow(agent, options));
    const repaint = () => sizes.forEach(row => row.paint());
    controls.append(...controlCards(options, policy));
    // Профиль меняет несколько настроек сразу: показываем их новые значения.
    const profiles = window.mecodeStudio.profilesCard(async () => {
      const fresh = await request("/api/settings");
      Object.assign(options, fresh.provider_options);
      Object.assign(policy, fresh.context_compaction);
      controls.replaceChildren(...controlCards(options, policy));
      repaint();
    });
    root.addEventListener("context-saved", repaint);
    root.append(bbCard(tr("Сколько занимает один запрос"), ...sizes), savingsCard(), files, profiles, controls);
    page.append(root);
    await filesCard(files);
  }
  return {render, toggle};
})();
