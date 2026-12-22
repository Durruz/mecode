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
  return { enabled, shift, enter };
})();
