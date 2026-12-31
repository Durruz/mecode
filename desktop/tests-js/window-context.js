// Скрипты окна ждут перевод (ui/i18n.js) уже загруженным. Тесты берут их по кускам, поэтому получают его отсюда, на русском.
'use strict';
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const source=fs.readFileSync(path.resolve(__dirname,'../ui/i18n.js'),'utf8');
const create=vm.createContext,run=vm.runInNewContext;

/** Перевод окна на выбранном языке. `words` — словарь {ui, core} вместо файла. */
function translation(language='ru',words=null){
  const context=create({localStorage:{getItem:()=>language,setItem(){}},navigator:{languages:[]},document:{documentElement:{},createTreeWalker:()=>({currentNode:null})},NodeFilter:{},console,
    XMLHttpRequest:class{open(){}send(){this.responseText=JSON.stringify(words||{})}}});
  return vm.runInContext(source+';({tr,trCore,errorText,uiLocale,uiLanguage,uiLanguages,setLanguage,pickLanguage})',context);
}
const russian=translation();
const names=['tr','trCore','errorText','uiLocale','uiLanguage','uiLanguages','setLanguage'];
const prepare=context=>{
  for(const name of names)if(!(name in context))context[name]=russian[name];
  return context;
};
vm.createContext=(context={},...rest)=>create(prepare(context),...rest);
vm.runInNewContext=(code,context={},...rest)=>run(code,prepare(context),...rest);
module.exports={translation};
