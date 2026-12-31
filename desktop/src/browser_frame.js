// Runs in WebView2 frames. No app API and no access to the parent document.
(() => {
  "use strict";
  if (self === top || parent !== top || !/^https?:$/.test(location.protocol)) return;
  const local = ["127.0.0.1", "localhost"].includes(location.hostname);
  let port, timer, lastAddress, picking = false, selected, marker;
  const initial = new Map();

  function send(data) { port?.postMessage(data); }
  function report() {
    if (selected && !selected.isConnected) {
      clear();
      send({type:"lost"});
    }
    if (location.href === lastAddress) return;
    clear();
    lastAddress = location.href;
    send({type:"page", url:lastAddress});
  }
  function markerAt(el) {
    if (!el) { marker?.remove(); return; }
    if (!marker) {
      marker = document.createElement("div");
      marker.setAttribute("aria-hidden", "true");
      marker.style.cssText = "position:fixed!important;z-index:2147483647!important;pointer-events:none!important;box-sizing:border-box!important;border:2px solid #6d5bff!important;background:rgba(112,91,255,.09)!important;border-radius:4px!important";
    }
    const box = el.getBoundingClientRect();
    for (const k of ["left","top","width","height"]) marker.style.setProperty(k,box[k]+"px","important");
    if (!marker.isConnected) document.documentElement.append(marker);
  }
  function clear() {
    picking = false;
    markerAt(null);
    if (selected) {
      for (const [k,[v,priority]] of initial) {
        if (v) selected.style.setProperty(k,v,priority);
        else selected.style.removeProperty(k);
      }
    }
    initial.clear();
    selected = null;
  }
  function selector(el) {
    const parts = [];
    while (el && parts.length < 16) {
      const tag = el.localName;
      if (/^[A-Za-z_][\w-]{0,62}$/.test(el.id) && document.querySelectorAll("#"+el.id).length === 1) {
        parts.unshift("#"+el.id);
        break;
      }
      const siblings = el.parentElement ? Array.from(el.parentElement.children).filter(s=>s.localName===tag) : [];
      parts.unshift(tag + (siblings.length>1 ? ":nth-of-type("+(siblings.indexOf(el)+1)+")" : ""));
      el = el.parentElement;
    }
    return parts.join(" > ");
  }
  function choose(el) {
    clear();
    selected = el;
    const path = selector(el);
    if (path.length > 512 || document.querySelectorAll(path).length !== 1) {
      clear();
      send({type:"ambiguous"});
      return;
    }
    const css = getComputedStyle(el);
    const rect = el.getBoundingClientRect();
    send({type:"element", selector:path, width:Math.round(rect.width), height:Math.round(rect.height),
      styles:{color:css.color,"background-color":css.backgroundColor,"font-size":css.fontSize,"border-radius":css.borderRadius}});
    markerAt(el);
  }
  function act({data}) {
    if (!local || !data) return;
    if (data.type === "pick") { clear(); picking = true; }
    if (data.type === "reset") clear();
    if (data.type !== "style" || !selected) return;
    if (!selected.isConnected) { clear(); send({type:"lost"}); return; }
    const {key,value} = data;
    const valid = ["color","background-color"].includes(key) ? /^#[0-9a-f]{6}$/i.test(value)
      : ["font-size","border-radius"].includes(key) && /^\d{1,3}px$/.test(value);
    if (!valid) return;
    const style = selected.style;
    if (!initial.has(key)) initial.set(key,[style.getPropertyValue(key),style.getPropertyPriority(key)]);
    style.setProperty(key,value,"important");
    markerAt(selected);
  }
  window.addEventListener("message", e => {
    if (e.source !== parent || !["http://tauri.localhost","https://tauri.localhost","tauri://localhost"].includes(e.origin)
        || e.data !== "mecode-browser-connect" || !e.ports[0]) return;
    port?.close();
    port = e.ports[0];
    port.onmessage = act;
    lastAddress = "";
    report();
    clearInterval(timer);
    timer = setInterval(report,500);
  });
  window.addEventListener("pagehide",()=>{clearInterval(timer);clear();});
  if (!local) return;
  const eligible = el => el instanceof HTMLElement || el instanceof SVGElement;
  window.addEventListener("pointermove", e => {
    if (picking && eligible(e.target)) markerAt(e.target);
  },true);
  for (const type of ["pointerdown","mousedown","pointerup","mouseup","click"]) {
    window.addEventListener(type, e => {
      if (!picking || !e.isTrusted) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      if (type === "click" && eligible(e.target)) choose(e.target);
    },true);
  }
  window.addEventListener("keydown", e => {
    if (e.key === "Escape" && (picking || selected)) {
      clear(); send({type:"cancel"});
    }
  },true);
  const reposition = () => { if (selected) markerAt(selected); };
  window.addEventListener("resize",reposition);
  window.addEventListener("scroll",reposition,true);
})();
