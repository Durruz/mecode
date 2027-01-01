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

test('Отдельное окно Штаба получает ключи тем же локальным способом и имеет минимальные права', () => {
  const shtab = read('src','shtab.rs');
  assert.match(shtab, /include_str!\("api_access\.js"\)/);
  assert.match(shtab, /pub const LABEL: &str = "shtab"/);
  assert.match(shtab, /WebviewUrl::App\("shtab\.html"/);
  assert.match(shtab, /\.on_navigation\(local_page\)/);
  assert.match(shtab, /fn local_page[\s\S]*url\.path\(\) == PAGE/);
  assert.match(shtab, /"shtab\.html"/);
  assert.match(shtab, /serde_json::Value::Null/);
  assert.doesNotMatch(shtab, /\?token=|MECODE_KEYS\}/);
  assert.match(shtab, /hub\.room\(&room_id\)\.is_err\(\)/);
  assert.match(shtab, /crate::cloud_agents::resolve\(&app\.state::<Arc<Hub>>\(\),id\)\?/); // неизвестный id отсекает ядро
  assert.match(read('src','cloud_agents.rs'), /fn resolve\([^)]*\)[^{]*\{\s*let profile=hub\.cloud_profile\(id\)\.ok_or\(/);
  assert.ok(shtab.includes("window.MECODE_OPEN_ROOM={encoded};window.dispatchEvent(new Event('mecode-open-room'));"));
  const cap = JSON.parse(read('capabilities','shtab.json'));
  assert.equal(cap.identifier, 'shtab');
  assert.deepEqual(cap.windows, ['shtab']);
  assert.deepEqual(cap.permissions, []);
  const main = JSON.parse(read('capabilities','main.json'));
  assert.deepEqual(main.windows, ['main']);
  assert.ok(!JSON.stringify(main).includes('shtab'));
  const mainRs = read('src','main.rs');
  for (const command of ['open_shtab','focus_shtab','return_shtab','shtab_open_room','shtab_open_cloud'])
    assert.match(mainRs, new RegExp(`shtab::${command}`));
  assert.match(mainRs, /if let Some\((\w+)\) = window\.app_handle\(\)\.get_webview_window\(shtab::LABEL\)\s*\{\s*shtab::remember\(&\1, true\);\s*let _ = \1\.destroy\(\);/);
  assert.match(mainRs, /mod shtab;/);
  const windowJs = read('ui','shtab-window.js');
  assert.doesNotMatch(windowJs, /MECODE_KEYS|token=/);
  assert.match(windowJs, /standalone: true/);
  const mainJs = read('ui','shtab-main.js');
  assert.match(mainJs, /standalone: false/);
  assert.doesNotMatch(mainJs, /MECODE_KEYS|token=/);
  const page = read('ui','shtab.html');
  assert.doesNotMatch(page,/<script(?![^>]*src=)/,"inline scripts are not used");
  assert.doesNotMatch(page, /https?:\/\//);
});
