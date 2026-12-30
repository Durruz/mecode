'use strict';
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs'), path = require('node:path'), vm = require('node:vm');
const read = file => fs.readFileSync(path.join(__dirname, '../ui', file), 'utf8');
const g = vm.runInNewContext(read('canvas-geometry.js') + ';canvasGeometry');

const box = (id, x, y, w = 420, h = 560) => ({id, x, y, w, h});
const near = (a, b, text) => assert.ok(Math.abs(a - b) < 1e-6, `${text || ''} ${a} ≠ ${b}`);
const placed = (boxes, spots) => boxes.map(b => ({...b, ...spots.get(b.id)}));
function apart(boxes) {
  for (const a of boxes) for (const b of boxes) if (a !== b) assert.ok(!g.overlaps(a, b), `${a.id} лежит на ${b.id}`);
}

test('Доска · точка под курсором не сдвигается при смене масштаба', () => {
  let camera = {x: 120, y: -40, zoom: .8};
  const cursor = {x: 700, y: 333}, before = g.toWorld(camera, cursor);
  for (const zoom of [1.1, .3, 99, 0]) {
    camera = g.zoomAt(camera, cursor, zoom);
    near(g.toWorld(camera, cursor).x, before.x);
    near(g.toWorld(camera, cursor).y, before.y);
    assert.ok(camera.zoom >= g.minZoom && camera.zoom <= g.maxZoom);
  }
});

test('Доска · «Вписать» показывает все окна и не увеличивает одно маленькое', () => {
  const size = {w: 1200, h: 800}, boxes = [box('a', -900, 40), box('b', 2400, 1500)];
  const camera = g.fit(g.bounds(boxes), size), view = g.screen(camera, size);
  for (const b of boxes) assert.ok(b.x >= view.x && b.y >= view.y && b.x + b.w <= view.x + view.w && b.y + b.h <= view.y + view.h, b.id);
  assert.equal(g.fit(g.bounds([box('a', 0, 0, 200, 100)]), size).zoom, 1);
  assert.equal(g.fit(null, size).zoom, 1);
});

test('Доска · новое окно находит свободное место рядом', () => {
  const boxes = [];
  for (let i = 0; i < 25; i++) boxes.push({...box('n' + i, 0, 0), ...g.freeSpot(boxes, {w: 420, h: 560}, {x: 0, y: 0})});
  apart(boxes);
  assert.deepEqual({...g.freeSpot([box('a', 0, 6)], {w: 420, h: 560}, {x: 480, y: 290})}, {x: 460, y: 6}, 'вровень с соседом');
  // Двадцать пять окон держатся кучно, а не уходят в одну линию.
  const all = g.bounds(boxes);
  assert.ok(all.w < 6000 && all.h < 6000, JSON.stringify(all));
});

test('Доска · окно прилипает к ближней кромке и показывает линию', () => {
  const other = box('b', 500, 100);
  const {dx, dy, guides} = g.snap(box('a', 38, 104), [other], 8);
  assert.equal(dy, -4);
  assert.equal(dx, 0, 'до соседа по горизонтали далеко');
  assert.deepEqual({...guides[0]}, {y1: 100, y2: 100, x1: 38, x2: 920});
  assert.equal(g.snap(box('a', 38, 120), [other], 8).guides.length, 0);
});

test('Доска · раскладки не кладут окна друг на друга', () => {
  const boxes = Array.from({length: 12}, (_, i) => box('n' + i, (i * 137) % 500, (i * 71) % 300, 300 + (i % 3) * 90, 240 + (i % 4) * 110));
  const start = {x: 10, y: 20};
  for (const spots of [g.grid(boxes, [], start, 1.6), g.row(boxes, [], start), g.groups(boxes, start, b => ({key: b.w, label: String(b.w)})).spots]) {
    assert.equal(spots.size, boxes.length);
    const done = placed(boxes, spots);
    apart(done);
    assert.equal(g.bounds(done).x, 10);
    assert.equal(g.bounds(done).y, 20);
  }
  const wide = g.bounds(placed(boxes, g.grid(boxes, [], start, 1.6)));
  assert.ok(wide.w / wide.h > .8 && wide.w / wide.h < 3.2, `сетка вытянута: ${wide.w}×${wide.h}`);
});

test('Доска · источник стоит раньше того, кто его читает, замкнутые провода не вешают раскладку', () => {
  const boxes = [box('c', 0, 0), box('b', 500, 0), box('a', 1000, 0)];
  const ids = wires => g.flowOrder(boxes, wires).map(b => b.id).join('');
  assert.equal(ids([]), 'cba');
  assert.equal(ids([{from: 'a', to: 'b'}, {from: 'b', to: 'c'}]), 'abc');
  assert.equal(ids([{from: 'a', to: 'b'}, {from: 'b', to: 'a'}]).length, 3);
});

test('Доска · «Ждать ответа» не замыкает чаты в круг', () => {
  const wires = [{from: 'a', to: 'b'}, {from: 'b', to: 'c'}];
  assert.ok(g.closesLoop(wires, 'c', 'a'), 'цепочка a → b → c замкнулась бы');
  assert.ok(g.closesLoop(wires, 'b', 'a'));
  assert.ok(!g.closesLoop(wires, 'a', 'c'), 'второй путь в ту же сторону кругом не считается');
  assert.ok(!g.closesLoop(wires, 'd', 'a'));
});

test('Доска · заголовок группы стоит над её столбцом', () => {
  const boxes = [box('a', 0, 0), box('b', 0, 700), box('c', 500, 0)];
  const {spots, labels} = g.groups(boxes, {x: 0, y: 0}, b => b.id === 'c' ? {key: 1, label: 'Ждут', rank: 0} : {key: 2, label: 'Готово', rank: 1});
  assert.deepEqual([...labels].map(l => [l.text, l.count, l.x]), [['Ждут', 1, 0], ['Готово', 2, 460]]);
  assert.equal(spots.get('c').x, 0);
});

test('Доска · провод идёт дугой над соседями и сверху вниз к нижнему окну', () => {
  const a = box('a', 0, 100), b = box('b', 500, 120), under = box('d', 200, 900);
  const arc = g.wirePath(a, b);
  assert.deepEqual([{...arc.start}, {...arc.end}], [{x: 210, y: 100}, {x: 710, y: 120}]);
  assert.ok(arc.middle.y < 100, 'дуга поднимается над окнами');
  const drop = g.wirePath(a, under), back = g.wirePath(under, a);
  assert.deepEqual([drop.start.y, drop.end.y], [660, 900]);
  assert.deepEqual([back.start.y, back.end.y], [900, 660]);
  assert.match(drop.d, /^M[\d.-]+ [\d.-]+C/);
});

test('Доска · просыпаются только видимые ленты, не больше предела', () => {
  const boxes = Array.from({length: 40}, (_, i) => box('n' + i, (i % 8) * 460, Math.floor(i / 8) * 600));
  const size = {w: 1400, h: 900};
  const ids = g.awake(boxes, {x: 0, y: 0, zoom: .5}, size, {limit: 10});
  assert.equal(ids.size, 10);
  assert.ok(!ids.has('n39'), 'дальний угол спит');
  assert.equal(g.awake(boxes, {x: 0, y: 0, zoom: .3}, size).size, 0, 'издалека все окна — карточки');
  assert.deepEqual([...g.awake(boxes, {x: 0, y: 0, zoom: .3}, size, {keep: new Set(['n39'])})], ['n39'], 'окно, где пишут, не засыпает');
});

test('Доска · ход, оборванный перезапуском, ждёт человека', () => {
  const state = vm.runInNewContext('class SplitChat {}\n' + read('canvas-chat.js') + ';canvasState', {modeState: () => null, roomIsUnread: () => true});
  const word = (author, text) => ({author, kind: 'chat', text, asks: false});
  const cut = state({busy: [], queued: []}, word('system', 'Ход (Claude, Codex) был прерван перезапуском Mecode.'));
  assert.deepEqual([cut.key, cut.rank, cut.text], ['error', 0, 'Прервано']);
  assert.equal(state({busy: [], queued: []}, word('claude', 'Кольца готовы.')).text, 'Новый ответ');
});
