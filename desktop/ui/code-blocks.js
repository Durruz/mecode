"use strict";

function installCodeBlocks(md) {
  const fence = md.renderer.rules.fence;
  md.renderer.rules.fence = (tokens,index,options,env,self) => {
    const language = tokens[index].info.trim().split(/\s/)[0].slice(0,40);
    // В pre строки не переносятся. Резервируем их высоту, пока WebView не разложил текст за экраном.
    const source = tokens[index].content;
    let lines = !source || source.endsWith("\n") ? 0 : 1;
    for (let i = source.indexOf("\n"); i >= 0; i = source.indexOf("\n", i + 1)) lines++;
    return '<div class="code-block" style="--code-lines:' + lines + '"><div class="code-heading"><span>' + md.utils.escapeHtml(language || tr("Код")) +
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
    body.innerHTML = md.render(text);
    if (!streaming) return observe(body);
    // В потоке один блок меняется много раз в секунду.
    clearTimeout(streams.get(body));
    if (body.querySelector(".code-block")) {
      streams.set(body, setTimeout(() => { if (body.isConnected) observe(body); }, 120));
    }
  };
}
