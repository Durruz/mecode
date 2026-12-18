"use strict";

// ---- Прочитанность чатов: read/unread поверх localStorage ----
// Классический скрипт (без модулей). Хранилище изолировано профилем WebView
// (--data-dir), поэтому ключ общий; признак хранится по id чата.
// Чаты без записи считаются прочитанными — так существующие чаты после
// обновления не вспыхивают непрочитанными.

(() => {
  const STORAGE_KEY = "mecode.room-read";
  const VERSION = 1;
  const root = typeof window !== "undefined" ? window : globalThis;

  function storage() {
    try {
      return root.localStorage || null;
    } catch {
      return null; // доступ к хранилищу запрещён настройками
    }
  }

  function roomId(room) {
    if (typeof room === "string") return room;
    if (room && typeof room === "object" && typeof room.id === "string") return room.id;
    return "";
  }

  function timestamp(value) {
    const ms = typeof value === "number" ? value : Date.parse(value || "");
    return Number.isFinite(ms) && ms > 0 ? ms : null;
  }

  // Последняя активность чата в миллисекундах; null, если её нет или она битая.
  function activityAt(room) {
    if (!room || typeof room !== "object") return null;
    return timestamp(room.last_activity) ?? timestamp(room.created);
  }

  function cleanEntry(value) {
    if (!value || typeof value !== "object") return null;
    const read = Number(value.read);
    return {
      read: Number.isFinite(read) && read > 0 ? read : 0,
      unread: value.unread === true,
      manual: value.manual === true
    };
  }

  function load() {
    const rooms = new Map();
    const store = storage();
    if (!store) return rooms;
    let raw = null;
    try {
      raw = store.getItem(STORAGE_KEY);
    } catch {
      return rooms;
    }
    if (!raw) return rooms;
    let parsed = null;
    try {
      parsed = JSON.parse(raw);
    } catch {
      return rooms; // битый JSON: начинаем с чистого состояния
    }
    const stored = parsed && typeof parsed === "object" && parsed.rooms && typeof parsed.rooms === "object" ? parsed.rooms : null;
    if (!stored) return rooms;
    for (const id of Object.keys(stored)) {
      if (!id) continue;
      const value = cleanEntry(stored[id]);
      if (value) rooms.set(id, value);
    }
    return rooms;
  }

  // rooms: id -> { read: мс последней прочитанной активности, unread: признак, manual: ручная отметка }
  const state = load();
  let lastSaved = null;

  function save() {
    const rooms = {};
    for (const [id, value] of state) rooms[id] = { read: value.read, unread: value.unread, manual: value.manual };
    const payload = JSON.stringify({ version: VERSION, rooms });
    if (payload === lastSaved) return;
    const store = storage();
    if (!store) return;
    try {
      store.setItem(STORAGE_KEY, payload);
      lastSaved = payload;
    } catch {
      /* без хранилища состояние живёт в памяти */
    }
  }

  function isUnread(room) {
    const id = roomId(room);
    if (!id) return false;
    const value = state.get(id);
    return Boolean(value && (value.manual || value.unread));
  }

  function markRead(room) {
    const id = roomId(room);
    if (!id) return false;
    const value = state.get(id);
    const at = activityAt(room) ?? Date.now();
    state.set(id, { read: Math.max(value?.read || 0, at), unread: false, manual: false });
    save();
    return true;
  }

  // Ручная отметка держится, пока чат не откроют заново (markRead): активность
  // в уже открытом чате её не снимает.
  function markUnread(room) {
    const id = roomId(room);
    if (!id) return false;
    const value = state.get(id) || { read: 0, unread: false, manual: false };
    state.set(id, { read: value.read, unread: true, manual: true });
    save();
    return true;
  }

  function noteActivity(room, isActive) {
    const id = roomId(room);
    if (!id) return false;
    const at = activityAt(room);
    if (at === null) return false;
    const value = state.get(id) || { read: 0, unread: false, manual: false };
    if (isActive === true) {
      if (value.manual) return false;
      const read = Math.max(value.read, at);
      if (read === value.read && !value.unread) return false;
      state.set(id, { read, unread: false, manual: false });
      save();
      return true;
    }
    if (value.unread || at <= value.read) return false;
    state.set(id, { read: value.read, unread: true, manual: value.manual });
    save();
    return true;
  }

  function forget(roomIdValue) {
    const id = roomId(roomIdValue);
    if (!id || !state.delete(id)) return false;
    save();
    return true;
  }

  root.roomReadState = Object.freeze({ isUnread, markRead, markUnread, noteActivity, forget });
})();
