"use strict";
// Клиент синхронизации «Штаба». Первый показ читает полный снимок, возврат и
// переподключение сверяют только revision один раз, а полный снимок запрашивается
// лишь когда версия отличается. Скрытый экран ничего не запрашивает и не опрашивает
// сервер по таймеру. Контракт — в docs/API.md.

(function () {
  const RECONNECT_MS = 1500;
  // Сколько всего попыток PUT делается подряд, если версия всё время устаревает.
  const MAX_ATTEMPTS = 5;

  function apiBase() {
    return window.MECODE_API || "";
  }

  function apiKey() {
    const keys = window.MECODE_KEYS || {};
    return keys.api || "";
  }

  async function send(path, method, body, signal) {
    const headers = {};
    const key = apiKey();
    // В обычном окне ключ идёт заголовком; на телефоне вход держит cookie, и пустой
    // заголовок не мешает ему: phone.rs проверяет cookie и адрес.
    if (key) headers["X-Mecode-Token"] = key;
    if (body !== undefined) headers["Content-Type"] = "application/json";
    const init = { method, headers };
    if (body !== undefined) init.body = JSON.stringify(body);
    if (signal) init.signal = signal;
    const response = await fetch(apiBase() + path, init);
    let data = null;
    try { data = await response.json(); } catch { data = null; }
    return { response, data };
  }

  function clone(value) {
    return value == null ? value : JSON.parse(JSON.stringify(value));
  }

  function validSnapshot(data) {
    return Boolean(data) && typeof data === "object" && data.version === 1
      && Number.isInteger(data.revision)
      && Array.isArray(data.agents) && Array.isArray(data.tasks) && Array.isArray(data.events);
  }

  function taskMap(list) {
    const map = new Map();
    for (const task of Array.isArray(list) ? list : []) {
      if (task && typeof task.id === "string") map.set(task.id, task);
    }
    return map;
  }

  // Вычисляем разницу один раз относительно показанного списка. Отсутствие
  // чужой новой задачи в этом списке никогда не означает её удаление.
  function taskEdits(base, local) {
    const before = taskMap(base);
    const after = taskMap(local);
    const changes = new Map();
    for (const [id, task] of before) {
      if (!after.has(id)) changes.set(id, { removed: task });
    }
    for (const [id, task] of after) {
      const old = before.get(id);
      const fields = ["title", "status", "agent_id"].filter(key =>
        !old || (old[key] ?? null) !== (task[key] ?? null));
      if (fields.length) changes.set(id, { task: clone(task), fields });
    }
    return changes;
  }

  function applyEdits(tasks, changes, preparingSave) {
    for (const [id, change] of changes) {
      const current = tasks.get(id);
      if (change.removed) {
        // Пока ждали очередь или получили 409, другое окно могло уже
        // выполнить задачу. На удаление этого результата согласия не было.
        if (preparingSave && current && ["title", "agent_id", "status", "updated_at"].some(key =>
          (current[key] ?? null) !== (change.removed[key] ?? null))) {
          throw Object.assign(new Error("task_changed"), { beforeSend: true });
        }
        tasks.delete(id);
        continue;
      }
      const { task, fields } = change;
      if (!current) {
        tasks.set(id, task);
        continue;
      }
      // При одновременной правке одного поля приоритет у локальной правки.
      // Остальные поля, включая исполнителя, берём из текущей версии сервера.
      const merged = { ...current, updated_at: task.updated_at };
      for (const key of fields) merged[key] = task[key] ?? null;
      tasks.set(id, merged);
    }
  }

  window.createShtabClient = function createShtabClient(options = {}) {
    const onSnapshot = typeof options.onSnapshot === "function" ? options.onSnapshot : null;
    const onError = typeof options.onError === "function" ? options.onError : null;
    const standalone = options.standalone === true;

    let visible = false;
    let destroyed = false;
    let snapshot = null;
    let revision = null;
    let loaded = false;
    let generation = 0;
    let needFull = false;
    let needVerify = false;
    let wantedRevision = null;
    let busy = null;
    let activeKind = null;
    let emittedSignature = null;
    // snapshot содержит только данные сервера. На экране видны также все правки
    // в очереди, но каждый PUT включает их только до своего места в очереди.
    const pendingLocal = [];
    let controllers = new Set();
    let mutationChain = Promise.resolve();
    let socket = null;
    let reconnectTimer = null;
    let providerRead = null;

    // Главное окно уже получает профили для выбора исполнителя в обычном чате.
    // У отдельного окна свой сокет. Изменения профилей не меняют revision Штаба.
    async function readProviders() {
      if (!visible || !standalone || !options.onProviders) return;
      providerRead?.abort();
      const read = providerRead = makeController();
      const stamp = generation;
      try {
        const {response, data} = await send("/api/providers", "GET", undefined, read?.signal);
        if (stamp !== generation || providerRead !== read) return;
        if (!response.ok || !Array.isArray(data)) throw new Error();
        options.onProviders(data.filter(p => p.enabled).map(p => ({id:p.id, name:p.name || p.id, job:""})));
      } catch {
        if (stamp !== generation || providerRead !== read) return;
        options.onProviders([]);
        report(new Error(tr("Не удалось загрузить список исполнителей. Проверьте подключение к Mecode.")));
      } finally {
        releaseController(read);
        if (providerRead === read) providerRead = null;
      }
    }

    function report(error, extra) {
      if (destroyed || !onError) return;
      try { onError(error, extra); } catch { /* обработчик ошибки не должен ломать синхронизацию */ }
    }

    function withLocalEdits(through) {
      if (!snapshot || !pendingLocal.length) return snapshot;
      const tasks = taskMap(snapshot.tasks);
      const unsaved = new Set();
      for (const edit of pendingLocal) {
        applyEdits(tasks, edit, edit === through);
        for (const id of edit.keys()) unsaved.add(id);
        if (edit === through) break;
      }
      return { ...snapshot, tasks: [...tasks.values()], unsaved: [...unsaved] };
    }

    function emitSnapshot() {
      if (!snapshot || !onSnapshot) return;
      const current = withLocalEdits();
      const signature = JSON.stringify(current);
      if (signature === emittedSignature) return;
      emittedSignature = signature;
      try { onSnapshot(clone(current)); } catch (error) { report(error); }
    }

    function applyServerSnapshot(data, emit = true) {
      if (!validSnapshot(data)) return false;
      // Более старая версия не должна затирать уже показанную.
      if (loaded && data.revision < revision) return false;
      snapshot = clone(data);
      revision = data.revision;
      loaded = true;
      if (emit) emitSnapshot();
      return true;
    }

    function makeController() {
      if (typeof AbortController !== "function") return null;
      const controller = new AbortController();
      controllers.add(controller);
      return controller;
    }

    function releaseController(controller) {
      if (controller) controllers.delete(controller);
    }

    function abortControllers() {
      for (const controller of [...controllers]) {
        try { controller.abort(); } catch { /* уже завершён */ }
      }
      controllers.clear();
    }

    async function doFull(stamp) {
      const controller = makeController();
      let result;
      try {
        result = await send("/api/shtab", "GET", undefined, controller ? controller.signal : undefined);
      } finally {
        releaseController(controller);
      }
      if (destroyed || !visible || stamp !== generation) return;
      const { response, data } = result;
      if (!response.ok || !validSnapshot(data)) {
        const error = new Error(data && data.error ? data.error : `shtab: HTTP ${response.status}`);
        error.status = response.status;
        report(error);
        return;
      }
      if (!applyServerSnapshot(data)) return;
      if (wantedRevision != null) {
        if (revision >= wantedRevision) wantedRevision = null;
        else needFull = true;
      }
    }

    async function doVerify(stamp) {
      const controller = makeController();
      let result;
      try {
        result = await send("/api/shtab/revision", "GET", undefined, controller ? controller.signal : undefined);
      } finally {
        releaseController(controller);
      }
      if (destroyed || !visible || stamp !== generation) return;
      const { response, data } = result;
      if (!response.ok || !data || !Number.isInteger(data.revision)) {
        const error = new Error(data && data.error ? data.error : `shtab: HTTP ${response.status}`);
        error.status = response.status;
        report(error);
        return;
      }
      if (!loaded) { needFull = true; return; }
      if (data.revision !== revision) needFull = true;
    }

    function pump() {
      if (busy) return busy;
      if (destroyed || !visible || (!needFull && !needVerify)) return Promise.resolve(null);
      const stamp = generation;
      const run = async () => {
        while (stamp === generation && visible && !destroyed && (needFull || needVerify)) {
          const full = needFull;
          needFull = false;
          needVerify = false;
          activeKind = full ? "full" : "revision";
          try {
            if (full) await doFull(stamp);
            else await doVerify(stamp);
          } catch (error) {
            if (!destroyed && visible && stamp === generation) report(error);
          } finally {
            if (stamp === generation) activeKind = null;
          }
        }
      };
      busy = run().finally(() => {
        if (stamp !== generation) return;
        busy = null;
        activeKind = null;
        if (!destroyed && visible && (needFull || needVerify)) void pump();
      });
      return busy;
    }

    function requestFull() {
      if (destroyed || !visible) return Promise.resolve(null);
      if (activeKind === "full") return busy;
      needFull = true;
      needVerify = false;
      return pump();
    }

    function requestVerify() {
      if (destroyed || !visible) return Promise.resolve(null);
      if (!loaded) return requestFull();
      if (activeKind === "full" || activeKind === "revision" || needVerify) return busy || Promise.resolve(null);
      needVerify = true;
      return pump();
    }

    async function ensureSnapshot() {
      if (loaded && revision != null) return;
      await requestFull();
      if (!loaded || revision == null) throw new Error("shtab: snapshot unavailable");
    }

    function enqueue(task) {
      const next = mutationChain.then(task, task);
      mutationChain = next.catch(() => {});
      return next;
    }

    async function doSave(edit) {
      // Правка уже принята, пока экран был виден: hide() её не отменяет, иначе она
      // потерялась бы до следующего сохранения. Вызовы save() у скрытого экрана
      // по-прежнему отсекает публичный метод.
      if (destroyed) return null;
      await ensureSnapshot();
      if (destroyed) return null;
      for (let attempt = 1; attempt <= MAX_ATTEMPTS; attempt += 1) {
        const result = await send("/api/shtab", "PUT", { revision, tasks: withLocalEdits(edit).tasks });
        if (destroyed) return null;
        const { response, data } = result;
        if (response.status === 409 && validSnapshot(data)) {
          // GET мог уже принести более свежий снимок, чем этот ответ.
          applyServerSnapshot(data);
          if (destroyed) return null;
          if (attempt < MAX_ATTEMPTS) continue;
          const error = new Error("shtab: conflict");
          error.code = "conflict";
          error.revision = revision;
          error.snapshot = clone(snapshot);
          error.tasks = clone(withLocalEdits(edit).tasks);
          // После исчерпания повторов не удаляем задачу при следующем
          // несвязанном сохранении. Остальные правки остаются видимыми.
          for (const [id, change] of edit) if (change.removed) edit.delete(id);
          if (!edit.size) pendingLocal.splice(pendingLocal.indexOf(edit), 1);
          emitSnapshot();
          report(error, clone(withLocalEdits()));
          return clone(withLocalEdits());
        }
        if (!response.ok || !validSnapshot(data)) {
          const error = new Error(data && data.error ? data.error : `shtab: HTTP ${response.status}`);
          error.status = response.status;
          error.body = data;
          throw error;
        }
        pendingLocal.splice(0, pendingLocal.indexOf(edit) + 1);
        if (!applyServerSnapshot(data)) emitSnapshot();
        return clone(snapshot);
      }
      return clone(snapshot);
    }

    async function doOpened(id) {
      if (destroyed) return null;
      // Подтверждение сайта приходит уже после закрытия панели. При переходе
      // из отдельного окна в главном ещё может не быть снимка.
      let expected = revision;
      if (expected == null) {
        try {
          const current = await send("/api/shtab/revision", "GET");
          if (destroyed) return null;
          if (!current.response.ok || !Number.isSafeInteger(current.data?.revision))
            throw new Error("shtab: revision unavailable");
          expected = current.data.revision;
        } catch (error) {
          report(error);
          throw error;
        }
      }
      for (let attempt = 1; attempt <= MAX_ATTEMPTS; attempt += 1) {
        let result;
        try {
          result = await send("/api/shtab", "PUT", { revision: expected, opened: id });
        } catch (error) {
          report(error);
          throw error;
        }
        if (destroyed) return null;
        const { response, data } = result;
        if (response.status === 409 && validSnapshot(data)) {
          // Если GET уже опередил этот 409, повторяем с его более новой версией.
          applyServerSnapshot(data);
          if (destroyed) return null;
          expected = revision;
          if (attempt < MAX_ATTEMPTS) continue;
          const error = new Error("shtab: conflict");
          error.code = "conflict";
          error.revision = revision;
          error.snapshot = clone(snapshot);
          report(error, clone(snapshot));
          return clone(snapshot);
        }
        if (!response.ok || !validSnapshot(data)) {
          const error = new Error(data && data.error ? data.error : `shtab: HTTP ${response.status}`);
          error.status = response.status;
          error.body = data;
          report(error);
          throw error;
        }
        applyServerSnapshot(data);
        return clone(snapshot);
      }
      return clone(snapshot);
    }

    async function doReply(roomId, text) {
      // Ответ уже принят до hide(): отправку не бросаем на полпути.
      if (destroyed) return null;
      let result;
      try {
        result = await send(`/api/rooms/${encodeURIComponent(roomId)}/messages`, "POST", { text });
      } catch (error) {
        report(error);
        throw error;
      }
      if (destroyed) return null;
      const { response, data } = result;
      if (!response.ok) {
        const error = new Error(data && data.error ? data.error : `shtab: HTTP ${response.status}`);
        error.status = response.status;
        error.body = data;
        report(error);
        throw error;
      }
      return data;
    }

    function listen(target, type, handler) {
      if (typeof target.addEventListener === "function") target.addEventListener(type, handler);
      else target["on" + type] = handler;
    }

    function scheduleReconnect() {
      if (!standalone || destroyed || !visible || socket || reconnectTimer != null) return;
      if (typeof setTimeout !== "function") return;
      reconnectTimer = setTimeout(() => {
        reconnectTimer = null;
        if (standalone && visible && !destroyed && !socket) ensureSocket();
      }, RECONNECT_MS);
    }

    function ensureSocket(resuming = false) {
      if (!standalone || destroyed || !visible || socket) return;
      const Socket = typeof WebSocket === "function" ? WebSocket : null;
      if (!Socket) return;
      const base = apiBase().replace(/^http/, "ws");
      const url = `${base}/api/events?token=${encodeURIComponent(apiKey())}`;
      let current;
      try {
        current = new Socket(url);
      } catch (error) {
        report(error);
        scheduleReconnect();
        return;
      }
      socket = current;
      listen(current, "open", () => {
        if (socket !== current) return;
        resuming = false;
        connected();
      });
      listen(current, "message", (event) => {
        if (socket !== current || destroyed) return;
        let data;
        try { data = JSON.parse(typeof event === "string" ? event : event.data); } catch { return; }
        receive(data);
      });
      listen(current, "close", () => {
        if (socket !== current) return;
        socket = null;
        if (resuming) requestVerify(); // первая попытка подключения не удалась
        scheduleReconnect();
      });
      listen(current, "error", () => { /* за ошибкой следует close */ });
    }

    function closeSocket() {
      if (reconnectTimer != null) {
        if (typeof clearTimeout === "function") clearTimeout(reconnectTimer);
        reconnectTimer = null;
      }
      const current = socket;
      socket = null;
      if (current) {
        try { current.close(); } catch { /* уже закрыт */ }
      }
    }

    function show() {
      if (destroyed) return Promise.resolve(null);
      const resuming = standalone && loaded && !visible;
      visible = true;
      if (standalone) ensureSocket(resuming);
      // Показываем кэш сразу. Единственная сверка после подписки захватит
      // и изменения между восстановлением окна и открытием сокета.
      if (resuming && socket) return Promise.resolve(clone(withLocalEdits()));
      const ready = !loaded ? requestFull() : requestVerify();
      return Promise.resolve(ready).then(() => clone(withLocalEdits()));
    }

    function hide() {
      visible = false;
      generation += 1;
      // Новый показ не ждёт завершения отменённого запроса прошлого поколения.
      busy = null;
      activeKind = null;
      needFull = false;
      needVerify = false;
      wantedRevision = null;
      abortControllers();
      closeSocket();
    }

    function receive(event) {
      if (destroyed || !event || typeof event !== "object") return null;
      if (event.type === "acp_profiles_changed" || event.type === "resync") void readProviders();
      if (event.type === "shtab_changed") {
        const next = Number(event.revision);
        if (!Number.isFinite(next)) return null;
        if (!visible) return null;
        if (loaded && next === revision) return null; // дубль той же версии
        wantedRevision = wantedRevision == null ? next : Math.max(wantedRevision, next);
        return requestFull();
      }
      if (event.type === "resync") {
        if (!visible) return null;
        return requestVerify();
      }
      return null;
    }

    function connected() {
      if (destroyed || !visible) return Promise.resolve(null);
      void readProviders();
      const ready = !loaded ? requestFull() : requestVerify();
      return Promise.resolve(ready).then(() => clone(withLocalEdits()));
    }

    function save(tasks) {
      if (destroyed || !visible) return Promise.resolve(null);
      if (!Array.isArray(tasks)) {
        const error = new Error("shtab: tasks must be an array");
        error.code = "invalid";
        report(error);
        return Promise.reject(error);
      }
      // Фиксируем, что человек видел в момент действия, до ожидания прошлого PUT.
      const edit = taskEdits(withLocalEdits()?.tasks, tasks);
      pendingLocal.push(edit);
      return enqueue(async () => {
        try {
          return await doSave(edit);
        } catch (error) {
          // Локально отменяем только эту правку. Отказ сервера относится
          // ко всему PUT, включая оставшиеся после конфликтов правки.
          if (error?.beforeSend) pendingLocal.splice(pendingLocal.indexOf(edit), 1);
          else pendingLocal.splice(0, pendingLocal.indexOf(edit) + 1);
          // Вид уже показал правку, даже если revision не менялась.
          emittedSignature = null;
          emitSnapshot();
          report(error);
          throw error;
        }
      });
    }

    function opened(id, { confirmed = false } = {}) {
      if (destroyed || (!visible && !confirmed)) return Promise.resolve(null);
      if (id !== "dot" && id !== "duet" && !/^cloud-[a-f0-9]{32}$/.test(id)) {
        const error = new Error("shtab: unknown agent");
        error.code = "invalid";
        report(error);
        return Promise.reject(error);
      }
      return enqueue(() => doOpened(id));
    }

    function reply(roomId, text) {
      if (destroyed || !visible) return Promise.resolve(null);
      if (typeof roomId !== "string" || !roomId || typeof text !== "string") {
        const error = new Error("shtab: bad reply");
        error.code = "invalid";
        report(error);
        return Promise.reject(error);
      }
      return enqueue(() => doReply(roomId, text));
    }

    function destroy() {
      destroyed = true;
      visible = false;
      generation += 1;
      needFull = false;
      needVerify = false;
      wantedRevision = null;
      abortControllers();
      closeSocket();
      snapshot = null;
      revision = null;
      loaded = false;
      emittedSignature = null;
      pendingLocal.length = 0;
    }

    function action(command) {
      return enqueue(async () => {
        const {response,data} = await send("/api/shtab/action","POST",command);
        if (!response.ok || !applyServerSnapshot(data.snapshot) && !validSnapshot(data.snapshot))
          throw new Error(data?.error || tr("Не удалось обновить Штаб"));
        return data.result;
      });
    }
    return { action, show, hide, receive, connected, save, opened, reply, destroy };
  };
})();
