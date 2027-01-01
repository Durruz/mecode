'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const ui = path.join(__dirname, '..', 'ui');

// Такая анимация идёт всё время, пока работает агент. Всё, кроме transform и opacity, перерисовывается
// в главном потоке: на экране 240 Гц движение фона и тени занимало его на треть.
test('Бесконечные анимации меняют только transform и opacity', () => {
  const css = fs.readdirSync(ui).filter(name => name.endsWith('.css')).map(name => fs.readFileSync(path.join(ui, name), 'utf8')).join('\n');
  const names = new Set([...css.matchAll(/animation:\s*([\w-]+)[^;}]*\binfinite\b/g)].map(([, name]) => name));
  assert.ok(names.has('turn-dot') && names.has('ui-caret') && names.has('shtab-ring') && names.has('agent-spin') && names.size >= 6, [...names].join());
  for (const name of names) {
    const start = css.indexOf(`@keyframes ${name}`);
    assert.ok(start >= 0, `нет описания ${name}`);
    let depth = 0, end = css.indexOf('{', start);
    do { depth += css[end] === '{' ? 1 : css[end] === '}' ? -1 : 0; end++; } while (depth);
    const frames = css.slice(css.indexOf('{', start) + 1, end - 1);
    const changed = [...frames.matchAll(/([\w-]+)\s*:/g)].map(([, key]) => key);
    assert.deepEqual(changed.filter(key => !['transform', 'opacity'].includes(key)), [], name);
  }
});
