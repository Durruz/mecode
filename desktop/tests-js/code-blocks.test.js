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
