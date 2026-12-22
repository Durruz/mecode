"use strict";

// ---- Просмотр в правой панели: фото, видео, звук, PDF, сайты, текст ----
const viewerTabs = new Map(); // id чата -> вкладки
let viewerCounter = 0;
const viewerExtensions = {
  image: ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "ico", "avif"],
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
  text = text.replace(/[#?].*$/, (rest) => (/^[#]/.test(rest) ? "" : rest));
  if (/^file:\/\//i.test(text)) {
    text = text.replace(/^file:\/\/\/?/i, "");
    try { text = decodeURIComponent(text); } catch { /* оставим как есть */ }
  }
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
  return viewerPathOf(target).split(/[\\/]/).filter(Boolean).at(-1) || "Файл";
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

function openInViewer(rawTarget, titleHint, roomId = activeId) {
  const target = normalizeViewerTarget(rawTarget);
  if (!roomId || !target) return;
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
  selectPanel(`viewer:${tab.id}`);
}

function visibleViewerTabs() {
  const tabs = viewerTabs.get(activeId) || [];
  return tabs.concat(chatPanes.flatMap(pane => pane.id ? viewerTabs.get(pane.id) || [] : []));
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
    select.title = chatPanes.some(pane => pane.id) ? rooms.get(tab.roomId)?.title + " · " + tab.target : tab.target;
    select.dataset.panel = `viewer:${tab.id}`;
    select.setAttribute("aria-pressed", String(panel === `viewer:${tab.id}`));
    select.addEventListener("click", () => selectPanel(`viewer:${tab.id}`));
    const close = node("button", "viewer-close", "×");
    close.type = "button";
    close.setAttribute("aria-label", `Закрыть ${tab.title}`);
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
  content.replaceChildren();
  if (!tab) {
    queueMicrotask(() => selectPanel("activity"));
    return;
  }
  const source = viewerSource(tab.roomId, tab.target, tab.kind);
  const bar = node("div", "viewer-bar");
  const label = node("small", "viewer-target", isWebUrl(tab.target) ? tab.target : viewerPathOf(tab.target));
  label.title = label.textContent;
  bar.append(label);
  if (isWebUrl(tab.target)) bar.append(settingsButton("В браузере", () => openExternally(tab.target), "icon-button viewer-action"));
  const reload = settingsButton("↻", () => renderViewerPanel(content, tabId), "icon-button viewer-action");
  reload.title = "Обновить";
  reload.setAttribute("aria-label", "Обновить");
  bar.append(reload);
  const body = node("div", `viewer-body viewer-${tab.kind}`);
  const failed = (text) => body.replaceChildren(node("p", "empty-panel", text));
  if (tab.kind === "image") {
    const image = node("img", "viewer-image");
    image.alt = tab.title;
    image.src = source;
    image.addEventListener("error", () => failed("Не удалось показать изображение. Файл недоступен или находится вне папок чата."));
    body.append(image);
  } else if (tab.kind === "video") {
    const video = node("video", "viewer-media");
    video.controls = true;
    video.preload = "metadata";
    video.src = source;
    video.addEventListener("error", () => failed("Не удалось воспроизвести видео. Формат может не поддерживаться."));
    body.append(video);
  } else if (tab.kind === "audio") {
    const audio = node("audio", "viewer-audio");
    audio.controls = true;
    audio.src = source;
    audio.addEventListener("error", () => failed("Не удалось воспроизвести звук."));
    body.append(audio);
  } else if (tab.kind === "pdf" || tab.kind === "page" || tab.kind === "web") {
    const frame = node("iframe", "viewer-frame");
    frame.title = tab.title;
    frame.setAttribute("referrerpolicy", "no-referrer");
    if (tab.kind === "web") {
      frame.setAttribute("sandbox", "allow-scripts allow-same-origin allow-forms allow-popups allow-presentation");
      frame.allow = "fullscreen";
      body.append(node("p", "viewer-hint", "Если сайт не открылся, он запрещает показ во вложенных окнах. Нажмите «В браузере»."));
    }
    frame.src = source;
    body.append(frame);
  } else if (tab.kind === "text") {
    body.append(node("p", "empty-panel", "Загружаем…"));
    fetch(source).then(async (response) => {
      if (!response.ok) throw new Error(response.status === 403 ? "Файл вне папок чата или похож на секрет." : "Файл не найден.");
      const text = await response.text();
      const pre = node("pre", "settings-code viewer-text", text.length > MAX_VIEWER_TEXT ? `${text.slice(0, MAX_VIEWER_TEXT)}\n… файл обрезан` : text);
      body.replaceChildren(pre);
    }).catch((error) => failed(error.message || String(error)));
  } else {
    failed("Этот тип файла нельзя показать в панели.");
  }
  content.append(bar, body);
}

function renderBrowsePanel(content) {
  content.replaceChildren();
  const form = node("form", "viewer-browse");
  const input = node("input", "bb-input");
  input.type = "text";
  input.placeholder = "Адрес сайта или путь к файлу";
  input.setAttribute("aria-label", input.placeholder);
  const open = node("button", "send", "Открыть");
  open.type = "submit";
  form.append(input, open);
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    if (input.value.trim()) openInViewer(input.value);
  });
  content.append(form, node("p", "empty-panel", "Откройте сайт, фото, видео, PDF или файл из папки чата. Ссылки в ответах агентов тоже открываются здесь."));
  queueMicrotask(() => input.focus());
}

function isLocalMediaSource(value) {
  return value && !isWebUrl(value) && !/^(data|blob|javascript):/i.test(value);
}

// Картинки из ответов агентов: локальные пути показываем через сервер, клик открывает в панели.
function decorateMessageMedia(root, roomId = activeId) {
  for (const image of root.querySelectorAll("img")) {
    const original = image.getAttribute("src") || "";
    if (isLocalMediaSource(original)) image.src = viewerSource(roomId, original, "image");
    image.classList.add("message-image");
    image.addEventListener("click", () => openInViewer(original, undefined, roomId));
  }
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
