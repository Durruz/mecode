// Перетаскивание границ боковых панелей. Предпочтительная ширина хранится в
// localStorage (и может приходить из ui-config через --*-user), а эффективная
// ширина всегда ограничена общим правилом: центр чата не уже CENTER_MIN.
(() => {
  const shell = document.querySelector(".shell");
  if (!shell) return;
  const KEY = "mecode.panelWidths";
  const CENTER_MIN = 420;
  const limits = {
    sidebar: { min: 180, max: 480, def: 244, user: "--sidebar-user", eff: "--sidebar-width" },
    inspector: { min: 260, max: 900, def: 320, user: "--inspector-user", eff: "--inspector-width" },
  };
  let saved = {};
  try { saved = JSON.parse(localStorage.getItem(KEY)) || {}; } catch { /* нет доступа */ }

  const style = shell.style;
  let dragging = false;
  const px = (value) => {
    const number = parseFloat(value);
    return Number.isFinite(number) ? number : null;
  };
  // Ниже этих ширин панели уже живут в overlay-режиме из styles.css.
  const overlay = (name) => shell.classList.contains(`effective-${name}-drawer`) || (name === "sidebar" && shell.classList.contains("split-navigation")) || window.matchMedia(name === "sidebar" ? "(max-width: 650px)" : "(max-width: 940px)").matches;
  const hidden = (name) => shell.classList.contains(`hide-${name}`);
  const inGrid = (name) => !overlay(name) && !hidden(name);
  const preference = (name) => {
    const user = px(getComputedStyle(shell).getPropertyValue(limits[name].user));
    return Math.max(limits[name].min, Math.min(limits[name].max, user ?? limits[name].def));
  };
  // Развёрнутая панель контекста задаёт желаемую ширину сама, но подчиняется тому же пределу.
  const preferred = (name) => {
    if (name === "inspector" && shell.classList.contains("inspector-wide")) return Math.min(window.innerWidth * 0.48, 640);
    if(name==='inspector' && document.documentElement.dataset.design==='studio' && !px(getComputedStyle(shell).getPropertyValue('--inspector-user'))) return Math.min(640,Math.round(shell.clientWidth*.41));
    return preference(name);
  };

  // Эффективные ширины: если предпочтения не оставляют центру CENTER_MIN,
  // обе панели ужимаются пропорционально своему запасу над минимумом.
  function effective() {
    const room = Math.max(0, shell.clientWidth - CENTER_MIN);
    let sidebar = inGrid("sidebar") ? preferred("sidebar") : 0;
    let inspector = inGrid("inspector") ? preferred("inspector") : 0;
    if (sidebar + inspector > room) {
      const over = sidebar + inspector - room;
      const flexSidebar = Math.max(0, sidebar - limits.sidebar.min);
      const flexInspector = Math.max(0, inspector - limits.inspector.min);
      const flex = flexSidebar + flexInspector;
      if (flex > 0) {
        const take = Math.min(over, flex);
        sidebar -= take * flexSidebar / flex;
        inspector -= take * flexInspector / flex;
      }
    }
    return { sidebar: Math.round(sidebar), inspector: Math.round(inspector) };
  }

  const feedViewport = document.getElementById("feed-scroll");
  const centered = shell.querySelectorAll(".composer-area, #feed-scroll, .conversation-header");
  function render(shift = false) {
    const widths = effective();
    const before = name => px(style.getPropertyValue(limits[name].eff)) ?? 0;
    const left = before("sidebar"), right = before("inspector");
    const moved = widths.sidebar !== left || widths.inspector !== right;
    const anchorBottom = moved && feedViewport && feedViewport.clientHeight > 0
      && feedViewport.scrollHeight - feedViewport.scrollTop - feedViewport.clientHeight <= 2;
    const animate = moved && shift === true && shell.classList.contains("panels-ready") && uiMotion.enabled();
    for (const name of Object.keys(limits)) {
      const key = limits[name].eff;
      const value = widths[name];
      const previous = before(name);
      if (!value && previous && !overlay(name)) {
        document.getElementById(name).style.setProperty("--rest-width", `${previous}px`);
      }
      if (Math.round(px(style.getPropertyValue(key)) ?? -1) !== value) style.setProperty(key, `${value}px`);
    }
    if (animate) {
      // Slide the reading column, not the full backdrop. Never scale the glyphs.
      const offset = (left - widths.sidebar - right + widths.inspector) / 2;
      for (const element of centered) uiMotion.shift(element, offset);
      if (right && widths.inspector && widths.inspector !== right) {
        uiMotion.shift(document.getElementById("inspector"), widths.inspector - right);
      }
    }
    if (anchorBottom) feedViewport.scrollTop = feedViewport.scrollHeight;
  }

  // Ширина из CSS-переменной, а не из анимированного rect: при клавиатурном
  // ресайзе соседние шаги не должны отставать на время перехода.
  function widthOf(name) {
    const value = px(getComputedStyle(shell).getPropertyValue(limits[name].eff));
    return Math.round(value ?? (document.getElementById(name)?.getBoundingClientRect().width || preference(name)));
  }

  function otherWidth(name) {
    const other = name === "sidebar" ? "inspector" : "sidebar";
    return inGrid(other) ? widthOf(other) : 0;
  }

  // Предел перетаскивания: доступное место минус текущая ширина второй панели,
  // поэтому вторая панель не двигается, когда первая упирается в предел.
  function limited(name, value) {
    const free = Math.max(0, shell.clientWidth - CENTER_MIN - otherWidth(name));
    const max = Math.max(limits[name].min, Math.min(limits[name].max, free));
    return Math.round(Math.min(Math.max(value, limits[name].min), max));
  }

  function current(name) {
    return widthOf(name);
  }

  const userSignature = () => [px(style.getPropertyValue("--sidebar-user")), px(style.getPropertyValue("--inspector-user"))].join("|");
  // Восстанавливаем сохранённые предпочтения; эффективную ширину посчитает render().
  for (const name of Object.keys(limits)) {
    const value = Number(saved[name]);
    if (!Number.isFinite(value) || value <= 0) continue;
    const clamped = Math.max(limits[name].min, Math.min(limits[name].max, value));
    style.setProperty(limits[name].user, `${Math.round(clamped)}px`);
  }
  let lastUsers = userSignature();

  // Ширина меняется только у той панели, которую тянут: соседняя остаётся на месте.
  // В localStorage кладём желаемую ширину, а на экран — доступную в этом окне:
  // так широкое окно вернёт предпочтение, а вторая панель не сдвинется.
  function apply(name, value) {
    const desired = Math.round(Math.max(limits[name].min, Math.min(limits[name].max, value)));
    saved[name] = desired;
    style.setProperty(limits[name].user, `${desired}px`);
    style.setProperty(limits[name].eff, `${limited(name, desired)}px`);
    lastUsers = userSignature();
  }

  const persist = () => {
    try { localStorage.setItem(KEY, JSON.stringify(saved)); } catch { /* не страшно */ }
  };

  render();

  for (const handle of document.querySelectorAll(".panel-resizer")) {
    const name = handle.dataset.panel;
    handle.addEventListener("pointerdown", (event) => {
      event.preventDefault();
      handle.setPointerCapture(event.pointerId);
      const startX = event.clientX;
      const startWidth = current(name);
      const flip=document.documentElement.dataset.swap==="yes"&&innerWidth>=1200&&!overlay("sidebar")&&!overlay("inspector");
      const sign = (name === "sidebar" ? 1 : -1)*(flip?-1:1);
      dragging = true;
      shell.classList.remove("panels-ready", "inspector-wide");
      shell.classList.add("is-resizing");
      let frame = 0, pendingWidth;
      const flush = () => {
        frame = 0;
        apply(name, pendingWidth);
      };
      const move = (e) => {
        pendingWidth = startWidth + sign * (e.clientX - startX);
        if (!frame) frame = requestAnimationFrame(flush);
      };
      const stop = () => {
        if (frame) { cancelAnimationFrame(frame); flush(); }
        handle.removeEventListener("lostpointercapture", stop);
        handle.removeEventListener("pointermove", move);
        handle.removeEventListener("pointerup", stop);
        handle.removeEventListener("pointercancel", stop);
        dragging = false;
        lastUsers = userSignature();
        shell.classList.remove("is-resizing");
        shell.classList.add("panels-ready");
        lastClass = shell.className;
        persist();
      };
      handle.addEventListener("pointermove", move);
      handle.addEventListener("pointerup", stop);
      handle.addEventListener("pointercancel", stop);
      handle.addEventListener("lostpointercapture", stop);
    });
    handle.addEventListener("dblclick", () => {
      delete saved[name];
      style.removeProperty(limits[name].user);
      persist();
      lastUsers = userSignature();
      render();
    });
    handle.addEventListener("keydown", (event) => {
      const step = event.key === "ArrowLeft" ? -16 : event.key === "ArrowRight" ? 16 : 0;
      if (!step) return;
      event.preventDefault();
      const startWidth = current(name);
      if (name === "inspector") shell.classList.remove("inspector-wide");
      const flip=document.documentElement.dataset.swap==="yes"&&innerWidth>=1200&&!overlay("sidebar")&&!overlay("inspector");
      apply(name, startWidth + (name === "sidebar" ? step : -step)*(flip?-1:1));
      persist();
    });
  }

  window.addEventListener("resize", () => render());
  new ResizeObserver(() => { if (!dragging) render(); }).observe(shell);
  // Ширины приходят и из localStorage, и из ui-config/настроек (--*-user),
  // и меняются при скрытии/показе панелей: пересчитываем эффективные значения.
  // Собственные классы перетаскивания уже отражены в ширинах — их не пересчитываем.
  let lastClass = shell.className;
  new MutationObserver(() => {
    if (dragging || shell.className === lastClass) return;
    lastClass = shell.className;
    lastUsers = userSignature();
    render(true);
  }).observe(shell, { attributes: true, attributeFilter: ["class"] });
  new MutationObserver(() => {
    if (dragging) return;
    const signature = userSignature();
    if (signature !== lastUsers) {
      lastUsers = signature;
      render();
    }
  }).observe(shell, { attributes: true, attributeFilter: ["style"] });
})();
