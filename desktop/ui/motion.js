"use strict";

// UI motion never controls state: rapid clicks and an interrupted effect are safe.
const uiMotion = (() => {
  const root = document.documentElement;
  const preference = matchMedia('(prefers-reduced-motion: reduce)');
  const enabled = () => !preference.matches && !['false', 'off'].includes(root.dataset.animations);
  const running = new Map();
  const ease = 'cubic-bezier(.2,.72,.24,1)';
  function play(el, frames, duration, distance = 0) {
    if (!el) return;
    running.get(el)?.animation.cancel();
    running.delete(el);
    if (!enabled() || !el.animate || document.hidden) return;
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
  function changed() {
    if (enabled()) return;
    for (const {animation} of running.values()) animation.cancel();
    running.clear();
  }
  preference.addEventListener('change', changed);
  new MutationObserver(changed).observe(root,{attributes:true,attributeFilter:['data-animations']});
  return { enabled, shift, enter };
})();
