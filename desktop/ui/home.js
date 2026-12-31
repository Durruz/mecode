"use strict";
const companionComposer = document.getElementById("composer");
const companionConversation = companionComposer.closest(".conversation");
const companionDock = companionComposer.querySelector(".composer-companions");
let companionDrag;
// Масштаб интерфейса меняет размеры на экране, а сдвиг задаётся в точках стилей.
const companionZoom = () => Number(document.documentElement.style.zoom) || 1;

companionDock.addEventListener("pointerdown", (event) => {
  const companion = event.target.closest(".composer-companion");
  if (!companion || !event.isPrimary || event.button !== 0 || companionDrag) return;
  const frame = companionComposer.getBoundingClientRect();
  const bounds = companion.getBoundingClientRect();
  const previous = Number(companion.dataset.offset || 0);
  // В новогоднем оформлении короткое нажатие запускает сцену, поэтому рисунок трогается с места только после порога.
  const winter = document.documentElement.hasAttribute("data-holiday");
  const ratio = companionZoom();
  companionDrag = {
    companion, id: event.pointerId, x: event.clientX, y: event.clientY,
    previous, offset: previous, ratio, winter, moved: false,
    min: previous + (frame.left - bounds.left) / ratio + 5,
    max: previous + (frame.right - bounds.right) / ratio - 5,
  };
  companion.setPointerCapture(event.pointerId);
  companion.classList.toggle("dragging", !winter);
  event.preventDefault();
});
// Нажатие на персонажа не забирает курсор из поля ввода.
companionDock.addEventListener("mousedown", (event) => event.preventDefault());

companionDock.addEventListener("pointermove", (event) => {
  const drag = companionDrag;
  if (!drag || drag.id !== event.pointerId) return;
  const dx = (event.clientX - drag.x) / drag.ratio, dy = (event.clientY - drag.y) / drag.ratio;
  drag.moved ||= Math.hypot(dx, dy) >= 5;
  if (drag.winter && !drag.moved) return;
  drag.companion.classList.add("dragging");
  drag.offset = Math.max(drag.min, Math.min(drag.max, drag.previous + dx));
  drag.companion.style.setProperty("--companion-x", `${drag.offset}px`);
  drag.companion.style.setProperty("--companion-y", `${Math.min(16, dy)}px`);
});

for (const type of ["pointerup", "pointercancel", "lostpointercapture"]) {
  companionDock.addEventListener(type, (event) => {
    const drag = companionDrag;
    if (!drag || drag.id !== event.pointerId) return;
    companionDrag = null;
    const offset = type === "pointerup" ? drag.offset : drag.previous;
    drag.companion.dataset.offset = String(offset);
    drag.companion.style.setProperty("--companion-x", `${offset}px`);
    drag.companion.classList.remove("dragging");
    drag.companion.style.removeProperty("--companion-y");
    if (!drag.winter) return;
    if (drag.moved) holiday?.moved();
    else if (type === "pointerup") holiday?.meet();
  });
}

new ResizeObserver(() => {
  const frame = companionComposer.getBoundingClientRect();
  for (const companion of companionDock.children) {
    if (companion === companionDrag?.companion || !companion.dataset.offset) continue;
    const bounds = companion.getBoundingClientRect();
    const ratio = companionZoom();
    const correction = Math.max(0, (frame.left - bounds.left) / ratio + 5)
      - Math.max(0, (bounds.right - frame.right) / ratio + 5);
    if (!bounds.width || !correction) continue;
    const offset = Number(companion.dataset.offset) + correction;
    companion.dataset.offset = String(offset);
    companion.style.setProperty("--companion-x", `${offset}px`);
  }
}).observe(companionComposer);

let rippleFrame = 0;
let ripplePointer;
const reducedComposerMotion = matchMedia("(prefers-reduced-motion: reduce)");
const rippleCanvas = companionConversation.querySelector(".home-ripple");
const rippleContext = rippleCanvas.getContext("2d");
const rippleBase = document.createElement("canvas");
const rippleBaseContext = rippleBase.getContext("2d");
const rippleWaves = [];
const rippleGlyphs = "0123456789abcdefghjkmnpqrstuvwxyz";
const rippleColumnWidth = 7;
const rippleRowHeight = 15;
let ripplePaint = 0;
let rippleClock = 0;
let rippleCovered = false;
let ripplePalette;
let lastRippleTime = 0;
let lastRipplePoint;
let rippleDistance = 0;
let rippleLight;

function prepareRippleContext(context, scale, color) {
  context.setTransform(scale, 0, 0, scale, 0, 0);
  context.font = '10px "Cascadia Mono", Consolas, monospace';
  context.textBaseline = "middle";
  context.fillStyle = color;
}

function drawRippleGlyph(context, column, row, phase, opacity) {
  const index = (column * 23 + row * 17 + (column * row) % 29 + phase) % rippleGlyphs.length;
  context.globalAlpha = opacity;
  context.fillText(rippleGlyphs[index], column * rippleColumnWidth, row * rippleRowHeight + 5);
}

function paintRippleBase(width, height, scale, color, phase) {
  if (rippleBase.width !== rippleCanvas.width) rippleBase.width = rippleCanvas.width;
  if (rippleBase.height !== rippleCanvas.height) rippleBase.height = rippleCanvas.height;
  rippleBaseContext.resetTransform();
  rippleBaseContext.clearRect(0, 0, rippleBase.width, rippleBase.height);
  prepareRippleContext(rippleBaseContext, scale, color);
  const columns = Math.ceil(width / rippleColumnWidth);
  const rows = Math.ceil(height / rippleRowHeight);
  for (let row = 0; row < rows; row++) {
    for (let column = 0; column < columns; column++) {
      const patch = Math.sin(column * .16 + row * .1 + Math.sin(phase * .22) * .55)
        * Math.cos(row * .31 - column * .09 + Math.cos(phase * .18) * .45);
      if (patch < -.25) continue;
      const feather = Math.min(1, column / 9, (columns - column) / 9, (rows - row) / 5);
      const glyphPhase = (column + row * 3) % 17 < 3 ? phase : 0;
      drawRippleGlyph(rippleBaseContext, column, row, glyphPhase, feather * (.025 + .082 * Math.max(0, patch)));
    }
  }
}

function paintHomeRipple(now) {
  ripplePaint = 0;
  if (rippleResize && uiMotion.enabled() && rippleCanvas.clientWidth) return;
  const width = rippleCanvas.clientWidth;
  const height = rippleCanvas.clientHeight;
  if (!width || !height || !uiMotion.enabled() || !rippleContext || !rippleBaseContext) {
    rippleWaves.length = 0;
    rippleLight = lastRipplePoint = null;
    ripplePalette = null;
    companionComposer.classList.remove('reflection-active');
    rippleCanvas.width = rippleBase.width = 0;
    return;
  }
  const scale = Math.min(1.5, devicePixelRatio || 1);
  const lightMode = document.documentElement.dataset.mode === "light";
  const color = lightMode ? "#315a95" : "#a8cfed";
  if (rippleCanvas.width !== Math.round(width * scale) || rippleCanvas.height !== Math.round(height * scale) || ripplePalette !== color) {
    rippleCanvas.width = Math.round(width * scale);
    rippleCanvas.height = Math.round(height * scale);
    ripplePalette = color;
    paintRippleBase(width, height, scale, color, Math.floor(now / 650));
  }
  prepareRippleContext(rippleContext, scale, color);
  rippleContext.clearRect(0, 0, width, height);
  rippleContext.drawImage(rippleBase, 0, 0, width, height);
  if (rippleLight) {
    const glow = rippleContext.createRadialGradient(rippleLight.x, rippleLight.y, 0, rippleLight.x, rippleLight.y, 215);
    glow.addColorStop(0, lightMode ? "#6597ce14" : "#6fbcf324");
    glow.addColorStop(1, "#6fbcf300");
    rippleContext.fillStyle = glow;
    rippleContext.fillRect(0, 0, width, height);
    rippleContext.fillStyle = color;
  }
  for (let index = rippleWaves.length - 1; index >= 0; index--) {
    const wave = rippleWaves[index];
    const progress = (now - wave.start) / wave.duration;
    if (progress >= 1) {
      rippleWaves.splice(index, 1);
      continue;
    }
    const radius = 8 + wave.reach * (1 - (1 - Math.max(0, progress)) ** 1.65);
    const band = wave.reach * .25;
    const extent = radius + band;
    const firstColumn = Math.max(0, Math.floor((wave.x - extent) / rippleColumnWidth));
    const lastColumn = Math.min(Math.ceil(width / rippleColumnWidth), Math.ceil((wave.x + extent) / rippleColumnWidth));
    const firstRow = Math.max(0, Math.floor((wave.y - extent * .8) / rippleRowHeight));
    const lastRow = Math.min(Math.ceil(height / rippleRowHeight), Math.ceil((wave.y + extent * .8) / rippleRowHeight));
    for (let row = firstRow; row < lastRow; row++) {
      for (let column = firstColumn; column < lastColumn; column++) {
        const x = column * rippleColumnWidth;
        const y = row * rippleRowHeight;
        const distance = Math.hypot(x - wave.x, (y - wave.y) / .8);
        const envelope = Math.max(0, 1 - Math.abs(distance - radius) / band);
        if (envelope < .12) continue;
        drawRippleGlyph(rippleContext, column, row, Math.floor(progress * 6), envelope * (1 - progress) ** 1.7 * wave.strength);
      }
    }
  }
  rippleContext.globalAlpha = 1;
  if (rippleWaves.length) ripplePaint = requestAnimationFrame(paintHomeRipple);
}

function scheduleRipplePaint() {
  if (!rippleCovered && !ripplePaint) ripplePaint = requestAnimationFrame(paintHomeRipple);
}

// Stretch the cached surface during a resize, redraw once at the final size.
let rippleResize = 0;
new ResizeObserver(() => {
  clearTimeout(rippleResize);
  rippleResize = 0;
  syncRippleClock();
  if (!ripplePalette || !rippleCanvas.clientWidth) { scheduleRipplePaint(); return; }
  rippleResize = setTimeout(() => { rippleResize = 0; scheduleRipplePaint(); }, 190);
}).observe(rippleCanvas);
// Keep the landscape still behind modal dialogs and stop the periodic painter
// entirely when it cannot be seen (chat open, window hidden, or motion off).
function syncRippleClock() {
  rippleCovered = document.hidden || Boolean(document.querySelector('dialog:modal'));
  const visible = !rippleCovered && uiMotion.enabled() && rippleCanvas.clientWidth > 0;
  if (!visible) {
    clearInterval(rippleClock);
    rippleClock = 0;
    cancelAnimationFrame(ripplePaint);
    cancelAnimationFrame(rippleFrame);
    ripplePaint = rippleFrame = 0;
    rippleWaves.length = 0;
    rippleLight = lastRipplePoint = null;
    rippleDistance = 0;
    companionComposer.classList.remove('reflection-active');
    if (!rippleCovered && ripplePalette) scheduleRipplePaint(); // release hidden canvas buffers
    return;
  }
  if (!rippleClock) {
    rippleClock = setInterval(() => {
      if (rippleResize || !ripplePalette) return;
      const scale = Math.min(1.5, devicePixelRatio || 1);
      paintRippleBase(rippleCanvas.clientWidth, rippleCanvas.clientHeight, scale, ripplePalette, Math.floor(performance.now() / 650));
      scheduleRipplePaint();
    }, 650);
  }
  scheduleRipplePaint();
}
new MutationObserver(syncRippleClock).observe(document.documentElement, {
  attributes: true, attributeFilter: ["data-design", "data-mode", "data-animations"],
});
new MutationObserver(records => {
  if (records.some(record => record.target.tagName === 'DIALOG')) syncRippleClock();
}).observe(document.body, {subtree:true, attributes:true, attributeFilter:["open"]});
document.addEventListener("visibilitychange", syncRippleClock);
document.addEventListener("focusin", () => { if (rippleCovered && !document.hidden && !document.querySelector('dialog:modal')) syncRippleClock(); });
reducedComposerMotion.addEventListener("change", syncRippleClock);

function addHomeRipple(x, y, press = false) {
  if (rippleResize || !rippleContext || !uiMotion.enabled() || !rippleCanvas.clientWidth) return;
  const now = performance.now();
  const distance = lastRipplePoint ? Math.hypot(x - lastRipplePoint.x, y - lastRipplePoint.y) : 0;
  const speed = 1000 * distance / Math.max(4, now - lastRippleTime);
  lastRippleTime = now;
  lastRipplePoint = { x, y };
  rippleLight = lastRipplePoint;
  scheduleRipplePaint();
  if (!press) {
    rippleDistance = speed >= 220 ? rippleDistance + distance : rippleDistance * .8;
    if (rippleDistance < 42) return;
    rippleDistance %= 42;
  }
  if (rippleWaves.length >= 7) rippleWaves.shift();
  rippleWaves.push({ x, y, start: now, duration: press ? 970 : 540, reach: press ? 235 : 110, strength: press ? .44 : Math.min(.25, .10 + speed / 10000) });
}

companionConversation.addEventListener("pointermove", (event) => {
  if (!uiMotion.enabled() || !companionConversation.querySelector(".home-idle")) return;
  ripplePointer = { x: event.clientX, y: event.clientY };
  if (rippleFrame) return;
  rippleFrame = requestAnimationFrame(() => {
    rippleFrame = 0;
    const bounds = companionConversation.getBoundingClientRect();
    const composerBounds = companionComposer.getBoundingClientRect();
    const { x, y } = ripplePointer;
    addHomeRipple(x - bounds.left, y - bounds.top);
    const reflection = Math.max(0, Math.min(1, (x - composerBounds.left) / composerBounds.width));
    const overComposer = x >= composerBounds.left && x <= composerBounds.right
      && y >= composerBounds.top - 22 && y <= composerBounds.bottom;
    if (overComposer) companionComposer.style.setProperty("--composer-pointer-x", `${reflection * 100}%`);
    companionComposer.classList.toggle("reflection-active", overComposer);
  });
});
companionConversation.addEventListener("pointerdown", (event) => {
  if (event.button !== 0 || !event.isPrimary) return;
  const bounds = companionConversation.getBoundingClientRect();
  addHomeRipple(event.clientX - bounds.left, event.clientY - bounds.top, true);
});
companionConversation.addEventListener("pointerleave", () => {
  cancelAnimationFrame(rippleFrame);
  rippleFrame = 0;
  lastRipplePoint = null;
  rippleDistance = 0;
  rippleLight = null;
  scheduleRipplePaint();
  companionComposer.classList.remove("reflection-active");
});

// Первые задачи для новичка: один клик, без права менять файлы.
const starterTasks = [
  [tr("Расскажи, что в этой папке"), tr("Расскажи простыми словами, что лежит в этой папке: что это за проект, из чего он состоит и как его запустить. Файлы не меняй.")],
  [tr("Найди, что исправить"), tr("Посмотри проект и назови три места, которые важнее всего исправить. Объясни почему. Файлы не меняй.")],
  [tr("Предложи первую задачу"), tr("Предложи три небольшие задачи, с которых удобно начать работу над этим проектом. Файлы не меняй.")]
];
// Кто уже работал в Mecode, тому подсказки не нужны.
function showsStarters(room, all) {
  return !room?.workflow && !room?.last_activity && all.filter(item => item.last_activity && !item.workflow).length < 3;
}
function starterAgent(room) {
  const enabled = id => providerInfo.get(id)?.enabled && !disabledAgentMap[id];
  return [room ? room.default_target : homeTarget, composerAgent, ...messageAgents].find(id => messageAgents.includes(id) && enabled(id));
}
function renderStarters(room) {
  const box = $("starters"), agent = starterAgent(room);
  const folder = room?.workspace || newChatWorkspace || defaultWorkspace;
  box.hidden = !connected || !agent || !folder || Boolean(draft.value.trim()) || Boolean(activeId && history.get(activeId)?.size)
    || Boolean(pendingFiles.get(activeId)?.length) || !showsStarters(room, [...rooms.values()]);
  const list = $("starter-list");
  if (!box.hidden && !list.children.length) for (const [label, task] of starterTasks) {
    const button = node("button", "", label);
    button.type = "button";
    button.addEventListener("click", () => void runStarter(task));
    list.append(button);
  }
  for (const button of list.children) button.disabled = creatingRoom || sending.has(activeId);
}
async function runStarter(text) {
  const agent = starterAgent(rooms.get(activeId));
  const id = activeId || await createQuickChat(newChatWorkspace || defaultWorkspace, null, { fromComposer: true });
  if (!id || !agent) return;
  sending.add(id);
  renderControls();
  try {
    if (rooms.get(id)?.default_target !== agent) {
      sending.delete(id);
      if (!await changeComposerTarget(agent, id)) return;
      sending.add(id);
    }
    await request(roomPath(id, "/messages"), "POST", { text, read_only: true });
  } catch (error) { showChatError(id, error); }
  finally {
    sending.delete(id);
    renderControls();
  }
}
