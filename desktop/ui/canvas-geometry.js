"use strict";

// Геометрия доски: координаты, раскладки, форма проводов. Страницы здесь нет, поэтому всё проверяют тесты.
// Камера {x, y, zoom}: точка экрана = x + точка доски × zoom.
const canvasGeometry = (() => {
  const minZoom = .1, maxZoom = 1.6;
  // Мельче текст ленты не прочесть: окно показывает карточку, а лента спит.
  const liveZoom = .45;
  const gap = 40;
  const clamp = (value, min, max) => Math.min(max, Math.max(min, value));
  const center = box => ({x: box.x + box.w / 2, y: box.y + box.h / 2});

  function toWorld(camera, point) {
    return {x: (point.x - camera.x) / camera.zoom, y: (point.y - camera.y) / camera.zoom};
  }
  // Точка под курсором остаётся на месте.
  function zoomAt(camera, point, zoom) {
    const next = clamp(zoom, minZoom, maxZoom), world = toWorld(camera, point);
    return {zoom: next, x: point.x - world.x * next, y: point.y - world.y * next};
  }
  function bounds(boxes) {
    if (!boxes.length) return null;
    const x = Math.min(...boxes.map(b => b.x)), y = Math.min(...boxes.map(b => b.y));
    return {x, y, w: Math.max(...boxes.map(b => b.x + b.w)) - x, h: Math.max(...boxes.map(b => b.y + b.h)) - y};
  }
  // `inset` — место под панели, которые лежат поверх доски.
  function fit(box, size, {max = 1, inset = {top: 72, right: 40, bottom: 84, left: 40}} = {}) {
    if (!box) return {x: size.w / 2, y: size.h / 2, zoom: 1};
    const w = Math.max(80, size.w - inset.left - inset.right), h = Math.max(80, size.h - inset.top - inset.bottom);
    const zoom = clamp(Math.min(w / box.w, h / box.h), minZoom, max);
    return {zoom, x: inset.left + (w - box.w * zoom) / 2 - box.x * zoom, y: inset.top + (h - box.h * zoom) / 2 - box.y * zoom};
  }
  function overlaps(a, b, space = 0) {
    return a.x < b.x + b.w + space && b.x < a.x + a.w + space && a.y < b.y + b.h + space && b.y < a.y + a.h + space;
  }
  function screen(camera, size) {
    return {...toWorld(camera, {x: 0, y: 0}), w: size.w / camera.zoom, h: size.h / camera.zoom};
  }

  // Ближайшее к точке место, где новое окно никого не закроет.
  function freeSpot(boxes, size, near) {
    const start = {x: Math.round(near.x - size.w / 2), y: Math.round(near.y - size.h / 2), ...size};
    const free = box => !boxes.some(other => overlaps(box, other, gap / 2));
    if (free(start)) return {x: start.x, y: start.y};
    let best = null;
    // Вровень с соседом окно встаёт охотнее, чем чуть ближе, но криво.
    const consider = (x, y, level) => {
      const box = {x: Math.round(x), y: Math.round(y), ...size};
      const away = Math.hypot(box.x - start.x, box.y - start.y) + (level ? 0 : 90);
      if ((!best || away < best.away) && free(box)) best = {x: box.x, y: box.y, away};
    };
    // Свободное место всегда примыкает к какому-то окну, перебирать весь холст не нужно.
    for (const b of boxes) {
      const xs = [b.x + b.w + gap, b.x - size.w - gap], ys = [b.y + b.h + gap, b.y - size.h - gap];
      for (const x of xs) { consider(x, b.y, true); consider(x, start.y); }
      for (const y of ys) { consider(b.x, y, true); consider(start.x, y); }
      for (const x of xs) for (const y of ys) consider(x, y);
    }
    return best ? {x: best.x, y: best.y} : {x: start.x, y: start.y};
  }

  // Прилипание к кромкам и серединам соседей. Возвращает поправку и линии, которые её объясняют.
  function snap(box, others, reach) {
    const find = (axis, side) => {
      let best = null;
      for (const other of others) {
        for (const mine of [0, .5, 1]) for (const theirs of [0, .5, 1]) {
          // Середина прилипает только к середине: иначе окна цепляются за всё подряд.
          if ((mine === .5) !== (theirs === .5)) continue;
          const at = other[axis] + other[side] * theirs, shift = at - (box[axis] + box[side] * mine);
          if (Math.abs(shift) <= reach && (!best || Math.abs(shift) < Math.abs(best.shift))) best = {shift, at, other};
        }
      }
      return best;
    };
    const x = find("x", "w"), y = find("y", "h");
    const moved = {...box, x: box.x + (x?.shift || 0), y: box.y + (y?.shift || 0)}, guides = [];
    if (x) guides.push({x1: x.at, x2: x.at, y1: Math.min(moved.y, x.other.y), y2: Math.max(moved.y + moved.h, x.other.y + x.other.h)});
    if (y) guides.push({y1: y.at, y2: y.at, x1: Math.min(moved.x, y.other.x), x2: Math.max(moved.x + moved.w, y.other.x + y.other.w)});
    return {dx: x?.shift || 0, dy: y?.shift || 0, guides};
  }

  // Порядок чтения: строки сверху вниз, внутри строки слева направо.
  function readingOrder(boxes) {
    const rows = [];
    for (const box of [...boxes].sort((a, b) => a.y - b.y || a.x - b.x)) {
      const row = rows.find(r => center(box).y < r.y + r.h && center(box).y > r.y);
      if (row) row.items.push(box);
      else rows.push({y: box.y, h: box.h, items: [box]});
    }
    return rows.flatMap(row => row.items.sort((a, b) => a.x - b.x));
  }
  // Сначала источник, потом тот, кто его читает. Если провода замкнуты, решает место на доске.
  function flowOrder(boxes, wires) {
    const left = readingOrder(boxes), order = [];
    while (left.length) {
      const ids = new Set(left.map(b => b.id));
      const next = Math.max(0, left.findIndex(b => !wires.some(w => w.to === b.id && w.from !== b.id && ids.has(w.from))));
      order.push(...left.splice(next, 1));
    }
    return order;
  }

  // Замкнёт ли провод круг: из его конца уже можно дойти до начала.
  function closesLoop(wires, from, to) {
    const seen = new Set(), next = [to];
    while (next.length) {
      const id = next.pop();
      if (id === from) return true;
      if (seen.has(id)) continue;
      seen.add(id);
      for (const w of wires) if (w.from === id) next.push(w.to);
    }
    return false;
  }

  function place(columns, start) {
    const spots = new Map();
    let x = start.x;
    for (const column of columns) {
      let y = start.y;
      for (const box of column) {
        spots.set(box.id, {x, y});
        y += box.h + gap;
      }
      x += Math.max(0, ...column.map(b => b.w)) + gap;
    }
    return spots;
  }
  // Число столбцов выбирается так, чтобы сетка лучше всего заполнила окно.
  function grid(boxes, wires, start, aspect) {
    const order = flowOrder(boxes, wires);
    const build = count => {
      const spots = new Map(), widths = [];
      order.forEach((box, i) => { widths[i % count] = Math.max(widths[i % count] || 0, box.w); });
      let y = start.y;
      for (let i = 0; i < order.length; i += count) {
        const row = order.slice(i, i + count);
        let x = start.x;
        row.forEach((box, n) => { spots.set(box.id, {x, y}); x += widths[n] + gap; });
        y += Math.max(...row.map(b => b.h)) + gap;
      }
      const size = bounds(order.map(b => ({...b, ...spots.get(b.id)})));
      return {spots, zoom: Math.min(aspect / size.w, 1 / size.h)};
    };
    let best = null;
    for (let count = 1; count <= order.length; count++) {
      const next = build(count);
      if (!best || next.zoom > best.zoom * 1.001) best = next;
    }
    return best?.spots || new Map();
  }
  function row(boxes, wires, start) {
    return place(flowOrder(boxes, wires).map(box => [box]), start);
  }
  // Столбец на каждую группу, заголовок над столбцом. `keyOf` возвращает {key, label, rank}.
  function groups(boxes, start, keyOf) {
    const found = new Map();
    for (const box of readingOrder(boxes)) {
      const {key, label, rank = 0} = keyOf(box);
      if (!found.has(key)) found.set(key, {label, rank, items: []});
      found.get(key).items.push(box);
    }
    const columns = [...found.values()].sort((a, b) => a.rank - b.rank || a.label.localeCompare(b.label));
    const spots = place(columns.map(c => c.items), start);
    return {spots, labels: columns.map(c => ({text: c.label, count: c.items.length, ...spots.get(c.items[0].id)}))};
  }

  const curve = (a, b, c, d) => ({
    d: `M${a.x} ${a.y}C${b.x} ${b.y} ${c.x} ${c.y} ${d.x} ${d.y}`,
    start: a, end: d,
    middle: {x: (a.x + 3 * b.x + 3 * c.x + d.x) / 8, y: (a.y + 3 * b.y + 3 * c.y + d.y) / 8}
  });
  // Соседи в ряду соединяются дугой над верхними кромками, остальные — плавной линией между ближними сторонами.
  function wirePath(from, to) {
    const a = center(from), b = center(to);
    const shared = Math.min(from.y + from.h, to.y + to.h) - Math.max(from.y, to.y);
    if (shared > Math.min(from.h, to.h) * .35) {
      const start = {x: a.x, y: from.y}, end = {x: b.x, y: to.y};
      const top = Math.min(start.y, end.y) - clamp(Math.abs(b.x - a.x) * .2, 34, 180);
      return curve(start, {x: start.x, y: top}, {x: end.x, y: top}, end);
    }
    const down = b.y > a.y ? 1 : -1;
    const start = {x: a.x, y: down > 0 ? from.y + from.h : from.y}, end = {x: b.x, y: down > 0 ? to.y : to.y + to.h};
    const bend = clamp(Math.abs(end.y - start.y) * .55, 44, 260) * down;
    return curve(start, {x: start.x, y: start.y + bend}, {x: end.x, y: end.y - bend}, end);
  }
  // Провод, который ещё тянут: конец под курсором.
  function loosePath(from, point) {
    const start = {x: from.x + from.w / 2, y: from.y};
    const top = Math.min(start.y, point.y) - clamp(Math.abs(point.x - start.x) * .2, 34, 180);
    return curve(start, {x: start.x, y: top}, {x: point.x, y: top}, point);
  }

  // Какие ленты держать загруженными: видимые и ближние к середине экрана. `keep` не засыпают никогда.
  function awake(boxes, camera, size, {limit = 10, keep = new Set()} = {}) {
    const view = screen(camera, size), middle = center(view);
    const away = box => Math.hypot(center(box).x - middle.x, center(box).y - middle.y);
    const seen = camera.zoom < liveZoom ? [] : boxes.filter(box => !keep.has(box.id) && overlaps(box, view)).sort((a, b) => away(a) - away(b));
    return new Set([...keep, ...seen.slice(0, Math.max(0, limit - keep.size)).map(box => box.id)]);
  }

  return {minZoom, maxZoom, liveZoom, gap, clamp, center, toWorld, zoomAt, bounds, fit, overlaps, screen, freeSpot, snap,
    readingOrder, flowOrder, closesLoop, grid, row, groups, wirePath, loosePath, awake};
})();
