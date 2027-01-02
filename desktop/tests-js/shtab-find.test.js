'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');

const { search, fold } = require('../ui/shtab-find.js');

function emptySources() {
  return { agents: [], tasks: [], files: [], events: [], memory: [] };
}

/* ---------- search ---------- */

test('пустой запрос даёт пустой результат', () => {
  assert.deepEqual(search('', emptySources()), []);
  assert.deepEqual(search('   ', emptySources()), []);
  assert.deepEqual(search(null, emptySources()), []);
  assert.deepEqual(search('...', emptySources()), []);
});

test('поиск не падает, если часть списков отсутствует', () => {
  const rows = search('кот', {
    agents: [{ id: 'a1', name: 'Кот', job: 'коты', project: 'проект' }]
  });
  assert.equal(rows.length, 1);
  assert.equal(rows[0].id, 'a1');
  assert.deepEqual(search('кот', {}), []);
  assert.deepEqual(search('кот'), []);
});

test('в строке результата есть type, id, title и hint', () => {
  const rows = search('задача', {
    tasks: [{ id: 't1', title: 'Задача на день' }]
  });
  assert.equal(rows.length, 1);
  assert.deepEqual(Object.keys(rows[0]).sort(), ['hint', 'id', 'title', 'type']);
  assert.equal(rows[0].type, 'task');
  assert.equal(rows[0].id, 't1');
  assert.equal(rows[0].title, 'Задача на день');
  assert.equal(rows[0].hint, '');
});

test('найдены должны быть все слова запроса', () => {
  const rows = search('кот собака', {
    agents: [
      { id: 'a1', name: 'Кот' },
      { id: 'a2', name: 'Кот и Собака' }
    ]
  });
  assert.deepEqual(rows.map((row) => row.id), ['a2']);
});

test('регистр и буква ё не важны', () => {
  const rows = search('ЁЖИК елк', {
    memory: [{ id: 'm1', text: 'Ёжик и ЕЛК' }]
  });
  assert.deepEqual(rows.map((row) => row.id), ['m1']);
});

test('порядок: с начала названия, затем с начала слова, затем внутри', () => {
  const rows = search('проект', {
    agents: [
      { id: 'inside', name: 'Отчётопроект' },
      { id: 'word', name: 'Отчёт по проекту' },
      { id: 'head', name: 'Проект' }
    ]
  });
  assert.deepEqual(rows.map((row) => row.id), ['head', 'word', 'inside']);
});

test('совпадение только в подсказке идёт после совпадений в названии', () => {
  const rows = search('проект', {
    agents: [
      { id: 'only-hint', name: 'Задача', job: 'проект' },
      { id: 'in-title', name: 'Проект' }
    ]
  });
  assert.deepEqual(rows.map((row) => row.id), ['in-title', 'only-hint']);
});

test('больше 30 строк не возвращается', () => {
  const files = [];
  for (let i = 0; i < 45; i += 1) files.push({ name: `файл-${i}` });
  const rows = search('файл', { files });
  assert.equal(rows.length, 30);
});

test('результаты собираются из всех списков', () => {
  const rows = search('работа', {
    agents: [{ id: 'a1', name: 'Работа' }],
    tasks: [{ id: 't1', title: 'Работа' }],
    files: [{ name: 'работа.txt' }],
    events: [{ id: 'e1', text: 'Работа', agent_id: 'a1' }],
    memory: [{ id: 'm1', text: 'Работа' }]
  });
  assert.equal(rows.length, 5);
  assert.deepEqual(
    rows.map((row) => row.type).sort(),
    ['agent', 'event', 'file', 'memory', 'task']
  );
});

/* ---------- fold ---------- */

test('подряд идущие события с одинаковыми agent_id и text сворачиваются', () => {
  const folded = fold([
    { id: 'e3', agent_id: 'a1', text: 'готово', at: '2024-01-01T10:03:00Z' },
    { id: 'e2', agent_id: 'a1', text: 'готово', at: '2024-01-01T10:02:00Z' },
    { id: 'e1', agent_id: 'a1', text: 'готово', at: '2024-01-01T10:01:00Z' }
  ]);
  assert.equal(folded.length, 1);
  assert.equal(folded[0].id, 'e3');
  assert.equal(folded[0].agent_id, 'a1');
  assert.equal(folded[0].text, 'готово');
  assert.equal(folded[0].at, '2024-01-01T10:03:00Z');
  assert.equal(folded[0].count, 3);
  assert.equal(folded[0].first_at, '2024-01-01T10:01:00Z');
});

test('выход идёт от новых к старым, порядок входа не важен', () => {
  const folded = fold([
    { id: 'old', agent_id: 'a1', text: 'x', at: '2024-01-01T09:00:00Z' },
    { id: 'mid', agent_id: 'a2', text: 'y', at: '2024-01-01T10:00:00Z' },
    { id: 'new', agent_id: 'a3', text: 'z', at: '2024-01-01T11:00:00Z' }
  ]);
  assert.deepEqual(folded.map((event) => event.id), ['new', 'mid', 'old']);
});

test('входной массив не меняется', () => {
  const events = [
    { id: 'e2', agent_id: 'a1', text: 't', at: '2024-01-01T10:00:00Z' },
    { id: 'e1', agent_id: 'a1', text: 't', at: '2024-01-01T09:00:00Z' }
  ];
  const snapshot = JSON.stringify(events);
  fold(events);
  assert.equal(JSON.stringify(events), snapshot);
});

test('одинаковые тексты через другое событие не сворачиваются', () => {
  const folded = fold([
    { id: 'e3', agent_id: 'a1', text: 'x', at: '2024-01-01T12:00:00Z' },
    { id: 'e2', agent_id: 'a1', text: 'y', at: '2024-01-01T11:00:00Z' },
    { id: 'e1', agent_id: 'a1', text: 'x', at: '2024-01-01T10:00:00Z' }
  ]);
  assert.equal(folded.length, 3);
  assert.deepEqual(folded.map((event) => event.count), [1, 1, 1]);
});

test('разные agent_id не сворачиваются', () => {
  const folded = fold([
    { id: 'e2', agent_id: 'a2', text: 't', at: '2024-01-01T10:00:00Z' },
    { id: 'e1', agent_id: 'a1', text: 't', at: '2024-01-01T09:00:00Z' }
  ]);
  assert.equal(folded.length, 2);
});

test('одноимённые события сохраняют отдельные переходы к задаче и тип события', () => {
  const folded = fold([
    { id: 'e3', agent_id: 'a', task_id: 't2', kind: 'finished', text: 'x', at: '2024-01-01T10:03:00Z' },
    { id: 'e2', agent_id: 'a', task_id: 't1', kind: 'finished', text: 'x', at: '2024-01-01T10:02:00Z' },
    { id: 'e1', agent_id: 'a', task_id: 't1', kind: 'error', text: 'x', at: '2024-01-01T10:01:00Z' }
  ]);
  assert.deepEqual(folded.map(event => event.id), ['e3', 'e2', 'e1']);
});

test('поля берутся у последнего по времени события', () => {
  const folded = fold([
    { id: 'e2', agent_id: 'a1', text: 't', at: '2024-01-01T10:00:00Z', level: 'warn' },
    { id: 'e1', agent_id: 'a1', text: 't', at: '2024-01-01T09:00:00Z', level: 'info' }
  ]);
  assert.equal(folded[0].id, 'e2');
  assert.equal(folded[0].level, 'warn');
  assert.equal(folded[0].count, 2);
  assert.equal(folded[0].first_at, '2024-01-01T09:00:00Z');
});

test('пустой список сворачивается в пустой список', () => {
  assert.deepEqual(fold([]), []);
});
