"use strict";

// Keep paths, never file contents, between visits to a room.
const projectPreviewPaths = new Map();

function renderProjectPreview(container, roomId, target) {
  const workspace = rooms.get(roomId)?.workspace;
  const root = node("section", "project-preview");
  root.setAttribute("aria-label", tr("Просмотр проекта"));
  container.replaceChildren(root);
  function status(message) {
    const text = node("p", "pp-status", message);
    text.setAttribute("role", "status");
    return text;
  }
  if (!workspace) {
    root.append(status(tr("Откройте чат с рабочей папкой для просмотра файлов.")));
    return;
  }
  const key = JSON.stringify([roomId, workspace]);
  const valid = () => root.isConnected && activeId === roomId && rooms.get(roomId)?.workspace === workspace;
  const parent = path => path.split("/").slice(0, -1).join("/");
  const folderName = workspaceName(workspace);
  let selected = projectPreviewPaths.get(key);
  if (target && !isWebUrl(target)) {
    const base = workspaceKey(workspace).replaceAll("\\", "/");
    selected = viewerPathOf(target).replaceAll("\\", "/").replace(/^\/\/\?\/|^\.\/|^\/(?=[a-z]:\/)/i, "");
    if (selected.toLowerCase().startsWith(base + "/")) selected = selected.slice(base.length + 1);
  }
  // Links from the chat may also point to its attachments or extra project folders.
  const relative = path => !/^(?:[a-z]:|\/)/i.test(path) && !path.split("/").includes("..");
  // Preserve a literal # in filenames when passing through viewerPathOf().
  const fileTarget = path => path.includes("#") ? "file://" + encodeURIComponent(path) : path;
  let directory = selected && relative(selected) ? parent(selected) : "";
  let generation = 0;
  const bar = node("div", "pp-bar");
  const files = workspaceButton(tr("Файлы"), () => {
    showFiles(nav.hidden);
    if (!nav.hidden) filter.focus();
  }, "pp-tool pp-files");
  files.prepend(preferenceIcon("projects"));
  files.setAttribute("aria-controls", "pp-nav");
  const pathLabel = node("strong", "pp-path", folderName);
  pathLabel.title = workspace;
  pathLabel.setAttribute("aria-live", "polite");
  const refresh = workspaceButton("", () => {
    if (selected) preview(selected);
    void load(directory, !selected);
  }, "pp-tool pp-refresh");
  refresh.title = tr("Обновить файлы и просмотр");
  refresh.setAttribute("aria-label", refresh.title);
  refresh.append(inspectorGlyph("reload"));
  bar.append(files, pathLabel, refresh);

  const body = node("div", "pp-content");
  const nav = node("nav", "pp-nav");
  nav.id = "pp-nav";
  nav.setAttribute("aria-label", tr("Файлы рабочей папки"));
  const dirBar = node("div", "pp-location");
  const up = workspaceButton("", () => void load(parent(directory)), "pp-tool pp-up");
  up.title = tr("Уровнем выше");
  up.setAttribute("aria-label", up.title);
  up.append(inspectorGlyph("up"));
  const folder = node("strong", "pp-folder");
  dirBar.append(up, folder);
  const filter = node("input", "pp-filter");
  filter.type = "search";
  filter.placeholder = tr("Найти в папке");
  filter.setAttribute("aria-label", filter.placeholder);
  const list = node("div", "pp-list");
  const empty = status(tr("Совпадений нет."));
  nav.append(dirBar, filter, list);
  const stage = node("div", "pp-stage");
  stage.append(status(tr("Выберите файл для просмотра.")));
  body.append(nav, stage);
  root.append(bar, body);

  function showFiles(open) {
    nav.hidden = !open;
    files.setAttribute("aria-expanded", String(open));
    files.disabled = !selected;
  }

  // When the list can no longer fit beside a preview, keep the open file visible.
  let wide = root.clientWidth >= 680;
  const resize = new ResizeObserver(() => {
    if (!root.isConnected) return resize.disconnect();
    const next = root.clientWidth >= 680;
    if (wide && !next && selected && !nav.contains(document.activeElement)) showFiles(false);
    wide = next;
  });
  resize.observe(root);

  async function previewText(path) {
    // The desktop reader checks size, encoding and sensitive content before displaying code.
    const view = node("div", "viewer-body viewer-text");
    stage.replaceChildren(view);
    view.append(status(tr("Читаем файл…")));
    try {
      const { text } = await settingInvoke("workspace_read_text", { roomId, path });
      if (!valid() || !view.isConnected) return;
      const pre = node("pre", "settings-code viewer-text");
      pre.tabIndex = 0;
      pre.setAttribute("aria-label", path);
      const highlighted = codeHighlight(text, path.split(".").at(-1), markdown.utils.escapeHtml);
      if (highlighted) pre.innerHTML = highlighted;
      else pre.textContent = text;
      view.replaceChildren(text ? pre : status(tr("Файл пуст.")));
    } catch (error) {
      if (!valid() || !view.isConnected) return;
      const message = status(errorText(error));
      const reveal = workspaceButton(tr("Показать в Проводнике"), async () => {
        reveal.disabled = true;
        try {
          await settingInvoke("workspace_reveal_file", {
            roomId, path: workspace.replace(/[\\/]+$/, "") + "/" + path, revealOnly: true
          });
        } catch (reason) {
          message.textContent = errorText(reason);
        } finally {
          reveal.disabled = false;
        }
      }, "pp-tool");
      message.append(reveal);
      view.replaceChildren(message);
    }
  }

  function preview(path) {
    selected = path;
    projectPreviewPaths.set(key, path);
    pathLabel.textContent = pathLabel.title = path;
    for (const entry of list.querySelectorAll(".pp-entry")) {
      if (entry.dataset.path === path) entry.setAttribute("aria-current", "true");
      else entry.removeAttribute("aria-current");
    }
    const file = fileTarget(path);
    const kind = viewerKind(file);
    if (relative(path) && (kind === "text" || kind === "other")) return void previewText(path);
    const view = renderViewerBody({ roomId, target: file, kind, title: viewerTitle(file) });
    if (kind === "page") {
      view.querySelector("iframe").setAttribute("sandbox", "");
      view.append(node("p", "pp-hint", tr("HTML без скриптов. Для запуска приложения откройте «Сайт».")));
    }
    stage.replaceChildren(view);
  }

  function choose(entry) {
    if (entry.kind === "directory") {
      filter.focus();
      void load(entry.path);
      return;
    }
    preview(entry.path);
    showFiles(root.clientWidth >= 680);
    if (nav.hidden) files.focus();
  }

  function filterEntries() {
    const query = filter.value.trim().toLocaleLowerCase();
    let count = 0;
    for (const button of list.querySelectorAll(".pp-entry")) {
      button.hidden = !button.title.toLocaleLowerCase().includes(query);
      if (!button.hidden) count++;
    }
    empty.hidden = !!count;
  }
  filter.oninput = filterEntries;
  filter.onkeydown = event => {
    if (event.key === "Enter" && !event.isComposing) {
      event.preventDefault();
      list.querySelector(".pp-entry:enabled:not([hidden])")?.click();
    }
  };
  nav.onkeydown = event => {
    if (event.key !== "Escape" || !selected || (event.target === filter && filter.value)) return;
    event.stopPropagation();
    showFiles(false);
    files.focus();
  };

  async function load(path, initial = false) {
    const id = ++generation;
    directory = path;
    folder.textContent = path || folderName;
    folder.title = path || workspace;
    up.hidden = !path;
    refresh.disabled = true;
    if (!initial) filter.value = "";
    list.replaceChildren(status(tr("Читаем папку…")));
    try {
      const { entries, truncated } = await settingInvoke("workspace_list", { roomId, directory });
      if (!valid() || id !== generation) return;
      const fragment = document.createDocumentFragment();
      for (const entry of entries) {
        const dir = entry.kind === "directory";
        const button = workspaceButton("", event => {
          // Второй щелчок по папке может прийти уже в новый список.
          if (event.detail <= 1) choose(entry);
        }, "pp-entry");
        button.title = entry.name;
        button.dataset.path = entry.path;
        button.disabled = entry.kind === "link";
        if (entry.path === selected) button.setAttribute("aria-current", "true");
        button.append(preferenceIcon(dir ? "projects" : "configs"), node("span", "", entry.name));
        if (dir) button.append(inspectorGlyph("forward"));
        else button.append(node("small", "", button.disabled ? tr("Ссылка") : fileSize(entry.size)));
        fragment.append(button);
      }
      if (entries.length) fragment.append(empty);
      else fragment.append(status(tr("Папка пуста.")));
      if (truncated) fragment.append(status(tr("Показана только часть файлов в папке.")));
      list.replaceChildren(fragment);
      list.scrollTop = 0;
      filterEntries();
      if (initial) {
        const files = entries.filter(entry => entry.kind === "file" && !entry.name.startsWith("."));
        const first = files.find(entry => viewerKind(fileTarget(entry.name)) === "model" && entry.size <= 32 * 1024 * 1024)
          || files.find(entry => ["image", "video", "audio"].includes(viewerKind(fileTarget(entry.name))))
          || files.find(entry => /^readme(?:\.md|\.txt)?$/i.test(entry.name));
        if (first) {
          preview(first.path);
          showFiles(root.clientWidth >= 680);
        }
      }
    } catch (error) {
      if (valid() && id === generation) list.replaceChildren(status(errorText(error)));
    } finally {
      if (id === generation) refresh.disabled = false;
    }
  }
  showFiles(!selected || (!target && root.clientWidth >= 680));
  if (selected) preview(selected);
  void load(directory, !selected);
}
