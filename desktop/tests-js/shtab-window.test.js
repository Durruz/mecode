'use strict';
require('./window-context.js');
const {test}=require('node:test');
const assert=require('node:assert/strict');
const vm=require('node:vm'),fs=require('node:fs'),path=require('node:path');
const ui=name=>fs.readFileSync(path.resolve(__dirname,'../ui',name),'utf8');

function element(id){
  return {id,hidden:false,textContent:'',title:'',attributes:{},listeners:{},
    setAttribute(k,v){this.attributes[k]=String(v);},getAttribute(k){return this.attributes[k];},
    addEventListener(type,fn){this.listeners[type]=fn;},focus(){this.focused=true;}};
}
function harness(phone=false){
  const elements={},snapshots=[],shown=[],hidden=[],renders=[],errors=[],saved=[],replies=[],opened=[],calls=[];
  const $=id=>elements[id]??=element(id);
  $('shtab-panel').hidden=true;
  const chats=[{inert:false},{inert:false}];
  const classes=new Set();
  let snapshotHook,errorHook,client,componentOpts,component;
  const listeners={};
  const listen=(type,fn)=>{(listeners[type]??=[]).push(fn);};
  const emit=type=>{for(const fn of listeners[type]||[])fn({type});};
  const window={
    MECODE_PHONE:phone,
    addEventListener:listen,
    __TAURI__:{core:{invoke:async(name,args)=>{calls.push([name,args]);return false;}}},
    createShtabClient(options){
      snapshotHook=options.onSnapshot;errorHook=options.onError;
      assert.equal(options.standalone,false);
      client={show(){shown.push(1);},hide(){hidden.push(1);},receive(e){snapshots.push(e);},connected(){shown.push('connected');},
        save(t){saved.push(t);},opened(id){opened.push(id);},reply(r,t){replies.push([r,t]);},destroy(){}};
      return client;
    },
    mountShtab(root,options){
      assert.equal(root.id,'shtab-panel');
      componentOpts=options;
      component={render(s){renders.push(s);},setVisible(v){saved.push(['visible',v]);},showError(m){errors.push(m);},destroy(){}};
      return component;
    },
    mecodeViews:{closed:0,close(){this.closed++;},revealChat(){this.revealed=true;}},
    mecodeCloud:{opened:[],closed:0,open(id){this.opened.push(id);},close(){this.closed++;}},
  };
  const context={
    window,$,document:{hidden:false,body:{classList:{add:n=>classes.add(n),remove:n=>classes.delete(n)}},
      addEventListener:listen,
      querySelectorAll:s=>s==='#chat-panes > .conversation'?chats:[]},
    workingNow:{current:()=>[{kind:'ask',room:{id:'r1'}},{kind:'busy',room:{id:'r2'}}]},
    rooms:new Map([['r1',{id:'r1'}],['r2',{id:'r2'}],['r3',{id:'r3'}]])
  };
  // roomSignal marks r1 as asking (duplicate of workingNow) and r3 as asking too.
  context.roomSignal=room=>room.id==='r1'||room.id==='r3'?{kind:'ask'}:null;
  context.selectRoom=id=>{context.selected=id;};
  context.projectsOpen=true;
  context.setProjectsView=open=>{context.projects=open;};
  context.settingInvoke=async(name,args)=>{calls.push([name,args]);};
  context.desiredRoom=null;
  context.mecodeViews=window.mecodeViews;
  vm.runInContext(ui('shtab-main.js'),vm.createContext(context));
  const api=window.mecodeShtab;
  const flush=()=>new Promise(done=>setImmediate(done));
  return {api,window,elements,classes,chats,calls,renders,errors,saved,replies,opened,shown,hidden,componentOpts,
    emit,context,flush,snapshot:s=>snapshotHook(s),fail:e=>errorHook(e)};
}

test('Main window mounts Shtab at the chat place and updates the waiting counter without opening it',async()=>{
  const h=harness(false);
  assert.equal(h.componentOpts.mode,'main');
  assert.equal(h.elements['shtab-panel'].hidden,true);
  assert.equal(h.shown.length,0,'the hidden Shtab does not request data');
  const snap={version:1,revision:2,agents:[{id:'dot',status:'waiting'},{id:'r1',status:'waiting'},{id:'codex',status:'working'}],tasks:[],events:[]};
  h.snapshot(snap);
  assert.equal(h.renders[0],snap,'snapshot is passed to the component unchanged');
  // waiting: r1 (workingNow/roomSignal), r3 (roomSignal), dot (snapshot); duplicate r1 is counted once.
  const count=h.elements['nav-shtab-count'];
  assert.equal(count.textContent,'3');
  assert.equal(count.hidden,false);
  assert.match(h.elements['nav-shtab'].getAttribute('aria-label'),/Нужен ответ: 3/);
  assert.equal(h.shown.length,0,'receiving a snapshot does not show the panel');
  assert.equal(h.api.isVisible(),false);
});

test('Main Shtab opens, closes, forwards client calls and keeps the chat intact',async()=>{
  const h=harness(false);
  h.api.show();
  assert.equal(h.elements['shtab-panel'].hidden,false);
  assert.equal(h.elements['nav-shtab'].getAttribute('aria-pressed'),'true');
  assert.equal(h.shown.length,1);
  assert.ok(h.chats.every(chat=>chat.inert));
  assert.equal(h.context.projects,false);
  assert.equal(h.window.mecodeCloud.closed,1);
  assert.equal(h.window.mecodeViews.closed,1);
  assert.deepEqual(h.saved.filter(x=>Array.isArray(x)),[['visible',false],['visible',true]]);
  h.componentOpts.save([{id:'t',text:'x'}]);
  h.componentOpts.reply('r1','привет');
  assert.equal(JSON.stringify(h.saved.at(-1)),JSON.stringify([{id:'t',text:'x'}]));
  assert.deepEqual(h.replies,[['r1','привет']]);
  h.api.opened('dot');h.api.opened('dot');h.api.opened('https://example.com');
  assert.deepEqual(h.opened,['dot','dot']);
  h.api.receive({type:'room_updated'});h.api.connected();
  assert.deepEqual(h.context && h.shown.slice(-1),['connected']);
  // Returning to the selected chat hides Shtab and asks the client to hide explicitly.
  h.componentOpts.openRoom('r1');
  assert.equal(h.context.selected,'r1');
  assert.equal(h.window.mecodeViews.revealed,true);
  assert.equal(h.elements['shtab-panel'].hidden,true);
  assert.equal(h.hidden.length,1);
  assert.equal(h.elements['nav-shtab'].getAttribute('aria-pressed'),'false');
  assert.ok(h.chats.every(chat=>!chat.inert));
  // Opening a fixed cloud site closes Shtab and opens it in the main window.
  h.api.show();
  h.componentOpts.openCloud('dot');
  assert.deepEqual(h.window.mecodeCloud.opened,['dot']);
  assert.ok(h.window.mecodeCloud.closed>=1);
  h.api.show();
  h.componentOpts.openCloud('https://example.com');
  assert.equal(h.window.mecodeCloud.opened.length,1,'unknown sites are ignored');
  // Detaching hides the main panel and asks Tauri for the single separate window.
  h.componentOpts.detach();
  await h.flush();
  assert.equal(h.elements['shtab-panel'].hidden,true);
  assert.ok(h.calls.some(([name])=>name==='open_shtab'));
  h.api.show();
  h.api.close();
  assert.equal(h.elements['shtab-panel'].hidden,true);
  assert.equal(h.api.isVisible(),false);
  assert.equal(h.hidden.at(-1),1);
});

test('Minimizing the main window pauses Shtab only while its screen is open and wakes it once',async()=>{
  const h=harness(false);
  h.api.show();
  assert.equal(h.shown.length,1);
  h.emit('mecode-window-minimized');
  assert.equal(h.hidden.length,1,'minimizing hides the client once');
  h.emit('mecode-window-minimized');
  assert.equal(h.hidden.length,1,'repeated minimize signal is ignored');
  h.emit('mecode-window-restored');
  assert.equal(h.shown.length,2,'restore asks for data once');
  h.emit('mecode-window-restored');
  assert.equal(h.shown.length,2,'repeated restore signal is ignored');
  // document.hidden follows the same path when WebView2 reports it.
  h.context.document.hidden=true;
  h.emit('visibilitychange');
  assert.equal(h.hidden.length,2);
  h.context.document.hidden=false;
  h.emit('visibilitychange');
  assert.equal(h.shown.length,3);
  // A closed screen stays silent on minimize and restore.
  h.api.close();
  const calls=[h.hidden.length,h.shown.length];
  h.emit('mecode-window-minimized');
  h.emit('mecode-window-restored');
  assert.deepEqual([h.hidden.length,h.shown.length],calls);
});

test('The tile raises an existing separate window instead of opening a second panel',async()=>{
  const h=harness(false);
  h.window.__TAURI__.core.invoke=async(name,args)=>{h.calls.push([name,args]);if(name==='focus_shtab')return true;};
  await h.elements['nav-shtab'].listeners.click();
  assert.deepEqual(h.calls.map(c=>c[0]),['focus_shtab']);
  assert.equal(h.api.isVisible(),false,'main panel stays closed while the second window is raised');
});

test('Phone Shtab uses the same panel and opens cloud sites in the phone browser',async()=>{
  const h=harness(true);
  assert.equal(h.componentOpts.mode,'phone');
  h.api.show();
  h.componentOpts.openCloud('dot');
  await h.flush();
  assert.ok(h.calls.some(([name,args])=>name==='settings_open_url'&&args.url==='https://chatgpt.com/dots'));
  assert.deepEqual(h.opened,['dot']);
  h.api.show();h.componentOpts.openCloud('duet');await h.flush();
  assert.ok(h.calls.some(([name,args])=>name==='settings_open_url'&&args.url==='https://claude.ai/duet'));
  assert.deepEqual(h.opened,['dot','duet']);
  const before=h.calls.length;
  h.componentOpts.detach();await h.flush();
  assert.equal(h.calls.length,before,'the phone has no separate native window');
  h.componentOpts.openCloud('https://evil.example');
  assert.equal(h.opened.length,2);
});

function windowHarness(){
  const root={id:'shtab-panel',textContent:''};
  const calls=[],renders=[],errors=[],shown=[],hidden=[],saved=[],replies=[],vis=[];
  const listeners={};
  const listen=(type,fn)=>{(listeners[type]??=[]).push(fn);};
  const emit=type=>{for(const fn of listeners[type]||[])fn({type});};
  let client,componentOpts,snapshotHook,errorHook;
  const window={addEventListener:listen,
    __TAURI__:{core:{invoke:async(name,args)=>{calls.push([name,args]);return true;}}},
    createShtabClient(o){snapshotHook=o.onSnapshot;errorHook=o.onError;assert.equal(o.standalone,true);
      client={show(){shown.push(1);},hide(){hidden.push(1);},receive(){},connected(){},save(t){saved.push(t);},opened(){},reply(r,t){replies.push([r,t]);},destroy(){}};
      return client;},
    mountShtab(r,o){assert.equal(r,root);componentOpts=o;return {render(s){renders.push(s);},setVisible(v){vis.push(v);},showError(e){errors.push(e);},destroy(){}};}};
  const document={hidden:false,addEventListener:listen,getElementById:id=>id==='shtab-panel'?root:null};
  const context={window,document};
  vm.runInContext(ui('shtab-window.js'),vm.createContext(context));
  const flush=()=>new Promise(done=>setImmediate(done));
  return {window,document,calls,renders,errors,shown,hidden,saved,replies,vis,componentOpts,root,emit,
    snapshot:s=>snapshotHook(s),fail:e=>errorHook(e),flush};
}

test('Separate Shtab window creates a standalone client and sends choices to the main window',async()=>{
  const h=windowHarness();
  assert.equal(h.componentOpts.mode,'window');
  assert.ok(h.shown.length>=1,'show() is called when the screen appears');
  assert.deepEqual(h.vis,[true]);
  const snap={version:1,revision:1,agents:[],tasks:[],events:[]};
  h.snapshot(snap);
  assert.equal(h.renders[0],snap);
  h.fail('нет связи');
  assert.deepEqual(h.errors,['нет связи']);
  h.componentOpts.save({tasks:[]});
  h.componentOpts.reply('r1','ответ');
  assert.deepEqual(h.saved,[{tasks:[]}]);
  assert.deepEqual(h.replies,[['r1','ответ']]);
  h.componentOpts.openRoom('r1');await h.flush();
  h.componentOpts.openRoom('');await h.flush();
  assert.deepEqual(h.calls.map(c=>c[0]),['shtab_open_room']);
  assert.equal(h.calls[0][1].roomId,'r1');
  h.componentOpts.openFiles('r2');await h.flush();
  assert.equal(h.calls.at(-1)[0],'shtab_open_room');
  assert.equal(h.calls.at(-1)[1].roomId,'r2');
  assert.equal(h.calls.at(-1)[1].files,true);
  await h.componentOpts.openDrive();
  assert.equal(h.calls.at(-1)[0],'settings_open_url');
  assert.equal(h.calls.at(-1)[1].url,'https://drive.google.com/');
  h.componentOpts.openCloud('duet');await h.flush();
  h.componentOpts.openCloud('https://example.com');await h.flush();
  assert.equal(h.calls.at(-1)[0],'shtab_open_cloud');assert.equal(h.calls.at(-1)[1].id,'duet');
  assert.equal(h.calls.filter(c=>c[0]==='shtab_open_cloud').length,1);
  h.componentOpts.attach();await h.flush();
  assert.equal(h.calls.at(-1)[0],'return_shtab');
  assert.ok(h.hidden.length>=1);
  assert.equal(h.vis.at(-1),false);
});

test('Separate Shtab window hides on minimize and returns once with a single show',async()=>{
  const h=windowHarness();
  assert.equal(h.shown.length,1);
  h.emit('mecode-window-minimized');
  assert.equal(h.hidden.length,1);
  h.emit('mecode-window-minimized');
  assert.equal(h.hidden.length,1);
  h.emit('mecode-window-restored');
  assert.equal(h.shown.length,2);
  h.emit('mecode-window-restored');
  assert.equal(h.shown.length,2);
  h.document.hidden=true;
  h.emit('visibilitychange');
  assert.equal(h.hidden.length,2);
  h.document.hidden=false;
  h.emit('visibilitychange');
  assert.equal(h.shown.length,3);
});

test('Shtab pages load external scripts in dependency order and keep CSP clean',()=>{
  const main=ui('index.html');
  const order=['shtab-client.js','shtab-rooms.js','shtab.js','shtab-main.js'].map(name=>main.indexOf(`src="${name}"`));
  assert.ok(order.every(i=>i>=0)&&order.every((v,i)=>!i||v>order[i-1]),order);
  assert.match(main,/<link[^>]+href="shtab.css"/);
  assert.match(main,/id="shtab-panel"[^>]*hidden/);
  const page=ui('shtab.html');
  const scripts=['i18n.js','shtab-client.js','shtab-rooms.js','shtab.js','shtab-window.js'].map(name=>page.indexOf(`src="${name}"`));
  assert.ok(scripts.every(i=>i>=0)&&scripts.every((v,i)=>!i||v>scripts[i-1]),scripts);
  assert.doesNotMatch(page,/<script(?![^>]*\bsrc=)/);
  assert.doesNotMatch(page,/(?:^|\s)on[a-z]+\s*=/i);
  assert.doesNotMatch(page,/https?:\/\//);
  assert.match(page,/id="shtab-panel"/);
});

test('Project menu, orbit widgets and work views no longer link to the removed cloud button',()=>{
  const menu=ui('project-menu.js'),orbit=ui('orbit-widgets.js'),views=ui('work-views.js'),phone=ui('phone.css');
  assert.doesNotMatch(menu,/open-cloud|Облачные агенты/);
  assert.doesNotMatch(orbit,/open-cloud/);
  assert.match(views,/mecodeShtab\?\.close/);
  assert.doesNotMatch(phone,/nav-duet|nav-dot|open-cloud/);
});

test('The main page forwards events, connection and chat navigation into Shtab',()=>{
  const app=ui('app.js');
  assert.match(app,/function applyEvent\(event\) \{[\s\S]{0,120}mecodeShtab\?\.receive/);
  assert.match(app,/function setConnection\(value\) \{[\s\S]{0,900}mecodeShtab\?\.connected/);
  assert.match(app,/if \(!syncing\) window\.mecodeCloud\?\.close\(\);[\s\S]{0,100}mecodeShtab\?\.close/);
  assert.match(app,/if \(open\) \{[\s\S]{0,100}window\.mecodeCloud\?\.close\(\);[\s\S]{0,100}mecodeShtab\?\.close/);
  assert.match(app,/function renderRooms\(\) \{[\s\S]*?mecodeShtab\?\.refreshBadge/);
});

test('Cloud cards copy the active draft on demand and open only known sites',async()=>{
  const h=harness(), copied=[];
  h.context.navigator={clipboard:{writeText:async text=>copied.push(text)}};
  h.context.draft={value:'  '};
  assert.equal(h.componentOpts.hasDraft(),false);
  h.context.draft.value=' Привет! ';
  assert.equal(h.componentOpts.hasDraft(),true);
  assert.deepEqual(copied,[]);
  await h.componentOpts.copyDraft();
  assert.deepEqual(copied,['Привет!']);
  for(const id of ['dot','duet','other'])await h.componentOpts.openBrowser(id);
  assert.deepEqual(h.calls.map(([method,args])=>[method,args.id]),[['cloud_agent_browser','dot'],['cloud_agent_browser','duet']]);
  assert.deepEqual(h.opened,['dot','duet']);
  assert.equal(harness(true).componentOpts.openBrowser,null);
});
