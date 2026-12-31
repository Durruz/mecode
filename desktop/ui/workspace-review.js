"use strict";

// Вкладка «Изменения»: итог последнего запуска, правки файлов, замечания и решение человека.
// Замечания и их отправку агенту ведёт приложение (run_review.rs), здесь только показ и нажатия.

// Недописанное замечание переживает смену файла, чата и вкладки. До 0.15.2 так лежали и сами замечания к файлам.
const workspaceReviewNotes = textDrafts("mecode.review.note.v1.");
const workspaceReviewPaths = new Map();

function reviewRunStatus(run) {
  if (!run) return tr("Запусков ещё не было");
  return {running: tr("Агент работает"), ok: tr("Последний запуск прошёл успешно"), failed: tr("Последний запуск закончился ошибкой"),
    canceled: tr("Последний запуск остановлен")}[run.status] || tr("Последний запуск прерван");
}
// О каком месте замечание: к строке, к файлу, к шагу плана или ко всей работе.
function reviewPlace(note) {
  if (note.target.startsWith("step:")) return tr`Шаг плана ${note.target.slice(5)}`;
  if (!note.target.startsWith("file:")) return tr("Общее");
  const [, path, line] = /^file:(.*?)(?::(\d+))?$/.exec(note.target);
  return note.line ? tr`${note.target.slice(5)}, строка ${note.line}` : line ? tr`${path}, около строки ${line}` : path;
}

function forgetReviewNotes(roomId) {
  const prefix = JSON.stringify([roomId]).slice(0, -1) + ",";
  for (const key of workspaceReviewNotes.keys()) {
    if (key?.startsWith(prefix)) workspaceReviewNotes.delete(key);
  }
}

function renderWorkspaceReview(container, roomId) {
  const workspace = rooms.get(roomId)?.workspace;
  const roomKey = JSON.stringify([roomId, workspace]);
  const notePrefix = roomKey + "/";
  if (container.firstElementChild?.dataset.reviewRoom === roomKey) return container.firstElementChild.sync();
  const root = node("section", "workspace-review");
  root.dataset.reviewRoom = roomKey;
  root.setAttribute("aria-label", tr("Изменения"));
  container.replaceChildren(root);
  const status = (text) => {
    const message = node("p", "wr-status", text);
    message.setAttribute("role", "status");
    return message;
  };
  if (!workspace) {
    root.sync = () => {};
    root.append(status(tr("Выберите чат с рабочей папкой для ревью.")));
    return;
  }

  const outcome = node("div", "wr-run");
  const toolbar = node("div", "wr-bar");
  const branch = node("span", "wr-branch");
  const scope = node("select", "wr-scope");
  scope.setAttribute("aria-label", tr("Набор изменений"));
  scope.hidden = true;
  const commitButton = workspaceButton(tr("Коммит…"), openCommit, "wr-tool");
  commitButton.title = tr("Сохранить правки в Git и отправить ветку");
  const refresh = workspaceButton("", () => { void load(); void loadRun(); }, "wr-tool");
  refresh.title = tr("Обновить изменения");
  refresh.setAttribute("aria-label", refresh.title);
  refresh.append(inspectorGlyph("reload"));
  const body = node("div", "wr-body"), panel = node("div", "wr-panel");
  toolbar.append(inspectorGlyph("changes"), branch, scope, commitButton, refresh);
  root.append(outcome, toolbar, body, panel);
  function openCommit() {
    setPanelVisibility($("inspector"), true, commitButton);
    selectPanel("changes");
  }

  // ---- Итог последнего запуска: тесты и команды, ошибки, время. План раскрывается по нажатию.
  const here = () => root.isConnected && activeId === roomId && rooms.get(roomId)?.workspace === workspace;
  const runId = () => context?.run?.id || null;
  let context = null, contextTicket = 0, planOpen = false, selected = null, onNotes = () => {};
  async function loadRun() {
    const ticket = ++contextTicket;
    try {
      const next = await settingInvoke("run_review_context", {roomId});
      if (ticket !== contextTicket || !here()) return;
      context = next;
      if (await adoptDrafts()) return loadRun();
      paintRun();
      paintPanel();
      onNotes();
    } catch (error) {
      if (ticket === contextTicket && here()) outcome.replaceChildren(status(errorText(error)));
    }
  }
  function paintRun() {
    const {run, commands, steps, hasPlan} = context, live = Boolean(rooms.get(roomId)?.busy?.length);
    outcome.dataset.status = live ? "running" : run?.status || "idle";
    const line = node("div", "wr-run-line"), checks = commands.filter(command => command.check), failed = commands.filter(command => command.failed).length;
    line.append(node("i", "wr-run-dot"), node("strong", "", live ? tr("Агент работает") : reviewRunStatus(run)));
    const facts = [run && (names[run.agent] || run.agent), run?.duration_ms != null && formatElapsed(run.duration_ms),
      commands.length && `${commands.length} ${tr.count(commands.length, "команда|команды|команд")}`, failed && `${failed} ${tr.count(failed, "ошибка|ошибки|ошибок")}`].filter(Boolean);
    if (facts.length) line.append(node("span", "wr-run-facts", facts.join(" · ")));
    if (steps.length) {
      const plan = workspaceButton(tr`План · ${steps.length}`, () => { planOpen = !planOpen; paintRun(); outcome.querySelector(".wr-plan-toggle").focus(); }, "wr-tool wr-plan-toggle");
      plan.setAttribute("aria-expanded", String(planOpen));
      line.append(plan);
    }
    outcome.replaceChildren(line);
    // Проверки важнее остальных команд: по ним судят, можно ли принимать.
    const shown = [...new Map([...checks, ...commands.filter(command => command.failed && !command.check)].map(command => [command.text, command])).values()];
    if (shown.length) {
      const list = node("ul", "wr-checks");
      for (const command of shown.slice(-6)) {
        const item = node("li", command.failed ? "is-failed" : "", activityPreview(command.text).text);
        item.title = activityRaw(command.text);
        list.append(item);
      }
      outcome.append(list);
    } else if (run && !live) outcome.append(node("p", "wr-run-note", tr("Тесты и сборку в этом запуске не запускали.")));
    if (run?.error) outcome.append(node("p", "wr-run-error", trCore(run.error)));
    if (planOpen && steps.length) {
      const list = node("ol", "wr-plan");
      for (const step of steps) list.append(node("li", step.verification ? "is-check" : "", step.text));
      outcome.append(list);
    } else if (hasPlan && !steps.length) outcome.append(node("p", "wr-run-note", tr("В ответе нет шагов плана.")));
  }

  // ---- Замечания и решение
  // Раньше эта вкладка держала замечания к файлам у себя. Переносим их к остальным.
  async function adoptDrafts() {
    const old = [...workspaceReviewNotes.keys()].filter(key => key?.startsWith(notePrefix) && key !== notePrefix);
    let moved = false;
    for (const key of old) {
      const text = workspaceReviewNotes.get(key)?.trim();
      // Не перенеслось — остаётся на прежнем месте, вкладка из-за него не ломается.
      try { if (text) await saveNote("file:" + key.slice(notePrefix.length), text); } catch { continue; }
      workspaceReviewNotes.delete(key);
      moved = true;
    }
    return moved;
  }
  function saveNote(target, text, extra = {}) {
    return settingInvoke("run_review_note", {roomId, runId: runId(), note: {id: crypto.randomUUID(), target, text: text.slice(0, 4000), plan_version: context?.planVersion || "",
      diff_version: "", created_at: new Date().toISOString(), resolved: false, ...extra}});
  }
  const list = node("ul", "wr-notes"), compose = node("div", "wr-footer"), decide = node("div", "wr-decide");
  const target = node("select", "wr-target"), note = node("textarea", "wr-note"), feedback = status("");
  target.setAttribute("aria-label", tr("К чему относится замечание"));
  note.rows = 1;
  note.placeholder = tr("Замечание: что исправить?");
  note.setAttribute("aria-label", tr("Текст замечания"));
  const add = workspaceButton(tr("Добавить"), addNote, "wr-add");
  add.title = tr("Добавить замечание (Ctrl+Enter)");
  add.setAttribute("aria-keyshortcuts", "Control+Enter");
  compose.append(target, note, add);
  const request = workspaceButton(tr("Запросить правки"), () => attempt(requestChanges), "wr-request"), accept = workspaceButton(tr("Принять"), () => attempt(() => setDecision("accepted")), "wr-accept");
  decide.append(feedback, request, accept);
  panel.append(list, compose, decide);
  let line = null; // строка, к которой пишут замечание
  feedback.hidden = true;
  note.value = workspaceReviewNotes.get(notePrefix) || "";
  function say(text) { feedback.textContent = text; feedback.hidden = !text; }
  async function attempt(run) {
    request.disabled = accept.disabled = true;
    try { await run(); } catch (error) { say(errorText(error)); }
    finally { request.disabled = accept.disabled = false; paintDecision(); }
  }
  function paintTargets() {
    const before = target.value;
    target.replaceChildren();
    if (line) addOption(target, "line", tr`К строке ${line.at}`);
    if (selected) addOption(target, "file", tr`К файлу ${selected.path.split("/").at(-1)}`);
    addOption(target, "overall", tr("Общее"));
    for (const [index, step] of (context?.steps || []).entries()) addOption(target, `step:${index + 1}`, tr`Шаг ${index + 1}: ${step.text.slice(0, 60)}`);
    target.value = line ? "line" : [...target.options].some(option => option.value === before) && before !== "line" ? before : selected ? "file" : "overall";
  }
  function paintPanel() {
    const open = context.notes, sent = context.sent;
    list.replaceChildren(...open.map(item => noteRow(item)));
    if (sent.length) {
      const fold = node("details", "wr-sent"), box = node("ul", "wr-notes");
      fold.append(node("summary", "", tr`Уже отправлены агенту · ${sent.length}`), box);
      box.append(...sent.slice().reverse().map(item => noteRow(item, true)));
      const row = node("li", "wr-sent-row");
      row.append(fold);
      list.append(row);
    }
    list.hidden = !open.length && !sent.length;
    paintTargets();
    paintDecision();
    syncAdd();
  }
  function noteRow(item, sent = false) {
    const row = node("li", "wr-note-row"), place = node("strong", "", reviewPlace(item));
    if (item.quote) place.title = item.quote;
    row.append(place, node("span", "", item.text));
    if (!sent) {
      const remove = workspaceButton("", () => attempt(async () => { await settingInvoke("run_review_note_remove", {roomId, id: item.id}); await loadRun(); }), "wr-tool wr-note-remove");
      remove.title = tr("Удалить замечание");
      remove.setAttribute("aria-label", `${remove.title}: ${reviewPlace(item)}`);
      remove.append(icon("close", 12));
      row.append(remove);
    }
    return row;
  }
  function paintDecision() {
    const open = context?.notes.length || 0, accepted = context?.decision === "accepted";
    setLabel(request, open ? tr`Запросить правки · ${open}` : tr("Запросить правки"));
    request.title = open ? tr("Отправить агенту все замечания") : tr("Сначала добавьте замечание");
    accept.setAttribute("aria-pressed", String(accepted));
    setLabel(accept, accepted ? tr("Принято") : tr("Принять"));
    accept.title = accepted ? tr("Снять отметку") : tr("Отметить, что правки вас устраивают. В Git ничего не отправляется.");
  }
  async function setDecision(value) {
    const next = context?.decision === value ? null : value;
    await settingInvoke("run_review_decide", {roomId, runId: runId(), decision: next});
    await loadRun();
    say(next ? tr("Принято. Правки можно сохранить кнопкой «Коммит…» сверху.") : "");
  }
  async function requestChanges() {
    if (note.value.trim()) await addNote();
    if (!context?.notes.length) {
      say(tr("Сначала добавьте замечание: к строке, к файлу или общее."));
      note.focus();
      return;
    }
    const sent = await settingInvoke("run_review_request", {roomId, runId: runId()});
    await loadRun();
    say(tr`${sent.agent} получил замечания: ${sent.count}. Новые правки появятся здесь.`);
  }
  async function addNote() {
    const text = note.value.trim();
    if (!text) return;
    add.disabled = true;
    try {
      const kind = target.value;
      await saveNote(kind === "line" || kind === "file" ? "file:" + (kind === "line" ? line.path : selected.path) : kind, text, kind === "line" ? {line: line.at, quote: line.text} : {});
      note.value = "";
      workspaceReviewNotes.delete(notePrefix);
      line = null;
      say("");
      await loadRun();
    } catch (error) { say(errorText(error)); }
    syncAdd();
  }
  function syncAdd() { add.disabled = !note.value.trim(); }
  // Первый знак строки ставит Git: плюс, минус или пробел.
  const lineText = text => text.slice(1, 201);
  function pickLine(at, text) {
    line = {at, text: lineText(text), path: selected.path};
    paintTargets();
    note.focus();
  }
  note.oninput = () => {
    if (note.value) workspaceReviewNotes.set(notePrefix, note.value); else workspaceReviewNotes.delete(notePrefix);
    say("");
    syncAdd();
  };
  note.onkeydown = event => {
    if (event.ctrlKey && event.key === "Enter" && !event.isComposing) {
      event.preventDefault();
      void addNote();
    }
  };
  target.onchange = () => { if (target.value !== "line") line = null; };
  syncAdd();

  // Агент закончил — показываем свежие правки сами.
  let wasBusy = Boolean(rooms.get(roomId)?.busy?.length);
  root.sync = () => {
    const busy = Boolean(rooms.get(roomId)?.busy?.length);
    if (busy === wasBusy) return;
    wasBusy = busy;
    void loadRun();
    if (!busy) void load();
  };

  let generation = 0;
  let overview;
  const current = (id) => generation === id && root.isConnected && activeId === roomId
    && rooms.get(roomId)?.workspace === workspace;

  async function load() {
    const id = ++generation;
    refresh.disabled = true;
    scope.hidden = true;
    branch.textContent = branch.title = "Git";
    body.replaceChildren(status(tr("Читаем изменения…")));
    try {
      overview = await settingInvoke("workspace_git_overview", {roomId, base: basesByRoom.get(roomId)});
      if (!current(id)) return;
      if (!overview.repository || !overview.working || (overview.message && !overview.head && !overview.working.count)) {
        body.replaceChildren(status(trCore(overview.message) || tr("Для сравнения файлов откройте папку с репозиторием Git.")));
        commitButton.hidden = true;
        return;
      }
      branch.textContent = overview.branch || overview.head?.slice(0, 8) || "Git";
      branch.title = branch.textContent;
      // The inspector uses "all" even without a comparison branch.
      const previous = reviewScopes.get(roomId);
      scope.replaceChildren();
      addOption(scope, "working", tr("Рабочая копия"));
      addOption(scope, "all", tr("Все изменения"));
      if (overview.comparison) addOption(scope, "committed", tr("Изменения в коммитах"));
      for (const commit of overview.commits) addOption(scope, commit.id, `${commit.short} · ${commit.subject}`);
      scope.value = previous || "";
      if (!scope.value) scope.value = overview.working.count || !overview.comparison ? "working" : "all";
      scope.hidden = false;
      void selectScope();
    } catch (error) {
      if (current(id)) body.replaceChildren(status(errorText(error)));
    } finally {
      refresh.disabled = false;
    }
  }

  async function selectScope() {
    const id = ++generation;
    const key = scope.value;
    reviewScopes.set(roomId, key);
    const includeWorking = key === "working" || key === "all";
    const commit = !includeWorking && key !== "committed";
    const revision = commit ? key : key === "working" ? null : overview.comparison;
    const scopeKey = JSON.stringify([roomKey, key]);
    scope.title = scope.selectedOptions[0].textContent;
    let group = key === "all" ? overview.all || overview.working : overview[key];
    if (commit) {
      body.replaceChildren(status(tr("Читаем коммит…")));
      try {
        group = await settingInvoke("workspace_git_commit", {roomId, revision});
      } catch (error) {
        if (current(id)) body.replaceChildren(status(errorText(error)));
        return;
      }
      if (!current(id)) return;
    }
    if (!group?.files.length) {
      selected = null;
      paintTargets();
      const empty = key === "working" ? tr("В рабочей копии нет изменений.") : tr("В этом сравнении нет изменений.");
      const another = overview.commits.length || overview.all?.count || overview.working.count || overview.committed?.count;
      body.replaceChildren(status(trCore(overview.message) || (another ? empty + tr(" Выберите другой набор в списке сверху.") : empty)));
      return;
    }

    // Share versioned checkmarks with the standard Changes inspector.
    const fileKey = file => JSON.stringify([roomId, key, file.path]);
    const version = file => JSON.stringify([revision, includeWorking ? overview.head : null,
      file.status, file.lines, file.version, overview.head]);
    const reviewed = file => viewedChanges.get(fileKey(file)) === version(file);
    const files = node("div", "wr-files");
    const heading = node("div", "wr-heading");
    const count = group.truncated ? tr`${group.files.length} из ${group.count}` : group.count;
    heading.append(node("strong", "", tr`Файлы · ${count}`), changeNumbers(group.lines));
    const tree = node("nav", "wr-tree");
    tree.setAttribute("aria-label", tr("Изменённые файлы"));
    files.append(heading, tree);
    const code = node("div", "wr-code");
    const fileBar = node("div", "wr-bar");
    const picker = node("select", "wr-picker");
    picker.setAttribute("aria-label", tr("Изменённый файл"));
    const path = node("strong", "wr-path");
    const wrap = workspaceButton(tr("Перенос"), () => {
      reviewDisplay.wrap = diff.classList.toggle("review-wrap");
      wrap.setAttribute("aria-pressed", String(reviewDisplay.wrap));
      try { localStorage.setItem("mecode.review.display", JSON.stringify(reviewDisplay)); }
      catch {
        say(tr("Настройка сохранена до закрытия приложения."));
      }
    }, "wr-tool");
    wrap.setAttribute("aria-pressed", String(reviewDisplay.wrap));
    wrap.title = tr("Перенос длинных строк");
    const seen = workspaceButton("", markViewed, "wr-tool wr-seen");
    seen.append(inspectorGlyph("accept"), node("span", "", tr("Просмотрено")));
    seen.setAttribute("aria-label", tr("Просмотрено"));
    fileBar.append(path, picker, wrap, seen);
    const diff = node("div", "wr-diff");
    diff.classList.toggle("review-wrap", reviewDisplay.wrap);
    diff.classList.toggle("review-hide-numbers", !reviewDisplay.numbers);
    diff.classList.toggle("review-hide-context", !reviewDisplay.context);
    diff.tabIndex = 0;
    diff.setAttribute("role", "region");
    code.append(fileBar, diff);
    body.replaceChildren(files, code);

    let requestId = 0;
    // У строк и файлов с замечаниями стоит метка.
    onNotes = () => {
      const notes = context?.notes || [];
      for (const [file, button] of buttons) button.classList.toggle("has-notes", notes.some(item => item.target === "file:" + file.path || item.target.startsWith(`file:${file.path}:`)));
      // Удалённая и новая строка бывают с одним номером: различает их текст.
      const lines = new Map(notes.filter(item => selected && item.line && item.target === "file:" + selected.path).map(item => [item.line + "\n" + (item.quote || ""), item.text]));
      for (const row of diff.querySelectorAll("[data-line]")) {
        const text = lines.get(row.dataset.line + "\n" + lineText(row.querySelector(".review-code").textContent));
        row.classList.toggle("has-note", Boolean(text));
        if (text) row.title = text; else row.removeAttribute("title");
      }
    };
    const buttons = new Map();
    const folders = new Map();
    for (const file of group.files) {
      const slash = file.path.lastIndexOf("/");
      const dir = file.path.slice(0, slash + 1);
      if (dir && !folders.has(dir)) {
        const folder = node("details");
        const title = node("summary", "", dir.slice(0, -1));
        title.title = dir;
        folder.open = true;
        folder.append(title);
        tree.append(folder);
        folders.set(dir, folder);
      }
      const button = workspaceButton("", () => selectFile(file), "wr-file");
      const state = node("span", "wr-file-status", gitChangeName(file.status));
      state.dataset.kind = state.textContent;
      state.setAttribute("aria-hidden", "true");
      button.append(state, inspectorGlyph("accept"), node("span", "wr-name", file.path.slice(slash + 1)), changeNumbers(file.lines));
      buttons.set(file, button);
      (folders.get(dir) || tree).append(button);
      addOption(picker, file.path, file.path);
      updateMark(file, picker.lastElementChild);
    }
    if (group.truncated) tree.append(status(tr("Список файлов показан частично.")));

    function updateMark(file, option) {
      const entry = buttons.get(file);
      const checked = reviewed(file);
      const label = file.path + (checked ? tr(" · просмотрено") : "");
      entry.classList.toggle("is-viewed", checked);
      entry.title = label + " · " + gitChangeName(file.status);
      entry.setAttribute("aria-label", label);
      option.textContent = label;
    }

    function updateSeenButton() {
      const checked = reviewed(selected);
      seen.setAttribute("aria-pressed", String(checked));
      seen.title = checked ? tr("Снять отметку о просмотре") : tr("Отметить файл как просмотренный");
    }

    async function selectFile(file) {
      const ticket = ++requestId;
      buttons.get(selected)?.removeAttribute("aria-current");
      selected = file;
      workspaceReviewPaths.set(scopeKey, file.path);
      const entry = buttons.get(file);
      entry.setAttribute("aria-current", "true");
      entry.scrollIntoView({block: "nearest"});
      picker.value = file.path;
      const start = file.path.lastIndexOf("/") + 1;
      path.replaceChildren(node("span", "", file.path.slice(0, start)), node("span", "", file.path.slice(start)));
      path.title = picker.title = file.path;
      updateSeenButton();
      if (line?.path !== file.path) line = null;
      paintTargets();
      diff.setAttribute("aria-label", tr`Изменения в ${file.path}`);
      diff.replaceChildren(status(tr("Читаем файл…")));
      diff.scrollTop = diff.scrollLeft = 0;
      const compare = file.status === "?" ? null : revision;
      try {
        const result = await settingInvoke("workspace_git_diff", {roomId, path: file.path, revision: compare, commit, includeWorking, review:true});
        if (!current(id) || ticket !== requestId) return;
        fillReviewDiff(diff, result, Boolean(compare), pickLine);
        onNotes();
      } catch (error) {
        if (current(id) && ticket === requestId) diff.replaceChildren(status(errorText(error)));
      }
    }

    function markViewed() {
      const checked = !reviewed(selected);
      viewedChanges.delete(fileKey(selected));
      if (checked) viewedChanges.set(fileKey(selected), version(selected));
      if (viewedChanges.size > 3000) viewedChanges.delete(viewedChanges.keys().next().value);
      updateMark(selected, picker.selectedOptions[0]);
      updateSeenButton();
      try { localStorage.setItem("mecode.review.viewed", JSON.stringify([...viewedChanges])); }
      catch {
        say(tr("Отметка сохранена до закрытия приложения."));
      }
    }

    picker.onchange = () => selectFile(group.files[picker.selectedIndex]);
    const previousPath = workspaceReviewPaths.get(scopeKey);
    void selectFile(group.files.find(file => file.path === previousPath) || group.files[0]);
  }

  scope.onchange = selectScope;
  void load();
  void loadRun();
}
