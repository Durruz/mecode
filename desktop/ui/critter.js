"use strict";
// Пиксельная сцена новогоднего стартового экрана: персонаж Claude, его шапка с коньками и снеговик.
// Здесь только рисунки и раскадровка. На сугроб сцену ставит и запускает holiday.js.
// Клетка рисунка — два пикселя. Земля проходит по y = 0, вверх координата уменьшается.

const sceneFrame = 1000 / 12;

// ---- Рисунки: точка — пусто, буква — цвет из holiday.css (.px-буква) ----
const critterArt = (() => {
  const mirror = rows => rows.map(row => [...row].reverse().join(""));
  const pair = (left, right) => ({ [left[0]]: left[1], [right[0]]: right[1] });
  const lifted = {
    bare: [".....o.o....o.o.....", "....o.o.....o.o.....", "............o.o....."],
    skate: ["....www.....o.o.....", "...ggggg....www.....", "...........ggggg...."],
  };
  const passing = {
    bare: ["..ooo.......o.o.....", "............o.o.....", "............o.o....."],
    skate: ["gwwoo.......o.o.....", "gg..........www.....", "...........ggggg...."],
  };
  const kick = ["................ooww", ".....o.o.........wwg", ".....www..........gg", "....ggggg..........."];
  return {
    // Корпус: спереди, боком и со спины.
    body: [
      ["llllllllllllll", "oooooooooooooo", "oooooooooooooo", "oooooooooooooo", "oooooooooooooo", "oooooooooooooo", "oooooooooooooo", "dddddddddddddd"],
      ["llllllllll", "oooooooooo", "oooooooooo", "oooooooooo", "oooooooooo", "oooooooooo", "oooooooooo", "dddddddddd"],
      ["dddddddddddddd", "dddddddddddddd", "oooooooooooooo", "oooooooooooooo", "oooooooooooooo", "oooooooooooooo", "dddddddddddddd", "dddddddddddddd"],
    ],
    // Левая лапа, правая зеркальна: [сдвиг от края корпуса, строка, рисунок].
    arms: {
      rest: [-2, 3, ["oo", "oo", "dd"]],
      up: [-3, -1, ["oo.", "ooo", ".oo"]],
      down: [-2, 5, ["oo", "dd"]],
      push: [-4, 3, ["oooo", "dddd"]],
      out: [-3, 2, ["ooo", "ddd"]],
    },
    legs: {
      bare: {
        stand: [".....o.o....o.o.....", ".....o.o....o.o.....", ".....o.o....o.o....."],
        ...pair(["stepL", lifted.bare], ["stepR", mirror(lifted.bare)]),
        ...pair(["passL", passing.bare], ["passR", mirror(passing.bare)]),
        tuck: [".....o.o....o.o.....", "....o.o......o.o....", "...................."],
      },
      skate: {
        stand: [".....o.o....o.o.....", ".....www....www.....", "....ggggg..ggggg...."],
        ...pair(["stepL", lifted.skate], ["stepR", mirror(lifted.skate)]),
        ...pair(["passL", passing.skate], ["passR", mirror(passing.skate)]),
        ...pair(["kickR", kick], ["kickL", mirror(kick)]),
        tuck: [".....www....www.....", "....ggggg..ggggg....", "...................."],
        spin: ["........o.o.........", ".......wwwww........", "......ggggggg......."],
      },
    },
    // Вязка шапки: светлые и тёмные петли вперемешку.
    hat: [
      ["......abab....", "...abaababbc..", "..abababbabcc.", ".aabababababcc", "sssssssssssscc"],
      ["....abab..", "..abababc.", ".abababbcc", "ababababcc", "sssssssscc"],
      ["....bbcb......", "..bbcbbbcb....", ".cbbbcbbbbcb..", "ccbbbbcbbbbbc.", "ccssssssssssss"],
    ],
    tip: [".aa.", "abbb", "bbbc", ".bc."],
    // Ледяная крошка из-под конька: три разных кадра, чтобы брызги мерцали.
    dust: [["..i...", "....i.", "i.....", "..i..i", "......"], ["....i.", ".i....", "...i.i", "i.....", "..i..."], [".i....", "...i..", "i....i", "..i...", "....i."]],
  };
})();

const manArt = {
  low: ["....hhhhhhhh....", "..hhwwwwwwwwww..", ".hwwwwwwwwwwwww.", "hwwwwwwwwwwwwwwb", "wwwwwwwwwwwwwwbb", "wwwwwwwwwwwwwbbb", ".wwwwwwwwwwwbbb.", ".bwwwwwwwwbbbbb.", "..bbbbbbbbbbbb.."],
  // Тот же ком под тяжестью: ниже и шире.
  flat: ["....hhhhhhhhhh....", "..hhwwwwwwwwwwww..", ".hwwwwwwwwwwwwwwb.", "hwwwwwwwwwwwwwwwbb", "wwwwwwwwwwwwwwwbbb", "wwwwwwwwwwwwwbbbbb", ".bwwwwwwwwwbbbbbb.", "..bbbbbbbbbbbbbb.."],
  // Осыпался: остаётся низкая кучка.
  heap: ["......hhww........", "...hhwwwwwwhww....", ".hwwwwwwwwwwwwbbb.", "bbbbbbbbbbbbbbbbbb"],
  mid: ["..hhhhhhh..", ".hwwwwwwww.", "hwwwwwwwwwb", "wwwwwwwwwbb", "wwwwwwwwbbb", ".wwwwwwbbb.", "..bbbbbbb.."],
  top: [".hhhhhh.", "hwwwwwwb", "wwwwwwwb", "wwwwwwbb", "wwwwwbbb", ".bbbbbb."],
  face: [".k..k...", "nn......"],
  buttons: ["k", ".", "k"],
  hat: ["..xxxxx.", "..xxxxx.", "..yyyyy.", "xxxxxxxx"],
};

function stampPixels(cells, rows, x, y) {
  rows.forEach((row, dy) => [...row].forEach((color, dx) => {
    if (color !== ".") cells.set((x + dx) + "," + (y + dy), color);
  }));
}
// Клетки одного цвета складываются в один контур: соседние в строке сливаются, швов между ними нет.
function pixelPaths(cells) {
  const rows = new Map();
  for (const [key, color] of cells) {
    const [x, y] = key.split(",").map(Number);
    if (!rows.has(y)) rows.set(y, new Map());
    rows.get(y).set(x, color);
  }
  const paths = {};
  for (const [y, row] of rows) {
    const xs = [...row.keys()].sort((a, b) => a - b);
    for (let i = 0; i < xs.length;) {
      const color = row.get(xs[i]);
      let end = i + 1;
      while (end < xs.length && xs[end] === xs[end - 1] + 1 && row.get(xs[end]) === color) end++;
      paths[color] = (paths[color] ?? "") + `M${xs[i]} ${y}h${end - i}v1h${i - end}z`;
      i = end;
    }
  }
  return paths;
}

// ---- Позы ----
// x и y — смещение в клетках, squat — приседание, lean — наклон верхней части, turn — спереди, боком, со спины.
const critterRest = { x: 0, y: 0, squat: 0, lean: 0, turn: 0, legs: "stand", left: "rest", right: "rest", eyes: 0, shut: false, hat: false, hatY: 0, tipX: 0, tipY: 0, dust: 0 };
const manRest = { low: { x: 0, y: 0, flat: false }, mid: { x: 0, y: 0 }, top: { x: 0, y: 0 }, face: true, hat: { x: 0, y: 0 }, heap: false };
const manGone = { low: null, mid: null, top: null, face: false, hat: null, heap: false };

// Персонаж занимает 20 клеток в ширину. Ступни стоят на y = 0, пока pose.y равен нулю.
function critterCells(pose) {
  const cells = new Map(), side = pose.turn === 1, body = critterArt.body[pose.turn];
  const left = pose.x + (side ? 5 : 3), wide = body[0].length, top = -11 - pose.y + pose.squat;
  const shift = row => row < 3 ? pose.lean : row < 6 ? Math.trunc(pose.lean / 2) : 0;
  const legs = critterArt.legs[pose.hat ? "skate" : "bare"], rows = legs[pose.legs] ?? legs.stand;
  // Приседая, персонаж подгибает лапы: видна только нижняя часть.
  stampPixels(cells, rows.slice(Math.max(0, rows.length - 3 + pose.squat)), pose.x, -(rows.length - Math.max(0, rows.length - 3 + pose.squat)) - pose.y);
  if (rows.length > 3 && !pose.squat) stampPixels(cells, rows.slice(0, rows.length - 3), pose.x, -rows.length - pose.y);
  if (!side) for (const [name, flip] of [[pose.left, false], [pose.right, true]]) {
    const [dx, row, art] = critterArt.arms[name], width = art[0].length;
    stampPixels(cells, flip ? art.map(line => [...line].reverse().join("")) : art, left + shift(Math.max(0, row)) + (flip ? wide - dx - width : dx), top + row);
  }
  body.forEach((row, i) => stampPixels(cells, [row], left + shift(i), top + i));
  if (pose.turn !== 2) {
    const eyes = side ? [7] : [3, 10];
    for (const x of eyes) stampPixels(cells, pose.shut ? ["k"] : ["k", "k"], left + x + pose.eyes + shift(2), top + (pose.shut ? 3 : 2));
  }
  if (pose.hat) {
    const x = left + pose.lean, y = top - 4 - pose.hatY;
    // Кончик шапки догоняет голову на кадр позже.
    const tip = pose.turn === 2 ? 1 : side ? 6 : 10;
    stampPixels(cells, critterArt.tip, x + tip + pose.tipX, y - 3 - pose.tipY);
    stampPixels(cells, critterArt.hat[pose.turn], x, y);
  }
  if (pose.dust) {
    const kicked = pose.legs === "kickL", art = critterArt.dust[pose.dust % 3];
    stampPixels(cells, art, pose.x + (kicked ? -7 : 21), -5 - pose.y);
  }
  return cells;
}

// Снеговик шириной 16 клеток. Каждый ком можно сдвинуть отдельно.
function manCells(man) {
  const cells = new Map();
  if (man.heap) stampPixels(cells, manArt.heap, -1, -4);
  const press = man.low?.flat ? 1 : 0;
  if (man.low) stampPixels(cells, press ? manArt.flat : manArt.low, man.low.x - press, (press ? -8 : -9) - man.low.y);
  if (man.mid) stampPixels(cells, manArt.mid, 2 + man.mid.x, -15 - man.mid.y);
  if (man.mid && man.face) stampPixels(cells, manArt.buttons, 6 + man.mid.x, -12 - man.mid.y);
  if (man.top) stampPixels(cells, manArt.top, 4 + man.top.x, -20 - man.top.y);
  if (man.top && man.face) stampPixels(cells, manArt.face, 4 + man.top.x, -18 - man.top.y);
  if (man.hat) stampPixels(cells, manArt.hat, 4 + man.hat.x, -23 - man.hat.y);
  return cells;
}

// ---- Раскадровка: двенадцать кадров в секунду ----
const critterScenes = (() => {
  const scene = (frames, base = {}) => {
    let before = null;
    return frames.map(({ man, puff, ...changes }) => {
      const pose = { ...critterRest, ...base, ...changes };
      const head = [pose.x + pose.lean, pose.y - pose.squat], lag = value => Math.max(-2, Math.min(1, value)); // выше шапки не отрывается
      if (pose.hat && before) Object.assign(pose, { tipX: lag(before[0] - head[0]), tipY: lag(before[1] - head[1]) });
      before = head;
      return { pose, man, puff };
    });
  };
  const hold = (count, frame = {}) => Array.from({ length: count }, () => ({ ...frame }));
  const ball = (x, y) => ({ x, y });
  const low = (x = 0, flat = false) => ({ x, y: 0, flat });

  // Покой: моргнул, переступил, похлопал снеговика.
  const blink = scene([{ shut: true }, { shut: true }, {}]);
  const shift = scene([{ legs: "stepL" }, { x: -1, legs: "stepR" }, ...hold(9, { x: -1 }), { x: -1, shut: true }, ...hold(5, { x: -1 }), { x: -1, legs: "stepR" }, { legs: "stepL" }, {}]);
  const pat = scene([{ left: "out" }, { left: "up", eyes: -1 }, { left: "up", eyes: -1 }, { left: "out", eyes: -1 }, { left: "up", eyes: -1 }, { left: "up", eyes: -1 }, { left: "out" }, {}]);

  // Первое нажатие: снеговик осыпался, персонаж присел, подпрыгнул и приземлился в шапке.
  const hop = scene([
    { squat: 2, left: "down", right: "down", man: { ...manRest, low: low(0, true), mid: ball(0, -1), top: ball(1, -2), hat: ball(2, -1), face: false }, puff: "man" },
    { y: 3, legs: "tuck", left: "up", right: "up", man: { ...manGone, heap: true } },
    { y: 6, legs: "tuck", left: "up", right: "up", hat: true, hatY: 3, man: { ...manGone, heap: true } },
    { y: 3, legs: "tuck", left: "out", right: "out", hat: true, hatY: 1, man: manGone },
    { squat: 2, left: "down", right: "down", hat: true, man: manGone, puff: "feet" },
    { squat: 1, hat: true, man: manGone },
    { hat: true, man: manGone },
    { hat: true, man: manGone }, // помпон осел
  ]);

  // В шапке: два шага, наклон и скольжение, разворот в прыжке, скольжение обратно, подскок, пауза.
  const glide = (from, to, count, legs, lean) => Array.from({ length: count }, (_, i) => ({
    x: Math.round(from + (to - from) * (i + 1) / count), legs, lean, left: legs === "kickR" ? "up" : "out", right: legs === "kickR" ? "out" : "up", dust: 1 + i, eyes: Math.sign(to - from),
  }));
  const skate = scene([
    ...hold(5), { shut: true }, ...hold(3),
    { legs: "stepL" }, { x: -1 }, { x: -1, legs: "stepR" }, { x: -2 }, ...hold(3, { x: -2 }),
    { x: -2, squat: 1, lean: 1 }, ...glide(-2, -9, 11, "kickR", -1), { x: -9, squat: 1 }, ...hold(3, { x: -9 }),
    { x: -9, squat: 2, left: "down", right: "down" }, { x: -9, y: 2, turn: 1, legs: "spin" }, { x: -9, y: 4, turn: 2, legs: "spin" }, { x: -9, y: 3, turn: 1, legs: "spin" }, { x: -9, y: 1, legs: "tuck" }, { x: -9, squat: 1, puff: "feet" }, ...hold(4, { x: -9 }),
    { x: -9, squat: 1, lean: -1 }, ...glide(-9, 0, 13, "kickL", 1), { squat: 1 }, ...hold(4),
    { squat: 1, left: "down", right: "down" }, { y: 2, legs: "tuck", left: "up", right: "up" }, { y: 2, legs: "tuck", left: "up", right: "up" }, { squat: 1, puff: "feet" },
    ...hold(8), { shut: true }, ...hold(12),
  ], { hat: true });

  // Второе нажатие: шапка снята, комья складываются в снеговика, последний кадр — исходная поза.
  const build = scene([
    { squat: 1, left: "up", right: "up", hat: true, hatY: 2, man: manGone },
    { squat: 1, lean: -2, left: "push", eyes: -1, man: { ...manGone, low: low(5) }, puff: "low" },
    { lean: -2, left: "push", legs: "stepR", eyes: -1, man: { ...manGone, low: low(2) }, puff: "low" },
    { lean: -2, left: "push", eyes: -1, man: { ...manGone, low: low(0, true) }, puff: "low" },
    { lean: -1, left: "out", eyes: -1, man: { ...manGone, low: low(), mid: ball(1, 11) } },
    { left: "up", eyes: -1, man: { ...manGone, low: low(), mid: ball(1, 6), top: ball(2, 15) } },
    { left: "up", eyes: -1, man: { ...manGone, low: low(0, true), mid: ball(0, -1), top: ball(2, 16) }, puff: "mid" },
    { left: "up", eyes: -1, man: { ...manGone, low: low(), mid: ball(0, 0), top: ball(1, 15) } },
    { left: "up", eyes: -1, man: { ...manGone, low: low(), mid: ball(0, 0), top: ball(1, 7) } },
    { left: "out", eyes: -1, man: { ...manGone, low: low(0, true), mid: ball(0, -1), top: ball(0, -1) }, puff: "top" },
    { lean: -1, left: "up", eyes: -1, man: { ...manRest, hat: ball(5, -3) } },
    { lean: -1, left: "up", eyes: -1, man: { ...manRest, hat: ball(2, 3) } },
    { shut: true, man: manRest },
    { man: manRest },
  ]);

  // В руке: лапы болтаются.
  const held = scene([{ y: 0, legs: "tuck", left: "up", right: "up" }, { y: 0, left: "out", right: "out" }]);
  return { blink, shift, pat, hop, skate, build, held };
})();

// Шар рядом: сначала поворачиваются глаза, через два кадра корпус, а ближняя лапа поднимается и пропускает шар.
function critterWatch(pose, { side, frames, close }) {
  const seen = { ...pose, x: pose.x, y: 0, squat: 0, turn: 0, legs: "stand", left: "rest", right: "rest", shut: false, dust: 0, tipX: 0, tipY: 0, hatY: 0, lean: 0, eyes: side };
  if (frames < 2) return seen;
  if (!close) return { ...seen, lean: side, tipX: frames === 2 ? -side : 0 };
  return { ...seen, lean: -side, legs: side < 0 ? "passL" : "passR", left: side < 0 ? "up" : "rest", right: side < 0 ? "rest" : "up" };
}
