"use strict";
require('./window-context.js');
const {test} = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const ui = name => fs.readFileSync(path.join(__dirname, "..", "ui", name), "utf8");

const plain = value => JSON.parse(JSON.stringify(value));

function context(extra = {}) {
  return vm.createContext({
    names: {claude: "Claude", codex: "Codex", system: "Система"},
    activeId: "r1",
    ...extra,
  });
}

test("Непрерывная работа: доступны только обычные неархивные чаты и включённые агенты", () => {
  const ctx = context();
  vm.runInContext(ui("persistent.js"), ctx);
  const rooms = [
    {id: "r1", title: "A"},
    {id: "r2", title: "B", archived: true},
    {id: "r3", title: "C", workflow: true},
    null,
  ];
  assert.deepEqual(plain([...ctx.persistentChats(rooms)].map(room => room.id)), ["r1"]);
  const providers = [
    {id: "claude", name: "Claude", enabled: true},
    {id: "codex", name: "Codex", enabled: false},
    {id: "acp-x", name: "API", enabled: true},
  ];
  assert.deepEqual(plain(ctx.persistentAgentChoices(providers)), [["claude", "Claude"], ["acp-x", "API"]]);
  assert.equal(ctx.persistentPickAgent(providers, {default_target: "codex"}), "claude");
  assert.equal(ctx.persistentPickAgent(providers, {default_target: "acp-x"}), "acp-x");
  assert.equal(ctx.persistentAgentLabel(providers, "acp-x"), "API");
  assert.equal(ctx.persistentAgentLabel(providers, "missing"), "missing");
  assert.equal(ctx.persistentStatusName("active"), "Работает");
  assert.equal(ctx.persistentStatusName("unknown"), "unknown");
});

test("Непрерывная работа: синтетический раунд показывается разделителем, а не текстом инструкции", () => {
  const ctx = context({
    node: (tag, cls, text) => ({tag, cls, text, title: ""}),
  });
  vm.runInContext(ui("persistent.js"), ctx);
  const text = '<mecode_persistent_round>\nЦель: "Довести тесты\\nдо зелёного"\nРаунд: 3/50. Бюджет: 120 мин с 2026-01-01.\n...';
  const info = ctx.persistentRoundInfo(text);
  assert.equal(info.round, 3);
  assert.equal(info.total, 50);
  assert.equal(info.minutes, 120);
  assert.equal(info.objective, "Довести тесты\nдо зелёного");
  const divider = ctx.persistentRoundNode({text});
  assert.equal(divider.cls, "context-clear persistent-round");
  assert.equal(divider.text, "Непрерывная работа · раунд 3 из 50");
  assert.match(divider.title, /^Цель: Довести тесты\nдо зелёного$/);
  const fallback = ctx.persistentRoundNode({text: "неизвестный текст"});
  assert.equal(fallback.text, "Раунд непрерывной работы");
});

function dom() {
  const all = [];
  function make(tag, cls = "", text = "") {
    const el = {
      tag, cls, value: "", checked: false, disabled: false, hidden: false, isConnected: true,
      children: [], listeners: {}, dataset: {},
      get textContent() { return this.text; }, set textContent(next) { this.text = next; },
      classList: {remove() {}, toggle() {}},
      append(...items) { this.children.push(...items); },
      replaceChildren(...items) { this.children = items; },
      setAttribute(key, value) { this[key] = value; },
      addEventListener(key, run) { this.listeners[key] = run; },
      run(key, event = {}) { return this.listeners[key]?.(event); },
      Item: null,
    };
    el.text = text;
    all.push(el);
    return el;
  }
  return {all, make};
}

function settingsHarness({enabled = false, rooms = [{id: "r1", title: "Тест", default_target: "claude"}], providers, run = null} = {}) {
  const {all, make} = dom();
  const calls = [];
  const statuses = {done: [], errors: []};
  const forms = [];
  const ctx = vm.createContext({
    names: {claude: "Claude"},
    activeId: "r1",
    node: make,
    addOption(select, value, label) { select.children.push({value, label}); select.value = select.value || value; },
    bbCard: (title, ...rows) => make("section", "bb-card", title),
    bbRow: (title, description, control) => make("div", "bb-row", title),
    settingsButton: (label, run) => { const b = make("button", "bb-button", label); b.onclick = run; return b; },
    settingsField: (label, input) => make("label", "", label),
    settingsForm(page, fields, action, submit) {
      const form = make("form", "settings-fields");
      form.submit = submit;
      form.button = make("button", "send", action);
      forms.push(form);
      page.append(form);
    },
    showError(id, error) { statuses.errors.push(error ? error.message || String(error) : null); },
    async saveCoreSettings(patch) { calls.push(["settings", patch]); Object.assign(state.config, patch); },
    async request(url, method = "GET", body) {
      calls.push([method, url, body]);
      if (url === "/api/settings") return {...state.config};
      if (url === "/api/rooms") return rooms;
      if (url === "/api/providers") return providers;
      if (url === "/api/rooms/r1/persistent" && method === "GET") return state.run;
      if (url === "/api/rooms/r1/persistent" && method === "POST") { state.run = {status: "active", rounds: 0, ...body, id: "run1", started_at: "2026-01-01T10:00:00Z"}; return state.run; }
      if (url === "/api/rooms/r1/persistent/stop" && method === "POST") { state.run = {...state.run, status: "stopped", reason: "Остановлено пользователем"}; return state.run; }
      throw new Error(`unexpected ${method} ${url}`);
    },
    setTimeout() { return 1; },
    clearTimeout() {},
    TextEncoder,
  });
  const state = {config: {persistent_mode_enabled: enabled}, run};
  return {ctx, all, calls, statuses, forms, state};
}

test("Непрерывная работа: выключатель, запуск, статус и остановка через HTTP API", async () => {
  const providers = [{id: "claude", name: "Claude", enabled: true}, {id: "codex", name: "Codex", enabled: false}];
  const h = settingsHarness({enabled: false, providers});
  vm.runInContext(ui("persistent.js"), h.ctx);
  const page = {isConnected: true, append(...items) { this.children = items; }, children: []};
  await h.ctx.renderPersistentSettings(page);

  const find = cls => h.all.filter(el => el.cls === cls);
  const enable = find("bb-switch")[0];
  const selects = find("bb-select");
  const [chatSelect, agentSelect] = selects;
  assert.equal(enable.checked, false);
  assert.deepEqual(plain(chatSelect.children.map(o => o.value)), ["r1"]);
  assert.deepEqual(plain(agentSelect.children.map(o => o.value)), ["claude"]);
  assert.equal(agentSelect.value, "claude");

  // Включение функции сохраняется в настройках Mecode.
  enable.checked = true;
  await enable.run("change");
  assert.deepEqual(plain(h.calls.at(-2)), ["settings", {persistent_mode_enabled: true}]);
  assert.equal(h.state.config.persistent_mode_enabled, true);
  assert.equal(enable.disabled, false);

  // Ошибка сохранения возвращает переключатель и показывает причину.
  h.ctx.saveCoreSettings = async () => { throw new Error("диск занят"); };
  enable.checked = false;
  await enable.run("change");
  assert.equal(enable.checked, true);
  assert.ok(h.statuses.errors.at(-1).includes("диск занят"));

  const form = h.forms[0];
  const textarea = find("").find(el => el.tag === "textarea");
  const numbers = h.all.filter(el => el.tag === "input" && el.type === "number");
  assert.equal(numbers.length, 2);
  assert.equal(numbers[0].value, "50");
  assert.equal(numbers[1].value, "120");

  // Пустая цель и неверные лимиты не отправляются.
  await assert.rejects(form.submit(), /Опишите цель/);
  textarea.value = "Сделать тесты зелёными";
  numbers[0].value = "0";
  await assert.rejects(form.submit(), /от 1 до 500/);
  numbers[0].value = "50";
  numbers[1].value = "2000";
  await assert.rejects(form.submit(), /от 1 до 1440/);
  numbers[1].value = "120";

  const result = await form.submit();
  assert.equal(result, false, "успешный запуск сам показывает сообщение в статусе");
  const post = h.calls.find(([method, url]) => method === "POST" && url === "/api/rooms/r1/persistent");
  assert.deepEqual(plain(post[2]), {objective: "Сделать тесты зелёными", agent: "claude", max_rounds: 50, max_minutes: 120});
  assert.equal(h.state.run.status, "active");
  assert.equal(h.state.run.objective, "Сделать тесты зелёными");

  // Статус активного цикла показывает раунд и лимит; кнопка остановки отправляет запрос.
  const stop = h.all.find(el => el.tag === "button" && el.text === "Остановить");
  assert.equal(stop.hidden, false);
  assert.equal(stop.disabled, false);
  await stop.onclick();
  const stopCall = h.calls.find(([method, url]) => method === "POST" && url === "/api/rooms/r1/persistent/stop");
  assert.ok(stopCall);
  assert.equal(h.state.run.status, "stopped");
  assert.equal(stop.disabled, true);
  assert.equal(stop.hidden, false);

  // Запуск отклонён сервером — ошибка показывается и статус не подменяется.
  h.ctx.request = async (url, method) => {
    if (method === "POST") throw new Error("непрерывный запуск уже активен");
    return {status: "active", objective: "Старая", rounds: 1, max_rounds: 50, max_minutes: 120, agent: "claude", started_at: "2026-01-01T10:00:00Z"};
  };
  // В настоящем settingsForm ошибка submit показывается в settings-error; здесь она приходит из submit.
  await assert.rejects(form.submit(), /уже активен/);
  // Отказ сервера не подменяет показанный статус: строка остаётся прежней.
  assert.equal(h.state.run.status, "stopped");
  const title = h.all.find(el => el.tag === "strong" && el.text.startsWith("Остановлено"));
  assert.ok(title, "строка статуса не изменилась после отказа");
  assert.equal(plain(h.statuses.errors.at(-1)), null, "перед отправкой старая ошибка сбрасывается");
});
