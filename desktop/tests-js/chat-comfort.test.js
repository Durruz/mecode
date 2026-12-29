'use strict';
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const code = require('node:fs').readFileSync(require('node:path').join(__dirname, '../ui/composer.js'), 'utf8');

test('Ход работы объединяет только соседние шаги одного агента без потери отдельных ответов', () => {
  const app = require('node:fs').readFileSync(require('node:path').join(__dirname, '../ui/app.js'), 'utf8');
  const extend = vm.runInNewContext(app.slice(app.indexOf('function canExtendReply('),
    app.indexOf('function appendReplyPart(')) + ';canExtendReply');
  const group = {author:'acp-123',lastKind:'activity',lastSeq:12,day:'17'};
  const next = {author:'acp-123',seq:13,kind:'chat'};
  assert.equal(extend(group,next,'17'),true);
  assert.equal(extend({...group,lastKind:'chat'},next,'17'),false);
  assert.equal(extend({...group,lastKind:'chat'},{...next,kind:'activity'},'17'),true);
  assert.equal(extend({...group,complete:true},next,'17'),false);
  assert.equal(extend(group,next,'18'),false);
  assert.equal(extend(undefined,next,'17'),false);
  for (const change of [{author:'user'},{author:'codex'},{seq:14},{plan:true},{kind:'error'},{kind:'clear'},{kind:'compact'}]) {
    assert.equal(extend(group,{...next,...change},'17'),false);
  }
});

test('Один профиль Chat Completions переключается между текстом и инструментами после подтверждения', () => {
  const provider = { chat_api: true, visible_models: ['qwen-3.8-27b'],
    capabilities: { permissions: ['read','full'] } };
  const room={agents:{api:{model:'удалённая модель',permission:'full'}}};
  const ctx=vm.createContext({providerInfo:new Map([['api',provider]]),rooms:new Map([['chat',room]]),activeId:'chat',agents:[]});
  vm.runInContext(code.slice(code.indexOf('function modelEntries('),code.indexOf('function renderComposerControls(')),ctx);
  assert.equal(ctx.modelEntries('api')[0].id,'qwen-3.8-27b');
  assert.equal(ctx.composerAgentSettings(room,'api').permission,'read');
  assert.equal(ctx.modelEntries('api')[0].efforts.length,0);
  room.chat_tools=['api'];
  assert.equal(ctx.composerAgentSettings(room,'api').model,'qwen-3.8-27b');
  assert.equal(ctx.composerAgentSettings(room,'api').permission,'full');
  assert.equal(ctx.modelEntries('api')[0].efforts.length,3);
  assert.equal(ctx.permissionLabel('api','read'),'Только текст');
  assert.equal(ctx.permissionLabel('api','full'),'Полный доступ');
});

test('Markdown-ссылка на локальную сборку активна только в настольном чате', () => {
  const app = require('node:fs').readFileSync(require('node:path').join(__dirname, '../ui/app.js'), 'utf8');
  const markdown = require('../ui/vendor/markdown-it.min.js')();
  const window = { __TAURI__: {} };
  const ctx = vm.createContext({ markdown, window });
  vm.runInContext(app.slice(app.indexOf('function markdownWorkspacePath('),
    app.indexOf('markdown.renderer.rules.image')), ctx);
  const link = '[mecode.exe](<D:/Примеры с пробелами/mecode (beta)/desktop/target/release/mecode.exe>)';
  assert.match(markdown.render(link), /data-workspace-path="D:\/Примеры с пробелами\/mecode \(beta\)\/desktop\/target\/release\/mecode\.exe"/);
  assert.match(markdown.render('[Код](/workspace/main.rs:21)'), /data-workspace-path="\/workspace\/main.rs"/);
  const rawPath = String.raw`D:\Примеры с пробелами\Тестовый_проект\1_Описание_проекта.txt`;
  const rawLink = '[Файл](' + rawPath + ')';
  const result = markdown.render('Создал ' + rawLink + '.');
  assert.ok(result.includes('data-workspace-path="' + rawPath + '"'), result);
  assert.ok(result.includes('>Файл</span>.'));
  assert.match(markdown.render('[Сборка](D:/Проект 1/mecode (beta)/build.exe:13)'), /data-workspace-path="D:\/Проект 1\/mecode \(beta\)\/build.exe"/);
  assert.doesNotMatch(markdown.render('`' + rawLink + '`'), /data-workspace-path/);
  assert.doesNotMatch(markdown.render('~~~md\n' + rawLink + '\n~~~'), /data-workspace-path/);
  assert.doesNotMatch(markdown.render('[Файл](D:/no end\nother file)'), /data-workspace-path/);
  assert.match(markdown.render('[Документация](https://example.test/)'), /data-href="https:\/\/example\.test\//);
  assert.doesNotMatch(markdown.render('[Сетевой путь](//example.test/file.exe)'), /data-workspace-path/);
  window.__TAURI__ = undefined;
  assert.doesNotMatch(markdown.render(link), /data-workspace-path/);
  assert.doesNotMatch(markdown.render(rawLink), /data-workspace-path/);
});

test('Потоковый ответ сворачивает пустые строки вне блока кода', () => {
  const app = require('node:fs').readFileSync(require('node:path').join(__dirname, '../ui/app.js'), 'utf8');
  const markdown = require('../ui/vendor/markdown-it.min.js')({breaks: true, html: false});
  const ctx=vm.createContext({markdown,hidePairBlock:text=>text,renderMarkdown(body,text,streaming){
    assert.equal(streaming,true);body.innerHTML=markdown.render(text);
  }});
  vm.runInContext(app.slice(app.indexOf('const renderedStreams'),app.indexOf('function scheduleStreams')),ctx);
  const writes=[];
  const body={set innerHTML(value){writes.push(value);}};
  const output='\n'.repeat(14)+'Начинаю.\n'+' \n'.repeat(12)+'**Продолжаю.**\n\n```js\n  first();\n\n\n  second();';
  ctx.renderStreamBody(body,output);
  ctx.renderStreamBody(body,output);
  assert.equal(writes.length,1);
  assert.match(writes[0],/^<p>Начинаю\.<\/p>\n<p><strong>Продолжаю\.<\/strong><\/p>\n/);
  assert.ok(writes[0].includes('  first();\n\n\n  second();'));
  ctx.renderStreamBody(body,output+'\n```\n\nГотово.');
  assert.match(writes[1],/<\/pre>\n<p>Готово\.<\/p>/);
});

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
    constructor(){this.upload={};this.headers={};}
    open(method,path){this.path=path;}
    setRequestHeader(name,value){this.headers[name]=value;}
    send(file){this.file=file;requests.push(this);}
    abort(){this.onabort();}
    finish(id){this.status=200;this.response={id};this.onload();}
  }
  const ctx = vm.createContext({activeId:'a', XMLHttpRequest:Request, DOMException, URLSearchParams,
    crypto:require("node:crypto"), request:async()=>null,
    apiBase:'http://localhost', apiKeys:{api:'api-key',files:'files-key'}, roomPath:(id,path)=>`/${id}${path}`, pendingFiles:new Map(), sending:new Set(['a','b']),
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
  assert.equal(requests[0].headers['X-Mecode-Token'],'api-key');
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
