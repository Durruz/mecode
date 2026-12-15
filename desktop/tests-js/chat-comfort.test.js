'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const code = require('node:fs').readFileSync(require('node:path').join(__dirname, '../ui/composer.js'), 'utf8');

function picker(storage) {
  const ctx = vm.createContext({localStorage: {getItem: k => storage.get(k), setItem:(k,v)=>storage.set(k,v)}});
  vm.runInContext(code.slice(code.indexOf('const pinnedModelCache'), code.indexOf('async function refreshChatModels')), ctx);
  return ctx;
}

test('Избранное сохраняется отдельно для каждого профиля и не добавляет недоступные модели', () => {
  const storage = new Map(), ctx = picker(storage);
  const catalog = [{id:'m-4',name:'Первая'}, {id:'m-45',name:'Пятая'}, {id:'x',name:'Обычная'}];
  ctx.toggleModelPin('profile-1','m-45');
  ctx.toggleModelPin('profile-1','removed');
  const next = picker(storage);
  const listed = (agent, text) => next.matchingModels(catalog, text, next.pinnedModels(agent)).map(e => e.id);
  assert.deepEqual(listed('profile-1',''), ['m-45','m-4','x']);
  assert.deepEqual(listed('profile-1','m-4'), ['m-4','m-45']);
  assert.deepEqual(listed('profile-1','45 пЯт'), ['m-45']);
  assert.deepEqual(listed('profile-2',''), ['m-4','m-45','x']);
  next.toggleModelPin('profile-1','m-45');
  assert.deepEqual(listed('profile-1',''), ['m-4','m-45','x']);
});

function transfers() {
  const elements = {}, requests = [];
  class Request {
    constructor(){this.upload={};}
    open(method,path){this.path=path;}
    setRequestHeader(){}
    send(file){this.file=file;requests.push(this);}
    abort(){this.onabort();}
    finish(id){this.status=200;this.response={id};this.onload();}
  }
  const ctx = vm.createContext({activeId:'a', XMLHttpRequest:Request, DOMException, URLSearchParams,
    crypto:require("node:crypto"), request:async()=>null,
    apiBase:'http://localhost', roomPath:(id,path)=>`/${id}${path}`, pendingFiles:new Map(), sending:new Set(['a','b']),
    $:id=>(elements[id]??={}), fileSize:n=>`${n} Б`, settingInvoke:async()=>({id:'local-id'}),
    renderDraftFiles(){},renderControls(){},draft:{focus(){}}});
  vm.runInContext(code.slice(code.indexOf('const draftTransfers'),code.indexOf('function addPickedFiles')),ctx);
  return {ctx, requests, elements};
}

test('Отмена загрузки сохраняет готовые файлы, повтор загружает только остаток, пути не входят в объём', async () => {
  const {ctx, requests, elements} = transfers();
  const files = [{file:{name:'1',size:30}},{file:{name:'2',size:70}},{file:{name:'big',local:'file',size:1e10,path:'D:/big'}}];
  ctx.pendingFiles.set('a',files);
  assert.equal(ctx.attachmentSummary(files),'Вложения: 3 · Копии: 100 Б · По пути: 1');
  const upload = ctx.uploadFiles('a',files);
  requests[0].finish('saved');
  await new Promise(resolve=>setImmediate(resolve));
  requests[1].upload.onprogress({loaded:15});
  assert.equal(elements['draft-progress'].value,0.45);
  ctx.draftAttachmentAction();
  assert.equal(await upload,null);
  assert.equal(ctx.pendingFiles.get('a'),files);
  assert.equal(elements['draft-progress'].hidden,true);
  const again = ctx.uploadFiles('a',files);
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(requests[2].path,requests[1].path);
  assert.equal(requests[2].file.name,'2');
  requests[2].finish('retried');
  assert.deepEqual(await again,['saved','retried','local-id']);
  assert.equal(requests.length,3);
});

test('Отмена и очистка действуют только на открытый чат', async () => {
  const {ctx, requests, elements} = transfers();
  for(const id of ['a','b']) ctx.pendingFiles.set(id,[{file:{name:id,size:10}}]);
  const a = ctx.uploadFiles('a',ctx.pendingFiles.get('a'));
  ctx.activeId='b';
  const b = ctx.uploadFiles('b',ctx.pendingFiles.get('b'));
  requests[0].upload.onprogress({loaded:8});
  assert.equal(elements['draft-progress'].value,0);
  ctx.draftAttachmentAction();
  assert.equal(await b,null);
  ctx.sending.delete('b');
  ctx.draftAttachmentAction();
  assert.equal(ctx.pendingFiles.has('b'),false);
  assert.equal(ctx.pendingFiles.has('a'),true);
  requests[0].finish('a-ok');
  assert.deepEqual(await a,['a-ok']);
});


test('Ответ потерян после записи: повтор находит серверную копию без второго POST', async () => {
  const {ctx,requests} = transfers();
  const files = [{file:{name:'example.md',size:4}}];
  ctx.pendingFiles.set('a',files);
  const first = ctx.uploadFiles('a',files);
  const key = new URL(requests[0].path).searchParams.get('key');
  assert.ok(key);
  ctx.draftAttachmentAction();
  assert.equal(await first,null);
  ctx.request = async path => {
    assert.equal(path,`/a/attachments?key=${key}`);
    return 'accepted';
  };
  assert.deepEqual(await ctx.uploadFiles('a',files),['accepted']);
  assert.equal(requests.length,1);
});
