"use strict";

// Keep unsubmitted notes when changing files, rooms or workspace views.
const workspaceReviewNotes = textDrafts("mecode.review.note.v1.");
const workspaceReviewPaths = new Map();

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
  const noteFiles = () => [...workspaceReviewNotes.keys()]
    .filter(key => key?.startsWith(notePrefix))
    .map(key => ({ path: key.slice(notePrefix.length), status: "✎" }));
  if (container.firstElementChild?.dataset.reviewRoom === roomKey) return;
  const root = node("section", "workspace-review");
  root.dataset.reviewRoom = roomKey;
  root.setAttribute("aria-label", tr("Ревью изменений"));
  container.replaceChildren(root);
  const status = (text) => {
    const message = node("p", "wr-status", text);
    message.setAttribute("role", "status");
    return message;
  };
  if (!workspace) {
    root.append(status(tr("Выберите чат с рабочей папкой для ревью.")));
    return;
  }

  const toolbar = node("div", "wr-bar");
  const branch = node("span", "wr-branch");
  const scope = node("select", "wr-scope");
  scope.setAttribute("aria-label", tr("Набор изменений"));
  scope.hidden = true;
  const refresh = workspaceButton("", load, "wr-tool");
  refresh.title = tr("Обновить изменения");
  refresh.setAttribute("aria-label", refresh.title);
  refresh.append(inspectorGlyph("reload"));
  const body = node("div", "wr-body");
  toolbar.append(inspectorGlyph("changes"), branch, scope, refresh);
  root.append(toolbar, body);

  let generation = 0;
  let overview;
  // An agent may commit, rename or delete a file while its note is still a draft.
  function syncNotesOption() {
    const count = noteFiles().length;
    const option = scope.querySelector('option[value="notes"]');
    const label = tr("Мои замечания · ") + count;
    if (!option && count) addOption(scope, "notes", label);
    if (option && !count && scope.value !== "notes") option.remove();
    else if (option) option.textContent = label;
  }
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
      syncNotesOption();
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
    const notesOnly = key === "notes";
    if (!notesOnly) reviewScopes.set(roomId, key);
    syncNotesOption();
    const includeWorking = key === "working" || key === "all";
    const commit = !notesOnly && !includeWorking && key !== "committed";
    const revision = commit ? key : key === "working" ? null : overview.comparison;
    const scopeKey = JSON.stringify([roomKey, key]);
    scope.title = scope.selectedOptions[0].textContent;
    let group = key === "all" ? overview.all || overview.working : overview[key];
    if (notesOnly) {
      const files = noteFiles();
      group = { files, count: files.length };
    }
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
      if (notesOnly) return body.replaceChildren(status(tr("Замечаний нет.")));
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
        feedback.textContent = tr("Настройка сохранена до закрытия приложения.");
        feedback.hidden = false;
      }
    }, "wr-tool");
    wrap.setAttribute("aria-pressed", String(reviewDisplay.wrap));
    wrap.title = tr("Перенос длинных строк");
    const seen = workspaceButton("", markViewed, "wr-tool wr-seen");
    seen.append(inspectorGlyph("accept"), node("span", "", tr("Просмотрено")));
    seen.setAttribute("aria-label", tr("Просмотрено"));
    fileBar.append(path, picker, wrap, seen);
    wrap.hidden = seen.hidden = notesOnly;
    const diff = node("div", "wr-diff");
    diff.classList.toggle("review-wrap", reviewDisplay.wrap);
    diff.classList.toggle("review-hide-numbers", !reviewDisplay.numbers);
    diff.classList.toggle("review-hide-context", !reviewDisplay.context);
    diff.tabIndex = 0;
    diff.setAttribute("role", "region");
    const footer = node("div", "wr-footer");
    const note = node("textarea", "wr-note");
    note.rows = 1;
    note.placeholder = tr("Замечание к файлу");
    note.setAttribute("aria-label", note.placeholder);
    const add = workspaceButton(tr("В черновик"), addNote, "wr-add");
    add.title = tr("Добавить замечание в черновик чата (Ctrl+Enter)");
    add.setAttribute("aria-keyshortcuts", "Control+Enter");
    const feedback = status("");
    feedback.hidden = true;
    footer.append(note, add);
    code.append(fileBar, diff, feedback, footer);
    body.replaceChildren(files, code);

    let selected;
    let noteKey;
    let requestId = 0;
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
      noteKey = notePrefix + file.path;
      note.value = workspaceReviewNotes.get(noteKey) || "";
      add.disabled = !note.value.trim();
      feedback.hidden = true;
      diff.setAttribute("aria-label", tr`Изменения в ${file.path}`);
      diff.replaceChildren(status(tr("Читаем файл…")));
      diff.scrollTop = diff.scrollLeft = 0;
      if (notesOnly) {
        diff.replaceChildren(status(tr("Здесь можно изменить замечание или перенести его в черновик чата.")));
        return;
      }
      const compare = file.status === "?" ? null : revision;
      try {
        const result = await settingInvoke("workspace_git_diff", {roomId, path: file.path, revision: compare, commit, includeWorking, review:true});
        if (!current(id) || ticket !== requestId) return;
        fillReviewDiff(diff, result, Boolean(compare));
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
        feedback.textContent = tr("Отметка сохранена до закрытия приложения.");
        feedback.hidden = false;
      }
    }

    function addNote() {
      if (!current(id) || !note.value.trim()) return;
      if (draft.disabled) {
        feedback.textContent = tr("В этом чате ввод сообщений недоступен. Замечание осталось у файла.");
        feedback.hidden = false;
        return;
      }
      const where = commit ? ` (${key.slice(0, 8)})` : "";
      const comment = tr`Замечание к файлу ${selected.path}${where}\n${note.value.trim()}`;
      draft.value = [draft.value, comment].filter(Boolean).join("\n\n");
      draft.dispatchEvent(new Event("input", {bubbles: true}));
      note.value = "";
      workspaceReviewNotes.delete(noteKey);
      syncNotesOption();
      add.disabled = true;
      feedback.textContent = tr("Замечание добавлено в черновик чата.");
      feedback.hidden = false;
      window.mecodeViews?.revealChat();
    }
    note.oninput = () => {
      add.disabled = !note.value.trim();
      feedback.hidden = true;
      if (note.value) workspaceReviewNotes.set(noteKey, note.value);
      else workspaceReviewNotes.delete(noteKey);
      syncNotesOption();
    };
    note.onkeydown = event => {
      if (event.ctrlKey && event.key === "Enter" && !event.isComposing) {
        event.preventDefault();
        addNote();
      }
    };
    picker.onchange = () => selectFile(group.files[picker.selectedIndex]);
    const previousPath = workspaceReviewPaths.get(scopeKey);
    void selectFile(group.files.find(file => file.path === previousPath) || group.files[0]);
  }

  scope.onchange = selectScope;
  void load();
}
