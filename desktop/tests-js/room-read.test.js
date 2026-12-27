"use strict";
require('./window-context.js');

const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const source = fs.readFileSync(path.join(__dirname, "..", "ui", "room-read.js"), "utf8");
const ROOM = "0123456789ab";

function fakeStorage(initial = {}) {
  const data = new Map(Object.entries(initial));
  return {
    data,
    getItem(key) { return data.has(key) ? data.get(key) : null; },
    setItem(key, value) { data.set(key, String(value)); },
    removeItem(key) { data.delete(key); }
  };
}

function load(initial) {
  const localStorage = fakeStorage(initial);
  const window = { localStorage };
  const context = vm.createContext({ window, console });
  vm.runInContext(source, context, { filename: "room-read.js" });
  return { read: window.roomReadState, localStorage };
}

function room(id = ROOM, lastActivity = "2026-01-01T00:00:00Z") {
  return { id, created: "2026-01-01T00:00:00Z", last_activity: lastActivity };
}

test("чат без записи считается прочитанным, пустой id не создаёт состояние", () => {
  const { read } = load();
  assert.equal(read.isUnread(room()), false);
  assert.equal(read.isUnread(""), false);
  assert.equal(read.markRead(""), false);
  assert.equal(read.noteActivity({ id: "", last_activity: null }, false), false);
});

test("markUnread и markRead меняют признак и переживают перезагрузку", () => {
  const first = load();
  assert.equal(first.read.markUnread(room()), true);
  assert.equal(first.read.isUnread(room()), true);

  const stored = {};
  for (const [key, value] of first.localStorage.data) stored[key] = value;
  const second = load(stored);
  assert.equal(second.read.isUnread(room()), true, "непрочитанность сохраняется в localStorage");
  assert.equal(second.read.markRead(room()), true);
  assert.equal(second.read.isUnread(room()), false);
});

test("noteActivity в неактивном чате поднимает непрочитанное только для новой активности", () => {
  const { read } = load();
  const early = room(ROOM, "2026-01-01T00:00:00Z");
  assert.equal(read.markRead(early), true);
  assert.equal(read.noteActivity(early, false), false, "та же активность не делает чат непрочитанным");
  assert.equal(read.noteActivity(room(ROOM, "2026-02-01T00:00:00Z"), false), true);
  assert.equal(read.isUnread(room()), true);
});

test("активная комната снимает автоматическую непрочитанность, но не ручную", () => {
  const { read } = load();
  const active = room(ROOM, "2026-03-01T00:00:00Z");

  read.markUnread(active);
  assert.equal(read.noteActivity(active, true), false, "ручная отметка держится до открытия");
  assert.equal(read.isUnread(active), true);

  read.markRead(active);
  assert.equal(read.noteActivity(active, true), false, "повторная активность уже прочитана");
  assert.equal(read.isUnread(active), false);
});

test("forget удаляет запись и не воскресает после перезагрузки", () => {
  const first = load();
  first.read.markUnread(room());
  assert.equal(first.read.forget(ROOM), true);
  assert.equal(first.read.isUnread(room()), false);
  assert.equal(first.read.forget(ROOM), false);

  const stored = {};
  for (const [key, value] of first.localStorage.data) stored[key] = value;
  const second = load(stored);
  assert.equal(second.read.isUnread(room()), false);
});

test("битое хранилище не ломает модуль", () => {
  const { read } = load({ "mecode.room-read": "{broken" });
  assert.equal(read.isUnread(room()), false);
  assert.equal(read.markUnread(room()), true);
  assert.equal(read.isUnread(room()), true);
});

test("комната может передаваться строкой id", () => {
  const { read } = load();
  assert.equal(read.markUnread(ROOM), true);
  assert.equal(read.isUnread(ROOM), true);
  assert.equal(read.markRead(ROOM), true);
  assert.equal(read.isUnread(ROOM), false);
  assert.equal(read.forget(ROOM), true);
});

test("повторная активность непрочитанного чата не меняет отметку", () => {
  const { read } = load();
  assert.equal(read.noteActivity(room(), false), true);
  assert.equal(read.noteActivity(room(), false), false);
  read.markUnread(room());
  assert.equal(read.noteActivity(room(ROOM, "2026-02-01T00:00:00Z"), false), false);
  assert.equal(read.noteActivity(room(), true), false);
  assert.equal(read.isUnread(room()), true);
});
