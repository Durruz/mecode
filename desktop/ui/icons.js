"use strict";
// Общие значки: сетка 24×24, рисунок по центру, одна толщина линии. Символы шрифта на их месте
// прыгают по высоте и на каждом компьютере выглядят по-своему.
const iconPaths = {
  close: "M6 6l12 12M18 6 6 18",
  plus: "M12 5v14M5 12h14",
  left: "M19 12H5M11 6l-6 6 6 6",
  right: "M5 12h14M13 6l6 6-6 6",
  up: "M12 19V5M6 11l6-6 6 6",
  down: "M12 5v14M6 13l6 6 6-6",
  chevron: "M6.5 9.25 12 14.75l5.5-5.5",
  chevronUp: "M6.5 14.75 12 9.25l5.5 5.5",
  back: "M14.75 6.5 9.25 12l5.5 5.5",
  reload: "M19 12a7 7 0 1 1-2-4.9M19.2 4.3v4.2H15",
  open: "M7 17 17 7M8.5 7H17v8.5",
  check: "M5 12.3l4.7 4.7L19 7.3",
  expand: "M5 9.5V5h4.5M14.5 5H19v4.5M19 14.5V19h-4.5M9.5 19H5v-4.5",
  swap: "M8.5 19V5M5 8.5 8.5 5 12 8.5M15.5 5v14M12 15.5l3.5 3.5 3.5-3.5",
  terminal: "M5 7l5 5-5 5M12.5 17H19",
  bolt: "M13.5 2 4 14h6.5L9 22l11-13h-8z",
  filter: "M4.5 7h15M7.5 12h9M10 17h4",
  tune: "M4 8h5m5 0h6M4 16h9m5 0h2M14 8a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0M18 16a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0",
  folder: "M4 18.5v-13h6l2.5 2.5H20v10.5z",
  search: "M17 10.5a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0M15.300 15.300 20 20",
  copy: "M9 9h10.5v10.5H9zM15 5.5v-1H4.5V15h1",
  star: "M12 4.3l2.4 4.9 5.4.8-3.9 3.8.9 5.4-4.8-2.6-4.8 2.6.9-5.4L4.2 10l5.4-.8z",
  starred: "M12 4.3l2.4 4.9 5.4.8-3.9 3.8.9 5.4-4.8-2.6-4.8 2.6.9-5.4L4.2 10l5.4-.8z",
  stop: "M8.5 7h7A1.5 1.5 0 0 1 17 8.5v7a1.5 1.5 0 0 1-1.5 1.5h-7A1.5 1.5 0 0 1 7 15.5v-7A1.5 1.5 0 0 1 8.5 7z",
  more: "M5.5 12h.01M12 12h.01M18.5 12h.01",
  code: "M8.500 7 3.500 12l5 5M15.500 7l5 5-5 5",
  grip: "M9 6.5h.01M15 6.5h.01M9 12h.01M15 12h.01M9 17.5h.01M15 17.5h.01"
};
const iconFilled = new Set(["starred", "stop"]);
const iconDots = new Set(["more", "grip"]);
function icon(name, size = 16) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  const values = { viewBox: "0 0 24 24", width: size, height: size, "aria-hidden": "true", class: "glyph glyph-" + name,
    fill: iconFilled.has(name) ? "currentColor" : "none", stroke: "currentColor",
    "stroke-width": iconDots.has(name) ? 2.8 : 1.8, "stroke-linecap": "round", "stroke-linejoin": "round" };
  for (const [key, value] of Object.entries(values)) svg.setAttribute(key, value);
  const path = document.createElementNS(svg.namespaceURI, "path");
  path.setAttribute("d", iconPaths[name]);
  svg.append(path);
  return svg;
}

const labelIcons = { "×": "close", "✕": "close", "+": "plus", "＋": "plus", "←": "left", "‹": "back", "→": "right", "↑": "up", "↓": "down",
  "↻": "reload", "■": "stop", "···": "more", "☆": "star", "★": "starred", "⛶": "expand", "⠿": "grip", "⇅": "swap", "↗": "open",
  ">_": "terminal", "⌄": "chevron", "⌃": "chevronUp", "≡": "filter", "⚙": "tune", "▤": "folder", "⧉": "copy", "✓": "check", "⌕": "search" };
// Подпись кнопки: символ-значок в начале, в конце или вместо текста становится рисунком.
function setLabel(element, value) {
  const text = String(value), whole = text.trim();
  if (Object.hasOwn(labelIcons, whole)) {
    element.classList.add("icon-only");
    element.replaceChildren(icon(labelIcons[whole]));
    return element;
  }
  element.classList.remove("icon-only");
  const lead = /^([×✕+＋←→↑↓↻↗✓])\s+(?=\S)/u.exec(text), tail = !lead && /\s+([→↗↓])$/u.exec(text);
  if (lead) element.replaceChildren(icon(labelIcons[lead[1]], 15), text.slice(lead[0].length));
  else if (tail) element.replaceChildren(text.slice(0, tail.index), icon(labelIcons[tail[1]], 15));
  else element.textContent = text;
  element.classList.toggle("icon-label", Boolean(lead || tail));
  return element;
}
// Кнопка закрытия одинакова во всех окнах.
function closeButton(action, label = tr("Закрыть")) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "icon-button dialog-close";
  button.title = label;
  button.setAttribute("aria-label", label);
  button.addEventListener("click", action);
  return setLabel(button, "×");
}
