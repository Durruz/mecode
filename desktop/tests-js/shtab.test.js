"use strict";
require("./window-context.js");
const {test} = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs"), path = require("node:path"), vm = require("node:vm");
const ui = name => fs.readFileSync(path.resolve(__dirname, "../ui", name), "utf8");

// Небольшое поддельное окно: настоящего браузера в node --test нет, а проверить нажатия и разметку нужно.
class FakeClassList {
  constructor(el) { this.el = el; }
  _list() { const value = this.el.getAttribute("class") || ""; return value ? value.split(/\s+/) : []; }
  _save(list) { this.el.setAttribute("class", Array.from(new Set(list)).join(" ")); }
  add(...names) { this._save(this._list().concat(names)); }
  remove(...names) { this._save(this._list().filter(name => !names.includes(name))); }
  contains(name) { return this._list().includes(name); }
  toggle(name, force) {
    const has = this.contains(name);
    const next = force == null ? !has : Boolean(force);
    if (next) this.add(name); else this.remove(name);
    return next;
  }
}
class FakeElement {
  constructor(tag, ns) {
    this.tagName = String(tag).toUpperCase();
    this.namespaceURI = ns || null;
    this.children = [];
    this.parentNode = null;
    this.attributes = new Map();
    this.style = {};
    const dash = key => "data-" + String(key).replace(/[A-Z]/g, letter => "-" + letter.toLowerCase());
    this.dataset = new Proxy({}, {
      get: (target, key) => key in target ? target[key] : (this.getAttribute(dash(key)) ?? undefined),
      set: (target, key, value) => { this.setAttribute(dash(key), String(value)); return true; },
      deleteProperty: (target, key) => { this.removeAttribute(dash(key)); return true; }
    });
    this.listeners = new Map();
    this.hidden = false;
    this.disabled = false;
    this.value = "";
    this.selectionStart = 0;
    this.selectionEnd = 0;
    this._text = "";
    this.classList = new FakeClassList(this);
    this.ownerDocument = null;
  }
  get id() { return this.getAttribute("id") || ""; }
  set id(value) { this.setAttribute("id", value); }
  get className() { return this.getAttribute("class") || ""; }
  set className(value) { this.setAttribute("class", value == null ? "" : String(value)); }
  get firstChild() { return this.children[0] || null; }
  setAttribute(key, value) {
    this.attributes.set(key, String(value));
    if (key === "hidden") this.hidden = true;
    if (key === "disabled") this.disabled = true;
  }
  getAttribute(key) { return this.attributes.has(key) ? this.attributes.get(key) : null; }
  removeAttribute(key) { this.attributes.delete(key); if (key === "hidden") this.hidden = false; }
  hasAttribute(key) { return this.attributes.has(key); }
  appendChild(child) {
    if (!child) return child;
    if (child.parentNode) child.parentNode.removeChild(child);
    child.parentNode = this; child.ownerDocument = this.ownerDocument;
    this.children.push(child);
    return child;
  }
  insertBefore(child, next) {
    if (child.parentNode) child.parentNode.removeChild(child);
    const at = this.children.indexOf(next);
    child.parentNode = this; child.ownerDocument = this.ownerDocument;
    this.children.splice(at < 0 ? this.children.length : at, 0, child);
    return child;
  }
  append(...nodes) { for (const node of nodes) if (node != null) this.appendChild(node); }
  removeChild(child) { const i = this.children.indexOf(child); if (i >= 0) { this.children.splice(i, 1); child.parentNode = null; } return child; }
  replaceChildren(...nodes) { for (const child of this.children) child.parentNode = null; this.children = []; this.append(...nodes); }
  remove() { if (this.parentNode) this.parentNode.removeChild(this); }
  get textContent() {
    if (!this.children.length) return this._text;
    return this._text + this.children.map(child => child.textContent).join("");
  }
  set textContent(value) { for (const child of this.children) child.parentNode = null; this.children = []; this._text = value == null ? "" : String(value); }
  addEventListener(type, fn) { if (!this.listeners.has(type)) this.listeners.set(type, []); this.listeners.get(type).push(fn); }
  removeEventListener(type, fn) { const list = this.listeners.get(type); if (list) { const i = list.indexOf(fn); if (i >= 0) list.splice(i, 1); } }
  dispatchEvent(event) {
    if (!event.target) event.target = this;
    let node = this;
    while (node && !event._stopped) {
      event.currentTarget = node;
      const list = node.listeners.get(event.type);
      if (list) for (const fn of list.slice()) fn.call(node, event);
      node = event.parentNode === false ? null : node.parentNode;
    }
    return !event.defaultPrevented;
  }
  click() { return this.dispatchEvent(makeEvent("click")); }
  focus() { if (this.ownerDocument) this.ownerDocument.activeElement = this; }
  blur() { if (this.ownerDocument && this.ownerDocument.activeElement === this) this.ownerDocument.activeElement = this.ownerDocument.body; this.dispatchEvent(makeEvent("blur")); }
  contains(node) { for (let cur = node; cur; cur = cur.parentNode) if (cur === this) return true; return false; }
  closest(selector) { for (let cur = this; cur; cur = cur.parentNode) if (matches(cur, selector)) return cur; return null; }
  querySelector(selector) { return queryAll(this, selector)[0] || null; }
  querySelectorAll(selector) { return queryAll(this, selector); }
  getBoundingClientRect() { return this._rect || {x: 0, y: 0, left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0}; }
  scrollIntoView() {}
  setSelectionRange(start, end) { this.selectionStart = start; this.selectionEnd = end; }
}
function makeEvent(type, props) {
  const event = Object.assign({type, defaultPrevented: false, _stopped: false, preventDefault() { this.defaultPrevented = true; }, stopPropagation() { this._stopped = true; }}, props || {});
  return event;
}
function matchCompound(el, selector) {
  let rest = selector.trim();
  if (!rest) return false;
  const notMatch = /:not\(([^)]*)\)/.exec(rest);
  if (notMatch) {
    rest = rest.replace(notMatch[0], "");
    if (matchCompound(el, notMatch[1])) return false;
  }
  const tag = /^[a-zA-Z][\w-]*/.exec(rest);
  if (tag) { if (el.tagName !== tag[0].toUpperCase()) return false; rest = rest.slice(tag[0].length); }
  while (rest.length) {
    let m;
    if ((m = /^#([\w-]+)/.exec(rest))) {
      if (el.id !== m[1]) return false;
    } else if ((m = /^\.([\w-]+)/.exec(rest))) {
      if (!el.classList.contains(m[1])) return false;
    } else if ((m = /^\[([\w-]+)(?:=(?:"([^"]*)"|'([^']*)'|([^\]]*)))?\]/.exec(rest))) {
      const name = m[1], value = m[2] ?? m[3] ?? m[4];
      if (name === "disabled") { if (!el.disabled) return false; }
      else if (!el.hasAttribute(name)) return false;
      else if (value !== undefined && el.getAttribute(name) !== value) return false;
    } else if ((m = /^:[\w-]+/.exec(rest))) {
      // прочие псевдоклассы не нужны
    } else return false;
    rest = rest.slice(m[0].length);
  }
  return true;
}
function matches(el, selector) {
  return String(selector).split(",").some(part => {
    const tokens = part.trim().split(/\s+/);
    if (tokens.length > 1) {
      if (!matchCompound(el, tokens[tokens.length - 1])) return false;
      let cur = el.parentNode, i = tokens.length - 2;
      while (cur && i >= 0) { if (matchCompound(cur, tokens[i])) i--; cur = cur.parentNode; }
      return i < 0;
    }
    return matchCompound(el, part);
  });
}
function queryAll(root, selector) {
  const out = [];
  const walk = node => { for (const child of node.children) { if (matches(child, selector)) out.push(child); walk(child); } };
  walk(root);
  return out;
}

function makeDocument(reduced) {
  const doc = {
    hidden: false, documentElement: {lang: "ru"}, listeners: new Map(),
    createElement(tag) { const el = new FakeElement(tag); el.ownerDocument = doc; return el; },
    createElementNS(ns, tag) { const el = new FakeElement(tag, ns); el.ownerDocument = doc; return el; },
    createTextNode(text) { const el = new FakeElement("#text"); el.ownerDocument = doc; el._text = String(text); return el; },
    addEventListener(type, fn) { if (!doc.listeners.has(type)) doc.listeners.set(type, []); doc.listeners.get(type).push(fn); },
    removeEventListener(type, fn) { const list = doc.listeners.get(type); if (list) { const i = list.indexOf(fn); if (i >= 0) list.splice(i, 1); } },
    dispatch(type) { for (const fn of (doc.listeners.get(type) || []).slice()) fn({type}); }
  };
  doc.body = doc.createElement("body");
  doc.activeElement = doc.body;
  doc._reduced = reduced || {matches: false};
  return doc;
}
function makeWindow(doc) {
  const win = {
    document: doc, console,
    matchMedia: () => doc._reduced,
    setTimeout: () => 1, clearTimeout() {},
    addEventListener() {}, removeEventListener() {}
  };
  win.window = win;
  return win;
}
function loadShtab(doc) {
  const context = vm.createContext(makeWindow(doc));
  vm.runInContext(ui("shtab-rooms.js"), context);
  vm.runInContext(ui("shtab-live.js"), context);
  for (const script of ["shtab-route.js", "shtab-find.js", "shtab-talk.js"]) vm.runInContext(ui(script), context);
  vm.runInContext(ui("shtab.js"), context);
  return context;
}
function mount(doc, options, context) {
  const ctx = context || loadShtab(doc);
  const root = doc.createElement("div");
  doc.body.appendChild(root);
  const calls = {save: [], reply: [], openRoom: [], openCloud: [], detach: 0, attach: 0, close: 0};
  const opts = Object.assign({
    mode: "main",
    save: tasks => calls.save.push(tasks),
    reply: (room, text) => calls.reply.push([room, text]),
    openRoom: id => calls.openRoom.push(id),
    openCloud: id => calls.openCloud.push(id),
    detach: () => calls.detach++,
    attach: () => calls.attach++,
    close: () => calls.close++
  }, options || {});
  const view = ctx.mountShtab(root, opts);
  return {ctx, root, view, calls, panel: () => root.querySelector("#shtab-panel")};
}
const NOW = Date.UTC(2026, 11, 31, 12, 0, 0);
const iso = mins => new Date(NOW - mins * 60000).toISOString();
function agent(id, more) {
  return Object.assign({id, kind: "chat", name: id, status: "idle", room_id: id, project: null, line: null, question: null, error: null, last_opened_at: null, updated_at: iso(5), run_id: null}, more || {});
}
function sample() {
  return {
    version: 1, revision: 3,
    agents: [
      agent("dot", {kind: "dot", name: "Dot", room_id: null, status: "disconnected", last_opened_at: iso(125), updated_at: iso(125)}),
      agent("duet", {kind: "duet", name: "Claude Duet", room_id: null, status: "disconnected", updated_at: null}),
      agent("r1", {name: "Сборка", status: "working", project: "Mecode", line: "Правлю комнаты", updated_at: iso(1), run_id: "run-1"}),
      agent("r2", {name: "Вопрос", status: "waiting", project: "Mecode", question: "Отправлять ответ?", updated_at: iso(2)}),
      agent("r3", {name: "Старый", status: "stale", updated_at: iso(3000)})
    ],
    tasks: [
      {id: "task-1", title: "Комнаты", status: "done", agent_id: "r1", updated_at: iso(10)},
      {id: "task-2", title: "Телефон", status: "waiting", agent_id: "r2", updated_at: iso(4)}
    ],
    events: [
      {id: "e1", agent_id: "r1", text: "Строка работы", at: iso(2)},
      {id: "e2", agent_id: "dot", text: "Открытие сайта", at: iso(125)}
    ]
  };
}
function fire(el, type, props) {
  const event = makeEvent(type, props);
  el.dispatchEvent(event);
  return event;
}

test("Штаб · зоны: до 15 агентов на своих местах, остальные числом", () => {
  const rooms = loadShtab(makeDocument()).shtabRooms;
  for (const roomId of ["dot", "duet", "pc"]) {
    const agents = Array.from({length: 15}, (_, i) => ({id: roomId + i, kind: roomId === "pc" ? "chat" : roomId, status: i < 2 ? "waiting" : i < 5 ? "working" : "idle", updated_at: iso(i), name: "A" + i}));
    for (const count of [1, 5, 7, 15]) {
      const layout = rooms.layoutAgents(roomId, agents.slice(0, count), 15);
      assert.equal(layout.placed.length, count);
      assert.equal(layout.hidden.length, 0);
      for (const [i, a] of layout.placed.entries()) {
        assert.ok(!rooms.blocked(a.home[0], a.home[1], 0.3), roomId + ": место " + a.home + " в мебели");
        const [x0, y0, x1, y1] = rooms.ZONES[roomId].floor;
        assert.ok(a.home[0] >= x0 && a.home[0] <= x1 && a.home[1] >= y0 && a.home[1] <= y1, roomId + ": место " + a.home + " в своей зоне");
        for (const b of layout.placed.slice(i + 1)) assert.ok(Math.hypot(a.left - b.left, (a.top - b.top) * 0.8) > a.width * 0.4, roomId + ": " + a.home + " и " + b.home + " стоят друг на друге");
      }
    }
    assert.equal(rooms.layoutAgents(roomId, [], 15).placed.length, 0);
  }
  const alone = rooms.layoutAgents("pc", [{id: "a", status: "idle"}], 15, null, 15).placed[0];
  assert.equal(alone.width, rooms.widthFor(15), "в общей комнате рост один на всех");
  const many = Array.from({length: 18}, (_, i) => ({id: "a" + i, status: i < 6 ? "waiting" : i < 12 ? "working" : i < 15 ? "idle" : "stale", updated_at: iso(i), name: "A" + i}));
  const layout = rooms.layoutAgents("pc", many, 15);
  assert.equal(layout.placed.length, 15);
  assert.deepEqual(Array.from(layout.hidden, item => item.status), ["stale", "stale", "stale"]);
  assert.deepEqual(Array.from(layout.placed.slice(0, 6), item => item.agent.status), Array(6).fill("waiting"));
  // Новый снимок с другим порядком никого не переставляет.
  const again = rooms.layoutAgents("pc", many.map((agent, i) => Object.assign({}, agent, {updated_at: iso(18 - i)})), 15, layout);
  for (const item of again.placed) assert.equal(String(item.home), String(layout.placed.find(old => old.agent.id === item.agent.id).home));
});

test("Штаб · подписи и занятия идут от статуса, погода названа нарисованной", () => {
  const box = mount(makeDocument(), {now: () => NOW});
  const long = "Очень длинное имя чата про переезд всех проверок на новый сервер и обратно";
  const show = agents => box.view.render({version: 1, revision: 1, agents: agents.map(a => ({...a, kind: "dot"})), tasks: [], events: []});
  show([agent("w", {status: "waiting", question: "Куда?"}), agent("j", {status: "working", line: "Правлю комнаты"}), agent("l", {status: "working", name: long, line: "Строка работы, которая в облачко над головой целиком не поместится никак"}), agent("s", {status: "stale"})]);
  const panel = box.panel(), label = id => panel.querySelector('[data-shtab-key="char-' + id + '"]').parentNode.querySelectorAll(".shtab-label").find(el => el.querySelector(".shtab-char-name").textContent.startsWith(id === "l" ? "Очень" : id));
  assert.equal(label("w").querySelector(".shtab-char-bubble").textContent, "Нужен ответ");
  assert.equal(label("j").querySelector(".shtab-char-bubble").textContent, "Правлю комнаты");
  assert.equal(label("l").querySelector(".shtab-char-bubble").textContent, "Работает", "длинная строка не обрезается, вместо неё статус");
  assert.equal(label("s").querySelector(".shtab-char-state").textContent, "Давно молчит");
  const name = label("l").querySelector(".shtab-char-name").textContent;
  assert.ok(name.endsWith("…") && long.startsWith(name.slice(0, -1)) && long[name.length - 1] === " ", "имя кончается на целом слове: " + name);
  assert.ok(panel.querySelector('[data-shtab-key="char-l"]').title.includes(long), "полное имя в подсказке");
  const node = panel.querySelector('[data-shtab-key="char-j"]');
  show([agent("j", {status: "idle"})]);
  assert.equal(panel.querySelector('[data-shtab-key="char-j"]'), node, "персонаж переживает снимок");
  assert.equal(label("j").querySelector(".shtab-char-bubble").textContent, "Готово", "ход закончился без ошибки");
  show([agent("j", {status: "working"})]);
  show([agent("j", {status: "waiting", error: "Сбой"})]);
  assert.equal(label("j").querySelector(".shtab-char-bubble").textContent, "Нужен ответ", "после ошибки «Готово» не пишем");
  const weather = panel.querySelector(".shtab-weather");
  assert.match(weather.textContent, /^\d\d:\d\d · погода для вида: ясно$/);
  assert.match(weather.title, /не прогноз/);
  weather.click();
  assert.match(weather.textContent, /облачно$/);
});

test("Штаб · такт сцены стоит, когда её не видно", () => {
  const doc = makeDocument(), ctx = loadShtab(doc), asked = [];
  let next = 0;
  ctx.requestAnimationFrame = () => { asked.push(++next); return next; };
  ctx.cancelAnimationFrame = id => { const i = asked.indexOf(id); if (i >= 0) asked.splice(i, 1); };
  const scene = ctx.shtabLive.createScene({now: () => NOW});
  Object.defineProperty(scene.el, "clientWidth", {value: 1200});
  const rooms = ["dot", "duet", "pc"].map(id => ({id, title: id, counts: "", waiting: 0, board: [], agents: id === "pc" ? [agent("a", {status: "working"})] : []}));
  const describe = item => ({tone: "working", name: item.name, state: "", aria: item.name, bubble: "Работает"});
  scene.update({mode: "main", theme: "night", zoom: null, rooms, describe});
  assert.equal(asked.length, 0, "до показа такта нет");
  scene.setMotion("on");
  assert.equal(asked.length, 1);
  scene.setMotion("off");
  assert.equal(asked.length, 0, "скрытая сцена не просит кадров");
  scene.setMotion("still");
  assert.equal(asked.length, 0, "при уменьшенном движении один кадр без такта");
  scene.setMotion("on");
  assert.equal(asked.length, 1);
  scene.destroy();
  assert.equal(asked.length, 0, "после закрытия такта нет");
});

test("Штаб · у облака без статуса спокойные занятия, работа только по снимку", () => {
  const box = mount(makeDocument(), {now: () => NOW});
  const data = sample();
  data.agents[1].status = "unknown";
  const {activityOf} = box.ctx.shtabRooms;
  box.view.render(data);
  for (const id of ["dot", "duet"]) {
    const el = box.panel().querySelector('[data-shtab-key="char-' + id + '"]');
    assert.equal(el.dataset.status, "disconnected");
    assert.equal(activityOf(id, el.dataset.status), "idle");
    assert.match(el.title, /Статус неизвестен/);
    assert.doesNotMatch(el.title, /Работает|Свободен/);
    assert.ok(!el.classList.contains("shtab-char--quiet"));
    el.click();
    assert.equal(box.panel().querySelector(".shtab-card-avatar").classList.contains("shtab-asleep"), false);
    box.panel().querySelector('[data-shtab-key="card-close"]').click();
    data.agents.find(a => a.id === id).status = "working";
    box.view.render(data);
    assert.match(el.title, /Работает/);
    assert.equal(activityOf(id, el.dataset.status), "working");
  }
  assert.equal(activityOf("chat", "disconnected"), "disconnected");
  box.view.destroy();
});

test("Штаб · повторный снимок, прокрутка, сворачивание и переход к вопросу", () => {
  const doc = makeDocument(), ctx = loadShtab(doc), events = new Map(), frames = new Set();
  let intersect;
  Object.assign(ctx, {
    Image: class { complete = true; naturalWidth = 100; },
    IntersectionObserver: class { constructor(cb) { intersect = cb; } observe() {} disconnect() {} },
    addEventListener: (key, fn) => events.set(key, fn),
    removeEventListener: (key, fn) => { if (events.get(key) === fn) events.delete(key); },
    requestAnimationFrame: fn => { frames.add(fn); return fn; },
    cancelAnimationFrame: fn => frames.delete(fn),
    Math: Object.assign(Object.create(Math), {random: () => 0})
  });
  const box = mount(doc, {now: () => NOW}, ctx);
  box.panel().querySelector('[data-shtab-key="view-rooms"]').click();
  Object.defineProperty(box.panel().querySelector(".shtab-scene"), "clientWidth", {value: 1300});
  const show = status => box.view.render({agents: [agent("a", {kind: "dot", status})]});
  show("working");
  const el = box.panel().querySelector(".shtab-char");
  const step = t => { const [fn] = frames; frames.clear(); fn(t); };
  step(40);
  assert.ok(el.classList.contains("shtab-char--side"));
  const at = el.style.transform;
  show("working");
  assert.ok(el.classList.contains("shtab-char--side"));
  intersect([{isIntersecting: false}]);
  show("working");
  assert.equal(frames.size, 0);
  assert.equal(el.style.transform, at);
  intersect([{isIntersecting: true}]);
  events.get("mecode-window-minimized")();
  doc.dispatch("visibilitychange");
  assert.equal(frames.size, 0);
  events.get("mecode-window-restored")();
  assert.equal(frames.size, 1);
  show("waiting");
  assert.ok(!el.classList.contains("shtab-char--side"));
  step(80);
  assert.ok(!el.classList.contains("shtab-char--side"));
  box.view.destroy();
  assert.equal(frames.size, 0);
  assert.equal(events.size, 0);
});

test("Штаб · шесть секунд с завершения хода, включая время в списке", () => {
  const doc = makeDocument(), ctx = loadShtab(doc), timers = new Map();
  let now = NOW;
  ctx.setTimeout = (fn, delay) => { timers.set(fn, now + delay); return fn; };
  ctx.clearTimeout = fn => timers.delete(fn);
  const tick = ms => {
    now += ms;
    for (const [fn, at] of timers) if (at <= now) { timers.delete(fn); fn(); }
  };
  const box = mount(doc, {now: () => now}, ctx);
  const show = (status, more) => box.view.render({agents: [agent("a", {kind: "dot", status, ...more})]});
  const text = () => box.panel().querySelector(".shtab-char-bubble").textContent;
  show("working");
  box.panel().querySelector('[data-shtab-key="view-list"]').click();
  show("idle");
  tick(60000);
  box.panel().querySelector('[data-shtab-key="view-rooms"]').click();
  assert.equal(text(), "");
  show("working"); show("idle"); tick(3000);
  show("working"); show("idle"); tick(3000);
  assert.equal(text(), "Готово");
  tick(3000);
  assert.equal(text(), "");
  for (const cause of [{question: "Дальше?"}, {error: "Сбой"}]) {
    show("working"); show("idle", cause);
    assert.equal(text(), "");
  }
  show("working"); show("idle");
  box.view.destroy();
  assert.equal(timers.size, 0);
});

test("Штаб · два окна добавляют задачи к одному снимку с разными ID", () => {
  function add(title) {
    const ctx = loadShtab(makeDocument());
    ctx.crypto = require("node:crypto").webcrypto;
    return ctx.mountShtab.model.addTask(sample().tasks, title, NOW).task;
  }
  const first = add("Первая"), second = add("Вторая");
  assert.notEqual(first.id, second.id);
  for (const task of [first, second]) assert.match(task.id, /^[a-zA-Z0-9_-]{1,64}$/);
});

test("Штаб · модель снимка: статусы, группы, облачные строки и задачи", () => {
  const ctx = loadShtab(makeDocument());
  const model = ctx.mountShtab.model;
  const snap = model.normalizeSnapshot(sample());
  assert.deepEqual(Object.keys(snap).sort(), ["agents", "events", "revision", "tasks", "version"]);
  const dot = snap.agents.find(item => item.id === "dot");
  assert.equal(dot.room_id, null);
  assert.equal(dot.run_id, null);
  assert.equal(model.statusLabel("working"), "Работает");
  assert.equal(model.statusLabel("waiting"), "Нужен ответ");
  assert.equal(model.statusLabel("stale"), "Давно молчит");
  assert.equal(model.cloudStatusText(dot, NOW), "Открыт 2 ч назад");
  assert.equal(model.cloudStatusText(snap.agents.find(item => item.id === "duet"), NOW), "Статус неизвестен");
  assert.equal(model.agentStatusText(dot, NOW), "Статус неизвестен", "время открытия не указывает на состояние");
  assert.equal(model.agentStatusText(snap.agents.find(item => item.id === "r1"), NOW), "Работает");
  const groups = model.groupAgents(snap.agents);
  assert.deepEqual(Array.from(groups, g => [g.title, g.agents.length]), [["Ждут вас", 1], ["Работают", 1], ["Свободны", 0], ["Другие", 3]]);
  assert.equal(model.agentSummary(snap.agents.find(item => item.id === "r2")), "Отправлять ответ?");
  assert.equal(model.replyRoomId(snap.agents.find(item => item.id === "r2")), "r2");
  assert.equal(model.replyRoomId(dot), null);

  const added = model.addTask(snap.tasks, "  Новая задача  ", NOW);
  assert.equal(added.task.title, "Новая задача");
  assert.equal(added.task.status, "queued");
  assert.equal(added.task.id, "task-3");
  const moved = model.moveTask(added.tasks, "task-3", "working", NOW + 1);
  assert.equal(moved.find(task => task.id === "task-3").status, "working");
  const renamed = model.renameTask(moved, "task-3", "Другое имя", NOW + 2);
  assert.equal(renamed.find(task => task.id === "task-3").title, "Другое имя");
  assert.equal(model.renameTask(moved, "task-3", "   ")[2].title, "Новая задача", "пустое имя не затирает задачу");
  const removed = model.removeTask(renamed, "task-3");
  assert.equal(removed.length, 2);
  assert.equal(model.addTask(snap.tasks, "   "), null);
  const columns = model.tasksByStatus(removed);
  assert.deepEqual(Array.from(columns, c => c.title), ["Надо", "В работе", "Ждёт тебя", "Готово"]);
  assert.equal(columns[2].tasks.length, 1);
  assert.equal(columns[3].tasks.length, 1);
  const checked = model.tasksByStatus([{id: "a", status: "review"}, {id: "b", status: "waiting"}, {id: "c", status: "странный"}]);
  assert.deepEqual(Array.from(checked, c => c.tasks.length), [1, 0, 2, 0], "проверка тоже ждёт человека, незнакомое состояние не теряется");

  const projects = model.projectGroups(snap.agents, snap.tasks);
  assert.equal(projects.length, 1);
  assert.equal(projects[0].project, "Mecode");
  assert.equal(projects[0].agents.length, 2);
  assert.equal(projects[0].tasks.length, 2);
  const day = model.daySummary(snap, NOW);
  assert.equal(day.waiting.length, 1);
  assert.equal(day.counts.done, 1);
  assert.equal(day.todayTasks.length, 2);
  assert.equal(day.todayEvents.length, 2);
  assert.equal(model.greetingFor(new Date(2026, 0, 1, 8, 0)).key, "sky-utro");
  assert.equal(model.greetingFor(new Date(2026, 0, 1, 1, 0)).key, "sky-noch");
});

test("Штаб · пустой снимок и один агент рисуются без ошибок", () => {
  const box = mount(makeDocument());
  box.view.render({version: 1, revision: 0, agents: [], tasks: [], events: []});
  const panel = box.panel();
  assert.ok(panel, "корневой элемент #shtab-panel");
  assert.equal(panel.dataset.theme, "night", "ночь по умолчанию");
  assert.equal(panel.querySelectorAll(".shtab-room").length, 3);
  assert.equal(box.root.querySelectorAll(".shtab-char").length, 0);
  assert.equal(panel.dataset.section, "day");
  assert.equal(panel.querySelector(".shtab-stage-host").hidden, true);
  assert.deepEqual(Array.from(panel.querySelectorAll(".shtab-tabs .shtab-tab"), el => el.dataset.tab), ["day", "plan", "tasks", "projects", "files"]);
  assert.match(panel.querySelector(".shtab-section--day").textContent, /На сегодня встреч нет/);
  box.view.render({version: 1, revision: 1, agents: [agent("r1", {name: "Один", status: "working", line: "Пишу код"})], tasks: [], events: []});
  assert.equal(panel.querySelectorAll(".shtab-char").length, 1);
  assert.match(panel.textContent, /Пишу код/);
});

test("Штаб · комнаты приближаются, «Весь штаб» возвращает, 18 агентов дают 15 и счётчик", () => {
  const doc = makeDocument();
  const box = mount(doc, {now: () => NOW});
  const agents = Array.from({length: 18}, (_, i) => agent("c" + i, {kind: "dot", name: "Чат " + i, status: i < 4 ? "waiting" : i < 10 ? "working" : i < 14 ? "idle" : "stale", updated_at: iso(i), question: i < 4 ? "Вопрос " + i : null, line: i >= 4 && i < 10 ? "Строка " + i : null}));
  box.view.render({version: 1, revision: 1, agents, tasks: [], events: []});
  const panel = box.panel();
  const openDot = panel.querySelector('[data-shtab-key="room-open-dot"]');
  assert.ok(openDot);
  openDot.click();
  const chars = panel.querySelectorAll(".shtab-char");
  assert.equal(chars.length, 15);
  assert.ok(chars.every(el => /%$/.test(el.style.left) && /%$/.test(el.style.top)), "координаты ставятся через element.style");
  assert.equal(panel.querySelector(".shtab-overflow-summary").textContent, "+3 ещё");
  assert.equal(panel.querySelectorAll(".shtab-overflow-open").length, 3);
  const back = panel.querySelector('[data-shtab-key="room-back"]');
  assert.ok(back);
  back.click();
  assert.equal(panel.querySelectorAll(".shtab-room").length, 3);
  assert.ok(panel.querySelector('[data-shtab-key="room-open-dot"]'));
});

test("Штаб · «Нужен ответ» отправляет ответ обычным сообщением в чат", () => {
  const doc = makeDocument();
  const box = mount(doc, {now: () => NOW});
  box.view.render(sample());
  const panel = box.panel();
  panel.querySelector('[data-shtab-key="tab-waiting"]').click();
  const ask = panel.querySelector(".shtab-ask");
  assert.ok(ask);
  assert.equal(ask.querySelector(".shtab-ask-name").textContent, "Вопрос");
  assert.equal(ask.querySelector(".shtab-ask-question").textContent, "Отправлять ответ?");
  const input = ask.querySelector(".shtab-reply-input");
  const send = ask.querySelector(".shtab-reply-send");
  assert.equal(send.disabled, true, "пустой ответ не отправить");
  input.value = "Да, отправляй";
  fire(input, "input");
  assert.equal(send.disabled, false);
  send.click();
  assert.deepEqual(Array.from(box.calls.reply), [["r2", "Да, отправляй"]]);
  assert.match(panel.querySelector(".shtab-ask").textContent, /Отправлено/);
  const openChat = panel.querySelector(".shtab-ask-open");
  openChat.click();
  assert.deepEqual(Array.from(box.calls.openRoom), ["r2"]);
});

test("Штаб · отказ отправки сохраняет черновик, подтверждение не стирает следующий ответ", async () => {
  let reply, count = 0;
  const box = mount(makeDocument(), {reply: () => { count++; return reply(); }});
  const panel = box.panel(), input = () => panel.querySelector(".shtab-reply-input");
  const send = () => panel.querySelector(".shtab-reply-send");
  const write = text => { input().value = text; fire(input(), "input"); };
  box.view.render(sample());
  panel.querySelector('[data-shtab-key="tab-waiting"]').click();
  write("Первый ответ");
  for (reply of [() => { throw Error("Нет сети"); }, () => Promise.reject(Error("HTTP 503"))]) {
    send().click();
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(input().value, "Первый ответ");
    assert.equal(panel.querySelector(".shtab-reply-sent"), null);
    assert.equal(send().disabled, false);
  }
  let finish;
  reply = () => new Promise(resolve => { finish = resolve; });
  send().click();
  box.view.render(sample());
  assert.equal(send().disabled, true);
  fire(input(), "keydown", {key: "Enter"});
  assert.equal(count, 3);
  write("Второй ответ");
  finish({seq: 1});
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(input().value, "Второй ответ");
  assert.equal(send().disabled, false);
  assert.equal(panel.querySelector(".shtab-reply-sent"), null);
  send().click();
  box.view.render(sample());
  finish({seq: 2});
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(input().value, "");
  assert.equal(panel.querySelector(".shtab-reply-sent").textContent, "Отправлено");
  box.view.destroy();
});

test("Штаб · карточка персонажа открывает чат или сайт и закрывается", () => {
  const doc = makeDocument();
  const actions = [];
  const box = mount(doc, {now: () => NOW, openBrowser: id => actions.push(id),
    hasDraft: () => true, copyDraft: () => actions.push("copy")});
  const snap = sample();
  snap.agents.find(a => a.id === "r1").by = [{id: "claude", name: "Claude"}];
  snap.agents.push(agent("dot", {kind: "dot", name: "Dot", room_id: null, status: "disconnected", last_opened_at: iso(125)}));
  box.view.render(snap);
  const panel = box.panel();
  // «Мой компьютер» показывает того, кто работает, а не сам чат. Чат открывается сбоку.
  const runner = panel.querySelector('[data-shtab-key="char-run-claude"]');
  assert.ok(runner, "Claude работает и стоит на полу");
  assert.match(runner.getAttribute("aria-label"), /Claude · 1, Работает: Правлю комнаты/);
  assert.ok(!panel.querySelector('[data-shtab-key="char-r2"]'), "ждущий чат в комнате не стоит");
  runner.click();
  assert.equal(panel.dataset.zoom, "pc");
  panel.querySelector('[data-shtab-key="side-card"]').click();
  const modal = panel.querySelector(".shtab-modal");
  assert.equal(modal.hidden, false);
  assert.equal(panel.querySelector(".shtab-card-title").textContent, "Сборка");
  assert.match(panel.querySelector(".shtab-card").textContent, /Чат Mecode/);
  const action = panel.querySelector('[data-shtab-key="card-action"]');
  assert.equal(action.textContent, "Открыть чат");
  action.click();
  assert.deepEqual(Array.from(box.calls.openRoom), ["r1"]);
  assert.equal(modal.hidden, true);
  panel.querySelector('[data-shtab-key="room-back"]').click();
  assert.equal(panel.dataset.zoom, "");

  const dotChar = panel.querySelector('[data-shtab-key="char-dot"]');
  assert.ok(dotChar);
  assert.match(dotChar.getAttribute("aria-label"), /Открыт 2 ч назад/, "облачный показывает время открытия");
  dotChar.click();
  const cloudAction = panel.querySelector('[data-shtab-key="card-action"]');
  assert.equal(cloudAction.textContent, "Открыть сайт");
  assert.match(panel.querySelector(".shtab-card").textContent, /Последнее открытие/);
  panel.querySelector('[data-shtab-key="card-copy"]').click();
  panel.querySelector('[data-shtab-key="card-browser"]').click();
  assert.deepEqual(actions, ["copy", "dot"]);
  cloudAction.click();
  assert.deepEqual(Array.from(box.calls.openCloud), ["dot"]);

  panel.querySelector('[data-shtab-key="char-dot"]').click();
  fire(panel.querySelector('[data-shtab-key="card-action"]').parentNode.parentNode, "keydown", {key: "Escape"});
  assert.equal(panel.querySelector(".shtab-modal").hidden, true, "Escape закрывает карточку");
});

test("Штаб · доска задач редактируется и сохраняет задачи через save", () => {
  const doc = makeDocument();
  const box = mount(doc, {now: () => NOW});
  box.view.render(sample());
  const panel = box.panel();
  panel.querySelector('[data-tab="tasks"]').click();
  const titles = Array.from(panel.querySelectorAll(".shtab-col-title"), el => el.textContent);
  assert.deepEqual(titles, ["Надо", "В работе", "Ждёт тебя", "Готово"]);
  assert.equal(panel.querySelectorAll(".shtab-task").length, 2);
  const newInput = panel.querySelector(".shtab-task-new");
  newInput.value = "Новая задача";
  fire(newInput, "input");
  panel.querySelector('[data-shtab-key="task-add"]').click();
  assert.equal(box.calls.save.length, 1);
  assert.equal(box.calls.save[0].length, 3);
  assert.equal(box.calls.save[0][2].title, "Новая задача");
  const taskCard = panel.querySelector('.shtab-task[data-task-id="task-3"]');
  const select = taskCard.querySelector(".shtab-task-status");
  select.value = "working";
  fire(select, "change");
  assert.equal(box.calls.save[1].find(task => task.id === "task-3").status, "working");
  const titleInput = panel.querySelector('.shtab-task[data-task-id="task-3"] .shtab-task-title');
  titleInput.value = "Переименованная";
  fire(titleInput, "change");
  assert.equal(box.calls.save[2].find(task => task.id === "task-3").title, "Переименованная");
  panel.querySelector('.shtab-task[data-task-id="task-3"] .shtab-task-delete').click();
  assert.equal(box.calls.save[3].length, 2);
  assert.equal(panel.querySelectorAll(".shtab-task").length, 2);
});

test("Штаб · доска считает знаки как сервер, оставляет длинные названия для исправления", () => {
  const box = mount(makeDocument(), {now: () => NOW});
  box.view.render(sample());
  const panel = box.panel();
  panel.querySelector('[data-tab="tasks"]').click();
  const title = "🙂".repeat(300);
  const type = (input, value) => {
    input.value = value;
    fire(input, "input");
    fire(input, "keydown", {key: "Enter"});
  };
  const add = panel.querySelector(".shtab-task-new");
  type(add, title + "я");
  assert.equal(add.getAttribute("aria-invalid"), "true");
  assert.match(panel.querySelector(".shtab-task-warning").textContent, /300/);
  assert.equal(panel.querySelector(".shtab-task-new").value, title + "я");
  assert.equal(panel.querySelectorAll(".shtab-task").length, 2);
  assert.equal(box.calls.save.length, 0);
  type(add, title);
  assert.equal(box.calls.save[0][2].title, title);
  const edit = () => panel.querySelector('[data-shtab-key="task-title-task-3"]');
  type(edit(), title + "я");
  assert.equal(edit().getAttribute("aria-invalid"), "true");
  assert.equal(edit().value, title + "я");
  type(panel.querySelector(".shtab-task-new"), "Следующая");
  assert.equal(box.calls.save.length, 2);
  assert.equal(box.calls.save[1][2].title, title);
  assert.equal(box.calls.save[1][3].title, "Следующая");
  fire(edit(), "keydown", {key: "Escape"});
  assert.equal(edit().value, title);
  assert.equal(edit().getAttribute("aria-invalid"), "false");
});

test("Штаб · доска запрещает удаление активной задачи и вопроса, в том числе из локального чата", () => {
  const box = mount(makeDocument(), {now: () => NOW});
  const data = sample();
  data.shared = {chat_seq: {"task-2": 1}, active: {"task-1": "cloud-run"}};
  box.view.render(data);
  const panel = box.panel();
  panel.querySelector('[data-tab="tasks"]').click();
  for (const card of panel.querySelectorAll(".shtab-task")) {
    const del = card.querySelector(".shtab-task-delete");
    assert.ok(del.disabled);
    assert.ok(card.querySelector(".shtab-task-status").disabled);
    assert.ok(card.querySelector(".shtab-task-title").readOnly);
    assert.match(card.textContent, card.dataset.taskId === "task-2"
      ? /Удалить задачу можно после завершения/ : /Дождитесь окончания/);
    del.click();
  }
  assert.equal(box.calls.save.length, 0);
  assert.equal(panel.querySelectorAll(".shtab-task").length, 2);
});

test("Штаб · два вопроса в одном чате сохраняют отдельные черновики после обновления", async () => {
  const calls = [];
  const box = mount(makeDocument(), {now: () => NOW, action: async command => calls.push(command)});
  const data = sample();
  data.agents = [agent("r2", {status: "idle"})];
  for (const task of data.tasks) { task.agent_id = "r2"; task.status = "waiting"; }
  data.shared = {chat_questions: {
    "task-1": {text: "Какой срок?", seq: 4, options: ["Сегодня", "Завтра"]},
    "task-2": {text: "Какой цвет?", seq: 8, options: ["Белый", "Синий"]}
  }};
  box.view.render(data);
  const panel = box.panel(), by = key => panel.querySelector('[data-shtab-key="' + key + '"]');
  by("tab-waiting").click();
  for (const option of ["Завтра", "Синий"]) panel.querySelectorAll("button").find(b => b.textContent === option).click();
  box.view.render({...data, revision: 4});
  assert.equal(by("answer-task-1-4").value, "Завтра");
  assert.equal(by("answer-task-2-8").value, "Синий");
  by("send-answer-task-2-8").click();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual({...calls[0]}, {op: "answer_chat", id: "task-2", seq: 8, text: "Синий"});
  assert.equal(by("answer-task-1-4").value, "Завтра");
});

test("Штаб · доска сохраняет полный текст до переназначения и не теряет его при отказе", async () => {
  const requests = [];
  let resolve;
  const box = mount(makeDocument(), {now: () => NOW, action: command => {
    requests.push(command);
    if (requests.length === 1) return Promise.reject(new Error("task_changed"));
    return new Promise(done => { resolve = done; });
  }});
  const data = sample(), task = data.tasks[0];
  Object.assign(task, {status: "queued", agent_id: null, title: "Смета…"});
  data.shared = {texts: {[task.id]: "Смета\nДобавить стоимость"}};
  box.view.render(data);
  const panel = box.panel();
  panel.querySelector('[data-tab="tasks"]').click();
  const edit = () => panel.querySelector('[data-shtab-key="task-title-task-1"]');
  const assign = () => panel.querySelector('[data-shtab-key="assign-task-1"]');
  assert.equal(edit().tagName, "TEXTAREA");
  assert.equal(edit().value, data.shared.texts[task.id]);
  const replacement = "Только заголовок";
  edit().value = replacement;
  fire(edit(), "input");
  fire(edit(), "keydown", {key: "Enter", shiftKey: true});
  assert.equal(requests.length, 0);
  fire(edit(), "keydown", {key: "Enter"});
  assert.equal(assign(), null);
  await new Promise(done => setImmediate(done));
  assert.equal(edit().value, replacement);
  assert.equal(assign(), null);
  assert.match(panel.querySelector('[data-task-id="task-1"]').textContent, /Не сохранено/);
  fire(edit(), "keydown", {key: "Enter"});
  assert.deepEqual({...requests[1]}, {op: "edit_task", id: task.id, text: replacement, updated_at: task.updated_at});
  assert.equal(assign(), null);
  data.shared.texts = {};
  task.title = replacement;
  box.view.render(data);
  resolve();
  await new Promise(done => setImmediate(done));
  assert.equal(edit().value, replacement);
  assert.ok(assign());
  box.view.destroy();
});

test("Штаб · доска и клиент возвращают отклонённую карточку и сохраняют следующую", async () => {
  const doc = makeDocument(), ctx = loadShtab(doc), requests = [];
  const data = sample();
  ctx.fetch = async (_, options) => {
    const body = options.body && JSON.parse(options.body);
    if (!body) return {ok: true, status: 200, json: async () => data};
    requests.push(body);
    if (requests.length === 1) return {ok: false, status: 400, json: async () => ({error: "active_task"})};
    if (requests.length === 2) throw new Error("offline");
    return {ok: true, status: 200, json: async () => ({...data, revision: 4, tasks: body.tasks})};
  };
  vm.runInContext(ui("shtab-client.js"), ctx);
  const client = ctx.createShtabClient({onSnapshot: snapshot => box.view.render(snapshot)});
  const box = mount(doc, {now: () => NOW, save: client.save}, ctx);
  await client.show();
  const panel = box.panel();
  panel.querySelector('[data-tab="tasks"]').click();
  const next = () => new Promise(done => setImmediate(done));
  panel.querySelector(".shtab-task-delete").click();
  await next();
  assert.equal(panel.querySelectorAll(".shtab-task").length, 2);
  const add = value => {
    const input = panel.querySelector(".shtab-task-new");
    input.value = value;
    fire(input, "input");
    fire(input, "keydown", {key: "Enter"});
  };
  add("Черновик");
  assert.match(panel.querySelector('[data-task-id="task-3"]').textContent, /Сохранение/);
  await next();
  assert.equal(panel.querySelector(".shtab-task-new").value, "Черновик");
  assert.equal(panel.querySelectorAll(".shtab-task").length, 2);
  add("Следующая");
  await next();
  assert.deepEqual(requests[2].tasks.map(t => t.title), ["Комнаты", "Телефон", "Следующая"]);
  assert.equal(panel.querySelectorAll(".shtab-task").length, 3);
  box.view.destroy();
  client.destroy();
});

test("Штаб · плотный список, лента, проекты, события и «Мой день»", () => {
  const doc = makeDocument();
  const box = mount(doc, {now: () => NOW});
  box.view.render(sample());
  const panel = box.panel();
  panel.querySelector('[data-shtab-key="view-list"]').click();
  const groups = panel.querySelectorAll(".shtab-group");
  assert.equal(groups.length, 4);
  assert.deepEqual(Array.from(groups, g => g.querySelector(".shtab-group-title").textContent), ["Ждут вас", "Работают", "Свободны", "Другие"]);
  assert.equal(panel.querySelectorAll(".shtab-list .shtab-row").length, 5);
  const row = panel.querySelector('.shtab-row[data-agent-id="r2"]');
  assert.ok(row);
  row.click();
  assert.equal(panel.querySelector(".shtab-modal").hidden, false);
  panel.querySelector('[data-shtab-key="card-close"]').click();
  panel.querySelector('[data-shtab-key="view-rooms"]').click();
  assert.equal(panel.querySelectorAll(".shtab-room").length, 3);

  panel.querySelector('[data-tab="agents"]').click();
  assert.match(panel.querySelector(".shtab-section--agents").textContent, /Сейчас/);
  assert.equal(panel.querySelectorAll(".shtab-section--agents .shtab-now").length, 2, "только те, кто работает или ждёт, по строке на каждого");
  assert.match(panel.querySelector('[data-shtab-key="now-r2"]').textContent, /Ждёт вас/);
  assert.equal(panel.querySelector(".shtab-section--agents .shtab-now").dataset.agentId, "r2");
  assert.match(panel.querySelector(".shtab-section--agents").textContent, /Остальные: 3/);
  assert.match(panel.querySelector(".shtab-section--agents").textContent, /Правлю комнаты/);
  panel.querySelector('[data-shtab-key="now-r2"]').click();
  assert.match(panel.querySelector('[data-shtab-key="waiting-r2"]').textContent, /Отправлять ответ/);
  panel.querySelector('[data-tab="projects"]').click();
  assert.match(panel.querySelector(".shtab-section--projects").textContent, /Mecode/);
  assert.match(panel.querySelector(".shtab-section--projects").textContent, /Комнаты/);
  panel.querySelector('[data-tab="log"]').click();
  assert.match(panel.querySelector(".shtab-section--log").textContent, /Журнал/);
  assert.match(panel.querySelector(".shtab-section--log").textContent, /Строка работы/);
  panel.querySelector('[data-tab="events"]').click();
  assert.match(panel.querySelector(".shtab-section--events").textContent, /Строка работы/);
  panel.querySelector('[data-tab="day"]').click();
  const day = panel.querySelector(".shtab-section--day").textContent;
  assert.match(day, /Мой день/);
  assert.match(day, /Ждут вас[^]*Отправлять ответ[^]*Телефон[^]*Завершено сегодня[^]*Комнаты/, "сначала ждущие, потом сделанное");
  assert.ok(panel.querySelector('[data-shtab-key="day-task-task-1"]'));
  const updated = sample();
  updated.tasks[0].completed_at = iso(1440);
  updated.agents.push(agent("r4", {name: "Сбой провайдера", status: "waiting", error: "HTTP 400"}));
  box.view.render(updated);
  assert.equal(panel.querySelector('[data-shtab-key="day-task-task-1"]'), null, "переименование не меняет дату завершения");
  assert.doesNotMatch(panel.querySelector(".shtab-section--day").textContent, /Сбой провайдера/);
  panel.querySelector('[data-shtab-key="tab-waiting"]').click();
  assert.match(panel.querySelector(".shtab-section--waiting").textContent, /HTTP 400/);
});

test("Штаб · оформление Mecode и переходы из шапки", () => {
  const doc = makeDocument();
  doc.documentElement.dataset = {mode:"light"};
  const box = mount(doc, {action: async () => ({})});
  const panel = box.panel(), key = name => panel.querySelector('[data-shtab-key="' + name + '"]');
  assert.equal(panel.dataset.theme, "day");
  key("stat-working").click();
  assert.equal(panel.dataset.section, "agents");
  key("stat-waiting").click();
  assert.equal(panel.dataset.section, "waiting");
  key("stat-all").click();
  assert.equal(panel.dataset.view, "list");
  assert.equal(panel.dataset.sections, "off");
  for (const id of ["talk", "plan"]) {
    key("tab-" + id).click();
    assert.ok(panel.querySelector(".shtab-stage-host").hidden);
    assert.ok(panel.querySelector(".shtab-dock").hidden);
  }
  key("view-rooms").click();
  assert.ok(!panel.querySelector(".shtab-dock").hidden);
  box.view.destroy();
});

test("Штаб · тема, режимы окна, видимость, ошибка и уничтожение", () => {
  const doc = makeDocument();
  const main = mount(doc, {now: () => NOW});
  main.view.render(sample());
  const panel = main.panel();
  assert.equal(panel.dataset.theme, "night");
  const actions = panel.querySelector(".shtab-actions");
  const byKey = key => panel.querySelector('[data-shtab-key="' + key + '"]');
  assert.equal(byKey("detach").hidden, false);
  assert.equal(byKey("attach").hidden, true);
  byKey("detach").click();
  assert.equal(main.calls.detach, 1);
  byKey("theme").click();
  assert.equal(panel.dataset.theme, "day");
  assert.equal(byKey("theme").textContent, "Ночь");
  byKey("theme").click();
  assert.equal(panel.dataset.theme, "night");
  assert.ok(actions);

  main.view.setVisible(false);
  assert.equal(panel.hidden, true);
  assert.equal(panel.dataset.visible, "false");
  assert.equal(panel.dataset.motion, "off");
  main.view.setVisible(true);
  assert.equal(panel.hidden, false);
  assert.equal(panel.dataset.motion, "on");
  doc.hidden = true;
  main.view.setVisible(true);
  assert.equal(panel.dataset.motion, "off", "в скрытом окне анимации стоят");
  doc.hidden = false;
  doc.dispatch("visibilitychange");
  assert.equal(panel.dataset.motion, "on");
  doc._reduced.matches = true;
  doc.dispatch("visibilitychange");
  assert.equal(panel.dataset.motion, "off", "prefers-reduced-motion выключает анимации");
  doc._reduced.matches = false;

  main.view.showError("Не удалось сохранить");
  const error = panel.querySelector(".shtab-error");
  assert.equal(error.hidden, false);
  assert.equal(error.textContent, "Не удалось сохранить");
  main.view.showError("");
  assert.equal(error.hidden, true);

  main.view.destroy();
  assert.equal(main.root.children.length, 0, "destroy убирает панель");
  main.view.render(sample());
  assert.equal(main.root.children.length, 0, "после destroy ничего не рисуется");

  const winBox = mount(makeDocument(), {mode: "window"});
  winBox.view.render(sample());
  const winPanel = winBox.panel();
  assert.equal(winPanel.dataset.mode, "window");
  assert.equal(winPanel.querySelector('[data-shtab-key="detach"]').hidden, true);
  winPanel.querySelector('[data-shtab-key="attach"]').click();
  winPanel.querySelector('[data-shtab-key="close"]').click();
  assert.equal(winBox.calls.attach, 1);
  assert.equal(winBox.calls.close, 1);

  const phoneBox = mount(makeDocument(), {mode: "phone"});
  phoneBox.view.render(sample());
  const phonePanel = phoneBox.panel();
  assert.equal(phonePanel.dataset.mode, "phone");
  assert.equal(phonePanel.querySelector('[data-shtab-key="detach"]').hidden, true, "на телефоне кнопки отдельного окна нет");
  assert.equal(phonePanel.querySelector(".shtab-phone-nav").hidden, false);
  assert.equal(phonePanel.querySelectorAll(".shtab-tab").length, 0, "вкладок нет, вместо них нижние кнопки");
  assert.equal(phonePanel.querySelectorAll(".shtab-phone-btn").length, 10);
  assert.equal(phonePanel.querySelectorAll(".shtab-section").length, 0, "изначально видны комнаты");
  phonePanel.querySelector('[data-shtab-key="phone-waiting"]').click();
  assert.equal(phonePanel.querySelectorAll(".shtab-section").length, 1, "выбранный раздел занимает отдельный экран");
  assert.match(phonePanel.textContent, /Нужен ответ/);
  assert.equal(phonePanel.dataset.theme, "night");
});

test("Штаб · CSP и изоляция оформления", () => {
  const js = ui("shtab.js"), roomsJs = ui("shtab-rooms.js"), css = ui("shtab.css");
  for (const [name, source] of [["shtab.js", js], ["shtab-rooms.js", roomsJs], ["shtab-live.js", ui("shtab-live.js")]]) {
    assert.doesNotMatch(source, /\.innerHTML\b|\.outerHTML\b|insertAdjacentHTML|document\.write|setAttribute\(\s*["']style["']/, name);
    assert.doesNotMatch(source, /localStorage|sessionStorage/, name + " не трогает localStorage старых планов");
    assert.doesNotMatch(source, /\bfetch\s*\(|XMLHttpRequest/, name + " сам в API не ходит");
  }
  assert.doesNotMatch(js, /window\.app\b|\bapp\.js\b/, "компонент не зависит от app.js");
  const withoutComments = css.replace(/\/\*[^]*?\*\//g, "");
  const selectors = [];
  let inKeyframes = 0;
  for (const raw of withoutComments.split("\n")) {
    const line = raw.trim();
    if (!line) continue;
    if (inKeyframes > 0) { inKeyframes += line.split("{").length - line.split("}").length; continue; }
    if (/^@keyframes\b/.test(line)) { inKeyframes = line.split("{").length - line.split("}").length; continue; }
    if (line.includes("{") && !line.startsWith("@")) selectors.push(line.slice(0, line.indexOf("{")));
  }
  for (const selector of selectors) {
    for (const part of selector.split(",")) {
      const trimmed = part.trim();
      if (!trimmed) continue;
      assert.ok(trimmed.startsWith("#shtab-panel"), "селектор не выходит за Штаб: " + trimmed);
    }
  }
  assert.doesNotMatch(withoutComments, /url\(\s*["']?https?:/i);
  assert.doesNotMatch(withoutComments, /@import/);
  assert.match(css, /--shtab-/);
  assert.match(css, /#shtab-panel\[data-theme="day"\]/);
  assert.match(css, /#shtab-panel\[data-motion="off"\][^}]*animation:\s*none/s);
  assert.match(css, /@media\s*\(prefers-reduced-motion:\s*reduce\)/);
  assert.match(css, /#shtab-panel\[hidden\]\s*\{\s*display:\s*none/);
  assert.doesNotMatch(css, /(^|\})\s*(body|html|:root)\b/m, "общие элементы окна не перекрашиваются");
});


test("Штаб · картинки комнат на месте, лишних нет", () => {
  const rooms = loadShtab(makeDocument()).shtabRooms, used = new Set();
  used.add(rooms.catImage());
  for (const theme of ["day", "night"]) { used.add(rooms.roomImage(theme)); rooms.FUR.forEach((_, i) => used.add(rooms.furImage(i, theme))); }
  for (const looks of Object.values(rooms.LOOKS)) for (const look of looks) { used.add(rooms.image("w-" + look)); used.add(rooms.image("w2-" + look)); }
  for (const key of ["sky-utro", "sky-den", "sky-vecher", "sky-noch"]) used.add(rooms.image(key));
  const folder = path.resolve(__dirname, "../ui/shtab");
  assert.deepEqual(fs.readdirSync(folder).map(name => "shtab/" + name).sort(), [...used].sort());
  let size = 0;
  for (const name of used) {
    const data = fs.readFileSync(path.resolve(__dirname, "../ui", name));
    assert.equal(data.subarray(0, 4).toString() + data.subarray(8, 12).toString(), "RIFFWEBP", name);
    size += data.length;
  }
  assert.ok(size < 4.5e6, "картинки «Штаба» выросли до " + size + " байт");
  assert.equal(rooms.lookOf("dot", "dot"), "dot1");
  assert.equal(rooms.lookOf("duet", "duet"), "duet1");
  assert.equal(new Set(Array.from({length: 10}, (_, i) => rooms.lookOf("dot", "cloud-x", i))).size, 10, "десять Dot не похожи друг на друга");
  assert.equal(new Set(Array.from({length: 5}, (_, i) => rooms.lookOf("duet", "cloud-x", i))).size, 5);
  assert.equal(rooms.lookOf("duet", "cloud-x", 7), "duet3", "облик, выбранный до новых картинок, не ломается");
  assert.match(rooms.lookOf("chat", "room-42"), /^key[1-5]$/);
});

test("Штаб · в обзоре 18 Dot ждущие и работающие видны, остальные числом", () => {
  const doc = makeDocument();
  const box = mount(doc, {now: () => NOW});
  const statuses = Array.from({length: 18}, (_, i) => i < 4 ? "waiting" : i < 8 ? "working" : i < 15 ? "idle" : i < 17 ? "stale" : "disconnected");
  const agents = statuses.map((status, i) => agent("c" + i, {
    kind: "dot", name: "Чат " + i, status, updated_at: iso(i),
    question: status === "waiting" ? "Вопрос " + i : null,
    line: status === "working" ? "Строка " + i : null
  }));
  box.view.render({version: 1, revision: 1, agents, tasks: [], events: []});
  const panel = box.panel();
  const room = panel.querySelectorAll(".shtab-room").find(el => el.dataset.room === "dot");
  const chars = room.querySelectorAll(".shtab-char");
  assert.equal(chars.length, 15, "в обзоре, как и в приближённой комнате, до 15 персонажей");
  const shown = new Set(chars.map(el => el.dataset.agentId));
  for (let i = 0; i < 8; i++) assert.ok(shown.has("c" + i), "ждущий или работающий " + i + " спрятан в обзоре");
  for (let i = 15; i < 18; i++) assert.ok(!shown.has("c" + i), "лишний персонаж " + i + " остался в обзоре");
  assert.equal(room.querySelector(".shtab-overflow-badge").textContent, "+3 ещё");
  assert.equal(room.querySelectorAll(".shtab-label--crowd").length, 15, "у толпы компактные подписи");
  const first = chars[0];
  assert.match(first.title, /Нужен ответ/, "полное имя и состояние в подсказке");
  assert.equal(room.querySelectorAll(".shtab-overflow-open").length, 0, "в обзоре список остальных не раскрывается");
});

test("Штаб · Escape из карточки в приближённой комнате не выходит из комнаты", () => {
  const doc = makeDocument();
  const box = mount(doc, {now: () => NOW});
  box.view.render(sample());
  const panel = box.panel();
  panel.querySelector('[data-shtab-key="view-rooms"]').click();
  panel.querySelector('[data-shtab-key="room-open-pc"]').click();
  assert.equal(panel.querySelectorAll(".shtab-room--full").length, 1);
  panel.querySelector('[data-shtab-key="side-r2"]').click();
  const char = panel.querySelector('[data-shtab-key="side-card"]');
  assert.ok(char);
  char.focus();
  char.click();
  assert.equal(panel.querySelector(".shtab-modal").hidden, false);
  assert.equal(doc.activeElement.getAttribute("data-shtab-key"), "card-action");
  fire(panel.querySelector(".shtab-card"), "keydown", {key: "Escape"});
  assert.equal(panel.querySelector(".shtab-modal").hidden, true, "Escape закрыл карточку");
  assert.equal(panel.querySelectorAll(".shtab-room--full").length, 1, "комната осталась приближённой");
  assert.equal(doc.activeElement.getAttribute("data-shtab-key"), "side-card", "фокус вернулся на кнопку карточки");
  fire(doc.activeElement, "keydown", {key: "Escape"});
  assert.equal(panel.querySelectorAll(".shtab-room--full").length, 0, "второй Escape вернул обзор");
  assert.equal(doc.activeElement.getAttribute("data-shtab-key"), "room-open-pc", "фокус вернулся на комнату");
});

test("Штаб · правка задачи с клавиатуры не теряет фокус, телефон не прыгает наверх", () => {
  const doc = makeDocument();
  const box = mount(doc, {now: () => NOW});
  box.view.render(sample());
  const panel = box.panel();
  panel.querySelector('[data-tab="tasks"]').click();
  const select = panel.querySelector('[data-shtab-key="task-status-task-2"]');
  assert.ok(select, "у списка столбца есть ключ для возврата фокуса");
  select.focus();
  select.value = "done";
  fire(select, "change");
  assert.equal(doc.activeElement.getAttribute("data-shtab-key"), "task-status-task-2", "фокус остался на списке столбца");
  assert.equal(box.calls.save.length, 1);
  assert.equal(box.calls.save[0].find(task => task.id === "task-2").status, "done");
  const titleInput = panel.querySelector('[data-shtab-key="task-title-task-1"]');
  assert.ok(titleInput, "у названия задачи есть ключ");
  assert.ok(panel.querySelector('[data-shtab-key="task-delete-task-1"]'), "у удаления задачи есть ключ");

  const phone = mount(makeDocument(), {mode: "phone", now: () => NOW});
  phone.view.render(sample());
  const phonePanel = phone.panel();
  const scroll = phonePanel.querySelector(".shtab-scroll");
  const replace = scroll.replaceChildren.bind(scroll);
  scroll.replaceChildren = (...nodes) => { replace(...nodes); scroll.scrollTop = 0; };
  scroll.scrollTop = 140;
  phonePanel.querySelector('[data-tab="tasks"]');
  phonePanel.querySelector('[data-shtab-key="theme"]').click();
  assert.equal(scroll.scrollTop, 140, "перерисовка разделов на телефоне сохраняет место прокрутки");
});

test("Штаб · длинные имена и подписи переносятся, нижние кнопки телефона не прокручиваются вбок", () => {
  const css = fs.readFileSync(path.resolve(__dirname, "../ui/shtab.css"), "utf8");
  const flat = css.replace(/\s+/g, " ");
  for (const selector of [".shtab-project-task-title", ".shtab-day-item", ".shtab-event-actor"]) {
    const at = flat.indexOf(selector);
    assert.ok(at >= 0, selector);
    const block = flat.slice(at, flat.indexOf("}", at));
    assert.ok(block.includes("overflow-wrap: anywhere"), selector + " переносит длинное слово");
  }
  const nav = flat.slice(flat.indexOf('[data-mode="phone"] .shtab-phone-nav'), flat.indexOf("}", flat.indexOf('[data-mode="phone"] .shtab-phone-nav')));
  assert.ok(nav.includes("flex-wrap: wrap") && nav.includes("overflow-x: hidden"), "нижние кнопки телефона переносятся, а не прокручиваются");
  const tag = flat.slice(flat.indexOf("#shtab-panel .shtab-char-tag, #shtab-panel .shtab-char-bubble {"));
  assert.ok(tag.slice(0, tag.indexOf("}")).includes("overflow-wrap: anywhere"), "подписи персонажей переносятся, а не обрезаются");
});

for (const mode of ["main","window"]) test("Штаб · скрытая панель не рисует даже неподвижный снег · " + mode, () => {
  const doc = makeDocument({matches:true}), ctx = loadShtab(doc);
  const panel = doc.createElement("section");
  panel.id = "shtab-panel"; panel.hidden = true;
  doc.body.appendChild(panel);
  const create = doc.createElement;
  let draws = 0;
  doc.createElement = tag => {
    const node = create(tag);
    if (tag === "canvas") node.getContext = () => { draws++; return null; };
    return node;
  };
  const view = ctx.mountShtab(panel, {mode});
  panel.querySelector('[data-shtab-key="view-rooms"]').click();
  view.render(sample());
  assert.equal(draws, 0);
  assert.equal(panel.inert, true);
  view.setVisible(true);
  assert.ok(draws > 0);
  assert.equal(panel.inert, false);
  const windows = panel.querySelectorAll(".shtab-sky-window");
  assert.equal(windows.length, 3);
  assert.ok(windows.every(el => el.parentNode.classList.contains("shtab-world")));
  const button = panel.querySelector(".shtab-weather");
  button.click(); button.click();
  assert.match(button.textContent,/снег/);
  view.setVisible(false);
  draws = 0;
  view.render(sample()); doc.dispatch("visibilitychange");
  assert.equal(draws, 0); assert.ok(panel.inert && panel.hidden);
  view.destroy();
});

test("Штаб · три дополнительных Dot и Duet открывают свои карточки", async()=>{
  const snap=sample(); snap.shared={profiles:[]};
  const box=mount(makeDocument(),{action:async ({op,kind})=>{
    assert.equal(op,"add");
    const id="cloud-"+String(snap.shared.profiles.length).padStart(32,"0");
    snap.shared.profiles.push({id,kind,look:1,job:"QA"});
    snap.agents.push(agent(id,{kind,name:id}));
    box.view.render(snap);
    return {id};
  }});
  box.view.render(snap);
  for(const kind of ["dot","dot","dot","duet"]){
    box.panel().querySelector('[data-shtab-key="add-'+kind+'"]').click();
    await new Promise(resolve=>setImmediate(resolve));
    assert.equal(box.panel().querySelector(".shtab-card-title").textContent,snap.agents.at(-1).id);
    assert.match(box.panel().querySelector(".shtab-card").textContent,/QA/);
    box.panel().querySelector(".shtab-card-x").click();
  }
});

test("Штаб · чат в карточке, четыре раздела и ручной промпт",async()=>{
 const doc=makeDocument(),ctx=loadShtab(doc), calls=[];
 ctx.mecodeCloud={embed:id=>calls.push(id),unembed:()=>calls.push("hide")};
 const box=mount(doc,{action:async c=>calls.push(c)},ctx);
 const snap=sample();snap.agents.push(agent("dot",{kind:"dot",room_id:null}));
 box.view.render(snap);
 const click=key=>box.panel().querySelector('[data-shtab-key="'+key+'"]').click();
 click("char-dot");assert.ok(box.panel().querySelector(".shtab-side .shtab-site"),"сайт сбоку от комнаты");assert.deepEqual(calls,["dot"]);
 click("side-card");click("card-prompt");
 assert.match(box.panel().querySelector(".shtab-card").textContent,/вставьте/);
 click("card-links"); assert.match(box.panel().querySelector(".shtab-card").textContent,/Профиль MCP/);
 click("card-tasks");click("card-chat");assert.ok(box.panel().querySelector(".shtab-modal").hidden);assert.equal(calls.filter(c=>c==="dot").length,1,"открытый сайт не создаётся заново");
 click("room-back");assert.equal(calls.at(-1),"hide");assert.ok(!box.panel().querySelector(".shtab-site"));
});

test("Штаб · код OAuth виден только владельцу и не передаётся агенту", async () => {
  const doc = makeDocument(), ctx = loadShtab(doc), pending = [], copied = [];
  const base = "https://one.example.com", redirect = "https://client.example.org/oauth";
  ctx.URL = URL;
  ctx.navigator = {clipboard: {writeText: async text => copied.push(text)}};
  const box = mount(doc, {
    action: async () => {}, publicAddress: async () => base,
    oauth: async request => { pending.push({...request}); return {pin: "test-only"}; }
  }, ctx);
  const snap = sample();
  snap.shared = {permissions: {dot: "write"}, linked: ["dot"]};
  box.view.render(snap);
  const by = key => box.panel().querySelector('[data-shtab-key="' + key + '"]');
  const click = async key => { by(key).click(); await new Promise(resolve => setImmediate(resolve)); };
  await click("view-list");
  await click("row-dot");
  await click("card-links");
  await click("oauth-open");
  assert.equal(pending.length, 0);
  by("oauth-redirect-dot").value = redirect;
  await click("oauth-issue");
  assert.deepEqual(pending, [{id: "dot", base, redirect}]);
  assert.doesNotMatch(box.panel().textContent, /test-only/);
  await click("oauth-copy");
  assert.deepEqual(copied, ["test-only"]);
  box.panel().querySelectorAll("button").find(b => b.textContent === "Скопировать фразу для агента").click();
  await new Promise(resolve => setImmediate(resolve));
  assert.match(copied[1], /message\.created/);
  assert.doesNotMatch(copied[1], /test-only|\/shtab\/mcp\//);
  await click("card-tasks");
  await click("card-links");
  await click("oauth-open");
  assert.ok(!by("oauth-copy"));
});

function fileEditor(intercept) {
  const doc = makeDocument(), calls = [], name = "Отчёт за год.md";
  const history = ["old", "new"].map(version => ({version, at: iso(0), author: "user"}));
  const snapshot = {...sample(), shared: {files: {[name]: history}}};
  const box = mount(doc, {action: async c => {
    calls.push({...c});
    if (intercept) await intercept(c);
    if (c.op === "file_restore") history.push({version: "third", at: iso(0), author: "user"});
    box.view.render(snapshot);
    return c.op === "file_read" ? {version: c.version, text: c.version + " <текст>"} : {version: "saved"};
  }});
  box.view.render(snapshot);
  const panel = box.panel(), by = key => panel.querySelector('[data-shtab-key="' + key + '"]');
  by("tab-files").click();
  const details = () => by("file-history-" + encodeURIComponent(name)).parentNode;
  details().open = true;
  fire(details(), "toggle");
  function type(key, value) { const field = by(key); field.value = value; fire(field, "input"); }
  async function click(text) {
    const button = panel.querySelectorAll(".shtab-section--files button").find(b => b.textContent === text);
    assert.ok(button && !button.disabled, text);
    button.click();
    await new Promise(resolve => setImmediate(resolve));
  }
  const refresh = () => { snapshot.shared.memory = [{id: "n", text: "Запись", author: "user"}]; box.view.render(snapshot); };
  return {doc, panel, by, calls, name, click, refresh, details, type};
}

test("Штаб · файлы сохраняют черновик до явного выбора при открытии версии", async () => {
  const {by, calls, name, click, refresh, details, type} = fileEditor();
  type("file-name", "Черновик.md");
  type("file-content", "Записать");
  await click("Открыть");
  refresh();
  assert.match(details().textContent, /несохранённые изменения/);
  await click("Отмена");
  assert.equal(by("file-name").value, "Черновик.md");
  assert.equal(by("file-content").value, "Записать");
  assert.deepEqual(calls, []);
  await click("Открыть");
  await click("Сохранить и открыть");
  assert.deepEqual(calls, [
    {op: "file_write", name: "Черновик.md", text: "Записать", version: ""},
    {op: "file_read", name, version: "new"}
  ]);
  assert.equal(by("file-name").value, name);
  assert.equal(by("file-content").value, "new <текст>");
  await click("Открыть");
  assert.equal(calls.length, 3, "повторное открытие без правок не требует подтверждения");
  type("file-content", "Изменено");
  await click("Открыть");
  await click("Открыть без сохранения");
  assert.equal(calls.at(-1).op, "file_read");
  assert.equal(by("file-content").value, "new <текст>");
});

test("Штаб · файлы не теряют черновик при ошибке сохранения или чтения", async () => {
  const {by, type, click, refresh, calls} = fileEditor(() => { throw new Error("Сбой"); });
  type("file-name", "Личное.md");
  type("file-content", "Нужный текст");
  await click("Открыть");
  await click("Сохранить и открыть");
  assert.deepEqual(calls.map(c => c.op), ["file_write"]);
  await click("Открыть без сохранения");
  assert.deepEqual(calls.map(c => c.op), ["file_write", "file_read"]);
  refresh();
  assert.equal(by("file-name").value, "Личное.md");
  assert.equal(by("file-content").value, "Нужный текст");
});

test("Штаб · файлы защищают ввод во время чтения и записи", async () => {
  let release;
  const {by, type, click, details, calls} = fileEditor(() => new Promise(resolve => { release = resolve; }));
  await click("Открыть");
  type("file-name", "План.md");
  type("file-content", "Черновик");
  release();
  await new Promise(resolve => setImmediate(resolve));
  assert.match(details().textContent, /несохранённые изменения/);
  await click("Сохранить и открыть");
  type("file-content", "Добавлено при записи");
  release();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(calls.length, 2);
  assert.equal(by("file-content").value, "Добавлено при записи");
  await click("Сохранить версию");
  assert.equal(calls.at(-1).version, "saved");
  release();
  await new Promise(resolve => setImmediate(resolve));
});

test("Штаб · файлы отмечают ошибочное имя и дают его исправить перед записью", async () => {
  const {doc, by, panel, calls, click, refresh, type} = fileEditor();
  type("file-content", "Содержимое");
  for (const invalid of ["путь/файл", "путь\\файл", "не:так", "a..b", ".", "\u007f", " ", "я".repeat(161)]) {
    type("file-name", invalid);
    await click("Сохранить версию");
    refresh();
    assert.equal(doc.activeElement, by("file-name"));
    assert.equal(by("file-name").getAttribute("aria-invalid"), "true");
    assert.match(panel.querySelector(".shtab-file-error").textContent, /Введите имя/);
    assert.equal(by("file-content").value, "Содержимое");
  }
  assert.equal(calls.length, 0);
  type("file-name", "🍊".repeat(160));
  assert.equal(by("file-name").getAttribute("aria-invalid"), "false");
  await click("Сохранить версию");
  assert.equal(calls.length, 1);
});

test("Штаб · файлы сохраняют раскрытие и показывают версию до восстановления", async () => {
  const {by, calls, click, refresh, details, type} = fileEditor();
  refresh();
  assert.ok(details().open);
  assert.match(details().textContent, /Версия 2 · Текущая.*Версия 1/);
  type("file-name", "Важное");
  type("file-content", "Черновик");
  await click("Восстановить");
  refresh();
  assert.match(details().querySelector(".shtab-file-prompt").textContent, /old <текст>/);
  assert.deepEqual(calls.map(c => c.op), ["file_read"]);
  await click("Подтвердить восстановление");
  assert.equal(calls.at(-1).op, "file_restore");
  assert.equal(calls.at(-1).version, "old");
  assert.ok(details().open);
  assert.match(details().textContent, /Версия 3 · Текущая/);
  assert.equal(by("file-content").value, "Черновик");
  details().open = false;
  fire(details(), "toggle");
  refresh();
  assert.equal(details().open, false);
});

test("Штаб · календарь показывает местные даты и часы по обе стороны полуночи", () => {
  const doc = makeDocument(), start = new Date(2027, 0, 3, 23, 45), end = new Date(2027, 0, 4, 0, 30);
  const box = mount(doc, {action: async () => {}, now: () => start});
  const proposal = {id: "p", start: start.toISOString(), end: end.toISOString(), title: "Созвон"};
  box.view.render({...sample(), shared: {proposals: [proposal], calendar_connected: true, week: [
    {id: "day", start: "2027-01-04", end: "2027-01-05", title: "Выходной"},
    {id: "e", start: new Date(2027, 0, 4, 11).toISOString(), end: new Date(2027, 0, 4, 11, 45).toISOString(), title: "План"}
  ]}});
  const panel = box.panel(), zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const week = panel.querySelector(".shtab-day-agenda");
  assert.ok(week.textContent.includes(zone));
  const when = week.querySelector(".shtab-plan--proposal time").textContent;
  assert.equal(when, "23:45");
  panel.querySelector('[data-shtab-key="tab-plan"]').click();
  let plan = panel.querySelector(".shtab-section--plan");
  assert.ok(plan.textContent.includes(zone));
  assert.match(plan.querySelector(".shtab-proposal time").textContent, /3 .*23:45/);
  assert.match(plan.querySelector(".shtab-proposal time").textContent, /4 .*00:30/);
  assert.equal(plan.querySelector(".shtab-proposal strong").textContent, "Созвон");
  assert.equal(plan.querySelectorAll(".shtab-calendar-event").length, 1);
  panel.querySelector('[data-shtab-key="date-2027-01-04"]').click();
  plan = panel.querySelector(".shtab-section--plan");
  const rows = plan.querySelectorAll(".shtab-calendar-event");
  assert.deepEqual(rows.map(event => event.querySelector("strong").textContent), ["Созвон", "Выходной", "План"]);
  assert.match(rows[1].querySelector("time").textContent, /4 [^·]+ · Весь день/);
  assert.match(rows[2].querySelector("time").textContent, /11:00 — 11:45/);
  assert.equal(plan.querySelector('[data-shtab-key="date-2027-01-05"] .shtab-date-markers'), null);
  assert.doesNotMatch(plan.textContent, /T\d\d:\d\d/);
  assert.deepEqual(plan.querySelectorAll("label").map(node => node.textContent), ["Начало", "Конец"]);
});

test("Штаб · календарь открывает ближайший план, листает месяцы и сохраняет черновик до принятия", async () => {
  const doc = makeDocument(), calls = [];
  let fail = true;
  const box = mount(doc, {now: () => new Date(2027, 0, 30, 12, 15), action: async c => {
    calls.push({...c});
    if (fail) throw new Error("offline");
  }});
  const snapshot = {...sample(), shared: {week: [{id: "tomorrow", title: "Завтра", start: "2027-01-31", end: "2027-02-01"}], proposals: [
    {id: "summer", title: "Отпуск", start: "2027-07-14", end: "2027-07-21", author: "user"}
  ]}};
  box.view.render(snapshot);
  const panel = box.panel(), by = key => panel.querySelector('[data-shtab-key="' + key + '"]');
  const input = (key, value) => { by(key).value = value; fire(by(key), "input"); };
  assert.doesNotMatch(panel.querySelector(".shtab-day-agenda").textContent, /Отпуск/);
  by("day-agenda-tomorrow").click();
  assert.equal(by("date-2027-01-31").getAttribute("aria-pressed"), "true");
  by("month-next").click();
  assert.equal(by("date-2027-02-28").getAttribute("aria-pressed"), "true");
  assert.equal(doc.activeElement, by("month-next"));
  fire(by("date-2027-02-28"), "keydown", {key: "ArrowRight"});
  assert.equal(doc.activeElement, by("date-2027-03-01"));
  assert.equal(by("event-start").value, "2027-03-01T09:00");
  input("event-title", "Встреча");
  input("event-start", "2027-03-01T11:00");
  assert.equal(by("event-end").value, "2027-03-01T12:00");
  by("calendar-today").click();
  box.view.render(snapshot);
  assert.equal(by("event-title").value, "Встреча");
  assert.equal(by("event-start").value, "2027-03-01T11:00");
  by("event-submit").click();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(by("event-title").value, "Встреча");
  assert.equal(by("event-submit").disabled, false);
  fail = false;
  by("event-submit").click();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(calls[1], {op: "propose", local: true, title: "Встреча", start: new Date(2027, 2, 1, 11).toISOString(),
    end: new Date(2027, 2, 1, 12).toISOString()});
  assert.equal(by("event-title").value, "");
  assert.equal(by("date-2027-03-01").getAttribute("aria-pressed"), "true");
  by("proposal-summer").click();
  assert.equal(by("date-2027-07-14").getAttribute("aria-pressed"), "true");
  assert.match(panel.querySelector(".shtab-agenda").textContent, /Отпуск/);
  by("event-reject-summer").click();
  assert.deepEqual(calls[2], {op: "reject_event", id: "summer"});
});

test("Штаб · календарь не теряет отправленную в Google встречу и не предлагает отправить её снова", () => {
  const calls = [], doc = makeDocument(), ctx = loadShtab(doc);
  ctx.setInterval = () => 1;
  ctx.clearInterval = () => {};
  const box = mount(doc, {now: () => new Date(2027, 0, 1, 12), calendar: async () => {}, action: async c => calls.push({...c})}, ctx);
  const day = {start: "2027-01-20", end: "2027-01-21", author: "user", local: true};
  box.view.render({...sample(), shared: {calendar_connected: true, proposals: [
    {...day, id: "sent", title: "Отправленная", google: true}, {...day, id: "own", title: "Своя"}
  ]}});
  const panel = box.panel(), by = key => panel.querySelector('[data-shtab-key="' + key + '"]');
  by("tab-plan").click();
  by("date-2027-01-20").click();
  const [sent, own] = panel.querySelectorAll(".shtab-calendar-event");
  assert.match(sent.textContent, /Отправленная.*Google Календарь/);
  assert.match(own.textContent, /Своя.*В Штабе/);
  assert.equal(by("event-put-sent"), null);
  assert.ok(by("event-put-own"));
  assert.match(sent.textContent, /В Google Календаре она останется/);
  assert.doesNotMatch(own.textContent, /она останется/);
  by("event-delete-sent").click();
  sent.querySelectorAll("button").find(b => b.textContent === "Удалить встречу").click();
  assert.deepEqual(calls, [{op: "reject_event", id: "sent", local: true}]);
});

test("Штаб · календарь хранит Client secret только до закрытия, отмены или отправки формы", async () => {
  const doc = makeDocument(), sent = [];
  const box = mount(doc, {action: async () => {}, calendar: async args => sent.push({...args})});
  const snapshot = {...sample(), shared: {}};
  box.view.render(snapshot);
  const panel = box.panel(), by = key => panel.querySelector('[data-shtab-key="' + key + '"]');
  const submit = text => panel.querySelectorAll(".shtab-section--plan button").find(b => b.textContent === text).click();
  const type = () => { by("calendar-client").value = "test-client"; by("calendar-secret").value = "test-only"; };
  const settings = () => by("calendar-setup").parentNode;
  const expand = open => { settings().open = open; fire(settings(), "toggle"); };
  by("tab-plan").click();
  assert.equal(settings().open, false);
  expand(true);
  type();
  by("calendar-secret").focus();
  snapshot.shared.memory = [{id: "n", author: "user", text: "Изменение"}];
  box.view.render(snapshot);
  assert.equal(settings().open, true);
  assert.equal(doc.activeElement, by("calendar-secret"));
  assert.equal(by("calendar-client").value, "test-client");
  assert.equal(by("calendar-secret").value, "test-only");
  assert.doesNotMatch(JSON.stringify(snapshot), /test-only/);
  expand(false);
  assert.equal(by("calendar-secret").value, "");
  expand(true);
  type();
  submit("Отмена");
  assert.equal(by("calendar-secret").value, "");
  expand(true);
  type();
  by("tab-files").click();
  by("tab-plan").click();
  assert.equal(by("calendar-secret").value, "");
  type();
  submit("Подключить Google Календарь");
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(sent, [{op: "connect", client: "test-client", secret: "test-only"}]);
  assert.equal(by("calendar-secret").value, "");
  type();
  box.view.setVisible(false);
  assert.equal(by("calendar-secret").value, "");
});

test("Штаб · назначение двум, пошаговый календарь без ключей, память и версии",async()=>{
 const calls=[],box=mount(makeDocument(),{action:async c=>calls.push(c),calendar:()=>assert.fail("no credentials")});
 const snap=sample();snap.shared={profiles:[],memory:[],week:[],files:{}};
 box.view.render(snap);
 const panel=box.panel(),click=id=>panel.querySelector('[data-shtab-key="'+id+'"]').click();
 click("tab-day");assert.match(panel.textContent,/На сегодня встреч нет/);
 assert.match(panel.querySelector(".shtab-section--day").textContent,/Календарь на сегодня[^]*Ждут вас/,"календарь стоит первым");
 click("day-plan");
 assert.match(panel.textContent,/Google Calendar API/);assert.match(panel.textContent,/Client secret/);
 click("tab-files");assert.match(panel.textContent,/Общая память/);assert.match(panel.textContent,/Общие файлы/);
 click("tab-tasks");
 const input=panel.querySelector('[data-shtab-key="dispatch"]');
 input.value="Test";
 for(const label of panel.querySelectorAll(".shtab-who").slice(0,2)){
   const box=label.querySelector("input");box.checked=true;fire(box,"change",{});
 }
 assert.equal(calls.length, 0);
 panel.querySelectorAll("button").find(b=>b.textContent==="Оставить в очереди").click();
 await new Promise(resolve=>setImmediate(resolve));
 assert.equal(calls[0].targets.length,2);
 assert.equal(calls[0].title,"Test");
});

test("Штаб · «Мой компьютер»: по одному на Claude, Codex и модель API, остальные чаты в списке", () => {
  const box = mount(makeDocument(), {now: () => NOW}), by = (id, name) => [{id, name}];
  const agents = Array.from({length: 53}, (_, i) => agent("c" + i, {name: "Чат " + i, status: i < 5 ? "working" : "idle", by: i < 3 ? by("claude", "Claude") : i === 3 ? by("codex", "Codex") : i === 4 ? by("p1", "DeepSeek") : []}));
  box.view.render({version: 1, revision: 1, agents, tasks: [], events: []});
  const panel = box.panel(), names = panel.querySelectorAll(".shtab-char-name").map(el => el.textContent).sort();
  assert.deepEqual(Array.from(names), ["Claude · 3", "Codex · 1", "DeepSeek · 1"]);
  panel.querySelector('[data-shtab-key="room-open-pc"]').click();
  const titles = panel.querySelectorAll(".shtab-side-title").map(el => el.textContent);
  assert.deepEqual(Array.from(titles), ["Работают сейчас · 5", "Остальные чаты · 48"]);
  panel.querySelector('[data-shtab-key="char-run-claude"]').click();
  assert.equal(panel.querySelector(".shtab-side-title").textContent, "Работает Claude · 3");
});

test("Штаб · камера показывает комнату целиком, а вблизи всю выбранную зону", () => {
  const ctx = loadShtab(makeDocument()), {cameraFor} = ctx.shtabLive, {ZONES, ROOM_IDS, GEO} = ctx.shtabRooms;
  for (const [W, H] of [[1196, 560], [900, 700], [1800, 620], [700, 900]]) {
    const all = cameraFor(W, H, null);
    assert.ok(all.x >= -1 && all.y + all.w * GEO.ratio * .035 >= -1 && all.x + all.w <= W + 1 && all.y + all.w * GEO.ratio * .98 <= H + 1, "видимый край комнаты " + W + "x" + H);
    assert.ok(all.w > W * 0.98 || all.w * GEO.ratio > H * 0.98, "упирается хотя бы в одну сторону " + W + "x" + H);
    for (const id of ROOM_IDS) {
      const near = cameraFor(W, H, id), [x, y, w, h] = ZONES[id].view;
      const box = [near.x + x * near.w, near.y + y * near.w * GEO.ratio, near.x + (x + w) * near.w, near.y + (y + h) * near.w * GEO.ratio];
      assert.ok(near.w > all.w * 1.2, id + " ближе, чем в обзоре");
      assert.ok(box[0] >= -2 && box[1] >= 44 && box[2] <= W + 2 && box[3] <= H + 2, id + " видна целиком: " + box);
    }
  }
});

test("Штаб · места у столов и на пуфах достижимы, общий ковёр не занят зоной", () => {
  const ctx = loadShtab(makeDocument()), {SPOTS, SHARED_SPOTS, GAP, route} = ctx.shtabLive, {HOME, COMMONS, ROOM_IDS, blocked} = ctx.shtabRooms;
  for (const id of ROOM_IDS) for (const spot of SPOTS[id].concat(SHARED_SPOTS)) {
    const [x, y] = spot.via || [spot.x, spot.y], path = route(...HOME[id][0], x, y, GAP, []);
    assert.ok(path && path.length, id + ": нет пути к " + spot.k + " " + [x, y]);
    assert.ok(!blocked(x, y, 0.1), id + ": " + spot.k + " " + [x, y] + " внутри мебели");
  }
  for (const spot of SHARED_SPOTS) assert.ok(spot.x >= COMMONS[0] && spot.y <= COMMONS[3], "место на общем ковре " + [spot.x, spot.y]);
});
