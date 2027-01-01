"use strict";
// «Штаб»: одна комната на три зоны, расстановка агентов и картинки.
//
// Комната, персонажи и кот — рендеры лепных фигур из desktop/ui/shtab/*.webp. Сцены лежат в desktop/shtab-art, числа
// между метками «рендер» вписывает build.py: менять их можно только вместе с картинками.
// Пол общий и меряется в клетках: x растёт вправо-вниз, y вправо-вверх, z вверх, середина комнаты — ноль.
// Слева Dot, в дальнем углу компьютер, справа Duet, впереди общий ковёр. Движение и рисование — в shtab-live.js.
(function (global) {
  const ROOM_IDS = ["dot", "pc", "duet"];
  const LIMIT = 15;
  // <рендер> Камера, предметы переднего плана [x, y, слева, сверху, ширина], экраны и окна тремя углами, огоньки, лица.
  const GEO = {"o":[0.5,0.58662],"dx":0.0249,"dy":0.01808,"dz":0.03937,"span":28.4,"ratio":0.75};
  const FUR = [[-8.5,0.0,27.25,32.111,3.208],[-7.64,0.0,29.292,35.0,3.208],[-6.78,0.0,31.458,38.278,3.25],[-5.92,0.0,33.667,41.5,3.167],[-5.06,0.0,35.792,44.778,3.208],[0.0,8.5,69.583,32.167,3.208],[0.0,7.64,67.458,34.944,3.167],[0.0,6.78,65.375,38.222,3.125],[0.0,5.92,63.083,41.5,3.333],[0.0,5.06,61.042,44.778,3.167],[-4.9,5.55,48.333,32.833,5.708],[-7.5,2.15,33.833,36.389,6.625],[-3.1,-7.2,19.917,60.111,9.208],[-1.35,-4.9,31.125,55.167,7.458],[2.4,5.6,66.958,46.611,5.167],[4.75,5.6,72.792,50.833,5.208],[7.6,4.55,76.375,59.611,7.75],[7.7,1.75,69.792,64.0,7.583],[8.45,3.2,77.042,49.556,3.958],[6.1,3.1,70.625,58.833,4.542],[4.3,-4.4,46.083,68.556,7.333],[1.75,-6.3,35.542,68.5,6.25],[6.9,-2.4,58.083,70.667,5.708],[1.9,-2.2,46.375,61.611,5.75],[8.2,-1.35,62.875,64.0,8.333],[7.5,-7.3,46.667,80.944,7.708],[0.95,-8.1,29.25,66.722,6.792]];
  const QUADS = {"main":[[0.54728,0.19238],[0.60579,0.23487],[0.54519,0.24892]],"side":[[0.62122,0.24817],[0.64359,0.27268],[0.61902,0.29836]],"names_pc":[[0.62076,0.17037],[0.69296,0.22281],[0.62076,0.21959]],"win_pc":[[0.36904,0.18428],[0.43178,0.13872],[0.36904,0.27169]],"win_dot":[[0.13126,0.34908],[0.17657,0.31617],[0.13126,0.42074]],"names_dot":[[0.06179,0.4009],[0.11906,0.35932],[0.06179,0.45012]],"dot":[[0.09588,0.46293],[0.13945,0.43129],[0.09752,0.50736]],"duet1":[[0.73734,0.34365],[0.78095,0.36955],[0.7358,0.39021]],"duet2":[[0.79613,0.38057],[0.83179,0.41224],[0.79425,0.42689]],"names_duet":[[0.77263,0.28854],[0.84733,0.34278],[0.77263,0.33382]],"win_duet":[[0.88505,0.36486],[0.92414,0.39325],[0.88505,0.46408]]};
  const MARKS = {"mug":[[0.50622,0.25015],[0.16512,0.47836],[0.77014,0.44141],[0.78085,0.44377],[0.72284,0.59248],[0.73778,0.59428],[0.48133,0.69837],[0.5112,0.70379],[0.66507,0.68767],[0.64441,0.68821],[0.65686,0.69906]],"led":[[0.25923,0.47412],[0.26421,0.4705],[0.26919,0.46689],[0.25923,0.45364],[0.26421,0.45003],[0.26919,0.44641],[0.25923,0.43317],[0.26421,0.42955],[0.26919,0.42594],[0.25923,0.41269],[0.26421,0.40908],[0.26919,0.40546],[0.2194,0.50305],[0.22438,0.49943],[0.22936,0.49582],[0.2194,0.48257],[0.22438,0.47896],[0.22936,0.47534],[0.2194,0.4621],[0.22438,0.45848],[0.22936,0.45487],[0.2194,0.44162],[0.22438,0.43801],[0.22936,0.43439]],"bulb":[[0.49029,0.07921],[0.47834,0.09105],[0.46639,0.10063],[0.45444,0.10794],[0.44249,0.11298],[0.42804,0.12335],[0.41111,0.13905],[0.39418,0.15247],[0.37725,0.16363],[0.36032,0.17253],[0.34538,0.18357],[0.33244,0.19677],[0.31949,0.2077],[0.30654,0.21636],[0.29359,0.22276],[0.73952,0.24495],[0.75296,0.25796],[0.76641,0.2687],[0.77985,0.27717],[0.7933,0.28338],[0.80674,0.29314],[0.82019,0.30646],[0.83363,0.31752],[0.84708,0.32631],[0.86052,0.33282],[0.87472,0.34341],[0.88966,0.35805],[0.90459,0.37043],[0.91953,0.38053],[0.93447,0.38837]]};
  const FACES = {"dot":[[31.818,48.69,36.364,21.759]],"duet":[[23.818,46.283,22.546,17.707],[54.0,49.429,22.545,17.706]],"chat":[[33.273,50.993,33.454,20.032]]};
  // </рендер>
  /** Зоны: floor — где стоят и гуляют, view — что видно вблизи (в долях картинки), plate — где висит табличка. */
  const ZONES = {
    dot: {floor: [-6.9, -8.5, -0.5, -0.8], view: [0.02, 0.19, 0.5, 0.59], plate: [0.17, 0.815]},
    pc: {floor: [-6.9, 0.7, -0.6, 6.3], view: [0.25, 0.03, 0.5, 0.59], plate: [0.5, 0]},
    duet: {floor: [0.6, 0.5, 6.6, 6.5], view: [0.48, 0.19, 0.5, 0.59], plate: [0.83, 0.815]}
  };
  const COMMONS = [0.9, -8.3, 8, -0.9];
  /** Места, где агент ждёт ответа или спит. Для толпы их считает crowdHomes. */
  const HOME = {
    dot: [[-4.4, -3.9], [-1.2, -1.6], [-1.6, -7.9]],
    pc: [[-3.7, 2.9], [-1, 5.2], [-6.2, 1]],
    duet: [[3.4, 2.6], [0.9, 1], [5.95, 4.5]]
  };
  /** Мебель на полу: [x0, y0, x1, y1]. Её обходят и агенты, и кот. */
  const OBSTACLES = [
    [-9, -0.45, -4.6, 0.45], [-0.45, 4.6, 0.45, 9],
    [-7.5, 6.8, -1.6, 9], [-5.6, 4.9, -4.2, 6.4], [-9, 2.1, -7.7, 7.7], [-8.4, 1.3, -6.6, 3],
    [-9, -4.4, -7.4, -1.15], [-9, -8.9, -6.95, -5.2], [-4.2, -7.9, -2, -6.4], [-1.8, -5.35, -0.9, -4.45],
    [0.8, 6.9, 6.3, 9], [6.1, 7.7, 8.7, 9], [1.75, 4.95, 3.05, 6.35], [4.1, 4.95, 5.4, 6.35], [6.85, 3.8, 8.35, 5.3], [6.95, 1, 8.45, 2.5], [8.1, 2.85, 8.8, 3.55], [5.65, 2.65, 6.55, 3.55],
    [3.5, -5.2, 5.1, -3.6], [1.1, -6.95, 2.4, -5.65], [6.25, -3.05, 7.55, -1.75], [1.3, -2.8, 2.5, -1.6], [7.4, -2.4, 9, -0.3], [6.65, -8.15, 8.35, -6.45], [0.5, -8.55, 1.4, -7.65]
  ];
  const STATUS_RANK = {waiting: 0, working: 1, idle: 2, stale: 3, disconnected: 4};
  const TERMINAL = new Set(["stale", "disconnected"]);
  // Облик Dot и Duet человек выбирает в карточке, облик чата считается по id. Новый облик — это пара картинок
  // w-имя.webp (спереди) и w2-имя.webp (шаги 6×3) и строка здесь.
  const LOOKS = {dot: Array.from({length: 10}, (_, i) => "dot" + (i + 1)), duet: Array.from({length: 5}, (_, i) => "duet" + (i + 1)), chat: ["key1", "key2", "key3", "key4", "key5"]};

  const image = name => "shtab/" + name + ".webp";
  const cssUrl = name => "url(\"" + image(name) + "\")";
  const roomImage = theme => image("room" + (theme === "day" ? "-day" : "-night"));
  const furImage = (index, theme) => image("f-" + index + (theme === "day" ? "-day" : "-night"));
  const catImage = () => image("cat");

  const timeOf = agent => {
    const value = Date.parse(agent && (agent.updated_at || agent.last_opened_at) || "");
    return Number.isFinite(value) ? value : 0;
  };
  /** Кого показать в комнате: сначала ждущих и работающих, остальных — числом. */
  function selectVisible(agents, limit) {
    const list = Array.from(agents || []).filter(agent => agent && agent.id != null);
    list.sort((a, b) => {
      const rank = (STATUS_RANK[a.status] ?? 9) - (STATUS_RANK[b.status] ?? 9);
      if (rank !== 0) return rank;
      const time = timeOf(b) - timeOf(a);
      if (time !== 0) return time;
      return String(a.name || a.id).localeCompare(String(b.name || b.id), "ru");
    });
    const max = Math.max(1, limit == null ? LIMIT : limit);
    return {visible: list.slice(0, max), hidden: list.slice(max), all: list};
  }

  /** Клетка пола → место на картинке в процентах её ширины и высоты. */
  const project = (x, y, z) => [(GEO.o[0] + (x + y) * GEO.dx) * 100, (GEO.o[1] + (x - y) * GEO.dy - (z || 0) * GEO.dz) * 100];
  const depth = (x, y) => Math.round((x - y) * 8) + 150;
  const blocked = (x, y, gap) => OBSTACLES.some(o => x > o[0] - gap && x < o[2] + gap && y > o[1] - gap && y < o[3] + gap);
  /** Рост персонажа. Комната общая, поэтому он один на всех: считаем по самой людной зоне. */
  const sizeFor = count => count <= 3 ? 1.5 : count === 4 ? 1.36 : count <= 8 ? 1.18 : 0.94;
  const widthFor = count => 2.75 * sizeFor(count) / GEO.span * 100;

  const crowds = {};
  /** Места для толпы: каждый следующий встаёт в свободную клетку, самую далёкую на экране от уже занятых. */
  function crowdHomes(roomId) {
    if (crowds[roomId]) return crowds[roomId];
    const cells = [], screen = (x, y) => [(x + y) * GEO.dx * 100, (x - y) * GEO.dy * 100 * GEO.ratio], [x0, y0, x1, y1] = ZONES[roomId].floor;
    for (let y = y1; y >= y0; y -= 0.3) for (let x = x0; x <= x1; x += 0.3) if (!blocked(x, y, 0.34)) cells.push([+x.toFixed(2), +y.toFixed(2)]);
    const taken = [HOME[roomId][0]];
    const near = cells.map(() => Infinity);
    while (taken.length < LIMIT) {
      const [px, py] = screen(...taken[taken.length - 1]);
      let best = 0;
      cells.forEach((cell, i) => {
        const [x, y] = screen(...cell);
        near[i] = Math.min(near[i], Math.hypot(x - px, y - py));
        if (near[i] > near[best]) best = i;
      });
      taken.push(cells[best]);
    }
    return crowds[roomId] = taken;
  }
  const homesFor = (roomId, count) => count <= HOME[roomId].length ? HOME[roomId] : crowdHomes(roomId);
  /** Кто где стоит в покое. previous (id → номер места) держит агента на своём месте между снимками. */
  function layoutAgents(roomId, agents, limit, previous, most) {
    const id = ROOM_IDS.includes(roomId) ? roomId : "pc";
    const {visible, hidden} = selectVisible(agents, limit == null ? LIMIT : limit);
    const count = visible.length, homes = homesFor(id, count), used = new Set(), places = new Map();
    const same = previous && previous.homes === homes ? previous.places : null;
    if (same) for (const agent of visible) {
      const place = same.get(agent.id);
      if (place != null && !used.has(place)) { places.set(agent.id, place); used.add(place); }
    }
    let next = 0;
    const placed = visible.map((agent, index) => {
      if (!places.has(agent.id)) {
        while (used.has(next)) next++;
        used.add(next);
        places.set(agent.id, next);
      }
      const home = homes[places.get(agent.id) % homes.length], [left, top] = project(home[0], home[1], 0);
      return {agent, index, home, left, top, width: widthFor(Math.max(count, most || 0)), z: depth(home[0], home[1])};
    });
    return {placed, hidden, room: id, count, homes, places};
  }

  function hash(text) {
    let value = 2166136261;
    const input = String(text == null ? "" : text);
    for (let i = 0; i < input.length; i++) { value ^= input.charCodeAt(i); value = Math.imul(value, 16777619); }
    return value >>> 0;
  }
  function lookOf(kind, id, pick) {
    const list = LOOKS[kind] || LOOKS.chat;
    if (kind === "dot" || kind === "duet" || pick != null) return list[(Number(pick) || 0) % list.length];
    return list[hash(id) % list.length];
  }

  const GREETINGS = [{from: 5, to: 12, key: "sky-utro"}, {from: 12, to: 18, key: "sky-den"}, {from: 18, to: 23, key: "sky-vecher"}, {from: 23, to: 29, key: "sky-noch"}];
  function greetingFor(date) {
    const day = date instanceof Date ? date : new Date(date == null ? Date.now() : date);
    const hour = Number.isFinite(day.getHours()) ? day.getHours() : 0;
    const shifted = hour < 5 ? hour + 24 : hour;
    const found = GREETINGS.find(item => shifted >= item.from && shifted < item.to);
    return {key: found ? found.key : "sky-noch", hour};
  }
  function applySkyArt(el, key) {
    if (el) el.style.backgroundImage = cssUrl(GREETINGS.some(item => item.key === key) ? key : "sky-noch");
  }

  // ---------- Лица ----------
  const NS = "http://www.w3.org/2000/svg";
  function svg(tag, attrs, children) {
    const el = global.document.createElementNS(NS, tag);
    for (const key of Object.keys(attrs || {})) el.setAttribute(key, String(attrs[key]));
    for (const child of children || []) el.appendChild(child);
    return el;
  }
  const line = (d, color, width) => svg("path", {d, fill: "none", stroke: color, "stroke-width": width, "stroke-linecap": "round"});
  const INK = "#2f211b", BLUSH = "#d9745a";
  /** Выражения: work, wait, idle, happy, quiet, off, open, shut, talk. У глаз класс shtab-eyes: их двигает и закрывает сцена. */
  function faceNodes(kind, mood) {
    const two = kind === "duet", mid = two ? 32 : 42, gap = two ? 12.9 : 15.5, side = two ? 23 : 26, k = two ? 0.92 : 1;
    const closed = mood === "happy" || mood === "shut" || mood === "quiet" || mood === "off";
    const eye = x => mood === "happy" ? line("M" + (x - 6) + " 26q6-9 12 0", INK, 3.4)
      : closed ? line("M" + (x - 6) + " 24q6 " + (mood === "off" ? 0 : 5) + " 12 0", INK, 3.2)
        : svg("g", {}, [svg("ellipse", {cx: x, cy: 23, rx: 5.7 * k, ry: 8.7 * k, fill: INK}), svg("circle", {cx: x - 1.8, cy: 19.4, r: 2.1 * k, fill: "#fff8ea"})]);
    const brow = (x, d) => line("M" + (x - 5) + " " + (mood === "wait" ? 9 : 11 - d * 1.5) + "q5 " + (mood === "wait" ? -4 : 0) + " 10 " + (mood === "wait" ? 0 : d * 3), INK, 2.6);
    const mouth = mood === "wait" ? svg("ellipse", {cx: mid, cy: 38.5, rx: 3.4, ry: 4, fill: INK})
      : mood === "talk" ? svg("path", {d: "M" + (mid - 6) + " 35.5h12q-.6 7.5-6 7.5t-6-7.5z", fill: "#8c3b28"})
        : mood === "work" || mood === "off" || mood === "quiet" ? line("M" + (mid - 3.5) + " 38h7", INK, 2.6)
          : line("M" + (mid - 5.5) + " 36.5q5.5 5.5 11 0", INK, 2.8);
    const cheek = x => svg("ellipse", {cx: x, cy: 35.5, rx: 6.4 * k, ry: 4.2 * k, fill: BLUSH, opacity: mood === "off" ? 0.25 : 0.55});
    return FACES[kind === "dot" || two ? kind : "chat"].map(([left, top, width, height]) => {
      const el = svg("svg", {class: "shtab-face", viewBox: "0 0 " + mid * 2 + " 55", preserveAspectRatio: "none", "aria-hidden": "true"}, [
        cheek(mid - side), cheek(mid + side), svg("g", {class: "shtab-eyes"}, [eye(mid - gap), eye(mid + gap)]),
        ...(mood === "work" || mood === "wait" ? [brow(mid - gap, 1), brow(mid + gap, -1)] : []), mouth
      ]);
      el.style.left = left + "%"; el.style.top = top + "%"; el.style.width = width + "%"; el.style.height = height + "%";
      return el;
    });
  }
  // Состояние из ядра неизменно. Неизвестный статус облака влияет только на выбор позы.
  const activityOf = (kind, status) => (kind === "dot" || kind === "duet") && status === "disconnected" ? "idle" : status;
  const moodOf = status => status === "waiting" ? "wait" : status === "working" ? "work" : status === "idle" ? "idle" : status === "stale" ? "quiet" : "off";
  /** Персонаж для строк, вопросов и карточки. */
  function applyCharacterArt(el, kind, id, status, pick) {
    if (!el) return;
    status = activityOf(kind, status);
    const look = lookOf(kind, id, pick), body = global.document.createElement("span");
    body.className = "shtab-mug";
    body.style.backgroundImage = cssUrl("w-" + look);
    for (const face of faceNodes(kind, moodOf(status))) body.appendChild(face);
    el.replaceChildren(body);
    el.dataset.character = look;
    el.classList.toggle("shtab-asleep", TERMINAL.has(status));
  }

  const roomsApi = {
    ROOM_IDS, LIMIT, ZONES, COMMONS, GEO, FUR, QUADS, MARKS, HOME, OBSTACLES, LOOKS,
    selectVisible, layoutAgents, project, depth, blocked, sizeFor, widthFor, lookOf, greetingFor, moodOf, activityOf,
    image, cssUrl, roomImage, furImage, catImage, svg, faceNodes, applyCharacterArt, applySkyArt, isTerminal: status => TERMINAL.has(status)
  };
  global.shtabRooms = roomsApi;
  if (typeof module !== "undefined" && module.exports) module.exports = roomsApi;
})(typeof window !== "undefined" ? window : globalThis);
