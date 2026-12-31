'use strict';
const {translation}=require('./window-context.js');
const test=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const folder=path.resolve(__dirname,'../ui/lang');
const languages=fs.readdirSync(folder).filter(name=>name.endsWith('.json')).map(name=>name.slice(0,-5));
const words=code=>JSON.parse(fs.readFileSync(path.join(folder,code+'.json'),'utf8'));
const texts=import('../i18n/texts.mjs');

test('язык при первом запуске: выбор человека, затем Windows, затем английский',()=>{
  const {pickLanguage}=translation();
  assert.equal(pickLanguage('en','1',['ru-RU']),'en');
  assert.equal(pickLanguage(null,'1',['en-US']),'ru','кто пользовался Mecode раньше, остаётся с русским');
  assert.equal(pickLanguage(null,null,['ru-RU','en-US']),'ru');
  assert.equal(pickLanguage(null,null,['de-DE','en-US']),'en');
  assert.equal(pickLanguage(null,null,['de-DE']),'en');
  assert.equal(pickLanguage('xx',null,['ru']),'ru','неизвестный язык не ломает окно');
});
test('перевод подставляет значения, хранит пробелы и показывает русский, если перевода нет',()=>{
  const {tr,uiLocale}=translation('en',{ui:{'Открыть {0}':'Open {0}','Открыт¦терминал':'Open','Файл':'File'},core:{}});
  assert.equal(uiLocale,'en');
  assert.equal(tr`Открыть ${'a.txt'}`,'Open a.txt');
  assert.equal(tr(' Файл '),' File ');
  assert.equal(tr('Открыт¦терминал'),'Open');
  assert.equal(tr('Закрыт¦терминал'),'Закрыт');
  assert.equal(tr`Нет ${'{0}'}`,'Нет {0}');
  assert.equal(translation().tr`Открыть ${'a.txt'}`,'Открыть a.txt');
});
test('форма слова зависит от числа и языка',()=>{
  const forms='файл|файла|файлов',russian=translation().tr,english=translation('en',{ui:{[forms]:'file|files'},core:{}}).tr;
  assert.deepEqual([1,2,5,11,21].map(n=>russian.count(n,forms)),['файл','файла','файлов','файлов','файл']);
  assert.deepEqual([0,1,2,21].map(n=>english.count(n,forms)),['files','file','files','files']);
  assert.equal(translation('en',{ui:{},core:{}}).tr.count(2,forms),'файла');
});
test('сообщения ядра узнаются целиком, по образцу и по частям',()=>{
  const {trCore,errorText}=translation('en',{ui:{},core:{
    'Файл не найден':'File not found','не удалось запустить `{0}`':'could not start `{0}`','Ход прерван: {0}':'Turn interrupted: {0}'}});
  assert.equal(trCore('Файл не найден'),'File not found');
  assert.equal(trCore('не удалось запустить `claude`: Файл не найден'),'could not start `claude`: File not found');
  assert.equal(trCore('Ход прерван: Файл не найден'),'Turn interrupted: File not found');
  assert.equal(trCore('Файл не найден\nno such file'),'File not found\nno such file');
  assert.equal(trCore('Сборка: Файл не найден: os error 2'),'Сборка: File not found: os error 2');
  assert.equal(trCore('Незнакомый текст'),'Незнакомый текст');
  assert.equal(errorText(new Error('Файл не найден')),'File not found');
  assert.equal(translation().trCore('Файл не найден'),'Файл не найден');
});
test('каждый текст окна обёрнут в перевод',async()=>{
  const {scriptTexts,uiFiles}=await texts;
  const bare=uiFiles().flatMap(name=>scriptTexts(name).filter(item=>item.state==='bare')).map(item=>`${item.file}:${item.line} ${item.text.slice(0,60)}`);
  assert.deepEqual(bare,[],'оберните текст: node desktop/i18n/i18n.mjs wrap');
});
for(const code of languages)test(`словарь ${code} полный и без мусора`,async()=>{
  const {keys}=await texts,known=words(code),all=keys();
  assert.ok(translation().uiLanguages[code],'язык есть в списке uiLanguages');
  const holes=text=>[...text.matchAll(/\{\d+\}/g)].map(String).sort().join();
  for(const part of ['ui','core']){
    const missing=[...all[part]].filter(([key])=>known[part][key]===undefined).map(([key,places])=>`${places[0]} ${key.slice(0,60)}`);
    assert.deepEqual(missing,[],`нет перевода: node desktop/i18n/i18n.mjs todo ${code}`);
    for(const [key,value] of Object.entries(known[part])){
      assert.ok(all[part].has(key),`текста больше нет, уберите его: node desktop/i18n/i18n.mjs prune ${code} · ${key.slice(0,60)}`);
      assert.equal(holes(value),holes(key),key);
      assert.ok(value.trim() && value===value.trim(),key);
      // Из русского текста убирается одно слово после «¦», остальное увидел бы человек.
      assert.ok(!/¦\S*\s/.test(key),`пометка после «¦» должна быть одним словом: ${key}`);
    }
  }
  const forms=new Intl.PluralRules(code).resolvedOptions().pluralCategories.length;
  for(const key of all.ui.keys())if(/^[^|\s]+( [^|]+)?\|[^|]+\|[^|]+$/.test(key))assert.equal(known.ui[key].split('|').length,forms,key);
});
test('в английском словаре не осталось русских слов',()=>{
  const {ui,core}=words('en');
  assert.deepEqual([...Object.values(ui),...Object.values(core)].filter(text=>/[а-яё]/i.test(text)),[]);
});
