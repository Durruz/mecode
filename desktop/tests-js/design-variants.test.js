'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const read = name => fs.readFileSync(path.join(__dirname, '..', 'ui', name), 'utf8');

function luminance(hex) {
  const rgb = hex.length === 3 ? [...hex].map(c => c + c) : hex.match(/../g);
  return rgb.reduce((sum, channel, index) => {
    const c = parseInt(channel, 16) / 255;
    return sum + [0.2126, 0.7152, 0.0722][index] * (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  }, 0);
}

test('Focus и Terminal доступны как рабочие пространства и хранят свои раскладки', () => {
  const data = { 'mecode.design': 'focus' };
  const ctx = vm.createContext({ localStorage: { getItem: k => data[k] ?? null, setItem: (k, v) => (data[k] = v) } });
  vm.runInContext(read('layouts.js'), ctx);
  assert.deepEqual(Object.keys(vm.runInContext('workDesigns', ctx)), ['classic', 'orbit', 'studio', 'paper', 'focus', 'terminal']);
  assert.equal(ctx.savedDesign(), 'focus');
  assert.equal(ctx.layoutKey('sidebar'), 'mecode.panel.sidebar.focus');
  assert.equal(ctx.panelDefault('sidebar'), 'open');
  assert.equal(ctx.panelDefault('inspector'), 'closed');
  data['mecode.design'] = 'terminal';
  assert.equal(ctx.savedDesign(), 'terminal');
  assert.equal(ctx.layoutKey('inspector'), 'mecode.panel.inspector.terminal');
});

test('Превью новых дизайнов и стили подключены в окно', () => {
  const html = read('index.html');
  assert.match(html, /<link rel="stylesheet" href="design-variants\.css">/);
  assert.ok(html.indexOf('orbit.css') < html.indexOf('design-variants.css'), 'новые дизайны перекрывают Orbit');
  const layouts = read('layouts.js');
  assert.match(layouts, /focus:\['Focus'/);
  assert.match(layouts, /terminal:\['Terminal'/);
  const css = read('design-variants.css');
  assert.match(css, /\[data-design-choice=focus\] \.design-preview/);
  assert.match(css, /\[data-design-choice=terminal\] \.design-preview/);
});

test('Текст обоих новых дизайнов сохраняет контраст не ниже 4.5:1', () => {
  const css = read('design-variants.css');
  const themes = css.split(':root[data-design=').slice(1);
  const palettes = themes.filter(theme => /^(focus|terminal)\]\[data-mode[^\]]*\]\[data-palette\]/.test(theme));
  assert.equal(palettes.length, 3, 'Focus тёмный, Focus светлый и Terminal');
  for (const theme of palettes) {
    const head = theme.slice(0, theme.indexOf('}'));
    const colors = Object.fromEntries([...head.matchAll(/--([\w-]+):\s*#([\da-f]{6})/gi)]
      .map(([, name, hex]) => [name, luminance(hex)]));
    assert.ok(colors.page && colors.text && colors.accent && colors['accent-ink'], head.slice(0, 60));
    for (const bg of ['page', 'panel', 'raised', 'hover']) {
      if (colors[bg] === undefined) continue;
      for (const fg of ['text', 'body', 'muted', 'accent']) {
        if (colors[fg] === undefined) continue;
        const [low, high] = [colors[fg], colors[bg]].sort((a, b) => a - b);
        assert.ok((high + .05) / (low + .05) >= 4.5, `${theme.slice(0, 28)} ${fg} on ${bg}`);
      }
    }
    if (colors.accent !== undefined && colors['accent-ink'] !== undefined) {
      const [low, high] = [colors['accent-ink'], colors.accent].sort((a, b) => a - b);
      assert.ok((high + .05) / (low + .05) >= 4.5, 'accent-ink on accent');
    }
  }
});

test('Focus следует системному режиму, Terminal всегда тёмный', () => {
  const source = read('settings-bb.js');
  const start = source.indexOf('function applyColorMode()');
  const end = source.indexOf('function applyBbPreferences()', start);
  for (const [design, light, expected] of [['focus', true, 'light'], ['focus', false, 'dark'], ['terminal', true, 'dark'], ['terminal', false, 'dark']]) {
    const root = { dataset: {}, style: {} };
    vm.runInNewContext(source.slice(start, end) + 'applyColorMode()', {
      document: { documentElement: root }, window: { matchMedia: () => ({ matches: light }) },
      savedDesign: () => design, settingsPreferences: { colorMode: 'system', palette: 'nord' }, applyFavicon() {}
    });
    assert.equal(root.dataset.mode, expected, design);
    assert.equal(root.dataset.palette, 'default', design);
  }
});
