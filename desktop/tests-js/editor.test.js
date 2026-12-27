require('./window-context.js');
const {test}=require("node:test");
const assert=require("node:assert/strict");
const vm=require("node:vm");
const fs=require("node:fs");
const path=require("node:path");
const ui={window:{addEventListener(){}}};
vm.runInNewContext(fs.readFileSync(path.join(__dirname,"../ui/editor.js"),"utf8"),ui);
test("Editing normalizes textarea newlines back to the original convention",()=>{
  assert.equal(ui.editorText({original:"a\r\nb",value:"one\ntwo"}),"one\r\ntwo");
  assert.equal(ui.editorText({original:"a\nb",value:"one\ntwo"}),"one\ntwo");
});
test("A file comparison includes the changed middle and retains trailing empty lines",()=>{
  assert.equal(ui.editorDiff("a\nb\nc","a\nx\nc"),"@@ 2 @@\n- b\n+ x");
  assert.equal(ui.editorDiff("same","same"),"");
  assert.equal(ui.editorDiff("first","first\n"),"@@ 2 @@\n+ ");
});
