"use strict";
// P4: общие файлы проекта и быстрый переход к результатам чата.

function projectFilesWorkspace() {
  return rooms.get(activeId)?.workspace || "";
}

async function renderProjectFilesPanel(content) {
  if (panel !== "project-files") return;
  const room = rooms.get(activeId);
  if (!room) {
    content.replaceChildren(node("p", "empty-panel", "Выберите чат проекта."));
    return;
  }
  const workspace = projectFilesWorkspace();
  const page = node("div", "project-files-panel");
  const status = node("p", "settings-status");
  status.setAttribute("role", "status");
  const list = node("div", "project-files-list");
  content.replaceChildren(page);
  page.append(
    bbCard("Файлы проекта",
      bbRow("Проект", workspace, null),
      node("p", "settings-note", "Файлы доступны всем чатам с этой рабочей папкой. Копия хранится в данных Mecode; другой проект её не видит."),
      list,
      node("p", "settings-note", "Результаты и версии Markdown ведутся в существующем хранилище артефактов."),
      status),
    (() => {
      const actions = node("div", "project-files-actions");
      actions.append(settingsButton("Добавить файл…", () => void addProjectFile(workspace, status, () => renderProjectFilesPanel(content)), "bb-button"));
      actions.append(settingsButton("Открыть результаты", () => void openArtifacts(), "bb-button"));
      return actions;
    })()
  );

  try {
    const files = await settingInvoke("project_files_list", { workspace });
    list.replaceChildren();
    if (!files.length) list.append(node("p", "empty-panel", "Файлов пока нет."));
    for (const file of files) {
      const row = node("div", "project-file");
      const text = node("div", "bb-row-text");
      text.append(node("strong", "", file.name), node("small", "", `${Math.ceil(file.size / 1024)} КиБ · ${new Date(file.added_at).toLocaleString()}`));
      const attach = settingsButton("В чат", async () => {
        try {
          const attachment = await settingInvoke("project_file_attach", {
            workspace,
            fileId: file.id,
            roomId: room.id
          });
          addProjectFileToDraft(room.id, attachment);
          status.textContent = `Файл «${file.name}» прикреплён к текущему чату.`;
        } catch (error) {
          status.textContent = error?.message || String(error);
        }
      }, "bb-button");
      const remove = settingsButton("Удалить", async () => {
        if (!await confirmChatAction("Удалить файл из проекта?", file.name, "Удалить")) return;
        try {
          await settingInvoke("project_file_remove", { workspace, fileId: file.id });
          await renderProjectFilesPanel(content);
        } catch (error) {
          status.textContent = error?.message || String(error);
        }
      }, "bb-button");
      row.append(text, attach, remove);
      list.append(row);
    }
  } catch (error) {
    status.textContent = error?.message || String(error);
  }
}

function addProjectFileToDraft(roomId, attachment) {
  if (!rooms.has(roomId)) return;
  const previous = pendingFiles.get(roomId) || [];
  if (previous.some((entry) => entry.id === attachment.id)) return;
  pendingFiles.set(roomId, [...previous, {
    id: attachment.id,
    file: { name: attachment.name, size: attachment.size }
  }]);
  if (activeId === roomId) {
    renderDraftFiles();
    renderControls();
  }
}

async function addProjectFile(workspace, status, refresh) {
  try {
    const path = await window.__TAURI__.dialog.open({ multiple: false });
    if (!path) return;
    const file = await settingInvoke("project_file_add", { workspace, source: path });
    status.textContent = `Добавлен файл «${file.name}».`;
    await refresh();
  } catch (error) {
    status.textContent = error?.message || String(error);
  }
}

function initializeProjectFilesUi() {
  const button = document.getElementById("open-project-files");
  if (!button) return;
  button.addEventListener("click", () => {
    const open = document.getElementById("inspector-toggle")?.getAttribute("aria-expanded") === "true";
    if (open && panel === "project-files") setPanelVisibility(document.getElementById("inspector"), false, button);
    else {
      setPanelVisibility(document.getElementById("inspector"), true, button);
      selectPanel("project-files");
    }
  });
}

initializeProjectFilesUi();
