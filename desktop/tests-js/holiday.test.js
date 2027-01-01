'use strict';
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const read = name => fs.readFileSync(path.join(__dirname, '..', 'ui', name), 'utf8');
const ctx = vm.createContext({});
vm.runInContext(read('critter.js') + read('holiday.js') + ';Object.assign(this,{snowScoop,snowBrush,brushShare,snowDump,snowHit,snowTop,snowGrip,throwFlick,ballRadius,ballLimit,snowKeep,critterScenes,critterRest,critterCells,critterWatch,manCells,manRest,manGone,pixelPaths});this.drift=snowdrift;this.count=snowCount;this.module=holiday;this.pile=snowPile;this.land=snowLand;this.at=snowAt;this.limit=snowLimit;this.step=snowStep;this.speed=throwSpeed', ctx);
const points = d => [...d.matchAll(/(-?[\d.]+) (-?[\d.]+)/g)].map(([, x, y]) => [Number(x), Number(y)]);

test('Сугроб накрывает поле целиком при любой ширине и скруглении', () => {
  for (const width of [220, 390, 702, 1180]) for (const radius of [0, 6, 18, 22]) {
    const d = ctx.drift(width, radius), all = points(d);
    assert.ok(d.startsWith('M') && d.endsWith('Z') && !/NaN|Infinity/.test(d), d.slice(0, 60));
    const xs = all.map(([x]) => x), ys = all.map(([, y]) => y);
    assert.ok(Math.min(...xs) >= 0 && Math.min(...xs) <= 3 && Math.max(...xs) <= width && Math.max(...xs) >= width - 3, `${width}/${radius}`);
    // Не выше отступа над полем и не ниже строки с выбором папки.
    assert.ok(Math.min(...ys) > -23 && Math.min(...ys) < -5, `верх ${Math.min(...ys)}`);
    assert.ok(all.every(([x, y]) => y < 6 || x < radius || x > width - radius), `низ ${width}/${radius}`);
  }
});

test('На старте уже есть снег для катания, при изменении ширины сугроб не прыгает', () => {
  const pile = ctx.pile(760);
  assert.ok(pile.every((height, i) => height >= 8 && height < ctx.limit(i * ctx.step)));
  assert.equal(ctx.drift(700, 18), ctx.drift(700, 18));
  const middle = d => points(d).filter(([x, y]) => x > 100 && x < 300 && y < 0).map(([x, y]) => `${x},${y}`).join();
  assert.equal(middle(ctx.drift(700, 18)), middle(ctx.drift(760, 18)));
});

test('Снегопад гуще на старте, за сообщениями реже, на больших экранах ограничен', () => {
  assert.equal(ctx.count(0, 800, true), 0);
  assert.equal(ctx.count(300, 300, true), 60);
  assert.equal(ctx.count(1020, 800, true), 240);
  assert.equal(ctx.count(1020, 800, false), 156);
  assert.equal(ctx.count(3840, 2160, true), 800);
  assert.equal(ctx.count(3840, 2160, false), 520);
});

test('Снег копится горкой, склоны не круче положенного, выше предела не растёт', () => {
  const sum = pile => pile.reduce((all, height) => all + height, 0) * ctx.step;
  const pile = ctx.pile(760), before = sum(pile);
  ctx.land(pile, 380, 60);
  assert.ok(Math.abs(sum(pile) - before - 60) < 4, `прибавилось ${sum(pile) - before}`);
  assert.ok(ctx.at(pile, 380) > ctx.at(ctx.pile(760), 380));
  for (let i = 0; i < 4000; i++) ctx.land(pile, (i * 137.5) % 760, 12);
  assert.ok(pile.every((height, i) => height <= ctx.limit(i * ctx.step) + 1e-9 && height > 10), 'полный сугроб');
  // По ответу snowLand решают, перерисовывать ли сугроб: полный больше не меняется, свежий меняется.
  assert.equal(ctx.land(pile, 380, 12), false, 'полный сугроб не перерисовывается');
  assert.equal(ctx.land(ctx.pile(760), 380, 12), true, 'свежий снег виден');
  const heap = ctx.pile(760).map(() => 2);
  for (let i = 0; i < 6; i++) ctx.land(heap, 200, 60);
  assert.ok(heap.every((height, i) => !i || Math.abs(height - heap[i - 1]) < 5), 'горка осыпается к соседям');
  // Полный сугроб помещается в отступ над полем.
  const top = Math.min(...points(ctx.drift(760, 18, x => ctx.at(pile, x))).map(([, y]) => y));
  assert.ok(top > -22, `верх ${top}`);
  // Окно стало шире: старый снег на месте, на новом куске лежит свежий.
  const wide = ctx.pile(900, pile);
  assert.deepEqual(wide.slice(0, 90), pile.slice(0, 90));
  assert.ok(wide.length > pile.length && wide.every(Number.isFinite));
});

test('Снежок прилетает туда, куда его бросили', () => {
  const [vx, vy] = ctx.speed(-420, 12, .8, 1250);
  assert.ok(vy < 0, 'сначала вверх');
  assert.ok(Math.abs(vx * .8 + 420) < 1e-6 && Math.abs(vy * .8 + 1250 * .64 / 2 - 12) < 1e-6);
});

// Шар катится по точкам path и собирает снег так же, как в окне.
const rolled = (pile, path) => path.slice(1).reduce((area, x, i) => area + ctx.snowScoop(pile, path[i], x), 0);
const steps = (from, to, step) => Array.from({ length: Math.ceil(Math.abs(to - from) / step) + 1 }, (_, i) => from + Math.sign(to - from) * Math.min(Math.abs(to - from), i * step));

test('Размер шара зависит от собранного снега, а не от скорости', () => {
  const slow = ctx.pile(760), fast = ctx.pile(760);
  const one = rolled(slow, steps(500, 180, 1)), two = rolled(fast, steps(500, 180, 40));
  assert.ok(one > 500 && Math.abs(one - two) < 1e-6, `${one} и ${two}`);
  assert.deepEqual(slow, fast);
  assert.ok(Math.abs(ctx.ballRadius(100) - Math.sqrt(100 / Math.PI)) < 1e-9);
  assert.equal(ctx.ballRadius(1e6), ctx.ballLimit, 'больше предела шар не растёт');
});

test('По колее снега почти нет, соседние холмы целы', () => {
  const pile = ctx.pile(760), before = pile.slice();
  const first = rolled(pile, steps(300, 500, 4)), back = rolled(pile, steps(500, 300, 4));
  assert.ok(first > 500 && back === 0, `${first} и ${back}`);
  assert.ok(rolled(pile, steps(500, 560, 4)) > 100, 'после разворота за колеёй снег снова есть');
  pile.forEach((height, i) => {
    const x = i * ctx.step;
    if (x < 290 || x > 570) assert.equal(height, before[i], `холм ${x}`);
    else if (x > 304 && x < 556) assert.equal(height, ctx.snowKeep);
  });
  // Колею засыпает свежий снег, а её края не сползают.
  const wall = ctx.at(pile, 280);
  for (let i = 0; i < 60; i++) ctx.land(pile, 330 + (i * 37) % 200, 10);
  assert.ok(ctx.at(pile, 430) > ctx.snowKeep + 1.5 && ctx.at(pile, 280) >= wall - 1e-9);
});

test('Взмах курсора счищает больше, чем медленное движение', () => {
  const swept = speed => ctx.snowBrush(ctx.pile(760), 200, 500, ctx.brushShare(speed));
  assert.ok(swept(1200) > swept(100) * 6 && swept(100) > 0, `${swept(100)} и ${swept(1200)}`);
  const parts = ctx.pile(760), whole = ctx.pile(760);
  const sum = steps(200, 500, 7).reduce((all, x, i, path) => i ? all + ctx.snowBrush(parts, path[i - 1], x, .5) : 0, 0);
  assert.ok(Math.abs(sum - ctx.snowBrush(whole, 200, 500, .5)) < 1e-6, 'за один проход столбик задет один раз');
});

test('Шар ловит сугроб и между кадрами, а мимо поля падает', () => {
  const drift = { pile: ctx.pile(760), width: 760, radius: 18 }, top = x => ctx.snowTop(drift, x);
  const hit = ctx.snowHit(top, { x: 300, y: -90 }, { x: 360, y: 70 });
  assert.ok(hit && hit.x > 300 && hit.x < 360 && Math.abs(hit.y + top(hit.x)) < 1e-9, JSON.stringify(hit));
  assert.equal(ctx.snowHit(top, { x: 300, y: 40 }, { x: 300, y: 90 }), null, 'уже ниже кромки');
  assert.equal(ctx.snowHit(top, { x: 300, y: -20 }, { x: 300, y: -60 }), null, 'летит вверх');
  assert.equal(top(-1), null);
  assert.equal(ctx.snowHit(top, { x: -6, y: -10 }, { x: -40, y: 60 }), null, 'за краем опоры нет');
  assert.equal(ctx.snowHit(top, { x: -30, y: 60 }, { x: 40, y: 90 }), null, 'сбоку в поле не проваливается');
  assert.ok(ctx.snowHit(top, { x: -30, y: -40 }, { x: 60, y: 20 }), 'влетел сверху через край');
});

test('Бросок берёт скорость последних мгновений и не бывает слишком резким', () => {
  const [vx, vy] = ctx.throwFlick([{ x: 0, y: 0, time: 0 }, { x: 10, y: 0, time: 400 }, { x: 50, y: -20, time: 450 }, { x: 60, y: -30, time: 480 }], 480);
  assert.ok(Math.abs(vx - 50 / .08) < 1e-6 && Math.abs(vy + 30 / .08) < 1e-6, `${vx} ${vy}`);
  assert.deepEqual([...ctx.throwFlick([{ x: 0, y: 0, time: 0 }, { x: 90, y: 0, time: 40 }], 400)], [0, 0], 'рука остановилась');
  assert.ok(Math.hypot(...ctx.throwFlick([{ x: 0, y: 0, time: 0 }, { x: 900, y: 300, time: 5 }], 5)) <= 1600.001);
});

test('Снег из шара возвращается горкой, полоса захвата не заходит на поле', () => {
  const pile = ctx.pile(760).map(() => 2), sum = () => pile.reduce((all, height) => all + height, 0) * ctx.step, before = sum();
  ctx.snowDump(pile, 380, 500, 12);
  assert.ok(Math.abs(sum() - before - 500) < 5 && ctx.at(pile, 380) > 6 && ctx.at(pile, 200) === 2, `${sum() - before}`);
  for (const pose of [pile, ctx.pile(760).map(() => 0)]) {
    const all = [...ctx.snowGrip({ pile: pose, width: 760, radius: 18 }, [600, 640]).matchAll(/(-?[\d.]+) (-?[\d.]+)/g)].map(([, x, y]) => [Number(x), Number(y)]);
    assert.ok(all.length > 50 && all.every(([x, y]) => y <= -1 && y > -25 && x > 0 && x < 760));
    assert.ok(all.every(([x]) => x <= 600 || x >= 640), 'место снеговика свободно');
    assert.ok(all.some(([, y]) => y <= -9), 'за расчищенный снег тоже можно взяться');
  }
});

test('Сцены персонажа: лапы на снегу, прыжок отрывается, повтор без скачка', () => {
  const { critterScenes: scenes, critterRest: rest } = ctx, same = (one, two) => JSON.stringify([...ctx.critterCells(one)].sort()) === JSON.stringify([...ctx.critterCells(two)].sort());
  const low = pose => Math.max(...[...ctx.critterCells(pose).keys()].map(key => Number(key.split(',')[1])));
  for (const [name, frames] of Object.entries(scenes)) for (const { pose } of frames) {
    assert.ok([pose.x, pose.y, pose.squat, pose.lean, pose.tipX, pose.tipY].every(Number.isInteger), name);
    if (name !== 'held' && !pose.y) assert.equal(low(pose), -1, `${name}: ступни на снегу`);
    if (pose.y) assert.ok(low(pose) < -1, `${name}: прыжок отрывает от снега`);
  }
  const last = name => scenes[name].at(-1);
  for (const name of ['blink', 'shift', 'pat', 'build']) assert.ok(same(last(name).pose, rest), name);
  assert.ok(same(last('skate').pose, last('hop').pose), 'катание повторяется без скачка');
  assert.ok(same(last('hop').pose, { ...rest, hat: true }), 'после прыжка шапка на месте');
  assert.equal(last('hop').man, ctx.manGone);
  assert.equal(last('build').man, ctx.manRest);
  // Длительности из раскадровки: прыжок около 0,5 с, сборка около 1,1 с.
  assert.ok(scenes.hop.length === 8 && scenes.build.length === 14);
  // Кончик шапки отстаёт от головы.
  assert.ok(scenes.hop.some(({ pose }) => pose.hat && pose.tipY) && scenes.skate.some(({ pose }) => pose.tipX));
});

test('Снеговик собирается из трёх комов, каждый приземляется отдельно', () => {
  const landed = ctx.critterScenes.build.map(({ puff }) => puff).filter(Boolean);
  assert.deepEqual([...new Set(landed)], ['low', 'mid', 'top']);
  assert.equal(ctx.manCells(ctx.manGone).size, 0);
  const paths = ctx.pixelPaths(ctx.manCells(ctx.manRest));
  assert.ok(paths.w && paths.x && paths.n && !/NaN/.test(Object.values(paths).join('')));
  const css = read('holiday.css');
  const letters = [ctx.manRest].map(man => ctx.manCells(man)).concat(Object.values(ctx.critterScenes).flat().map(({ pose }) => ctx.critterCells(pose))).flatMap(cells => [...cells.values()]);
  for (const letter of new Set(letters)) assert.match(css, new RegExp(`\\.px-${letter} \\{`), `цвет ${letter}`);
});

test('За шаром сначала следят глаза, потом корпус, рядом поднимается лапа', () => {
  const pose = { ...ctx.critterRest, hat: true }, see = look => ctx.critterWatch(pose, look);
  assert.equal(see({ side: -1, frames: 0 }).eyes, -1);
  assert.equal(see({ side: -1, frames: 0 }).lean, 0);
  assert.equal(see({ side: -1, frames: 3 }).lean, -1);
  assert.equal(see({ side: 1, frames: 3, close: true }).legs, 'passR');
  assert.ok(see({ side: 1, frames: 3 }).hat);
});

test('Оформление выключено по умолчанию и переносится вместе с настройками', () => {
  assert.equal(ctx.module, null, 'без окна модуль ничего не делает');
  const settings = read('settings.js');
  assert.match(settings, /holiday: false/);
  assert.match(settings, /for \(const key of \["holiday"/);
  const html = read('index.html');
  assert.ok(html.indexOf('critter.js') > 0 && html.indexOf('critter.js') < html.indexOf('holiday.js'));
  assert.ok(html.indexOf('holiday.css') > 0 && html.indexOf('holiday.css') < html.indexOf('motion.css'), 'правила движения остаются последними');
  // Без data-holiday правила ничего не меняют: вне этих блоков только цвета, рисунок снеговика и анимации.
  const css = read('holiday.css').replace(/:root\[data-holiday\] \{[\s\S]*?\n\}/, '').replace(/^ *:root\[data-holiday\].*$/gm, '');
  assert.doesNotMatch(css, /\.composer\b|#composer|margin|padding/);
});

test("Автоматический снегопад не рисуется поверх открытого чата", () => {
  const src = require("node:fs").readFileSync(require("node:path").join(__dirname, "../ui/holiday.js"), "utf8");
  const paint = require("node:vm").runInNewContext("(" + src.match(/function paint\(pane,[\s\S]*?\n  }/)[0] + ")");
  const canvas = { width: 900, getContext(){ assert.fail("кадр поверх чата"); } };
  paint({canvas, idle:[]}, .1, 200);
  assert.equal(canvas.width, 0);
});
