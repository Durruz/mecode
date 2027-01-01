"use strict";

const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const source = fs.readFileSync(path.join(__dirname, "..", "ui", "shtab-client.js"), "utf8");

function reply(status, body) {
  return { ok: status >= 200 && status < 300, status, json: async () => body };
}

function snapshot(revision, tasks = [], agents = []) {
  return { version: 1, revision, agents, tasks, events: [] };
}

function task(id, title, status = "queued", agent_id = null) {
  return { id, title, status, agent_id, updated_at: "2026-01-01T00:00:00Z" };
}

function harness({ routes = [], standalone = false, keys = { api: "secret-key" }, onProviders } = {}) {
  const calls = [];
  const snapshots = [];
  const errors = [];
  const sockets = [];
  let routesNow = routes.slice();
  const fetch = async (url, init = {}) => {
    const body = init.body ? JSON.parse(init.body) : undefined;
    calls.push({ url, method: init.method || "GET", headers: { ...(init.headers || {}) }, body, signal: init.signal });
    const handler = routesNow.shift();
    if (!handler) throw new Error(`нет ответа для ${init.method || "GET"} ${url}`);
    return handler({ url, method: init.method || "GET", body, headers: init.headers || {} });
  };
  class FakeSocket {
    constructor(url) {
      this.url = url;
      this.listeners = {};
      this.closed = false;
      sockets.push(this);
    }
    addEventListener(type, fn) { (this.listeners[type] = this.listeners[type] || []).push(fn); }
    emit(type, event) { for (const fn of this.listeners[type] || []) fn(event); }
    close() { if (!this.closed) { this.closed = true; this.emit("close", {}); } }
  }
  const window = { MECODE_API: "http://127.0.0.1:7878", MECODE_KEYS: keys };
  const context = vm.createContext({ window, console, fetch, WebSocket: FakeSocket, AbortController, setTimeout, clearTimeout, JSON, Promise });
  vm.runInContext(source, context, { filename: "shtab-client.js" });
  const client = window.createShtabClient({
    onSnapshot: value => snapshots.push(value),
    onError: (error, extra) => errors.push({ error, extra }),
    standalone, onProviders,
  });
  return {
    client, calls, snapshots, errors, sockets, window,
    push(...more) { routesNow.push(...more); },
    flush: () => new Promise(resolve => setImmediate(resolve)),
  };
}

test("Штаб-клиент · отдельное окно обновляет список исполнителей без смены revision", async () => {
  const updates = [];
  const bench = harness({standalone: true, onProviders: team => updates.push(Array.from(team, a => a.name)), routes: [
    () => reply(200, snapshot(1)),
    ({url, headers}) => {
      assert.match(url, /\/api\/providers$/);
      assert.equal(headers["X-Mecode-Token"], "secret-key");
      return reply(200, [{id:"codex", name:"Codex", enabled:true}, {id:"claude", enabled:false}]);
    },
    () => reply(200, {revision:1}),
    () => reply(200, [{id:"acp-job", name:"Мой профиль", enabled:true}]),
  ]});
  await bench.client.show();
  const socket = bench.sockets[0];
  socket.emit("open");
  await bench.flush();
  socket.emit("message", {data: JSON.stringify({type:"acp_profiles_changed"})});
  await bench.flush();
  assert.deepEqual(updates, [["Codex"], ["Мой профиль"]]);
  bench.client.hide();
  bench.client.receive({type:"acp_profiles_changed"});
  assert.equal(bench.calls.length, 4);
});

test("Штаб-клиент · первый показ читает снимок с ключом, возврат сверяет revision один раз", async () => {
  const bench = harness({
    routes: [
      ({ url, method, headers }) => {
        assert.equal(url, "http://127.0.0.1:7878/api/shtab");
        assert.equal(method, "GET");
        assert.equal(headers["X-Mecode-Token"], "secret-key");
        return reply(200, snapshot(1, [task("a", "Кольца")]));
      },
      () => reply(200, { revision: 1 }),
      () => reply(200, { revision: 2 }),
      () => reply(200, snapshot(2, [task("a", "Кольца"), task("b", "Камера")])),
    ],
  });

  const first = await bench.client.show();
  assert.equal(first.revision, 1);
  assert.equal(bench.snapshots.length, 1);
  assert.equal(bench.calls.length, 1, "первый показ — один полный снимок");

  bench.client.hide();
  const same = await bench.client.show();
  assert.equal(same.revision, 1);
  assert.equal(bench.calls.length, 2);
  assert.equal(bench.calls[1].url, "http://127.0.0.1:7878/api/shtab/revision", "возврат сверяет только revision");
  assert.equal(bench.snapshots.length, 1, "та же версия не вызывает onSnapshot повторно");

  bench.client.hide();
  const changed = await bench.client.show();
  assert.equal(changed.revision, 2);
  assert.equal(bench.calls.length, 4);
  assert.equal(bench.calls[2].url, "http://127.0.0.1:7878/api/shtab/revision");
  assert.equal(bench.calls[3].url, "http://127.0.0.1:7878/api/shtab", "изменилась версия — прочитан полный снимок");
  assert.equal(bench.snapshots.length, 2);
});

test("Штаб-клиент · shtab_changed без дублей, скрытый экран молчит, возврат сверяет версию", async () => {
  const bench = harness({
    routes: [
      () => reply(200, snapshot(1)),
      () => reply(200, snapshot(2)),
      () => reply(200, { revision: 3 }),
      () => reply(200, snapshot(3)),
    ],
  });
  await bench.client.show();
  assert.equal(bench.calls.length, 1);

  bench.client.receive({ type: "shtab_changed", revision: 1 });
  await bench.flush();
  assert.equal(bench.calls.length, 1, "та же версия — дубль, запроса нет");

  await bench.client.receive({ type: "shtab_changed", revision: 2 });
  await bench.flush();
  assert.equal(bench.calls.length, 2);
  assert.equal(bench.calls[1].url, "http://127.0.0.1:7878/api/shtab", "новая версия — полный снимок");
  assert.equal(bench.snapshots.at(-1).revision, 2);

  bench.client.hide();
  bench.client.receive({ type: "shtab_changed", revision: 3 });
  bench.client.connected();
  await bench.flush();
  assert.equal(bench.calls.length, 2, "скрытый клиент не делает запросов");

  const back = await bench.client.show();
  assert.equal(back.revision, 3);
  assert.equal(bench.calls.length, 4);
  assert.equal(bench.calls[2].url, "http://127.0.0.1:7878/api/shtab/revision", "возврат сверяет revision один раз");
  assert.equal(bench.calls[3].url, "http://127.0.0.1:7878/api/shtab");
});

test("Штаб-клиент · скрытие отбрасывает устаревший ответ и не шлёт лишнего", async () => {
  let resolveFirst;
  const first = new Promise(resolve => { resolveFirst = resolve; });
  const bench = harness({
    routes: [
      () => first,
      () => reply(200, snapshot(2)),
    ],
  });
  const loading = bench.client.show();
  await bench.flush();
  assert.equal(bench.calls.length, 1);
  bench.client.hide();
  resolveFirst(reply(200, snapshot(1)));
  await loading;
  await bench.flush();
  assert.equal(bench.snapshots.length, 0, "поздний ответ скрытого клиента не показан");
  const shown = await bench.client.show();
  assert.equal(shown.revision, 2, "после возврата прочитан свежий снимок");
  assert.equal(bench.snapshots.length, 1);
  assert.equal(bench.snapshots[0].revision, 2);
  // Никаких опросов по таймеру: после ожидания запросов больше нет.
  await new Promise(resolve => setTimeout(resolve, 30));
  assert.equal(bench.calls.length, 2);
});

test("Штаб-клиент · быстрый возврат во время первого GET сразу начинает новую загрузку", async () => {
  let finishOld, finishNew;
  const bench = harness({ routes: [
    () => new Promise(resolve => { finishOld = resolve; }),
    () => new Promise(resolve => { finishNew = resolve; }),
  ] });
  const first = bench.client.show();
  bench.client.hide();
  const back = bench.client.show();
  assert.equal(bench.calls[0].signal.aborted, true);
  assert.equal(bench.calls.length, 2);
  finishOld(reply(200, snapshot(1)));
  await first;
  const also = bench.client.connected();
  assert.equal(bench.calls.length, 2, "завершение старого GET не снимает блокировку нового");
  finishNew(reply(200, snapshot(2)));
  assert.equal((await back).revision, 2);
  await also;
  assert.deepEqual(bench.snapshots, [snapshot(2)]);
  assert.equal(bench.errors.length, 0);
});

test("Штаб-клиент · параллельные события upgraded и connected дают один запрос", async () => {
  let resolveRevision;
  const revision = new Promise(resolve => { resolveRevision = resolve; });
  const bench = harness({
    routes: [
      () => reply(200, snapshot(1)),
      () => revision,
      () => reply(200, snapshot(2)),
    ],
  });
  await bench.client.show();
  bench.client.hide();
  // Пока экран скрыт, возвращаем и дважды просим сверку, пока ответ ещё в пути.
  bench.client.show();
  bench.client.connected();
  bench.client.connected();
  await bench.flush();
  assert.equal(bench.calls.length, 2, "connected и show дали одну сверку revision");
  assert.equal(bench.calls[1].url, "http://127.0.0.1:7878/api/shtab/revision");
  resolveRevision(reply(200, { revision: 2 }));
  await bench.flush();
  await bench.flush();
  assert.equal(bench.calls.length, 3);
  assert.equal(bench.calls[2].url, "http://127.0.0.1:7878/api/shtab");
  assert.equal(bench.snapshots.at(-1).revision, 2);
});

test("Штаб-клиент · вторая правка в очереди сохраняет чужую новую задачу после 409", async () => {
  const a = task("a", "Старое"), renamed = task("a", "Новое");
  const b = task("b", "Моя"), c = task("c", "Чужая");
  const bench = harness({ routes: [
    () => reply(200, snapshot(1, [a])),
    () => reply(409, snapshot(2, [a, c])),
    ({ body }) => reply(200, snapshot(3, body.tasks)),
    ({ body }) => reply(200, snapshot(4, body.tasks)),
  ] });
  await bench.client.show();
  const first = bench.client.save([renamed]);
  const second = bench.client.save([renamed, b]);
  await first;
  const result = await second;
  assert.deepEqual(bench.calls[2].body, { revision: 2, tasks: [renamed, c] });
  assert.deepEqual(bench.calls[3].body, { revision: 3, tasks: [renamed, c, b] });
  assert.deepEqual(result.tasks, [renamed, c, b]);
  assert.equal(bench.errors.length, 0);
});

test("Штаб-клиент · переименование сохраняет чужой статус и назначение исполнителя", async () => {
  const bench = harness({ routes: [
    () => reply(200, snapshot(1, [task("a", "Старое")])),
    () => reply(409, snapshot(2, [task("a", "Старое", "done", "room-2")])),
    ({ body }) => reply(200, snapshot(3, body.tasks)),
  ] });
  await bench.client.show();
  const result = await bench.client.save([task("a", "Новое")]);
  const expected = [task("a", "Новое", "done", "room-2")];
  assert.deepEqual(bench.calls[2].body, { revision: 2, tasks: expected });
  assert.deepEqual(result.tasks, expected);
  assert.equal(bench.errors.length, 0);
});

test("Штаб-клиент · отмена своей первой правки и удаление задачи в очереди не теряются", async () => {
  const a = task("a", "Старое"), b = task("b", "Удалить"), c = task("c", "Чужая");
  const bench = harness({ routes: [
    () => reply(200, snapshot(1, [a, b])),
    () => reply(409, snapshot(2, [a, b, c])),
    ({ body }) => reply(200, snapshot(3, body.tasks)),
    ({ body }) => reply(200, snapshot(4, body.tasks)),
  ] });
  await bench.client.show();
  const first = bench.client.save([task("a", "Новое"), b]);
  const second = bench.client.save([a]);
  await Promise.all([first, second]);
  assert.deepEqual(bench.calls[3].body.tasks, [a, c]);
  assert.ok(bench.snapshots.slice(1).every(s => s.tasks.every(t => t.id !== "b")));
});

test("Штаб-клиент · назначение исполнителя поверх свежего GET не откатывает имя и статус", async () => {
  let finish;
  const bench = harness({ routes: [
    () => reply(200, snapshot(1, [task("a", "Старое")])),
    () => new Promise(resolve => { finish = resolve; }),
    () => reply(200, snapshot(3, [task("a", "Новое", "done")])),
    ({ body }) => reply(200, snapshot(4, body.tasks)),
  ] });
  await bench.client.show();
  const saving = bench.client.save([task("a", "Старое", "queued", "room-2")]);
  await bench.flush();
  await bench.client.receive({ type: "shtab_changed", revision: 3 });
  finish(reply(409, snapshot(2, [task("a", "Старое")])));
  await saving;
  assert.deepEqual(bench.calls[3].body, { revision: 3, tasks: [task("a", "Новое", "done", "room-2")] });
  assert.deepEqual(bench.snapshots.map(s => s.revision), [1, 3, 4]);
});

test("Штаб-клиент · сохранение задач и конфликт revision без потери правок", async () => {
  const base = [task("a", "Старое")];
  const bench = harness({
    routes: [
      () => reply(200, snapshot(1, base)),
      ({ body }) => {
        assert.deepEqual(body, { revision: 1, tasks: [task("a", "Моё имя", "working", null), task("b", "Моя новая")] });
        return reply(409, snapshot(2, [task("a", "Старое", "done"), task("c", "Чужая новая")]));
      },
      ({ body }) => {
        assert.equal(body.revision, 2, "после конфликта шлём свежую версию");
        assert.deepEqual(body.tasks.map(t => t.id), ["a", "c", "b"]);
        assert.equal(body.tasks[0].title, "Моё имя");
        assert.equal(body.tasks[0].status, "working");
        assert.equal(body.tasks[1].title, "Чужая новая", "чужая новая задача цела при слиянии");
        return reply(200, snapshot(3, body.tasks));
      },
    ],
  });
  await bench.client.show();
  const local = [task("a", "Моё имя", "working"), task("b", "Моя новая")];
  const saved = await bench.client.save(local);
  assert.equal(bench.calls.length, 3, "после 409 сохранение сразу повторено");
  assert.equal(bench.calls[1].method, "PUT");
  assert.deepEqual(bench.calls[1].body, { revision: 1, tasks: local });
  assert.equal(bench.calls[2].body.revision, 2);
  assert.equal(bench.errors.length, 0, "успешный повтор не показывает ошибку");
  assert.equal(saved.revision, 3);
  assert.deepEqual(saved.tasks.map(t => t.id), ["a", "c", "b"], "сохранены и моя правка, и чужая задача");
  assert.equal(saved.tasks[0].title, "Моё имя");
  assert.equal(saved.tasks[1].title, "Чужая новая", "чужая новая задача при слиянии цела");
  assert.equal(bench.snapshots.at(-1).tasks[0].title, "Моё имя", "пользовательские правки остались на экране");
});

test("Штаб-клиент · 409 дважды подряд, затем успех: правка на сервере, ошибки не показаны", async () => {
  const bench = harness({
    routes: [
      () => reply(200, snapshot(1, [task("a", "Старое")])),
      ({ body }) => {
        assert.equal(body.revision, 1);
        return reply(409, snapshot(2, [task("a", "Старое", "done"), task("c", "Чужая новая")]));
      },
      ({ body }) => {
        assert.equal(body.revision, 2);
        assert.deepEqual(body.tasks.map(t => t.id), ["a", "c", "b"]);
        return reply(409, snapshot(3, [task("a", "Старое", "done"), task("c", "Чужая новая"), task("d", "Ещё чужая")]));
      },
      ({ body }) => {
        assert.equal(body.revision, 3);
        assert.deepEqual(body.tasks.map(t => t.id), ["a", "c", "d", "b"]);
        assert.equal(body.tasks[0].title, "Моё имя");
        assert.equal(body.tasks[1].title, "Чужая новая");
        assert.equal(body.tasks[2].title, "Ещё чужая", "все чужие новые задачи целы");
        assert.equal(body.tasks[3].title, "Моя новая");
        return reply(200, snapshot(4, body.tasks));
      },
    ],
  });
  await bench.client.show();
  const saved = await bench.client.save([task("a", "Моё имя", "working"), task("b", "Моя новая")]);
  assert.equal(bench.calls.length, 4, "два конфликта и успешная третья попытка");
  assert.equal(bench.errors.length, 0, "промежуточные конфликты не показаны как ошибки");
  assert.equal(saved.revision, 4);
  assert.equal(saved.tasks[0].title, "Моё имя", "правка на сервере");
  assert.deepEqual(saved.tasks.map(t => t.id), ["a", "c", "d", "b"]);
  assert.equal(bench.snapshots.at(-1).revision, 4);
});

test("Штаб-клиент · отклонённое добавление уходит из очереди, следующий PUT не содержит его", async () => {
  const a = task("a", "На месте"), bad = task("b", "я".repeat(301)), c = task("c", "Короткая");
  const bench = harness({routes: [
    () => reply(200, snapshot(1, [a])),
    () => reply(400, {error: "название слишком длинное"}),
    ({ body }) => reply(200, snapshot(2, body.tasks)),
  ]});
  await bench.client.show();
  const first = bench.client.save([a, bad]);
  const second = bench.client.save([a, bad, c]);
  await assert.rejects(first, /название/);
  const saved = await second;
  assert.deepEqual(bench.snapshots[1].tasks, [a, c]);
  assert.deepEqual(bench.snapshots[1].unsaved, ["c"]);
  assert.deepEqual(bench.calls[2].body.tasks, [a, c]);
  assert.deepEqual(saved.tasks, [a, c]);
  assert.equal(bench.snapshots.at(-1).unsaved, undefined);
  assert.equal(bench.errors.length, 1);
});

test("Штаб-клиент · после отказа в удалении задача возвращается без изменения revision и сохраняет ответ", async () => {
  const active = task("a", "Бюджет", "working", "chat"), done = {...active, status: "done"}, next = task("b", "План");
  const bench = harness({routes: [
    () => reply(200, snapshot(1, [active])),
    () => reply(400, {error: "active_task"}),
    () => reply(200, snapshot(2, [done])),
    ({ body }) => reply(200, snapshot(3, body.tasks)),
  ]});
  await bench.client.show();
  await assert.rejects(bench.client.save([]), /active_task/);
  assert.deepEqual(bench.snapshots[1].tasks, [active]);
  await bench.client.receive({type: "shtab_changed", revision: 2});
  assert.deepEqual(bench.snapshots.at(-1).tasks, [done]);
  await bench.client.save([...bench.snapshots.at(-1).tasks, next]);
  assert.deepEqual(bench.calls.at(-1).body.tasks, [done, next]);
});

test("Штаб-клиент · повтор после 409 не удаляет результат из другого окна", async () => {
  const a = task("a", "Смета"), done = task("a", "Смета", "done", "chat"), b = task("b", "Следующая");
  const bench = harness({routes: [
    () => reply(200, snapshot(1, [a])),
    () => reply(409, snapshot(3, [done])),
    ({ body }) => reply(200, snapshot(4, body.tasks)),
  ]});
  await bench.client.show();
  const remove = bench.client.save([]);
  const add = bench.client.save([b]);
  await assert.rejects(remove, /task_changed/);
  const saved = await add;
  assert.deepEqual(bench.calls.at(-1).body.tasks, [done, b]);
  assert.deepEqual(saved.tasks, [done, b]);
  assert.equal(bench.calls.length, 3);
});

test("Штаб-клиент · после пяти конфликтов удаление не откладывается до следующей правки", async () => {
  const a = task("a", "Первая"), b = task("b", "Новая");
  const bench = harness({routes: [
    () => reply(200, snapshot(1, [a])),
    ...Array.from({length: 5}, (_, i) => () => reply(409, snapshot(i + 2, [a]))),
    ({body}) => reply(200, snapshot(7, body.tasks)),
  ]});
  await bench.client.show();
  const latest = await bench.client.save([]);
  assert.deepEqual(latest.tasks, [a]);
  await bench.client.save([...latest.tasks, b]);
  assert.deepEqual(bench.calls.at(-1).body.tasks, [a, b]);
});

test("Штаб-клиент · окончательный отказ при повторе снимает также прежнюю конфликтную правку", async () => {
  const a = task("a", "На месте"), b = task("b", "Следующая");
  const bench = harness({routes: [
    () => reply(200, snapshot(1, [a])),
    ...Array.from({length: 5}, (_, i) => () => reply(409, snapshot(i + 2, [a]))),
    () => reply(400, {error: "active_task"}),
    ({body}) => reply(200, snapshot(7, body.tasks)),
  ]});
  await bench.client.show();
  const pending = await bench.client.save([{...a, title: "Правка"}]);
  assert.deepEqual(pending.unsaved, ["a"]);
  await assert.rejects(bench.client.save(pending.tasks), /active_task/);
  assert.deepEqual(bench.snapshots.at(-1).tasks, [a]);
  await bench.client.save([a, b]);
  assert.deepEqual(bench.calls.at(-1).body.tasks, [a, b]);
});

test("Штаб-клиент · пять 409 подряд: ошибка один раз, правка остаётся в pendingLocal", async () => {
  const routes = [() => reply(200, snapshot(1, [task("a", "Старое")]))];
  for (let revision = 2; revision <= 6; revision += 1) {
    routes.push(({ body }) => {
      assert.equal(body.revision, revision - 1);
      assert.equal(body.tasks[0].title, "Моё имя");
      return reply(409, snapshot(revision, [task("a", "Старое", "done"), task("c", "Чужая новая")]));
    });
  }
  const bench = harness({ routes });
  await bench.client.show();
  const result = await bench.client.save([task("a", "Моё имя", "working"), task("b", "Моя новая")]);
  assert.equal(bench.calls.length, 6, "всего пять попыток PUT");
  assert.equal(bench.calls[5].body.revision, 5);
  assert.equal(bench.errors.length, 1, "ошибка только после последней неудачной попытки");
  assert.equal(bench.errors[0].error.code, "conflict");
  assert.equal(bench.errors[0].error.revision, 6);
  assert.equal(result.revision, 6);
  assert.equal(result.tasks[0].title, "Моё имя");
  assert.deepEqual(result.tasks.map(t => t.id), ["a", "c", "b"]);

  // Правка сохранена в pendingLocal и не теряется, когда приходит свежий снимок.
  bench.push(() => reply(200, snapshot(7, [task("a", "Старое", "done"), task("c", "Чужая новая"), task("d", "Ещё чужая")])));
  await bench.client.receive({ type: "shtab_changed", revision: 7 });
  await bench.flush();
  const merged = bench.snapshots.at(-1);
  assert.equal(merged.revision, 7);
  assert.equal(merged.tasks.find(t => t.id === "a").title, "Моё имя", "несохранённая правка осталась в pendingLocal");
  assert.equal(merged.tasks.find(t => t.id === "b").title, "Моя новая");
  assert.equal(merged.tasks.find(t => t.id === "c").title, "Чужая новая");
  assert.equal(bench.errors.length, 1, "повторных ошибок нет");
});

test("Штаб-клиент · hide() сразу после save() не отменяет правку и повторы", async () => {
  const bench = harness({
    routes: [
      () => reply(200, snapshot(1, [task("a", "Старое")])),
      ({ body }) => {
        assert.equal(body.revision, 1);
        return reply(409, snapshot(2, [task("a", "Старое", "done"), task("c", "Чужая новая")]));
      },
      ({ body }) => {
        assert.equal(body.revision, 2);
        assert.deepEqual(body.tasks.map(t => t.id), ["a", "c", "b"]);
        return reply(200, snapshot(3, body.tasks));
      },
    ],
  });
  await bench.client.show();
  const saving = bench.client.save([task("a", "Моё имя", "working"), task("b", "Моя новая")]);
  bench.client.hide();
  const result = await saving;
  assert.equal(bench.calls.length, 3, "принятая правка дошла до сервера вместе с повтором");
  assert.equal(bench.calls.filter(call => call.method === "GET").length, 1, "скрытый клиент не делает фоновых GET");
  assert.equal(bench.calls[1].body.revision, 1);
  assert.equal(bench.calls[2].body.revision, 2);
  assert.equal(bench.calls[2].body.tasks[0].title, "Моё имя");
  assert.equal(result.revision, 3, "правка сохранилась на сервере");
  assert.equal(bench.errors.length, 0);
  assert.equal(await bench.client.save([task("a", "После скрытия")]), null, "новый save() после hide() не принимается");
});

test("Штаб-клиент · hide() сразу после reply() не обрывает отправленный ответ", async () => {
  const bench = harness({
    routes: [
      () => reply(200, snapshot(1)),
      ({ url, method, body }) => {
        assert.equal(url, "http://127.0.0.1:7878/api/rooms/room-1/messages");
        assert.equal(method, "POST");
        assert.deepEqual(body, { text: "Ответ принят до скрытия" });
        return reply(200, { seq: 3 });
      },
    ],
  });
  await bench.client.show();
  const sending = bench.client.reply("room-1", "Ответ принят до скрытия");
  bench.client.hide();
  const message = await sending;
  assert.equal(message.seq, 3);
  assert.equal(bench.calls.length, 2);
  assert.equal(bench.calls[1].method, "POST");
  assert.equal(bench.errors.length, 0);
});

test("Штаб-клиент · запоздалый 409 после открытия сайта повторяет PUT с последней версией", async () => {
  let finish;
  const tasks = [task("c", "Новая")];
  const bench = harness({ routes: [
    () => reply(200, snapshot(1)),
    () => new Promise(resolve => { finish = resolve; }),
    () => reply(200, snapshot(3, tasks)),
    () => reply(200, snapshot(4, tasks, [{ id: "dot", last_opened_at: "2026-12-31T12:00:00Z" }])),
  ] });
  await bench.client.show();
  const saving = bench.client.opened("dot", { confirmed: true });
  await bench.flush();
  await bench.client.receive({ type: "shtab_changed", revision: 3 });
  finish(reply(409, snapshot(2)));
  const result = await saving;
  assert.deepEqual(bench.calls.filter(c => c.method === "PUT").map(c => c.body),
    [{ revision: 1, opened: "dot" }, { revision: 3, opened: "dot" }]);
  assert.deepEqual(bench.snapshots.map(s => s.revision), [1, 3, 4]);
  assert.ok(result.agents[0].last_opened_at);
  assert.equal(bench.errors.length, 0);
});

test("Штаб-клиент · открытие сайта после пяти 409 сообщает об ошибке один раз", async () => {
  const routes = [() => reply(200, snapshot(1))];
  for (let revision = 2; revision <= 6; revision += 1) {
    routes.push(({ body }) => {
      assert.equal(body.opened, "dot");
      assert.equal(body.revision, revision - 1);
      return reply(409, snapshot(revision));
    });
  }
  const bench = harness({ routes });
  await bench.client.show();
  const result = await bench.client.opened("dot");
  assert.equal(bench.calls.length, 6, "всего пять попыток PUT");
  assert.equal(bench.errors.length, 1, "ошибка только после последней попытки");
  assert.equal(bench.errors[0].error.code, "conflict");
  assert.equal(bench.errors[0].error.revision, 6);
  assert.equal(result.revision, 6);
});

test("Штаб-клиент · новая версия приходит в ответ, а скрытый экран не сохраняет", async () => {
  const bench = harness({
    routes: [
      () => reply(200, snapshot(1)),
      () => reply(200, { revision: 1 }),
      ({ body }) => reply(200, snapshot(2, body.tasks)),
    ],
  });
  await bench.client.show();
  bench.client.hide();
  assert.equal(await bench.client.save([task("a", "Скрыто")]), null);
  assert.equal(await bench.client.opened("dot"), null);
  assert.equal(await bench.client.reply("room1", "Привет"), null);
  assert.equal(bench.calls.length, 1, "скрытый экран ничего не запрашивает");
  await bench.client.show();
  assert.equal(bench.calls.length, 2, "возврат сверяет revision один раз");
  const saved = await bench.client.save([task("a", "Видно")]);
  assert.equal(saved.revision, 2);
  assert.equal(saved.tasks[0].title, "Видно");
  assert.equal(bench.calls.length, 3);
});

test("Подтверждение сайта после перехода из Штаба сохраняется один раз без фонового опроса", async () => {
  const bench = harness({ routes: [
    () => reply(200, snapshot(5)),
    () => reply(200, snapshot(6)),
  ] });
  await bench.client.show();
  bench.client.hide();
  await bench.client.opened("dot", {confirmed: true});
  assert.equal(bench.calls.length, 2);
  assert.deepEqual(bench.calls[1].body, {revision: 5, opened: "dot"});
  assert.equal(bench.sockets.length, 0);

  const main = harness({ routes: [
    () => reply(200, {revision: 6}),
    () => reply(200, snapshot(7)),
  ] });
  await main.client.opened("duet", {confirmed: true});
  assert.ok(main.calls[0].url.endsWith("/api/shtab/revision"));
  assert.deepEqual(main.calls[1].body, {revision: 6, opened: "duet"});
  assert.equal(main.sockets.length, 0);
});

test("Штаб-клиент · ответ пользователю идёт обычным сообщением в чат", async () => {
  const bench = harness({
    routes: [
      () => reply(200, snapshot(1)),
      ({ url, method, body }) => {
        assert.equal(url, "http://127.0.0.1:7878/api/rooms/room-1/messages");
        assert.equal(method, "POST");
        assert.deepEqual(body, { text: "Да, летим" });
        return reply(200, { seq: 5, author: "user", kind: "chat", text: "Да, летим" });
      },
    ],
  });
  await bench.client.show();
  const message = await bench.client.reply("room-1", "Да, летим");
  assert.equal(message.seq, 5);
  assert.equal(bench.calls.length, 2, "ответ не тянет полный снимок");
  await assert.rejects(() => bench.client.reply("", "текст"));
});

test("Штаб-клиент · открытие сайта фиксирует время и повторяется после конфликта", async () => {
  const opened = agent => ({ id: agent, kind: agent, name: agent === "dot" ? "Dot" : "Duet", status: "disconnected", room_id: null, project: null, line: null, question: null, error: null, last_opened_at: "2026-12-31T10:00:00Z", updated_at: "2026-12-31T10:00:00Z", run_id: null });
  const bench = harness({
    routes: [
      () => reply(200, snapshot(1)),
      ({ body }) => { assert.deepEqual(body, { revision: 1, opened: "dot" }); return reply(409, snapshot(2)); },
      ({ body }) => { assert.deepEqual(body, { revision: 2, opened: "dot" }); return reply(200, snapshot(3, [], [opened("dot"), opened("duet")])); },
    ],
  });
  await bench.client.show();
  const result = await bench.client.opened("dot");
  assert.equal(result.revision, 3);
  assert.equal(bench.calls.length, 3, "открытие повторилось один раз с новой версией");
  assert.equal(result.agents.find(agent => agent.id === "dot").last_opened_at, "2026-12-31T10:00:00Z");
  await assert.rejects(() => bench.client.opened("claude"));
  assert.equal(bench.calls.length, 3, "неизвестный агент не шлёт запрос");
});

for (const slow of [false, true]) {
  test(`Штаб-клиент · одна сверка при возврате окна, WebSocket открыт ${slow ? "с задержкой" : "сразу"}`, async () => {
    let remote = 1;
    const bench = harness({ standalone: true, routes: [
      () => reply(200, snapshot(1)),
      () => reply(200, { revision: remote }),
      () => reply(200, snapshot(remote)),
    ] });
    await bench.client.show();
    bench.client.hide();
    const back = bench.client.show();
    if (slow) await bench.flush();
    remote = 2; // изменение во время подключения, ещё до подписки на события
    bench.sockets[1].emit("open", {});
    await back;
    await bench.flush();
    assert.deepEqual(bench.calls.slice(1).map(c => new URL(c.url).pathname),
      ["/api/shtab/revision", "/api/shtab"]);
    assert.equal(bench.snapshots.at(-1).revision, 2);
    assert.equal(bench.errors.length, 0);
    bench.client.destroy();
  });
}

test("Штаб-клиент · при обрыве до открытия сокета окно всё равно сверяет версию", async () => {
  const bench = harness({ standalone: true, routes: [
    () => reply(200, snapshot(1)),
    () => reply(200, { revision: 2 }),
    () => reply(200, snapshot(2)),
  ] });
  await bench.client.show();
  bench.client.hide();
  const back = bench.client.show();
  bench.sockets[1].close();
  await back;
  await bench.flush();
  bench.client.destroy();
  assert.equal(bench.calls.length, 3);
  assert.equal(bench.snapshots.at(-1).revision, 2);
  assert.equal(bench.errors.length, 0);
});

test("Штаб-клиент · standalone сам держит WebSocket и закрывает его вместе с экраном", async () => {
  const bench = harness({
    standalone: true,
    routes: [
      () => reply(200, snapshot(1)),
      () => reply(200, { revision: 1 }),
      () => reply(200, snapshot(2)),
    ],
  });
  await bench.client.show();
  assert.equal(bench.sockets.length, 1);
  assert.equal(bench.sockets[0].url, "ws://127.0.0.1:7878/api/events?token=secret-key");
  bench.sockets[0].emit("open", {});
  await bench.flush();
  assert.equal(bench.calls.length, 2);
  assert.equal(bench.calls[1].url, "http://127.0.0.1:7878/api/shtab/revision", "подключение сверяет revision один раз");

  bench.sockets[0].emit("message", { data: JSON.stringify({ type: "shtab_changed", revision: 2 }) });
  await bench.flush();
  assert.equal(bench.calls.length, 3);
  assert.equal(bench.calls[2].url, "http://127.0.0.1:7878/api/shtab");
  assert.equal(bench.snapshots.at(-1).revision, 2);
  bench.sockets[0].emit("message", { data: JSON.stringify({ type: "shtab_changed", revision: 2 }) });
  await bench.flush();
  assert.equal(bench.calls.length, 3, "дубль события не читает снимок заново");

  bench.client.hide();
  assert.equal(bench.sockets[0].closed, true, "скрытый «Штаб» закрывает сокет");
  bench.client.destroy();
  bench.client.receive({ type: "shtab_changed", revision: 9 });
  await bench.flush();
  assert.equal(bench.calls.length, 3, "уничтоженный клиент ничего не запрашивает");
});

test("Штаб-клиент · на телефоне вход держит cookie, а не заголовок ключа", async () => {
  const bench = harness({
    keys: null,
    routes: [
      ({ headers }) => {
        assert.equal(headers["X-Mecode-Token"], undefined, "без MECODE_KEYS заголовок ключа не ставится");
        return reply(200, snapshot(1));
      },
      ({ url, headers }) => {
        assert.equal(url, "http://127.0.0.1:7878/api/rooms/r1/messages");
        assert.equal(headers["X-Mecode-Token"], undefined);
        return reply(200, { seq: 1 });
      },
    ],
  });
  bench.window.MECODE_API = "http://127.0.0.1:7878";
  await bench.client.show();
  await bench.client.reply("r1", "С телефона");
  assert.equal(bench.calls.length, 2);
  assert.equal(bench.errors.length, 0);
});

test("Штаб-клиент · resync после обрыва сверяет revision один раз", async () => {
  const bench = harness({
    routes: [
      () => reply(200, snapshot(1)),
      () => reply(200, { revision: 2 }),
      () => reply(200, snapshot(2)),
    ],
  });
  await bench.client.show();
  bench.client.receive({ type: "resync" });
  bench.client.receive({ type: "resync" });
  await bench.flush();
  await bench.flush();
  assert.equal(bench.calls.length, 3, "два resync подряд дали одну сверку и один полный снимок");
  assert.equal(bench.calls[1].url, "http://127.0.0.1:7878/api/shtab/revision");
  assert.equal(bench.calls[2].url, "http://127.0.0.1:7878/api/shtab");
  assert.equal(bench.snapshots.at(-1).revision, 2);
});
