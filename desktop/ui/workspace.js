"use strict";

const workspaceApps = {
  vs_code: ["VS Code", "app-vs-code"],
  default: [tr("Приложение по умолчанию"), "app-default"],
  explorer: [globalThis.MECODE_OS === "linux" ? tr("Файловый менеджер") : tr("Проводник"), "app-explorer"],
  powershell: [globalThis.MECODE_OS === "linux" ? tr("Внешний терминал") : "PowerShell", "app-powershell"]
};
const basesByRoom = new Map();
const worktreesInProgress = new Set();

async function createWorktreeChat(room) {
  if (!room || worktreesInProgress.has(room.id)) return;
  const place = composerForRoom(room.id);
  if (!await confirmChatAction(tr("Создать ветку и чат?"), tr("Ветка начнётся от текущего коммита. Незакоммиченные изменения останутся в исходной папке."), tr("Создать"))) return;
  worktreesInProgress.add(room.id);
  renderControls();
  try {
    const created = await settingInvoke("workspace_create_worktree", { roomId: room.id, branchPrefix: settingsPreferences.branchPrefix });
    applyEvent({ type: "room_updated", room: created });
    if (settingsPreferences.navigateOnCreate) showChatContinuation(room.id, created.id, place);
  } catch (error) {
    showChatError(room.id, error);
  } finally {
    worktreesInProgress.delete(room.id);
    renderControls();
    if (activeId === room.id) renderContext();
  }
}
const pathNumber = new Intl.NumberFormat(uiLocale);
const commitTime = new Intl.RelativeTimeFormat(uiLocale, { numeric: "auto" });
let preferredWorkspaceApp = localStorage.getItem("mecode.workspace.app");
if (!Object.hasOwn(workspaceApps, preferredWorkspaceApp)) preferredWorkspaceApp = "vs_code";
let launchingWorkspace = false;

function renderWorkspaceActions(room) {
  const available = Boolean(room?.workspace && window.__TAURI__?.core?.invoke);
  $("launch-workspace").disabled = !available || launchingWorkspace;
  $("launch-menu-toggle").disabled = !available || launchingWorkspace;
  $("open-changes").disabled = !available;
  if (!available && !$("launch-menu").hidden) setLaunchMenu(false);
  const [label, icon] = workspaceApps[preferredWorkspaceApp];
  $("launch-symbol").className = `workspace-app-icon ${icon}`;
  $("launch-workspace").title = tr`Открыть рабочую папку · ${label}`;
  $("launch-workspace").setAttribute("aria-label", $("launch-workspace").title);
  for (const option of $("launch-menu").children) {
    option.setAttribute("aria-pressed", String(option.dataset.app === preferredWorkspaceApp));
  }
}

function setLaunchMenu(open) {
  $("launch-menu").hidden = !open;
  $("launch-menu-toggle").setAttribute("aria-expanded", String(open));
  if (open) $("launch-menu").querySelector('[aria-pressed="true"]')?.focus();
}

async function launchWorkspace(app) {
  const id = toolRoom();
  if (!id || launchingWorkspace || !Object.hasOwn(workspaceApps, app)) return;
  setLaunchMenu(false);
  launchingWorkspace = true;
  renderWorkspaceActions(rooms.get(id));
  showError("inline-error", null);
  try {
    await settingInvoke("workspace_open_app", { roomId: id, app });
    preferredWorkspaceApp = app;
    localStorage.setItem("mecode.workspace.app", app);
  } catch (error) {
    showChatError(id, error);
  } finally {
    launchingWorkspace = false;
    renderWorkspaceActions(rooms.get(toolRoom()));
  }
}

function jumpToChatMessage(message) {
  const steps = message.closest(".reply-steps");
  if (steps) {
    if (!settingsPreferences.showActivity) steps.classList.add("search-reveal");
    steps.open = true;
  }
  if (message.matches(".activity-details")) message.open = true;
  message.tabIndex = -1;
  message.focus({ preventScroll: true });
  const reduceMotion = !uiMotion.enabled();
  message.scrollIntoView({ block: "center", behavior: reduceMotion ? "instant" : "smooth" });
}

function renderChatTimeline(place = mainPlace) {
  const timeline = place.part("chat-timeline"), id = place.id;
  const focused = timeline.contains(document.activeElement) ? document.activeElement.dataset.seq : null;
  const messages = historyPages.get(id)?.timeline ?? [...(history.get(id)?.values() || [])]
    .filter((message) => message.kind === "chat").sort((left, right) => left.seq - right.seq);
  timeline.replaceChildren();
  timeline.hidden = messages.length < 2;
  if (timeline.hidden) return;
  const count = Math.min(12, messages.length);
  for (let i = 0; i < count; i++) {
    const message = messages[Math.round(i * (messages.length - 1) / (count - 1))];
    const marker = node("button");
    marker.type = "button";
    marker.dataset.seq = String(message.seq);
    marker.title = `${names[message.author] || tr("Сообщение")} · ${message.text.replace(/\s+/g, " ").slice(0, 80)}`;
    marker.setAttribute("aria-label", marker.title);
    marker.addEventListener("click", () => {
      void place.jumpHistory(Number(marker.dataset.seq));
    });
    timeline.append(marker);
    if (focused === marker.dataset.seq) marker.focus({ preventScroll: true });
  }
  syncChatTimeline(place);
}

function syncChatTimeline(place = mainPlace) {
  const timeline = place.part("chat-timeline");
  if (timeline.hidden) return;
  const view = place.scroll.getBoundingClientRect();
  const markers = [...timeline.children];
  let current = markers[0];
  if (place.nearBottom() && historyPages.get(place.id)?.next == null) {
    current = markers.at(-1);
  } else {
    let distance = Infinity;
    for (const marker of markers) {
      const message = place.feed.querySelector(`[data-seq="${marker.dataset.seq}"]`);
      if (!message || message.closest(".reply-steps:not([open])")) continue;
      const delta = Math.abs(message.getBoundingClientRect().top - (view.top + view.height * .30));
      if (delta < distance) {
        current = marker;
        distance = delta;
      }
    }
  }
  for (const marker of markers) {
    if (marker === current) marker.setAttribute("aria-current", "location");
    else marker.removeAttribute("aria-current");
  }
}

// Коды Git вроде «.M» и «?» словами: их читает не только программист.
function gitChangeName(code) {
  if (/[?A]/.test(code)) return tr("новый");
  if (/U/.test(code)) return tr("конфликт");
  if (/D/.test(code)) return tr("удалён");
  if (/[RC]/.test(code)) return tr("переименован");
  return tr("изменён");
}

function workspaceButton(label, action, style = "workspace-link") {
  const button = node("button", style, label);
  button.type = "button";
  button.addEventListener("click", action);
  return button;
}

function workspaceRow(list, label, value) {
  const description = node("dd");
  if (value instanceof Node) description.append(value);
  else {
    description.textContent = value;
    description.title = value;
  }
  list.append(node("dt", "", label), description);
}

function workspaceDetails(room, overview, project, changeBase) {
  const details = node("dl", "workspace-details");
  const parent = rooms.get(room.parent_id);
  const parentRow = node("div", "workspace-field-actions");
  const parentPicker = node("select");
  parentPicker.setAttribute("aria-label", tr("Родительский чат"));
  addOption(parentPicker, "", tr("Нет"));
  if (room.parent_id && !parent) addOption(parentPicker, room.parent_id, tr("Недоступен"));
  for (const entry of rooms.values()) {
    if (entry.id !== room.id) addOption(parentPicker, entry.id, entry.title);
  }
  parentPicker.value = room.parent_id || "";
  parentPicker.disabled = !connected;
  parentPicker.addEventListener("change", async () => {
    parentPicker.disabled = true;
    try {
      const updated = await request(roomPath(room.id, "/parent"), "PUT", { parent_id: parentPicker.value || null });
      applyEvent({ type: "room_updated", room: updated });
    } catch (error) {
      if (activeId === room.id) showError("inline-error", error);
      parentPicker.value = room.parent_id || "";
    } finally {
      parentPicker.disabled = !connected;
    }
  });
  parentRow.append(parentPicker);
  if (parent) {
    const jump = workspaceButton("↗", () => selectRoom(parent.id));
    jump.title = tr`Перейти к чату «${parent.title}»`;
    jump.setAttribute("aria-label", jump.title);
    parentRow.append(jump);
  }
  workspaceRow(details, tr("Родительский чат"), parentRow);
  const folder = room.workspace.replace(/[\\/]+$/, "");
  workspaceRow(details, tr("Проект"), project?.name || folder.split(/[\\/]/).at(-1) || folder);
  const environment = node("div", "workspace-field-actions");
  environment.append(node("span", "", overview?.repository ? (overview.worktree ? tr("Рабочее дерево Git") : tr("Локальная копия Git")) : tr("Локальная папка")));
  if (overview?.head) {
    const fork = workspaceButton("+", async () => {
      await createWorktreeChat(room);
    });
    fork.disabled = worktreesInProgress.has(room.id);
    fork.title = tr("Создать рабочее дерево");
    fork.setAttribute("aria-label", fork.title);
    environment.append(fork);
  }
  workspaceRow(details, tr("Окружение"), environment);
  workspaceRow(details, tr("Папка"), room.workspace);
  if (overview?.repository) {
    workspaceRow(details, tr("Ветка"), overview.branch || tr("Отдельный HEAD"));
    if (overview.branches.length) {
      const base = node("select");
      base.setAttribute("aria-label", tr("Ветка сравнения"));
      addOption(base, "", tr("Автоматически"));
      for (const branch of overview.branches) addOption(base, branch.id, branch.label);
      base.value = overview.base || "";
      base.addEventListener("change", () => changeBase(base.value));
      workspaceRow(details, tr("Сравнение"), base);
    }
    const divergence = overview.ahead == null ? tr("Нет базы сравнения") : `↑ ${overview.ahead} · ↓ ${overview.behind ?? 0}`;
    workspaceRow(details, tr("Статус Git"), divergence);
  }
  return details;
}

function changeNumbers(lines, blocks = false) {
  const totals = node("span", "change-numbers");
  if (lines) {
    if (blocks && lines.added + lines.removed > 0) {
      const bar = node("span", "change-blocks");
      bar.setAttribute("aria-hidden", "true");
      const count = Math.min(5, Math.max(1, Math.ceil(Math.log2(lines.added + lines.removed + 1))));
      const added = lines.added && lines.removed
        ? Math.min(count - 1, Math.max(1, Math.round(count * lines.added / (lines.added + lines.removed))))
        : lines.added ? count : 0;
      for (let i = 0; i < 5; i++) bar.append(node("i", i < added ? "added" : i < count ? "removed" : ""));
      totals.append(bar);
    }
    const additions = lines.added ? node("span", "added", `+${pathNumber.format(lines.added)}`) : null;
    const removals = lines.removed ? node("span", "removed", `−${pathNumber.format(lines.removed)}`) : null;
    totals.append(...[additions, removals].filter(Boolean));
  }
  return totals;
}

function limitedWorkspaceList(items, createItem) {
  const list = node("ul", "workspace-list");
  const fill = (count) => {
    list.replaceChildren(...items.slice(0, count).map((item) => {
      const row = node("li");
      row.append(createItem(item));
      return row;
    }));
  };
  fill(5);
  if (items.length <= 5) return list;
  const wrapper = node("div");
  const more = workspaceButton(tr`Ещё ${items.length - 5}`, () => {
    const expanded = more.getAttribute("aria-expanded") === "true";
    fill(expanded ? 5 : items.length);
    more.setAttribute("aria-expanded", String(!expanded));
    more.textContent = expanded ? tr`Ещё ${items.length - 5}` : tr("Свернуть");
  });
  more.setAttribute("aria-expanded", "false");
  wrapper.append(list, more);
  return wrapper;
}

function workspaceFileSection(label, group, openFile) {
  const section = node("section", "workspace-section");
  const heading = node("header", "workspace-section-heading");
  heading.append(node("h3", "", `${label} · ${group.count}`), changeNumbers(group.lines));
  section.append(heading);
  if (!group.files.length) section.append(node("p", "empty-panel", tr("Изменений нет")));
  else section.append(limitedWorkspaceList(group.files, (file) => {
    const row = workspaceButton("", () => openFile(file), "workspace-file");
    const name = node("span", "workspace-item-name", file.path);
    row.title = file.path;
    row.append(node("span", "workspace-file-status", gitChangeName(file.status)), name, changeNumbers(file.lines, true));
    return row;
  }));
  if (group.truncated) section.append(node("p", "empty-panel", tr("Показана часть файлов.")));
  return section;
}

function relativeCommitDate(timestamp) {
  const minutes = Math.floor((Date.now() - timestamp * 1000) / 60000);
  if (Math.abs(minutes) < 60) return commitTime.format(-minutes, "minute");
  if (Math.abs(minutes) < 1440) return commitTime.format(-Math.trunc(minutes / 60), "hour");
  return commitTime.format(-Math.trunc(minutes / 1440), "day");
}

function renderWorkspacePanel(content, room, mode) {
  const key = JSON.stringify([room?.id, room?.workspace, mode, mode === "workspace" ? room?.parent_id : null]);
  if (content.firstElementChild?.dataset.workspaceView === key) return;
  const page = node("div", "workspace-panel");
  page.dataset.workspaceView = key;
  content.replaceChildren(page);
  if (!room) {
    page.append(node("p", "empty-panel", tr("Выберите чат с рабочей папкой.")));
    return;
  }
  if (mode === "files") {
    const errorBox = node("p", "inline-error");
    const listing = node("div");
    errorBox.setAttribute("role", "alert");
    errorBox.hidden = true;
    page.append(errorBox, listing);
    const reportError = (error) => {
      errorBox.textContent = error ? errorText(error) : "";
      errorBox.hidden = !error;
    };
    void renderWorkspaceFiles(listing, "", reportError).catch(reportError);
    return;
  }
  const roomId = room.id;
  let overview;
  let project;
  let summaryRevision = 0;

  const openFile = async (file, revision, commit, back) => {
    const view = node("section", "workspace-diff");
    const caption = revision ? tr("Изменения") : tr("В индексе");
    view.append(workspaceButton(tr("← Назад"), back), node("h3", "", file.path));
    const loading = node("p", "empty-panel", tr("Загружаем изменения…"));
    view.append(loading);
    page.replaceChildren(view);
    try {
      const diff = await settingInvoke("workspace_git_diff", { roomId, path: file.path, revision, commit });
      if (!view.isConnected) return;
      loading.remove();
      if (diff.staged) view.append(node("h4", "", caption), node("pre", "", diff.staged));
      if (diff.unstaged) view.append(node("h4", "", tr("В рабочей копии")), node("pre", "", diff.unstaged));
      if (diff.message || diff.binary || diff.untracked || diff.truncated) {
        view.append(node("p", "empty-panel", diff.message || (diff.binary ? tr("Двоичный файл") : diff.untracked ? tr("Новый файл в рабочей папке") : tr("Изменения показаны частично"))));
      }
      if (!diff.staged && !diff.unstaged && view.children.length === 2) view.append(node("p", "empty-panel", tr("Текстовых изменений нет.")));
    } catch (error) {
      if (view.isConnected) loading.textContent = errorText(error);
    }
  };

  const openCommit = async (commit) => {
    const view = node("section", "workspace-commit");
    const loading = node("p", "empty-panel", tr("Загружаем коммит…"));
    view.append(workspaceButton(tr("← К коммитам"), draw), node("h3", "", `${commit.short} · ${commit.subject}`), loading);
    page.replaceChildren(view);
    try {
      const changes = await settingInvoke("workspace_git_commit", { roomId, revision: commit.id });
      if (!view.isConnected) return;
      loading.replaceWith(workspaceFileSection(tr("Файлы коммита"), changes, (file) => void openFile(file, commit.id, true, () => page.replaceChildren(view))));
    } catch (error) {
      if (view.isConnected) loading.textContent = errorText(error);
    }
  };

  const draw = () => {
    const title = node("header", "workspace-section-heading");
    title.append(node("h3", "", mode === "workspace" ? tr("Сведения о чате") : tr("Изменения Git")));
    title.append(workspaceButton(tr("↻ Обновить"), () => void load(basesByRoom.get(roomId))));
    page.replaceChildren(title);
    if (mode === "workspace") page.append(workspaceDetails(room, overview, project, (base) => {
      basesByRoom.set(roomId, base || undefined);
      void load(base || undefined);
    }));
    if (overview.message) page.append(node("p", "empty-panel", trCore(overview.message)));
    const storage = mode === "workspace" ? renderThreadStorage(roomId) : null;
    if (!overview.repository || !overview.working) {
      if (storage) page.append(storage);
      return;
    }
    if (mode === "changes") {
      if (overview.branch !== undefined) page.append(renderBranchBar(roomId, overview, () => void load(basesByRoom.get(roomId))));
      if (overview.working.count || overview.ahead) page.append(renderCommitBox(roomId, overview, () => void load(basesByRoom.get(roomId))));
      page.append(renderChangeReview(roomId, overview));
      return;
    }
    if (overview.commits.length) {
      const commits = node("section", "workspace-section");
      const total = overview.commits_truncated ? `${overview.commits.length}+` : overview.commits.length;
      commits.append(node("h3", "", tr`Коммиты · ${total}`), limitedWorkspaceList(overview.commits, (commit) => {
        const item = workspaceButton("", () => void openCommit(commit), "workspace-commit-row");
        item.title = `${commit.short} · ${commit.subject}`;
        item.append(node("span", "workspace-item-name", commit.subject), node("time", "", relativeCommitDate(commit.date)));
        return item;
      }));
      page.append(commits);
    }
    if (overview.comparison) page.append(workspaceFileSection(tr("Изменения в коммитах"), overview.committed, (file) => void openFile(file, overview.comparison, false, draw)));
    page.append(workspaceFileSection(tr("Незакоммиченные файлы"), overview.working, (file) => void openFile(file, null, false, draw)));
    if (storage) page.append(storage);
  };

  const load = async (base) => {
    const revision = ++summaryRevision;
    page.replaceChildren(node("p", "empty-panel", tr("Загружаем сведения Git…")));
    try {
      const [result, projects] = await Promise.all([
        settingInvoke("workspace_git_overview", { roomId, base }),
        mode === "workspace" ? Promise.resolve().then(() => settingInvoke("projects_list")).catch(() => []) : []
      ]);
      if (!page.isConnected || revision !== summaryRevision) return;
      overview = result;
      project = projects.find((entry) => entry.room_ids.includes(roomId));
    } catch (error) {
      if (!page.isConnected || revision !== summaryRevision) return;
      overview = { message: errorText(error) };
    }
    draw();
  };
  void load(basesByRoom.get(roomId));
}

function initializeWorkspaceUi() {
  for (const [app, [name, icon]] of Object.entries(workspaceApps)) {
    const option = workspaceButton("", () => void launchWorkspace(app), "workspace-app-option");
    option.dataset.app = app;
    option.append(node("span", `workspace-app-icon ${icon}`), node("span", "", name));
    option.firstElementChild.setAttribute("aria-hidden", "true");
    $("launch-menu").append(option);
  }
  $("launch-workspace").addEventListener("click", () => void launchWorkspace(preferredWorkspaceApp));
  $("launch-menu-toggle").addEventListener("click", () => setLaunchMenu($("launch-menu").hidden));
  document.addEventListener("pointerdown", (event) => {
    if (!$("workspace-launcher").contains(event.target)) setLaunchMenu(false);
  });
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || $("launch-menu").hidden) return;
    event.preventDefault();
    setLaunchMenu(false);
    $("launch-menu-toggle").focus();
  }, true);
  $("open-changes").addEventListener("click", () => {
    const open = $("inspector-toggle").getAttribute("aria-expanded") === "true";
    if (open && panel === "changes") setPanelVisibility($("inspector"), false, $("open-changes"));
    else {
      setPanelVisibility($("inspector"), true, $("open-changes"));
      selectPanel("changes");
    }
  });
  $("expand-inspector").addEventListener("click", () => {
    const expanded = document.querySelector(".shell").classList.toggle("inspector-wide");
    const button = $("expand-inspector");
    button.setAttribute("aria-pressed", String(expanded));
    button.setAttribute("aria-label", expanded ? tr("Уменьшить панель") : tr("Расширить панель"));
    button.title = button.getAttribute("aria-label");
  });
  let frame = 0;
  feedScroll.addEventListener("scroll", () => {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      syncChatTimeline();
    });
  }, { passive: true });
}
