// Режимы «С проверкой», «Команда» и «Автопилот» без окна: скрипты загружены вместе, агенты и чаты подставные.
"use strict";
require("./window-context.js");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const ui = name => fs.readFileSync(path.join(__dirname, "..", "ui", name), "utf8");
const plain = value => JSON.parse(JSON.stringify(value));

/** `agents` — включённые агенты по порядку. Всё, что скрипт объявил, достаёт `get("имя")`. */
function modesContext({agents = ["claude", "codex", "acp-deep"], ...extra} = {}) {
  const saved = new Map(), asked = [];
  const about = {"acp-deep": {chat_api: true}, "acp-free": {freehand: true}};
  const ctx = vm.createContext({
    names: {claude: "Claude", codex: "Codex", "acp-deep": "DeepSeek", "acp-free": "FreeHand"},
    messageAgents: [...agents], disabledAgentMap: {}, composerAgent: "claude", activeId: "r1", connected: true,
    providerInfo: new Map(agents.map(id => [id, {id, enabled: true, ...about[id]}])),
    rooms: new Map([["r1", {id: "r1", agents: {}, busy: []}]]), history: new Map(), workflowRunsByRoom: new Map(),
    isActiveWorkflow: run => ["running", "queued"].includes(run.status),
    composerAgentSettings: (room, agent) => ({model: "", effort: "", fast: false, ...room?.agents[agent]}),
    effectivePermission: settings => settings.permission || "edits",
    availablePermissions: agent => agent === "acp-free" ? ["full"] : ["read", "edits", "auto", "full"],
    describeActivity: text => ({kind: "file", read: text.startsWith("Read"), detail: text.split(": ")[1]}), activityFileNames: detail => [detail],
    tokenNumber: new Intl.NumberFormat("en", {notation: "compact"}), window: {__TAURI__: {core: {invoke() {}}}}, renderControls() {},
    roomResume: () => null, resumeTime: () => "в 21:10", renderReturnOffer() {},
    composerPlace: null, composerPanel: null, paneFor: () => null, showChatError(id, error) { throw error; },
    roomPath: (id, tail = "") => "/api/rooms/" + id + tail, request: async (path, method, body) => { asked.push([method, path, body]); },
    localStorage: {getItem: key => saved.get(key) ?? null, setItem: (key, value) => saved.set(key, value)}, ...extra
  });
  for (const file of ["modes.js", "pair.js", "team.js", "pilot.js", "pace.js"]) vm.runInContext(ui(file), ctx);
  /** Всё, что ушло в ядро, и то же самое после перезапуска окна: чаты хранят выбор сами. */
  return {ctx, saved, asked, get: name => vm.runInContext(name, ctx)};
}

/** Запуск команды: руководитель, исполнители, проверяющий. `states` — состояния шагов по порядку. */
function teamRun(states, team = {}, run = {}) {
  const targets = ["claude", "codex", "acp-deep", "claude"], roles = ["Руководитель", "Часть 1", "Часть 2", "Проверяющий"];
  const tasks = team.tasks || targets.map((target, i) => ({target, role: roles[i], instruction: i && i < 3 ? `Задание ${i}` : "", files: [], result: {changed: []}}));
  return {
    id: "run", room_id: "team", status: "running", title: "Задача", created_at: 100, updated_at: 160, error: null,
    completed_steps: states.filter(state => state === "completed").length, total_steps: states.length, steps: states.map(status => ({status})),
    ...run, team: {goal: "Задача", leader: true, review: true, isolated: true, turns: 1, max_turns: 16, tokens: 0, fixes: 0, approved: false, applied: false, log: [], ...team, tasks}
  };
}

module.exports = {modesContext, plain, teamRun};
