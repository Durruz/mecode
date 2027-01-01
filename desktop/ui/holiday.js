"use strict";
// Новогоднее оформление: за текстом чата идёт снег и копится на поле ввода, на сугробе стоит снеговик.
// Снеговика можно переставить, он кидает снежки, а при отправке сообщения сугроб осыпается.
// Снег сметается курсором и скатывается в шар. На стартовом экране рядом живёт персонаж из critter.js.
// Включается настройкой holiday, она ставит data-holiday на корень. Выключено — в окне нет ни одного лишнего узла.

// ---- Сугроб: столбики шириной snowStep, высота каждого в точках ----
const snowStep = 8;
// Холмики стоят на своих местах при любой ширине поля, поэтому при изменении окна ничего не прыгает.
function snowHills(x) {
  const chance = (hill, part) => Math.abs(Math.sin(hill * 12.99 + part * 78.23) * 43758.5) % 1;
  let height = .7 * Math.sin(x / 31 + .7);
  for (let hill = Math.max(0, Math.floor(x / 74) - 2); hill < x / 74 + 2; hill++) {
    height += 6.5 * chance(hill, 1) ** 2 * Math.exp(-(((x - 74 * hill - 50 * chance(hill, 2)) / (15 + 21 * chance(hill, 3))) ** 2));
  }
  return height;
}
const snowStart = x => 9 + snowHills(x) * .7;
const snowLimit = x => 14 + snowHills(x) * .85;
function snowPile(width, old = []) {
  return Array.from({ length: Math.max(3, Math.ceil(width / snowStep) + 1) }, (_, i) => old[i] ?? snowStart(i * snowStep));
}
function snowAt(pile, x) {
  const at = Math.max(0, Math.min(pile.length - 1, x / snowStep)), left = Math.floor(at), right = Math.min(pile.length - 1, left + 1);
  return pile[left] + (pile[right] - pile[left]) * (at - left);
}
// Снег площадью amount ложится горкой вокруг x и скатывается с крутых склонов. Двигается только свежий снег:
// край расчищенной дорожки остаётся на месте, пока её не засыплет. Возвращает, стал ли сугроб заметно другим.
function snowLand(pile, x, amount) {
  const center = x / snowStep, first = Math.max(0, Math.ceil(center - 8)), last = Math.min(pile.length - 1, Math.floor(center + 8));
  const old = pile.slice(first, last + 1);
  for (let i = Math.max(0, Math.ceil(center - 3)); i <= Math.min(pile.length - 1, center + 3); i++) {
    pile[i] += amount / snowStep / 2.3 * Math.exp(-(((i - center) / 1.3) ** 2));
  }
  for (let pass = 0; pass < 6; pass++) {
    for (let i = first + 1; i <= last; i++) {
      const steep = pile[i] - pile[i - 1], high = steep > 0 ? i : i - 1;
      const slips = Math.min((Math.abs(steep) - 2.6) / 2, pile[high] - old[high - first]);
      if (slips <= 0) continue;
      pile[high] -= slips;
      pile[steep > 0 ? i - 1 : i] += slips;
    }
  }
  for (let i = first; i <= last; i++) pile[i] = Math.min(pile[i], snowLimit(i * snowStep));
  return old.some((height, i) => Math.abs(height - pile[first + i]) > .05);
}
// Снег из шара возвращается широкой горкой.
function snowDump(pile, x, amount, reach) {
  const parts = [-1, -.66, -.33, 0, .33, .66, 1], weight = part => 1 - .6 * Math.abs(part);
  const total = parts.reduce((sum, part) => sum + weight(part), 0), end = (pile.length - 1) * snowStep;
  for (const part of parts) snowLand(pile, Math.max(0, Math.min(end, x + part * reach * 1.4)), amount * weight(part) / total);
}

// ---- Шар ----
const snowKeep = 1.5; // столько остаётся на расчищенной дорожке
const ballLimit = 20; // как на видео: около 6 % ширины поля в поперечнике
const ballRadius = area => Math.min(ballLimit, Math.sqrt(area / Math.PI));
// Шар прошёл от from до to и собрал снег. Столбик снимается целиком, поэтому скорость движения на размер не влияет.
function snowScoop(pile, from, to) {
  const first = Math.max(0, Math.ceil((Math.min(from, to) - snowStep / 2) / snowStep)), last = Math.min(pile.length - 1, Math.floor((Math.max(from, to) + snowStep / 2) / snowStep));
  let taken = 0;
  for (let i = first; i <= last; i++) {
    const extra = Math.max(0, pile[i] - snowKeep);
    pile[i] -= extra;
    taken += extra * snowStep;
  }
  return taken;
}
// Курсор без нажатия: медленно — приминает, взмахом — счищает. За один проход столбик задет один раз.
const brushShare = speed => Math.min(.96, .08 + Math.max(0, speed - 120) / 1100);
function snowBrush(pile, from, to, share) {
  const low = Math.min(from, to), high = Math.max(from, to);
  let taken = 0;
  for (let i = Math.max(0, Math.floor(low / snowStep) + 1); i < pile.length && i * snowStep <= high; i++) {
    const extra = Math.max(0, pile[i] - snowKeep) * share;
    pile[i] -= extra;
    taken += extra * snowStep;
  }
  return taken;
}
// Скорость броска — по последним 90 мс. Если рука остановилась, броска нет, резкий скачок мыши ограничен.
function throwFlick(trail, now) {
  const recent = trail.filter(point => now - point.time <= 90);
  if (recent.length < 2) return [0, 0];
  const first = recent[0], end = recent[recent.length - 1], time = Math.max(24, now - first.time) / 1000;
  const vx = (end.x - first.x) / time, vy = (end.y - first.y) / time, fit = Math.min(1, 1600 / (Math.hypot(vx, vy) || 1));
  return [vx * fit, vy * fit];
}
// Где низ шара коснулся снега между двумя кадрами. Путь проверяется по кускам до 4 точек, поэтому быстрый шар не проскочит.
// top(x) — высота снега над полем или null, если под шаром пусто. Координата y растёт вниз, поле начинается с нуля.
function snowHit(top, from, to) {
  if (to.y <= from.y) return null;
  const steps = Math.max(1, Math.ceil(Math.hypot(to.x - from.x, to.y - from.y) / 4));
  let above = top(from.x) === null || from.y <= -top(from.x) + .01;
  for (let i = 1; i <= steps; i++) {
    const x = from.x + (to.x - from.x) * i / steps, y = from.y + (to.y - from.y) * i / steps, height = top(x);
    if (height === null) {
      above = y <= 0; // ниже кромки поля шар летит мимо
      continue;
    }
    if (y < -height) above = true;
    else if (above) return { x, y: -height };
  }
  return null;
}

// Край поля: rim — насколько скругление ниже верха, cover — какая доля снега держится у края.
function snowEdge(width, radius) {
  const r = Math.min(Math.max(0, radius), width / 2), start = r * .1, full = Math.max(14, r * 1.15);
  const rim = near => near < r ? r - Math.sqrt(r * r - (r - near) ** 2) : 0;
  const cover = near => near >= full ? 1 : Math.sqrt(Math.max(0, 1 - ((full - Math.max(start, near)) / (full - start)) ** 2));
  return { start, full, rim, cover };
}
// Высота снега над верхом поля в точке x. У скруглённого угла она меньше нуля, за краем поля опоры нет.
function snowTop({ pile, width, radius }, x) {
  const near = Math.min(x, width - x);
  if (near < 0) return null;
  const { rim, cover } = snowEdge(width, radius);
  return snowAt(pile, x) * cover(near) - rim(near);
}
// Область, за которую берут снег: по верху сугроба и строго выше поля. gap — место снеговика, он важнее.
function snowGrip(drift, gap) {
  const { width, radius } = drift, start = Math.max(4, radius * .4), at = value => Math.round(value * 10) / 10;
  const top = x => at(-Math.max(4, snowTop(drift, x)) - 5);
  const strips = gap ? [[start, Math.min(gap[0], width - start)], [Math.max(gap[1], start), width - start]] : [[start, width - start]];
  return strips.filter(([from, to]) => to - from > 6).map(([from, to]) => {
    let path = `M${at(from)} -1`;
    for (let x = from; x < to; x += snowStep) path += `L${at(x)} ${top(x)}`;
    return `${path}L${at(to)} ${top(to)}L${at(to)} -1Z`;
  }).join("");
}

// Контур сугроба для поля шириной width со скруглением radius. Ноль — верхний левый угол поля.
// Снег лежит и на скруглённых углах, к краю тоньше.
function snowdrift(width, radius, depth = snowStart) {
  const { start, full, rim, cover } = snowEdge(width, radius);
  const under = x => 3 + 1.3 * Math.sin(x / 43 + 1) + .7 * Math.sin(x / 19);
  const last = width - start, stops = [];
  for (let x = start; x < last; x += Math.min(x, width - x) < full + 4 ? 2.5 : 7) stops.push(x);
  stops.push(last);
  const line = lift => stops.map(x => {
    const near = Math.min(x, width - x);
    return [x, rim(near) + lift(x) * cover(near)];
  });
  const points = [...line(x => -depth(x)), ...line(under).reverse()];
  const at = value => Math.round(value * 100) / 100;
  // Кривая через середины отрезков: без изломов и без вылетов за точки.
  let path = "";
  points.forEach(([x, y], i) => {
    const [nextX, nextY] = points[(i + 1) % points.length];
    const middle = `${at((x + nextX) / 2)} ${at((y + nextY) / 2)}`;
    path += i ? `Q${at(x)} ${at(y)} ${middle}` : `M${middle}`;
  });
  return `${path}Q${at(points[0][0])} ${at(points[0][1])} ${path.slice(1, path.indexOf("Q"))}Z`;
}

// Одна снежинка на 3400 пикселей площади. За сообщениями оставляем 65 % снега.
function snowCount(width, height, home) {
  if (!width || !height) return 0;
  const count = Math.max(60, Math.min(800, Math.round(width * height / 3400)));
  return home ? count : Math.round(count * .65);
}

// Бросок по дуге: с какой скоростью выпустить снежок, чтобы он пролетел dx и dy за время time.
const throwSpeed = (dx, dy, time, gravity) => [dx / time, (dy - gravity * time * time / 2) / time];

const holiday = (() => {
  if (typeof document === "undefined") return null;
  const root = document.documentElement;
  const svgns = "http://www.w3.org/2000/svg";
  const spotKey = "mecode.holiday.snowman";
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const panes = new Map(); // холст снега → { canvas, flakes, drift, idle }
  const drifts = new Map(); // поле ввода → { box, path, grip, pile, width, radius, dirty, drawn }
  const main = document.querySelector("#chat-panes > main"), starts = main.getElementsByClassName("home-idle");
  const atHome = () => starts.length > 0; // открыт стартовый экран
  let snowman = null, home = null, sample = null; // home — сугроб, на котором стоит снеговик
  let frame = 0, pause = 0, last = 0, blink = 0, nextThrow = 0, typed = 0, tint = {};

  // «Штаб» и сайт агента ложатся поверх чата, не убирая его: под ними зима стоит, иначе снежок летел бы над ними.
  const covered = () => document.body.classList.contains("shtab-open") || document.body.classList.contains("cloud-open");
  const alive = () => snowman && uiMotion.enabled() && !document.hidden && !covered() && !document.querySelector("dialog:modal");

  function shape(name, values, ...children) {
    const element = document.createElementNS(svgns, name);
    for (const [key, value] of Object.entries(values)) element.setAttribute(key, value);
    element.append(...children);
    return element;
  }

  // ---- Снег за текстом ----
  function flake(width, height, top) {
    const near = Math.random() ** 1.7; // ближних и крупных мало
    return { x: Math.random() * width, y: top ? -4 - Math.random() * 20 : Math.random() * height, size: .5 + near, layer: near < .2 ? 0 : near < .6 ? 1 : 2,
      fall: 20 + near * 32 + Math.random() * 8, drift: 3 + near * 8, sway: 5 + Math.random() * 11, turn: .4 + Math.random() * .8, phase: Math.random() * 7 };
  }
  // На стартовом экране снег глубокий, за сообщениями он реже и бледнее.
  const layerLight = [.42, .68, .95];

  function fit(pane) {
    const { canvas, flakes } = pane, width = canvas.clientWidth, height = canvas.clientHeight;
    const scale = Math.min(1.5, devicePixelRatio || 1);
    if (canvas.width !== Math.round(width * scale) || canvas.height !== Math.round(height * scale)) {
      canvas.width = Math.round(width * scale);
      canvas.height = Math.round(height * scale);
    }
    const count = snowCount(width, height, pane.idle.length > 0);
    for (const item of flakes) {
      if (item.x > width + 4) item.x = Math.random() * width;
      if (item.y > height + 4) item.y = Math.random() * height;
    }
    while (flakes.length < count) flakes.push(flake(width, height));
    flakes.length = count;
    return { width, height, scale };
  }

  // Верх поля ввода на холсте. Масштаб интерфейса меняет размеры на экране, но не координаты холста.
  function ledge(pane, width) {
    const drift = pane.drift, box = drift?.box.getBoundingClientRect();
    if (!box?.width) return null;
    const own = pane.canvas.getBoundingClientRect(), ratio = own.width / width || 1;
    return { drift, left: (box.left - own.left) / ratio, top: (box.top - own.top) / ratio, width: box.width / ratio };
  }

  function paint(pane, step, now) {
    // Снегопад остаётся на стартовом экране, над перепиской холста нет.
    if (!pane.idle.length) {
      if (pane.canvas.width) pane.canvas.width = 0;
      return;
    }
    const context = pane.canvas.getContext("2d");
    const { width, height, scale } = fit(pane);
    if (!context || !width) return;
    const shelf = step ? ledge(pane, width) : null;
    context.setTransform(scale, 0, 0, scale, 0, 0);
    context.clearRect(0, 0, width, height);
    context.fillStyle = tint.flake;
    const layers = layerLight.map(() => new Path2D());
    for (const item of pane.flakes) {
      const before = item.y;
      item.y += item.fall * step;
      item.x += (item.drift + Math.cos(now / 1000 * item.turn + item.phase) * item.sway) * step;
      if (item.x > width + 4) item.x = -4;
      else if (item.x < -4) item.x = width + 4;
      // Снежинка долетела до сугроба: он стал чуть выше, а она начинает путь сверху.
      const over = shelf ? item.x - shelf.left : -1;
      if (over > 3 && over < shelf.width - 3) {
        const surface = shelf.top - snowAt(shelf.drift.pile, over);
        if (before < surface && item.y >= surface) {
          // Доросший до предела сугроб больше не меняется, перерисовывать его незачем.
          if (snowLand(shelf.drift.pile, over, 5 + item.size * 6)) shelf.drift.dirty = true;
          Object.assign(item, flake(width, height, true));
        }
      }
      if (item.y > height + 4) Object.assign(item, flake(width, height, true));
      layers[item.layer].moveTo(item.x + item.size, item.y);
      layers[item.layer].arc(item.x, item.y, item.size, 0, 7);
    }
    layers.forEach((path, i) => {
      context.globalAlpha = layerLight[i];
      context.fill(path);
    });
  }

  // Снежинки идут медленно, 30 кадров в секунду достаточно. Между кадрами окно спит: на экране 240 Гц
  // непрерывный requestAnimationFrame занимал бы десятую часть главного потока.
  function tick(now) {
    const step = Math.max(0, Math.min(.1, (now - last) / 1000));
    last = now;
    for (const pane of panes.values()) {
      if (!pane.canvas.clientWidth) continue;
      paint(pane, step, now);
      // Сугроб растёт незаметно для глаза, перерисовывать его чаще незачем.
      if (pane.drift?.dirty && now - pane.drift.drawn > 450) draw(pane.drift, now);
    }
    // Снеговик перешёл на карточку хода или вернулся: на поле освободилось или занялось его место.
    if (home.carded !== onCard()) draw(home, now);
    if (atHome()) tickScene(now);
    if (now > blink) {
      if (blink && !atHome()) snowman.querySelector(".snowman-eyes").animate([{ scale: "1 1" }, { scale: "1 .1" }, { scale: "1 1" }], 190);
      blink = now + 3500 + Math.random() * 5000;
    }
    // Сам снеговик кидает снежок изредка и не тогда, когда человек пишет.
    if (now > nextThrow) {
      if (atHome() && nextThrow && now - typed > 4000 && !grab && !roll) toss();
      nextThrow = now + (nextThrow ? 24000 : 7000) + Math.random() * 26000;
    }
    pause = setTimeout(() => { frame = requestAnimationFrame(tick); }, 27);
  }

  // За модальным окном снег замирает, в скрытом окне и без анимаций не рисуется совсем.
  function sync() {
    cancelAnimationFrame(frame);
    clearTimeout(pause);
    if (!panes.size) return;
    const style = getComputedStyle(root);
    tint = Object.fromEntries(["flake", "snow-lump", "snow-low", "snow-edge"].map(name => [name, style.getPropertyValue("--" + name).trim()]));
    const shown = [...panes.values()].filter(({ canvas }) => canvas.clientWidth);
    for (const { canvas } of panes.values()) if (!canvas.clientWidth) canvas.width = canvas.height = 0;
    if (!uiMotion.enabled() || document.hidden || covered()) clearBits();
    if (!uiMotion.enabled()) resetScene();
    if (document.hidden || covered() || !shown.length) return;
    if (document.querySelector("dialog:modal")) dropBall();
    if (document.querySelector("dialog:modal")) return shown.forEach(pane => paint(pane, 0, last));
    last = performance.now();
    frame = requestAnimationFrame(tick);
  }

  // ---- Сугроб на поле ввода ----
  function draw(drift, now = performance.now()) {
    drift.dirty = false;
    drift.drawn = now;
    if (!drift.width) return;
    drift.path.setAttribute("d", snowdrift(drift.width, drift.radius, x => snowAt(drift.pile, x)));
    if (drift === home) {
      home.carded = onCard();
      stand();
      liftCritter();
    }
    drift.grip?.setAttribute("d", snowGrip(drift, drift === home ? manGap() : null));
  }

  function settle(drift) {
    const width = drift.box.offsetWidth;
    if (!width) return;
    drift.width = width;
    drift.radius = parseFloat(getComputedStyle(drift.box).borderTopLeftRadius) || 0;
    drift.pile = snowPile(width, drift.pile);
    if (drift === home) seatCritter();
    draw(drift);
  }

  const resized = new ResizeObserver(entries => {
    let snow = false;
    for (const { target } of entries) {
      if (drifts.has(target)) settle(drifts.get(target));
      else snow = true;
    }
    if (snow) sync();
  });

  let caps = 0;
  function cover(box, live = true) {
    const id = "snow-light-" + ++caps, path = shape("path", { fill: `url(#${id})` });
    const svg = shape("svg", { class: "snow-cap", "aria-hidden": "true", width: 1, height: 1 },
      shape("linearGradient", { id, gradientUnits: "userSpaceOnUse", x1: 0, y1: -11, x2: 0, y2: 6 },
        shape("stop", { offset: 0, class: "snow-top" }), shape("stop", { offset: 1, class: "snow-low" })),
      path);
    const drift = { box, path, grip: null, pile: [], width: 0, radius: 0, dirty: false, drawn: 0 };
    drifts.set(box, drift);
    // Рисунок сугроба прозрачен для мыши. Берутся за отдельную невидимую область: она первая в поле, поэтому персонаж и меню выше неё.
    if (live) {
      drift.grip = shape("path", { fill: "transparent" });
      box.prepend(shape("svg", { class: "snow-grip", "aria-hidden": "true", width: 1, height: 1 }, drift.grip));
      listen(drift);
    }
    // Друзья со стартового экрана стоят в снегу по щиколотку, поэтому сугроб рисуется после них.
    const friends = box.querySelector(":scope > .composer-companions");
    if (friends) friends.after(svg);
    else box.prepend(svg);
    settle(drift);
    resized.observe(box);
    return drift;
  }

  // ---- Снеговик ----
  // В переписке он нарисован мягко, на стартовом экране — пикселями, под стать персонажу. Место и поведение общие.
  function build() {
    return shape("svg", { class: "snowman", "aria-hidden": "true" }, shape("svg", { class: "snowman-soft", viewBox: "0 0 64 60" },
      shape("path", { class: "snowman-twigs", d: "M18 38 7.5 30.5M10.5 32.7 10.8 27M10.5 32.7 5 33.2M46.5 37.5 56.5 29.5M53.5 31.9 52.8 26.3M53.5 31.9 59 31.8" }),
      shape("path", { class: "snowman-body", d: "M32.2 27.5c10.2-.4 17.3 7.4 17.3 17.2 0 6.2-1.8 11-4.8 15.3H18.8c-3-4.1-4.5-9-4.4-14.8.2-9.7 7.5-17.3 17.8-17.7Z" }),
      shape("path", { class: "snowman-body", d: "M31.3 3.2c7.4-.5 13 4.9 13.2 12 .2 7.5-5.2 13.3-12.7 13.5-7.6.2-13.3-5-13.5-12.3-.2-7.3 5.5-12.7 13-13.2Z" }),
      shape("g", { class: "snowman-eyes" }, shape("circle", { cx: 26.4, cy: 13.6, r: 1.65 }), shape("circle", { cx: 34.2, cy: 13.2, r: 1.65 })),
      shape("path", { class: "snowman-nose", d: "M31.6 16.6c1.5.3 1.7 2.9.1 3.2l-8.9.8c-1.1 0-1.3-1.3-.3-1.7Z" }),
      shape("path", { class: "snowman-tail", d: "m36.3 28.5 7-1.5 3.4 15.6c.2.9-.3 1.5-1.1 1.7l-4.3.8c-.9.2-1.5-.2-1.7-1.1Z" }),
      shape("path", { class: "snowman-scarf", d: "M20.3 24.6c7 3.9 15.8 3.8 22.7-.3.7-.4 1.5 0 1.7.8l.8 4c.1.7-.1 1.2-.7 1.6-7.8 4.5-18 4.7-25.6.5-.6-.3-.9-.9-.7-1.6l.4-4.1c.1-.8.7-1.2 1.4-.9Z" })));
  }

  // Место хранится долей ширины поля, поэтому снеговик не уезжает при изменении окна.
  function savedSpot() {
    const spot = Number(localStorage.getItem(spotKey));
    return spot > 0 && spot < 1 ? spot : null;
  }
  // Снеговик стоит на снегу: чем выше сугроб под ним, тем выше он сам.
  function stand() {
    if (!home?.width || !snowman) return;
    const wide = snowman.clientWidth || 58, spot = savedSpot();
    const edge = Math.max(4, home.radius * .5), most = home.width - wide - edge;
    const pixels = atHome(), tidy = value => pixels ? Math.round(value) : Number(value.toFixed(1)); // пиксели не дробятся
    const right = tidy(spot === null ? parseFloat(getComputedStyle(snowman).marginRight) || 0 : Math.max(edge, Math.min(most, home.width * (1 - spot) - wide / 2)));
    // Отступ знает весь чат: строка о работе агента не заходит под снеговика и там, куда его перетащили.
    const chat = snowman.parentElement;
    if (spot === null) chat.style.removeProperty("--man-right");
    else chat.style.setProperty("--man-right", right + "px");
    snowman.style.setProperty("--man-lift", tidy(snowAt(home.pile, home.width - right - wide / 2)) + "px");
    home.gap = [home.width - right - wide, home.width - right];
  }
  // Снеговик занимает место на снегу, только когда стоит на поле, а не на карточке режима и не рассыпался.
  const cards = [$("mode-run")], onCard = () => cards.some(card => !card.hidden);
  function manGap() {
    if (!home?.gap || atHome() && !manReady() || onCard()) return null;
    return home.gap;
  }

  // Прямоугольник элемента в координатах, где 1 — точка стилей: масштаб интерфейса уже учтён.
  const zoom = () => Number(root.style.zoom) || 1;
  function area(element) {
    const box = element.getBoundingClientRect(), ratio = zoom();
    return { left: box.left / ratio, top: box.top / ratio, right: box.right / ratio, bottom: box.bottom / ratio, width: box.width / ratio, height: box.height / ratio };
  }

  let grab = null;
  function hold(event) {
    if (event.button !== 0 || !event.isPrimary || grab || roll || atHome() && !manReady()) return;
    snowman.setPointerCapture(event.pointerId);
    grab = { id: event.pointerId, x: event.clientX, y: event.clientY, dx: 0, dy: 0, from: area(snowman), field: area(home.box), moved: false };
  }
  function carry(event) {
    if (event.pointerId !== grab?.id) return;
    const ratio = zoom(), dx = (event.clientX - grab.x) / ratio, dy = (event.clientY - grab.y) / ratio;
    if (!grab.moved && Math.hypot(dx, dy) < 5) return;
    grab.moved = true;
    snowman.classList.add("is-held");
    const tilt = Math.max(-16, Math.min(16, (dx - grab.dx) * 1.6));
    Object.assign(grab, { dx, dy: Math.min(3, dy) });
    snowman.style.translate = `${grab.dx}px ${grab.dy}px`;
    snowman.style.rotate = `${tilt}deg`;
  }
  function release(event) {
    if (event.pointerId !== grab?.id) return;
    const { dx, dy, from, field, moved } = grab;
    grab = null;
    if (!moved) return void (event.type === "pointerup" && toss());
    snowman.classList.remove("is-held");
    snowman.style.translate = snowman.style.rotate = "";
    if (event.type === "pointerup") {
      localStorage.setItem(spotKey, String(Math.max(.01, Math.min(.99, (from.left + from.width / 2 + dx - field.left) / field.width))));
      draw(home);
    }
    if (!uiMotion.enabled()) return;
    // Отпустили в воздухе — падает на новое место и приминает снег.
    const now = area(snowman), height = Math.max(0, now.top - from.top - dy), side = from.left + dx - now.left;
    const fall = Math.min(620, 130 + Math.sqrt(height) * 21);
    snowman.animate([{ translate: `${side}px ${-height}px`, easing: "cubic-bezier(.5, 0, .9, .55)" }, { translate: "0 0", scale: "1 1", offset: fall / (fall + 260), easing: "ease-out" },
      { translate: "0 0", scale: "1.1 .84", offset: (fall + 80) / (fall + 260) }, { translate: "0 0", scale: "1 1" }], { duration: fall + 260 });
    if (height > 14) setTimeout(() => {
      if (!alive()) return;
      const feet = area(snowman);
      burst(feet.left + feet.width / 2, feet.bottom - 4, 9, 95);
    }, fall);
  }

  // ---- Снежки и осыпающийся снег: отдельный холст поверх чата, живёт только пока что-то летит ----
  let stage = null, play = 0, played = 0, bits = [], slide = null, source = null;
  const gravity = 1250;

  function perform(items) {
    if (!stage) {
      stage = document.createElement("canvas");
      stage.className = "snowplay";
      stage.setAttribute("aria-hidden", "true");
      document.body.append(stage);
    }
    bits.push(...items);
    if (play) return;
    stage.hidden = false;
    played = performance.now();
    play = requestAnimationFrame(act);
  }

  function clearBits() {
    dropBall();
    for (const ball of balls) if (ball.x > 0 && ball.x < ball.drift.width) melt(ball, ball.phase === "settle" ? 1 - ball.age / .28 : 1);
    cancelAnimationFrame(play);
    play = 0;
    bits = [];
    balls = [];
    source = null;
    if (slide) finishSlide();
    if (stage) stage.hidden = true;
  }

  function burst(x, y, count, speed) {
    perform(Array.from({ length: count }, () => {
      const angle = Math.PI * (1.08 + Math.random() * .84), power = speed * (.45 + Math.random() * .75);
      return { x, y, vx: Math.cos(angle) * power, vy: Math.sin(angle) * power * 1.5, size: .9 + Math.random() * 1.9, wait: 0, life: .35 + Math.random() * .3, age: 0 };
    }));
  }

  function act(now) {
    if (now - played < 6) return void (play = requestAnimationFrame(act)); // больше 150 кадров глаз не различит
    const step = Math.min(.034, (now - played) / 1000);
    played = now;
    if (slide) slideOn(now);
    if (roll && roll.room !== roomOf(roll.drift.box)) dropBall(); // открыли другой чат
    // Первое сообщение переносит поле ввода вниз: его снег едет вместе с ним.
    if (source) {
      const { left, top } = area(source.box), dx = left - source.left, dy = top - source.top;
      if (dx || dy) for (const bit of bits) if (bit.own) Object.assign(bit, { x: bit.x + dx, y: bit.y + dy });
      Object.assign(source, { left, top });
    }
    const width = stage.clientWidth, height = stage.clientHeight, scale = Math.min(1.5, devicePixelRatio || 1);
    if (stage.width !== Math.round(width * scale) || stage.height !== Math.round(height * scale)) {
      stage.width = Math.round(width * scale);
      stage.height = Math.round(height * scale);
    }
    const context = stage.getContext("2d");
    context.setTransform(scale, 0, 0, scale, 0, 0);
    context.clearRect(0, 0, width, height);
    context.fillStyle = tint["snow-lump"];
    const landed = [], dust = [];
    bits = bits.filter(bit => {
      if (bit.wait > 0) {
        bit.wait -= step;
        return true;
      }
      bit.age += step;
      bit.vy += gravity * step * (bit.weight ?? 1);
      bit.x += bit.vx * step;
      bit.y += bit.vy * step;
      // За снежком тянется снежная пыль.
      if (bit.dusty) for (bit.path = (bit.path ?? 0) + Math.hypot(bit.vx, bit.vy) * step; bit.path > 6; bit.path -= 6) {
        const back = Math.random() * step;
        dust.push({ x: bit.x - bit.vx * back + Math.random() * 6 - 3, y: bit.y - bit.vy * back + Math.random() * 6 - 3, vx: bit.vx * .08 + Math.random() * 16 - 8, vy: Math.random() * 14 - 4,
          size: .5 + Math.random() * .9, weight: .05, wait: 0, life: .35 + Math.random() * .5, age: 0 });
      }
      if (bit.land && bit.age >= bit.life) {
        landed.push(bit);
        return false;
      }
      if (bit.age >= bit.life || bit.y > height + 12) return false;
      context.globalAlpha = bit.land ? 1 : Math.min(1, (bit.life - bit.age) / .22);
      context.beginPath();
      context.ellipse(bit.x, bit.y, bit.size, bit.size * (bit.flat ?? 1), bit.turn ?? 0, 0, 7);
      context.fill();
      return true;
    });
    bits.push(...dust);
    context.globalAlpha = 1;
    if (roll?.ball) {
      chase(roll.ball, step);
      paintBall(context, roll.ball);
    }
    balls = balls.filter(ball => fly(ball, step, height));
    for (const ball of balls) paintBall(context, ball);
    play = 0;
    for (const bit of landed) bit.land(bit);
    if (bits.length || slide || roll?.ball || balls.length) play = requestAnimationFrame(act);
    else {
      stage.hidden = true;
      source = null;
    }
  }

  // ---- Шар: снег сметают курсором, скатывают, поднимают и бросают ----
  // Координаты шара отсчитываются от верхнего левого угла поля, поэтому он едет вместе с ним.
  let roll = null, balls = [], sweep = null;
  const roomOf = box => box === home?.box ? activeId : paneAt(box)?.id;
  function fieldPoint(drift, event) {
    const field = area(drift.box), ratio = zoom();
    return { x: event.clientX / ratio - field.left, y: event.clientY / ratio - field.top, time: event.timeStamp, left: field.left };
  }
  function listen(drift) {
    const { grip } = drift;
    grip.addEventListener("pointerdown", event => press(drift, event));
    grip.addEventListener("pointermove", event => event.pointerId === roll?.id ? steer(event) : brush(drift, event));
    grip.addEventListener("pointerleave", event => {
      brush(drift, event);
      sweep = null;
    });
    grip.addEventListener("pointerup", event => { if (event.pointerId === roll?.id) letGo(event.timeStamp); });
    for (const type of ["pointercancel", "lostpointercapture"]) grip.addEventListener(type, event => { if (event.pointerId === roll?.id) dropBall(); });
    // Курсор и выделение в поле ввода остаются на месте.
    grip.addEventListener("mousedown", event => event.preventDefault());
  }

  function crumbs(drift, x, count, side, speed) {
    if (count < 1) return;
    const field = area(drift.box), y = field.top - Math.max(0, snowTop(drift, x) ?? 0);
    perform(Array.from({ length: Math.min(14, Math.round(count)) }, () => ({ x: field.left + x + Math.random() * 10 - 5, y: y - Math.random() * 5, vx: side * Math.min(460, 40 + speed * .4 * Math.random()) + Math.random() * 50 - 25,
      vy: -60 - Math.random() * 170, size: .8 + Math.random() * 1.5, wait: 0, life: .35 + Math.random() * .4, age: 0 })));
  }

  // Без нажатия: курсор задевает верхушку сугроба.
  function brush(drift, event) {
    if (event.pointerType === "touch" || event.buttons || roll || slide || !alive()) return void (sweep = null);
    const at = fieldPoint(drift, event);
    // Поле само сдвинулось под курсором, например при изменении окна: это не взмах.
    const from = sweep?.drift === drift && at.time - sweep.time < 120 && Math.abs(at.left - sweep.left) < .5 ? sweep : null;
    sweep = { drift, ...at };
    if (!from) return;
    // Курсор вышел из снега: считается только путь до кромки.
    const edge = Math.max(-snowLimit(at.x) - 5, Math.min(0, at.y)), part = at.y === edge || at.y === from.y ? 1 : Math.max(0, Math.min(1, (edge - from.y) / (at.y - from.y)));
    const x = from.x + (at.x - from.x) * part, speed = Math.abs(at.x - from.x) / Math.max(4, at.time - from.time) * 1000;
    const taken = snowBrush(drift.pile, from.x, x, brushShare(speed));
    if (taken < .5) return;
    draw(drift);
    crumbs(drift, x, taken / 16, Math.sign(at.x - from.x), speed);
  }

  function press(drift, event) {
    if (event.button !== 0 || !event.isPrimary || roll || grab || slide || !alive()) return;
    const from = fieldPoint(drift, event);
    drift.grip.setPointerCapture(event.pointerId);
    drift.grip.classList.add("is-held");
    sweep = null;
    roll = { drift, id: event.pointerId, room: roomOf(drift.box), from, at: from, last: from.x, trail: [from], lifted: false, ball: null };
  }
  function steer(event) {
    const { drift, from, trail } = roll, to = fieldPoint(drift, event);
    trail.push(to);
    while (trail.length > 2 && to.time - trail[0].time > 200) trail.shift();
    if (!roll.ball) {
      if (Math.abs(to.x - from.x) < 4) return;
      roll.ball = { drift, area: 0, r: 0, turn: 0, x: from.x, y: -Math.max(0, snowTop(drift, from.x) ?? 0), phase: "held", age: 0, bumps: Array.from({ length: 13 }, () => .95 + Math.random() * .1) };
      perform([]);
    }
    const { at } = roll, steps = Math.max(1, Math.ceil(Math.hypot(to.x - at.x, to.y - at.y) / 4));
    for (let i = 1; i <= steps && roll; i++) follow(at.x + (to.x - at.x) * i / steps, at.y + (to.y - at.y) * i / steps);
    if (roll) roll.at = to;
    draw(drift);
  }
  // Один короткий отрезок пути: шар катится по снегу или, если курсор ушёл вверх, отрывается от него.
  function follow(x, y) {
    const { drift, ball, from, last } = roll, top = snowTop(drift, x), base = Math.max(-from.y, top ?? 0);
    if (!roll.lifted) roll.lifted = ball.r > 2 && -y > base + 12;
    else if (top !== null && -y < base + 5) {
      Object.assign(roll, { lifted: false, last: x }); // опустили обратно: катим с этого места
      return;
    }
    roll.last = x;
    if (roll.lifted) return;
    if (top === null) return letGo(roll.trail[roll.trail.length - 1].time, true); // опоры больше нет
    const taken = snowScoop(drift.pile, last, x), kept = Math.min(taken, Math.PI * ballLimit ** 2 - ball.area);
    ball.area += kept;
    ball.r = ballRadius(ball.area);
    crumbs(drift, x, (taken - kept) / 80 + (taken && Math.random() < .3 ? 1 : 0), Math.sign(last - x), 160);
  }
  function endHold() {
    const { drift, id } = roll;
    roll = null;
    drift.grip.classList.remove("is-held");
    if (drift.grip.hasPointerCapture(id)) drift.grip.releasePointerCapture(id);
  }
  function letGo(time, overEdge = false) {
    const { drift, ball, lifted, trail, last } = roll, [vx, vy] = throwFlick(trail, time), slow = Math.hypot(vx, vy) < 140;
    endHold();
    if (!ball) return;
    if (ball.r < 3) return melt(ball, 1);
    Object.assign(ball, { phase: "fly", slow, vx: slow ? 0 : vx, vy: 0 });
    // Перевалил через край: дальше только вниз и наружу.
    if (overEdge) Object.assign(ball, { x: last, vx: last < 0 ? Math.min(vx, -90) : Math.max(vx, 90) });
    if (!overEdge && !slow) ball.vy = lifted ? vy : Math.min(vy, -Math.abs(vx) * .16);
    if (!overEdge && !lifted && slow) ball.phase = "settle";
    balls.push(ball);
    perform([]);
  }
  // Жест прерван: шар рассыпается там, где был, без броска.
  function dropBall() {
    if (!roll) return;
    const { ball } = roll;
    endHold();
    if (ball) melt(ball, 1);
  }
  // Снег из шара возвращается в тот же сугроб.
  function melt(ball, share) {
    const { drift } = ball;
    if (!ball.area || !drifts.has(drift.box)) return;
    snowDump(drift.pile, Math.max(0, Math.min(drift.width, ball.x)), ball.area * share, ball.r);
    draw(drift);
  }

  const restY = ball => -Math.max(-ball.drift.radius, snowTop(ball.drift, Math.max(0, Math.min(ball.drift.width, ball.x))) ?? 0) - ball.r;
  function chase(ball, step) {
    const soft = 1 - Math.exp(-step * 42), before = ball.x;
    ball.x += ((roll.lifted ? roll.at.x : roll.last) - ball.x) * soft;
    ball.y += ((roll.lifted ? roll.at.y : restY(ball)) - ball.y) * soft;
    if (!roll.lifted && ball.r > 1) ball.turn += (ball.x - before) / ball.r;
  }
  function fly(ball, step, height) {
    const { drift, r } = ball;
    if (!drifts.has(drift.box)) return false;
    if (ball.phase === "settle") {
      const before = ball.age / .28;
      ball.age = Math.min(.28, ball.age + step);
      melt(ball, ball.age / .28 - before);
      return ball.age < .28;
    }
    ball.vy += gravity * step;
    const to = { x: ball.x + ball.vx * step, y: ball.y + ball.vy * step };
    const hit = snowHit(x => snowTop(drift, x), { x: ball.x, y: ball.y + r }, { x: to.x, y: to.y + r });
    ball.turn += ball.vx * step / r;
    Object.assign(ball, to);
    if (!hit) return area(drift.box).top + ball.y - r < height + 12;
    Object.assign(ball, { x: hit.x, y: hit.y - r });
    const field = area(drift.box), hard = !ball.slow && Math.hypot(ball.vx, ball.vy) > 420;
    burst(field.left + hit.x, field.top + hit.y - 2, hard ? 12 + Math.round(r) : 5, hard ? 170 : 80);
    if (hard) melt(ball, 1);
    else Object.assign(ball, { phase: "settle", age: 0 });
    return !hard;
  }
  function paintBall(context, ball) {
    const { r, bumps } = ball, field = area(ball.drift.box);
    if (r < 1.5) return;
    context.save();
    let squash = 1, sink = 0;
    if (ball.phase === "settle") {
      // Сжимается и уходит в сугроб: ниже кромки поля шар не рисуется.
      const passed = ball.age / .28;
      context.beginPath();
      context.rect(0, 0, stage.clientWidth, field.top);
      context.clip();
      squash = 1 - .3 * Math.sin(Math.min(1, passed * 1.6) * Math.PI / 2);
      sink = r * (1 - squash) + r * 1.9 * passed ** 2;
    }
    context.translate(field.left + ball.x, field.top + ball.y + sink);
    context.scale(2 - squash, squash);
    context.rotate(ball.turn);
    const point = i => {
      const angle = i / bumps.length * Math.PI * 2, far = r * bumps[i % bumps.length];
      return [Math.cos(angle) * far, Math.sin(angle) * far];
    };
    context.beginPath();
    bumps.forEach((_, i) => {
      const [x, y] = point(i), [nextX, nextY] = point(i + 1);
      if (!i) context.moveTo((x + point(bumps.length - 1)[0]) / 2, (y + point(bumps.length - 1)[1]) / 2);
      context.quadraticCurveTo(x, y, (x + nextX) / 2, (y + nextY) / 2);
    });
    context.closePath();
    context.fill();
    context.strokeStyle = tint["snow-edge"];
    context.lineWidth = .8;
    context.stroke();
    // Две неровности показывают вращение.
    context.fillStyle = tint["snow-low"];
    for (const [x, y, size] of [[.45, -.3, .2], [-.4, .36, .15]]) {
      context.beginPath();
      context.ellipse(x * r, y * r, size * r, size * r * .7, .6, 0, 7);
      context.fill();
    }
    context.restore();
  }

  // Снежок летит на другой конец сугроба и остаётся там бугорком. На серию нажатий — серия снежков.
  let thrown = 0, lean = null;
  const canToss = () => alive() && home?.width && snowman.checkVisibility() && (!atHome() || manReady());
  function toss() {
    const now = performance.now(), wait = Math.max(0, thrown + 160 - now);
    if (!canToss() || wait > 900) return;
    thrown = now + wait;
    if (wait) setTimeout(pitch, wait);
    else pitch();
  }
  function pitch() {
    if (!canToss()) return;
    const man = area(snowman), field = area(home.box), middle = man.left + man.width / 2 - field.left;
    const left = middle > field.width / 2, room = left ? middle - 60 : field.width - middle - 60;
    if (room < 50) return;
    const reach = 60 + (.3 + Math.random() * .65) * (room - 24), x = left ? middle - reach : middle + reach;
    const side = left ? 1 : -1;
    const start = atHome();
    lean?.cancel();
    lean = atHome() // пиксели не поворачиваются, а сдвигаются на целую клетку
      ? snowman.animate([{ translate: "0 0", easing: "step-end" }, { translate: `${2 * side}px 0`, offset: .12, easing: "step-end" }, { translate: `${-4 * side}px 0`, offset: .5, easing: "step-end" }, { translate: `${-2 * side}px 0`, offset: .75, easing: "step-end" }, { translate: "0 0" }], { duration: 460 })
      : snowman.animate([{ rotate: "0deg" }, { rotate: `${9 * side}deg`, offset: .35 }, { rotate: `${-10 * side}deg`, offset: .55 }, { rotate: "0deg" }], { duration: 520, easing: "ease-in-out" });
    setTimeout(() => {
      if (!alive() || start !== atHome() || !snowman.checkVisibility()) return;
      // Стоит на карточке хода — снежок падает туда же, на её край.
      const onField = Math.abs(man.bottom - field.top) < 40, startX = left ? man.left + 5 : man.right - 5, startY = man.top + man.height * .42;
      const endX = field.left + x, endY = onField ? field.top - snowAt(home.pile, x) : man.bottom - 2;
      const time = .55 + reach / 1500, [vx, vy] = throwSpeed(endX - startX, endY - startY, time, gravity);
      perform([{ x: startX, y: startY, vx, vy, size: 5 + Math.random() * 1.3, dusty: true, wait: 0, life: time, age: 0, land() {
        burst(endX, endY, 13, 130);
        if (!onField || !home) return;
        snowLand(home.pile, x, 120);
        draw(home);
      } }]);
    }, 230);
  }

  // Сообщение ушло: от кнопки отправки по сугробу бежит волна, снег осыпается вниз и начинает копиться заново.
  function shed(box) {
    const drift = drifts.get(box);
    if (roll?.drift === drift) dropBall();
    if (!drift?.width || !alive() || slide) return;
    const field = area(box), begin = field.width - 24, lumps = [], waits = [];
    const target = drift.pile.map(height => Math.min(height, 1.6 + Math.random() * 1.6));
    drift.pile.forEach((height, i) => {
      const x = i * snowStep, wait = Math.abs(begin - x) / 1700 + Math.random() * .05, extra = height - target[i];
      waits.push(wait);
      if (extra < 1 || x > field.width) return;
      const pieces = 1 + Math.round(extra / 5);
      for (let n = 0; n < pieces; n++) {
        lumps.push({ own: true, x: field.left + x + Math.random() * 7 - 3.5, y: field.top - height * (.25 + Math.random() * .7), vx: Math.random() * 70 - 42, vy: -40 - Math.random() * 110,
          size: 1.6 + Math.random() * Math.min(4, .8 + extra * .3), flat: .62 + Math.random() * .34, turn: Math.random() * 3, weight: .8 + Math.random() * .35, wait, life: .75 + Math.random() * .6, age: 0 });
      }
    });
    slide = { drift, from: drift.pile.slice(), target, waits, start: performance.now(), end: Math.max(...waits) + .2 };
    source = { box, left: field.left, top: field.top };
    perform(lumps);
    if (drift === home) snowman.animate([{ transform: "none" }, { transform: "scale(1.08, .86)", offset: .2 }, { transform: "translateY(-16px) scale(.95, 1.06)", offset: .5 },
      { transform: "scale(1.06, .92)", offset: .8 }, { transform: "none" }], { duration: 560, easing: "ease-out" });
  }
  function slideOn(now) {
    const { drift, from, target, waits, start, end } = slide, passed = (now - start) / 1000;
    if (passed >= end) return finishSlide();
    for (let i = 0; i < Math.min(from.length, drift.pile.length); i++) {
      drift.pile[i] = from[i] + (target[i] - from[i]) * Math.max(0, Math.min(1, (passed - waits[i]) / .16));
    }
    draw(drift, now);
  }
  function finishSlide() {
    const { drift, target } = slide;
    slide = null;
    target.forEach((height, i) => { if (i < drift.pile.length) drift.pile[i] = height; });
    draw(drift);
  }

  // ---- Стартовый экран: персонаж Claude и пиксельный снеговик (рисунки и кадры в critter.js) ----
  const seat = document.querySelector("#composer .composer-companion.crab");
  let critter = null; // { paint, paintMan, scene, began, frame, hat, man, x, cell, slide, next, watch }
  const manReady = () => critter?.man === manRest;
  const restPose = () => ({ ...critterRest, hat: critter.hat });

  // Рисунок из одного контура на цвет. Меняются только контуры, узлы остаются на месте.
  function pixelImage(letters) {
    const paths = new Map([...letters].map(letter => [letter, shape("path", { class: "px-" + letter })]));
    return { nodes: [...paths.values()], paint(cells) {
      const next = pixelPaths(cells);
      for (const [letter, path] of paths) path.setAttribute("d", next[letter] ?? "");
    } };
  }
  function castCritter() {
    const figure = pixelImage("lodkabcswgi"), man = pixelImage("hwbxykn");
    const hold = shape("path", { class: "critter-hold", fill: "transparent" });
    const image = shape("svg", { class: "critter", viewBox: "0 -11 20 11", "aria-hidden": "true" }, hold, ...figure.nodes);
    snowman.append(shape("svg", { class: "snowman-pixels", viewBox: "0 -23 16 23" }, ...man.nodes));
    seat.append(image);
    critter = { image, hold, paint: figure.paint, paintMan: man.paint, scene: null, began: 0, frame: -1, hat: false, man: null, pose: critterRest, x: 0, cell: 2, slide: 0, next: 0, seen: 0, watch: null };
    resetScene();
  }
  function resetScene() {
    if (!critter) return;
    Object.assign(critter, { scene: null, hat: false, slide: 0, watch: null, next: 0 });
    showMan(manRest);
    showPose(critterRest);
  }
  function showMan(man) {
    if (critter.man === man) return;
    critter.man = man;
    critter.paintMan(manCells(man));
    if (home) draw(home);
  }
  function showPose(pose) {
    // У края поля персонаж не выезжает за него.
    const half = critter.cell * 10, room = home?.width ? [-Math.floor((critter.x - half - 4) / critter.cell), Math.floor((home.width - critter.x - half - 4) / critter.cell)] : [0, 0];
    critter.pose = { ...pose, x: Math.max(Math.min(0, room[0]), Math.min(Math.max(0, room[1]), pose.x)) };
    critter.paint(critterCells(critter.pose));
    // Взяться можно за всю фигуру, а не только за закрашенные клетки: на ходу в них не попасть.
    critter.hold.setAttribute("d", `M${critter.pose.x + 1} ${-critter.pose.y}h18v${pose.hat ? -17 : -11}h-18z`);
    liftCritter();
  }
  // Где персонаж стоит на самом деле: его могли перенести.
  function seatCritter() {
    if (!critter || !seat.offsetWidth) return;
    critter.cell = seat.offsetWidth / 20;
    critter.x = seat.offsetParent.offsetLeft + seat.offsetLeft + seat.offsetWidth / 2 + Number(seat.dataset.offset || 0);
  }
  function liftCritter() {
    if (!critter || !home?.width) return;
    // Ступни стоят на самой высокой точке под ними, иначе коньки тонут в бугорке.
    const x = critter.x + critter.pose.x * critter.cell, under = [-10, 0, 10].map(foot => snowTop(home, Math.max(0, Math.min(home.width, x + foot))));
    seat.style.setProperty("--critter-lift", Math.round(Math.max(...under)) - 1 + "px");
  }

  function startScene(name, now) {
    critter.slide = critter.pose.x; // к началу сцены персонаж быстро возвращается на место
    Object.assign(critter, { scene: name, began: now, frame: -1, watch: null });
    runScene(now);
  }
  function runScene(now) {
    // Нажатие берёт время позже, чем начался кадр окна, поэтому первый кадр сцены может прийти «из прошлого».
    const frames = critterScenes[critter.scene], frame = Math.max(0, Math.min(frames.length - 1, Math.floor((now - critter.began) / sceneFrame)));
    if (frame === critter.frame) return;
    while (critter.frame < frame) {
      const { man, puff } = frames[++critter.frame];
      if (man) showMan(man);
      if (puff) scenePuff(puff);
      critter.slide = Math.sign(critter.slide) * Math.max(0, Math.abs(critter.slide) - 3);
    }
    const { pose } = frames[frame];
    showPose({ ...pose, x: pose.x + critter.slide });
    if (frame === frames.length - 1) endScene(now);
  }
  // Сцена закончилась или её прервали: шапка и снеговик остаются такими, какими должны быть в конце.
  function endScene(now) {
    if (critter.scene === "hop" || critter.scene === "build") {
      critter.hat = critter.scene === "hop";
      showMan(critter.hat ? manGone : manRest);
    }
    Object.assign(critter, { scene: null, next: now + 3000 + Math.random() * 3000 });
  }
  function scenePuff(name) {
    if (name === "feet") {
      const box = area(seat);
      return burst(box.left + box.width / 2 + critter.pose.x * critter.cell, box.bottom - 2, 6, 70);
    }
    const box = area(snowman), middle = box.left + box.width / 2;
    if (name !== "man") return burst(middle, box.bottom - { low: 4, mid: 18, top: 30 }[name], name === "low" ? 4 : 6, name === "low" ? 70 : 90);
    for (const [height, count] of [[.25, 8], [.55, 11], [.85, 13]]) burst(middle, box.top + box.height * height, count, 110);
    snowLand(home.pile, home.gap[0] + box.width / 2, 110);
    draw(home);
  }

  // Шар, за которым персонаж следит: тот, что в руке, или последний брошенный.
  function watchBall(now) {
    const ball = [roll?.ball, ...balls].find(item => item?.drift === home && item.r > 3), x = critter.x + critter.pose.x * critter.cell, away = ball ? ball.x - x : Infinity;
    if (Math.abs(away) > 260) return false;
    critter.watch ??= { since: now, side: 0 };
    const { watch } = critter;
    if (Math.abs(away) > 4 || !watch.side) watch.side = Math.sign(away) || 1;
    const low = ball.y + ball.r > -snowLimit(x) - 12, close = low && Math.abs(away) < ball.r + critter.cell * 10 + 6;
    const look = { side: watch.side, frames: Math.floor((now - watch.since) / sceneFrame), close }, key = [look.side, Math.min(3, look.frames), close].join();
    if (watch.key !== key) showPose(critterWatch({ ...restPose(), x: critter.pose.x }, look));
    watch.key = key;
    return true;
  }

  function tickScene(now) {
    if (!critter || !seat.offsetWidth) return;
    // Пока открыты настройки или окно скрыто, сцена стоит и продолжается с того же кадра.
    if (now - critter.seen > 300) critter.began += now - critter.seen;
    critter.seen = now;
    if (seat.classList.contains("dragging")) {
      const { pose } = critterScenes.held[Math.floor(now / 180) % 2];
      endScene(now);
      return showPose({ ...pose, hat: critter.hat });
    }
    const busy = critter.scene === "hop" || critter.scene === "build";
    if (!busy && watchBall(now)) {
      critter.scene = null;
      return;
    }
    if (critter.watch || !critter.scene && critter.pose.legs === "tuck") {
      critter.watch = null;
      critter.next = now + 900;
      showPose({ ...restPose(), x: critter.pose.x });
    }
    if (critter.scene) return runScene(now);
    if (!critter.next) critter.next = now + 1500 + Math.random() * 2000;
    if (critter.hat && now > critter.next - 2600) return startScene("skate", now);
    if (now < critter.next) return;
    // Похлопать снеговика можно, только если он рядом.
    const near = home.gap && Math.abs(home.gap[1] - critter.x + critter.cell * 10) < 10, luck = Math.random();
    startScene(luck < .3 ? "blink" : near && luck < .55 ? "pat" : "shift", now);
  }

  // Короткое нажатие на персонажа (home.js): надеть шапку или собрать снеговика заново.
  function meet() {
    if (!critter || !atHome() || !alive() || critter.scene === "hop" || critter.scene === "build") return;
    startScene(critter.hat ? "build" : "hop", performance.now());
  }
  // Персонажа перенесли на новое место.
  function moved() {
    if (!critter) return;
    seatCritter();
    showPose({ ...restPose(), x: 0 });
  }

  // ---- Включение и выключение ----
  // Карточка с переключателем: настройки закрывают чат, поэтому итог виден прямо на ней.
  function dress(card) {
    if (sample && drifts.has(sample)) {
      resized.unobserve(sample);
      drifts.delete(sample);
    }
    sample = card;
    if (!snowman || !card) return;
    const drift = cover(card, false);
    drift.pile = drift.pile.map((_, i) => snowLimit(i * snowStep) * .75);
    draw(drift);
    card.append(build());
  }

  function turnOn() {
    snowman = build();
    snowman.addEventListener("pointerdown", hold);
    snowman.addEventListener("pointermove", carry);
    for (const type of ["pointerup", "pointercancel", "lostpointercapture"]) snowman.addEventListener(type, release);
    // Нажатие на снеговика не забирает курсор из поля ввода.
    snowman.addEventListener("mousedown", event => event.preventDefault());
    for (const root of document.querySelectorAll("#chat-panes > .conversation")) {
      const canvas = document.createElement("canvas"), box = root.querySelector(".composer");
      canvas.className = "snowfall";
      canvas.setAttribute("aria-hidden", "true");
      root.prepend(canvas);
      panes.set(canvas, { canvas, flakes: [], drift: box && cover(box), idle: root.getElementsByClassName("home-idle") });
      resized.observe(canvas);
    }
    const composer = document.querySelector("#composer");
    composer.closest(".composer-area").before(snowman);
    home = drifts.get(composer);
    blink = nextThrow = 0;
    castCritter();
    seatCritter();
    draw(home);
    dress(sample?.isConnected ? sample : null);
    sync();
  }

  function turnOff() {
    resized.disconnect();
    slide = grab = null;
    clearBits();
    for (const canvas of panes.keys()) canvas.remove();
    for (const { path, grip } of drifts.values()) for (const part of [path, grip]) part?.closest("svg").remove();
    critter.image.remove();
    seat.style.removeProperty("--critter-lift");
    critter = sweep = null;
    for (const extra of [snowman, stage, sample?.querySelector(".snowman")]) extra?.remove();
    snowman = home = stage = null;
    panes.clear();
    drifts.clear();
    sync();
  }

  function apply() {
    const wanted = root.hasAttribute("data-holiday");
    if (wanted !== Boolean(snowman)) wanted ? turnOn() : turnOff();
  }

  new MutationObserver(apply).observe(root, { attributes: true, attributeFilter: ["data-holiday"] });
  // Скругление поля и цвет снега зависят от дизайна и темы.
  new MutationObserver(() => {
    if (!snowman) return;
    for (const drift of drifts.values()) settle(drift);
    sync();
  }).observe(root, { attributes: true, attributeFilter: ["data-design", "data-mode", "data-animations"] });
  new MutationObserver(records => {
    if (snowman && records.some(record => record.target.tagName === "DIALOG")) sync();
  }).observe(document.body, { subtree: true, attributes: true, attributeFilter: ["open"] });
  // Стартовый экран сменился перепиской или наоборот: у снеговика другой рисунок и место, сцена начинается сначала.
  let wasHome = atHome();
  new MutationObserver(() => {
    if (wasHome === atHome()) return;
    wasHome = atHome();
    if (!snowman) return;
    dropBall();
    bits = bits.filter(bit => bit.own); // снежок стартового экрана не летит над перепиской
    resetScene();
    seatCritter();
    draw(home);
  }).observe($("feed"), { childList: true });
  document.addEventListener("keydown", () => { typed = performance.now(); }, true);
  let under = covered();
  new MutationObserver(() => {
    if (under === covered()) return;
    under = covered();
    if (snowman) sync();
  }).observe(document.body, { attributes: true, attributeFilter: ["class"] });
  document.addEventListener("visibilitychange", sync);
  reduced.addEventListener("change", sync);
  apply();
  return { shed, dress, meet, moved };
})();
