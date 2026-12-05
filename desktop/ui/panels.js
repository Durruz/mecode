// Перетаскивание границ боковых панелей: ширина хранится в localStorage.
(() => {
  const shell = document.querySelector(".shell");
  if (!shell) return;
  const KEY = "mecode.panelWidths";
  const limits = {
    sidebar: { min: 180, max: 480, prop: "--sidebar-user" },
    inspector: { min: 260, max: 900, prop: "--inspector-user" },
  };
  let saved = {};
  try { saved = JSON.parse(localStorage.getItem(KEY)) || {}; } catch { /* нет доступа */ }

  const clamp = (name, value) => {
    const { min, max } = limits[name];
    return Math.round(Math.min(Math.max(value, min), max));
  };
  const clampResize = (name, value) => {
    const other = name === "sidebar" ? "inspector" : "sidebar";
    const chatMin = parseFloat(getComputedStyle(shell).getPropertyValue("--chat-min-width"));
    const available = shell.clientWidth - chatMin - current(other);
    return Math.min(clamp(name, value), Math.floor(available));
  };
  const apply = (name, value) => shell.style.setProperty(limits[name].prop, `${value}px`);
  const persist = () => {
    try { localStorage.setItem(KEY, JSON.stringify(saved)); } catch { /* не страшно */ }
  };
  for (const name of Object.keys(limits)) if (saved[name]) apply(name, clamp(name, saved[name]));

  function current(name) {
    const el = document.getElementById(name);
    return el.getBoundingClientRect().width;
  }

  for (const handle of document.querySelectorAll(".panel-resizer")) {
    const name = handle.dataset.panel;
    handle.addEventListener("pointerdown", (event) => {
      event.preventDefault();
      handle.setPointerCapture(event.pointerId);
      const startX = event.clientX;
      const startWidth = current(name);
      const sign = name === "sidebar" ? 1 : -1;
      shell.classList.remove("panels-ready", "inspector-wide");
      shell.classList.add("is-resizing");
      const move = (e) => {
        const width = clampResize(name, startWidth + sign * (e.clientX - startX));
        saved[name] = width;
        apply(name, width);
      };
      const stop = () => {
        handle.removeEventListener("pointermove", move);
        handle.removeEventListener("pointerup", stop);
        handle.removeEventListener("pointercancel", stop);
        shell.classList.remove("is-resizing");
        shell.classList.add("panels-ready");
        persist();
      };
      handle.addEventListener("pointermove", move);
      handle.addEventListener("pointerup", stop);
      handle.addEventListener("pointercancel", stop);
    });
    handle.addEventListener("dblclick", () => {
      delete saved[name];
      shell.style.removeProperty(limits[name].prop);
      persist();
    });
    handle.addEventListener("keydown", (event) => {
      const step = event.key === "ArrowLeft" ? -16 : event.key === "ArrowRight" ? 16 : 0;
      if (!step) return;
      event.preventDefault();
      const startWidth = current(name);
      if (name === "inspector") shell.classList.remove("inspector-wide");
      const width = clampResize(name, startWidth + (name === "sidebar" ? step : -step));
      saved[name] = width;
      apply(name, width);
      persist();
    });
  }
})();
