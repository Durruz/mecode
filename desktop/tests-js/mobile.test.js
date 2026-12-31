'use strict';
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const fs = require('node:fs');
const vm = require('node:vm');
const html = fs.readFileSync(path.resolve(__dirname, '../../crates/mecode-server/web/index.html'), 'utf8');
const script = html.split('<script type="module">')[1].split('</script>')[0];
const slice = (from, to) => script.slice(script.indexOf(from), script.indexOf(to, script.indexOf(from)));

test('Веб-чат: уровни FreeHand и стороннего профиля не заимствуются у Claude', () => {
  const entries = vm.runInNewContext(slice('function providerModels(', 'async function drawModelPicker')+';providerModels');
  const catalog = {claude: [{id:'shared', efforts:['claude-only']}]};
  const profile = {visible_models:['shared']};
  const levels = p => Array.from(entries('acp-1', p, catalog, {})[1].efforts);
  assert.deepEqual(levels({...profile, freehand:true}), ['low','medium','high']);
  assert.deepEqual(levels(profile), []);
  assert.deepEqual(entries('claude',{},catalog,{})[1].efforts,['claude-only']);
});

test('Веб-чат: загрузка блокирует отправку только своего чата, включая адресат Всем', () => {
  const nodes = new Map();
  const $ = id => { if (!nodes.has(id)) nodes.set(id,{children:[]}); return nodes.get(id); };
  const context = vm.createContext({$, caps:{readonly:false,upload_bytes:500}, openingRoom:null, cur:{id:'a',default_target:'all'}});
  vm.runInContext(slice('const drafts = new Map()', 'function activateDraft()'),context);
  const a=context.draftFor('a'); a.files.push({});a.text='Фото';
  context.updateControls();assert.equal($('#send').disabled,true);
  context.cur={id:'b'};const b=context.draftFor('b');assert.equal(b.files.length,0);assert.equal(b.text,'');
  b.text='Отправить'; context.updateControls();assert.equal($('#send').disabled,false);
  context.cur={id:'a'}; a.files[0].id='confirmed';context.updateControls();assert.equal($('#send').disabled,false);
  context.caps.readonly=true;context.updateControls();assert.equal($('#send').disabled,true);assert.equal($('#composer').hidden,true);
});

test('Веб-чат: режимы показывают слова, а не служебные данные', () => {
  const text = vm.runInNewContext(slice('function messageText(', 'function render(message)')+';messageText');
  const said = (author, kind, body) => text({author, kind, text: body});
  assert.equal(said('system','pair','<mecode_review round="1" of="2">\nПроверь'), 'Проверка работы');
  assert.equal(said('system','persistent','<mecode_persistent_round>\nЦель: "x"\n```mecode-persistent\n{}\n```\n</mecode_persistent_round>'), 'Следующий шаг');
  assert.equal(said('system','persistent','Тесты проходят.\n\n```mecode-pilot\n{"steps":[]}\n```'), 'Тесты проходят.');
  assert.equal(said('system','pair','Команда взялась за задачу.\n\n```mecode-team\n{"run":"1"}\n```'), 'Команда взялась за задачу.');
  assert.equal(said('claude','chat','Готово.\n```mecode-fixes\n{"items":[]}\n```'), 'Готово.');
  assert.equal(said('claude','chat','Код:\n```js\nlet a;\n```'), 'Код:\n```js\nlet a;\n```');
});
