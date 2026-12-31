"use strict";
require('./window-context.js');
const {test} = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const plain = value => JSON.parse(JSON.stringify(value));
const ui = name => fs.readFileSync(path.join(__dirname, "..", "ui", name), "utf8");
function context(extra = {}) {
  const ctx = vm.createContext({window: {}, document: {dispatchEvent() {}}, Event: class {}, ...extra});
  vm.runInContext(ui("issues.js"), ctx);
  return ctx;
}

test("Ошибка агента: разбор из ядра превращается в подпись и подсказку", () => {
  const {providerIssue} = context();
  for (const id of ["sandbox", "missing", "network", "forbidden", "auth", "limit", "overloaded", "offline", "interrupted"]) {
    const issue = providerIssue({id});
    assert.ok(issue.id === id && issue.label && issue.hint, id);
  }
  assert.equal(providerIssue({id: "missing", agent: "codex"}).label, "Codex не найден");
  assert.equal(providerIssue({id: "forbidden"}).code, "HTTP 403");
  assert.equal(providerIssue(undefined), null);
  assert.equal(providerIssue({id: "новая причина"}), null, "ядро новее окна: ошибка показывается обычным текстом");
});

test("Ошибка агента: время обновления лимита берётся только из точных данных", () => {
  const {limitReset} = context();
  const now = 1_000_000;
  assert.equal(limitReset(undefined, now), 0);
  assert.equal(limitReset({windows: [{used_percent: 40, resets_at: 5000}]}, now), 0);
  assert.equal(limitReset({windows: [{used_percent: 100, resets_at: 900}]}, now), 0);
  assert.equal(limitReset({windows: [{used_percent: 100, resets_at: 5000}, {used_percent: 99.5, resets_at: 9000}, {used_percent: 10, resets_at: 99000}]}, now), 9000);
});

test("Ошибка агента: кнопки нужны, пока после неё не писали", () => {
  const {issueIsPast} = context();
  const error = {seq: 5, kind: "error", author: "claude"};
  assert.equal(issueIsPast([error, {seq: 6, kind: "chat", author: "codex"}, {seq: 7, kind: "activity", author: "claude"}], error), false);
  assert.equal(issueIsPast([{seq: 4, kind: "chat", author: "user"}, error], error), false);
  assert.equal(issueIsPast([error, {seq: 6, kind: "chat", author: "user"}], error), true);
  assert.equal(issueIsPast([error, {seq: 6, kind: "chat", author: "claude"}], error), true);
});

test("Агенты: состояние складывается из программы, входа и текущего действия", () => {
  const ctx = context();
  const state = items => { ctx.next = items; return vm.runInContext("agentSetup.items=next;agentState('claude')", ctx); };
  assert.equal(state(null), "unknown");
  assert.equal(state({claude: {version: null, signed_in: null}}), "missing");
  assert.equal(state({claude: {version: "2.1.356", signed_in: false}}), "signed-out");
  assert.equal(state({claude: {version: "2.1.356", signed_in: true}}), "ready");
  // CLI не сообщил о входе: не пугаем, ошибка входа будет видна в чате.
  assert.equal(state({claude: {version: "2.1.356", signed_in: null}}), "ready");
  vm.runInContext("agentSetup.work.set('claude','installing')", ctx);
  assert.equal(vm.runInContext("agentState('claude')", ctx), "installing");
});

test("Первые задачи видит только новичок и только в пустом чате", () => {
  const home = ui("home.js");
  const ctx = vm.createContext({});
  vm.runInContext(home.slice(home.indexOf("function showsStarters("), home.indexOf("function starterAgent(")), ctx);
  const used = {last_activity: "2026-01-01"};
  assert.equal(ctx.showsStarters(null, []), true);
  assert.equal(ctx.showsStarters({}, [used, used]), true);
  assert.equal(ctx.showsStarters(used, [used]), false);
  assert.equal(ctx.showsStarters({workflow: true}, []), false);
  assert.equal(ctx.showsStarters(null, [used, used, used]), false);
  // Чаты сценариев создаёт не человек.
  assert.equal(ctx.showsStarters(null, [used, {...used, workflow: true}, {...used, workflow: true}]), true);
});

test("Лимит исчерпан: первая кнопка продолжает задачу тем же агентом", async () => {
  const sent = [];
  function element(tag, className = "", value = "") {
    const el = {tag, className, textContent: value, dataset: {}, type: "", disabled: false, children: [], handlers: {}};
    el.classList = {added: new Set(), add(name) { el.classList.added.add(name); }, remove(name) { el.classList.added.delete(name); }};
    el.append = (...items) => el.children.push(...items);
    el.replaceChildren = (...items) => { el.children = items; };
    el.setAttribute = (name, val) => { el[name] = val; };
    el.addEventListener = (name, fn) => { el.handlers[name] = fn; };
    return el;
  }
  const ctx = context({
    window: {__TAURI__: {core: {invoke() {}}}},
    node: element,
    rooms: new Map([["room-1", {workflow: false}]]),
    history: new Map([["room-1", new Map()]]),
    activeId: "room-1",
    providerInfo: new Map([["claude", {alias: "claude"}], ["codex", {alias: "codex", enabled: true}]]),
    names: {claude: "Claude Code", codex: "Codex"},
    messageAgents: ["claude", "codex"],
    disabledAgentMap: {},
    cliAccounts: {open() {}},
    quotas: {}, clock: {format: when => when.toISOString().slice(11, 16)},
    roomPath: (roomId, path) => `/api/rooms/${roomId}${path}`,
    request: async (...args) => { sent.push(args); },
  });
  const card = element("div");
  ctx.appendIssueActions(card, {id: "limit"}, {room_id: "room-1", author: "claude", kind: "error", seq: 1});
  const buttons = card.children[0].children[0].children;
  assert.deepEqual(buttons.map(button => button.textContent), ["Продолжить", "Продолжить с Codex", "Аккаунты", "Повторить"]);
  assert.equal(buttons[0].className, "issue-button issue-main");
  await buttons[0].handlers.click();
  assert.equal(sent.length, 1);
  assert.equal(sent[0][0], "/api/rooms/room-1/messages");
  assert.equal(sent[0][1], "POST");
  assert.equal(sent[0][2].text, "@claude Продолжай с того места, на котором остановился.");
  // Время обновления известно: можно попросить подождать. Чат уже ждёт: можно отказаться.
  const again = () => { const next = element("div"); ctx.appendIssueActions(next, {id: "limit"}, {room_id: "room-1", author: "claude", kind: "error", seq: 1}); return next.children[0].children[0].children; };
  const reset = Math.floor(Date.now() / 1000) + 7200;
  ctx.quotas.claude = {windows: [{used_percent: 100, resets_at: reset}]};
  assert.match(again()[1].textContent, /^Продолжить .*в \d\d:\d\d$/);
  await again()[1].handlers.click();
  assert.deepEqual(JSON.parse(JSON.stringify(sent.at(-1))), ["/api/rooms/room-1/resume", "PUT", {agent: "claude", wait: true}]);
  ctx.rooms.get("room-1").resume = {agent: "claude", at: new Date(reset * 1000).toISOString()};
  assert.equal(again()[1].textContent, "Не продолжать");
  await again()[1].handlers.click();
  assert.equal(sent.at(-1)[2].wait, false);
  // В остальных карточках ошибок кнопки «Продолжить» нет.
  for (const issue of [{id: "sandbox"}, {id: "missing"}, {id: "missing", agent: "claude"}, {id: "auth"}, {id: "forbidden"}, {id: "network"}, {id: "offline"}, {id: "other"}]) {
    const other = element("div");
    ctx.appendIssueActions(other, issue, {room_id: "room-1", author: "claude", kind: "error", seq: 2});
    const labels = other.children[0].children[0].children.map(button => button.textContent);
    assert.equal(labels.includes("Продолжить"), false, `${issue.id} ${labels.join(", ")}`);
  }
});

/** Карточка лимита без окна: `sent` — что ушло в ядро, `press` — нажать кнопку по подписи. */
function limitCard(extra = {}) {
  const sent = [];
  function element(tag, className = "", value = "") {
    const el = {tag, className, textContent: value, dataset: {}, disabled: false, children: [], handlers: {}, classList: {add() {}, remove() {}}};
    el.append = (...items) => el.children.push(...items);
    el.replaceChildren = (...items) => { el.children = items; };
    el.setAttribute = (name, val) => { el[name] = val; };
    el.addEventListener = (name, fn) => { el.handlers[name] = fn; };
    return el;
  }
  const ctx = context({
    window: {__TAURI__: {core: {invoke() {}}}, ...extra.window}, node: element,
    rooms: new Map([["r", {id: "r", default_target: extra.target || "claude"}]]), history: new Map([["r", new Map()]]), activeId: "r",
    providerInfo: new Map([["claude", {alias: "claude", enabled: true}], ["codex", {alias: "codex", enabled: true}]]),
    names: {claude: "Claude", codex: "Codex"}, messageAgents: ["claude", "codex"], disabledAgentMap: {}, cliAccounts: {open() {}}, quotas: {},
    clock: {format: when => when.toISOString().slice(11, 16)}, uiLocale: "ru", roomPath: (id, path) => path,
    request: async (...args) => { sent.push(args); }, modeCalls: () => Boolean(extra.mode), setChatMode: (id, mode) => sent.push(["режим", id, mode]),
    moveChatTarget: async (...args) => { if (extra.stuck) throw new Error("Диск занят"); sent.push(["получатель", ...args]); }
  });
  const card = element("div");
  ctx.appendIssueActions(card, {id: "limit"}, {room_id: "r", author: extra.author || "claude", kind: "error", seq: 1});
  const [buttons, status] = card.children[0].children;
  const labels = () => buttons.children.map(button => button.textContent);
  const press = async label => { await buttons.children.find(button => button.textContent === label).handlers.click(); return status.textContent; };
  return {ctx, sent, labels, press};
}

test("Продолжить с другим агентом: сначала меняется получатель чата, потом уходит просьба", async () => {
  for (const [author, other, name, was] of [["claude", "codex", "Codex", "Claude"], ["codex", "claude", "Claude", "Codex"]]) {
    const {sent, press} = limitCard({author, mode: true});
    assert.equal(await press("Продолжить с " + name), "");
    assert.deepEqual(plain(sent), [["получатель", "r", other, author], ["режим", "r", ""],
      ["/messages", "POST", {text: `@${other} продолжи задачу: ${was} упёрся в лимит.`}]]);
  }
  const {sent, press} = limitCard({stuck: true});
  assert.equal(await press("Продолжить с Codex"), "Диск занят");
  assert.deepEqual(plain(sent), [], "получатель не сменился — сообщение не ушло");
});

test("Продолжить после лимита: ядро ищет свободный аккаунт, без спроса не переключает", async () => {
  const asked = [], replies = [{kind: "offer", id: "third", name: "Третий", left: 64.4, pinned: false}, {kind: "sent", name: "Третий"}];
  const {sent, labels, press} = limitCard({window: {cliAccounts: {managed: () => true, goOn: async (...args) => { asked.push(args); return replies.shift(); }}}});
  assert.equal(await press("Продолжить"), "Автопереключение выключено. На «Третий» осталось 64%.");
  assert.deepEqual(labels(), ["Продолжить на «Третий»", "Продолжить с Codex", "Аккаунты", "Повторить"]);
  assert.equal(await press("Продолжить на «Третий»"), "");
  assert.deepEqual(plain(asked), [["claude", "r", null], ["claude", "r", "third"]]);
  assert.deepEqual(plain(sent), [], "просьбу продолжить отправляет само ядро");
  const {ctx} = limitCard(), at = Math.floor(Date.now() / 1000) + 3600;
  assert.match(ctx.limitWay({kind: "offer", name: "А", left: 9, pinned: true}), /^Чат закреплён/);
  assert.match(ctx.limitWay({kind: "wait", name: "Второй", at, several: true}), /^Свободных аккаунтов нет\. Первым обновится «Второй»: .*в \d\d:\d\d\.$/);
  assert.match(ctx.limitWay({kind: "wait", name: "Основной", at, several: false}), /^Лимит обновится .*в \d\d:\d\d\.$/);
  assert.match(ctx.limitWay({kind: "wait", name: "Основной", at: null}), /провайдер не сообщил/);
});

test("Вернуть прежнего агента предлагаем, только когда его лимит точно есть", () => {
  const {ctx} = limitCard();
  const later = Math.floor(Date.now() / 1000) + 3600;
  assert.equal(ctx.limitIsBack("claude", "r"), false, "данных нет");
  ctx.quotas.claude = {windows: [{used_percent: 100, resets_at: later}]};
  assert.equal(ctx.limitIsBack("claude", "r"), false);
  ctx.quotas.claude = {windows: [{used_percent: 12, resets_at: later}]};
  assert.equal(ctx.limitIsBack("claude", "r"), true);
  ctx.window.cliAccounts = {refused: () => true};
  assert.equal(ctx.limitIsBack("claude", "r"), false, "проценты обещают остаток, а провайдер отказал");
});
