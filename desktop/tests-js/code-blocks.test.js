require('./window-context.js');
const {test}=require("node:test");
const assert=require("node:assert/strict");
const fs=require("node:fs");
const vm=require("node:vm");
const path=require("node:path");
const md=require("../ui/vendor/markdown-it.min.js")({html:false});
const ctx={document:{addEventListener(){}}};
vm.runInNewContext(fs.readFileSync(path.join(__dirname,"../ui/code-blocks.js"),"utf8"),ctx);
ctx.installCodeBlocks(md);
test("Code blocks preserve whitespace and escape untrusted markup",()=>{
  const src='const x = "<img onerror=alert(1)>"; // <script>\n  return 42;\n';
  const html=md.render("~~~js\n"+src+"~~~");
  assert.match(html,/syntax-keyword/);
  assert.match(html,/copy-source/);
  assert.doesNotMatch(html,/<img|<script/);
  assert.equal(html.match(/<code[^>]*>([\s\S]*?)<\/code>/)[1].replace(/<\/?span[^>]*>/g,""),md.utils.escapeHtml(src));
});
test("Diff colors and unknown languages use safe markup",()=>{
  const html=md.render("~~~diff\n-old\n+new\n~~~");
  assert.match(html,/syntax-removed/);
  assert.match(html,/syntax-added/);
  assert.doesNotMatch(md.render("~~~<svg>\n<b>\n~~~"),/<svg|<b>/);
  assert.equal(ctx.codeHighlight("x".repeat(80001),"js",md.utils.escapeHtml),"");
});

test("Без IntersectionObserver чат сразу показывает подсветку", () => {
  const body = {};
  ctx.createChatRenderer(md)(body, "~~~rust\nlet x = 1;\n~~~");
  assert.match(body.innerHTML, /syntax-keyword/);
});

test("Чат подсвечивает видимый код и сохраняет выделение при прокрутке", () => {
  const source = '  const s = "<img onerror=alert(1)>"; // &\n';
  const text = "~~~js title\n" + source + "~~~";
  const selection = { isCollapsed: true, containsNode: node => node === code };
  const code = {
    classList: ["language-js"], isConnected: true, ownerDocument: { getSelection: () => selection },
    innerHTML: md.utils.escapeHtml(source),
    get childElementCount() { return this.innerHTML.includes("<span") ? 1 : 0; },
    get textContent() { return source; },
    set textContent(value) { this.innerHTML = md.utils.escapeHtml(value); }
  };
  const body = { querySelectorAll: () => [code] };
  let visible, observed;
  ctx.IntersectionObserver = class {
    constructor(callback) { visible = flag => callback([{target: code, isIntersecting: flag}]); }
    observe(target) { observed = target; }
    unobserve(target) { if (observed === target) observed = null; }
  };
  const render = ctx.createChatRenderer(md);
  delete ctx.IntersectionObserver;
  render(body, text);
  assert.equal(observed, code);
  assert.doesNotMatch(body.innerHTML, /syntax-|<img/);
  assert.match(md.render(text), /syntax-keyword/);
  visible(true);
  assert.match(code.innerHTML, /syntax-keyword/);
  assert.doesNotMatch(code.innerHTML, /<img/);
  selection.isCollapsed = false;
  visible(false);
  assert.match(code.innerHTML, /syntax-keyword/);
  selection.isCollapsed = true;
  visible(false);
  assert.equal(code.innerHTML, md.utils.escapeHtml(source));
  visible(true);
  assert.match(code.innerHTML, /syntax-keyword/);
  code.isConnected = false;
  visible(false);
  assert.equal(observed, null);
});
