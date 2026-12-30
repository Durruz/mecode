"use strict";
require('./window-context.js');
const {test} = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const ui = name => fs.readFileSync(path.join(__dirname, "..", "ui", name), "utf8");
function context(extra = {}) {
  const ctx = vm.createContext({window: {}, document: {dispatchEvent() {}}, Event: class {}, ...extra});
  vm.runInContext(ui("issues.js"), ctx);
  return ctx;
}

test("Ошибка агента: по тексту понятно, что случилось", () => {
  const {providerIssue} = context();
  const cases = {
    missing: ["не удалось запустить `claude`: установлен ли он и есть ли в PATH?: program not found", "не удалось запустить `codex app-server`", "не удалось запустить `D:\\cli\\claude.exe`: установлен ли он и есть ли в PATH?"],
    auth: ["API Error: 401 OAuth token has expired", "Not logged in · Please run /login", "API-ключ не найден. Добавьте его в настройках агентов."],
    limit: ["You've hit your limit · resets 3pm", "You've hit your 5-hour limit · resets 9:10pm (Europe/Moscow)", "HTTP 429 Too Many Requests", "You've hit your usage limit."],
    overloaded: ["API Error: 529 Overloaded", "API Error: 500 Internal server error", "Selected model is at capacity: high demand"],
    offline: ["API Error: Connection error.", "getaddrinfo ENOTFOUND api.anthropic.com", "stream disconnected before completion: error sending request for url", "Unable to connect to API (ECONNREFUSED)"],
    network: ["API Error: Request blocked before it reached Anthropic's API (HTTP 403)"],
    forbidden: ["HTTP 403: model is not available"],
    interrupted: ["Ход прерван перезапуском"],
  };
  for (const [id, texts] of Object.entries(cases)) for (const text of texts) assert.equal(providerIssue(text)?.id, id, text);
  assert.equal(providerIssue(cases.missing[0]).agent, "claude");
  assert.equal(providerIssue(cases.missing[1]).agent, "codex");
  assert.equal(providerIssue(cases.missing[2]).agent, "claude");
  assert.equal(providerIssue("не удалось запустить `opencode`: установлен ли он и есть ли в PATH?").agent, undefined);
  assert.equal(providerIssue("Песочница Codex не запустилась, поэтому его команды не выполняются.").id, "sandbox");
  // Своя команда запуска: агента называет автор сообщения.
  assert.equal(providerIssue("не удалось запустить `D:\\my-cli.exe app-server`", "codex").agent, "codex");
  // Число пятьсот в тексте — ещё не ошибка сервера.
  assert.equal(providerIssue("Файл длиннее 500 строк"), null);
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
