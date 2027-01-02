"use strict";

// ---- Просмотр в правой панели: фото, видео, звук, PDF, сайты, текст ----
const viewerTabs = new Map(); // id чата -> вкладки
let viewerCounter = 0;
const viewerExtensions = {
  image: ["png", "apng", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "ico", "avif"],
  model: ["glb", "gltf", "obj", "stl"],
  video: ["mp4", "webm", "mov", "m4v", "ogv"],
  audio: ["mp3", "wav", "ogg", "oga", "m4a", "flac", "aac", "opus"],
  pdf: ["pdf"],
  page: ["html", "htm", "xhtml"],
  text: ["txt", "md", "markdown", "json", "jsonl", "csv", "tsv", "log", "xml", "yml", "yaml", "toml", "ini", "rs", "js", "ts", "tsx", "jsx", "py", "css", "sh", "ps1", "bat", "c", "h", "cpp", "go", "java", "kt", "cs", "sql", "diff", "patch", "lock", "cfg", "conf", "env.example"]
};
const MAX_VIEWER_TEXT = 512 * 1024;

function isWebUrl(target) {
  return /^https?:\/\//i.test(target);
}

function viewerPathOf(target) {
  let text = String(target || "").trim();
  // В пути # допустим, в URL он отделяет фрагмент.
  if (/^file:\/\//i.test(text)) {
    text = text.replace(/^file:\/\/\/?/i, "").replace(/[?#].*$/, "");
    try { text = decodeURIComponent(text); } catch { /* оставим как есть */ }
  } else if (!isWebUrl(text)) text = text.replace(/#L\d+(?:-L?\d+)?$/i, "");
  return text;
}

function viewerKind(target) {
  const path = isWebUrl(target) ? new URL(target).pathname : viewerPathOf(target).replace(/\?.*$/, "");
  const extension = (path.match(/\.([A-Za-z0-9]+)$/)?.[1] || "").toLowerCase();
  for (const [kind, list] of Object.entries(viewerExtensions)) {
    if (list.includes(extension)) return kind;
  }
  if (isWebUrl(target)) return "web";
  return extension ? "other" : "text";
}

function viewerTitle(target) {
  if (isWebUrl(target)) {
    const url = new URL(target);
    const last = url.pathname.split("/").filter(Boolean).at(-1);
    if (!last || viewerKind(target) === "web") return url.host;
    try { return decodeURIComponent(last); } catch { return last; }
  }
  return viewerPathOf(target).split(/[\\/]/).filter(Boolean).at(-1) || tr("Файл");
}

function viewerSource(roomId, target, kind) {
  if (isWebUrl(target)) return target;
  return `${apiBase}/api/rooms/${encodeURIComponent(roomId)}/file?path=${encodeURIComponent(viewerPathOf(target))}&token=${apiKeys.files}`;
}

function normalizeViewerTarget(value) {
  const text = String(value || "").trim();
  if (!text) return "";
  if (isWebUrl(text) || /^file:\/\//i.test(text) || /^[A-Za-z]:[\\/]/.test(text) || /^[\\/.]/.test(text)) return text;
  // «example.com/page» без схемы
  const host = text.match(/^[\w-]+(?:\.[\w-]+)+(?=[/?#:]|$)/)?.[0];
  if (host && viewerKind(host) === "other") return `https://${text}`;
  return text;
}

function openInViewer(rawTarget, titleHint, roomId = toolRoom()) {
  const target = normalizeViewerTarget(rawTarget);
  if (!roomId || !target) return;
  if (roomId === activeId && window.mecodeViews?.isOpen() && !isWebUrl(target)) {
    window.mecodeViews.preview(target);
    return;
  }
  const tabs = viewerTabs.get(roomId) || [];
  let tab = tabs.find((item) => item.target === target);
  if (!tab) {
    tab = { id: `v${++viewerCounter}`, roomId, kind: viewerKind(target), title: titleHint && titleHint.length < 60 ? titleHint : viewerTitle(target), target };
    if (isWebUrl(target) && tab.kind === "web") tab.title = viewerTitle(target);
    if (tab.kind !== "web" && !isWebUrl(target)) tab.title = viewerTitle(target);
    tabs.push(tab);
    viewerTabs.set(roomId, tabs);
  }
  setPanelVisibility($("inspector"), true);
  if (!isWebUrl(target) && panel === "viewer:" + tab.id) $("panel-content").replaceChildren();
  selectPanel(`viewer:${tab.id}`);
}

function visibleViewerTabs() {
  // На доске видны файлы всех её чатов, даже если лента чата за краем экрана уже спит.
  const ids = new Set([activeId, ...openPanes().map(pane => pane.id), ...(window.mecodeCanvas?.rooms() || [])]);
  return [...ids].flatMap(id => viewerTabs.get(id) || []);
}

function closeViewerTab(tabId, roomId) {
  const tabs = viewerTabs.get(roomId) || [];
  viewerTabs.set(roomId, tabs.filter((tab) => tab.id !== tabId));
  if (panel === `viewer:${tabId}`) selectPanel("activity");
  else renderViewerTabs();
}

function renderViewerTabs() {
  const strip = $("viewer-tabs");
  const tabs = visibleViewerTabs();
  strip.replaceChildren();
  strip.hidden = !tabs.length;
  for (const tab of tabs) {
    const holder = node("span", "viewer-tab");
    const select = node("button", "", tab.title);
    select.type = "button";
    select.title = openPanes().length ? rooms.get(tab.roomId)?.title + " · " + tab.target : tab.target;
    select.dataset.panel = `viewer:${tab.id}`;
    select.setAttribute("aria-pressed", String(panel === `viewer:${tab.id}`));
    select.addEventListener("click", () => selectPanel(`viewer:${tab.id}`));
    const close = node("button", "viewer-close", "×");
    close.type = "button";
    close.setAttribute("aria-label", tr`Закрыть ${tab.title}`);
    close.addEventListener("click", () => closeViewerTab(tab.id, tab.roomId));
    holder.append(select, close);
    strip.append(holder);
  }
}

function openExternally(target) {
  const url = isWebUrl(target) ? target : null;
  if (!url) return;
  if (window.__TAURI__) settingInvoke("settings_open_url", { url }).catch((error) => showError("inline-error", error));
  else window.open(url, "_blank", "noopener");
}

function renderViewerPanel(content, tabId) {
  const tab = visibleViewerTabs().find((item) => item.id === tabId);
  if (tab && content.querySelector(".viewer-body")?.dataset.viewerId === tabId) return;
  content.replaceChildren();
  if (!tab) {
    queueMicrotask(() => selectPanel("activity"));
    return;
  }
  const bar = node("div", "viewer-bar");
  const label = node("small", "viewer-target", isWebUrl(tab.target) ? tab.target : viewerPathOf(tab.target));
  label.title = label.textContent;
  bar.append(label);
  if (isWebUrl(tab.target)) bar.append(settingsButton(tr("В браузере"), () => openExternally(tab.target), "icon-button viewer-action"));
  const reload = settingsButton("↻", () => {
    content.replaceChildren();
    renderViewerPanel(content, tabId);
  }, "icon-button viewer-action");
  reload.title = tr("Обновить");
  reload.setAttribute("aria-label", tr("Обновить"));
  bar.append(reload);
  const body = renderViewerBody(tab);
  body.dataset.viewerId = tabId;
  content.append(bar, body);
}

let viewerRequest = 0;
function renderViewerBody(tab) {
  const url = viewerSource(tab.roomId, tab.target, tab.kind);
  // WebView2 может повторно использовать ещё видимое изображение даже при Cache-Control: no-store.
  const source = isWebUrl(tab.target) ? url : url + "&view=" + ++viewerRequest;
  const body = node("div", `viewer-body viewer-${tab.kind}`);
  const failed = (text) => body.replaceChildren(node("p", "empty-panel", text));
  if (tab.kind === "model") {
    if (isWebUrl(tab.target)) failed(tr("Для просмотра 3D откройте модель из папки проекта."));
    else renderModelPreview(body, source, tab.target);
  } else if (tab.kind === "image") {
    const image = node("img", "viewer-image");
    image.alt = tab.title;
    image.src = source;
    image.addEventListener("error", () => failed(tr("Не удалось показать изображение. Файл недоступен или находится вне папок чата.")));
    body.append(image);
  } else if (tab.kind === "video") {
    const video = node("video", "viewer-media");
    video.controls = true;
    video.preload = "metadata";
    video.src = source;
    video.addEventListener("error", () => failed(tr("Не удалось воспроизвести видео. Формат может не поддерживаться.")));
    body.append(video);
  } else if (tab.kind === "audio") {
    const audio = node("audio", "viewer-audio");
    audio.controls = true;
    audio.src = source;
    audio.addEventListener("error", () => failed(tr("Не удалось воспроизвести звук.")));
    body.append(audio);
  } else if (tab.kind === "pdf" || tab.kind === "page" || tab.kind === "web") {
    const frame = node("iframe", "viewer-frame");
    frame.title = tab.title;
    frame.setAttribute("referrerpolicy", "no-referrer");
    if (tab.kind === "web") {
      frame.setAttribute("sandbox", "allow-scripts allow-same-origin allow-forms allow-popups allow-presentation");
      frame.allow = "fullscreen";
      body.append(node("p", "viewer-hint", tr("Если сайт не открылся, он запрещает показ во вложенных окнах. Нажмите «В браузере».")));
    }
    frame.src = source;
    body.append(frame);
  } else if (tab.kind === "text") {
    body.append(node("p", "empty-panel", tr("Загружаем…")));
    fetch(source).then(async (response) => {
      if (!response.ok) throw new Error(response.status === 403 ? tr("Файл вне папок чата или похож на секрет.") : tr("Файл не найден."));
      const text = await response.text();
      const pre = node("pre", "settings-code viewer-text", text.length > MAX_VIEWER_TEXT ? tr`${text.slice(0, MAX_VIEWER_TEXT)}\n… файл обрезан` : text);
      body.replaceChildren(pre);
    }).catch((error) => failed(errorText(error)));
  } else {
    failed(tr("Этот тип файла нельзя показать в панели."));
  }
  return body;
}

function renderBrowsePanel(content) {
  content.replaceChildren();
  const form = node("form", "viewer-browse");
  const input = node("input", "bb-input");
  input.type = "text";
  input.placeholder = tr("Адрес сайта или путь к файлу");
  input.setAttribute("aria-label", input.placeholder);
  const open = node("button", "send", tr("Открыть"));
  open.type = "submit";
  form.append(input, open);
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    if (input.value.trim()) openInViewer(input.value);
  });
  content.append(form, node("p", "empty-panel", tr("Откройте сайт, фото, видео, 3D-модель, PDF или файл из папки чата. Ссылки в ответах агентов тоже открываются здесь.")));
  queueMicrotask(() => input.focus());
}

function pictureName(target) {
  return viewerPathOf(target).split(/[\\/]/).at(-1).toLowerCase();
}

// Что умеет сохранять save_comfy_image.
const savedPictures = { png: "PNG", jpg: "JPEG", jpeg: "JPEG", webp: "WebP" };

async function savePicture(source) {
  const response = await fetch(source);
  if (!response.ok) throw new Error(tr("Файл картинки недоступен."));
  const blob = await response.blob();
  const url = await new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result);
    reader.onerror = () => reject(new Error(tr("Файл картинки не читается.")));
    reader.readAsDataURL(blob);
  });
  return settingInvoke("save_comfy_image", { bytes: url.slice(url.indexOf(",") + 1) });
}

function pictureRevealLabel() {
  return globalThis.MECODE_OS === "linux" ? tr("Показать в папке") : tr("Показать в Проводнике");
}

function canRevealPicture(roomId, path) {
  return Boolean(window.__TAURI__?.core?.invoke && roomId && path && !isWebUrl(path));
}

function revealPicture(roomId, path) {
  return settingInvoke("workspace_reveal_file", {roomId, path: viewerPathOf(path), revealOnly: true});
}

function openChatPicture(roomId, path, name) {
  openGallery([{name, roomId, path, src: () => viewerSource(roomId, path, "image")}], 0, tr("Просмотр фото"));
}

// Крупная картинка в ответе агента: клик открывает оригинал поверх окна.
function chatPicture(roomId, target, label, failed) {
  const card = node("figure", "chat-picture");
  const source = viewerSource(roomId, target, "image");
  const actions = node("div", "chat-picture-actions");
  const format = savedPictures[pictureName(target).split(".").at(-1)];
  if (format && window.__TAURI__) {
    const save = settingsButton(tr`Скачать картинку в оригинальном качестве (${format})`, async () => {
      save.disabled = true;
      try {
        await savePicture(source);
        showError("inline-error", null);
      } catch (error) {
        showError("inline-error", error);
      } finally {
        save.disabled = false;
      }
    }, "chat-picture-save");
    actions.append(save);
  }
  if (canRevealPicture(roomId, target)) {
    const text = pictureRevealLabel();
    const reveal = messageTool(text, text, () => revealPicture(roomId, target), roomId);
    reveal.className = "chat-picture-reveal";
    reveal.prepend(icon("folder"));
    actions.append(reveal);
  }
  if (actions.childElementCount) card.append(actions);
  const image = node("img");
  image.alt = label;
  image.loading = "lazy";
  image.addEventListener("error", () => failed ? card.replaceWith(failed()) : card.remove(), { once: true });
  image.addEventListener("load", () => {
    // Картинка появилась в последнем ответе и сдвинула его конец за край окна.
    const scroll = card.closest(".feed-scroll");
    if (!scroll || card.closest(".message")?.nextElementSibling) return;
    const gap = scroll.scrollHeight - scroll.clientHeight - scroll.scrollTop;
    if (gap <= card.offsetHeight + 90) scroll.scrollTop = scroll.scrollHeight;
  }, { once: true });
  image.src = source;
  const open = settingsButton("", () => openChatPicture(roomId, target, label), "chat-picture-open");
  open.title = tr`Открыть крупно: ${label}`;
  open.setAttribute("aria-label", open.title);
  const expand = node("span", "chat-picture-expand");
  expand.append(icon("expand"));
  open.append(image, expand);
  card.append(open);
  return card;
}

const MAX_CHAT_PICTURES = 8;

// Показывает картинки, на которые агент сослался в тексте: ![подпись](путь) или обычной ссылкой.
// Возвращает имена вложений, которые уже видны в тексте.
function decorateMessageMedia(root, roomId = activeId, files = []) {
  const attached = new Map(files.filter((file) => file.is_image && file.path).map((file) => [file.name.toLowerCase(), file]));
  const shown = new Set();
  const seen = new Set();
  const last = new Map(); // блок текста -> последняя картинка под ним
  for (const mark of root.querySelectorAll("[data-picture]")) {
    const inline = mark.classList.contains("markdown-picture");
    const file = attached.get(pictureName(mark.dataset.picture));
    // Нарисованное уже стоит под ответом: ссылка на него или на копию была бы повтором.
    if (!inline && attached.size) continue;
    const target = file?.path || mark.dataset.picture;
    if (seen.has(target) || seen.size >= MAX_CHAT_PICTURES) continue;
    seen.add(target);
    if (file) shown.add(file.name);
    const label = mark.textContent.trim() || viewerTitle(target);
    const card = chatPicture(roomId, target, label, inline ? () => node("p", "chat-picture-missing", tr`${label} (файл недоступен)`) : null);
    const block = mark.closest("li, table, p, h1, h2, h3, h4, h5, h6") || mark;
    if (block.tagName === "LI") block.append(card);
    else (last.get(block) || block).after(card);
    last.set(block, card);
    if (!inline) continue;
    mark.remove();
    if (block.tagName === "P" && !block.textContent.trim()) block.hidden = true;
  }
  return shown;
}

document.addEventListener("click", (event) => {
  const link = event.target.closest?.("a[href]");
  if (!link || !link.closest("#feed, #live-drafts, .viewer-body")) return;
  const href = link.getAttribute("href") || "";
  if (!href || href.startsWith("#")) return;
  if (/^(mailto|tel|javascript):/i.test(href)) {
    event.preventDefault();
    return;
  }
  event.preventDefault();
  if (event.ctrlKey && isWebUrl(href)) {
    openExternally(href);
    return;
  }
  openInViewer(href, link.textContent.trim());
});
