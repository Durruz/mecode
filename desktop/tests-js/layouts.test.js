require('./window-context.js');
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const path=require('node:path');
function load(design,tabs){
  const data={'mecode.design':design,'mecode.paper.tabs':tabs};
  const state={localStorage:{getItem:key=>data[key]??null,setItem:(key,value)=>data[key]=value}};
  vm.runInNewContext(fs.readFileSync(path.join(__dirname,'../ui/layouts.js'),'utf8'),state);
  return state;
}
test('Неизвестный дизайн не меняет привычные ключи панелей',()=>{
  for(const [name,design] of [[undefined,'clay'],['unknown','clay'],['constructor','clay'],['classic','classic']]){
    const ui=load(name);assert.equal(ui.savedDesign(),design);assert.equal(ui.layoutKey('sidebar'),'mecode.panel.sidebar');
  }
});
test('Каждая раскладка хранит отдельную видимость панелей',()=>{
  const keys=new Set();
  for(const [name,left,right] of [['classic','open','closed'],['orbit','open','closed'],['studio','closed','open'],['paper','closed','closed']]){
    const ui=load(name);keys.add(ui.layoutKey('sidebar'));keys.add(ui.layoutKey('inspector'));
    assert.equal(ui.panelDefault('sidebar'),left);assert.equal(ui.panelDefault('inspector'),right);
  }
  assert.equal(keys.size,8);
});
test('Вкладки восстанавливаются в том же порядке без дублей и испорченных значений',()=>{
  for(const value of ['[','{}','null'])assert.deepEqual([...load('paper',value).readPaperTabs()],[]);
  assert.deepEqual([...load('paper','["b",false,"a","b",{}]').readPaperTabs()],['b','a']);
});
test('Закрытие активной вкладки выбирает соседнюю и не удаляет чаты',()=>{
  const ui=load('paper','["a","b"]');
  function element() {
    return {children:[],append(...items){this.children.push(...items);},
      replaceChildren(...items){this.children=items;},setAttribute(){},querySelector(){return null;}};
  }
  const bar=element();
  Object.assign(ui,{activeId:'a',rooms:new Map([['a',{title:'Первый'}],['b',{title:'Второй'}]]),
    node:element,$:()=>bar,settingsButton:(text,click)=>({...element(),click}),
    selectRoom:id=>{ui.activeId=id;ui.updatePaperTabs();},openNewChatDraft:()=>{}});
  ui.updatePaperTabs();
  const closeFirst=()=>bar.children[0].children[0].children[1].click();
  closeFirst();assert.equal(ui.activeId,'b');assert.deepEqual([...ui.readPaperTabs()],['b']);
  closeFirst();assert.equal(ui.activeId,null);assert.equal(ui.rooms.size,2);
});
