'use strict';
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const path = require('node:path');
const fs = require('node:fs');
const root = path.join(__dirname,'..');
const read = (...parts) => fs.readFileSync(path.join(root,...parts),'utf8');
const part = (code,from,to) => code.slice(code.indexOf(from),code.indexOf(to));
const keys = {api:'api-key',files:'files-key'};

test('Ключи API получает только главное окно Mecode, не вложенный фрейм и не чужая страница', () => {
  const run = (origin,framed) => {
    const window = {};
    window.top = framed ? {} : window;
    vm.runInNewContext(`(${read('src','api_access.js').trimEnd()})("http://127.0.0.1:1", ${JSON.stringify(keys)}, "room");`,
      {window,location:{origin}});
    assert.equal(window.MECODE_API,'http://127.0.0.1:1');
    assert.equal(window.MECODE_OPEN_ROOM,'room');
    return window.MECODE_KEYS?.api;
  };
  assert.equal(run('http://tauri.localhost',false),'api-key');
  assert.equal(run('http://tauri.localhost',true),undefined);
  assert.equal(run('https://example.com',true),undefined);
  assert.equal(run('https://example.com',false),undefined);
  assert.equal(run('http://127.0.0.1:1',true),undefined);
});

test('Окно передаёт ключ в запросах, в адресе событий и отдельный ключ в адресах файлов', async () => {
  const calls = [], sockets = [];
  const ctx = vm.createContext({apiBase:'http://127.0.0.1:1',apiKeys:keys,AbortSignal,setTimeout:()=>0,
    fetch:async(url,init)=>{calls.push([url,init]);return {ok:true,json:async()=>[]};},
    WebSocket:class{constructor(url){sockets.push(url);}},
    isWebUrl:value=>/^https?:/i.test(value),viewerPathOf:value=>value});
  const app = read('ui','app.js');
  vm.runInContext(part(app,'async function request(','function roomPath('),ctx);
  vm.runInContext(part(app,'function connect() {','  async function sync() {')+'}',ctx);
  vm.runInContext(part(read('ui','viewer.js'),'function viewerSource(','function normalizeViewerTarget('),ctx);

  await ctx.request('/api/rooms');
  await ctx.request('/api/rooms','POST',{title:'x'});
  assert.equal(calls[0][1].headers['X-Mecode-Token'],'api-key');
  assert.deepEqual({...calls[1][1].headers},{'X-Mecode-Token':'api-key','Content-Type':'application/json'});
  ctx.connect();
  assert.deepEqual(sockets,['ws://127.0.0.1:1/api/events?token=api-key']);
  assert.equal(ctx.viewerSource('r','a b.png','image'),'http://127.0.0.1:1/api/rooms/r/file?path=a%20b.png&token=files-key');
  assert.equal(ctx.viewerSource('r','https://example.com/a.png','image'),'https://example.com/a.png','чужой сайт ключа не видит');
});

test('Браузерная версия берёт ключ из ссылки, убирает его из адреса и не мешает входу с телефона', async () => {
  const html = read('..','crates','mecode-server','web','index.html');
  const run = hash => {
    const store = new Map(), calls = [], replaced = [];
    const ctx = vm.createContext({URLSearchParams,Blob,location:{hash,pathname:'/'},
      localStorage:{getItem:name=>store.get(name)??null,setItem:(name,value)=>store.set(name,value)},
      history:{replaceState:(...args)=>replaced.push(args[2])},
      fetch:async(url,init)=>{calls.push(init);return {ok:true,status:200,json:async()=>null};}});
    vm.runInContext(part(html,"const keyName=","function el(tag")+part(html,'const api=async(','let caps=').replace('const api','globalThis.api'),ctx);
    return {ctx,calls,replaced};
  };
  const local = run('#token=api-key');
  await local.ctx.api('/api/rooms');
  assert.equal(local.calls[0].headers['X-Mecode-Token'],'api-key');
  assert.deepEqual(local.replaced,['/']);
  const phone = run('#room-id');
  await phone.ctx.api('/api/rooms');
  assert.deepEqual({...phone.calls[0].headers},{});
  assert.deepEqual(phone.replaced,[],'ссылка на чат остаётся');
});
