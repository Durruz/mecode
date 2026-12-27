"use strict";

// UI motion never controls state: rapid clicks and an interrupted effect are safe.
const uiMotion = (() => {
  const root = document.documentElement;
  const preference = matchMedia('(prefers-reduced-motion: reduce)');
  const enabled = () => !preference.matches && !['false', 'off'].includes(root.dataset.animations);
  const running = new Map();
  // Keyboard navigation should reveal the destination at full contrast immediately.
  // Pointer motion remains available on the next click; typing does not change modes.
  const navigationKeys = new Set(['Tab','Enter',' ','Escape','ArrowUp','ArrowDown','ArrowLeft','ArrowRight','Home','End','PageUp','PageDown']);
  document.addEventListener('keydown', event => {
    if (event.ctrlKey || event.metaKey || event.altKey || navigationKeys.has(event.key)) {
      if (root.dataset.motionInput !== 'keyboard') root.dataset.motionInput = 'keyboard';
      stop();
    }
  }, true);
  document.addEventListener('pointerdown', () => { if (root.dataset.motionInput) delete root.dataset.motionInput; }, true);
  const ease = 'cubic-bezier(.2,.72,.24,1)';
  function play(el, frames, duration, distance = 0) {
    if (!el) return;
    running.get(el)?.animation.cancel();
    running.delete(el);
    if (!enabled() || !el.animate || document.hidden || root.dataset.motionInput === 'keyboard') return;
    const animation = el.animate(frames, { duration, easing: ease });
    running.set(el, {animation, distance});
    animation.onfinish = animation.oncancel = () => {
      if (running.get(el)?.animation === animation) running.delete(el);
    };
  }
  function shift(el, delta) {
    const old = running.get(el);
    // Reverse from the current visual position, not the previous destination.
    if (old?.distance) delta += old.distance * (1 - (old.animation.effect.getComputedTiming().progress ?? 0));
    if (Math.abs(delta) < .5) {
      if (old?.distance) old.animation.cancel();
      return;
    }
    play(el, [{transform:`translateX(${delta}px)`}, {transform:'none'}], 180, delta);
  }
  function enter(el) {
    play(el, [{opacity:.64, transform:'translateY(4px)'}, {opacity:1, transform:'none'}], 145);
  }
  // Ответ или шаг агента пришёл сам, поэтому виден и тем, кто работает с клавиатуры.
  function arrive(el, distance = 7) {
    if (!el?.animate || !enabled() || document.hidden) return;
    el.animate([{opacity:0, transform:`translateY(${distance}px)`}, {opacity:1, transform:'none'}], {duration:230, easing:ease});
  }
  // Звонок у колокольчика: одно короткое качание.
  function ring(el) {
    if (!el?.animate || !enabled() || document.hidden) return;
    el.animate([0, 13, -10, 6, -3, 0].map(angle => ({transform:`rotate(${angle}deg)`, transformOrigin:'50% 15%'})), {duration:620, easing:'ease-in-out'});
  }
  // Стрелка улетает вверх, на её место снизу приходит новая.
  function launch(el) {
    if (!el?.animate || !enabled()) return;
    el.animate([{translate:'0 0', opacity:1}, {translate:'0 -13px', opacity:0, offset:.45}, {translate:'0 13px', opacity:0, offset:.46}, {translate:'0 0', opacity:1}], {duration:380, easing:ease});
  }
  // Мышь и рамки кнопок измерены в точках экрана, а внутри снимка окна каждый размер умножает масштаб интерфейса.
  const circle = (radius, x, y) => {
    const zoom = root.currentCSSZoom || 1;
    return `circle(${radius / zoom}px at ${x / zoom}px ${y / zoom}px)`;
  };
  // Новая тема раскрывается кругом от нажатия. Менять состояние умеет и без эффекта.
  let pointer = null;
  document.addEventListener('pointerdown', event => { pointer = {x:event.clientX, y:event.clientY, at:performance.now()}; }, true);
  function reveal(change) {
    const recent = pointer && performance.now() - pointer.at < 4000;
    if (!enabled() || document.hidden || !document.startViewTransition || !recent || root.dataset.motionInput === 'keyboard') return change();
    const {x, y} = pointer, reach = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y));
    const transition = document.startViewTransition(change);
    transition.ready.then(() => root.animate({clipPath:[circle(0, x, y), circle(reach, x, y)]},
      {duration:460, easing:'cubic-bezier(.3,.6,.2,1)', pseudoElement:'::view-transition-new(root)'})).catch(() => {});
  }
  // Тот же круг для одного окна: растёт из кнопки, а при сворачивании стягивается обратно в неё.
  // `button` находит кнопку заново: до и после перемены она в разных местах. `area` — где меняется картинка.
  function unfold(open, button, area, change) {
    if (!enabled() || document.hidden || !document.startViewTransition) return change();
    const centre = () => { const r = button().getBoundingClientRect(); return {x:r.x + r.width / 2, y:r.y + r.height / 2}; };
    const from = centre(), side = open ? 'new' : 'old';
    root.dataset.unfold = side;
    const transition = document.startViewTransition(change);
    transition.ready.then(() => {
      const {x, y} = open ? from : centre(), r = area.getBoundingClientRect();
      const reach = Math.hypot(Math.max(x - r.left, r.right - x), Math.max(y - r.top, r.bottom - y));
      const clipPath = [circle(0, x, y), circle(reach, x, y)];
      root.animate({clipPath:open ? clipPath : clipPath.reverse()},
        {duration:open ? 420 : 360, easing:open ? 'cubic-bezier(.3,.6,.2,1)' : 'cubic-bezier(.5,.05,.3,1)', fill:'forwards', pseudoElement:`::view-transition-${side}(root)`});
    }).catch(() => {});
    transition.finished.finally(() => { if (root.dataset.unfold === side) delete root.dataset.unfold; });
  }
  function stop() {
    for (const {animation} of running.values()) animation.cancel();
    running.clear();
  }
  function changed() { if (!enabled() || document.hidden) stop(); }
  preference.addEventListener('change', changed);
  document.addEventListener('visibilitychange', changed);
  new MutationObserver(changed).observe(root,{attributes:true,attributeFilter:['data-animations']});
  // Instant palette switches keep foregrounds and surfaces in the same scheme.
  // Leave concurrent transforms, panel entrances, activity indicators and future hovers alone.
  const paletteAttrs = ['data-design','data-mode','data-palette','data-theme'];
  const paletteKey = () => JSON.stringify(paletteAttrs.map(name => root.getAttribute(name)));
  let currentPalette = paletteKey();
  new MutationObserver(() => {
    const next = paletteKey();
    if (next === currentPalette) return;
    currentPalette = next;
    for (const effect of document.getAnimations()) {
      if (effect instanceof CSSTransition && /(?:color|shadow)$|^(?:fill|stroke)$/.test(effect.transitionProperty)) effect.finish();
    }
  }).observe(root, {attributes:true, attributeFilter:paletteAttrs});
  return { enabled, shift, enter, arrive, ring, launch, reveal, unfold };
})();
