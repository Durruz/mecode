"use strict";
// P3: обзор параллельных задач, выбор базы и подготовка окружения worktree.

const taskStatusNames = {
  working: tr("В работе"),
  queued: tr("В очереди"),
  done: tr("Готово"),
  failed: tr("Ошибка"),
  canceled: tr("Отменено"),
  interrupted: tr("Прервано"),
  idle: tr("Ожидает")
};

function taskRoom(task) {
  return rooms.get(task.room_id);
}

function foldTaskTools(title, card) {
  const fold = node('details', 'task-fold');
  fold.append(node('summary', '', title), card);
  return fold;
}
function taskFolderKey(path) {
  return String(path || '').replaceAll('\\','/').replace(/\/+$/, '').toLowerCase();
}
function taskRuns(tasks, source) {
  const card = node('section', 'runs');
  const head = node('div', 'runs-head');
  const local = taskFolderKey(source?.workspace);
  const scope = settingsSelect([['local',tr('Эта папка')],['all',tr('Все папки')]], local ? 'local' : 'all');
  scope.disabled = !local;
  scope.setAttribute('aria-label',tr('Показать чаты по папке'));
  const heading = node('h4');
  head.append(heading, scope);
  const list = node('div','run-list');
  function update() {
    const rows = tasks.filter(task => scope.value === 'all' || taskFolderKey(task.workspace) === local);
    heading.textContent = tr`Чаты · ${rows.length}`;
    list.replaceChildren();
    if (!rows.length) list.append(node('p','metric-sub',tr('Чатов пока нет.')));
    for (const task of rows) {
      const entry = node('div','run-entry');
      const open = node('button','run-link');
      open.type = 'button';
      open.onclick = () => selectRoom(task.room_id);
      open.setAttribute('aria-current',String(task.room_id === source?.id));
      const title = task.title || tr('Без названия');
      const status = taskStatusNames[task.status] || task.status;
      const agent = providerInfo.get(task.agent)?.name || names[task.agent] || (task.agent === 'all' ? tr('Все') : tr('Агент'));
      const where = scope.value === 'all' ? shortWorkspace(task.workspace) : '';
      const desc = [agent, where, task.branch].filter(Boolean).join(' · ');
      open.title = [title, task.workspace, task.branch, task.agent].filter(Boolean).join(' · ');
      open.setAttribute('aria-label', tr`Открыть чат: ${title}, ${desc}, ${status}`);
      open.append(node('strong','',title),node('span',`run-state ${task.status}`,status),node('small','',desc));
      entry.append(open);
      if (task.last_error) entry.append(node('p','task-error',task.last_error));
      if (task.setup) entry.append(node('small','task-setup',tr`Подготовка: ${task.setup}`));
      list.append(entry);
    }
  }
  scope.onchange = update;
  update();
  card.append(head,list);
  return card;
}

async function renderTasksPanel(content) {
  if (panel !== "tasks") return;
  const loading = node("p", "empty-panel", tr("Загружаем задачи…"));
  content.replaceChildren(loading);
  const currentRequest = () => panel === "tasks" && loading.parentNode === content;
  let tasks;
  try {
    tasks = await settingInvoke("tasks_overview");
  } catch (error) {
    if (currentRequest()) content.replaceChildren(node("p", "empty-panel", errorText(error)));
    return;
  }
  if (!currentRequest()) return;
  const page = node("div", "tasks-panel");
  const source = rooms.get(toolRoom());
  const status = node("p", "settings-status");
  status.setAttribute("role", "status");

  const createCard = bbCard();
  let canCreate = Boolean(source?.workspace);
  const base = node("select", "bb-select");
  addOption(base, "", tr("Текущий HEAD"));
  if (source?.workspace) {
    try {
      const overview = await settingInvoke("workspace_git_overview", { roomId: source.id, base: null });
      if (overview.repository === false) {
        canCreate = false;
        createCard.append(node("p", "settings-note", overview.message || tr("Исходный чат вне Git: worktree недоступен.")));
      } else {
        for (const branch of overview.branches || []) addOption(base, branch.id, branch.label || branch.id);
      }
    } catch {
      // Git-обзор недоступен: остаётся HEAD.
    }
  }
  if (!currentRequest()) return;
  page.dataset.taskRoom = source?.id || "";
  if (source) {
    const entry = node('div', 'team-launch');
    const text = node('div');
    text.append(node('strong','',tr('Команда')), node('small','',modeTexts.team));
    // Пока чат держит режим, режим не меняют: работа идёт, её не перебивают.
    const pick = settingsButton(tr('Выбрать'), () => pickChatMode('team', modePlace(source.id)), 'bb-button');
    pick.disabled = Boolean(Object.values(modes).some(item => item.holds?.(source)));
    entry.append(text, pick);
    page.append(entry, renderTaskBoard(source));
  }
  const create = settingsButton(tr("Создать рабочую копию"), async () => {
    if (!source?.workspace) {
      status.textContent = tr("Сначала выберите чат с рабочей папкой.");
      return;
    }
    create.disabled = true;
    status.textContent = "";
    try {
      const room = await settingInvoke("workspace_create_worktree", {
        roomId: source.id,
        branchPrefix: settingsPreferences.branchPrefix,
        base: base.value || null
      });
      applyEvent({ type: "room_updated", room });
      if (typeof selectRoom === "function") selectRoom(room.id);
      if (panel === "tasks") await renderTasksPanel(content);
    } catch (error) {
      status.textContent = errorText(error);
      create.disabled = false;
    }
  }, "bb-button");
  if (canCreate) {
    base.setAttribute('aria-label',tr('Базовая ветка'));
    createCard.append(bbRow(tr('Базовая ветка'), '', base), create,
      node('p','settings-note',tr('Новая ветка откроется в отдельной папке. Незакоммиченные правки останутся в исходной.')));
  }
  if (source?.workspace) {
    page.append(foldTaskTools(tr('Отдельная ветка Git'),createCard));
  } else {
    page.append(node('p','metric-sub',tr('Выберите чат с папкой, чтобы составить план или создать ветку.')));
  }
  page.append(taskRuns(tasks, source));

  if (source) {
    const prepCard = bbCard();
    const current = tasks.find((task) => task.room_id === source.id);
    const command = node("input", "bb-input");
    command.value = current?.setup || "";
    command.placeholder = tr("например, npm ci");
    const output = node("pre", "preview-logs task-prep-output");
    output.textContent = tr("Вывод подготовки появится здесь.");
    const save = settingsButton(tr("Сохранить команду"), async () => {
      try {
        await settingInvoke("tasks_set_setup", { roomId: source.id, command: command.value });
        status.textContent = tr("Команда подготовки сохранена для проекта.");
      } catch (error) {
        status.textContent = errorText(error);
      }
    }, "bb-button");
    let lastPrepare = null;
    const run = settingsButton(tr("Подготовить / повторить"), async () => {
      run.disabled = true;
      status.textContent = tr("Подготовка выполняется…");
      try {
        lastPrepare = await settingInvoke("tasks_prepare", { roomId: source.id });
        output.textContent = lastPrepare.output || (lastPrepare.success ? tr("Готово без вывода.") : tr("Команда завершилась без вывода."));
        status.textContent = lastPrepare.success
          ? tr("Подготовка завершена.")
          : lastPrepare.timed_out
            ? tr("Подготовка остановлена по тайм-ауту.")
            : tr`Подготовка завершилась с кодом ${lastPrepare.code ?? "?"}.`;
      } catch (error) {
        status.textContent = errorText(error);
      } finally {
        run.disabled = false;
      }
    }, "bb-button");
    prepCard.append(
      bbRow(tr("Команда проекта"), tr("Запускается в рабочей папке выбранной задачи. Повтор начинает подготовку заново."), command),
      save,
      run,
      output
    );
    page.append(foldTaskTools(tr('Подготовка окружения'),prepCard));
  }

  page.append(status);
  content.replaceChildren(page);
}

function initializeTasksUi() {
  const button = document.getElementById("open-tasks");
  if (!button) return;
  button.addEventListener("click", () => {
    const open = document.getElementById("inspector-toggle")?.getAttribute("aria-expanded") === "true";
    if (open && panel === "tasks") setPanelVisibility(document.getElementById("inspector"), false, button);
    else {
      setPanelVisibility(document.getElementById("inspector"), true, button);
      selectPanel("tasks");
    }
  });
}

initializeTasksUi();
