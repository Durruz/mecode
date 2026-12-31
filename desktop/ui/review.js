"use strict";

function reviewPreferences(key, fallback) {
  try { return JSON.parse(localStorage.getItem(key)) ?? fallback; }
  catch { return fallback; }
}

const storedViewedChanges = reviewPreferences("mecode.review.viewed", []);
const viewedChanges = new Map(Array.isArray(storedViewedChanges)
  ? storedViewedChanges.filter((entry) => Array.isArray(entry) && typeof entry[0] === "string") : []);
const reviewDisplay = {
  numbers: true, wrap: false, context: true,
  ...reviewPreferences("mecode.review.display", {})
};
const reviewScopes = new Map();

async function copyWorkspacePath(path) {
  try { await navigator.clipboard.writeText(path); }
  catch {
    const input = node("textarea", "sr-only");
    input.value = path;
    document.body.append(input);
    input.select();
    try {
      if (!document.execCommand("copy")) throw new Error(tr("Не удалось скопировать путь"));
    } finally {
      input.remove();
    }
  }
}

// `pick` получает строку, к которой человек хочет написать замечание.
function reviewPatch(lines, pick) {
  const block = node("pre", "review-patch");
  const rows = [];
  for (const [kind, before, after, line] of lines) {
    // Имя файла уже стоит над правками: заголовки Git его только повторяют.
    if (pick && kind === "meta" && !line.startsWith("@@")) continue;
    const row = node("span", `review-line review-${kind}`);
    const old = node("span", "review-number", before == null ? "" : String(before));
    const next = node("span", "review-number", after == null ? "" : String(after));
    old.setAttribute("aria-hidden", "true");
    next.setAttribute("aria-hidden", "true");
    row.append(old, next, node("span", "review-code", line));
    const at = after ?? before;
    if (pick && at != null) {
      row.dataset.line = at;
      const mark = settingsButton("", () => pick(at, line, row), "review-pick");
      mark.title = tr("Замечание к этой строке");
      mark.setAttribute("aria-label", tr`Замечание к строке ${at}`);
      mark.append(icon("plus", 12));
      row.prepend(mark);
    }
    rows.push(row);
  }
  block.append(...rows);
  return block;
}

function fillReviewDiff(view, diff, combined, pick) {
  view.replaceChildren();
  if (diff.staged) view.append(node("h4", "", combined ? tr("Изменения") : tr("В индексе")), reviewPatch(diff.staged, pick));
  if (diff.unstaged) view.append(node("h4", "", diff.untracked ? tr("Новый файл") : tr("В рабочей копии")), reviewPatch(diff.unstaged, pick));
  if (diff.message || diff.binary || diff.truncated || (!diff.staged && !diff.unstaged)) {
    const message = diff.message || (diff.binary ? tr("Двоичный файл") : diff.truncated ? tr("Показана часть изменений") : tr("Текстовый diff недоступен."));
    view.append(node("p", "empty-panel", message));
  }
}

function renderBranchBar(roomId, overview, onDone) {
  const bar = node("form", "branch-bar");
  const select = node("select", "review-scope");
  select.setAttribute("aria-label", tr("Ветка"));
  addOption(select, "", tr`Ветка: ${overview.branch || tr("нет")}`);
  for (const branch of overview.branches || []) {
    if (branch.id.startsWith("refs/heads/")) addOption(select, branch.label, branch.label);
  }
  const name = node("input", "review-search");
  name.type = "text";
  name.placeholder = tr("Новая ветка");
  name.setAttribute("aria-label", name.placeholder);
  const create = node("button", "", tr("Создать"));
  create.type = "submit";
  create.disabled = true;
  name.addEventListener("input", () => { create.disabled = !name.value.trim(); });
  const feedback = node("p", "review-feedback");
  feedback.setAttribute("role", "status");
  const go = async (branch, make) => {
    feedback.textContent = tr("Меняем ветку…");
    select.disabled = true;
    create.disabled = true;
    try {
      await settingInvoke("workspace_git_switch", { roomId, branch, create: make });
      onDone?.();
    } catch (error) {
      feedback.textContent = errorText(error);
      select.value = "";
      select.disabled = false;
      create.disabled = !name.value.trim();
    }
  };
  select.addEventListener("change", () => { if (select.value) void go(select.value, false); });
  bar.addEventListener("submit", (event) => { event.preventDefault(); if (name.value.trim()) void go(name.value.trim(), true); });
  bar.append(select, name, create, feedback);
  return bar;
}

function renderCommitBox(roomId, overview, onDone) {
  const box = node("form", "commit-box");
  const files = overview.working.files || [];
  const picked = new Set(files.map((file) => file.path));
  const list = node("div", "commit-files");
  for (const file of files) {
    const label = node("label", "commit-file");
    const check = node("input");
    check.type = "checkbox";
    check.checked = true;
    check.addEventListener("change", () => {
      if (check.checked) picked.add(file.path); else picked.delete(file.path);
      submit.disabled = picked.size === 0;
    });
    label.append(check, node("span", "", file.path), node("span", "change-kind", gitChangeName(file.status)));
    list.append(label);
  }
  const message = node("textarea", "commit-message");
  message.rows = 2;
  message.maxLength = 4000;
  message.placeholder = tr("Сообщение коммита");
  message.setAttribute("aria-label", message.placeholder);
  const feedback = node("p", "review-feedback");
  feedback.setAttribute("role", "status");
  const submit = node("button", "", tr("Закоммитить выбранное"));
  submit.type = "submit";
  const push = node("button", "", tr("Отправить ветку"));
  push.type = "button";
  const row = node("div", "review-actions");
  row.append(submit, push);
  box.append(list, message, row, feedback);
  if (files.length > 1) list.hidden = false; else list.hidden = true;
  box.addEventListener("submit", async (event) => {
    event.preventDefault();
    submit.disabled = true;
    feedback.textContent = tr("Создаём коммит…");
    try {
      const all = picked.size === files.length && !overview.working.truncated;
      const id = await settingInvoke("workspace_git_create_commit", { roomId, message: message.value, paths: all ? null : [...picked] });
      message.value = "";
      reviewNotice = tr`Коммит ${id} создан`;
      onDone?.();
    } catch (error) {
      feedback.textContent = errorText(error);
    } finally {
      submit.disabled = picked.size === 0;
    }
  });
  push.addEventListener("click", async () => {
    push.disabled = true;
    feedback.textContent = tr("Отправляем ветку…");
    try {
      const branch = await settingInvoke("workspace_git_push", { roomId });
      reviewNotice = tr`Ветка ${branch} отправлена`;
      onDone?.();
    } catch (error) {
      feedback.textContent = errorText(error);
    } finally {
      push.disabled = false;
    }
  });
  if (reviewNotice) { feedback.textContent = reviewNotice; reviewNotice = ""; }
  return box;
}

let reviewNotice = "";

function renderChangeReview(roomId, overview) {
  const view = node("section", "change-review");
  const scope = node("select", "review-scope");
  scope.setAttribute("aria-label", tr("Набор изменений"));
  addOption(scope, "all", tr("Все изменения"));
  addOption(scope, "working", tr("Рабочая копия"));
  if (overview.comparison) addOption(scope, "committed", tr("Изменения в коммитах"));
  for (const commit of overview.commits) addOption(scope, commit.id, `${commit.short} · ${commit.subject}`);
  scope.value = reviewScopes.get(roomId) || "all";
  if (!scope.value) scope.value = "all";

  const toolbar = node("div", "review-toolbar");
  const summary = node("div", "review-summary");
  const controls = node("div", "review-actions");
  const searchBox = node("input", "review-search");
  searchBox.type = "search";
  searchBox.placeholder = tr("Поиск по имени файла");
  searchBox.setAttribute("aria-label", searchBox.placeholder);
  searchBox.hidden = true;
  const filterBox = node("div", "review-options");
  filterBox.hidden = true;
  const filter = node("select");
  filter.setAttribute("aria-label", tr("Статус файла"));
  for (const [id, label] of [["any", tr("Все файлы")], ["new", tr("Новые")], ["removed", tr("Удалённые")], ["modified", tr("Изменённые")]]) {
    addOption(filter, id, label);
  }
  const hideViewed = node("input");
  hideViewed.type = "checkbox";
  const hideLabel = node("label");
  hideLabel.append(hideViewed, tr("Скрыть просмотренные"));
  filterBox.append(filter, hideLabel);
  const preferences = node("div", "review-options");
  preferences.hidden = true;
  const status = node("p", "review-feedback");
  status.setAttribute("role", "status");
  const cards = node("div", "review-cards");
  const more = workspaceButton("", () => { limit += 25; draw(); });
  let limit = 25;
  let run = 0;
  let patchQueue = Promise.resolve();
  let selected = null;
  const opened = new Set();

  const action = (symbol, label, handler) => {
    const button = workspaceButton(symbol, handler, "icon-button review-tool");
    button.title = label;
    button.setAttribute("aria-label", label);
    controls.append(button);
    return button;
  };
  const toggleTray = (button, tray) => {
    tray.hidden = !tray.hidden;
    button.setAttribute("aria-expanded", String(!tray.hidden));
  };
  const search = action("⌕", tr("Поиск файлов"), () => {
    toggleTray(search, searchBox);
    if (searchBox.hidden) {
      searchBox.value = "";
      resetList();
    } else searchBox.focus();
  });
  const filters = action("≡", tr("Фильтры"), () => toggleTray(filters, filterBox));
  const expand = action("⌄", tr("Развернуть видимые файлы"), () => {
    const rows = [...cards.querySelectorAll("details")];
    const open = rows.some((row) => !row.open);
    for (const row of rows) row.open = open;
    updateExpand();
  });
  const settings = action("⚙", tr("Настройки diff"), () => toggleTray(settings, preferences));
  for (const button of [search, filters, settings]) button.setAttribute("aria-expanded", "false");
  toolbar.append(summary, controls);

  const applyDisplay = () => {
    view.classList.toggle("review-hide-numbers", !reviewDisplay.numbers);
    view.classList.toggle("review-wrap", reviewDisplay.wrap);
    view.classList.toggle("review-hide-context", !reviewDisplay.context);
  };
  for (const [key, label] of [["numbers", tr("Номера строк")], ["wrap", tr("Перенос строк")], ["context", tr("Контекст вокруг правок")]]) {
    const input = node("input");
    input.type = "checkbox";
    input.checked = reviewDisplay[key];
    input.addEventListener("change", () => {
      reviewDisplay[key] = input.checked;
      localStorage.setItem("mecode.review.display", JSON.stringify(reviewDisplay));
      applyDisplay();
    });
    const row = node("label");
    row.append(input, label);
    preferences.append(row);
  }
  applyDisplay();
  view.append(scope, toolbar, searchBox, filterBox, preferences, status, cards, more);

  // Состояние PR текущей ветки: ссылка открывается в браузере.
  const prChip = node("button", "review-pr");
  prChip.type = "button";
  prChip.hidden = true;
  toolbar.append(prChip);
  void (async () => {
    try {
      const state = await settingInvoke("workspace_pr_status", { roomId });
      const pr = state.pull_request;
      if (!pr) return;
      prChip.hidden = false;
      prChip.textContent = `PR #${pr.number} · ${pr.is_draft ? tr("черновик") : pr.state}`;
      prChip.title = pr.title;
      prChip.addEventListener("click", () => void openMecodeUrl(pr.url));
    } catch {
      // Без gh или вне GitHub состояние PR недоступно — панель работает как раньше.
    }
  })();

  const fileKey = (file) => JSON.stringify([roomId, scope.value, file.path]);
  const fileVersion = (file) => JSON.stringify([selected.revision, selected.includesWorking ? overview.head : null,
    file.status, file.lines, file.version, overview.head]);
  const wasViewed = (file) => viewedChanges.get(fileKey(file)) === fileVersion(file);
  const updateExpand = () => {
    const rows = [...cards.querySelectorAll("details")];
    const canOpen = rows.some((row) => !row.open);
    expand.disabled = !rows.length;
    setLabel(expand, canOpen ? "⌄" : "⌃");
    expand.title = canOpen ? tr("Развернуть видимые файлы") : tr("Свернуть видимые файлы");
    expand.setAttribute("aria-label", expand.title);
  };

  function createCard(file) {
    const card = node("article", "review-card");
    const detail = node("details");
    const title = node("summary", "review-file-title fold", file.path);
    title.title = file.path;
    const diffView = node("div", "review-detail");
    detail.append(title, diffView);
    const info = node("div", "review-file-actions");
    const copy = workspaceButton("⧉", async () => {
      try {
        await copyWorkspacePath(file.path);
        status.textContent = tr("Путь скопирован");
        copy.focus({ preventScroll: true });
      } catch (error) { status.textContent = errorText(error); }
    });
    copy.title = tr("Копировать путь");
    copy.setAttribute("aria-label", copy.title);
    const open = workspaceButton("↗", async () => {
      try { await settingInvoke("workspace_open_git_file", { roomId, path: file.path }); }
      catch (error) { status.textContent = errorText(error); }
    });
    open.title = tr("Открыть файл");
    open.setAttribute("aria-label", open.title);
    const checkbox = node("input");
    checkbox.type = "checkbox";
    checkbox.checked = wasViewed(file);
    const label = node("label");
    label.append(checkbox, tr("Просмотрено"));
    card.classList.toggle("review-viewed", checkbox.checked);
    checkbox.addEventListener("change", () => {
      const key = fileKey(file);
      viewedChanges.delete(key);
      if (checkbox.checked) viewedChanges.set(key, fileVersion(file));
      if (viewedChanges.size > 3000) viewedChanges.delete(viewedChanges.keys().next().value);
      localStorage.setItem("mecode.review.viewed", JSON.stringify([...viewedChanges]));
      card.classList.toggle("review-viewed", checkbox.checked);
      if (hideViewed.checked) draw();
    });
    info.append(copy, open, changeNumbers(file.lines), label);
    card.append(detail, info);
    const revision = file.status === "?" ? null : selected.revision;
    const includeWorking = selected.includesWorking;
    const commit = selected.commit;
    let requested = false;
    detail.addEventListener("toggle", () => {
      if (!detail.isConnected) return;
      if (detail.open) opened.add(file.path);
      else opened.delete(file.path);
      updateExpand();
      if (detail.open && !requested) {
        requested = true;
        diffView.replaceChildren(node("p", "empty-panel", tr("Загружаем изменения…")));
        patchQueue = patchQueue.then(async () => {
          if (!detail.open || !detail.isConnected) { requested = false; return; }
          try {
            const diff = await settingInvoke("workspace_git_diff", { roomId, path: file.path, revision, commit, includeWorking, review: true });
            if (detail.isConnected) fillReviewDiff(diffView, diff, Boolean(revision));
          } catch (error) {
            requested = false;
            if (detail.isConnected) diffView.replaceChildren(node("p", "inline-error", errorText(error)));
          }
        });
      }
    });
    detail.open = opened.has(file.path);
    return card;
  }

  function draw() {
    if (!selected) return;
    const query = searchBox.value.trim().toLowerCase();
    const group = selected.group;
    const files = group.files.filter((file) => {
      const kind = /[?A]/.test(file.status) ? "new" : file.status.includes("D") ? "removed" : "modified";
      return (!query || file.path.toLowerCase().includes(query))
        && (filter.value === "any" || kind === filter.value)
        && (!hideViewed.checked || !wasViewed(file));
    });
    const suffix = tr.count(group.count, "файл|файла|файлов");
    const number = files.length === group.count ? group.count : tr`${files.length} из ${group.count}`;
    summary.replaceChildren(node("span", "", `${number} ${suffix}`), changeNumbers(group.lines));
    cards.replaceChildren(...files.slice(0, limit).map(createCard));
    if (!files.length) cards.append(node("p", "empty-panel", group.count ? tr("Файлы не найдены") : tr("Изменений нет")));
    more.hidden = files.length <= limit;
    more.textContent = tr`Показать ещё ${Math.min(25, Math.max(0, files.length - limit))}`;
    if (group.truncated) status.textContent = tr("Показана часть файлов.");
    updateExpand();
  }

  function resetList() {
    limit = 25;
    status.textContent = "";
    draw();
  }

  async function selectScope() {
    const value = scope.value;
    const generation = ++run;
    reviewScopes.set(roomId, value);
    opened.clear();
    selected = null;
    if (value === "all") selected = { group: overview.all || overview.working, revision: overview.comparison, includesWorking: true, commit: false };
    else if (value === "working") selected = { group: overview.working, revision: null, includesWorking: true, commit: false };
    else if (value === "committed") selected = { group: overview.committed, revision: overview.comparison, includesWorking: false, commit: false };
    else {
      cards.replaceChildren(node("p", "empty-panel", tr("Загружаем коммит…")));
      summary.replaceChildren();
      more.hidden = true;
      updateExpand();
      try {
        const group = await settingInvoke("workspace_git_commit", { roomId, revision: value });
        if (generation !== run || !view.isConnected) return;
        selected = { group, revision: value, includesWorking: false, commit: true };
      } catch (error) {
        if (generation === run && view.isConnected) cards.replaceChildren(node("p", "inline-error", errorText(error)));
      }
    }
    resetList();
  }
  scope.addEventListener("change", () => void selectScope());
  searchBox.addEventListener("input", resetList);
  filter.addEventListener("change", resetList);
  hideViewed.addEventListener("change", resetList);
  if (["all", "working", "committed"].includes(scope.value)) void selectScope();
  else queueMicrotask(() => { if (view.isConnected) void selectScope(); });
  return view;
}

function renderThreadStorage(roomId) {
  const view = node("section", "workspace-section thread-storage");
  const heading = node("header", "workspace-section-heading");
  const title = node("h3", "", tr("Хранилище чата"));
  const search = node("input", "review-search");
  search.type = "search";
  search.placeholder = tr("Поиск файлов чата");
  search.setAttribute("aria-label", search.placeholder);
  search.hidden = true;
  const tree = node("div", "storage-tree");
  const preview = node("div", "storage-preview");
  const feedback = node("p", "review-feedback");
  feedback.setAttribute("role", "status");
  const open = async (path) => {
    try { await settingInvoke("workspace_storage_open", { roomId, path }); }
    catch (error) { feedback.textContent = errorText(error); }
  };
  const actions = node("div", "review-actions");
  const toggleSearch = workspaceButton("⌕", () => {
    search.hidden = !search.hidden;
    toggleSearch.setAttribute("aria-expanded", String(!search.hidden));
    if (search.hidden) {
      search.value = "";
      draw();
    } else search.focus();
  }, "icon-button review-tool");
  toggleSearch.title = tr("Поиск в хранилище");
  toggleSearch.setAttribute("aria-label", toggleSearch.title);
  toggleSearch.setAttribute("aria-expanded", "false");
  const reveal = workspaceButton("↗", () => void open(null), "icon-button review-tool");
  reveal.title = tr("Открыть папку хранилища");
  reveal.setAttribute("aria-label", reveal.title);
  const refresh = workspaceButton("↻", () => void load(), "icon-button review-tool");
  refresh.title = tr("Обновить хранилище");
  refresh.setAttribute("aria-label", refresh.title);
  actions.append(toggleSearch, reveal, refresh);
  heading.append(title, actions);
  view.append(heading, search, feedback, tree, preview);
  const expanded = new Set(["artifacts"]);
  let entries = [];
  let truncated = false;
  let limit = 40;
  let scan = 0;
  let previewRun = 0;

  async function viewFile(file) {
    const turn = ++previewRun;
    preview.replaceChildren(node("h4", "", file.label), workspaceButton(tr("Открыть файл"), () => void open(file.path)));
    const contents = node("p", "empty-panel", tr("Загружаем файл…"));
    preview.append(contents);
    try {
      const fileData = await settingInvoke("workspace_storage_read", { roomId, path: file.path });
      if (turn === previewRun && preview.isConnected) contents.replaceWith(node("pre", "settings-code", fileData.text));
    } catch (error) {
      if (turn === previewRun && preview.isConnected) contents.textContent = errorText(error);
    }
  }

  function draw() {
    const files = entries.filter((file) => !file.folder);
    title.textContent = tr`Хранилище чата · ${files.length}`;
    const query = search.value.trim().toLowerCase();
    const parents = new Set();
    const visible = query ? files.filter((entry) => `${entry.label} ${entry.path}`.toLowerCase().includes(query)) : files;
    const chosen = new Set(visible.slice(0, limit).map((file) => file.path));
    for (const path of chosen) {
      let parent = path;
      while (parent.includes("/")) {
        parent = parent.slice(0, parent.lastIndexOf("/"));
        parents.add(parent);
      }
    }
    const children = new Map();
    for (const entry of entries) {
      const lastSlash = entry.path.lastIndexOf("/");
      if (entry.folder ? !parents.has(entry.path) && (query || lastSlash >= 0) : !chosen.has(entry.path)) continue;
      const key = lastSlash < 0 ? "" : entry.path.slice(0, lastSlash);
      if (!children.has(key)) children.set(key, []);
      children.get(key).push(entry);
    }
    const branch = (path) => {
      const list = node("ul", "storage-list");
      for (const entry of children.get(path) || []) {
        const item = node("li");
        if (entry.folder) {
          const folder = node("details");
          const label = node("summary", "", trCore(entry.label));
          folder.append(label, branch(entry.path));
          folder.open = Boolean(query) || expanded.has(entry.path);
          folder.addEventListener("toggle", () => {
            if (query) return;
            if (folder.open) expanded.add(entry.path);
            else expanded.delete(entry.path);
          });
          item.append(folder);
        } else {
          const file = workspaceButton(entry.label, () => void viewFile(entry), "storage-file");
          file.title = entry.path;
          item.append(file);
        }
        list.append(item);
      }
      return list;
    };
    tree.replaceChildren();
    if (visible.length || !query) tree.append(branch(""));
    if (!visible.length) tree.append(node("p", "empty-panel", query ? tr("Файлы не найдены") : tr("Здесь появятся вложения и файлы этого чата.")));
    if (visible.length > limit) tree.append(workspaceButton(tr`Показать ещё ${Math.min(40, visible.length - limit)}`, () => { limit += 40; draw(); }));
    feedback.textContent = truncated ? tr("Показана часть файлов хранилища.") : "";
  }

  async function load() {
    const version = ++scan;
    feedback.textContent = tr("Загружаем хранилище…");
    try {
      const index = await settingInvoke("workspace_storage_list", { roomId });
      if (!view.isConnected || version !== scan) return;
      entries = index.entries;
      truncated = index.truncated;
      draw();
    } catch (error) {
      if (view.isConnected && version === scan) feedback.textContent = errorText(error);
    }
  }
  search.addEventListener("input", () => { limit = 40; draw(); });
  queueMicrotask(() => { if (view.isConnected) void load(); });
  return view;
}
