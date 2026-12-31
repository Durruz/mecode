'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const read = name => fs.readFileSync(path.join(__dirname, '..', 'ui', name), 'utf8');

test('Ширина выдвижных панелей учитывает реальную высоту шапки в дизайне Paper', () => {
  const styles = read('styles.css');
  assert.match(styles, /\.inspector \{[^}]*inset: var\(--topbar-live, var\(--topbar-height\)\)/);
  assert.match(styles, /\.sidebar \{[^}]*inset: var\(--topbar-live, var\(--topbar-height\)\)/);
  const layouts = read('layouts.js');
  assert.match(layouts, /--topbar-live/);
  assert.match(layouts, /ResizeObserver/);
  assert.match(read('layouts.css'), /\.studio-rail\{[^}]*var\(--topbar-live,var\(--topbar-height\)\)/);
});

test('Узкая шапка classic/studio/paper переносит кнопки, а не расширяет страницу', () => {
  const css = read('layouts.css');
  const block = css.slice(css.indexOf('/* Narrow topbar'), css.indexOf('/* Narrow topbar') + 1400);
  assert.match(block, /:root:not\(\[data-design=orbit\]\) \.topbar\{[^}]*flex-wrap:wrap/);
  assert.match(block, /\.top-actions\{[^}]*flex-wrap:wrap/);
  assert.match(block, /\.topbar \.launch-menu\{left:0;right:auto/);
});

test('Меню выбора приложения открывается внутри окна и на узком экране', () => {
  const css = read('layouts.css');
  assert.match(css, /\.topbar \.launch-menu\{left:0;right:auto;max-width:calc\(100vw - 16px\)\}/);
});
