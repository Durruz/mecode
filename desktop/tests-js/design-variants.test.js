'use strict';
require('./window-context.js');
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
  assert.deepEqual(Object.keys(vm.runInContext('workDesigns', ctx)), ['clay', 'classic', 'orbit', 'studio', 'paper', 'focus', 'terminal']);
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
  assert.match(html, /<link rel="stylesheet" href="design-preview\.css">/);
  // Рисунок есть для каждого вида каждого дизайна: светлый и тёмный стоят рядом только там, где есть выбор.
  const css = read('design-preview.css'), ctx = {};
  vm.runInNewContext(layouts.slice(layouts.indexOf('const workDesigns'), layouts.indexOf('function designPreview(')) + ';this.all=workDesigns;this.modes=designModes', ctx);
  for (const key of Object.keys(ctx.all)) for (const mode of ctx.modes[key] || ['light', 'dark']) {
    assert.ok(css.includes(`[data-look=${key}-${mode}]`), `${key}-${mode}`);
  }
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

test('Clay — оформление по умолчанию, но прежний выбор и своя палитра сохраняются', () => {
  const pick = data => {
    const ctx = vm.createContext({ localStorage: { getItem: k => data[k] ?? null } });
    vm.runInContext(read('layouts.js'), ctx);
    return ctx.savedDesign();
  };
  assert.equal(pick({}), 'clay');
  assert.equal(pick({ 'mecode.design': 'orbit' }), 'orbit');
  assert.equal(pick({ 'mecode.design': 'classic' }), 'classic');
  assert.equal(pick({ 'mecode.desktop.preferences': '{"palette":"nord","theme":"graphite"}' }), 'classic');
  assert.equal(pick({ 'mecode.desktop.preferences': '{"palette":"default","theme":"graphite"}' }), 'clay');
  assert.equal(pick({ 'mecode.desktop.preferences': 'испорчено' }), 'clay');
});

test('Clay сохраняет контраст текста в обеих темах', () => {
  const css = read('clay.css');
  const heads = css.split(':root[data-design=clay]').slice(1).filter(part => /^\[data-mode[^\]]*\]\[data-palette\]/.test(part));
  assert.equal(heads.length, 2);
  for (const part of heads) {
    const colors = Object.fromEntries([...part.slice(0, part.indexOf('}')).matchAll(/--([\w-]+):\s*#([\da-f]{6})/gi)]
      .map(([, name, hex]) => [name, luminance(hex)]));
    const ratio = (a, b) => (Math.max(a, b) + .05) / (Math.min(a, b) + .05);
    for (const bg of ['page', 'panel', 'raised', 'hover', 'selected']) for (const fg of ['text', 'body', 'muted', 'accent', 'warning'])
      assert.ok(ratio(colors[fg], colors[bg]) >= 4.5, `${fg} on ${bg}: ${ratio(colors[fg], colors[bg]).toFixed(2)}`);
    assert.ok(ratio(colors['accent-ink'], colors.accent) >= 4.5, 'accent-ink');
  }
});

test('У каждого дизайна свой ползунок рассуждения, а цвета меню модели берутся из темы', () => {
  const ctx = vm.createContext({ localStorage: { getItem: () => null } });
  vm.runInContext(read('layouts.js'), ctx);
  const css = read('reasoning.css'), html = read('index.html');
  assert.ok(html.indexOf('clay.css') < html.indexOf('reasoning.css'));
  for (const design of Object.keys(vm.runInContext('workDesigns', ctx)).filter(key => key !== 'classic')) {
    const start = css.indexOf(`:root[data-design=${design}] .reasoning-options {`);
    assert.ok(start >= 0, design);
    const block = css.slice(start, css.indexOf('}', start));
    assert.match(block, /--effort-fill:[^;]*var\(--accent\)/, design + ': оттенок из темы');
    assert.match(block, /--effort-knob:/, design);
  }
  const picker = read('styles.css').match(/^\.(?:model-option|picker-agents|reasoning-)[^{]*\{[^}]*\}/gm).join('\n');
  assert.doesNotMatch(picker.replace(/#0002\b/g, ''), /(?:background|color):\s*#/, 'цвет зашит мимо темы');
});
