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

test('Доска · «Ждать ответа» не замыкает чаты в круг', () => {
  const wires = [{from: 'a', to: 'b'}, {from: 'b', to: 'c'}];
  assert.ok(g.closesLoop(wires, 'c', 'a'), 'цепочка a → b → c замкнулась бы');
  assert.ok(g.closesLoop(wires, 'b', 'a'));
  assert.ok(!g.closesLoop(wires, 'a', 'c'), 'второй путь в ту же сторону кругом не считается');
  assert.ok(!g.closesLoop(wires, 'd', 'a'));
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

// Схема человека: главный чат сверху, два исполнителя, снизу проверяющий, который отдаёт итог главному.
const plan = {top: box('top', 0, 0, 940, 350), left: box('left', 20, 470, 260, 350), right: box('right', 660, 470, 260, 350), low: box('low', 340, 900, 270, 350)};
// Рука не ведёт мышь по линейке: между точками есть мелкая дрожь.
const hand = (...stops) => stops.slice(1).flatMap((to, i) => Array.from({length: 40}, (_, n) => {
  const from = stops[i], t = (n + 1) / 40;
  return {x: from[0] + (to[0] - from[0]) * t + Math.sin(n * 2.1) * 3, y: from[1] + (to[1] - from[1]) * t + Math.cos(n * 1.7) * 3};
}));
const clean = value => JSON.parse(JSON.stringify(value));
const hits = (line, b) => line.spots.filter(p => p.x > b.x && p.x < b.x + b.w && p.y > b.y && p.y < b.y + b.h).length;

test('Доска · провод выходит из той стороны, за которую взялись', () => {
  const {low, right} = plan;
  for (const [side, start, stop] of [['right', [610, 1075], [790, 645]], ['left', [340, 1075], [150, 645]], ['top', [475, 900], [150, 645]]]) {
    const to = side === 'right' ? right : plan.left, line = g.trace(low, side, hand(start, stop), to);
    const {x, y} = g.anchor(low, side);
    assert.deepEqual(clean(line.start), {x, y}, side);
    assert.equal(line.wire.bends, undefined, 'вели прямо, изгибов нет');
    if (side !== 'top') assert.equal(line.wire.from_side, side);
    assert.ok(g.sides.includes(line.side));
    assert.deepEqual(clean(line.end), clean((({x, y}) => ({x, y}))(g.anchor(to, line.side))), 'линия приходит в середину стороны');
    assert.doesNotMatch(line.d, /NaN|Infinity/);
  }
  // Мышь прошла наискосок через своё окно: линия всё равно выходит оттуда, где за неё взялись, и за окном не прячется.
  const slant = g.trace(plan.left, 'left', hand([20, 645], [420, 1040]), low);
  assert.deepEqual([clean(slant.wire), hits(slant, plan.left)], [{from_side: 'left'}, 0]);
  // Отпустили у самой кромки — линия придёт именно к ней.
  assert.equal(g.trace(low, 'right', hand([610, 1075], [910, 645]), right).wire.to_side, 'right');
});

test('Доска · обычный провод доска по-прежнему ведёт сама', () => {
  const {top, low} = plan;
  // Из верхней точки вниз прямо через своё окно: сторона человеку не важна.
  assert.deepEqual(clean(g.trace(top, 'top', hand([470, 0], [475, 1075]), low).wire), {});
  assert.deepEqual(clean(g.trace(top, 'bottom', hand([470, 350], [475, 1075]), low).wire), {}, 'та же сторона, что выбрала бы доска');
  assert.equal(g.wirePath(top, low, {}).d, g.wirePath(top, low).d);
  // Соседи в ряду: верхняя точка, как и раньше, даёт дугу над окнами.
  const {left, right} = plan, arc = g.trace(left, 'top', hand([150, 470], [790, 645]), right);
  assert.deepEqual([clean(arc.wire), arc.d], [{}, g.wirePath(left, right).d]);
  assert.deepEqual(clean(g.plain(top, low, {from_side: 'bottom'})), {});
  assert.deepEqual(clean(g.plain(top, low, {from_side: 'left'})), {from_side: 'left'});
});

test('Доска · линия в обход окон остаётся такой, как её провели', () => {
  const {top, right, low} = plan, trail = hand([610, 1075], [1080, 1040], [1090, 300], [925, 180]);
  const line = g.trace(low, 'right', trail, top);
  assert.deepEqual([line.wire.from_side, line.wire.to_side], ['right', 'right']);
  assert.ok(line.wire.bends.length >= 2 && line.wire.bends.length <= 24, String(line.wire.bends.length));
  assert.equal(hits(line, right), 0, 'линия обошла исполнителя, а не прошла за ним');
  assert.ok(Math.max(...line.spots.map(p => p.x)) > 1040, 'обход там, где вели мышь');
  // Окна уехали вместе — форма та же. Уехало одно — концы остаются на своих сторонах.
  const move = (b, x, y) => ({...b, x: b.x + x, y: b.y + y}), same = g.wirePath(move(low, 300, -80), move(top, 300, -80), line.wire);
  line.spots.forEach((p, i) => { near(same.spots[i].x, p.x + 300); near(same.spots[i].y, p.y - 80); });
  const one = g.wirePath(move(low, 0, 500), top, line.wire);
  assert.deepEqual([clean(one.start), clean(one.end)], [{x: 610, y: 1575}, {x: 940, y: 175}]);
  // Пока мышь над пустым местом, линия идёт за ней.
  const open = g.trace(low, 'right', trail.slice(0, 80), null);
  assert.ok(Math.hypot(open.end.x - trail[79].x, open.end.y - trail[79].y) < 1);
  // Клякса из тысячи точек не раздувает доску.
  const mess = Array.from({length: 1000}, (_, i) => ({x: 1100 + Math.cos(i / 9) * 220, y: 500 + Math.sin(i / 7) * 420}));
  const teeth = Array.from({length: 40}, (_, i) => ({x: 1000 + i * 14, y: i % 2 ? 500 : 800}));
  for (const scrawl of [mess, teeth]) {
    const wild = g.trace(low, 'right', [...scrawl, {x: 800, y: 200}], top).wire;
    assert.ok(wild.bends.length <= 24 && wild.bends.every(b => b.at >= 0 && b.at <= 1 && Number.isFinite(b.x + b.y)), String(wild.bends.length));
  }
});

test('Доска · готовую линию гнут мышью, а вернув на место, выпрямляют', () => {
  const {top, low} = plan, before = g.wirePath(top, low), at = before.middle;
  const taken = g.bendAt(top, low, {}, at, 14);
  assert.deepEqual([taken.index, taken.wire.from_side, taken.wire.to_side], [0, 'bottom', 'top']);
  const bent = g.moveBend(top, low, taken.wire, 0, {x: at.x - 400, y: at.y});
  assert.ok(Math.min(...g.wirePath(top, low, bent).spots.map(p => p.x)) < at.x - 380);
  assert.deepEqual(clean(g.easeBend(top, low, bent, 0, 10)), clean(bent), 'изгиб нужен');
  assert.deepEqual(clean(g.easeBend(top, low, g.moveBend(top, low, bent, 0, at), 0, 10)), {}, 'возврат на линию убирает изгиб');
  // Второй раз взялись за тот же изгиб: нового рядом не появляется.
  const [spot] = g.bendSpots(top, low, bent), again = g.bendAt(top, low, bent, {x: spot.x + 5, y: spot.y}, 14);
  assert.equal(again.wire.bends.length, 1);
  // Второй изгиб встаёт по порядку пути.
  const line = g.wirePath(top, low, bent), late = line.spots.at(-4), two = g.bendAt(top, low, bent, late, 5);
  assert.deepEqual([two.index, two.wire.bends.length], [1, 2]);
  assert.deepEqual(clean(g.easeBend(top, low, g.moveBend(top, low, bent, 0, at), 0, 10)), {}, 'вернули на место — провод снова обычный');
});

test('Доска · линия не прячется за окнами, которые рука обошла', () => {
  // Длинный провод: обход одного окна мало отличается от прямой, но рисунок остаётся.
  const a = box('a', 0, 0, 200, 200), b = box('b', 1200, 0, 200, 200), wall = box('m', 570, 0, 260, 200);
  const over = hand([200, 100], [520, -40], [880, -40], [1205, 100]);
  const long = g.trace(a, 'right', over, b, 1, [wall]);
  assert.ok(long.wire.bends.length && !hits(long, wall));
  assert.equal(g.trace(a, 'right', hand([200, 100], [1205, 100]), b, 1, [wall]).wire.bends, undefined, 'вели прямо сквозь окно — изгибы никто не рисовал');
  // Окно, к которому ведут, тоже обходят: линия не режет его насквозь.
  const {top, right, low} = plan, behindTop = hand([610, 1075], [1000, 1040], [962, 180], [955, -20], [470, -18], [470, 6]);
  const round = g.trace(low, 'right', behindTop, top, 1, [plan.left, right]);
  assert.deepEqual([round.wire.to_side, hits(round, top), hits(round, right)], ['top', 0, 0]);
  // Издалека сглаживание грубее, но углы чужих окон линия всё равно не срезает.
  for (const zoom of [1, .5, .3]) {
    const tight = g.trace(low, 'right', hand([610, 1075], [950, 1075], [950, 440], [945, 175], [930, 175]), top, zoom, [plan.left, right]);
    assert.equal(hits(tight, right), 0, `масштаб ${zoom}`);
  }
  // Быстрая мышь перескочила своё окно между двумя точками.
  const jump = g.trace(a, 'left', [{x: -5, y: 100}, {x: 700, y: 100}, {x: 1300, y: 100}], b, .1);
  assert.equal(hits(jump, a), 0);
});

test('Доска · в сетке окон линия идёт по тем же проходам, что и рука', () => {
  const boxes = Array.from({length: 9}, (_, i) => box('g' + i, i % 3 * 360, Math.floor(i / 3) * 460, 280, 360));
  const xs = [-40, 320, 680, 1040], ys = [-50, 410, 870, 1330], close = (list, v) => list.reduce((m, x) => Math.abs(x - v) < Math.abs(m - v) ? x : m);
  let seed = 7, count = 0;
  const pick = list => list[(seed = seed * 16807 % 2147483647) % list.length];
  while (count < 400) {
    const from = pick(boxes), to = pick(boxes), side = pick(g.sides), goal = pick(g.sides), x = pick(xs), y = pick(ys);
    if (from === to) continue;
    const gate = (b, s) => { const {x, y, nx, ny} = g.anchor(b, s); return [[x, y], nx ? [close(xs, x + nx * 40), y] : [x, close(ys, y + ny * 50)], nx]; };
    const [a, out, wide] = gate(from, side), [b, back, last] = gate(to, goal), {nx, ny} = g.anchor(to, goal);
    const trail = hand(a, out, wide ? [out[0], y] : [x, out[1]], [x, y], last ? [back[0], y] : [x, back[1]], back, [b[0] - nx * 8, b[1] - ny * 8]);
    const others = boxes.filter(b => b !== from && b !== to && !trail.some(p => p.x > b.x && p.x < b.x + b.w && p.y > b.y && p.y < b.y + b.h));
    const line = g.trace(from, side, trail, to, [1, .7, .5, .3][count++ % 4], others);
    assert.deepEqual(others.filter(b => hits(line, b)).map(b => b.id), [], JSON.stringify([from.id, side, to.id, goal, x, y]));
  }
});

test('Доска · изгиб берут ближний, он едет со своим концом и исчезает на своём месте', () => {
  const {top, low, left, right} = plan;
  const two = {from_side: 'right', to_side: 'right', bends: [{at: .3, x: 420, y: 0}, {at: .34, x: 420, y: 0}]}, [, second] = g.bendSpots(low, top, two);
  assert.equal(g.bendAt(low, top, two, second, 200).index, 1, 'в радиусе оба, нужен ближний');
  // Изгиб увели к верхнему окну: оно уехало, и изгиб вместе с ним.
  const one = g.moveBend(low, top, {from_side: 'right', to_side: 'right', bends: [{at: .1, x: 300, y: 0}]}, 0, {x: 990, y: 190});
  const [was] = g.bendSpots(low, top, one), [now] = g.bendSpots(low, {...top, x: 600}, one);
  assert.ok(now.x - was.x > 540, `сдвинулся на ${now.x - was.x}`);
  // Дугу между соседями взяли, потянули и вернули.
  const arc = g.wirePath(left, right).middle, taken = g.bendAt(left, right, {}, arc, 14);
  assert.deepEqual(clean(g.easeBend(left, right, g.moveBend(left, right, taken.wire, 0, arc), 0, 10)), {});
  // Петля: рядом проходит другая ветка, но изгиб своей ещё нужен.
  const loop = {from_side: 'right', to_side: 'right', bends: [{at: .2, x: 500, y: -200}, {at: .5, x: 900, y: 100}, {at: .8, x: 505, y: 420}]};
  assert.equal(g.easeBend(low, top, loop, 1, 10).bends.length, 3);
  const spots = g.bendSpots(low, top, loop), crossed = g.moveBend(low, top, loop, 1, {x: spots[0].x + 4, y: spots[0].y + 4});
  assert.equal(g.easeBend(low, top, crossed, 2, 10).bends.length, 3);
  // Провод без изгибов не запоминает стороны, которые доска выбрала бы и сама.
  for (let i = 0; i < 200; i++) {
    const at = n => Math.sin(i * 12.9 + n * 78.2) * 700, line = g.trace(low, 'top', hand([475, 900], [475 + at(1) / 3, 700 + at(2) / 5], [475 + at(3) / 9, 200]), top);
    if (!line.wire.bends) assert.deepEqual(clean(g.plain(low, top, line.wire)), clean(line.wire));
  }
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
  // Агент молча думает: по времени и последнему шагу видно, что он не завис.
  const live = vm.runInNewContext('class SplitChat {}\n' + read('canvas-chat.js') + ';canvasState', {modeState: () => null, roomIsUnread: () => true,
    liveTurn: () => ({label: 'Обдумывает задачу', elapsed: '10 мин 2 с'}), lastStep: () => 'Перепроверка подозрений'});
  const busy = live({busy: ['claude'], queued: []}, word('claude', 'Посмотрю код.'));
  assert.deepEqual([busy.key, busy.text, busy.step], ['work', 'Обдумывает задачу · 10 мин 2 с', 'Перепроверка подозрений']);
});

test('Доска · провод от чата к сайту и от сайта к чату — один и тот же', () => {
  const chat = {...box('chat', 0, 0), kind: 'chat'}, site = {...box('site', 900, 700, 760, 560), kind: 'site'}, note = {...box('note', 0, 900, 280, 220), kind: 'note'};
  const plain = value => JSON.parse(JSON.stringify(value));
  const drawn = {from_side: 'right', to_side: 'top', bends: [{at: .25, x: 40, y: -10}, {at: .8, x: 5, y: 60}]};
  const there = g.directed(chat, site, drawn), back = g.directed(site, chat, g.turned(drawn));
  assert.deepEqual([there.from.id, there.to.id], ['site', 'chat'], 'адрес отдаёт сайт');
  assert.deepEqual(plain(there), plain(back));
  assert.deepEqual(plain(there.shape), {from_side: 'top', to_side: 'right', bends: [{at: .2, x: 5, y: 60}, {at: .75, x: 40, y: -10}]});
  // Нарисованная линия осталась на месте: те же точки, только с другого конца.
  const spots = (from, to, shape) => plain(g.bendSpots(from, to, shape)).map(p => [Math.round(p.x), Math.round(p.y)]);
  assert.deepEqual(spots(site, chat, there.shape), spots(chat, site, drawn).reverse());
  assert.deepEqual(plain(g.turned({from_side: 'left'})), {to_side: 'left'});
  assert.equal(g.directed(note, site), null, 'без чата провод ни к чему');
  assert.equal(g.directed(chat, chat), null);
  assert.equal(g.directed(note, chat).from.id, 'note');
});

test('Доска · провод к заметке: с любой стороны и без формы остаётся «заметка → чат»', () => {
  const chat = {...box('chat', 0, 0), kind: 'chat'}, note = {...box('note', 900, 700, 280, 220), kind: 'note'},
    site = {...box('site', 1200, 0, 760, 560), kind: 'site'};
  const plain = value => JSON.parse(JSON.stringify(value));
  // Путь через меню: формы нет, и доска не придумывает её сама.
  const menu = g.directed(chat, note);
  assert.deepEqual([menu.from.id, menu.to.id, menu.shape], ['note', 'chat', null], 'адрес отдаёт заметка, форма пустая');
  const back = g.directed(note, chat);
  assert.deepEqual([back.from.id, back.to.id, back.shape], ['note', 'chat', null]);
  // Из чата в заметку и обратно — один и тот же провод.
  const drawn = {from_side: 'left', to_side: 'top', bends: [{at: .25, x: 40, y: -10}]};
  const there = g.directed(chat, note, drawn), again = g.directed(note, chat, g.turned(drawn));
  assert.deepEqual(plain(there), plain(again));
  assert.deepEqual(plain(there.shape), {from_side: 'top', to_side: 'left', bends: [{at: .75, x: 40, y: -10}]});
  // Нарисованная линия осталась на месте: те же точки, только с другого конца.
  const spots = (from, to, shape) => plain(g.bendSpots(from, to, shape)).map(p => [Math.round(p.x), Math.round(p.y)]);
  assert.deepEqual(spots(note, chat, there.shape), spots(chat, note, drawn).reverse());
  // Известна только сторона начала: после разворота она становится стороной конца.
  assert.deepEqual(plain(g.turned({from_side: 'left'})), {to_side: 'left'});
  assert.deepEqual(plain(g.turned({to_side: 'top'})), {from_side: 'top'});
  // Без чата провода нет: заметка с сайтом и сайт с сайтом не соединяются.
  assert.equal(g.directed(note, site), null);
  assert.equal(g.directed(site, note), null);
  assert.equal(g.directed(site, site), null);
});

test('Доска · подпись круга: номер, кто работает и сколько потрачено', () => {
  const ctx = vm.createContext({names: {claude: 'Claude', codex: 'Codex'}, modeSpent: (n, estimated) => n ? `${estimated ? '≈ ' : ''}${n} токенов` : '', trCore: text => text});
  vm.runInContext(read('canvas-cycle.js'), ctx);
  const rules = {rounds: 5, tokens: 1000}, pair = {round: 2, max_rounds: 5, stage: 'reviewing', doer: 'claude', reviewer: 'codex', spent: 900, findings: []};
  const label = (run, own = rules) => ctx.cycleLabel(own, run);
  assert.equal(label(null), 'По кругу, до 5 проверок');
  assert.equal(label({state: 'active', pair}), 'Круг 2 из 5 · Codex проверяет · 900 токенов');
  assert.equal(label({state: 'active', pair, estimated: true}), 'Круг 2 из 5 · Codex проверяет · ≈ 900 токенов');
  assert.equal(label({state: 'active', pair: {...pair, max_rounds: 255}, rules: {rounds: 0}}), 'Круг 2 · Codex проверяет · 900 токенов');
  assert.equal(label({state: 'active', pair: {...pair, stage: 'fixing'}}, {rounds: 0}), 'Круг 2 · Claude исправляет · 900 токенов');
  assert.equal(label({state: 'active', testing: true, pair: {...pair, round: 0, spent: 0}}), 'Круг 1 из 5 · идёт проверка командой');
  assert.equal(label({state: 'active', hold: 'Лимит исчерпан', pair: {...pair, spent: 0}}), 'Круг 2 из 5 · ждёт вас: Лимит исчерпан');
  assert.equal(label({state: 'done', pair: {...pair, approved: true}}), 'Цель достигнута · 2 круга · 900 токенов');
  assert.match(label({state: 'done', pair: {...pair, reason: 'Два круга подряд нет новых правок. Решите, что делать дальше.'}}), /^Два круга подряд нет новых правок · /);
  const actions = run => [...ctx.cycleActions(run)];
  assert.deepEqual([actions({state: 'active', pair}), actions({state: 'active', hold: 'x', pair}), actions({state: 'done', pair})], [['stop'], ['resume', 'stop'], []]);
  assert.deepEqual(actions({state: 'done', pair: {...pair, findings: [{state: 'open'}]}}), ['resume']);
  // Круг и ожидание не мешают друг другу: ядро такую доску не приняло бы.
  const refuse = (wires, a, b) => ctx.cycleRefusal(wires, a, b, g.closesLoop);
  assert.equal(refuse([{from: 'b', to: 'a', wait: true}], 'a', 'b'), '', 'встречное ожидание снимается само');
  assert.match(refuse([{from: 'b', to: 'c', wait: true}, {from: 'c', to: 'a', wait: true}], 'a', 'b'), /ждут друг друга/);
  assert.match(refuse([{from: 'a', to: 'c', cycle: {}}], 'a', 'b'), /только в одном круге/);
  assert.ok(g.closesLoop(ctx.cycleWaits([{from: 'a', to: 'b', cycle: {}}]), 'b', 'a') && g.closesLoop(ctx.cycleWaits([{from: 'a', to: 'b', cycle: {}}]), 'a', 'b'));
});
