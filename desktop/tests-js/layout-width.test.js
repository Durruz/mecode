'use strict';
require('./window-context.js');
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const read = name => fs.readFileSync(path.join(__dirname, '..', 'ui', name), 'utf8');

const styles = read('styles.css');
const workspace = read('workspace.css');
const canvas = read('canvas.css');
// Комментарии убираем: правило ищем по селектору, а не по тексту рядом.
const plain = text => text.replace(/\/\*[\s\S]*?\*\//g, '');
const css = plain([styles, workspace, canvas].join('\n'));

// Селектор каждого правила, в котором встречается .reasoning-hint.
function hintSelectors(text, mark) {
  const found = [];
  let at = 0;
  while ((at = text.indexOf(mark, at)) >= 0) {
    const open = text.indexOf('{', at);
    if (open < 0) break;
    found.push(text.slice(text.lastIndexOf('}', at) + 1, open));
    at = open;
  }
  return found;
}

// Все правила файла: селектор и тело (без вложенных блоков).
function rules(text) {
  const found = [];
  const re = /([^{}]+)\{([^{}]*)\}/g;
  let m;
  while ((m = re.exec(text))) found.push({selector:m[1].trim(), body:m[2]});
  return found;
}

test('Подсказка уровня рассуждения привязана к ряду кнопок', () => {
  assert.match(css, /\.reasoning-controls\s*\{[^}]*position:\s*relative/, 'ряд — точка отсчёта для подсказки');
  assert.match(css, /\.reasoning-action\s*\{[^}]*position:\s*static/, 'кнопка не тянет подсказку за собой');
  assert.match(css, /\.reasoning-hint\s*\{[^}]*left:\s*0/, 'подсказка начинается у левого края ряда');
  assert.match(css, /\.reasoning-hint\s*\{[^}]*max-width:\s*min\(222px,\s*100%\)/, 'подсказка не выходит за панель');
});

test('Последняя кнопка ряда прижата вправо общим правилом, а не по id', () => {
  assert.match(css, /\.reasoning-options\s*~\s*\.reasoning-action\s+\.reasoning-hint\s*\{[^}]*left:\s*auto[^}]*right:\s*0/, 'кнопки после ползунка');
  // Положение подсказок задаёт ряд: правил по id в своих файлах нет.
  for (const selector of hintSelectors(plain(workspace), '.reasoning-hint')) assert.doesNotMatch(selector, /#/, 'положение подсказки задают без id');
});

test('Место подсказки не переопределяют по id', () => {
  // Правило по id (#…-hint с left/right) сильнее общего: тогда общее должно быть с !important.
  const byId = rules(plain(styles)).filter(rule =>
    /#[^\s,{}]*-hint/.test(rule.selector) && /(?:^|[;{\s])(?:left|right)\s*:/.test(rule.body));
  const common = rules(plain(workspace)).find(rule =>
    /\.reasoning-options\s*~\s*\.reasoning-action\s+\.reasoning-hint/.test(rule.selector));
  assert.ok(common, 'общее правило подсказки найдено');
  if (byId.length) assert.match(common.body, /right\s*:\s*0\s*!important/, 'общее правило перебивает правило по id');
});

test('Панель модели не прокручивается вбок', () => {
  const popover = plain(workspace).match(/\.[\w-]*popover[^{]*\{[^}]*\}/g) || [];
  assert.ok(popover.length, 'правило панели найдено');
  assert.ok(popover.some(rule => /overflow:\s*hidden auto/.test(rule)), 'overflow:hidden auto');
  assert.doesNotMatch(workspace, /\.composer-popover[^{]*\{[^}]*overflow:\s*auto\s*;/, 'горизонтальной прокрутки нет');
});

test('Строка работы на доске равна полю ввода по ширине', () => {
  assert.match(canvas, /\.cw-turn\s*\{[^}]*width:\s*min\(100%,\s*var\(--reading-width\)\)/, 'ширина как у поля ввода');
  assert.match(canvas, /\.cw-turn\s*\{[^}]*var\(--cw-gutter\)/, 'отступ из одного места');
  assert.match(canvas, /\.canvas-window\s+\.conversation\s*\{[^}]*--cw-gutter:\s*14px/, 'боковой отступ задан один раз');
  assert.match(canvas, /\.canvas-window\.is-full\s*\{[\s\S]*?& \.conversation\s*\{[^}]*--reading-width:\s*860px[^}]*--cw-gutter:\s*20px/, 'развёрнутое окно');
  assert.doesNotMatch(canvas, /\.cw-turn\s*\{[^}]*padding:\s*6px 16px/, 'отступ строки задан переменной');
});
