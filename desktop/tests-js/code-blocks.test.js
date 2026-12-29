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
test("До ответа ядра исходный текст экранирован, копирование доступно", () => {
  const src='const x = "<img onerror=alert(1)>"; // <script>\n  return 42;\n';
  const html=md.render("~~~js\n"+src+"~~~");
  assert.match(html,/copy-source/);
  assert.match(html,/--code-lines:2"/);
  assert.match(md.render("~~~js\nx\n\ny"),/--code-lines:3"/);
  assert.match(md.render("~~~js\n~~~"),/--code-lines:0"/);
  assert.doesNotMatch(html,/<img|<script/);
  assert.equal(html.match(/<code[^>]*>([\s\S]*?)<\/code>/)[1],md.utils.escapeHtml(src));
  assert.doesNotMatch(md.render("~~~<svg>\n<b>\n~~~"),/<svg|<b>/);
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
