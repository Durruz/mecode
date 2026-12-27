'use strict';
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const code = require('node:fs').readFileSync(require('node:path').join(__dirname, '../ui/commands.js'), 'utf8');

function setup(overrides = {}) {
  const errors = [], calls = [];
  const ctx = vm.createContext({
    messageAgents:['claude','codex','acp-1'], names:{claude:'Claude',codex:'Codex','acp-1':'Basalt'},
    acpProfiles:[{id:'acp-1',alias:'basalt',name:'Basalt',enabled:true}], providerInfo:new Map(), disabledAgentMap:{},
    rooms:new Map([['r',{default_target:'all',sessions:{claude:'a',codex:'b'}}]]), homeTarget:'all', drafts:new Map(), activeId:'r',
    history:new Map([['r',new Map([[1,{author:'user',kind:'chat'}],[2,{author:'codex',kind:'chat'}],[3,{author:'claude',kind:'compact'}]])]]),
    messagesFor:(id) => ctx.history.get(id) || new Map(),
    showChatError:(_, error) => { if (error) errors.push(error.message); }, showError:(_, error) => { if (error) errors.push(error.message); },
    clearRoomContext:async (id) => calls.push(['clear',id]), compactRoomContext:async (id, keep) => calls.push(['сводка',id,keep]),
    request:async (...call) => { calls.push(call); return {}; }, roomPath:(id, tail) => id + tail,
    applyEvent:() => {}, confirmChatAction:async () => true, ...overrides
  });
  vm.runInContext(code + ';globalThis.list=chatCommands', ctx);
  const inputs = [];
  return {ctx, errors, calls, inputs, plain:(value) => JSON.parse(JSON.stringify(value)),
    run:(text, id = 'r') => ctx.commandText(id, text, (value) => { inputs.push(value); ctx.drafts.set(id, value); })};
}

test('Команда распознаётся по обоим именам, а путь и текст с «/» внутри остаются сообщением', async () => {
  const {ctx, run, errors} = setup();
  assert.equal(ctx.parseCommand('/compact сохрани порт').command.name, 'compact');
  assert.equal(ctx.parseCommand('/СЖАТЬ\nсохрани порт').rest, 'сохрани порт');
  for (const text of ['/api/rooms не отвечает', '/ ', ' /clear', 'набери /clear', '/clear.', 'привет']) assert.equal(ctx.parseCommand(text), null, text);
  for (const text of ['/api/rooms не отвечает', '/cowork сделай сайт', ' /clear']) assert.equal(await run(text), text);
  assert.deepEqual(errors, []);
  const words = ctx.list.flatMap(({name, alias}) => [name, alias]);
  assert.equal(new Set(words).size, words.length);
  for (const word of words) assert.ok(ctx.parseCommand('/' + word).command, word);
  for (const command of ctx.list) assert.equal([command.run, command.prompt, command.text].filter(Boolean).length, 1, command.name);
});

test('Опечатка подсказывает команду и не уходит агенту', async () => {
  const {run, errors, inputs, calls} = setup();
  for (const [typo, name] of [['/compat','compact'], ['/claer','clear'], ['/сжат','сжать'], ['/reveiw','review']]) {
    assert.equal(await run(typo), null);
    assert.match(errors.pop(), new RegExp(`имели в виду /${name}\\.`));
  }
  assert.deepEqual([inputs, calls], [[], []], 'набранное остаётся в поле');
  assert.equal(await run('/btw'), null);
  assert.match(errors.pop(), /Допишите вопрос/);
});

test('Быстрый вопрос сохраняет черновик и не дублирует адресата', () => {
  const draft = {focus(){}, dispatchEvent(){}, setSelectionRange(){}};
  const {ctx, calls} = setup({draft, Event});
  for(const text of ['какой план дальше', '@claude какой план дальше', '/кстати какой план дальше']){
    draft.value=text;
    ctx.prepareAside('claude');
    ctx.prepareAside('claude');
    assert.equal(draft.value,'/btw @claude какой план дальше');
  }
  assert.deepEqual(calls,[]);
});

test('Ответ в сторону разбирается по строкам даже при разрыве символа UTF-8',async()=>{
  const {ctx} = setup({TextDecoderStream});
  const data = Buffer.from('{"preview":"По"}\n{"preview":"Порт"}\n{"answer":"Порт 5173"}\n');
  const stream = (chunks)=>new Response(new ReadableStream({start(controller){
    for (const chunk of chunks) controller.enqueue(chunk);
    controller.close();
  }}), {headers:{'content-type':'application/x-ndjson'}});
  const seen=[];
  assert.equal(await ctx.readAside(stream([data.subarray(0,13), data.subarray(13)]),t=>seen.push(t)),'Порт 5173');
  assert.deepEqual(seen,['По','Порт']);
  await assert.rejects(ctx.readAside(stream([data.subarray(0,13)]),()=>{}),/прервался/);
  await assert.rejects(ctx.readAside(stream([Buffer.from('{"error":"Отказ"}\n')]),()=>{}),/Отказ/);
  assert.equal(await ctx.readAside(Response.json({answer:'Готово'})),'Готово');
});

test('Список открывается, пока набрано начало имени', () => {
  const {ctx, plain} = setup();
  assert.equal(ctx.commandOptions('/', 1).length, ctx.list.length);
  assert.deepEqual(plain(ctx.commandOptions('/co', 3).map(({token}) => token)), ['/compact', '/commit', '/continue', '/copy']);
  assert.deepEqual(plain(ctx.commandOptions('/ко', 3).map(({token}) => token)), ['/коммит', '/копировать', '/команды']);
  for (const [text, caret] of [['/clear ', 7], ['текст /', 7], ['/cl', 1], ['', 0], ['/api/', 5]]) assert.equal(ctx.commandOptions(text, caret), null, text);
});

test('Задание получает один агент, а выбранный и названный адресат сохраняются', async () => {
  const {ctx, run} = setup();
  assert.match(await run('/status'), /^@codex Коротко напиши/, 'последним отвечал Codex');
  assert.match(await run('/review только сервер'), /^@codex [\s\S]+\n\nУточнение: только сервер$/);
  assert.match(await run('/test @claude ядро'), /^@claude Запусти тесты[\s\S]+Уточнение: ядро$/);
  assert.match(await run('/ревью @Клод'), /^@claude Проверь[^@]+$/);
  assert.match(await run('/test ядро, пусть делает @claude.'), /^Запусти тесты[\s\S]+@claude\.$/);
  assert.match(await run('/test пакет @types/node'), /^@codex /, 'имя пакета не выбирает адресата');
  assert.match(await run('/status @все'), /^Коротко/);
  ctx.disabledAgentMap = {codex:true};
  assert.match(await run('/status'), /^@claude /);
  ctx.rooms.get('r').default_target = 'claude';
  assert.match(await run('/status'), /^Коротко/);
  ctx.disabledAgentMap = {};
  assert.match(await run('/status @codex'), /^@codex Коротко[^@]+$/, 'названный важнее выбранного');
  ctx.disabledAgentMap = {codex:true};
  assert.match(await run('/init', null), /^@claude Изучи проект/, 'на стартовом экране чат создаётся из сообщения');
});

test('Второе мнение просят у другого агента', async () => {
  const {ctx, run, errors} = setup();
  assert.match(await run('/second'), /^@claude Проверь последний ответ Codex/);
  assert.match(await run('/мнение @basalt безопасность'), /^@basalt [\s\S]+Обрати внимание: безопасность$/);
  assert.equal(await run('/second @codex'), null);
  assert.match(errors.pop(), /сам себя/);
  ctx.disabledAgentMap = {claude:true, acp:true};
  ctx.acpProfiles = []; ctx.messageAgents = ['claude','codex'];
  assert.equal(await run('/second'), null);
  assert.match(errors.pop(), /второго агента/);
  ctx.history.clear();
  assert.equal(await run('/second'), null);
  assert.match(errors.pop(), /нет ответа/);
});

test('Сжатие и сброс обращаются к нужным агентам, после ошибки текст возвращается', async () => {
  const {ctx, run, calls, inputs, errors, plain} = setup();
  await run('/compact сохрани порт');
  await run('/compact @claude');
  await run('/compact @basalt важное');
  await run('/reset codex');
  await run('/reset @basalt');
  await run('/clear');
  assert.deepEqual(plain(calls), [
    ['r/compact-sessions','POST',{agent:null,wish:'сохрани порт'}], ['r/compact-sessions','POST',{agent:'claude',wish:''}],
    ['сводка','r','важное'], ['r/agents/codex/reset','POST'], ['r/agents/acp-1/reset','POST'], ['clear','r']]);
  assert.ok(inputs.every((value) => value === ''));
  assert.equal(await run('/reset'), null);
  assert.match(errors.pop(), /\/reset claude, \/reset codex, \/reset basalt/);
  assert.equal(inputs.at(-1), '/reset');
  ctx.request = async () => { throw new Error('Чат занят'); };
  assert.equal(await run('/compact порт'), null);
  assert.deepEqual([errors.pop(), inputs.at(-1)], ['Чат занят', '/compact порт']);
  assert.equal(await run('/clear', null), null);
  assert.match(errors.pop(), /Сначала откройте чат/);
});
