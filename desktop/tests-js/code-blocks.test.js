require('./window-context.js');
const {test}=require("node:test");
const assert=require("node:assert/strict");
const fs=require("node:fs");
const vm=require("node:vm");
const path=require("node:path");
const md=require("../ui/vendor/markdown-it.min.js")({breaks:true,html:false});
const ctx={document:{addEventListener(){}},clearTimeout};
vm.runInNewContext(fs.readFileSync(path.join(__dirname,"../ui/code-blocks.js"),"utf8"),ctx);
ctx.installCodeBlocks(md);
test("До ответа ядра исходный текст экранирован, копирование доступно", () => {
  const src='const x = "<img onerror=alert(1)>"; // <script>\n  return 42;\n';
  const html=md.render("~~~js\n"+src+"~~~");
  assert.match(html,/copy-source/);
  assert.doesNotMatch(html,/\sstyle=/);
  assert.match(html,/data-code-lines="2"/);
  assert.match(md.render("~~~js\nx\n\ny"),/data-code-lines="3"/);
  assert.match(md.render("~~~js\n~~~"),/data-code-lines="0"/);
  assert.doesNotMatch(html,/<img|<script/);
  assert.equal(html.match(/<code[^>]*>([\s\S]*?)<\/code>/)[1],md.utils.escapeHtml(src));
  assert.doesNotMatch(md.render("~~~<svg>\n<b>\n~~~"),/<svg|<b>/);
});

// Для сравнения с полным Markdown достаточно хранить вставленные порции HTML.
function streamBody() {
  const parts=[];
  return {
    querySelector(){return null;}, querySelectorAll(){return [];},
    get lastChild(){return parts.at(-1);},
    get innerHTML(){return parts.map(part=>part.html).join("");},
    set innerHTML(html){parts.length=0;this.insertAdjacentHTML("beforeend",html);},
    insertAdjacentHTML(where,html){
      assert.equal(where,"beforeend");
      parts.push({html,parentNode:this,remove(){parts.pop();}});
    }
  };
}

test("Поток сохраняет пустые строки в коде и пропускает повторы",()=>{
  const render=ctx.createMarkdownRenderer(md), body=streamBody();
  const output="\n".repeat(14)+"Начинаю.\n"+" \n".repeat(12)+"**Продолжаю.**\n\n```js\n  first();\n\n\n  second();";
  render(body,output,true);
  const tail=body.lastChild;
  render(body,output,true);
  assert.equal(body.lastChild,tail);
  assert.match(body.innerHTML,/^<p>Начинаю\.<\/p>\n<p><strong>Продолжаю\.<\/strong><\/p>\n/);
  assert.ok(body.innerHTML.includes("  first();\n\n\n  second();"));
  render(body,output+"\n```\n\nГотово.",true);
  assert.match(body.innerHTML,/<\/pre>\s*<\/div>\s*<p>Готово\.<\/p>/);
});

test("Каждый шаг потока совпадает с полным разбором, включая правки и поздние ссылки",()=>{
  const render=ctx.createMarkdownRenderer(md), body=streamBody();
  for(const newline of ["\n","\r\n","\r"]) {
    const text=[
      "# Тема", "", "Ссылка [сюда][id] 🚀", "", "Абзац", "===", "", "> цитата", "> строка", "",
      "- один", "", "- два", "  - вложенный", "", "    продолжение", "", "Текст.", "",
      "~~~js", "a < b && b > c;", "", "ещё строка", "~~~", "", "a | b", "---|---", "1 | 2", "",
      "    один", "", "    два", "", "Ещё **абзац**", "", "[id]: https://example.org", "", "[сюда][id]"
    ].join(newline);
    for(let i=1;i<=text.length;i++) {
      const current=text.slice(0,i);
      render(body,current,true);
      assert.equal(body.innerHTML,md.render(current),JSON.stringify(current));
    }
  }
  for(const text of ["Раньше\n\nдлинный ответ", "Исправлено\n\nконец", "Исправлено", "", "Итог"]) {
    render(body,text,true);
    assert.equal(body.innerHTML,md.render(text));
  }
  render(body,"Итог");
  assert.equal(body.innerHTML,md.render("Итог"));
});

test("В длинном ответе готовые абзацы не разбираются на каждом шаге",()=>{
  const parser=Object.create(md), render=ctx.createMarkdownRenderer(parser), body=streamBody();
  let parsed=0, full=0, text="";
  parser.parse=(source,env)=>{parsed+=source.length;return md.parse(source,env);};
  for(let i=0;i<200;i++){
    text+="\n\nЧасть **"+i+"**. Продолжаем.";
    full+=text.length;
    render(body,text,true);
  }
  assert.equal(body.innerHTML,md.render(text));
  assert.ok(parsed*30<full,`${parsed} / ${full}`);
});

function fixture(invoke) {
  let intersect, observed;
  const selection = { isCollapsed:true, containsNode: node=>node===code };
  const doc = {
    addEventListener(){}, getSelection:()=>selection,
    createElement:()=>({}), createDocumentFragment:()=>({children:[],append(child){this.children.push(child);}})
  };
  const code = {
    classList:['language-js'], ownerDocument:doc, isConnected:true, children:[],
    get childElementCount(){return this.children.filter(n=>typeof n==='object').length;},
    get textContent(){return this.children.map(n=>n.textContent??n).join('');},
    set textContent(text){this.children=[text];},
    replaceChildren(fragment){this.children=fragment.children;}
  };
  const c={document:doc,settingInvoke:invoke,IntersectionObserver:class {
    constructor(callback){intersect=flag=>callback([{target:code,isIntersecting:flag}]);}
    observe(node){observed=node;}
    unobserve(node){if(observed===node)observed=null;}
  }};
  vm.runInNewContext(fs.readFileSync(path.join(__dirname,"../ui/code-blocks.js"),"utf8"),c);
  c.createMarkdownRenderer(md)({querySelectorAll:()=>[code]},'~~~js\nx\n~~~');
  assert.equal(observed,code);
  return {code,selection,intersect,highlight:c.highlightCode,observed:()=>observed};
}
const next = () => new Promise(resolve=>setImmediate(resolve));

test("Диапазоны из Rust не меняют исходный текст и выделение",async()=>{
  const text='🚀 const x = "<b>";\n', calls=[];
  const {code,selection,intersect,observed}=fixture(async(cmd,args)=>{
    calls.push([cmd,args.source,args.language]);
    return [[3,8,'keyword'],[13,18,'string']];
  });
  code.textContent=text;
  intersect(false);
  assert.equal(calls.length,0);
  intersect(true);
  await next();
  assert.deepEqual(calls,[['highlight_code',text,'js']]);
  assert.equal(code.children[1].className,'syntax-keyword');
  assert.equal(code.children[1].textContent,'const');
  assert.equal(code.children[3].textContent,'"<b>"');
  assert.equal(code.textContent,text);
  selection.isCollapsed=false;
  intersect(false);
  assert.equal(code.childElementCount,2);
  selection.isCollapsed=true;
  intersect(false);
  assert.equal(code.childElementCount,0);
  assert.equal(code.textContent,text);
  code.isConnected=false;
  intersect(false);
  assert.equal(observed(),null);
});

test("Поздний ответ не возвращает подсветку за экран и не перезаписывает правки",async()=>{
  const pending=[];
  const {code,intersect,highlight}=fixture(()=>new Promise(resolve=>pending.push(resolve)));
  code.textContent='let x';
  intersect(true);
  intersect(false);
  pending.shift()([[0,3,'keyword']]);
  await next();
  assert.equal(code.childElementCount,0);
  const old=highlight(code,'js');
  code.textContent='changed';
  pending.shift()([[0,3,'keyword']]);
  await old;
  assert.equal(code.textContent,'changed');
  assert.equal(code.childElementCount,0);
  code.textContent='x'.repeat(80001);
  await highlight(code,'js');
  assert.equal(pending.length,0);
});
