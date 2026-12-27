"use strict";

// A settings selection never moves the composer to another conversation.
let settingsWorkspaceKey = "";
function settingsPath(path) {
  return String(path || '').replace(/^\\\\\?\\UNC\\/i, '\\\\').replace(/^\\\\\?\\/, '');
}
function settingsFolderLabels(options) {
  const counts = new Map();
  for (const {name} of options.values()) counts.set(name, (counts.get(name) || 0) + 1);
  return [...options].map(([key,item]) => [key, counts.get(item.name)>1
    ? `${item.name} · ${settingsPath(item.workspace)}` : item.name]);
}
function settingsWorkspaceOptions(projects) {
  const options = new Map();
  for (const project of projects) {
    options.set(workspaceKey(project.workspace), { ...project, registered: true });
  }
  for (const room of rooms.values()) {
    if (!room.workspace || (room.archived && room.id !== activeId)) continue;
    const key = workspaceKey(room.workspace);
    if (!options.has(key)) options.set(key, {
      name: room.workspace.split(/[\\/]/).filter(Boolean).pop() || room.workspace,
      workspace: room.workspace, available: true, registered: false
    });
    const folder = options.get(key);
    if (!folder.roomId || room.id === activeId) folder.roomId = room.id;
  }
  return options;
}
function settingsWorkspaceSelection(options) {
  const current = rooms.get(activeId)?.workspace;
  return options.get(settingsWorkspaceKey) || (current && options.get(workspaceKey(current))) || options.values().next().value;
}
function prefsLink(label, id) {
  return settingsButton(label, () => void openSettingsSection(id), "bb-button");
}
function settingsHint(title, text, action = null) {
  return bbCard(null, bbRow(title, text, action));
}
async function renderWorkspaceScope(page, id) {
  const options = settingsWorkspaceOptions(await settingInvoke("projects_list"));
  if (!page.isConnected) return;
  const folder = settingsWorkspaceSelection(options);
  if (folder) {
    const select = settingsSelect(settingsFolderLabels(options),workspaceKey(folder.workspace));
    select.className = 'bb-select';
    select.setAttribute('aria-label', tr('Рабочая папка'));
    select.addEventListener('change', () => {
      settingsWorkspaceKey = select.value;
      void openSettingsSection(id);
    });
    const scope = bbRow(tr('Рабочая папка'), settingsPath(folder.workspace), select);
    scope.classList.add('pref-scope');
    page.append(bbCard(null, scope));
    if (!folder.available || !folder.roomId) {
      const start = settingsButton(tr('Создать чат'), async () => {
        start.disabled = true;
        try {
          const room = await createQuickChat(folder.workspace);
          if (page.isConnected && room) await openSettingsSection(id);
          else if (!room) showError('settings-error', $('inline-error').textContent || tr('Не удалось создать чат. Проверьте подключение.'));
        } finally { start.disabled = false; }
      }, 'bb-button');
      page.append(folder.available ? settingsHint(tr('Нужен чат в этой папке'), tr('Откройте проект в новом чате, чтобы работать с его файлами и памятью.'),start)
        : settingsHint(tr('Папка недоступна'), tr('Проверьте путь или добавьте другую папку.'), prefsLink(tr('Проекты'),'projects')));
    }
  } else {
    page.append(settingsHint(tr('Нет рабочей папки'), tr('Добавьте папку проекта или откройте чат с файлами.'), prefsLink(tr('Перейти к проектам'),'projects')));
  }
  const roomId = folder?.available && folder.roomId;
  const content = node('div', 'workspace-page-body');
  page.append(content);
  if (id === 'memory') {
    if (roomId) content.append(settingsHint(tr('Общая память агентов'), tr('Заметки, карта проекта и контекст выбранной папки.'),
      settingsButton(tr('Открыть память'), () => openProjectMemory(roomId), 'bb-button')));
    content.append(node('h4','bb-card-title',tr('Личная библиотека')),node('p','settings-note',tr('Эти записи доступны во всех чатах. Вставляйте их в сообщение вручную.')));
    await renderLibrarySettings(content, 'memory');
  } else if (id === 'git') await renderGitSettings(content,roomId);
  else if (roomId && id === 'files') await renderWorkspaceFiles(content,'',undefined,roomId);
  else if (roomId && id === 'pull-requests') await renderPullRequestSettings(content,roomId);
}
function appendWorkspaceFolders(page, projects, reload, fail) {
  const folders = [...settingsWorkspaceOptions(projects).values()].filter(folder => !folder.registered);
  if (!folders.length) return;
  const rows = folders.map(folder => {
    const add = settingsButton(tr('В проекты'),async () => {
      add.disabled = true;
      try {
        await settingInvoke('projects_register',{workspace:folder.workspace,name:null});
        settingsWorkspaceKey = workspaceKey(folder.workspace);
        projectToOpen = folder.workspace;
        await reload();
      } catch(error) {fail(error);add.disabled=false;}
    }, 'bb-button');
    return bbRow(folder.name,settingsPath(folder.workspace),add);
  });
  page.append(bbCard(tr('Папки из чатов'),...rows));
}
