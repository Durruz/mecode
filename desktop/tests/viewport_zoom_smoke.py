"""Regression: zoom must not clip the chat or overwrite desktop navigation preferences.

Run from repository root: python desktop/tests/viewport_zoom_smoke.py
Uses the built release, local fixture agent, and isolated MeCode/WebView2 profiles.
"""
import os
from tempfile import TemporaryDirectory
from unittest.mock import patch

import browser_smoke
from orbit_smoke import CODEX


def check(page, folder, _url):
    def wait(expr, expected=True):
        for _ in range(120):
            actual = page.evaluate(expr)
            if actual == expected:
                return
            page.wait_for_timeout(50)
        raise AssertionError((expr, expected, actual))

    def scale(pct):
        page.evaluate("""p => { localStorage.setItem('mecode.display.scale', String(p));
                                applyDisplayOptions(); }""", pct)

    # Check bounds AND paint order: a control under the status bar still has a box.
    reachable = """e => {
      const r = e.getBoundingClientRect();
      return r.width > 0 && r.height > 0 && r.left >= -0.5 && r.top >= -0.5 &&
        r.right <= innerWidth + 0.5 && r.bottom <= innerHeight + 0.5 &&
        e.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2));
    }"""
    is_drawer = "matchMedia('(max-width: 650px)').matches || document.querySelector('.shell').classList.contains('effective-sidebar-drawer')"
    is_open = "!document.querySelector('#sidebar').inert"
    preference = "localStorage.getItem(layoutKey('sidebar'))"
    nav = page.locator("#navigation-toggle")
    page.emulate_media(reduced_motion="reduce")
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    room = page.evaluate("f => createQuickChat(f)", str(folder))
    wait("activeId", room)
    page.evaluate("changeComposerTarget('codex')")
    page.locator("#draft").fill("Проверь оформление рабочего окна")
    page.locator("#send").click()
    page.locator("#feed .message.codex .markdown").wait_for()
    wait("!rooms.get(activeId).busy.length")
    page.locator("#draft").fill("Новый черновик")

    for width in (640, 768, 860):
        page.set_viewport_size({"width": width, "height": 540})
        # At 640 even the unzoomed sidebar is a drawer (no pinned state to restore).
        for pinned in ((True, False) if width > 650 else (None,)):
            scale(100)
            if pinned is not None:
                wait(is_drawer, False)
                # Ширина уже новая, а панель пересчитывается следом: до этого её состояние ещё прежнее.
                wait("document.querySelector('#sidebar').inert === ((localStorage.getItem(layoutKey('sidebar')) ?? panelDefault('sidebar')) === 'closed')")
                if page.evaluate(is_open) != pinned:
                    nav.click()
                wait(is_open, pinned)
            before = page.evaluate(preference)
            scale(150)
            wait(is_drawer)
            wait(is_open, False)
            for selector in ("#send", "#settings-toggle", "#navigation-toggle"):
                assert page.locator(selector).evaluate(reachable), (width, pinned, selector)
            assert page.evaluate("document.documentElement.scrollHeight <= innerHeight + 1")
            nav.click()
            wait(is_open)
            assert nav.get_attribute("aria-expanded") == "true"
            page.keyboard.press("Escape")
            wait(is_open, False)
            assert page.evaluate(preference) == before
            scale(100)
            if pinned is not None:
                wait(is_drawer, False)
                wait(is_open, pinned)
                assert page.evaluate(preference) == before
            print(f"PASS {width}x540 100->150->100%, pinned={pinned}", flush=True)


    # Compact footer: actual control boxes, not just page geometry.
    page.set_viewport_size({"width": 390, "height": 640})
    scale(100)
    wait(is_drawer)
    assert page.evaluate("""() => {
      const model = $('model-toggle'), permission = $('permission-toggle');
      const m = model.getBoundingClientRect(), p = permission.getBoundingClientRect();
      const sameRow = m.top < p.bottom && p.top < m.bottom;
      return (!sameRow || m.right <= p.left + 1) &&
        model.scrollWidth <= model.clientWidth + 1 &&
        $('model-current').getBoundingClientRect().width > 0;
    }""")
    assert page.locator("#send").evaluate(reachable)
    page.screenshot(path="target/orbit-compact-footer.png", animations="disabled")
    print("PASS compact footer at 390x640", flush=True)

if __name__ == "__main__":
    with TemporaryDirectory(prefix="mecode-zoom-webview-", ignore_cleanup_errors=True) as profile:
        with patch.dict(os.environ, {"WEBVIEW2_USER_DATA_FOLDER": profile}):
            browser_smoke.check = check
            browser_smoke.run(codex_fixture=CODEX)
