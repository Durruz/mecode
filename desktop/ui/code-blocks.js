"use strict";

function codeLineCount(source) {
  let lines = !source || source.endsWith("\n") ? 0 : 1;
  for (let i = source.indexOf("\n"); i >= 0; i = source.indexOf("\n", i + 1)) lines++;
  return lines;
}

function installCodeBlocks(md) {
  const fence = md.renderer.rules.fence;
  md.renderer.rules.fence = (tokens,index,options,env,self) => {
    const language = tokens[index].info.trim().split(/\s/)[0].slice(0,40);
    // В pre строки не переносятся. Резервируем их высоту, пока WebView не разложил текст за экраном.
    const lines = codeLineCount(tokens[index].content);
    return '<div class="code-block" data-code-lines="' + lines + '"><div class="code-heading"><span>' + md.utils.escapeHtml(language || tr("Код")) +
      tr('</span><button type="button" class="copy-source">Копировать код</button></div>') +
      fence(tokens,index,options,env,self) + '</div>';
  };
  document.addEventListener("click", async event => {
    const button = event.target.closest(".copy-source");
    if (!button) return;
    const source = button.closest(".code-block").querySelector("pre code").textContent;
    try {
      await navigator.clipboard.writeText(source);
      button.textContent = tr("Скопировано");
    } catch { button.textContent = tr("Не удалось скопировать"); }
    setTimeout(() => { button.textContent = tr("Копировать код"); }, 1600);
  });
}

// Rust отдаёт координаты UTF-16. Текст и копирование доступны сразу,
// до ответа ядра. При уходе за экран отменяем применение старого ответа.
const pendingHighlights = new WeakMap();

function selectedCode(code) {
  const selection = code.ownerDocument.getSelection();
  return selection && !selection.isCollapsed && selection.containsNode(code, true);
}

async function highlightCode(code, language) {
  const source = code.textContent;
  if (!language || !source || source.length > 80000) return;
  const ticket = {};
  pendingHighlights.set(code, ticket);
  try {
    const spans = await settingInvoke("highlight_code", {source, language});
    if (pendingHighlights.get(code) !== ticket || !spans.length || !code.isConnected ||
        code.textContent !== source || selectedCode(code)) return;
    const fragment = code.ownerDocument.createDocumentFragment();
    let at = 0;
    for (const [from, to, kind] of spans) {
      if (from > at) fragment.append(source.slice(at, from));
      const span = code.ownerDocument.createElement("span");
      span.className = "syntax-" + kind;
      span.textContent = source.slice(from, to);
      fragment.append(span);
      at = to;
    }
    if (at < source.length) fragment.append(source.slice(at));
    code.replaceChildren(fragment);
  } catch {
    // Без доступа к приложению оставляем исходный текст.
  } finally {
    if (pendingHighlights.get(code) === ticket) pendingHighlights.delete(code);
  }
}

// Пустая строка внутри списка или блока кода не завершает его. Берём
// границу между самостоятельными блоками из разбора самого Markdown.
function streamBoundary(tokens) {
  let previous, cut = 0;
  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i];
    if (token.level !== 0 || !token.map) continue;
    if (previous && token.map[0] > previous.map[1] &&
        /^(paragraph_open|heading_open|fence|hr|table_open|blockquote_open)$/.test(previous.type)) cut = i;
    previous = token;
  }
  return cut;
}

// Для абзаца, начавшегося с буквы, эти символы не создают разметку.
// При первом же переносе строки или знаке Markdown возвращаемся к разбору.
const plainFragment = /^[\p{L}\p{M}\p{N}\p{So} .,!?;:—–…«»"'()-]+$/u;

function appendStreamText(body, text, previous) {
  const {plain, fence} = previous;
  if (plain && plain.parentNode === body.lastElementChild) {
    // У последнего абзаца Markdown убирает пробелы в конце строки.
    const chunk = text.slice(previous.offset + plain.length);
    if (!plainFragment.test(chunk)) return false;
    plain.appendData(chunk.trimEnd());
    return true;
  }
  // Внутри открытого блока без отступа текст можно дописать как есть.
  // Возможную закрывающую строку и нормализацию символов оставляем Markdown.
  if (!fence || fence.block !== body.lastElementChild) return false;
  const chunk = text.slice(previous.text.length);
  // Markdown отбрасывает последнюю строку, если в ней пока одни отступы.
  if (chunk.includes(fence.marker) || /[\r\0]|(?:^|\n)[ \t]+$/.test(chunk)) return false;
  fence.node.appendData(chunk);
  const added = codeLineCount(chunk) - (previous.text.endsWith("\n") ? 0 : 1);
  if (added) {
    fence.lines += added;
    fence.block.setAttribute("data-code-lines", String(fence.lines));
  }
  return true;
}

function renderMarkdownStream(md, body, text, previous) {
  if (previous && !text.startsWith(previous.text)) previous = null;
  if (previous && appendStreamText(body, text, previous)) {
    previous.text = text;
    return previous;
  }
  let anchor = previous?.anchor?.parentNode === body ? previous.anchor : null;
  let offset = anchor ? previous.offset : 0;
  const source = text.slice(offset), env = {};
  const tokens = md.parse(source, env);
  // Определение ссылки в конце ответа может изменить самый первый абзац.
  if (env.references && anchor) {
    body.innerHTML = md.render(text);
    return {text};
  }
  const cut = env.references ? 0 : streamBoundary(tokens);
  if (anchor) {
    while (body.lastChild !== anchor) body.lastChild.remove();
  }
  const append = part => {
    const html = md.renderer.render(part, md.options, env);
    if (anchor) body.insertAdjacentHTML("beforeend", html);
    else body.innerHTML = html;
  };
  if (cut) {
    append(tokens.slice(0, cut));
    anchor = body.lastChild;
    // В map строки пронумерованы после нормализации CRLF и CR в LF.
    const newline = /\r\n?|\n/g;
    for (let line = 0; line < tokens[cut].map[0]; line++) newline.exec(source);
    offset += newline.lastIndex;
  }
  append(cut ? tokens.slice(cut) : tokens);
  const state = {text, anchor, offset};
  const tail = tokens[cut];
  if (tokens.length === cut + 3 && tail.type === "paragraph_open") {
    const line = text.slice(offset);
    if (/^\p{L}/u.test(line) && plainFragment.test(line)) state.plain = body.lastElementChild?.firstChild;
  } else if (tokens.length === cut + 1 && tail.type === "fence" && tail.content &&
      text.startsWith(tail.markup, offset) && text.slice(text.indexOf("\n", offset) + 1) === tail.content) {
    const block = body.lastElementChild;
    const node = block?.querySelector("pre code")?.lastChild;
    if (node) state.fence = {block, node, marker:tail.markup[0], lines:codeLineCount(tail.content)};
  }
  return state;
}

function createMarkdownRenderer(md) {
  const show = code => {
    const lang = [...code.classList].find(name => name.startsWith(md.options.langPrefix));
    if (lang && !code.childElementCount) void highlightCode(code, lang.slice(md.options.langPrefix.length));
  };
  const observer = typeof IntersectionObserver !== "function" ? null : new IntersectionObserver(entries => {
    for (const { target: code, isIntersecting } of entries) {
      if (!code.isConnected) {
        pendingHighlights.delete(code);
        observer.unobserve(code);
      } else if (isIntersecting) {
        show(code);
      } else {
        pendingHighlights.delete(code);
        if (code.childElementCount && !selectedCode(code)) code.textContent = code.textContent;
      }
    }
  }, { scrollMargin: "500px 0px" });
  const streams = new WeakMap();
  function observe(body) {
    for (const code of body.querySelectorAll(".code-block pre > code[class]")) {
      if (observer) observer.observe(code);
      else show(code);
    }
  }
  return (body, text, streaming = false) => {
    const previous = streams.get(body);
    if (streaming && previous?.text === text) return;
    if (previous) clearTimeout(previous.timer);
    if (!streaming) {
      if (previous) streams.delete(body);
      body.innerHTML = md.render(text);
      return observe(body);
    }
    const state = renderMarkdownStream(md, body, text, previous);
    streams.set(body, state);
    // В потоке один блок меняется много раз в секунду.
    if (body.querySelector(".code-block")) {
      state.timer = setTimeout(() => {
        // После подсветки внутри code могут быть отдельные span вместо текста.
        state.fence = null;
        if (body.isConnected) observe(body);
      }, 120);
    }
  };
}
