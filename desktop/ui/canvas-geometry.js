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

  // ---- Провода ----
  // Провод {from_side, to_side, bends}. Без этих полей доска ведёт его сама и меняет стороны, когда окна двигают.
  // Изгиб {at, x, y} — отступ от точки прямой между концами: `at` показывает, где на ней стоять. Поэтому линия,
  // которую нарисовал человек, едет вместе с окнами и сохраняет форму.
  const far = (a, b) => Math.hypot(b.x - a.x, b.y - a.y);
  const between = (a, b, t) => ({x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t});
  // Середина каждой стороны окна и направление наружу.
  const edges = {top: [.5, 0, 0, -1], right: [1, .5, 1, 0], bottom: [.5, 1, 0, 1], left: [0, .5, -1, 0]};
  const opposite = {top: "bottom", right: "left", bottom: "top", left: "right"};
  const maxBends = 24;
  function anchor(box, side) {
    const [x, y, nx, ny] = edges[side];
    return {x: box.x + box.w * x, y: box.y + box.h * y, nx, ny};
  }

  // Точки вдоль куска кривой, по ним меряют путь и ищут ближайшее место. Их на каждом куске поровну.
  const steps = 12;
  function sample(p, c, e, q) {
    return Array.from({length: steps}, (_, i) => {
      const t = (i + 1) / steps, u = 1 - t, mix = key => u ** 3 * p[key] + 3 * u * u * t * c[key] + 3 * u * t * t * e[key] + t ** 3 * q[key];
      return {x: mix("x"), y: mix("y")};
    });
  }
  // Плавная линия через точки. Из окна выходит и в окно входит под прямым углом к стороне.
  function through(points) {
    const last = points.length - 1, a = points[0], b = points[last];
    const heading = (p, q) => { const length = far(p, q) || 1; return {x: (q.x - p.x) / length, y: (q.y - p.y) / length}; };
    const way = i => i === 0 && a.nx !== undefined ? {x: a.nx, y: a.ny} : i === last && b.nx !== undefined ? {x: -b.nx, y: -b.ny}
      : heading(points[Math.max(0, i - 1)], points[Math.min(last, i + 1)]);
    // Резкий поворот скругляем коротко: длинная дуга выехала бы за угол и легла на соседнее окно.
    const soft = i => {
      if (i === 0 || i === last) return 1;
      const p = heading(points[i - 1], points[i]), q = heading(points[i], points[i + 1]);
      return .1 + .9 * ((1 + p.x * q.x + p.y * q.y) / 2) ** 2;
    };
    const round = n => Math.round(n * 10) / 10, spots = [{x: a.x, y: a.y}];
    let d = `M${round(a.x)} ${round(a.y)}`;
    for (let i = 0; i < last; i++) {
      const p = points[i], q = points[i + 1], out = way(i), into = way(i + 1), length = far(p, q);
      // Прямой провод гнётся заметно, а между нарисованными точками линия идёт почти как рука.
      const reach = last === 1 ? clamp(length * .45, Math.min(44, length * .5), 260) : Math.min(length * .36, 160), near = reach * soft(i), next = reach * soft(i + 1);
      const c = {x: p.x + out.x * near, y: p.y + out.y * near}, e = {x: q.x - into.x * next, y: q.y - into.y * next};
      d += `C${round(c.x)} ${round(c.y)} ${round(e.x)} ${round(e.y)} ${round(q.x)} ${round(q.y)}`;
      spots.push(...sample(p, c, e, q));
    }
    return {d, start: {x: a.x, y: a.y}, end: {x: b.x, y: b.y}, middle: along(spots, .5), spots};
  }
  const lengthOf = spots => spots.slice(1).reduce((sum, p, i) => sum + far(spots[i], p), 0);
  // Точка на доле пути.
  function along(spots, share) {
    let left = lengthOf(spots) * share;
    for (let i = 1; i < spots.length; i++) {
      const step = far(spots[i - 1], spots[i]);
      if (step >= left) return between(spots[i - 1], spots[i], step ? left / step : 0);
      left -= step;
    }
    return {...spots.at(-1)};
  }
  // Ближайшая к точке доля пути и расстояние до неё.
  function nearest(spots, p) {
    const whole = lengthOf(spots) || 1;
    let best = {away: Infinity, share: 0}, passed = 0;
    for (let i = 1; i < spots.length; i++) {
      const a = spots[i - 1], b = spots[i], step = far(a, b);
      const t = step ? clamp(((p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y)) / step ** 2, 0, 1) : 0, away = far(between(a, b, t), p);
      if (away < best.away) best = {away, share: (passed + step * t) / whole};
      passed += step;
    }
    return best;
  }

  const curve = (a, b, c, d) => {
    const middle = {x: (a.x + 3 * b.x + 3 * c.x + d.x) / 8, y: (a.y + 3 * b.y + 3 * c.y + d.y) / 8};
    return {d: `M${a.x} ${a.y}C${b.x} ${b.y} ${c.x} ${c.y} ${d.x} ${d.y}`, start: a, end: d, middle, spots: [a, ...sample(a, b, c, d)]};
  };
  const inRow = (from, to) => Math.min(from.y + from.h, to.y + to.h) - Math.max(from.y, to.y) > Math.min(from.h, to.h) * .35;
  // Стороны, которые доска выбирает сама: соседи в ряду смотрят вверх, остальные друг на друга.
  function ownSides(from, to) {
    if (inRow(from, to)) return {from: "top", to: "top"};
    return center(to).y > center(from).y ? {from: "bottom", to: "top"} : {from: "top", to: "bottom"};
  }
  // Соседи в ряду соединяются дугой над верхними кромками, остальные — плавной линией между ближними сторонами.
  function ownPath(from, to) {
    const sides = ownSides(from, to), {x, y} = anchor(from, sides.from), {x: x2, y: y2} = anchor(to, sides.to), start = {x, y}, end = {x: x2, y: y2};
    if (sides.from === sides.to) {
      const top = Math.min(y, y2) - clamp(Math.abs(x2 - x) * .2, 34, 180);
      return curve(start, {x, y: top}, {x: x2, y: top}, end);
    }
    const bend = clamp(Math.abs(y2 - y) * .55, 44, 260) * (sides.from === "bottom" ? 1 : -1);
    return curve(start, {x, y: y + bend}, {x: x2, y: y2 - bend}, end);
  }
  const inside = (box, p) => p.x > box.x && p.x < box.x + box.w && p.y > box.y && p.y < box.y + box.h;
  // Человек выбрал одну сторону. Вторая та, с которой линия короче и меньше прячется за самими окнами.
  function sidesOf(from, to, {from_side, to_side} = {}) {
    const own = ownSides(from, to);
    if ((!from_side || from_side === own.from) && (!to_side || to_side === own.to)) return own;
    if (from_side && to_side) return {from: from_side, to: to_side};
    let best = null;
    for (const side of Object.keys(edges)) {
      const sides = {from: from_side || side, to: to_side || side}, {spots} = through([anchor(from, sides.from), anchor(to, sides.to)]);
      const hidden = spots.slice(1, -1).filter(p => inside(from, p) || inside(to, p)).length, cost = lengthOf(spots) * (1 + hidden / 4);
      if (!best || cost < best.cost) best = {sides, cost};
    }
    return best.sides;
  }
  const drawn = wire => Boolean(wire?.from_side || wire?.to_side || wire?.bends?.length);
  /** Если доска провела бы линию так же, помнить нечего: пусть и дальше ведёт её сама. */
  function plain(from, to, wire) {
    if (wire?.bends?.length) return wire;
    const now = sidesOf(from, to, wire || {}), own = ownSides(from, to);
    return now.from === own.from && now.to === own.to ? {} : wire;
  }
  const bendPoint = (a, b, bend) => { const p = between(a, b, bend.at); return {x: p.x + bend.x, y: p.y + bend.y}; };
  function bendOf(a, b, point, at) {
    const p = between(a, b, at);
    return {at: Math.round(clamp(at, 0, 1) * 1000) / 1000, x: Math.round(point.x - p.x), y: Math.round(point.y - p.y)};
  }
  function wirePath(from, to, wire) {
    if (!drawn(wire)) return ownPath(from, to);
    const sides = sidesOf(from, to, wire), a = anchor(from, sides.from), b = anchor(to, sides.to);
    return through([a, ...(wire.bends || []).map(bend => bendPoint(a, b, bend)), b]);
  }
  /** Где сейчас стоят изгибы провода. */
  function bendSpots(from, to, wire) {
    const sides = sidesOf(from, to, wire), a = anchor(from, sides.from), b = anchor(to, sides.to);
    return (wire.bends || []).map(bend => bendPoint(a, b, bend));
  }

  // Оставляет от пути руки только повороты: дрожь меньше `slack` пропадает.
  function simplify(points, slack) {
    if (points.length < 3) return points;
    const a = points[0], b = points.at(-1);
    let most = 0, index = 0;
    points.forEach((p, i) => {
      const {away} = nearest([a, b], p);
      if (away > most) { most = away; index = i; }
    });
    if (most <= slack) return [a, b];
    return [...simplify(points.slice(0, index + 1), slack), ...simplify(points.slice(index), slack).slice(1)];
  }
  // Через какую сторону путь из точки внутри окна вышел наружу.
  function crossed(box, inner, outer) {
    const steps = {left: (box.x - inner.x) / (outer.x - inner.x), right: (box.x + box.w - inner.x) / (outer.x - inner.x),
      top: (box.y - inner.y) / (outer.y - inner.y), bottom: (box.y + box.h - inner.y) / (outer.y - inner.y)};
    const open = {left: outer.x <= box.x, right: outer.x >= box.x + box.w, top: outer.y <= box.y, bottom: outer.y >= box.y + box.h};
    return Object.keys(steps).filter(side => open[side]).sort((a, b) => steps[a] - steps[b])[0];
  }
  // Сторона, у самой кромки которой отпустили мышь.
  function aimed(box, p, reach) {
    const away = {top: p.y - box.y, bottom: box.y + box.h - p.y, left: p.x - box.x, right: box.x + box.w - p.x};
    const side = Object.keys(away).sort((a, b) => away[a] - away[b])[0];
    return away[side] <= Math.min(reach, box.w * .2, box.h * .2) ? side : undefined;
  }

  // Быстрая мышь оставляет редкие точки и может перескочить окно целиком. Промежутки заполняем, чтобы этого не пропустить.
  function dense(trail, gap) {
    return trail.flatMap((p, i) => {
      const parts = i ? Math.min(200, Math.ceil(far(trail[i - 1], p) / gap)) : 1;
      return Array.from({length: parts}, (_, n) => n === parts - 1 ? p : between(trail[i - 1], p, (n + 1) / parts));
    });
  }
  // Сколько точек линии спрятано за окнами, мимо которых рука прошла стороной.
  function covered(line, free, others) {
    return others.filter(box => !free.some(p => inside(box, p))).reduce((sum, box) => sum + line.spots.filter(p => inside(box, p)).length, 0);
  }

  /** Провод, который ведут рукой. `side` — сторона, за которую взялись, `trail` — путь мыши, `to` — окно под ней или null,
   *  `others` — остальные окна. Повели прямо — линия ляжет сама, обвели вокруг окон — останется такой, как провели. */
  function trace(from, side, trail, to, zoom = 1, others = []) {
    trail = dense(trail, Math.min(from.w, from.h, to?.w || Infinity, to?.h || Infinity) / 4);
    const tip = trail.at(-1), own = trail.findLastIndex(p => inside(from, p));
    const entry = to ? trail.findLastIndex(p => !inside(to, p)) : trail.length - 1, free = trail.slice(own + 1, entry + 1);
    const out = own >= 0 && own < trail.length - 1 ? crossed(from, trail[own], trail[own + 1]) : side;
    // Протянули сквозь всё окно на другую сторону: за какую точку взялись, уже не важно.
    const crossing = out === opposite[side], a = anchor(from, crossing ? out : side);
    const goal = to && aimed(to, tip, 26 / zoom);
    const chord = [crossing ? free[0] || tip : a, to ? free.at(-1) || tip : tip];
    const swerve = Math.max(0, ...free.map(p => nearest(chord, p).away));
    if (swerve <= Math.max(36 / zoom, far(...chord) * .2)) {
      if (!to) return {...through([a, tip]), wire: {}};
      const wire = plain(from, to, {...(!crossing && {from_side: side}), ...(goal && {to_side: goal})}), line = wirePath(from, to, wire);
      // На длинном проводе обход одного окна мало отличается от прямой, но человек его обвёл: рисунок остаётся.
      if (!covered(line, free, others)) return {...line, wire, side: sidesOf(from, to, wire).to};
    }
    if (!to) return {...through([a, ...turns([a, ...free, tip], zoom), tip]), wire: {}};
    const last = goal || crossed(to, trail[entry + 1] || tip, trail[entry]), b = anchor(to, last);
    // У самых концов линия идёт к середине стороны, а не к месту, где её пересекла мышь.
    const clear = free.slice(0, free.findLastIndex((_, i) => lengthOf(free.slice(i)) > 40) + 1).filter(p => far(p, a) > 30 && far(p, b) > 30);
    const draw = share => {
      const points = turns([a, ...clear, b], zoom, share);
      const wire = {from_side: crossing ? out : side, to_side: last, bends: points.map((p, i) => bendOf(a, b, p, shareOf([a, ...points, b], i + 1)))};
      const kept = points.length ? wire : plain(from, to, {from_side: wire.from_side, to_side: last});
      return {...wirePath(from, to, kept), wire: kept, side: sidesOf(from, to, kept).to};
    };
    // Сглаженная линия срезает углы. Если так она зашла за окно, которое рука обошла, повторяем рисунок точнее.
    let best = null, least = Infinity;
    for (const share of [1, .5, .25]) {
      const line = draw(share), hidden = covered(line, clear, [...others, from, to]);
      if (hidden < least) { best = line; least = hidden; }
      if (!hidden) break;
    }
    return best;
  }
  function turns(points, zoom, share = 1) {
    let slack = Math.max(12 / zoom, lengthOf(points) * .012) * share, found;
    do { found = simplify(points, slack).slice(1, -1); slack *= 1.5; } while (found.length > maxBends);
    return found;
  }
  // Доля пути, на которой стоит точка ломаной.
  const shareOf = (way, index) => lengthOf(way.slice(0, index + 1)) / (lengthOf(way) || 1);

  /** За линию взялись в точке `p`: изгиб рядом поедет за мышью, иначе на этом месте появится новый. */
  function bendAt(from, to, wire, p, reach) {
    const sides = sidesOf(from, to, wire), a = anchor(from, sides.from), b = anchor(to, sides.to), bends = [...(wire.bends || [])];
    const away = bends.map(bend => far(bendPoint(a, b, bend), p));
    let index = away.indexOf(Math.min(...away));
    if (index < 0 || away[index] > reach) {
      if (bends.length >= maxBends) return null;
      const {spots} = through([a, ...bends.map(bend => bendPoint(a, b, bend)), b]), {share} = nearest(spots, p);
      index = bends.filter(bend => nearest(spots, bendPoint(a, b, bend)).share < share).length;
      bends.splice(index, 0, bendOf(a, b, p, share));
    }
    return {index, wire: {from_side: sides.from, to_side: sides.to, bends}};
  }
  function moveBend(from, to, wire, index, p) {
    const sides = sidesOf(from, to, wire), a = anchor(from, sides.from), b = anchor(to, sides.to);
    // Изгиб увели к другому концу — и ездить он теперь должен вместе с ним.
    const way = [a, ...wire.bends.map((bend, i) => i === index ? p : bendPoint(a, b, bend)), b];
    return {...wire, bends: wire.bends.map((bend, i) => i === index ? bendOf(a, b, p, shareOf(way, i + 1)) : bend)};
  }
  /** Изгиб, который вернули на место, больше не нужен. */
  function easeBend(from, to, wire, index, reach) {
    const p = bendSpots(from, to, wire)[index], bends = wire.bends.filter((_, i) => i !== index);
    const rest = bends.length ? {...wire, bends} : plain(from, to, {from_side: wire.from_side, to_side: wire.to_side});
    // Сверяем только с куском между соседними изгибами: другая ветка петли может пройти совсем рядом.
    const piece = wirePath(from, to, rest).spots.slice(index * steps, (index + 1) * steps + 1);
    return nearest(piece, p).away > reach ? wire : rest;
  }

  // Какие ленты держать загруженными: видимые и ближние к середине экрана. `keep` не засыпают никогда.
  function awake(boxes, camera, size, {limit = 10, keep = new Set()} = {}) {
    const view = screen(camera, size), middle = center(view);
    const away = box => Math.hypot(center(box).x - middle.x, center(box).y - middle.y);
    const seen = camera.zoom < liveZoom ? [] : boxes.filter(box => !keep.has(box.id) && overlaps(box, view)).sort((a, b) => away(a) - away(b));
    return new Set([...keep, ...seen.slice(0, Math.max(0, limit - keep.size)).map(box => box.id)]);
  }

  return {minZoom, maxZoom, liveZoom, gap, clamp, center, toWorld, zoomAt, bounds, fit, overlaps, screen, freeSpot, snap,
    readingOrder, flowOrder, closesLoop, grid, row, groups, sides: Object.keys(edges), anchor, drawn, plain, wirePath, trace, bendSpots, bendAt, moveBend, easeBend, awake};
})();
