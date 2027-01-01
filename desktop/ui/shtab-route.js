"use strict";
(() => {
function escapeRegExp(value) {
  return String(value).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function canReply(agent) {
  return Boolean(agent) && agent.canReply !== false;
}

function compareIds(a, b) {
  const x = String(a == null ? "" : a);
  const y = String(b == null ? "" : b);
  if (/^\d+$/.test(x) && /^\d+$/.test(y)) {
    const nx = Number(x);
    const ny = Number(y);
    if (nx !== ny) return nx < ny ? -1 : 1;
    return 0;
  }
  if (x === y) return 0;
  return x < y ? -1 : 1;
}

function foldText(value) {
  return String(value == null ? "" : value).toLowerCase().replace(/ё/g, "е");
}

function mentionPattern(name) {
  const body = escapeRegExp(name).replace(/\s+/g, "\\s+");
  return new RegExp("(?<![\\p{L}\\p{N}_.-])@" + body + "(?![\\p{L}\\p{N}_])", "iu");
}

function mentionedAgent(text, agents) {
  const hay = String(text == null ? "" : text);
  const best = [];
  let bestLength = -1;
  for (const agent of agents) {
    const name = String(agent.name == null ? "" : agent.name).trim();
    if (!name) continue;
    if (!mentionPattern(name).test(hay)) continue;
    if (name.length > bestLength) {
      best.length = 0;
      bestLength = name.length;
    }
    if (name.length === bestLength) best.push(agent);
  }
  return best;
}

function jobWords(job) {
  const words = new Set();
  const parts = String(job == null ? "" : job).toLowerCase().split(/[^\p{L}\p{N}]+/u);
  for (const part of parts) {
    if (!part) continue;
    const letters = part.replace(/[^\p{L}]/gu, "");
    if (letters.length >= 4) words.add(part);
  }
  return words;
}

function roleScore(text, agent) {
  const hay = foldText(text);
  let score = 0;
  for (const word of jobWords(agent.job)) {
    if (hay.includes(foldText(word))) score += 1;
  }
  return score;
}

function lastSeen(agent) {
  const raw = agent.lastReplyAt;
  if (raw == null || raw === "") return -Infinity;
  const time = Date.parse(raw);
  return Number.isFinite(time) ? time : Infinity;
}

function pick(options) {
  const opts = options && typeof options === "object" ? options : {};
  const text = String(opts.text == null ? "" : opts.text);
  const list = Array.isArray(opts.agents)
    ? opts.agents.filter((agent) => agent && typeof agent === "object")
    : [];
  const lastId = opts.lastId == null ? "" : String(opts.lastId);

  const mentioned = mentionedAgent(text, list);
  if (mentioned.length > 1) return {why: "ambiguous", ids: mentioned.map(agent => agent.id)};
  if (mentioned.length) {
    if (!canReply(mentioned[0])) return null;
    return { id: mentioned[0].id, why: "mention" };
  }

  if (lastId) {
    for (const agent of list) {
      if (String(agent.id) !== lastId) continue;
      if (canReply(agent)) return { id: agent.id, why: "talk" };
      break;
    }
  }

  const free = list.filter((agent) => agent.status === "idle" && canReply(agent));
  if (!free.length) return null;

  let role = null;
  for (const agent of free) {
    const score = roleScore(text, agent);
    if (score <= 0) continue;
    if (!role || score > role.score || (score === role.score && compareIds(agent.id, role.agent.id) < 0)) {
      role = { agent, score };
    }
  }
  if (role) return { id: role.agent.id, why: "role" };

  let turn = null;
  for (const agent of free) {
    if (!turn) {
      turn = agent;
      continue;
    }
    const mine = lastSeen(agent);
    const theirs = lastSeen(turn);
    if (mine < theirs || (mine === theirs && compareIds(agent.id, turn.id) < 0)) turn = agent;
  }
  return { id: turn.id, why: "turn" };
}

// Для одинаковых имён добавляем стабильную часть ID. Поле name остаётся для @упоминаний и редактора.
function labelDuplicates(agents) {
  const groups = new Map();
  for (const agent of agents) {
    const key = String(agent.name || agent.id).trim().toLowerCase().replace(/\s+/g, " ");
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(agent);
  }
  for (const group of groups.values()) {
    if (group.length < 2) continue;
    const suffixes = group.map(a => String(a.id).slice(-6));
    const unique = new Set(suffixes).size === group.length;
    group.forEach((a, i) => { a.label = (a.name || a.id) + " · " + (unique ? suffixes[i] : a.id); });
  }
}
globalThis.shtabRoute = { pick, labelDuplicates };

if (typeof module !== "undefined" && module.exports) {
  module.exports = globalThis.shtabRoute;
}
})();
