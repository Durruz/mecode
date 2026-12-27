"use strict";

// Keep source text intact, including whitespace. Never interpret code as markup.
function codeHighlight(source, language, escape) {
  const lang = language.toLowerCase();
  if (source.length > 80000) return "";
  if (["diff","patch"].includes(lang)) {
    return source.split("\n").map(line => {
      const style = line.startsWith("@@") ? "keyword" : line.startsWith("+") ? "added" : line.startsWith("-") ? "removed" : "";
      return style ? '<span class="syntax-' + style + '">' + escape(line) + '</span>' : escape(line);
    }).join("\n");
  }
  if (!/^(js|jsx|ts|tsx|javascript|typescript|json|java|python|py|rust|rs|go|c|cpp|csharp|cs|php|ruby|rb|sh|bash|shell|powershell|ps1|sql|css|yaml|yml)$/.test(lang)) return "";
  const comment = /^(py|python|ruby|rb|sh|bash|shell|powershell|ps1|yaml|yml)$/.test(lang)
    ? /#[^\n]*/ : lang === "sql" ? /--[^\n]*/ : /\/\/[^\n]*|\/\*[\s\S]*?\*\//;
  const strings = /"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|`(?:\\.|[^`\\])*`/;
  const words = /\b(?:as|async|await|break|case|catch|class|const|continue|def|default|else|enum|export|extends|false|finally|fn|for|from|function|if|impl|import|in|interface|let|match|mod|mut|new|none|null|of|package|pub|return|self|static|struct|switch|throw|trait|true|try|type|undefined|use|var|void|while|with|yield|select|where|join|order|by|group|insert|update|delete|into|values|and|or|not)\b/;
  const number = /\b(?:0x[\da-f]+|\d+(?:\.\d+)?)\b/;
  const types = ["comment","string","keyword","number"];
  const pattern = new RegExp([comment,strings,words,number].map(p => "(" + p.source + ")").join("|"),"gi");
  let html = "", offset = 0;
  for (const token of source.matchAll(pattern)) {
    const type = types[token.slice(1).findIndex(value => value !== undefined)];
    html += escape(source.slice(offset,token.index)) + '<span class="syntax-' + type + '">' + escape(token[0]) + "</span>";
    offset = token.index + token[0].length;
  }
  return html + escape(source.slice(offset));
}

function installCodeBlocks(md) {
  md.options.highlight = (source,lang) => codeHighlight(source,lang,md.utils.escapeHtml);
  const fence = md.renderer.rules.fence;
  md.renderer.rules.fence = (tokens,index,...rest) => {
    const language = tokens[index].info.trim().split(/\s/)[0].slice(0,40);
    return '<div class="code-block"><div class="code-heading"><span>' + md.utils.escapeHtml(language || tr("Код")) +
      tr('</span><button type="button" class="copy-source">Копировать код</button></div>') +
      fence(tokens,index,...rest) + '</div>';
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
