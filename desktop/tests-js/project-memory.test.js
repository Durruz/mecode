'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const tick = () => new Promise(resolve => setImmediate(resolve));

// Run the actual editor against the minimal DOM surface used by the dialog.
async function editor() {
  const elements = [], calls = [];
  let conflict = false;
  function node(tag, className, textContent) {
    const el = {tag, className, textContent, events:{}, append(){}, setAttribute(){},
      addEventListener(key,fn){this.events[key]=fn;}, showModal(){this.open=true;},
      close(){this.open=false;this.events.close();}, remove(){}};
    elements.push(el);
    return el;
  }
  const invoke = async (command, data) => {
    calls.push({command, ...data});
    if (conflict) throw Error('Конфликт версий');
    if (!data.edit) return {revision:'v1',tasks:'до',decisions:'план',preferences:''};
    return {...data.edit,revision:data.edit.tasks ? 'v2' : ''};
  };
  const context = vm.createContext({node,document:{body:{append(){}}},window:{confirm:()=>true,__TAURI__:{core:{invoke}}}});
  const source = fs.readFileSync(path.join(__dirname,'../ui/app.js'),'utf8');
  vm.runInContext(source.slice(source.indexOf('async function openProjectMemory('),source.indexOf('function renderProjectCard(')),context);
  await context.openProjectMemory({id:'project-7',name:'Проект'});
  const dialog=elements[0], tasks=elements.find(el=>el.name==='tasks');
  const button = name => elements.find(el=>el.tag==='button' && el.textContent===name);
  return {dialog, tasks, calls, button, fail(){conflict=true;}, edit(value){tasks.value=value;dialog.events.input();}};
}

test('Память: сохранение передаёт версию и сохраняет остальные поля, очистка использует новую версию',async()=>{
  const {tasks,calls,button,edit}=await editor();
  assert.equal(tasks.value,'до'); assert.equal(button('Сохранить').disabled,true);
  edit('после'); await button('Сохранить').onclick();
  assert.equal(calls[1].command,'project_memory'); assert.equal(calls[1].projectId,'project-7');
  assert.equal(calls[1].edit.revision,'v1');assert.equal(calls[1].edit.decisions,'план');
  button('Удалить записи').onclick();await tick();
  assert.equal(calls[2].edit.revision,'v2');assert.equal(tasks.value,'');
});
test('Память: конфликт не закрывает редактор и не стирает черновик',async()=>{
  const {tasks,dialog,edit,button,fail}=await editor();
  edit('мой черновик');fail();await button('Сохранить').onclick();
  assert.equal(dialog.open,true);assert.equal(tasks.value,'мой черновик');
  assert.equal(tasks.disabled,false);assert.equal(button('Сохранить').disabled,false);
});
