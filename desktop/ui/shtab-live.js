"use strict";
// «Штаб»: живая сцена — одна комната на три зоны, агенты за делом, кот, окна, экраны и фон.
//
// Занятие следует за настоящим статусом: «Нужен ответ» стоит на месте лицом к вам, «Работает» ходит к столу и по делу,
// «Свободен» и облака с неизвестным статусом отдыхают, давно молчащие спят. Какое именно дело выбрал агент — игра, поэтому словами она не подписана:
// в подписях только статус и строка из снимка. Погоды Mecode не знает, она нарисована и так и названа.
//
// Сцена живёт дольше снимка: update() правит узлы на месте. Такт один на всё окно и стоит, когда сцену не видно.
(function (global) {
  const R = global.shtabRooms || (typeof require === "function" ? require("./shtab-rooms.js") : null);
  function tr(text, ...values) {
    if (typeof global.tr === "function") return global.tr(text, ...values);
    if (Array.isArray(text)) text = text.reduce((all, part, i) => all + (i ? "{" + (i - 1) + "}" : "") + part, "");
    return String(text).replace(/\{(\d+)\}/g, (hole, i) => i < values.length ? values[i] : hole);
  }
  const {GEO, QUADS, MARKS, ZONES, COMMONS, project, depth, blocked} = R;
  const sin = Math.sin, clamp = (v, a = 0, b = 1) => Math.max(a, Math.min(b, v));
  const rn = seed => { const v = sin(seed * 127.1) * 43758.5; return v - Math.floor(v); };
  const between = (a, b) => a + Math.random() * (b - a), pick = list => list[Math.floor(Math.random() * list.length)];
  const ease = k => k < 0.5 ? 2 * k * k : 1 - (2 - 2 * k) ** 2 / 2;
  const wobble = (t, s) => sin(t * 1.7 + s) * 0.5 + sin(t * 0.9 + s * 2) * 0.5;

  // ---------- Небо в окне ----------
  const WEATHER = ["clear", "clouds", "snow", "rain", "fog", "storm", "wind", "fire"];
  const CALM = ["clear", "clouds", "snow", "rain", "fog"];
  const WEATHER_SECONDS = 180;
  function weatherName(id) {
    switch (id) {
      case "clouds": return tr("облачно");
      case "snow": return tr("снег");
      case "rain": return tr("дождь");
      case "fog": return tr("туман");
      case "storm": return tr("гроза");
      case "wind": return tr("ветер");
      case "fire": return tr("салют");
      default: return tr("ясно");
    }
  }
  const rgb = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16));
  const mix = (a, b, k) => a.map((v, i) => v + (b[i] - v) * k);
  const css = (color, alpha = 1) => "rgba(" + color.map(Math.round).join() + "," + alpha + ")";
  const WHITE = [255, 255, 255];
  const SKY = [[0, "#0b1026", "#1a1a3c", "#3b2843"], [5, "#151a3a", "#3a2c55", "#7a4458"], [6.8, "#46538a", "#d5806f", "#ffcf94"], [9, "#5d9fce", "#a9d4e2", "#f3ead0"], [14, "#4f9bd0", "#9fd0e6", "#e2efe6"], [17, "#5c7fae", "#e2a77c", "#ffd699"], [18.8, "#34204a", "#c04a2f", "#ffab54"], [20.3, "#17163a", "#5d2c4c", "#c4583c"], [22, "#0c1128", "#1d1b3e", "#46294a"], [24, "#0b1026", "#1a1a3c", "#3b2843"]].map(([h, ...c]) => [h, ...c.map(rgb)]);
  function skyAt(hour) {
    for (let i = 1; i < SKY.length; i++) if (hour <= SKY[i][0]) {
      const a = SKY[i - 1], b = SKY[i], k = (hour - a[0]) / (b[0] - a[0]);
      return [1, 2, 3].map(j => mix(a[j], b[j], k));
    }
    return SKY[0].slice(1);
  }
  const lightAt = hour => clamp(Math.min((hour - 5.2) / 2.6, (20.4 - hour) / 2.6));
  const towns = {};
  function town(seed, W, H) {
    return towns[seed] ??= [[0.55, 0.1], [0.65, 0.12], [0.76, 0.1]].map(([low, vary], k) => {
      const out = [];
      for (let x = -6, i = 0; x < W; i++) {
        const n = seed * 97 + k * 31 + i, w = W * (0.055 + rn(n) * 0.07), y = H * (low + rn(n + 0.5) * vary), lights = [], s = w / (w > W * 0.09 ? 6 : 5);
        for (let a = 1; a * s < w - s * 0.4; a++) for (let b = 0; y + s * (0.9 + b * 1.6) < H; b++) lights.push([x + a * s - s * 0.25, y + s * (0.8 + b * 1.6), s * 0.5, s * 0.75, rn(n * 3.3 + a * 7.7 + b * 13.1)]);
        out.push({x, y, w, lights, mast: rn(n + 0.8) < 0.3});
        x += w - 0.6;
      }
      return out;
    });
  }
  function drawSky(c, W, H, t, hour, w, seed) {
    const L = lightAt(hour), night = 1 - L, g = clamp(w.rain * 0.72 + w.storm * 0.9 + w.snow * 0.55 + w.fog * 0.8 + w.wind * 0.82 + w.clouds * 0.38), clear = 1 - g;
    const tone = mix(mix(mix(rgb("#141722"), rgb("#7d8795"), L), rgb("#aab4c2"), w.snow * 0.5 * L), rgb("#6f6248"), w.wind * 0.45 * L);
    const [top, middle, low] = skyAt(hour).map((x, i) => mix(x, mix(tone, WHITE, i * 0.09 * L), g * (0.9 - 0.1 * i)));
    const back = c.createLinearGradient(0, 0, 0, H * 0.82);
    back.addColorStop(0, css(top)); back.addColorStop(0.55, css(middle)); back.addColorStop(1, css(low));
    c.fillStyle = back; c.fillRect(0, 0, W, H);
    if (night > 0.2) for (let i = 0; i < 60; i++) {
      c.fillStyle = "rgba(255,240,220," + night * clear * (0.35 + 0.6 * Math.abs(sin(t * (0.6 + rn(i)) + i))) + ")";
      const s = rn(i + 9) * 1.5 + 0.6;
      c.fillRect(rn(i + 1) * W, rn(i + 2) * H * 0.5, s, s);
    }
    const orb = (x, y, r, color, alpha) => {
      const halo = c.createRadialGradient(x, y, r * 0.4, x, y, r * 4);
      halo.addColorStop(0, css(color, 0.55 * alpha)); halo.addColorStop(1, css(color, 0));
      c.fillStyle = halo; c.fillRect(x - r * 4, y - r * 4, r * 8, r * 8);
      c.fillStyle = css(mix(color, WHITE, 0.45), alpha); c.beginPath(); c.arc(x, y, r, 0, 7); c.fill();
    };
    if (hour > 5.6 && hour < 20.2) {
      const k = (hour - 5.6) / 14.6;
      orb(W * (0.06 + 0.88 * k), H * (0.72 - 0.58 * sin(k * Math.PI)), H * 0.085, mix([255, 226, 150], [255, 140, 70], 1 - sin(k * Math.PI)), 1 - g * 0.92);
    } else {
      const k = ((hour + 24 - 20.2) % 24) / 9.4, x = W * (0.1 + 0.8 * k), y = H * (0.5 - 0.34 * sin(k * Math.PI)), r = H * 0.07;
      orb(x, y, r, [235, 228, 205], 1 - g * 0.93);
      c.fillStyle = css(mix(top, middle, 0.3), clear); c.beginPath(); c.arc(x + r * 0.5, y - r * 0.2, r * 0.86, 0, 7); c.fill();
    }
    const drift = t * (6 + w.wind * 90 + w.storm * 26 + w.rain * 8) / 3, cloudAlpha = clamp(0.18 + w.clouds * 0.75 + w.rain * 0.7 + w.storm * 0.95 + w.snow * 0.6 + w.wind * 0.95);
    const cloud = mix(mix(low, WHITE, 0.45 * L), tone, clamp(g * 0.75 + w.storm * 0.3));
    for (let i = 0; i < 9; i++) {
      const s = W * (0.13 + rn(i + seed) * 0.13) * (1 + w.storm * 0.5 + w.clouds * 0.2), x = ((rn(i * 3 + seed) * W * 1.5 + drift * (0.6 + rn(i) * 0.7)) % (W * 1.6)) - W * 0.3, y = H * (0.06 + rn(i * 5 + seed) * 0.34), wide = 1 + w.wind * 0.6;
      c.fillStyle = css(mix(cloud, [20, 18, 26], w.storm * 0.45 + (i % 3) * 0.05), cloudAlpha * (0.55 + 0.4 * rn(i + 4)));
      c.beginPath();
      for (const [e, f, r] of [[0, 0, 0.5], [0.45, -0.14, 0.42], [-0.45, 0.05, 0.38], [0.85, 0.07, 0.3], [-0.8, 0.12, 0.22]]) { c.moveTo(x + e * s + r * s * wide, y + f * s); c.ellipse(x + e * s, y + f * s, r * s * wide, r * s * 0.42, 0, 0, 7); }
      c.fill();
    }
    if (w.fire > 0.02) for (let i = 0; i < 5; i++) {
      const run = t * 0.42 + i * 0.37, p = run % 1.6, id = Math.floor(run / 1.6) * 7 + i, x = W * (0.12 + 0.76 * rn(id)), y = H * (0.14 + 0.26 * rn(id + 0.4)), color = [[255, 150, 70], [255, 215, 130], [240, 95, 80], [170, 210, 140], [255, 190, 200]][Math.floor(rn(id + 0.7) * 5)];
      if (p < 0.35) { c.fillStyle = css(color, w.fire); c.fillRect(x, H * 0.7 - (H * 0.7 - y) * (p / 0.35), 2, H * 0.05); continue; }
      const k = (p - 0.35) / 1.25, reach = H * 0.3 * (1 - (1 - k) ** 3);
      c.fillStyle = css(color, w.fire * (1 - k) ** 1.2);
      c.beginPath();
      for (let j = 0; j < 58; j++) { const angle = j / 58 * 31.4 + id, r = reach * (0.45 + 0.55 * rn(j + id)), px = x + Math.cos(angle) * r, py = y + sin(angle) * r * 0.92 + k * k * H * 0.1; c.moveTo(px + 2, py); c.arc(px, py, 2, 0, 7); }
      c.fill();
    }
    if (w.storm > 0.4) {
      // Молния без вспышки на всё окно: резкое мигание мешает и небезопасно.
      const k = Math.floor(t / 4.7), p = t % 4.7;
      if (p < 0.3) {
        let x = W * (0.2 + 0.6 * rn(k + 3)), y = 0;
        c.strokeStyle = "rgba(255,255,255," + (0.8 - p * 2) + ")"; c.lineWidth = 2; c.beginPath(); c.moveTo(x, y);
        for (let i = 0; i < 9; i++) { x += (rn(k * 9 + i) - 0.5) * W * 0.13; y += H * 0.075; c.lineTo(x, y); }
        c.stroke();
      }
    }
    town(seed, W, H).forEach((row, k) => {
      const color = mix(mix(low, tone, 0.3 * g), mix([26, 15, 16], [104, 78, 66], L * (1 - 0.45 * g)), [0.42, 0.68, 0.88][k]), on = (0.12 + 0.5 * night + 0.18 * g) * [0.55, 0.85, 1][k];
      for (const o of row) {
        c.fillStyle = css(color); c.fillRect(o.x, o.y, o.w, H);
        if (o.mast) c.fillRect(o.x + o.w * 0.46, o.y - H * 0.05, 2, H * 0.05);
        for (const [x, y, a, b, r] of o.lights) if (r < on || k === 2) { c.fillStyle = r < on ? "rgba(255," + (196 + Math.floor(r * 90)) + "," + (110 + Math.floor(r * 110)) + "," + (0.55 + 0.45 * night) + ")" : css(mix(color, WHITE, 0.1 * L + 0.02)); c.fillRect(x, y, a, b); }
        if (w.snow > 0.02) { c.fillStyle = "rgba(240,244,250," + w.snow * (0.55 + 0.45 * L) + ")"; c.fillRect(o.x - 1, o.y - 3 - k, o.w + 2, 4 + k * 1.5); }
      }
    });
    if (w.fog > 0.02) for (let i = 0; i < 6; i++) {
      const y = H * (0.25 + i * 0.13), color = mix(tone, WHITE, 0.35 * L + 0.08), band = c.createLinearGradient(0, y - H * 0.14, 0, y + H * 0.14);
      band.addColorStop(0, css(color, 0)); band.addColorStop(0.5, css(color, 0.42 * w.fog)); band.addColorStop(1, css(color, 0));
      c.fillStyle = band; c.beginPath(); c.ellipse(W * (0.5 + 0.25 * sin(t * 0.12 + i * 2)), y, W * 0.95, H * 0.14, 0, 0, 7); c.fill();
    }
    const wet = Math.max(w.rain, w.storm, w.wind * 0.5);
    if (wet > 0.02) {
      const slant = w.wind * 2.6 + w.storm * 0.5 + w.rain * 0.12;
      c.strokeStyle = css(mix(tone, [225, 236, 255], 0.62), 0.55 * wet); c.lineWidth = 1.6; c.beginPath();
      for (let i = 0, n = Math.round(70 + 50 * w.storm); i < n; i++) {
        const v = 1.5 + rn(i) * 0.8, y = ((rn(i * 1.9 + 7) + t * v) % 1.15 - 0.1) * H, x = ((rn(i * 2.7 + 3) + t * v * slant * 0.5) % 1.3) * W - W * 0.15, len = H * (0.05 + 0.04 * rn(i + 5));
        c.moveTo(x, y); c.lineTo(x + len * slant * 0.7, y + len / (1 + slant * 0.4));
      }
      c.stroke();
    }
    if (w.wind > 0.02) for (let i = 0; i < 16; i++) {
      const x = ((rn(i + 41) + t * (0.55 + rn(i + 40) * 0.6)) % 1.2 - 0.1) * W, y = H * (0.2 + 0.7 * rn(i + 42) + 0.09 * sin(t * 5 + i));
      c.fillStyle = css([[196, 100, 63], [233, 161, 95], [127, 138, 98]][i % 3], w.wind); c.beginPath(); c.ellipse(x, y, 4.4, 1.8, t * 7 + i, 0, 7); c.fill();
    }
    if (w.snow > 0.02) {
      c.fillStyle = "rgba(255,255,255," + w.snow * 0.8 + ")"; c.beginPath();
      for (let i = 0; i < 80; i++) { const z = 0.4 + rn(i * 3.7 + 60) * 0.9, y = ((rn(i * 1.7 + 61) + t * 0.09 * z) % 1.08 - 0.04) * H, x = ((rn(i * 2.31 + 62) + 0.02 * sin(t * 0.9 * z + i) + t * 0.012 * z) % 1.06 - 0.03) * W; c.moveTo(x + 1 + z * 1.5, y); c.arc(x, y, 1 + z * 1.5, 0, 7); }
      c.fill();
    }
  }

  // ---------- Места и привычки агентов ----------
  const SE = 0, SW = 1, NE = 2, NW = 3;
  /** k — занятие, d — куда смотреть, via — откуда запрыгнуть, z — высота сиденья. */
  const GAP = 0.45; // сколько места агент оставляет мебели
  const SPOTS = {
    dot: [{k: "desk", x: -6.3, y: -7.5, d: NW}, {k: "desk", x: -6.3, y: -5.9, d: NW}, {k: "rack", x: -6.75, y: -1.9, d: NW}, {k: "rack", x: -6.75, y: -3.6, d: NW}, {k: "window", x: -6.7, y: -4.9, d: NW}, {k: "seat", x: -3.1, y: -7.25, z: 0.72, via: [-3.2, -5.4]}],
    pc: [{k: "desk", x: -4.9, y: 5.75, z: 0.5, d: NE, via: [-3.5, 5.4]}, {k: "desk", x: -2.6, y: 6.1, d: NE}, {k: "rack", x: -7, y: 4, d: NW}, {k: "window", x: -7, y: 5, d: NW}, {k: "music", x: -7, y: 6, d: NW}, {k: "seat", x: -7.45, y: 2.1, z: 0.86, via: [-5.9, 2.2]}],
    duet: [{k: "desk", x: 2.4, y: 5.8, z: 0.46, d: NE, via: [2.4, 4.2]}, {k: "desk", x: 4.75, y: 5.8, z: 0.46, d: NE, via: [4.75, 4.2]}, {k: "rack", x: 7.2, y: 7, d: NE}, {k: "window", x: 7.5, y: 7, d: NE}, {k: "seat", x: 7.5, y: 4.4, z: 0.62, via: [6.1, 4.5]}, {k: "seat", x: 7.6, y: 1.6, z: 0.62, via: [5.9, 1.6]}]
  };
  /** Общий ковёр: сюда приходят отдохнуть из любой зоны, пока комната видна целиком. */
  const SHARED_SPOTS = [{k: "coffee", x: 8.3, y: -3.1, d: NE}, {k: "seat", x: 1.75, y: -6.3, z: 0.74, via: [3.3, -6.7]}, {k: "seat", x: 6.9, y: -2.4, z: 0.74, via: [5.5, -2.5]}, {k: "seat", x: 1.9, y: -2.2, z: 0.68, via: [3.3, -2]}];
  const inside = ([x0, y0, x1, y1], x, y) => x >= x0 && x <= x1 && y >= y0 && y <= y1;
  /** Занятие: какое место нужно и сколько секунд длится. */
  const DEEDS = {type: ["desk", 10, 19], rack: ["rack", 4, 7], think: [null, 4, 7], search: [null, 5, 9], check: [null, 4, 6], laptop: [null, 8, 14], read: [null, 7, 12], coffee: ["coffee", 3, 4], seat: ["seat", 9, 16], window: ["window", 6, 11], music: ["music", 7, 12], game: ["game", 9, 16], stretch: [null, 2.6, 3.4], dance: [null, 5, 8], wander: [null, 1, 2.5], chat: [null, 7, 11], petcat: [null, 3.5, 5]};
  const WORK = ["think", "search", "read", "rack", "check", "laptop"], REST = ["coffee", "seat", "read", "window", "chat", "petcat", "stretch", "dance", "music", "game", "wander"];
  function soulOf(id) {
    const seed = [...String(id)].reduce((sum, ch) => sum * 31 + ch.charCodeAt(0) >>> 0, 7) % 997;
    const order = (list, k) => [...list].sort((a, b) => rn(seed + list.indexOf(a) * 3.1 + k) - rn(seed + list.indexOf(b) * 3.1 + k));
    return {seed: rn(seed) * 9, speed: 1.4 + rn(seed + 0.5) * 0.9, work: ["type", ...order(WORK, 5)], rest: order(REST, 1)};
  }

  // ---------- Путь по полу в обход мебели ----------
  const N = 37, EDGE = 8.95, cellX = i => -9 + i * 0.5, cellY = cellX, grids = {};
  function route(x0, y0, x1, y1, gap, others) {
    const bad = grids[gap] ??= Array.from({length: N * N}, (_, k) => { const x = cellX(k % N), y = cellY(k / N | 0); return Math.max(Math.abs(x), Math.abs(y)) > EDGE - gap || blocked(x, y, gap); });
    const nearest = (x, y) => { let best = 0, far = 1e9; for (let k = 0; k < N * N; k++) if (!bad[k]) { const d = (cellX(k % N) - x) ** 2 + (cellY(k / N | 0) - y) ** 2; if (d < far) { far = d; best = k; } } return best; };
    const from = nearest(x0, y0), to = nearest(x1, y1), steps = [1, -1, N, -N], cost = new Map(), back = new Map(), queue = [[]];
    for (let d = 0; d < 4; d++) { cost.set(from * 4 + d, 0); queue[0].push(from * 4 + d); }
    let end = -1;
    for (let c = 0; c < queue.length && end < 0 && c < 600; c++) for (const s of queue[c] || []) {
      if (cost.get(s) !== c) continue;
      const k = s >> 2, d = s & 3;
      if (k === to) { end = s; break; }
      for (let e = 0; e < 4; e++) {
        const n = k + steps[e];
        if (n < 0 || n >= N * N || (e < 2 && (n / N | 0) !== (k / N | 0)) || bad[n]) continue;
        const x = cellX(n % N), y = cellY(n / N | 0), sum = c + 2 + (e === d ? 0 : 3) + (others.some(o => Math.hypot(o.x - x, o.y - y) < (o.r || 1.35)) ? 16 : 0), key = n * 4 + e;
        if (sum < (cost.get(key) ?? 1e9)) { cost.set(key, sum); back.set(key, s); (queue[sum] ??= []).push(key); }
      }
    }
    if (end < 0) return null;
    const line = [];
    for (let s = end; s !== undefined; s = back.get(s)) line.unshift(s >> 2);
    const legs = [];
    for (let i = 1; i < line.length; i++) { const flat = Math.abs(line[i] - line[i - 1]) === 1; if (!legs.length || legs.at(-1).flat !== flat) legs.push({flat, at: flat ? cellY(line[i] / N | 0) : cellX(line[i] % N)}); }
    if (!legs.length) return [[x1, y0], [x1, y1]];
    legs[0].at = legs[0].flat ? y0 : x0;
    if (legs.length > 1) legs.at(-1).at = legs.at(-1).flat ? y1 : x1;
    const out = [];
    for (let i = 1; i < legs.length; i++) out.push(legs[i].flat ? [legs[i - 1].at, legs[i].at] : [legs[i].at, legs[i - 1].at]);
    if (legs.length === 1) out.push(legs[0].flat ? [x1, y0] : [x0, y1]);
    out.push([x1, y1]);
    return out;
  }
  /** Шаг по пути: плавный разгон, торможение у цели и на поворотах. */
  function walk(m, path, top, accel, dt) {
    while (path.length && Math.hypot(path[0][0] - m.x, path[0][1] - m.y) < 0.02) path.shift();
    if (!path.length) { m.v = 0; return null; }
    const dx = path[0][0] - m.x, dy = path[0][1] - m.y, d = Math.abs(dx) + Math.abs(dy), flat = Math.abs(dx) > Math.abs(dy);
    let rest = d;
    for (let i = 1; i < path.length; i++) rest += Math.abs(path[i][0] - path[i - 1][0]) + Math.abs(path[i][1] - path[i - 1][1]);
    const want = Math.min(top, Math.sqrt(5 * rest) + 0.12, path.length > 1 ? Math.sqrt((top * 0.55) ** 2 + 6 * d) : 9);
    m.v += clamp(want - m.v, -8 * dt, accel * dt);
    const go = Math.min(m.v * dt, d);
    if (flat) m.x += Math.sign(dx) * go; else m.y += Math.sign(dy) * go;
    m.d = flat ? (dx > 0 ? SE : NW) : (dy > 0 ? NE : SW);
    return go;
  }

  // ---------- Позы ----------
  // sheet — кадр листа шагов, mood — лицо, prop — вещь в руках [имя, x, y, поворот, размер]; tx и ty в процентах персонажа.
  const back = m => m.d === NW ? [2, 5] : [2, 4];
  const POSES = {
    ask: (t, s) => { const c = (t + s) % 4.4, hop = c < 0.5 ? sin(c / 0.5 * Math.PI) : c > 0.6 && c < 1.05 ? sin((c - 0.6) / 0.45 * Math.PI) * 0.7 : 0, land = c > 1.05 && c < 1.25 ? 0.05 : 0; return {mood: "wait", ty: -13 * hop, sx: 1 + land - 0.03 * hop, sy: 1 - land + 0.04 * hop, rot: c > 2 && c < 3.4 ? sin((c - 2) * 9) * 4 : 0}; },
    nap: (t, s) => ({mood: "quiet", rot: -5, sy: 1 + 0.018 * sin(t * 1.3 + s), puff: ["z", 2.6]}),
    off: () => ({mood: "off"}),
    type: (t, s, m) => { const on = sin(t * 0.8 + s) + sin(t * 0.33) > -0.75; return {sheet: [0, 4 + (on ? Math.floor(t * (7 + 2 * rn(s))) % 2 : 0)], flip: m.d === NW, ty: on ? -0.7 * Math.abs(sin(t * 11)) : 0, rot: 0.9 * wobble(t * 0.6, s)}; },
    rack: (t, s, m) => ({sheet: back(m), ty: -0.5 * Math.abs(sin(t * 2)), rot: 2.2 * wobble(t * 0.8, s), prop: ["lens", m.d === NW ? -17 : 17, -6 + 2 * sin(t * 1.6), 10 * sin(t * 1.1)]}),
    look: (t, s) => ({mood: "open", eye: 6 * sin(t * 1.2 + s), rot: 1.6 * sin(t * 0.9)}),
    think: (t, s) => ({mood: "open", eye: 5 * sin(t * 0.7 + s), up: -4, rot: -3 + 1.4 * sin(t * 0.8), prop: ["think", 24, -34 - 1.5 * sin(t * 2), 0, 1 + 0.05 * sin(t * 3)]}),
    search: (t, s) => ({mood: "open", eye: 9 * sin(t * 1.9 + s), rot: 2.4 * sin(t * 0.95), prop: ["lens", 17 * sin(t * 1.9 + s), -2 + 3 * sin(t * 3.8), 12 * sin(t * 1.9 + s)]}),
    check: t => { const c = t % 1.5; return {mood: c > 1.05 ? "happy" : "open", up: 3, rot: 1.5 * sin(t), prop: ["list", 19, 2, c < 0.2 ? -6 : 0, c > 1.05 && c < 1.2 ? 1.12 : 1]}; },
    read: (t, s) => { const c = (t * 0.9 + s) % 1.6; return {mood: "open", up: 5, eye: c < 1.3 ? 6 * (c / 1.3 * 2 - 1) : -6, prop: ["book", 0, 11 + 0.5 * sin(t * 1.8)]}; },
    laptop: (t, s) => ({mood: "work", ty: sin(t * 0.7 + s) > -0.4 ? -0.6 * Math.abs(sin(t * 10)) : 0, prop: ["laptop", 0, 14]}),
    coffee: (t, s, m) => ({sheet: back(m), ty: -0.6 * Math.abs(sin(t * 2.4)), rot: sin(t * 1.5)}),
    sip: (t, s) => { const c = (t + s) % 3.6, k = c < 0.5 ? ease(c / 0.5) : c < 1.5 ? 1 : c < 2 ? 1 - ease((c - 1.5) / 0.5) : 0; return {mood: k > 0.6 ? "shut" : "happy", rot: -3 * k, prop: ["mug", 18 - 12 * k, 8 - 13 * k, -22 * k]}; },
    relax: (t, s) => ({mood: (t * 0.12 + s) % 1 < 0.6 ? "shut" : "happy", sy: 1 + 0.022 * sin(t * 1.5 + s), rot: 2.5 * sin(t * 0.5 + s)}),
    window: (t, s, m) => ({sheet: back(m), rot: 1.6 * sin(t * 0.7)}),
    music: t => ({mood: "happy", ty: -5 * Math.abs(sin(t * 4.2)), rot: 7 * sin(t * 4.2), puff: ["♪", 1.2]}),
    dance: t => ({mood: Math.floor(t) % 4 ? "happy" : "open", tx: 6 * sin(t * 2.6), ty: -7 * Math.abs(sin(t * 5.2)), rot: 9 * sin(t * 2.6), sy: 1 - 0.05 * Math.abs(Math.cos(t * 5.2)), puff: ["♪", 1.1]}),
    game: t => { const on = sin(t * 2.1) > -0.5; return {sheet: [0, 4 + (on ? Math.floor(t * 6) % 2 : 0)], flip: true, rot: 3 * sin(t * 3.1), ty: on ? -1.5 * Math.abs(sin(t * 6)) : 0}; },
    stretch: (t, s, m, T) => { const k = sin(clamp(t / T) * Math.PI); return {mood: k > 0.35 ? "shut" : "happy", sy: 1 + 0.13 * k, sx: 1 - 0.06 * k, ty: -1.5 * k, rot: 5 * sin(t * 2.4) * k}; },
    wave: t => { const k = Math.max(0, 1 - t / 2); return {mood: "happy", rot: 8 * sin(t * 6) * k, ty: -3 * Math.abs(sin(t * 6)) * k}; },
    chat: (t, s, m) => { const me = (Math.floor(t / 1.8) + (m.second ? 1 : 0)) % 2, side = m.second ? 1 : -1; return {mood: me ? "talk" : "happy", rot: side * (2 + 1.5 * sin(t * 3) * me), ty: me ? -1.2 * Math.abs(sin(t * 7)) : 0, prop: me ? ["chat", -20 * side, -33, 0, clamp((t % 1.8) * 6, 0.2)] : null}; },
    petcat: t => ({mood: "happy", ty: 1.5 + 1.5 * sin(t * 4), rot: 9 + 3 * sin(t * 4), sy: 0.96, puff: ["♥", 0.9]}),
    cheer: t => { const c = t % 0.72, hop = sin(clamp(c / 0.55) * Math.PI), land = c > 0.56; return {mood: "happy", ty: -17 * hop * Math.max(0.3, 1 - t / 4), rot: 10 * sin(t * 8.7) * hop, sx: land ? 1.06 : 1 - 0.03 * hop, sy: land ? 0.93 : 1 + 0.05 * hop, puff: ["✦", 0.35]}; }
  };
  const STEPS = [[[0, 0], [0, 1], [0, 2], [0, 3]], [[1, 0], [1, 1], [1, 2], [1, 3]], [[2, 0], [2, 1], [2, 2], [2, 3]], [[2, 5], [1, 4], [2, 5], [1, 5]]];
  const fill = (d, color) => ["path", {d, fill: color}], stroke = (d, color, width) => ["path", {d, fill: "none", stroke: color, "stroke-width": width, "stroke-linecap": "round"}], dot = (cx, cy, r, color) => ["circle", {cx, cy, r, fill: color}];
  const PROPS = {
    mug: [fill("M9 13h17v14a5 5 0 0 1-5 5h-7a5 5 0 0 1-5-5z", "#f6ead4"), stroke("M26 17h3a4 4 0 0 1 0 9h-3", "#f6ead4", 3), fill("M11 13h13v3H11z", "#6b3f26"), stroke("M14 9q-2-3 0-6M20 9q-2-3 0-6", "#ffe6c9", 1.6)],
    book: [fill("M20 12Q12 7 3 9v22q9-2 17 3 8-5 17-3V9q-9-2-17 3z", "#c4643f"), fill("M20 13Q12 9 6 11v17q7-1 14 3zM20 13q8-4 14-2v17q-7-1-14 3z", "#fbeed8"), stroke("M9 15q4-1 8 1M9 19q4-1 8 1M23 16q4-2 8-1M23 20q4-2 8-1", "#c9a888", 1.5)],
    lens: [stroke("M24 24l10 10", "#8b4a2e", 5), ["circle", {cx: 16, cy: 16, r: 10, fill: "#ffe2bf55", stroke: "#ffd08a", "stroke-width": 3.5}], stroke("M10 14a7 7 0 0 1 5-5", "#fff", 2)],
    laptop: [fill("M8 7h24a2 2 0 0 1 2 2v17H6V9a2 2 0 0 1 2-2z", "#d8bd94"), fill("M2 26h36l-2 5H4z", "#b99a72"), stroke("M16 15l-4 3 4 3M24 15l4 3-4 3", "#a4472a", 2.2)],
    list: [fill("M8 6h24v29H8z", "#fbeed8"), fill("M15 3h10v6H15z", "#c4643f"), stroke("M12 15l2 2 4-4M12 23l2 2 4-4", "#6f7f45", 2.4), stroke("M21 16h7M21 24h7M13 31h14", "#c9a888", 2)],
    think: [fill("M11 27a7 7 0 0 1-1-14 9 9 0 0 1 17-3 8 8 0 0 1 2 16z", "#fbf0dc"), dot(9, 32, 2.5, "#fbf0dc"), dot(14, 19, 2, "#c2501f"), dot(20, 19, 2, "#c2501f"), dot(26, 19, 2, "#c2501f")],
    chat: [fill("M7 6h26a4 4 0 0 1 4 4v13a4 4 0 0 1-4 4H20l-6 6v-6H7a4 4 0 0 1-4-4V10a4 4 0 0 1 4-4z", "#fbf0dc"), stroke("M10 14h20M10 19h13", "#b98a62", 2.6)],
    yarn: [dot(20, 20, 16, "#c4694a"), stroke("M7 14q14-6 26 6M6 22q14-8 27 4M12 32q2-16 18-22M22 35q-6-14 6-27", "#e6a888", 2.4)]
  };
  const ICONS = {
    ask: [["circle", {cx: 8, cy: 8, r: 6.2, fill: "none", stroke: "currentColor", "stroke-width": 1.5}], stroke("M8 4.8v3.8M8 11.1v.1", "currentColor", 1.7)],
    work: [stroke("M3 4.5l3.5 3.5L3 11.5M8.5 11.5H13", "currentColor", 1.6)],
    done: [stroke("M3 8.5l3.2 3.2L13 5", "currentColor", 2)]
  };
  const picture = (shapes, size, name) => R.svg("svg", {viewBox: "0 0 " + size + " " + size, class: name || "", "aria-hidden": "true"}, shapes.map(([tag, attrs]) => R.svg(tag, attrs)));

  // ---------- Кот ----------
  // Лист 8×5: 0 идёт вправо-вниз, 1 вправо-вверх, 2 трётся (6) и спит (2), 3 сидит (4), 4 умывается, тянется, играет, лежит (по 2).
  const CAT = {x: 3.2, y: -7, top: [7.5, -7.3, 0.26], step: [5.9, -6.9]};

  // ---------- Сцена ----------
  function createScene(options) {
    const opts = options || {}, doc = global.document;
    const el = (tag, name, attrs) => {
      const node = doc.createElement(tag);
      if (name) node.className = name;
      for (const key of Object.keys(attrs || {})) node.setAttribute(key, attrs[key]);
      return node;
    };
    const root = el("div", "shtab-scene");
    const air = el("canvas", "shtab-air", {"aria-hidden": "true"});
    const bar = el("div", "shtab-room-bar"), track = el("div", "shtab-rooms"), world = el("div", "shtab-world"), foot = el("div", "shtab-scene-foot");
    const weatherBtn = el("button", "shtab-weather", {type: "button"});
    weatherBtn.dataset.shtabKey = "weather";
    for (const node of [air, bar, track, weatherBtn, foot]) root.appendChild(node);
    track.appendChild(world);
    const dots = el("div", "shtab-carousel-nav", {role: "group"});
    dots.setAttribute("aria-label", tr("Зоны"));

    const view = {theme: "", zoom: null, W: 0, H: 0, carousel: false, slide: "dot", picked: false, motion: "off", rect: {x: 0, y: 0, w: 0}, seen: true, dead: false, frame: 0, t: 0, move: 0, sky: 0, screens: 0, air: 0, dirty: true};
    const sky = {now: "clear", next: 0, chosen: false, mix: Object.fromEntries(WEATHER.map(id => [id, id === "clear" ? 1 : 0])), last: 0, text: ""};
    const sheets = {};
    const timers = new Set();
    // Все слои комнаты лежат в одном блоке: порядок по глубине общий для мебели, агентов всех зон и кота.
    const windows = R.ROOM_IDS.map(id => {
      const canvas = el("canvas", "shtab-sky-window", {"aria-hidden": "true"}), w = boxOf(QUADS["win_" + id]);
      Object.assign(canvas.style, {left: w.x * 100 + "%", top: w.y * 100 + "%", width: w.w * 100 + "%", height: w.h * 100 + "%"});
      canvas.width = Math.round(w.w * 2200); canvas.height = Math.round(w.h * 2200 * GEO.ratio);
      return {id, canvas};
    });
    const bg = el("img", "shtab-room-bg", {alt: "", decoding: "async"}), screen = el("canvas", "shtab-screens", {"aria-hidden": "true"});
    const furs = R.FUR.map(([x, y, left, top, width]) => {
      const img = el("img", "shtab-fur", {alt: "", decoding: "async"});
      Object.assign(img.style, {left: left + "%", top: top + "%", width: width + "%", zIndex: String(depth(x, y))});
      return img;
    });
    const cat = Object.assign({z: 0, v: 0, queue: [], t0: 0, flip: 1}, CAT);
    cat.el = el("button", "shtab-cat", {type: "button", tabindex: "-1", "aria-label": tr("Погладить кота")});
    cat.art = el("i");
    cat.art.style.backgroundImage = "url(\"" + R.catImage() + "\")";
    cat.el.appendChild(cat.art);
    cat.el.addEventListener("click", () => { cat.love = true; if (view.motion === "on") puff(cat.x - 0.6, cat.y - 0.6, cat.z, 1.3, "♥"); });
    for (const node of [...windows.map(item => item.canvas), bg, ...furs, screen, cat.el]) world.appendChild(node);
    const rooms = Object.fromEntries(R.ROOM_IDS.map(id => [id, makeRoom(id)]));
    const list = R.ROOM_IDS.map(id => rooms[id]);
    const everyone = () => list.flatMap(room => room.team);

    function makeRoom(id) {
      const room = {id, men: new Map(), team: [], order: null, board: []};
      room.el = el("section", "shtab-room shtab-room--mini");
      room.el.dataset.room = id;
      room.art = el("div", "shtab-room-art");
      room.hit = el("div", "shtab-room-hit");
      room.hit.addEventListener("click", () => { if (!view.zoom && opts.onRoom) opts.onRoom(id); });
      room.art.appendChild(room.hit);
      room.snap = el("i", "shtab-room-snap", {"aria-hidden": "true"});
      room.snap.style.left = centerOf(id) * 100 + "%";
      room.plate = el("button", "shtab-room-open", {type: "button"});
      room.plate.dataset.shtabKey = "room-open-" + id;
      room.title = el("span", "shtab-room-title");
      room.counts = el("span", "shtab-room-counts");
      room.more = el("span", "shtab-overflow-badge");
      room.plate.appendChild(room.title); room.plate.appendChild(room.counts);
      room.plate.addEventListener("click", () => { if (opts.onRoom) opts.onRoom(id); });
      for (const node of [room.art, room.snap, room.plate]) room.el.appendChild(node);
      world.appendChild(room.el);
      room.dot = el("button", "shtab-carousel-btn", {type: "button"});
      room.dot.addEventListener("click", () => { view.picked = true; view.slide = id; markSlide(); slideTo(id, view.motion === "on"); });
      dots.appendChild(room.dot);
      return room;
    }
    function boxOf([a, b, d]) {
      const e = [b[0] + d[0] - a[0], b[1] + d[1] - a[1]], xs = [a, b, d, e].map(p => p[0]), ys = [a, b, d, e].map(p => p[1]);
      const x = Math.min(...xs), y = Math.min(...ys);
      return {x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y};
    }

    // ---------- Снимок → узлы ----------
    function setText(node, text) { if (node.textContent !== text) node.textContent = text; }
    function update(model) {
      if (view.dead) return;
      const zoomed = model.zoom || null, moved = view.zoom !== zoomed, themed = view.theme !== model.theme;
      view.zoom = zoomed;
      view.phone = model.mode === "phone";
      const most = Math.max(...model.rooms.map(data => Math.min(R.LIMIT, data.agents.length)));
      for (const data of model.rooms) syncRoom(rooms[data.id], data, model, most);
      if (themed) {
        view.theme = model.theme;
        bg.setAttribute("src", R.roomImage(model.theme));
        furs.forEach((img, i) => img.setAttribute("src", R.furImage(i, model.theme)));
      }
      // Вблизи видна только своя зона: кто отдыхал на общем ковре, возвращается в неё.
      if (moved && zoomed) for (const m of rooms[zoomed].team) if (!inside(ZONES[zoomed].floor, m.x, m.y) && inside(COMMONS, m.x, m.y)) comeHome(m);
      if (view.phone && !view.picked) {
        const first = list.find(room => room.asking) || list.find(room => room.team.some(m => m.agent.status === "working")) || (rooms.pc.team.length ? rooms.pc : list[0]);
        if (first.id !== view.slide) { view.slide = first.id; view.jump = true; }
      }
      view.dirty = true;
      refreshLayout(moved);
    }
    function syncRoom(room, data, model, most) {
      const away = Boolean(view.zoom) && view.zoom !== room.id, full = view.zoom === room.id;
      room.el.className = "shtab-room " + (full ? "shtab-room--full" : "shtab-room--mini") + (away ? " shtab-room--away" : "");
      room.el.inert = away;
      room.plate.hidden = Boolean(view.zoom);
      room.plate.setAttribute("aria-label", tr`Приблизить зону «${data.title}»` + (data.counts ? ". " + data.counts : ""));
      setText(room.title, data.title); setText(room.counts, data.counts);
      room.counts.hidden = !data.counts;
      room.plate.classList.toggle("shtab-room-open--waiting", data.waiting > 0);
      room.dot.setAttribute("aria-label", data.waiting ? tr`${data.title}, нужен ответ` : data.title);
      room.dot.title = data.title;
      room.dot.classList.toggle("shtab-carousel-btn--waiting", data.waiting > 0);
      room.board = data.board;
      room.asking = data.waiting;
      room.working = data.agents.some(agent => agent.status === "working");
      const plan = R.layoutAgents(room.id, data.agents, R.LIMIT, room.order, most);
      room.order = plan;
      if (plan.hidden.length) { setText(room.more, tr`+${plan.hidden.length} ещё`); if (!room.more.parentNode) room.plate.appendChild(room.more); }
      else if (room.more.parentNode) room.more.remove();
      room.hidden = plan.hidden;
      const alive = new Set(plan.placed.map(item => item.agent.id));
      for (const [id, m] of room.men) if (!alive.has(id)) { m.el.remove(); m.label.remove(); room.men.delete(id); }
      room.team = plan.placed.map(item => {
        const m = room.men.get(item.agent.id) || makeMan(room, item);
        dressMan(room, m, item, plan.count, model.describe(item.agent), most);
        return m;
      });
      // Порядок обхода по Tab совпадает с важностью: первым идёт тот, кто ждёт ответа.
      const nodes = room.team.map(m => m.el), now = Array.from(room.art.children).filter(node => nodes.includes(node));
      if (nodes.some((node, i) => node !== now[i])) for (const node of nodes) room.art.appendChild(node);
    }
    function makeMan(room, item) {
      const soul = soulOf(item.agent.id), m = {id: item.agent.id, room, soul, x: item.home[0], y: item.home[1], z: 0, d: SE, queue: [], v: 0, phase: 0, t0: 0, born: true, tag: {}, say: {}};
      m.el = el("button", "shtab-char", {type: "button"});
      m.el.dataset.shtabKey = "char-" + m.id;
      m.el.dataset.agentId = m.id;
      m.body = el("span", "shtab-char-art"); m.front = el("span", "shtab-char-front"); m.sheet = el("span", "shtab-char-sheet"); m.prop = el("span", "shtab-char-prop");
      for (const node of [m.front, m.sheet]) m.body.appendChild(node);
      for (const node of [m.body, m.prop, el("span", "shtab-char-hit")]) m.el.appendChild(node);
      m.label = el("span", "shtab-label", {"aria-hidden": "true"});
      m.label.dataset.agentId = m.id;
      m.short = {el: el("span", "shtab-char-tag shtab-char-tag--short")};
      m.say.el = el("span", "shtab-char-bubble"); m.tag.el = el("span", "shtab-char-tag");
      m.name = el("span", "shtab-char-name"); m.state = el("span", "shtab-char-state");
      m.tag.el.appendChild(m.name); m.tag.el.appendChild(m.state);
      for (const item of [m.tag, m.short, m.say]) {
        hide(item, true);
        m.label.appendChild(item.el);
      }
      const open = event => { event.stopPropagation(); if (opts.onAgent) opts.onAgent(m.id); };
      m.el.addEventListener("click", open);
      // Для клавиатуры остаётся одна кнопка с полным именем, для касания доступна и подпись.
      m.label.addEventListener("click", open);
      for (const [type, on] of [["mouseenter", true], ["focus", true], ["mouseleave", false], ["blur", false]]) {
        m.el.addEventListener(type, () => m.label.classList.toggle("shtab-label--hot", on));
      }
      room.art.appendChild(m.el); room.art.appendChild(m.label);
      room.men.set(m.id, m);
      return m;
    }
    function brief(name, slot) {
      if (Array.from(name).length <= 4) return name;
      const parts = name.trim().split(/\s+/);
      const number = parts.find(part => /^\d{1,2}$/.test(part));
      if (number) return number;
      const letters = parts.map(word => Array.from(word)[0]).filter(letter => letter && /[\p{L}\p{N}]/u.test(letter));
      return letters.length > 1 ? letters.slice(0, 2).join("").toUpperCase() : letters.length ? letters[0] + "…" : String(slot + 1);
    }
    function dressMan(room, m, item, count, words, most) {
      const before = m.agent && m.agent.status, agent = item.agent;
      const look = R.lookOf(agent.kind, m.id, agent.look);
      if (m.look !== look) {
        m.look = look;
        m.front.style.backgroundImage = R.cssUrl("w-" + look);
        if (m.side) m.sheet.style.backgroundImage = R.cssUrl("w2-" + look);
      }
      m.agent = agent; m.kind = agent.kind; m.anchor = item; m.count = count; m.size = R.sizeFor(most);
      if (!m.home || m.home[0] !== item.home[0] || m.home[1] !== item.home[1]) { m.home = item.home; if (before && before !== "working" && before !== "idle") m.queue = []; }
      m.activity = R.activityOf(m.kind, agent.status);
      const changed = before !== agent.status;
      if (changed) {
        m.queue = []; m.t0 = m.v = 0; m.path = m.from = m.to = null;
        if (agent.status === "waiting") {
          // С кресла — сразу на пол. Ждущий не идёт к исходной клетке спиной к пользователю.
          if (m.z || blocked(m.x, m.y, 0)) [m.x, m.y] = m.spot?.via || m.home;
          m.z = 0; m.spot = null;
        } else if (words.done && words.done.until > clock().getTime()) {
          m.queue = [...stepDown(m), ["do", "cheer", 3.4]];
        }
        wear(m, {mood: R.moodOf(m.activity)}, view.t);
      }
      const tone = words.tone, crowd = count > 5 && room.asking > 3;
      m.el.className = "shtab-char shtab-char--" + tone + (m.side ? " shtab-char--side" : "");
      m.el.dataset.status = agent.status; m.el.dataset.kind = agent.kind;
      m.el.setAttribute("aria-label", words.aria); m.el.title = words.aria;
      for (const node of [m.el, m.label]) { node.style.left = item.left.toFixed(4) + "%"; node.style.top = item.top.toFixed(4) + "%"; }
      m.el.style.width = item.width.toFixed(4) + "%";
      if (m.words && m.words.tone !== tone) m.label.classList.remove("shtab-label--" + m.words.tone);
      m.label.classList.add("shtab-label--" + tone);
      m.label.classList.toggle("shtab-label--crowd", crowd);
      setText(m.name, words.name); setText(m.state, words.state);
      setText(m.short.el, m.kind === "duet" && words.name === "Claude Duet" ? "Duet" : brief(words.name, room.order.places.get(m.id)));
      m.state.hidden = !words.state;
      m.words = words;
      m.done = words.done && words.done.until > clock().getTime();
      m.say.off = tone === "waiting" ? crowd : count > (view.zoom ? 9 : 5);
      bubble(m);
    }
    function comeHome(m) {
      [m.x, m.y] = m.home; m.z = m.v = m.t0 = 0; m.queue = []; m.path = m.from = m.to = m.spot = null; m.born = true;
    }
    function expire(id) {
      for (const room of list) {
        const m = room.men.get(id);
        if (!m?.done) continue;
        m.done = false;
        bubble(m);
        view.dirty = true;
        if (view.motion === "still") tidy(active());
      }
    }
    function later(ms, run_) { const timer = setTimeout(() => { timers.delete(timer); run_(); }, ms); timers.add(timer); }
    function bubble(m) {
      const done = Boolean(m.done) && m.agent.status === "idle";
      const icon = done ? "done" : m.agent.status === "waiting" ? "ask" : m.agent.status === "working" ? "work" : "";
      const text = done ? tr("Готово") : icon ? m.words.bubble : "", key = icon + text;
      if (m.say.key === key) return;
      m.say.key = key; m.say.size = null; m.tag.size = null;
      const parts = [];
      if (icon) { const words = el("b"); words.textContent = text; parts.push(picture(ICONS[icon], 16, "shtab-icon"), words); }
      m.say.el.replaceChildren(...parts);
      m.say.el.classList.toggle("shtab-char-bubble--done", done);
      m.say.empty = !icon;
    }

    // ---------- Размеры ----------
    /** Сцена меряется по своей ячейке, а в узком окне, где страница прокручивается целиком, — по прокрутке. */
    function frameOf() {
      const scroll = root.closest && root.closest(".shtab-scroll"), host = root.closest && root.closest(".shtab-stage-host");
      return host && scroll && global.getComputedStyle && global.getComputedStyle(scroll).display === "grid" ? host : scroll;
    }
    function layout(moved) {
      const W = root.clientWidth || 0;
      if (!W) { view.W = 0; return; }
      const scroll = frameOf(), tall = scroll ? scroll.clientHeight : 700, fills = Boolean(scroll && scroll.classList.contains("shtab-stage-host"));
      if (sizes && scroll && view.scroll !== scroll) { if (view.scroll) sizes.unobserve?.(view.scroll); view.scroll = scroll; later(0, () => { if (!view.dead && view.scroll === scroll) sizes.observe(scroll); }); } // сразу нельзя: мы сами внутри наблюдателя
      // На телефоне комната листается. В узкой колонке на компьютере она помещается целиком, только погода уходит под неё.
      const narrow = view.phone || W <= 700 && !(fills && view.zoom), carousel = narrow && (view.phone || W <= 460), old = view.rect;
      root.classList.toggle("shtab-scene--carousel", carousel && !view.zoom);
      root.classList.toggle("shtab-scene--narrow", narrow);
      root.classList.toggle("shtab-scene--zoom", Boolean(view.zoom));
      track.classList.toggle("shtab-rooms--carousel", carousel && !view.zoom);
      const changed = carousel !== view.carousel, slides = carousel && !view.zoom;
      view.carousel = carousel; view.narrow = narrow; view.W = W;
      if (slides) {
        // Комната шире экрана и листается вбок, по зоне за раз.
        const w = Math.round(Math.max(W, Math.min(W * 2, Math.max(300, tall * 0.9) / GEO.ratio)));
        view.rect = {x: 0, y: 0, w}; view.H = Math.round(w * GEO.ratio) + 4;
      } else {
        view.H = fills ? Math.max(tall - (narrow ? 58 : 12), 340) : Math.round(view.zoom ? clamp(tall * 0.9, 380, 900) : Math.min(clamp(tall * 0.9, 340, 1040), W * GEO.ratio + (narrow ? 54 : 8)));
        view.rect = cameraFor(W, view.H, view.zoom);
      }
      const r = view.rect, s = world.style, scale = Math.min(2, global.devicePixelRatio || 1), size = Math.min(2200, Math.round(r.w * scale));
      track.style.height = view.H + "px";
      s.left = r.x + "px"; s.top = r.y + "px"; s.width = r.w + "px";
      if (Math.abs(screen.width - size) > 8) { screen.width = size; screen.height = Math.round(size * GEO.ratio); }
      if (moved) {
        view.transition?.cancel();
        view.transition = null;
        if (old.w && view.motion === "on" && world.animate && !slides) {
          view.transition = world.animate([
            {transform: "translate(" + (old.x - r.x) + "px," + (old.y - r.y) + "px) scale(" + old.w / r.w + ")", transformOrigin: "0 0"},
            {transform: "none", transformOrigin: "0 0"}
          ], {duration: view.zoom ? 420 : 200, easing: "cubic-bezier(.3,.8,.25,1)"});
        }
      }
      for (const room of list) {
        for (const m of room.team) { m.tag.size = m.short.size = m.say.size = null; place(m.el, m, m.anchor); place(m.label, m, m.anchor); }
        // Табличка держится своей зоны и не выходит за видимую часть комнаты.
        const plate = room.plate, half = (plate.offsetWidth || 0) / 2, [px, high] = ZONES[room.id].plate, [lo, hi] = spanOf(room);
        const py = high && narrow && !carousel ? 1 : high; // в узкой колонке пол мелкий: таблички встают под комнату
        plate.style.left = (clamp(r.x + px * r.w, lo + half + 4, Math.max(lo + half + 4, hi - half - 4)) - r.x).toFixed(1) + "px";
        plate.style.top = (clamp(r.y + py * r.w * GEO.ratio, 4, Math.max(4, view.H - (plate.offsetHeight || 0) - 4)) - r.y).toFixed(1) + "px";
      }
      if (air.width !== W || air.height !== view.H) { air.width = W; air.height = view.H; }
      if (slides && (changed || view.jump || old.w !== r.w)) { view.jump = false; slideTo(view.slide, false); }
      markSlide();
      view.dirty = true;
      view.fixed = null;
    }
    /** Середина зоны по ширине картинки и сдвиг листания, при котором она стоит посередине экрана. */
    function centerOf(id) { const [x, , w] = ZONES[id].view; return x + w / 2; }
    const shiftOf = id => clamp(centerOf(id) * view.rect.w - view.W / 2, 0, Math.max(0, view.rect.w - view.W));
    /** Полоса, в которой должны поместиться подписи зоны. */
    const spanOf = room => { const from = view.carousel && !view.zoom ? shiftOf(room.id) : 0; return [from, from + view.W]; };
    function markSlide() { for (const room of list) if (room.id === view.slide) room.dot.setAttribute("aria-current", "true"); else room.dot.removeAttribute("aria-current"); }
    function slideTo(id, smooth) {
      if (track.scrollTo) track.scrollTo({left: shiftOf(id), behavior: smooth ? "smooth" : "auto"});
      view.aim = smooth ? id : null;
    }
    track.addEventListener("scroll", () => {
      if (!view.carousel || view.zoom || !view.W) return;
      const far = id => Math.abs(track.scrollLeft - shiftOf(id)), id = R.ROOM_IDS.reduce((best, item) => far(item) < far(best) ? item : best);
      // Пока плавно едем к выбранной зоне, промежуточные не отмечаем.
      if (view.aim && id !== view.aim) return;
      view.aim = null;
      if (id === view.slide || far(id) === far(view.slide)) return;
      view.slide = id; view.picked = true;
      markSlide();
    }, {passive: true});
    const active = () => view.zoom ? [rooms[view.zoom]] : list;

    // ---------- Место и вид персонажа ----------
    /** Узел стоит в процентах на своём месте, движение добавляет сдвиг: так браузеру не нужно пересчитывать раскладку. */
    function place(node, m, anchor) {
      const [left, top] = project(m.x, m.y, m.z || 0), w = view.rect.w;
      const x = (left - anchor.left) / 100 * w, y = (top - anchor.top) / 100 * w * GEO.ratio;
      node.style.transform = "translate(" + x.toFixed(1) + "px," + y.toFixed(1) + "px)" + (node === m.label ? "" : " translate(-50%,-80.9%)");
      if (node !== m.label) { const z = String(depth(m.x, m.y)); if (node.style.zIndex !== z) node.style.zIndex = z; }
    }
    function face(m, mood) {
      if (m.mood === mood) return;
      m.mood = mood;
      for (const node of Array.from(m.body.children)) if (node !== m.front && node !== m.sheet) node.remove();
      for (const node of R.faceNodes(m.kind, mood)) m.body.appendChild(node);
      m.eyes = m.body.querySelectorAll(".shtab-eyes"); m.typing = m.body.querySelectorAll(".shtab-type"); m.eyeAt = "";
    }
    /** Лист шагов грузится при первом появлении облика; пока его нет, агент остаётся лицом к вам. */
    function sheetReady(look) {
      if (!sheets[look] && global.Image) { sheets[look] = new global.Image(); sheets[look].src = R.image("w2-" + look); }
      return Boolean(sheets[look] && sheets[look].complete && sheets[look].naturalWidth);
    }
    function wear(m, pose, t) {
      const side = pose.sheet && sheetReady(m.look) ? pose.sheet : null;
      if (m.side !== Boolean(side)) { m.side = Boolean(side); m.el.classList.toggle("shtab-char--side", m.side); if (side) m.sheet.style.backgroundImage = R.cssUrl("w2-" + m.look); }
      if (side) {
        const key = side.join() + (pose.flip ? "f" : "");
        if (m.sheetAt !== key) { m.sheetAt = key; m.sheet.style.backgroundPosition = side[1] * 20 + "% " + side[0] * 50 + "%"; m.sheet.style.transform = pose.flip ? "scaleX(-1)" : ""; }
      } else {
        face(m, pose.mood || "open");
        const blink = m.mood === "open" || m.mood === "work" || m.mood === "talk" ? (t + m.soul.seed) % 4.6 > 4.46 : false;
        const at = "translate(" + Math.round(pose.eye || 0) + " " + Math.round((pose.up || 0) + (blink ? 20 : 0)) + ")" + (blink ? " scale(1 .1)" : "");
        if (m.eyeAt !== at) { m.eyeAt = at; for (const node of m.eyes) node.setAttribute("transform", at); }
        if (m.typing.length) { const lit = Math.floor(t * 3) % 3; if (m.lit !== lit) { m.lit = lit; m.typing.forEach((node, i) => node.setAttribute("opacity", i % 3 === lit ? "1" : ".3")); } }
      }
      m.pose = pose;
      m.body.style.transform = "translate(" + (pose.tx || 0).toFixed(1) + "%," + (pose.ty || 0).toFixed(1) + "%) rotate(" + (pose.rot || 0).toFixed(1) + "deg) scale(" + (pose.sx || 1).toFixed(3) + "," + (pose.sy || 1).toFixed(3) + ")";
      const name = pose.prop ? pose.prop[0] : "";
      if (m.holds !== name) { m.holds = name; m.prop.replaceChildren(...(name ? [picture(PROPS[name], 40)] : [])); }
      if (name) { const [, x, y, rot, size] = pose.prop; m.prop.style.transform = "translate(" + (x / 0.24).toFixed(0) + "%," + (y / 0.24).toFixed(0) + "%) rotate(" + (rot || 0).toFixed(1) + "deg) scale(" + (size || 1).toFixed(2) + ")"; }
    }
    function puff(x, y, z, size, mark) {
      const node = el("span", "shtab-puff", {"aria-hidden": "true"}), [left, top] = project(x + 0.3, y, (z || 0) + 0.75 * size);
      node.textContent = mark;
      node.style.left = left + between(-1, 1) + "%"; node.style.top = top + "%";
      world.appendChild(node);
      later(2100, () => node.remove());
    }

    // ---------- Что делать дальше ----------
    const stepDown = m => m.z > 0.1 && m.spot && m.spot.via ? [["hop", ...m.spot.via, 0]] : [];
    const busyWith = (m, deed) => m.queue[0] && m.queue[0][0] === deed;
    // Для небольших групп проверяем расстояние в проекции камеры, а не только на полу.
    function tooClose(m, x, y, z = 0) {
      const all = everyone();
      if (all.length > 10) return false;
      const size = m.anchor.width / 100;
      return all.some(o => {
        if (o === m) return false;
        const [a, b] = o.to || [o.x, o.y];
        return Math.abs(x + y - a - b) * GEO.dx < size * 0.79
          && Math.abs((x - y - a + b) * GEO.dy - (z - o.z) * GEO.dz) * GEO.ratio < size * 0.9;
      });
    }
    /** На общий ковёр ходят, только пока видна вся комната и агент свободен. */
    const mayRoam = m => !view.zoom && !view.carousel && m.activity === "idle";
    function freeSpot(room, m) {
      const others = everyone().filter(o => o !== m).map(o => o.to || [o.x, o.y]), [x0, y0, x1, y1] = mayRoam(m) && Math.random() < 0.45 ? COMMONS : ZONES[room.id].floor;
      for (let i = 0; i < 24; i++) {
        const x = between(x0, x1), y = between(y0, y1);
        const covers = i < 20 && tooClose(m, x, y);
        if (!covers && !others.some(([a, b]) => Math.hypot(a - x, b - y) < 1.9) && !blocked(x, y, 0.55)) return [x, y];
      }
      return m.home;
    }
    function decide(room, m) {
      const status = m.activity, team = everyone(), queue = stepDown(m);
      m.spot = null; m.to = null; m.second = false;
      if (status === "waiting") return [["do", "ask", 1e9]];
      if (status !== "working" && status !== "idle") {
        m.to = m.home;
        if (Math.hypot(m.x - m.home[0], m.y - m.home[1]) > 0.1 || m.z > 0.1) queue.push(["go", ...m.home]);
        queue.push(["do", status === "stale" ? "nap" : "off", 1e9]);
        return queue;
      }
      const work = status === "working", choices = work ? m.soul.work : m.soul.rest;
      let deed = work && m.last !== "type" && Math.random() < 0.62 ? "type" : choices[Math.floor(Math.random() ** 1.5 * choices.length)];
      if (deed === m.last && deed !== "type") deed = pick(choices);
      for (let i = 0; i < 8; i++, deed = work ? pick(["think", "search", "check", "laptop"]) : pick(choices)) {
        const [kind, low, high] = DEEDS[deed], time = between(low, high);
        if (kind) {
          const free = SPOTS[room.id].concat(mayRoam(m) ? SHARED_SPOTS : []).filter(spot => spot.k === kind && !team.some(o => o !== m && o.spot === spot));
          if (!free.length) continue;
          const spaced = free.filter(spot => !tooClose(m, spot.x, spot.y, spot.z));
          if (!spaced.length && i < 6) continue;
          const spot = pick(spaced.length ? spaced : free);
          m.last = deed; m.spot = spot; m.to = [spot.x, spot.y];
          if (spot.via) queue.push(["go", ...spot.via], ["hop", spot.x, spot.y, spot.z]); else queue.push(["go", spot.x, spot.y]);
          if (spot.d !== undefined) queue.push(["turn", spot.d]);
          queue.push(["do", deed === "seat" ? pick(["relax", "relax", "read"]) : deed, time]);
          if (deed === "coffee") { const away = freeSpot(room, m); m.to = away; queue.push(["free"], ["go", ...away], ["do", "sip", between(6, 10)]); }
          return queue;
        }
        if (deed === "petcat") {
          const near = inside(ZONES[room.id].floor, cat.x, cat.y) || mayRoam(m) && inside(COMMONS, cat.x, cat.y);
          if (!near || cat.z > 0.1 || busyWith(cat, "go") || tooClose(m, cat.x - 0.55, cat.y - 0.75)) continue;
          cat.queue = [["loaf", 7]]; cat.t0 = 0; m.last = deed;
          queue.push(["go", cat.x - 0.55, cat.y - 0.75], ["do", "petcat", time]);
          return queue;
        }
        if (deed === "chat") {
          const pals = team.filter(o => o !== m && o.room === room && o.agent.status === "idle" && !(o.z > 0.1) && busyWith(o, "do") && !["chat", "coffee", "cheer"].includes(o.queue[0][1]));
          if (!pals.length) continue;
          const pal = pick(pals), gap = 1.55 * m.size, spot = [pal.x + gap, pal.y + gap];
          if (!inside(ZONES[room.id].floor, ...spot) && !(mayRoam(m) && inside(COMMONS, ...spot)) || blocked(spot[0], spot[1], 0.5) || tooClose(m, ...spot)) continue;
          m.last = deed; m.to = spot; pal.queue = [["do", "chat", time + 5]]; pal.t0 = 0; pal.second = true;
          queue.push(["go", ...spot], ["do", "chat", time]);
          return queue;
        }
        m.last = deed;
        const away = deed === "wander" || Math.random() < 0.55 || m.z > 0.1 ? freeSpot(room, m) : null;
        if (away) { m.to = away; queue.push(["go", ...away]); }
        queue.push(["do", deed === "wander" ? pick(["look", "wave", "stretch"]) : deed, time]);
        return queue;
      }
      queue.push(["do", work ? "laptop" : "look", between(6, 10)]);
      return queue;
    }

    // ---------- Шаг времени ----------
    function stepMen(room, t, dt) {
      const team = everyone();
      for (const m of room.team) {
        if (m.born) {
          // Первый кадр: все уже при деле, никто не идёт строем от двери.
          m.born = false; m.queue = decide(room, m);
          const first = m.queue.findIndex(item => item[0] === "do");
          for (const [kind, x, y, z] of m.queue.slice(0, first)) { if (kind === "go" || kind === "hop") { m.x = x; m.y = y; if (kind === "hop") m.z = z; } if (kind === "turn") m.d = x; }
          m.queue = m.queue.slice(first);
        }
        if (!m.queue.length) { m.queue = decide(room, m); m.t0 = 0; }
        const item = m.queue[0], next = () => { m.queue.shift(); m.t0 = 0; m.from = null; m.path = null; };
        m.t0 += dt;
        let pose = {mood: "open"};
        if (item[0] === "go") {
          m.path ??= route(m.x, m.y, item[1], item[2], GAP, team.filter(o => o !== m && !(o.z > 0.1) && !busyWith(o, "go")));
          if (!m.path) { next(); continue; }
          const ux = [1, 0, 0, -1][m.d], uy = [0, -1, 1, 0][m.d];
          const stop = m.v > 0.05 && team.some(o => o !== m && !(o.z > 0.1) && (o.x - m.x) * ux + (o.y - m.y) * uy > 0 && Math.hypot(o.x - m.x - ux * 0.7, o.y - m.y - uy * 0.7) < 0.95 && (!busyWith(o, "go") || team.indexOf(o) < team.indexOf(m)));
          if (stop) {
            m.v = Math.max(0, m.v - 6 * dt); m.wait = (m.wait || 0) + dt;
            if (m.wait > 0.7) { m.wait = 0; m.path = null; m.stuck = (m.stuck || 0) + 1; if (m.stuck > 2) { m.stuck = 0; m.queue = [["do", "look", 1.5]]; m.t0 = 0; } }
          } else {
            const gone = walk(m, m.path, m.soul.speed * (m.agent.status === "working" ? 1.12 : 1), 3.2, dt);
            if (gone === null) next(); else { m.phase += gone * 4.8 / m.size; if (gone > 0) m.stuck = 0; }
          }
          const k = clamp(m.v / 1.2);
          pose = m.v < 0.06 ? {mood: m.agent.status === "waiting" ? "wait" : "open"} : {sheet: STEPS[m.d][Math.floor(m.phase) % 4], ty: -1.8 * Math.abs(sin(m.phase * 1.57)) * k, rot: 1.7 * sin(m.phase * 1.57) * k, mood: "open"};
        } else if (item[0] === "hop") {
          m.from ??= [m.x, m.y, m.z];
          const q = clamp(m.t0 / 0.62), k = ease(q), [x, y, z] = m.from;
          m.x = x + (item[1] - x) * k; m.y = y + (item[2] - y) * k; m.z = z + (item[3] - z) * k + sin(q * Math.PI) * 0.62;
          m.d = Math.abs(item[1] - x) > Math.abs(item[2] - y) ? (item[1] > x ? SE : NW) : (item[2] > y ? NE : SW);
          pose = {sheet: STEPS[m.d][1], sy: q < 0.15 ? 0.94 : 1.03};
          if (q === 1) { m.z = item[3]; next(); }
        } else if (item[0] === "turn") { m.d = item[1]; next(); pose = {sheet: back(m)}; }
        else if (item[0] === "free") { m.spot = null; next(); pose = {mood: "happy"}; }
        else {
          pose = POSES[item[1]](m.t0, m.soul.seed, m, item[2]);
          const soft = clamp(m.t0 / 0.35);
          for (const key of ["tx", "ty", "rot"]) if (pose[key]) pose[key] *= soft;
          if (pose.puff && t - (m.puffed || 0) > pose.puff[1]) { m.puffed = t; puff(m.x, m.y, m.z, m.size * 1.2, pose.puff[0]); }
          if (m.t0 > item[2]) next();
        }
        wear(m, pose, t); place(m.el, m, m.anchor); place(m.label, m, m.anchor);
      }
    }
    function catPlan() {
      const all = everyone(), spot = () => { for (let i = 0; i < 20; i++) { const x = between(-6.6, 8), y = between(-8.2, 6); if (!blocked(x, y, 0.4) && !all.some(m => Math.hypot(m.x - x, m.y - y) < 1.1)) return [x, y]; } return [3.2, -7]; };
      const pals = all.filter(m => !(m.z > 0.1) && busyWith(m, "do") && !m.side), dice = Math.random(), down = cat.z > 0.1 ? [["jump", ...cat.step, 0]] : [];
      if ((cat.love || dice < 0.3) && pals.length) { const pal = pick(pals); cat.love = false; return [...down, ["go", pal.x - 0.3, pal.y - 0.6 * pal.size, 1.5], ["face"], ["rub", between(3, 4.4)]]; }
      if (dice < 0.5) return [...down, ["go", ...cat.step], ["jump", ...cat.top], ...pick([[["sleep", between(14, 24)]], [["loaf", between(12, 20)]], [["wash", 5], ["sit", between(7, 12)]], [["stretch", 2.2], ["sleep", between(12, 20)]]])];
      if (dice < 0.66) { const out = [...down]; for (let i = 0; i < 3; i++) { const [x, y] = spot(); out.push(["yarn", x + 0.62, y], ["go", x, y, 2.6], ["face"], ["play", between(1.4, 2.4)]); } return [...out, ["yarn"], ["sit", 2]]; }
      if (dice < 0.84) return [...down, ["go", ...spot()], ["face"], ["stretch", 2.8], ["wash", between(4, 6)], ["loaf", between(4, 8)]];
      return [...down, ["go", ...spot()], ["face"], [pick(["sit", "loaf", "wash"]), between(8, 14)]];
    }
    function showCat(row, frame, flip) {
      const w = view.rect.w, [left, top] = project(cat.x + (cat.shift || 0), cat.y, cat.z), key = row + "," + frame + "," + flip;
      cat.el.style.transform = "translate(" + (left / 100 * w).toFixed(1) + "px," + (top / 100 * w * GEO.ratio).toFixed(1) + "px) translate(-50%,-74.8%)";
      const z = String(depth(cat.x, cat.y) + (cat.z > 0.1 ? 8 : row === 2 && frame < 6 ? 10 : 2));
      if (cat.el.style.zIndex !== z) cat.el.style.zIndex = z;
      if (cat.key !== key) { cat.key = key; cat.art.style.backgroundPosition = frame / 7 * 100 + "% " + row / 4 * 100 + "%"; cat.art.style.transform = flip < 0 ? "scaleX(-1)" : ""; }
    }
    function yarnAt(x, y, z) {
      if (x === undefined) { if (cat.ball) cat.ball.remove(); cat.ball = null; cat.yarn = null; return; }
      if (!cat.ball) { cat.ball = el("span", "shtab-yarn", {"aria-hidden": "true"}); cat.ball.appendChild(picture(PROPS.yarn, 40)); world.appendChild(cat.ball); }
      const w = view.rect.w, [left, top] = project(x, y, z || 0);
      cat.ball.style.transform = "translate(" + (left / 100 * w).toFixed(1) + "px," + (top / 100 * w * GEO.ratio).toFixed(1) + "px) translate(-50%,-90%)";
      cat.ball.style.zIndex = String(depth(x, y) + 3);
    }
    function stepCat(t, dt) {
      if (!cat.queue.length || (cat.love && !busyWith(cat, "rub") && !busyWith(cat, "jump") && !busyWith(cat, "go"))) { if (cat.love) yarnAt(); cat.queue = catPlan(); cat.love = false; cat.t0 = 0; cat.path = cat.from = null; cat.shift = 0; }
      const [kind, a, b, c] = cat.queue[0], next = () => { cat.queue.shift(); cat.t0 = 0; cat.path = null; cat.from = null; cat.puffed = 0; };
      const mark = (sign, every) => { if (cat.t0 > 0.5 && cat.t0 - (cat.puffed || -9) > every) { cat.puffed = cat.t0; puff(cat.x - (sign === "♥" ? 1 : 0), cat.y - (sign === "♥" ? 0.7 : 0), cat.z, 1.3, sign); } };
      cat.t0 += dt;
      let row = 3, frame = 0, flip = 1;
      if (kind === "go") {
        cat.path ??= route(cat.x, cat.y, a, b, 0.32, everyone().filter(m => !(m.z > 0.1)).map(m => ({x: m.x, y: m.y, r: 0.95})));
        const gone = cat.path ? walk(cat, cat.path, c || 1.45, 4.5, dt) : null;
        if (gone === null) next();
        else { cat.steps = (cat.steps || 0) + gone * 6.6; row = cat.d === SE || cat.d === SW ? 0 : 1; frame = Math.floor(cat.steps) % 8; flip = cat.d === SE || cat.d === NE ? 1 : -1; }
      } else if (kind === "face") next();
      else if (kind === "yarn") {
        if (a === undefined) { yarnAt(); next(); }
        else { cat.from ??= cat.yarn || [cat.x + 0.8, cat.y + 0.8]; const k = clamp(cat.t0 / 0.7), q = 1 - (1 - k) ** 3; yarnAt(cat.from[0] + (a - cat.from[0]) * q, cat.from[1] + (b - cat.from[1]) * q); if (k === 1) { cat.yarn = [a, b]; next(); } }
      } else if (kind === "rub") { row = 2; frame = Math.floor(cat.t0 * 7) % 6; cat.shift = sin(cat.t0 * 2.2) * 0.3; mark("♥", 1); if (cat.t0 > a) { cat.shift = 0; next(); } }
      else if (kind === "play") { row = 4; frame = 4 + Math.floor(cat.t0 * 4.5) % 2; if (cat.yarn) { const k = 0.13 * Math.max(0, sin(cat.t0 * 14)); yarnAt(cat.yarn[0] + k, cat.yarn[1], k * 0.8); } if (cat.t0 > a) next(); }
      else if (kind === "jump") {
        cat.from ??= [cat.x, cat.y, cat.z];
        const k = clamp(cat.t0 / 0.66), q = ease(k), [x, y, z] = cat.from;
        cat.x = x + (a - x) * q; cat.y = y + (b - y) * q; cat.z = z + (c - z) * q + sin(k * Math.PI) * 0.8;
        row = b > y ? 1 : 0; frame = 2; flip = a + b > x + y ? 1 : -1;
        if (k === 1) { cat.z = c; next(); }
      } else {
        [row, frame] = kind === "sleep" ? [2, 6 + Math.floor(cat.t0 * 0.8) % 2] : kind === "wash" ? [4, Math.floor(cat.t0 * 3.2) % 2] : kind === "stretch" ? [4, 2 + (cat.t0 % 1.4 > 0.5 ? 1 : 0)] : kind === "loaf" ? [4, 6 + Math.floor(cat.t0 * 0.9) % 2] : [3, cat.t0 % 3 > 2.8 ? 3 : Math.floor(cat.t0 * 1.6) % 3];
        if (kind === "sleep") mark("z", 2.2);
        if (cat.t0 > a) next();
      }
      showCat(row, frame, flip);
    }

    // ---------- Подписи без наложений ----------
    const sizeOf = item => { if (!item.size) { item.size = [item.el.offsetWidth || 0, item.el.offsetHeight || 0]; item.at = null; } return item.size; };
    const cross = (a, b, pad) => a[0] < b[2] + pad && b[0] < a[2] + pad && a[1] < b[3] + pad && b[1] < a[3] + pad;
    function fixedBoxes(shown) {
      if (view.fixed) return view.fixed;
      const boxes = [], {x, y} = view.rect;
      if (!view.zoom) for (const {plate: p} of shown) if (p.offsetWidth) boxes.push([x + p.offsetLeft - p.offsetWidth / 2, y + p.offsetTop, x + p.offsetLeft + p.offsetWidth / 2, y + p.offsetTop + p.offsetHeight]);
      if (!view.narrow) boxes.push([weatherBtn.offsetLeft, weatherBtn.offsetTop, weatherBtn.offsetLeft + weatherBtn.offsetWidth, weatherBtn.offsetTop + weatherBtn.offsetHeight]);
      return view.fixed = boxes;
    }
    // Непрозрачные части переднего вида и листа шагов относительно опоры (50%, 80,9%).
    // Запас на поворот, прыжок и увеличение при наведении нужен и для чужой подписи.
    function silhouette(m, x, y, size) {
      const pose = m.pose || {}, turn = Math.abs((pose.rot || 0) * Math.PI / 180);
      const half = m.kind === "duet" ? 0.41 : 0.345, height = m.kind === "chat" ? 0.52 : 0.68;
      const w = 1.06 * half * (pose.sx || 1), h = 1.06 * height * (pose.sy || 1);
      const dx = (pose.tx || 0) / 100, dy = (pose.ty || 0) / 100;
      const width = w + h * turn + Math.abs(dx);
      const top = Math.max(height, h + w * turn - dy);
      const bottom = (m.side ? 0.1 : 0.035) + w * turn + Math.max(0, dy);
      return [x - width * size, y - top * size, x + width * size, y + bottom * size];
    }
    // В каждой строке проверяем ближайшую свободную точку слева и справа.
    // Достаточно строк у границ препятствий. Перебора пикселей и чтения DOM в поиске нет.
    function findPlace(man, item, busy, above, reach) {
      const [w, h] = sizeOf(item), gap = 3, [from, to] = man.span;
      if (!w || !h || w > view.W - 8) return null;
      const x0 = man.x - w / 2, y0 = above ? man.box[1] - gap - h : man.box[3] + gap;
      const minY = view.zoom ? 50 : 3, maxY = view.H - h - 3;
      let best = null, low = reach;
      function consider(x, y, bonus = 0) {
        // Имя лучше сдвинуть вбок, чем вниз: там чаще стоит другой агент.
        const cost = Math.abs(x - x0) + Math.abs(y - y0) * (above ? 1.15 : 1.7) - bonus;
        if (cost >= low || x < from + 4 || x + w > to - 4 || y < minY || y > maxY) return;
        const box = [x, y, x + w, y + h];
        if (busy.some(other => cross(box, other, gap - 0.01))) return;
        best = box; low = cost;
      }
      if (item.at) consider(man.x + item.at[0], man.y + item.at[1], 7);
      const center = clamp(x0, from + 4, to - w - 4);
      const row = y => {
        if (y < minY || y > maxY || Math.abs(y - y0) * 1.15 >= low) return;
        // busy упорядочен слева направо. Объединяем занятые интервалы в этой строке.
        let start = from + 4;
        for (const other of busy) {
          if (y + h + gap <= other[1] + 0.01 || y >= other[3] + gap - 0.01) continue;
          const end = other[0] - w - gap;
          if (start <= end) {
            consider(clamp(center, start, end), y);
            if (end >= center) return;
          }
          start = Math.max(start, other[2] + gap);
        }
        consider(Math.max(start, center), y);
      };
      consider(center, y0);
      if (low > 0) row(clamp(y0, minY, maxY));
      if (low > 0) for (const other of busy) {
        row(other[1] - h - gap);
        row(other[3] + gap);
      }
      return best;
    }
    function tidy(shown) {
      if (!view.W) return;
      const busy = fixedBoxes(shown).slice(), men = [];
      const {x, y, w} = view.rect, h = w * GEO.ratio / 100, [u, v] = project(cat.x + (cat.shift || 0), cat.y, cat.z), cx = x + w * u / 100, cy = y + h * v;
      busy.push([cx - w * 0.045, cy - w * 0.06, cx + w * 0.045, cy + w * 0.012]);
      for (const room of shown) {
        const span = spanOf(room);
        for (const m of room.team) {
          const [left, top] = project(m.x, m.y, m.z), size = w * m.anchor.width / 100;
          const px = x + w * left / 100, py = y + h * top;
          const box = silhouette(m, px, py, size);
          busy.push(box);
          men.push({m, x: px, y: py, box, span});
        }
      }
      busy.sort((a, b) => a[0] - b[0]);
      const put = (man, item, box) => {
        hide(item, !box);
        if (!box) { item.at = null; return; }
        let i = busy.length;
        while (i && busy[i - 1][0] > box[0]) i--;
        busy.splice(i, 0, box);
        item.at = [box[0] - man.x, box[1] - man.y];
        const at = "translate(" + Math.round(item.at[0]) + "px," + Math.round(item.at[1]) + "px)";
        if (item.css !== at) { item.css = at; item.el.style.transform = at; }
      };
      // Сначала имена, потом облачка. Имя остаётся у ног, в тесноте переходим к инициалам.
      for (const man of men) {
        const {tag, short, count} = man.m;
        const fits = sizeOf(tag)[1] <= 42, near = fits && findPlace(man, tag, busy, false, count > 8 ? 22 : 80);
        // Под котом или соседом имя читается как чужое, а сокращать рано: сначала пробуем над головой.
        const far = near ? near[1] - man.box[3] > 30 : count <= 8;
        const full = fits && far && findPlace(man, tag, busy, true, 24) || near;
        put(man, tag, full);
        put(man, short, full ? null : findPlace(man, short, busy, false, Infinity));
      }
      for (const man of men) {
        const {say, label} = man.m;
        const box = !say.off && !say.empty && findPlace(man, say, busy, true, 44);
        put(man, say, box);
        label.classList.toggle("shtab-label--solo", !box);
      }
    }
    function hide(item, on) { if (item.folded !== on) { item.folded = on; item.el.classList.toggle("shtab-fold", on); } }

    // ---------- Рисование ----------
    const contextOf = canvas => canvas.getContext ? canvas.getContext("2d") : null;
    const clock = () => { const value = opts.now ? opts.now() : Date.now(); return new Date(value); };
    function stepWeather(t) {
      const dt = clamp(t - sky.last, 0, 1); sky.last = t;
      if (!sky.chosen) { if (!sky.next) sky.next = t + WEATHER_SECONDS; else if (t > sky.next) { sky.now = CALM[(CALM.indexOf(sky.now) + 1) % CALM.length]; sky.next = t + WEATHER_SECONDS; } }
      for (const id of WEATHER) { const to = id === sky.now ? 1 : 0, from = sky.mix[id]; sky.mix[id] = view.motion === "on" ? from + Math.sign(to - from) * Math.min(Math.abs(to - from), dt / 2.2) : to; }
      weatherText();
    }
    function weatherText() {
      const date = clock(), time = String(date.getHours()).padStart(2, "0") + ":" + String(date.getMinutes()).padStart(2, "0");
      const text = tr`${time} · погода для вида: ${weatherName(sky.now)}`;
      if (sky.text === text) return;
      sky.text = text; view.fixed = null;
      weatherBtn.textContent = text;
      weatherBtn.title = tr("Время настоящее. Погода за окнами нарисована для вида, это не прогноз. Нажмите, чтобы сменить.");
      weatherBtn.setAttribute("aria-label", text + ". " + weatherBtn.title);
    }
    weatherBtn.addEventListener("click", () => {
      sky.chosen = true; sky.now = WEATHER[(WEATHER.indexOf(sky.now) + 1) % WEATHER.length];
      if (view.motion === "still") still(); else weatherText();
    });
    const WINDOW_HEIGHT = {dot: 300, pc: 264, duet: 484}, CITY = {dot: 3, pc: 12, duet: 8};
    function drawWindow({id, canvas}, t) {
      const c = contextOf(canvas), win = QUADS["win_" + id];
      if (!c) return;
      const b = boxOf(win), kx = canvas.width / b.w, ky = canvas.height / b.h, [a, x, y] = win.map(p => [(p[0] - b.x) * kx, (p[1] - b.y) * ky]), W = 300, H = WINDOW_HEIGHT[id], date = clock();
      c.setTransform((x[0] - a[0]) / W, (x[1] - a[1]) / W, (y[0] - a[0]) / H, (y[1] - a[1]) / H, a[0], a[1]);
      c.save(); c.beginPath(); c.rect(0, 0, W, H); c.clip();
      drawSky(c, W, H, t, date.getHours() + date.getMinutes() / 60, sky.mix, CITY[id]);
      c.restore();
    }
    const CODE = ["#e8957a", "#f6ead4", "#e0a747", "#a9bbcb", "#b3bd86", "#d9b48f"];
    /** Экран уже вылеплен тёмным и с бликом, поэтому рисуем прямо по нему, без подложки. */
    function drawScreens(t) {
      const c = contextOf(screen);
      if (!c) return;
      const k = screen.width / 1000, tall = 1000 * GEO.ratio, face = global.getComputedStyle ? (view.font ||= global.getComputedStyle(root).fontFamily) : "sans-serif";
      c.setTransform(1, 0, 0, 1, 0, 0); c.clearRect(0, 0, screen.width, screen.height); c.setTransform(k, 0, 0, k, 0, 0);
      drawGlow(c, t, view.theme === "day" ? 0.3 : 1);
      const on = (name, w, h, paint) => {
        const [a, b, d] = QUADS[name].map(([x, y]) => [x * 1000 * k, y * tall * k]);
        c.save(); c.setTransform((b[0] - a[0]) / w, (b[1] - a[1]) / w, (d[0] - a[0]) / h, (d[1] - a[1]) / h, a[0], a[1]);
        c.beginPath(); c.rect(0, 0, w, h); c.clip(); paint(); c.restore();
      };
      // Строки кода бегут, только пока в зоне кто-то работает. Иначе на мониторе ждёт курсор.
      const code = (room, name, w, h, speed, seed) => on(name, w, h, () => {
        const size = 9;
        if (!room.working) { c.fillStyle = CODE[0]; c.fillRect(size, size, size * 0.6, size * 0.22); if (t % 1.2 < 0.6) c.fillRect(size * 2, size * 0.7, size * 0.45, size * 0.8); return; }
        const step = size * 1.5, rows = Math.floor((h - size) / step), head = t * speed * 2.2, first = Math.max(0, Math.floor(head) - rows + 2);
        for (let i = 0; i < rows && first + i <= head; i++) {
          const n = first + i, last = n === Math.floor(head), edge = last ? (head % 1) * w : w, y = size * 0.8 + i * step;
          let x = size + Math.floor(rn(n + seed) * 4) * size * 1.2;
          for (let j = 0; j < 4 && rn(n * 7 + j + seed) > 0.16; j++) { const len = (1.4 + rn(n * 3 + j * 5 + seed) * 4.6) * size; if (x + len > w - size) break; if (x < edge) { c.fillStyle = CODE[Math.floor(rn(n + j * 11 + seed) * 6)]; c.fillRect(x, y, Math.min(len, edge - x), size * 0.62); } x += len + size * 0.6; }
        }
      });
      // Грифельная доска зоны: имена и статусы по очереди.
      const board = (room, w, h) => on("names_" + room.id, w, h, () => {
        const items = room.board;
        if (!items.length) return;
        const item = items[Math.floor(t / 5) % items.length], tone = {waiting: "#f2a489", working: "#c3cf9a", idle: "#eec77c"}[item.tone] || "#b9aa98";
        let size = 58, lines = [];
        for (; size >= 26; size -= 4) { c.font = "700 " + size + "px " + face; lines = wrap(c, item.name, w - 44); if (lines.length * size * 1.1 + 58 <= h && lines.every(line => c.measureText(line).width <= w - 40)) break; }
        c.textBaseline = "top"; c.fillStyle = "#f6ead4";
        const fit = Math.max(1, Math.floor((h - 58) / (size * 1.1)));
        lines.slice(0, fit).forEach((line, i) => c.fillText(line, 22, 12 + i * size * 1.1));
        let small = 42;
        do { c.font = "600 " + small + "px " + face; small -= 2; } while (small > 18 && c.measureText(item.state).width > w - 44);
        c.fillStyle = tone; c.fillText(item.state, 22, h - 54);
      });
      const {dot, pc, duet} = rooms;
      board(pc, 440, 190); board(dot, 350, 190); board(duet, 456, 175);
      code(pc, "main", 250, 149, 1, 3); code(pc, "side", 120, 130, 0.8, 21); code(dot, "dot", 180, 113, 0.9, 31); code(duet, "duet1", 160, 115, 0.9, 83); code(duet, "duet2", 160, 115, 0.7, 55);
    }
    function wrap(c, text, width) {
      const out = [""];
      for (const word of text.split(" ")) { const longer = out.at(-1) ? out.at(-1) + " " + word : word; if (!out.at(-1) || c.measureText(longer).width <= width) out[out.length - 1] = longer; else out.push(word); }
      return out;
    }
    /** Гирлянда, огоньки серверов и пар над кружками. */
    function drawGlow(c, t, dim) {
      const tall = 1000 * GEO.ratio;
      for (const [i, [x, y]] of MARKS.bulb.entries()) {
        const k = 0.5 + 0.5 * sin(t * 1.3 + i * 1.9), r = 9 + 3 * k, halo = c.createRadialGradient(x * 1000, y * tall, 0, x * 1000, y * tall, r);
        halo.addColorStop(0, "rgba(255,222,160," + 0.45 * k * dim + ")"); halo.addColorStop(1, "rgba(255,190,110,0)");
        c.fillStyle = halo; c.fillRect(x * 1000 - r, y * tall - r, r * 2, r * 2);
      }
      for (const [i, [x, y]] of MARKS.led.entries()) if (rn(Math.floor(t * 2 + rn(i) * 9) + i * 5) > 0.6) { c.fillStyle = ["#fff0c8", "#ffc9ae", "#eaf6d2"][i % 3]; c.beginPath(); c.arc(x * 1000, y * tall, 1.5, 0, 7); c.fill(); }
      c.lineWidth = 1.5; c.lineCap = "round";
      for (const [i, [x, y]] of MARKS.mug.entries()) for (let j = 0; j < 2; j++) {
        const u = (t * 0.3 + j * 0.5 + i * 0.3) % 1;
        c.strokeStyle = "rgba(255,250,240," + 0.5 * sin(u * Math.PI) + ")"; c.beginPath();
        for (let n = 0; n <= 14; n++) c.lineTo(x * 1000 + (j ? 2 : -1.2) + sin(n * 0.34 + t * 2 + i) * 0.9 * (1 + u), y * tall - 1 - u * 10 - n * 0.6);
        c.stroke();
      }
    }
    /** Воздух вокруг комнаты: редкие пылинки. Мягкое пятно света — в CSS, оно не двигается. */
    function drawAir(t) {
      const c = contextOf(air), W = air.width, H = air.height, day = view.theme === "day";
      if (!c || !W) return;
      c.clearRect(0, 0, W, H);
      for (let i = 0; i < (W <= 700 ? 12 : 26); i++) {
        const x = (rn(i + 0.3) * W + sin(t * 0.3 + i) * 18 + W) % W, y = H + 20 - ((rn(i + 0.6) * (H + 40) + t * (4 + rn(i) * 8)) % (H + 40)), a = (0.25 + 0.55 * Math.abs(sin(t * (0.4 + rn(i + 0.2)) + i))) * (day ? 0.22 : 0.4);
        c.fillStyle = day ? "rgba(159,68,38," + a + ")" : "rgba(246,220,180," + a + ")"; c.beginPath(); c.arc(x, y, 0.8 + rn(i + 0.8) * 1.6, 0, 7); c.fill();
      }
    }

    // ---------- Такт ----------
    function frame(ms) {
      view.frame = 0;
      if (!running()) return;
      const t = ms / 1000 + 6, shown = active();
      view.t = t;
      if (t - view.move >= 0.03) { const dt = Math.min(0.1, t - view.move); view.move = t; for (const room of list) stepMen(room, t, dt); stepCat(t, dt); }
      if (view.dirty || t - view.sky >= 0.09) { view.sky = t; stepWeather(t); for (const item of windows) drawWindow(item, t); }
      if (view.dirty || view.move === t || !view.fixed) tidy(shown);
      if (view.dirty || t - view.screens >= 0.16) { view.screens = t; drawScreens(t); }
      if (view.dirty || t - view.air >= 0.1) { view.air = t; drawAir(t); }
      view.dirty = false;
      view.frame = global.requestAnimationFrame(frame);
    }
    /** Один неподвижный кадр: все на своих местах, лица по статусу, кот спит. */
    function still() {
      if (view.dead || view.motion !== "still") return;
      const shown = active();
      stepWeather(sky.last);
      for (const m of everyone()) {
        comeHome(m);
        bubble(m); wear(m, {mood: R.moodOf(m.activity)}, 1); place(m.el, m, m.anchor); place(m.label, m, m.anchor);
      }
      yarnAt(); cat.queue = []; [cat.x, cat.y, cat.z] = cat.top; showCat(2, 6, 1);
      for (const item of windows) drawWindow(item, 9);
      drawScreens(9);
      tidy(shown); drawAir(9);
      view.dirty = true;
    }
    const running = () => view.motion === "on" && view.seen && !view.dead && view.W > 0;
    function run() {
      if (running()) { if (!view.frame && global.requestAnimationFrame) view.frame = global.requestAnimationFrame(frame); }
      else if (view.frame) { global.cancelAnimationFrame(view.frame); view.frame = 0; }
    }
    /** on — живёт; still — один кадр без движения; off — сцену не видно, ничего не считается. */
    function setMotion(motion) {
      if (view.dead || view.motion === motion) return;
      view.motion = motion;
      if (motion === "off") run();
      else refreshLayout(false);
    }
    function refreshLayout(moved) {
      if (view.dead) return;
      layout(moved);
      // Вне прокрутки обновляем геометрию один раз, не трогаем путь, занятие и позу.
      if (view.motion === "still") still();
      else if (view.motion === "on") tidy(active());
      run();
    }
    function resized() { refreshLayout(false); }
    const sizes = global.ResizeObserver ? new global.ResizeObserver(() => { const scroll = frameOf(), key = root.clientWidth + "x" + (scroll ? scroll.clientHeight : 0); if (view.key !== key) { view.key = key; resized(); } }) : null;
    const watch = global.IntersectionObserver ? new global.IntersectionObserver(entries => { view.seen = entries[entries.length - 1].isIntersecting; run(); }) : null;
    if (sizes) sizes.observe(root);
    if (watch) watch.observe(root);
    if (doc.fonts && doc.fonts.ready) doc.fonts.ready.then(() => { view.font = null; resized(); });
    function destroy() {
      view.dead = true; run();
      if (sizes) sizes.disconnect();
      if (watch) watch.disconnect();
      for (const timer of timers) clearTimeout(timer);
      timers.clear(); root.remove();
    }

    // ---------- Приближение колесом и двумя пальцами ----------
    let rolled = 0, rolledAt = 0, hold = 0, pinch = 0;
    const roomUnder = target => { const el = target && target.closest && target.closest(".shtab-room"); return el ? el.dataset.room : null; };
    /** true, если жест сменил вид. Пока идёт переход, остаток прокрутки ничего не делает. */
    function zoomBy(inward, id) {
      if (inward && !view.zoom && id && opts.onRoom) opts.onRoom(id);
      else if (!inward && view.zoom && opts.onBack) opts.onBack();
      else return false;
      return true;
    }
    root.addEventListener("wheel", event => {
      if (event.shiftKey || !event.deltaY) return;
      const inward = event.deltaY < 0, id = roomUnder(event.target), now = event.timeStamp;
      if (now < hold) { event.preventDefault(); hold = Math.max(hold, now + 120); return; }
      if (inward ? view.zoom || !id : !view.zoom) return;
      // В узком окне колесо сначала докручивает страницу до верха.
      const scroll = root.closest(".shtab-scroll");
      if (inward && scroll && scroll.scrollTop > 0) return;
      event.preventDefault();
      if (now - rolledAt > 300 || rolled * event.deltaY < 0) rolled = 0;
      rolled += event.deltaY * (event.deltaMode ? 30 : 1); rolledAt = now;
      if (Math.abs(rolled) < 40) return;
      rolled = 0;
      if (zoomBy(inward, id)) hold = now + 450;
    }, {passive: false});
    const spread = touches => Math.hypot(touches[0].clientX - touches[1].clientX, touches[0].clientY - touches[1].clientY);
    root.addEventListener("touchstart", event => { pinch = event.touches.length === 2 ? spread(event.touches) : 0; }, {passive: true});
    root.addEventListener("touchmove", event => {
      if (!pinch || event.touches.length !== 2) return;
      event.preventDefault();
      const ratio = spread(event.touches) / pinch;
      if (ratio > 1.2 || ratio < 0.83) { if (zoomBy(ratio > 1, view.carousel ? view.slide : roomUnder(event.target))) pinch = 0; }
    }, {passive: false});
    root.addEventListener("touchend", () => { pinch = 0; }, {passive: true});

    weatherText();
    return {el: root, bar, foot, dots, update, setMotion, expire, destroy, hiddenIn: id => rooms[id].hidden || [], get running() { return Boolean(view.frame); }, get weather() { return sky.now; }};
  }

  /** Обзор убирает прозрачные поля сверху и снизу. Вблизи зона помещается под шапкой. */
  function cameraFor(W, H, zoneId) {
    if (!zoneId) {
      const top = 0.035, bottom = 0.98;
      const w = Math.min(W, H / ((bottom - top) * GEO.ratio));
      return {x: Math.round((W - w) / 2), y: Math.round((H - (top + bottom) * w * GEO.ratio) / 2), w: Math.round(w)};
    }
    const [x, y, wide, tall] = ZONES[zoneId].view, top = 46, w = Math.min(W / wide, (H - top) / tall / GEO.ratio);
    return {x: Math.round(W / 2 - (x + wide / 2) * w), y: Math.round(top + (H - top) / 2 - (y + tall / 2) * w * GEO.ratio), w: Math.round(w)};
  }
  const api = {createScene, cameraFor, WEATHER, CALM, weatherName, lightAt, route, soulOf, SPOTS, SHARED_SPOTS, GAP, DEEDS, POSES};
  global.shtabLive = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof window !== "undefined" ? window : globalThis);
