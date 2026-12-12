"use strict";
// P3: обзор параллельных задач, выбор базы и подготовка окружения worktree.

const taskStatusNames = {
  working: "В работе",
  queued: "В очереди",
  done: "Готово",
  failed: "Ошибка",
  canceled: "Отменено",
  interrupted: "Прервано",
  idle: "Ожидает"
};

function taskRoom(task) {
  return rooms.get(task.room_id);
}

async function renderTasksPanel(content) {
  if (panel !== "tasks") return;
  const loading = node("p", "empty-panel", "Загружаем задачи…");
  content.replaceChildren(loading);
  const currentRequest = () => panel === "tasks" && loading.parentNode === content;
  let tasks;
  try {
    tasks = await settingInvoke("tasks_overview");
  } catch (error) {
    if (currentRequest()) content.replaceChildren(node("p", "empty-panel", error?.message || String(error)));
    return;
  }
  if (!currentRequest()) return;
  const page = node("div", "tasks-panel");
  const source = rooms.get(activeId);
  const status = node("p", "settings-status");
  status.setAttribute("role", "status");

  const createCard = bbCard("Новая изолированная задача");
  const base = node("select", "bb-select");
  addOption(base, "", "Текущий HEAD");
  if (source?.workspace) {
    try {
      const overview = await settingInvoke("workspace_git_overview", { roomId: source.id, base: null });
      if (overview.repository === false) {
        createCard.append(node("p", "settings-note", overview.message || "Исходный чат вне Git: worktree недоступен."));
      } else {
        for (const branch of overview.branches || []) addOption(base, branch.id, branch.label || branch.id);
      }
    } catch {
      // Git-обзор недоступен: остаётся HEAD.
    }
  }
  if (!currentRequest()) return;
  page.dataset.taskRoom = source?.id || "";
  if (source) page.append(renderTaskBoard(source));
  const create = settingsButton("Создать задачу от выбранной базы", async () => {
    if (!source?.workspace) {
      status.textContent = "Сначала выберите чат с рабочей папкой.";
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
      status.textContent = error?.message || String(error);
      create.disabled = false;
    }
  }, "bb-button");
  createCard.append(
    bbRow("Исходный чат", source ? `${source.title} · ${source.workspace}` : "Не выбран", null),
    bbRow("Базовая ветка", "Новая ветка начнётся от выбранного коммита. Незакоммиченные изменения остаются в исходной папке.", base),
    create,
    node("p", "settings-note", "Создание worktree не отправляет ветку и не публикует PR.")
  );
  page.append(createCard);

  const listCard = bbCard("Задачи проекта");
  const list = node("div", "tasks-list");
  if (!tasks.length) list.append(node("p", "empty-panel", "Задач пока нет."));
  for (const task of tasks) {
    const card = node("section", "task-card");
    const top = node("div", "task-card-top");
    const title = node("div", "bb-row-text");
    title.append(
      node("strong", "", task.title || "Без названия"),
      node("small", "", `${task.agent} · ${task.branch || "без ветки"} · ${task.workspace}`)
    );
    top.append(title, node("span", `task-status ${task.status}`, taskStatusNames[task.status] || task.status));
    card.append(top);
    if (task.last_error) card.append(node("p", "task-error", task.last_error));
    const actions = node("div", "task-actions");
    actions.append(settingsButton("Открыть чат", () => {
      if (typeof selectRoom === "function") selectRoom(task.room_id);
    }, "bb-button"));
    if (task.setup) actions.append(node("small", "task-setup", `Подготовка: ${task.setup}`));
    card.append(actions);
    list.append(card);
  }
  listCard.append(list);
  page.append(listCard);

  if (source) {
    const prepCard = bbCard("Подготовка окружения");
    const current = tasks.find((task) => task.room_id === source.id);
    const command = node("input", "bb-input");
    command.value = current?.setup || "";
    command.placeholder = "например, npm ci";
    const output = node("pre", "preview-logs task-prep-output");
    output.textContent = "Вывод подготовки появится здесь.";
    const save = settingsButton("Сохранить команду", async () => {
      try {
        await settingInvoke("tasks_set_setup", { roomId: source.id, command: command.value });
        status.textContent = "Команда подготовки сохранена для проекта.";
      } catch (error) {
        status.textContent = error?.message || String(error);
      }
    }, "bb-button");
    let lastPrepare = null;
    const run = settingsButton("Подготовить / повторить", async () => {
      run.disabled = true;
      status.textContent = "Подготовка выполняется…";
      try {
        lastPrepare = await settingInvoke("tasks_prepare", { roomId: source.id });
        output.textContent = lastPrepare.output || (lastPrepare.success ? "Готово без вывода." : "Команда завершилась без вывода.");
        status.textContent = lastPrepare.success
          ? "Подготовка завершена."
          : lastPrepare.timed_out
            ? "Подготовка остановлена по тайм-ауту."
            : `Подготовка завершилась с кодом ${lastPrepare.code ?? "?"}.`;
      } catch (error) {
        status.textContent = error?.message || String(error);
      } finally {
        run.disabled = false;
      }
    }, "bb-button");
    prepCard.append(
      bbRow("Команда проекта", "Запускается в рабочей папке выбранной задачи. Повтор начинает подготовку заново.", command),
      save,
      run,
      output
    );
    page.append(prepCard);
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
