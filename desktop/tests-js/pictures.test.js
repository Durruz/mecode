"use strict";
require('./window-context.js');
const {test} = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const read = name => fs.readFileSync(path.join(__dirname,"../ui",name),"utf8");
const markdown = require("../ui/vendor/markdown-it.min.js")({breaks:true, html:false});
const app = read("app.js");
const ctx = vm.createContext({markdown, window:{__TAURI__:{}}, document:{addEventListener(){}}, URL});
vm.runInContext(app.slice(app.indexOf("function markdownWorkspacePath("), app.indexOf("function node(tag")), ctx);
vm.runInContext(read("viewer.js"), ctx);
const picture = text => markdown.utils.unescapeAll(/data-picture="([^"]*)"/.exec(markdown.render(text))?.[1] || "");
const file = "D:/claud Ai база данных/mecode (beta)/outputs/маяк 100%.png";

test("Картинка на диске помечается для показа с настоящим путём", () => {
  // Так Codex прислал картинку, которая осталась просто ссылкой.
  const link = "**[Маяк 🖼️](D:/claud%20Ai%20база/mecode%20%28beta%29/mayak.png)**";
  assert.equal(picture(link), "D:/claud Ai база/mecode (beta)/mayak.png");
  assert.match(markdown.render(link), /markdown-link/);
  assert.equal(picture(`![Маяк](<${file}>)`), file);
  assert.equal(picture("![Маяк](D:/claud Ai база/mecode (beta)/a.png)"), "D:/claud Ai база/mecode (beta)/a.png", "путь без угловых скобок");
  assert.equal(picture(String.raw`![x](<C:\Users\me\a b.PNG>)`), String.raw`C:\Users\me\a b.PNG`);
  assert.equal(picture("![x](outputs/a.webp)"), "outputs/a.webp");
});

test("Чужие адреса не загружаются, в тексте остаётся подпись", () => {
  for (const address of ["https://example.test/a.png", "//example.test/a.png", "%5C%5Cexample.test%5Cshare%5Ca.png", "%2F%2Fexample.test/a.png",
    "data:image/png;base64,AAAA", "ftp://example.test/a.png"]) {
    const html = markdown.render(`![подпись](${address})`);
    assert.doesNotMatch(html, /data-picture|<img/, address);
    assert.match(html, /подпись/);
    assert.equal(picture(`[ссылка](${address})`), "", address);
  }
  assert.equal(picture("[код](src/main.rs)"), "");
  assert.equal(picture("`![x](a.png)`"), "", "код остаётся кодом");
  assert.doesNotMatch(markdown.render('![<b>"](<a".png>)'), /<b>|a"\.png/, "подпись и путь экранируются");
});

test("Имя картинки одинаково для ссылки агента и вложения", () => {
  assert.equal(ctx.pictureName("C:\\Users\\me\\generated_images\\s\\Exec-1.PNG"), "exec-1.png");
  assert.equal(ctx.pictureName("D:/папка/a b.png"), "a b.png");
});
