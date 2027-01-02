"use strict";
(() => {
/**
 * Поиск по данным «Штаба» и сворачивание событий.
 * Чистый JS: без DOM и без зависимостей.
 */

const MAX_RESULTS = 30;

/* ---------- утилиты ---------- */

function normalizeText(value) {
  return String(value == null ? '' : value)
    .toLowerCase()
    .replace(/ё/g, 'е');
}

function isWordChar(ch) {
  return ch !== '' && /[\p{L}\p{N}_]/u.test(ch);
}

function tokenize(query) {
  const parts = normalizeText(query).split(/\s+/);
  const tokens = [];
  for (const part of parts) {
    const token = part
      .replace(/^[^\p{L}\p{N}_]+/u, '')
      .replace(/[^\p{L}\p{N}_]+$/u, '');
    if (token) tokens.push(token);
  }
  return tokens;
}

/**
 * Ищет token в строке и возвращает лучшее место вхождения.
 * 0 — с начала строки, 1 — с начала слова, 2 — внутри слова.
 */
function locate(haystack, token) {
  let bestIndex = -1;
  let bestCategory = 3;
  let index = haystack.indexOf(token);
  while (index !== -1) {
    let category;
    if (index === 0) {
      category = 0;
    } else if (!isWordChar(haystack[index - 1])) {
      category = 1;
    } else {
      category = 2;
    }
    if (bestIndex === -1 || category < bestCategory) {
      bestIndex = index;
      bestCategory = category;
    }
    index = haystack.indexOf(token, index + 1);
  }
  return { index: bestIndex, category: bestCategory };
}

function text(value) {
  return value == null ? '' : String(value);
}

/* ---------- поиск ---------- */

function buildRows(sources) {
  const rows = [];

  const add = (list, type, map) => {
    if (!Array.isArray(list)) return;
    for (const item of list) {
      if (item == null) continue;
      const mapped = map(typeof item === 'string' ? { name: item } : item);
      if (!mapped) continue;
      rows.push({
        type,
        id: mapped.id,
        title: mapped.title,
        hint: mapped.hint
      });
    }
  };

  add(sources.agents, 'agent', (item) => ({
    id: item.id,
    title: text(item.name),
    hint: [item.job, item.project]
      .filter((value) => value != null && text(value) !== '')
      .map(text)
      .join(' · ')
  }));

  add(sources.tasks, 'task', (item) => ({
    id: item.id,
    title: text(item.title),
    hint: ''
  }));

  add(sources.files, 'file', (item) => ({
    id: item.name,
    title: text(item.name),
    hint: ''
  }));

  add(sources.events, 'event', (item) => ({
    id: item.id,
    title: text(item.text),
    hint: text(item.agent_id)
  }));

  add(sources.memory, 'memory', (item) => ({
    id: item.id,
    title: text(item.text),
    hint: ''
  }));

  return rows;
}

/**
 * search(query, {agents, tasks, files, events, memory})
 * Возвращает до 30 строк {type, id, title, hint}.
 * Пустой запрос или запрос без букв — пустой массив.
 */
function search(query, sources) {
  const tokens = tokenize(query);
  if (!tokens.length) return [];

  const data = sources && typeof sources === 'object' ? sources : {};
  const rows = buildRows(data);
  const scored = [];

  for (const row of rows) {
    const title = normalizeText(row.title);
    const hint = normalizeText(row.hint);

    let tier = 0;
    let titleHits = 0;
    let matched = true;

    for (const token of tokens) {
      const found = locate(title, token);
      if (found.index !== -1) {
        titleHits += 1;
        if (found.category > tier) tier = found.category;
        continue;
      }
      if (hint.indexOf(token) !== -1) {
        if (tier < 3) tier = 3;
        continue;
      }
      matched = false;
      break;
    }

    if (!matched) continue;
    scored.push({ row, tier, titleHits });
  }

  scored.sort((a, b) => {
    if (a.tier !== b.tier) return a.tier - b.tier;
    if (a.titleHits !== b.titleHits) return b.titleHits - a.titleHits;
    const aId = text(a.row.id);
    const bId = text(b.row.id);
    if (aId !== bId) return aId < bId ? -1 : 1;
    if (a.row.type !== b.row.type) return a.row.type < b.row.type ? -1 : 1;
    return 0;
  });

  return scored.slice(0, MAX_RESULTS).map((item) => item.row);
}

/* ---------- сворачивание событий ---------- */

function parseTime(value) {
  if (value == null) return Number.NEGATIVE_INFINITY;
  const parsed = Date.parse(value);
  return Number.isNaN(parsed) ? Number.NEGATIVE_INFINITY : parsed;
}

/**
 * fold(events)
 * Подряд идущие события с одинаковыми agent_id и text сворачиваются в одно.
 * Поля берутся у самого свежего события, добавляются count и first_at.
 * Порядок вывода: от новых к старым. Входной массив не меняется.
 */
function fold(events) {
  const source = Array.isArray(events) ? events : [];

  const prepared = source.map((event, index) => {
    const item = event && typeof event === 'object' ? event : {};
    return { item, index, time: parseTime(item.at) };
  });

  prepared.sort((a, b) => {
    if (a.time !== b.time) return b.time - a.time;
    return a.index - b.index;
  });

  const result = [];
  let current = null;
  let currentTime = Number.NEGATIVE_INFINITY;

  for (const entry of prepared) {
    const event = entry.item;

    if (
      current &&
      current.agent_id === event.agent_id &&
      current.task_id === event.task_id &&
      current.kind === event.kind &&
      current.text === event.text
    ) {
      current.count += 1;
      if (entry.time < currentTime) {
        currentTime = entry.time;
        current.first_at = event.at;
      }
      continue;
    }

    current = Object.assign({}, event, {
      count: 1,
      first_at: event.at
    });
    currentTime = entry.time;
    result.push(current);
  }

  return result;
}

if (typeof globalThis !== 'undefined') {
  globalThis.shtabFind = { search, fold };
}

if (typeof module !== 'undefined' && module.exports) {
  module.exports = { search, fold };
}
})();
