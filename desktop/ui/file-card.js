"use strict";
// Готовый файл в ответе агента: карточка с типом, именем и размером. Щелчок сразу его открывает.
// Чем открыть файл, которого окно не показывает само, решает приложение (launcher.rs): чужая программа сначала спросит.

const fileCards = (() => {
  // Такой файл агент сделал для человека, где бы ни стояла ссылка. Код и тексты среди фразы остаются ссылками.
  const documents = "pdf doc docx odt rtf xls xlsx ods csv ppt pptx odp epub fb2 djvu".split(" ");
  const archives = "zip 7z rar tar gz tgz xz bz2 zst".split(" ");
  const programs = "exe msi msix msixbundle appx appxbundle appimage".split(" ");
  const media = "mp3 wav ogg m4a flac mp4 webm mov mkv avi psd ai eps blend 3mf stl step dwg dxf".split(" ");
  const delivered = new Set([...documents, ...archives, ...programs, ...media]);
  const looks = [["sheet", ["xls", "xlsx", "ods", "csv", "tsv"]], ["slides", ["ppt", "pptx", "odp"]], ["pdf", ["pdf"]], ["doc", documents],
    ["archive", archives], ["program", programs], ["media", media]];
  const known = new Map(); // чат и путь -> размер: лента перерисовывается часто, а карточка не должна мигать
  const MAX_CARDS = 8;

  const extensionOf = path => (/\.([a-z0-9]{1,12})$/i.exec(path)?.[1] || "").toLowerCase();
  const nameOf = path => path.split(/[\\/]/).filter(Boolean).at(-1) || path;
  const lookOf = extension => looks.find(([, list]) => list.includes(extension))?.[0] || "text";
  const keyOf = (roomId, path) => roomId + "\n" + path.toLowerCase();

  function describe(extension) {
    const kind = {sheet: tr("Таблица"), slides: tr("Презентация"), pdf: tr("Документ"), doc: tr("Документ"), archive: tr("Архив"),
      program: tr("Программа"), media: tr("Файл"), text: tr("Файл")}[lookOf(extension)];
    return extension ? `${kind} ${extension.toUpperCase()}` : kind;
  }

  // Ссылка стоит одна: в своём абзаце или пункте списка больше ничего нет.
  function alone(link) {
    const block = link.closest("li, p");
    if (!block || block.querySelectorAll("[data-workspace-path], [data-href], code, img").length !== 1) return false;
    return !block.textContent.replace(link.textContent, "").replace(/[\s.,:;•–—✓✅📄📎()«»"'-]/gu, "");
  }

  async function open(roomId, path) {
    if (roomId === activeId && window.mecodeViews?.isOpen()) return window.mecodeViews.preview(path);
    const kind = viewerKind(path);
    // PDF в окне Linux показать нечем: его откроет программа системы.
    if (kind !== "other" && !(kind === "pdf" && globalThis.MECODE_OS === "linux")) return openInViewer(path, null, roomId);
    if (window.MECODE_PHONE) return download(roomId, path);
    const answer = await settingInvoke("workspace_open_ready", {roomId, path, run: false});
    if (answer === "ask" && await confirmChatAction(tr`Запустить «${nameOf(path)}»?`,
      tr("Это программа из ответа агента. Запускайте её, только если ждали именно этот файл."), tr("Запустить"))) {
      await settingInvoke("workspace_open_ready", {roomId, path, run: true});
    }
  }
  function download(roomId, path) {
    const link = document.createElement("a");
    link.href = viewerSource(roomId, path);
    link.download = nameOf(path);
    link.click();
  }
  const attempt = (roomId, run) => Promise.resolve().then(run).catch(error => showChatError(roomId, error));

  function card(roomId, path) {
    const extension = extensionOf(path), box = node("div", "file-card"), main = node("button", "file-card-open"), text = node("span", "file-card-text");
    box.dataset.look = lookOf(extension);
    main.type = "button";
    main.title = path;
    main.dataset.readyFile = path;
    const badge = node("span", "file-card-icon", (extension || "file").slice(0, 4));
    badge.setAttribute("aria-hidden", "true");
    const size = node("small", "", describe(extension));
    text.append(node("strong", "", nameOf(path)), size);
    main.append(badge, text);
    main.addEventListener("click", () => attempt(roomId, () => open(roomId, path)));
    const more = node("button", "file-card-more");
    more.type = "button";
    more.title = tr("Действия с файлом");
    more.setAttribute("aria-label", tr`Действия с файлом ${nameOf(path)}`);
    more.append(icon("more", 16));
    more.addEventListener("click", () => popMenu(more, [
      !window.MECODE_PHONE && {label: tr("Показать в папке"), run: () => attempt(roomId, () => settingInvoke("workspace_reveal_file", {roomId, path, revealOnly: true}))},
      {label: tr("Скопировать путь"), run: () => attempt(roomId, () => navigator.clipboard.writeText(path))},
      window.MECODE_PHONE ? {label: tr("Скачать"), run: () => download(roomId, path)}
        : {label: tr("Сохранить как…"), run: () => attempt(roomId, () => settingInvoke("workspace_save_copy", {roomId, path}))}]));
    box.append(main, more);
    box.fill = file => { size.textContent = `${describe(extension)} · ${fileSize(file.size)}`; };
    const file = known.get(keyOf(roomId, path));
    if (file) box.fill(file);
    return box;
  }

  // Установщик или документ часто названы полным путём в обратных кавычках, а не ссылкой: это тот же готовый файл.
  const typedPath = text => /^(?:[a-z]:[\\/]|\/)[^<>"|?*\n]+$/i.test(text) && delivered.has(extensionOf(text));

  // Ставит карточки вместо отдельных ссылок и под абзацем, где документ назван среди фразы.
  function decorate(root, roomId) {
    if (!window.__TAURI__?.core?.invoke) return;
    const cards = [], last = new Map(), seen = new Set();
    for (const link of root.querySelectorAll("[data-workspace-path]:not([data-line], [data-picture]), :not(pre) > code")) {
      const linked = link.dataset.workspacePath, path = linked || link.textContent.trim();
      if (!linked && (!typedPath(path) || link.closest("[data-workspace-path], [data-href]"))) continue;
      const single = alone(link);
      if (seen.has(path.toLowerCase()) || cards.length >= MAX_CARDS || link.closest("table, blockquote")) continue;
      if (!single && !delivered.has(extensionOf(path))) continue;
      seen.add(path.toLowerCase());
      const box = card(roomId, path), block = link.closest("li, p, h1, h2, h3, h4, h5, h6") || link;
      if (single) {
        block.classList.add("file-card-line");
        block.append(box);
      } else {
        const top = [...root.children].find(child => child.contains(block)) || block;
        (last.get(top) || top).after(box);
        last.set(top, box);
      }
      cards.push({box, path, back() { box.remove(); if (single) block.classList.remove("file-card-line"); }});
    }
    if (!cards.length) return;
    settingInvoke("workspace_ready_files", {roomId, paths: cards.map(item => item.path)}).then(files => {
      files.forEach((file, index) => {
        const item = cards[index], key = keyOf(roomId, item.path);
        if (file) { known.set(key, file); item.box.fill(file); }
        else { known.delete(key); item.back(); } // файла нет или он вне папок чата: остаётся обычная ссылка
      });
    }).catch(() => cards.forEach(item => item.back()));
  }
  return {decorate, open: (roomId, path) => attempt(roomId, () => open(roomId, path)), card};
})();
