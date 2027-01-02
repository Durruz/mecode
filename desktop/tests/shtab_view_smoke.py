"""Проверка вида «Штаба» в Chromium: свой локальный сервер со строгой CSP и без сети.

python desktop/tests/shtab_view_smoke.py

Сервер отдаёт desktop/ui и страницу, которая подключает shtab.css, shtab-rooms.js, shtab-live.js и shtab.js
так же, как shtab.html, после чего зовёт window.mountShtab(root, {...}).render(снимок).
Проверяются 0, 1, 5, 7 и 18 чатов, длинные имена, ширины 390 (телефон), 860 и 1440, масштаб 125 %,
день и ночь, клавиатура, видимый фокус, reduced motion и setVisible(false). Живая сцена: подписи не налезают и не
обрезаны ни на одном кадре, картинки загрузились, такт стоит в скрытом окне, листание комнат переживает снимок.
"""
from datetime import datetime, timedelta, timezone
import os
import http.server
import socketserver
import threading
from pathlib import Path
from playwright.sync_api import sync_playwright

UI = Path(__file__).resolve().parents[1] / "ui"
NOW = datetime(2026, 12, 31, 12, 0, tzinfo=timezone.utc)
CSP = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; connect-src 'self'; frame-src 'none'; object-src 'none'; base-uri 'none'"
PAGE = """<!doctype html>
<html lang="ru">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Mecode · Штаб · проверка вида</title>
  <link rel="stylesheet" href="clay.css">
  <link rel="stylesheet" href="shtab.css">
  <link rel="stylesheet" href="__smoke.css">
  <script src="__smoke.js" defer></script>
  <script src="shtab-rooms.js" defer></script>
  <script src="shtab-live.js" defer></script>
  <script src="shtab-route.js" defer></script>
  <script src="shtab-find.js" defer></script>
  <script src="shtab-talk.js" defer></script>
  <script src="shtab.js" defer></script>
</head>
<body class="shtab-window">
  <main id="shtab-panel" aria-label="Штаб"></main>
</body>
</html>"""
SMOKE_JS = """"use strict";
window.__csp = [];
window.__errors = [];
window.__calls = [];
window.addEventListener("error", event => window.__errors.push(String(event.message || event.error || event)));
document.addEventListener("securitypolicyviolation", event => window.__csp.push(event.violatedDirective + " " + event.blockedURI));
window.__mount = function (config) {
  const root = document.getElementById("shtab-panel");
  window.__csp.length = 0;
  window.__errors.length = 0;
  window.__calls.length = 0;
  const record = name => (...args) => { window.__calls.push([name, ...args]); };
  const view = window.mountShtab(root, {
    mode: config.mode || "main",
    save: record("save"), reply: record("reply"), openRoom: record("openRoom"), openCloud: record("openCloud"),
    detach: record("detach"), attach: record("attach"), close: record("close"),
    now: () => Date.UTC(2026, 11, 31, 12, 0, 0)
  });
  window.__view = view;
  view.render(config.snapshot);
  if (config.mode !== "phone") {
    if (root.dataset.section !== "day" || !root.querySelector(".shtab-stage-host").hidden) throw new Error("Штаб открывается с Моего дня");
    root.querySelector('[data-shtab-key="view-rooms"]').click();
  }
  return true;
};"""
SMOKE_CSS = "html, body { height: 100%; margin: 0; overflow: hidden; }"


class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, directory=str(UI), **kwargs)

    def end_headers(self):
        self.send_header("Content-Security-Policy", CSP)
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def extra(self, body, kind):
        data = body.encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        path = self.path.split("?")[0]
        if path == "/shtab.html":
            return self.extra(PAGE, "text/html; charset=utf-8")
        if path == "/__smoke.js":
            return self.extra(SMOKE_JS, "text/javascript; charset=utf-8")
        if path == "/__smoke.css":
            return self.extra(SMOKE_CSS, "text/css; charset=utf-8")
        return super().do_GET()

    def log_message(self, *args):
        pass


class SceneServer(socketserver.ThreadingTCPServer):
    # Chromium loads all room layers at once. The default backlog of five
    # connections can reject requests before the handler gets to accept them.
    request_queue_size = 128


def serve():
    server = SceneServer(("127.0.0.1", 0), Handler)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, f"http://127.0.0.1:{server.server_address[1]}/shtab.html"


def iso(minutes):
    return (NOW - timedelta(minutes=minutes)).strftime("%Y-%m-%dT%H:%M:%SZ")


def make_snapshot(chats, long_names=False):
    """Снимок по docs/SHTAB.md: два облачных агента, чаты Mecode, задачи и события."""
    if chats == 0:
        statuses = []
    elif chats == 1:
        statuses = ["working"]
    elif chats in (5, 7):
        statuses = ["waiting", "working", "idle", "waiting", "working", "idle", "stale"][:chats]
    else:
        statuses = ["waiting"] * 4 + ["working"] * 4 + ["idle"] * 7 + ["stale"] * 2 + ["disconnected"]
    assert len(statuses) == chats
    agents = [
        {"id": "dot", "kind": "dot", "name": "Dot", "status": "disconnected", "room_id": None, "project": None,
         "line": None, "question": None, "error": None, "last_opened_at": iso(125), "updated_at": iso(125), "run_id": None},
        {"id": "duet", "kind": "duet", "name": "Claude Duet", "status": "disconnected", "room_id": None, "project": None,
         "line": None, "question": None, "error": None, "last_opened_at": None, "updated_at": None, "run_id": None},
    ]
    # Толпу проверяем на Dot: «Мой компьютер» показывает не чаты, а тех, кто работает.
    if chats:
        agents.pop(0)
    long_tail = " — очень длинное имя без пробелов " + "ж" * 48
    for i, status in enumerate(statuses):
        name = ("Чат " + str(i) + long_tail) if long_names else ("Чат " + str(i))
        project = ("Mecode" + ("-" + "п" * 40 if long_names and i == 0 else "")) if i % 2 == 0 else None
        line = ("Правлю комнаты и раскладку" + (" " + "р" * 60 if long_names else "")) if status == "working" else None
        question = ("Как продолжить сборку проекта?" + (" " + "в" * 50 if long_names else "")) if status == "waiting" else None
        agents.append({
            "id": "r" + str(i), "kind": "dot", "name": name, "status": status, "room_id": "r" + str(i),
            "project": project, "line": line, "question": question,
            "error": "Не удалось сохранить файл" if status == "stale" and i == len(statuses) - 1 else None,
            "last_opened_at": None, "updated_at": iso(i + 1), "run_id": "run-" + str(i) if status == "working" else None,
        })
    tasks = []
    events = []
    if chats:
        titles = ["Комнаты", "Телефон", "Проверка вида", "Ответ агенту", "Снимки"]
        for i, (status, title) in enumerate(zip(["queued", "working", "review", "waiting", "done"], titles)):
            tasks.append({"id": "task-" + str(i + 1), "title": title + (" " + "з" * 60 if long_names else ""),
                          "status": status, "agent_id": "r" + str(i % chats), "updated_at": iso(i + 2)})
        for i in range(3):
            events.append({"id": "e" + str(i + 1), "agent_id": "r" + str(i % chats),
                           "text": "Событие " + str(i + 1) + (" " + "с" * 70 if long_names else ""), "at": iso(i + 1)})
    return {"version": 1, "revision": 3, "agents": agents, "tasks": tasks, "events": events}

MEASURE = """() => {
  const panel = document.getElementById("shtab-panel");
  const overlaps = [];
  const clipped = [];
  const chars = [];
  const scene = panel.querySelector(".shtab-scene").getBoundingClientRect();
  const slides = Boolean(panel.querySelector(".shtab-rooms--carousel"));
  const current = [...panel.querySelectorAll(".shtab-carousel-btn")].findIndex(el => el.hasAttribute("aria-current"));
  // Подписи всех видимых комнат вместе с табличками комнат: ни одна не ложится на другую и не выходит за сцену.
  const labels = [], bodies = [];
  let folded = 0, silent = 0;
  [...panel.querySelectorAll(".shtab-room")].forEach((room, index) => {
    const shown = !room.classList.contains("shtab-room--away") && (!slides || index === current);
    const art = room.querySelector(".shtab-room-art").getBoundingClientRect();
    for (const el of room.querySelectorAll(".shtab-char")) {
      const r = el.getBoundingClientRect(), x = r.x + r.width / 2, y = r.y + r.height * 0.75;
      chars.push({id: el.dataset.agentId, status: el.dataset.status, room: room.dataset.room});
      if (shown) {
        // Границы непрозрачных пикселей WebP в системе координат спрайта.
        // Позу и поворот берём из браузера, независимо от расчёта места в сцене.
        const side = el.classList.contains("shtab-char--side"), kind = el.dataset.kind;
        const half = kind === "duet" ? .395 : side ? .345 : kind === "dot" ? .315 : .30;
        const top = kind === "chat" ? (side ? .305 : .312) : kind === "dot" ? (side ? .125 : .15) : side ? .234 : .275;
        const bottom = side ? (kind === "duet" ? .906 : .879) : .83;
        const style = getComputedStyle(el.querySelector(".shtab-char-art"));
        const pose = new DOMMatrixReadOnly(style.transform === "none" ? undefined : style.transform);
        const scale = parseFloat(style.scale) || 1;
        const corners = [-half, half].flatMap(dx => [top, bottom].map(dy =>
          pose.transformPoint({x: dx * r.width, y: (dy - .81) * r.height})));
        const xs = corners.map(p => x + p.x * scale), ys = corners.map(p => r.y + r.height * .81 + p.y * scale);
        bodies.push([el.dataset.agentId, {x: Math.min(...xs), right: Math.max(...xs), y: Math.min(...ys), bottom: Math.max(...ys)}]);
      }
      if (r.width <= 0 || x < art.x || x > art.right || y < art.y || y > art.bottom) overlaps.push(["вне комнаты", el.dataset.agentId]);
    }
    if (!shown) return;
    for (const label of room.querySelectorAll(".shtab-label")) {
      let seen = 0;
      for (const el of label.querySelectorAll(".shtab-char-tag, .shtab-char-bubble")) {
        if (getComputedStyle(el).visibility === "hidden" || !el.textContent) { folded++; continue; }
        if (el.classList.contains("shtab-char-tag")) seen++;
        if (el.scrollWidth > el.clientWidth + 1 || el.scrollHeight > el.clientHeight + 1) clipped.push([room.dataset.room, el.textContent]);
        labels.push([el.textContent, el.getBoundingClientRect()]);
      }
      if (seen !== 1) silent++;
    }
    const plate = room.querySelector(".shtab-room-open");
    if (!plate.hidden) { labels.push([plate.textContent, plate.getBoundingClientRect()]); if (plate.scrollWidth > plate.clientWidth + 1) clipped.push(["табличка", plate.textContent]); }
  });
  labels.forEach(([text, a], i) => {
    if (a.x < scene.x - 0.5 || a.right > scene.right + 0.5 || a.y < scene.y - 0.5 || a.bottom > scene.bottom + 0.5) overlaps.push(["за краем сцены", text]);
    for (const [other, b] of [...labels.slice(i + 1), ...bodies]) if (a.x < b.right - 1 && b.x < a.right - 1 && a.y < b.bottom - 1 && b.y < a.bottom - 1) overlaps.push([text, other]);
  });
  const lost = [...panel.querySelectorAll(".shtab-scene img")].filter(img => img.complete && !img.naturalWidth).map(img => img.getAttribute("src"));
  const flock = [...panel.querySelectorAll(".shtab-section, .shtab-group, .shtab-scene")]
    // Вблизи комната больше сцены: та её обрезает (clip) и прокрутить себя не даёт.
    .filter(el => el.scrollWidth - el.clientWidth > 1 && !(getComputedStyle(el).overflowX === "clip" && el.scrollLeft === 0))
    .map(el => (typeof el.className === "string" ? el.className : el.tagName) + " " + el.scrollWidth + ">" + el.clientWidth);
  const nav = panel.querySelector(".shtab-phone-nav");
  const pc = panel.querySelector('.shtab-room[data-room="pc"]'), crowd = panel.querySelector('.shtab-room[data-room="dot"]');
  const badge = crowd ? crowd.querySelector(".shtab-overflow-badge, .shtab-overflow-summary") : null;
  return {
    csp: window.__csp.slice(), errors: window.__errors.slice(),
    docOverflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
    panelOverflow: panel.scrollWidth - panel.clientWidth,
    scrollOverflow: (() => { const s = panel.querySelector(".shtab-scroll"); return s ? s.scrollWidth - s.clientWidth : 0; })(),
    roomOverflow: flock, overlaps, clipped, chars, folded, silent, lost,
    badge: badge ? badge.textContent : "", pcText: pc ? pc.textContent : "",
    theme: panel.dataset.theme, mode: panel.dataset.mode,
    display: getComputedStyle(panel).overflow,
    nav: nav && !nav.hidden ? {visible: nav.getBoundingClientRect().height > 0, over: nav.scrollWidth - nav.clientWidth} : null,
    tabs: panel.querySelectorAll(".shtab-tab").length,
    sections: panel.querySelectorAll(".shtab-section").length,
    phoneButtons: panel.querySelectorAll(".shtab-phone-btn").length
  };
}"""


def measure(page):
    return page.evaluate(MEASURE)


def outline_of_active(page):
    return page.evaluate("""() => {
      const el = document.activeElement;
      if (!el) return null;
      const cs = getComputedStyle(el);
      return {tag: el.tagName, key: el.getAttribute("data-shtab-key"), cls: String(el.className || ""),
        style: cs.outlineStyle, width: parseFloat(cs.outlineWidth) || 0, color: cs.outlineColor,
        focusVisible: el.matches(":focus-visible"), inCard: Boolean(el.closest(".shtab-card"))};
    }""")


def assert_focus_visible(info, where):
    assert info, where
    assert info["style"] == "solid" and info["width"] >= 2, (where, info)
    assert info["color"] not in ("rgba(0, 0, 0, 0)", "transparent"), (where, info)
    assert info["focusVisible"], where


def check_measure(info, label, chats):
    assert not info["csp"], (label, "нарушения CSP", info["csp"])
    assert not info["errors"], (label, "ошибки страницы", info["errors"])
    assert info["docOverflow"] <= 0 and info["panelOverflow"] <= 0 and info["scrollOverflow"] <= 0, (label, info["docOverflow"], info["panelOverflow"], info["scrollOverflow"])
    assert not info["roomOverflow"], (label, info["roomOverflow"])
    assert not info["overlaps"], (label, info["overlaps"])
    assert not info["clipped"], (label, "обрезаны подписи", info["clipped"])
    assert not info["silent"], (label, "у персонажа нет имени или их два", info["silent"])
    assert not info["lost"], (label, "картинки не загрузились", info["lost"])
    assert info["display"] == "hidden", (label, "оформление shtab.css не применилось", info["display"])
    pc = [c for c in info["chars"] if c["room"] == "dot"]
    if chats == 0:
        assert not [c for c in info["chars"] if c["room"] == "pc"] and "Пока нет чатов" in info["pcText"], label
    elif chats <= 15:
        assert len(pc) == chats and not info["badge"], (label, len(pc), info["badge"])
    else:
        assert len(pc) == 15, (label, len(pc))
        assert "+" + str(chats - 15) + " ещё" == info["badge"], (label, info["badge"])
        assert all(c["status"] in ("waiting", "working", "idle") for c in pc), (label, [c["status"] for c in pc])


def check_matrix(page, mode, widths, chats_list):
    page.evaluate("s => window.__view.render(s)", make_snapshot(0))
    current = "night"
    for width, height, note in widths:
        page.set_viewport_size({"width": width, "height": height})
        for theme in ("night", "day"):
            if current != theme:
                page.locator('[data-shtab-key="theme"]').click()
                page.wait_for_timeout(20)
                assert page.locator("#shtab-panel").get_attribute("data-theme") == theme
                current = theme
            for chats in chats_list:
                for long_names in ((False, True) if chats in (7, 18) else (False,)):
                    snap = make_snapshot(chats, long_names)
                    page.evaluate("s => window.__view.render(s)", snap)
                    page.wait_for_timeout(180)
                    page.wait_for_function(
                        "() => [...document.querySelectorAll('.shtab-scene img')].every(img => img.complete)",
                        timeout=5000)
                    info = measure(page)
                    label = f"{note} {width}x{height} {mode} {theme} {chats} чатов" + (" длинные имена" if long_names else "")
                    assert info["theme"] == theme and info["mode"] == mode, label
                    check_measure(info, label, chats)
                    if chats == 18:
                        waiting_working = {a["id"] for a in snap["agents"] if a["kind"] == "dot" and a["status"] in ("waiting", "working")}
                        visible = {c["id"] for c in info["chars"] if c["room"] == "dot"}
                        assert waiting_working <= visible, (label, "ждущие и работающие скрыты", waiting_working - visible)
                    if mode == "phone":
                        assert info["tabs"] == 0 and info["phoneButtons"] == 10 and info["sections"] == 0, (label, info["tabs"], info["phoneButtons"], info["sections"])
                        assert info["nav"] and info["nav"]["visible"] and info["nav"]["over"] <= 1, (label, info["nav"])
                    print(f"ok  {label}", flush=True)


def check_keyboard(page):
    page.set_viewport_size({"width": 1440, "height": 900})
    page.evaluate("s => window.__view.render(s)", make_snapshot(7))
    page.locator('[data-shtab-key="view-rooms"]').click()
    page.evaluate("document.body.focus()")
    seen = []
    for _ in range(45):
        page.keyboard.press("Tab")
        info = outline_of_active(page)
        if info["tag"] == "BODY":
            continue
        assert_focus_visible(info, "обход по Tab")
        seen.append(info["key"])
    assert "theme" in seen and any((key or "").startswith("room-open-") for key in seen) and any((key or "").startswith("char-") for key in seen), seen
    print("ok  видимый фокус и порядок обхода по Tab", flush=True)

    page.locator('[data-shtab-key="room-open-dot"]').focus()
    page.keyboard.press("Enter")
    page.wait_for_timeout(30)
    assert page.locator(".shtab-room--full").count() == 1, "комната не приблизилась"
    info = outline_of_active(page)
    assert info["key"] == "room-back", info
    assert_focus_visible(info, "кнопка «Весь штаб»")
    page.keyboard.press("Tab")
    info = outline_of_active(page)
    assert (info["key"] or "").startswith("char-") and "shtab-char" in info["cls"], info
    opened_key = info["key"]
    assert_focus_visible(info, "персонаж")
    page.keyboard.press("Enter")
    page.wait_for_timeout(30)
    assert page.locator(".shtab-modal").get_attribute("hidden") is None, "карточка не открылась"
    info = outline_of_active(page)
    assert info["key"] == "card-action" and info["inCard"], info
    assert_focus_visible(info, "кнопка карточки")
    for _ in range(4):
        page.keyboard.press("Tab")
        info = outline_of_active(page)
        assert info["inCard"], ("фокус ушёл из карточки", info)
        assert_focus_visible(info, "элемент карточки")
    page.keyboard.press("Escape")
    page.wait_for_timeout(30)
    assert page.locator(".shtab-modal").get_attribute("hidden") is not None, "Escape не закрыл карточку"
    assert page.locator(".shtab-room--full").count() == 1, "Escape из карточки заодно вышел из комнаты"
    info = outline_of_active(page)
    assert info["key"] == opened_key, ("фокус не вернулся на персонажа", info, opened_key)
    page.keyboard.press("Escape")
    page.wait_for_timeout(30)
    assert page.locator(".shtab-room--full").count() == 0 and page.locator(".shtab-room--mini").count() == 3
    info = outline_of_active(page)
    assert info["key"] == "room-open-dot", ("фокус не вернулся на комнату", info)
    print("ok  комната, персонаж, карточка и Escape", flush=True)

    page.locator('[data-shtab-key="tab-day"]').focus()
    page.keyboard.press("ArrowRight")
    page.wait_for_timeout(20)
    assert page.locator('[data-shtab-key="tab-plan"]').get_attribute("aria-selected") == "true"
    assert page.locator(".shtab-section--plan").count() == 1
    assert outline_of_active(page)["key"] == "tab-plan"
    page.keyboard.press("End")
    page.wait_for_timeout(20)
    assert page.locator('[data-shtab-key="tab-files"]').get_attribute("aria-selected") == "true"
    page.keyboard.press("Home")
    page.wait_for_timeout(20)
    assert page.locator('[data-shtab-key="tab-day"]').get_attribute("aria-selected") == "true"
    assert outline_of_active(page)["key"] == "tab-day"
    print("ok  вкладки стрелками, Home и End", flush=True)

    more = page.locator('[data-shtab-key="more-sections"]')
    more.click()
    page.keyboard.press("Escape")
    assert page.locator('[data-shtab-key="tab-events"]').is_hidden()
    more.click()
    page.locator('[data-shtab-key="tab-events"]').click()
    assert page.locator(".shtab-section--events").is_visible()
    assert outline_of_active(page)["key"] == "more-sections"
    page.set_viewport_size({"width": 850, "height": 600})
    page.evaluate("s => window.__view.render(s)", make_snapshot(7, long_names=True))
    assert page.locator(".shtab-event").first.evaluate("""row => {
      const text = row.querySelector('.shtab-event-text');
      return text.clientWidth >= row.clientWidth * 0.85 && row.scrollWidth <= row.clientWidth + 1;
    }""")
    page.set_viewport_size({"width": 1440, "height": 900})
    page.locator('[data-shtab-key="view-rooms"]').click()
    page.locator('[data-shtab-key="view-list"]').click()
    page.wait_for_timeout(20)
    row_key = page.locator(".shtab-list .shtab-row").first.get_attribute("data-shtab-key")
    page.locator(".shtab-list .shtab-row").first.click()
    page.wait_for_timeout(20)
    assert page.locator(".shtab-modal").get_attribute("hidden") is None
    assert outline_of_active(page)["key"] == "card-action"
    page.keyboard.press("Escape")
    page.wait_for_timeout(20)
    info = outline_of_active(page)
    assert info["key"] == row_key and (row_key or "").startswith("row-"), (info, row_key)
    page.locator('[data-shtab-key="view-rooms"]').click()
    page.wait_for_timeout(20)
    print("ok  карточка из списка возвращает фокус на строку", flush=True)


def moved(page):
    """Меняется ли сцена за полсекунды: сдвиги и позы всех персонажей и котов."""
    look = "[...document.querySelectorAll('.shtab-char, .shtab-char-art, .shtab-cat')].map(el => el.style.transform).join()"
    before = page.evaluate(look)
    page.wait_for_timeout(500)
    return page.evaluate(look) != before


def check_live(browser, url):
    """Подписи смотрим в движении: двенадцать кадров подряд на каждой толпе."""
    page = browser.new_page(viewport={"width": 1440, "height": 900})
    page.goto(url)
    page.evaluate("cfg => window.__mount(cfg)", {"mode": "main", "snapshot": make_snapshot(0)})
    for chats, long_names in ((1, False), (5, False), (7, True), (18, False)):
        for zoom in (False, True):
            page.evaluate("s => window.__view.render(s)", make_snapshot(chats, long_names))
            if zoom:
                page.locator('[data-shtab-key="room-open-dot"]').click()
                page.wait_for_timeout(500)
            for step in range(12):
                page.wait_for_timeout(230)
                check_measure(measure(page), f"в движении: {chats} чатов, {'комната' if zoom else 'обзор'}, кадр {step}", chats)
        page.locator('[data-shtab-key="room-back"]').click()
    page.close()
    print("ok  подписи в движении не налезают", flush=True)


def check_motion(browser, url):
    context = browser.new_context(viewport={"width": 1440, "height": 900}, reduced_motion="reduce")
    page = context.new_page()
    errors = []
    page.on("pageerror", lambda exc: errors.append(str(exc)[:240]))
    page.goto(url)
    page.evaluate("cfg => window.__mount(cfg)", {"mode": "main", "snapshot": make_snapshot(7)})
    page.wait_for_timeout(30)
    info = page.evaluate("""() => {
      const p = document.getElementById("shtab-panel");
      const waiting = p.querySelector(".shtab-char--waiting");
      const work = p.querySelector(".shtab-puff");
      const btn = p.querySelector(".shtab-btn");
      return {motion: p.dataset.motion, waiting: waiting ? getComputedStyle(waiting, "::after").animationName : null,
        puffs: work ? 1 : 0,
        charTransition: waiting ? getComputedStyle(waiting).transitionDuration : null,
        buttonTransition: btn ? getComputedStyle(btn).transitionDuration : null};
    }""")
    assert not errors, errors
    assert info["motion"] == "off", info
    assert info["waiting"] == "none" and not info["puffs"], info
    assert not moved(page), "при уменьшенном движении персонажи стоят"
    check_measure(measure(page), "уменьшенное движение", 7)
    assert set(info["charTransition"].split(", ")) == {"0s"}, info
    assert set(info["buttonTransition"].split(", ")) == {"0s"}, info
    assert not page.evaluate("window.__csp"), page.evaluate("window.__csp")
    context.close()
    print("ok  prefers-reduced-motion выключает анимации и переходы", flush=True)

    context = browser.new_context(viewport={"width": 1440, "height": 900})
    page = context.new_page()
    page.goto(url)
    page.evaluate("cfg => window.__mount(cfg)", {"mode": "main", "snapshot": make_snapshot(7)})
    page.wait_for_timeout(30)
    anim = lambda: page.evaluate("""() => {
      const p = document.getElementById("shtab-panel");
      const w = p.querySelector(".shtab-char--waiting");
      return {motion: p.dataset.motion, visible: p.dataset.visible, hidden: p.hidden,
        display: getComputedStyle(p).display, anim: w ? getComputedStyle(w, "::after").animationName : null};
    }""")
    assert anim()["motion"] == "on" and anim()["anim"] not in ("none", ""), anim()
    page.evaluate("window.__view.setVisible(false)")
    page.wait_for_timeout(30)
    hidden = anim()
    assert hidden["hidden"] and hidden["visible"] == "false" and hidden["motion"] == "off" and hidden["display"] == "none", hidden
    assert hidden["anim"] == "none", hidden
    assert not moved(page), "в скрытом «Штабе» такт стоит"
    page.evaluate("window.__view.setVisible(true)")
    page.wait_for_timeout(30)
    shown = anim()
    assert not shown["hidden"] and shown["motion"] == "on" and shown["anim"] not in ("none", ""), shown
    assert moved(page), "после возврата сцена ожила"
    page.evaluate("window.dispatchEvent(new Event('mecode-window-minimized'))")
    assert anim()["motion"] == "off" and not moved(page), "свёрнутое окно продолжает рисовать"
    page.evaluate("window.dispatchEvent(new Event('mecode-window-restored'))")
    assert anim()["motion"] == "on" and moved(page), "после разворачивания сцена не ожила"
    page.locator('[data-shtab-key="view-list"]').click()
    assert not moved(page), "за списком такт стоит"
    page.locator('[data-shtab-key="view-rooms"]').click()
    assert moved(page), "после списка сцена ожила"
    context.close()
    print("ok  setVisible(false) останавливает анимации, возврат включает снова", flush=True)


def check_slides(browser, url):
    """Телефон открывается на комнате, где ждут ответа, и новый снимок не сбивает листание."""
    page = browser.new_page(viewport={"width": 390, "height": 844})
    page.goto(url)
    page.evaluate("cfg => window.__mount(cfg)", {"mode": "phone", "snapshot": make_snapshot(7)})
    page.wait_for_timeout(150)
    # Комната одна и шире экрана: смотрим, чья середина ближе к середине экрана и какая точка отмечена.
    current = lambda: page.evaluate("""() => { const t = document.querySelector(".shtab-rooms"), middle = t.getBoundingClientRect().x + t.clientWidth / 2;
      const far = [...document.querySelectorAll(".shtab-room-snap")].map(el => Math.abs(el.getBoundingClientRect().x - middle));
      return [far.indexOf(Math.min(...far)), [...document.querySelectorAll(".shtab-carousel-btn")].findIndex(el => el.hasAttribute("aria-current"))]; }""")
    assert current() == [0, 0], current()  # первой стоит комната, где ждут ответа: здесь это Dot
    dense = make_snapshot(18, True)
    page.emulate_media(reduced_motion="reduce")
    page.evaluate("s => window.__view.render(s)", dense)
    page.locator(".shtab-scene").scroll_into_view_if_needed()
    check_measure(measure(page), "короткие имена на телефоне", 18)
    short = page.locator('.shtab-room[data-room="dot"] .shtab-char-tag--short:visible').first
    agent_id = short.evaluate("el => el.parentNode.dataset.agentId")
    short.click()
    assert page.locator(".shtab-card-title").text_content() == next(a["name"] for a in dense["agents"] if a["id"] == agent_id)
    page.locator('[data-shtab-key="card-close"]').click()
    page.emulate_media(reduced_motion="no-preference")
    page.locator(".shtab-carousel-btn").nth(1).click()
    page.wait_for_timeout(900)
    assert current() == [1, 1], current()
    page.evaluate("s => window.__view.render(s)", make_snapshot(18))
    page.wait_for_timeout(150)
    assert current() == [1, 1], ("снимок сбил листание", current())
    page.close()
    print("ok  комната на телефоне листается по зонам", flush=True)


def check_phone_scroll(browser, url):
    context = browser.new_context(viewport={"width": 390, "height": 844})
    page = context.new_page()
    page.goto(url)
    page.evaluate("cfg => window.__mount(cfg)", {"mode": "phone", "snapshot": make_snapshot(7)})
    page.locator('[data-shtab-key="phone-tasks"]').click()
    page.wait_for_timeout(30)
    result = page.evaluate("""() => {
      const scroll = document.querySelector(".shtab-scroll");
      const tasks = document.querySelector(".shtab-section--tasks");
      tasks.scrollIntoView({block: "start"});
      scroll.scrollTop = Math.max(120, scroll.scrollTop);
      const before = scroll.scrollTop;
      const select = document.querySelector(".shtab-task-status");
      select.value = "working";
      select.dispatchEvent(new Event("change", {bubbles: true}));
      const after = scroll.scrollTop;
      const save = window.__calls.find(call => call[0] === "save");
      return {before, after, saved: Boolean(save), status: save ? save[1].find(t => t.id === "task-1").status : null,
        counter: document.querySelector(".shtab-col--working .shtab-col-count").textContent};
    }""")
    assert result["saved"] and result["status"] == "working", result
    assert abs(result["after"] - result["before"]) <= 2, ("телефон прыгнул наверх после правки задачи", result)
    assert result["counter"] == "2", result
    context.close()
    print("ok  правка задачи на телефоне сохраняет место прокрутки", flush=True)


def main():
    server, url = serve()
    try:
        with sync_playwright() as pw:
            browser = pw.chromium.launch(channel=os.environ.get("MECODE_TEST_BROWSER", "chrome"), headless=True)
            page = browser.new_page(viewport={"width": 1440, "height": 900})
            page_errors = []
            page.on("pageerror", lambda exc: page_errors.append(str(exc)[:240]))
            response = page.goto(url)
            csp = response.headers.get("content-security-policy") or ""
            assert "script-src 'self'" in csp and "style-src 'self'" in csp, "нет строгой CSP"
            page.evaluate("cfg => window.__mount(cfg)", {"mode": "main", "snapshot": make_snapshot(0)})
            main_widths = [(1440, 900, "1440"), (860, 700, "860"), (1152, 720, "1440·125%"), (688, 560, "860·125%"), (540, 820, "узкая колонка")]
            check_matrix(page, "main", main_widths, [0, 1, 5, 7, 18])
            check_keyboard(page)
            assert not page_errors, page_errors
            phone = browser.new_page(viewport={"width": 390, "height": 844})
            phone_errors = []
            phone.on("pageerror", lambda exc: phone_errors.append(str(exc)[:240]))
            phone.goto(url)
            phone.evaluate("cfg => window.__mount(cfg)", {"mode": "phone", "snapshot": make_snapshot(0)})
            check_matrix(phone, "phone", [(390, 844, "390")], [0, 1, 5, 7, 18])
            assert not phone_errors, phone_errors
            check_live(browser, url)
            check_slides(browser, url)
            check_motion(browser, url)
            check_phone_scroll(browser, url)
            browser.close()
    finally:
        server.shutdown()
        server.server_close()
    print("Прошло: вид «Штаба» проверен на всех размерах и состояниях", flush=True)


if __name__ == "__main__":
    main()
