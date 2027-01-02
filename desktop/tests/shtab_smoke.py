"""Check the real main and detached windows against a temporary profile."""
import ctypes
import json
import math
import time
from ctypes import wintypes
from pathlib import Path
from urllib.parse import urlsplit

import browser_smoke

try:
    ctypes.windll.shcore.SetProcessDpiAwareness(2)
except Exception:
    pass

SW_MINIMIZE = 6
SW_RESTORE = 9
WM_CLOSE = 0x10
SYNCHRONIZE = 0x00100000
PROCESS_QUERY_LIMITED_INFORMATION = 0x1000

_user = ctypes.WinDLL("user32", use_last_error=True)
_kernel = ctypes.WinDLL("kernel32", use_last_error=True)
_user.EnumWindows.argtypes = [ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM), wintypes.LPARAM]
_user.EnumWindows.restype = wintypes.BOOL
_user.GetWindowTextLengthW.argtypes = [wintypes.HWND]
_user.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
_user.IsWindowVisible.argtypes = [wintypes.HWND]
_user.IsWindowVisible.restype = wintypes.BOOL
_user.IsWindow.argtypes = [wintypes.HWND]
_user.IsWindow.restype = wintypes.BOOL
_user.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
_user.ShowWindow.restype = wintypes.BOOL
_user.MoveWindow.argtypes = [wintypes.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wintypes.BOOL]
_user.MoveWindow.restype = wintypes.BOOL
_user.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
_user.GetClientRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
_user.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
_user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
_user.GetWindowThreadProcessId.restype = wintypes.DWORD
_user.MonitorFromWindow.argtypes = [wintypes.HWND, wintypes.DWORD]
_user.MonitorFromWindow.restype = wintypes.HANDLE
_user.GetDpiForWindow.argtypes = [wintypes.HWND]
_user.GetDpiForWindow.restype = wintypes.UINT
_kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
_kernel.OpenProcess.restype = wintypes.HANDLE
_kernel.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
_kernel.WaitForSingleObject.restype = wintypes.DWORD
_kernel.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
_kernel.GetExitCodeProcess.restype = wintypes.BOOL
_kernel.CloseHandle.argtypes = [wintypes.HANDLE]


class _MonitorInfo(ctypes.Structure):
    _fields_ = [("cbSize", wintypes.DWORD), ("rcMonitor", wintypes.RECT), ("rcWork", wintypes.RECT), ("dwFlags", wintypes.DWORD)]


_user.GetMonitorInfoW.argtypes = [wintypes.HANDLE, ctypes.POINTER(_MonitorInfo)]
_user.GetMonitorInfoW.restype = wintypes.BOOL


def expect_clean_exit(pid, close):
    process = _kernel.OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
    if not process:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        if not close():
            raise ctypes.WinError(ctypes.get_last_error())
        waited = _kernel.WaitForSingleObject(process, 15000)
        assert waited == 0, waited
        code = wintypes.DWORD()
        if not _kernel.GetExitCodeProcess(process, ctypes.byref(code)):
            raise ctypes.WinError(ctypes.get_last_error())
        assert code.value == 0, code.value
    finally:
        _kernel.CloseHandle(process)


def visible_windows():
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def each(hwnd, _):
        owner = wintypes.DWORD()
        _user.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == browser_smoke.test_pid and _user.IsWindowVisible(hwnd):
            length = _user.GetWindowTextLengthW(hwnd)
            title = ctypes.create_unicode_buffer(length + 1)
            _user.GetWindowTextW(hwnd, title, length + 1)
            if "Mecode" in title.value:
                found.append((hwnd, title.value))
        return True

    _user.EnumWindows(each, 0)
    return found


def find_handle(main):
    for hwnd, title in visible_windows():
        if main == (title == "Mecode"):
            return hwnd
    return None


def geometry(hwnd):
    outer, client = wintypes.RECT(), wintypes.RECT()
    _user.GetWindowRect(hwnd, ctypes.byref(outer))
    _user.GetClientRect(hwnd, ctypes.byref(client))
    return (
        (outer.left, outer.top, outer.right - outer.left, outer.bottom - outer.top),
        (client.right - client.left, client.bottom - client.top),
    )


def work_area(hwnd):
    monitor = _user.MonitorFromWindow(hwnd, 2)
    info = _MonitorInfo()
    info.cbSize = ctypes.sizeof(info)
    _user.GetMonitorInfoW(monitor, ctypes.byref(info))
    return info.rcWork.left, info.rcWork.top, info.rcWork.right, info.rcWork.bottom


def track(page):
    requests = []

    def on_request(request):
        path = urlsplit(request.url).path
        if path == "/api/shtab" or path.startswith("/api/shtab/"):
            requests.append((request.method, path))

    page.on("request", on_request)
    return requests


def expect_sync(page, requests):
    for _ in range(50):
        if any(path == "/api/shtab/revision" for _, path in requests):
            break
        page.wait_for_timeout(100)
    page.wait_for_timeout(900)
    revisions = [method for method, path in requests if path == "/api/shtab/revision"]
    full = [method for method, path in requests if path == "/api/shtab"]
    assert revisions == ["GET"], requests
    assert len(full) <= 1 and all(method == "GET" for method in full), requests


def wait_for(page, expression, arg=None):
    for _ in range(60):
        try:
            if page.evaluate(expression, arg):
                return
        except Exception:
            pass  # страница ещё переходит с about:blank на страницу окна
        page.wait_for_timeout(175)
    raise AssertionError(expression)


OBSERVE = """() => {
  window.__windowEvents = [];
  window.addEventListener('mecode-window-minimized', () => window.__windowEvents.push('minimized'));
  window.addEventListener('mecode-window-restored', () => window.__windowEvents.push('restored'));
}"""


def open_tab(panel, tab):
    if tab in ("waiting", "talk", "agents", "events", "log"):
        panel.locator('[data-shtab-key="more-sections"]').click()
    panel.locator(f'[data-shtab-key="tab-{tab}"]').click()


def check(page, folder, _url):
    browser = page.context.browser
    errors = []
    page.on("pageerror", lambda exc: errors.append(str(exc)[:240]))
    page.set_default_timeout(12000)
    main_requests = track(page)
    wait_for(page, "typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("folder => createQuickChat(folder)", str(folder))
    page.locator("#draft").fill("Оставить в черновике")
    room = page.evaluate("activeId")
    tile = page.locator("#nav-shtab")
    panel = page.locator("#shtab-panel")
    tile.click()
    panel.wait_for()
    assert tile.get_attribute("aria-pressed") == "true"
    wait_for(page, "document.querySelectorAll('#shtab-panel .shtab-room').length === 3")
    assert page.evaluate("""() => {
      const box = document.querySelector('#shtab-panel').getBoundingClientRect();
      const panes = document.querySelector('#chat-panes').getBoundingClientRect();
      return box.width >= panes.width - 4 && box.height >= panes.height - 4;
    }""")
    shots = Path("target/window-tests")
    shots.mkdir(parents=True, exist_ok=True)
    page.wait_for_timeout(300)
    expected = "day" if page.evaluate("document.documentElement.dataset.mode") == "light" else "night"
    assert panel.get_attribute("data-theme") == expected
    if expected == "day":
        panel.locator('[data-shtab-key="theme"]').click()
    assert panel.evaluate("el => getComputedStyle(el).backgroundColor") == "rgb(38, 38, 36)"
    page.screenshot(path=shots / "shtab-main-night.png")
    panel.screenshot(path=shots / "shtab-night.png")
    panel.locator('[data-shtab-key="theme"]').click()
    assert panel.get_attribute("data-theme") == "day"
    assert panel.evaluate("el => getComputedStyle(el).backgroundColor") == "rgb(250, 249, 245)"
    page.screenshot(path=shots / "shtab-main-day.png")
    panel.screenshot(path=shots / "shtab-day.png")
    panel.locator('[data-shtab-key="detach"]').click()
    panel.wait_for(state="hidden")
    assert page.locator("#draft").input_value() == "Оставить в черновике"
    assert page.evaluate("activeId") == room

    def windows():
        return [p for ctx in browser.contexts for p in ctx.pages if p.url.endswith("/shtab.html")]

    def wait_pages(count):
        for _ in range(80):
            if len(windows()) == count:
                return windows()
            page.wait_for_timeout(150)
        raise AssertionError(("shtab pages", [p.url for p in windows()]))

    for _ in range(60):
        if windows():
            break
        page.wait_for_timeout(150)
    assert len(windows()) == 1, (errors, panel.is_visible())
    extra = windows()[0]
    extra.on("pageerror", lambda exc: errors.append(str(exc)[:240]))
    extra.set_default_timeout(12000)
    extra.locator('[data-shtab-key="attach"]').wait_for()
    wait_for(extra, "document.querySelectorAll('#shtab-panel .shtab-room').length === 3")
    assert extra.evaluate("Boolean(window.MECODE_KEYS?.api)")
    detached = extra.locator("#shtab-panel")
    wait_for(extra, "document.querySelector('#shtab-panel').dataset.theme === 'day'")
    open_tab(detached, "talk")
    expected_ids = page.evaluate("[...providerInfo.values()].filter(p => p.enabled).map(p => p.id)")
    for recipient in expected_ids:
        detached.locator(f'[data-shtab-key="talk-direct-{recipient}"]').wait_for(state="attached")
    assert detached.locator('.shtab-dock').is_hidden()
    extra.screenshot(path=shots / "shtab-detached-chat.png")
    detached.locator('[data-shtab-key="view-rooms"]').click()
    for theme in ("night", "day"):
        if detached.get_attribute("data-theme") != theme:
            detached.locator('[data-shtab-key="theme"]').click()
        assert detached.get_attribute("data-theme") == theme
        extra.wait_for_timeout(350)
        extra.screenshot(path=shots / f"shtab-detached-{theme}.png")
    tile.click()
    page.wait_for_timeout(250)
    assert len(windows()) == 1 and panel.is_hidden()
    page.evaluate("folder => createQuickChat(folder)", str(folder))
    assert page.evaluate("activeId") != room
    extra.evaluate("id => window.mecodeShtabWindow.openRoom(id)", room)
    wait_for(page, "id => activeId === id", room)
    # Keep the window bridge and the local API real. Never visit a cloud site.
    page.evaluate("""() => {
      const original = settingInvoke;
      window.testCloud = [];
      settingInvoke = (cmd, args) => {
        if (cmd !== 'cloud_agent_embed') return original(cmd, args);
        if (args.id) testCloud.push(args.id);
        return Promise.resolve(args.id ? 'example.test' : null);
      };
    }""")
    for site in ("dot", "duet"):
        extra.evaluate("id => window.mecodeShtabWindow.openCloud(id)", site)
        wait_for(page, "id => testCloud.includes(id)", site)
        wait_for(page, """async id => {
          const snapshot = await request('/api/shtab');
          return snapshot.agents.some(a=>a.id===id && a.last_opened_at);
        }""", site)
        page.locator("#cloud-panel-close").click()
    extra.locator('[data-shtab-key="attach"]').click()
    panel.wait_for()
    assert not windows()
    tile.click()
    panel.wait_for(state="hidden")
    assert page.locator("#draft").input_value() == "Оставить в черновике"
    # Свёрнутое второе окно молчит, после возврата сверяет версию один раз.
    tile.click()
    panel.wait_for()
    panel.locator('[data-shtab-key="detach"]').click()
    panel.wait_for(state="hidden")
    second = wait_pages(1)[0]
    second.on("pageerror", lambda exc: errors.append(str(exc)[:240]))
    second.set_default_timeout(12000)
    wait_for(second, "document.querySelectorAll('#shtab-panel .shtab-room').length === 3")
    second_requests = track(second)
    second_requests.clear()
    second.evaluate(OBSERVE)
    second_window = find_handle(False)
    assert second_window
    _user.ShowWindow(second_window, SW_MINIMIZE)
    wait_for(second, "window.__windowEvents.includes('minimized')")
    second.wait_for_timeout(500)
    assert not second_requests, second_requests
    previous_room = page.evaluate("activeId")
    page.evaluate("folder => createQuickChat(folder)", str(folder))
    assert page.evaluate("activeId") != previous_room
    page.wait_for_timeout(1200)
    assert not second_requests, second_requests
    second_requests.clear()
    second.evaluate("window.__windowEvents = []")
    _user.ShowWindow(second_window, SW_RESTORE)
    wait_for(second, "window.__windowEvents.includes('restored')")
    expect_sync(page, second_requests)

    # То же для главного окна с открытым экраном «Штаба».
    second.locator('[data-shtab-key="attach"]').click()
    panel.wait_for()
    wait_pages(0)
    current_room = page.evaluate("activeId")
    panel.locator('[data-shtab-key="view-rooms"]').click()
    # The panel becomes visible before the attach-time sync has rendered the new chat.
    wait_for(page, """id => Boolean(document.querySelector(`#shtab-panel [data-shtab-key="who-${id}"]`))""", current_room)
    main_requests.clear()

    def revision():
        return page.evaluate("async () => (await request('/api/shtab/revision')).revision")

    def send_message(text):
        path = page.evaluate("id => roomPath(id, '/messages')", current_room)
        with page.expect_response(lambda response: urlsplit(response.url).path == path and
                                  response.request.method == "POST", timeout=5000) as response:
            page.evaluate("([path, text]) => request(path, 'POST', {text})", [path, text])
        return response.value.status

    page.evaluate(OBSERVE)
    main_window = find_handle(True)
    assert main_window
    _user.ShowWindow(main_window, SW_MINIMIZE)
    wait_for(page, "window.__windowEvents.includes('minimized')")
    page.wait_for_timeout(500)
    assert not main_requests, main_requests
    before = revision()
    assert send_message("Проверка свёрнутого окна") == 200
    after = revision()
    assert after > before, (before, after)
    page.wait_for_timeout(1200)
    # Only the two explicit probes above. No automatic requests while minimized.
    assert main_requests == [("GET", "/api/shtab/revision")] * 2, main_requests
    main_requests.clear()
    page.evaluate("window.__windowEvents = []")
    _user.ShowWindow(main_window, SW_RESTORE)
    wait_for(page, "window.__windowEvents.includes('restored')")
    expect_sync(page, main_requests)
    assert panel.is_visible()
    # Место и размер второго окна сохраняются после закрытия и открытия снова.
    panel.locator('[data-shtab-key="detach"]').click()
    panel.wait_for(state="hidden")
    second = wait_pages(1)[0]
    second.on("pageerror", lambda exc: errors.append(str(exc)[:240]))
    second.set_default_timeout(12000)
    wait_for(second, "document.querySelectorAll('#shtab-panel .shtab-room').length === 3")
    second_window = find_handle(False)
    outer, client = geometry(second_window)
    left, top, right, bottom = work_area(second_window)
    frame_w, frame_h = outer[2] - client[0], outer[3] - client[1]
    scale = (_user.GetDpiForWindow(second_window) or 96) / 96.0
    min_w, min_h = math.ceil(560 * scale), math.ceil(420 * scale)
    margin_x, margin_y = round(80 * scale), round(60 * scale)
    max_w = (right - left) - frame_w - 2 * margin_x
    max_h = (bottom - top) - frame_h - 2 * margin_y
    width = max(min_w, min(max_w, client[0] + round(60 * scale)))
    height = max(min_h, min(max_h, client[1] + round(40 * scale)))
    x, y = left + margin_x, top + margin_y
    assert _user.MoveWindow(second_window, x, y, width + frame_w, height + frame_h, True)
    expected_outer, expected_client = geometry(second_window)
    assert (expected_outer, expected_client) != (outer, client)
    second.locator('[data-shtab-key="attach"]').click()
    panel.wait_for()
    wait_pages(0)
    state_file = folder.parent / "profile" / "shtab-window.json"
    saved = None
    for _ in range(40):
        try:
            saved = json.loads(state_file.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            saved = None
        if saved and (saved.get("x"), saved.get("y")) == expected_outer[:2] and (saved.get("width"), saved.get("height")) == expected_client:
            break
        page.wait_for_timeout(100)
    assert saved and (saved.get("x"), saved.get("y")) == expected_outer[:2], (saved, expected_outer, expected_client)
    assert (saved.get("width"), saved.get("height")) == expected_client, (saved, expected_outer, expected_client)
    panel.locator('[data-shtab-key="detach"]').click()
    panel.wait_for(state="hidden")
    second = wait_pages(1)[0]
    second.on("pageerror", lambda exc: errors.append(str(exc)[:240]))
    second.set_default_timeout(12000)
    wait_for(second, "document.querySelectorAll('#shtab-panel .shtab-room').length === 3")
    reopened = find_handle(False)
    reopened_outer, reopened_client = geometry(reopened)
    assert reopened_outer[:2] == (saved["x"], saved["y"]), (reopened_outer, saved)
    assert reopened_client == (saved["width"], saved["height"]), (reopened_client, saved)
    assert not errors, errors
    # Закрытие главного окна закрывает второе и завершает программу.
    main_window = find_handle(True)
    pid = wintypes.DWORD()
    _user.GetWindowThreadProcessId(main_window, ctypes.byref(pid))
    assert pid.value and pid.value == browser_smoke.test_pid
    expect_clean_exit(pid.value, lambda: _user.PostMessageW(main_window, WM_CLOSE, 0, 0))
    time.sleep(0.5)
    assert not _user.IsWindow(reopened), "второе окно должно закрыться вместе с главным"
    assert not _user.IsWindow(main_window), "главное окно закрыто"
    assert not visible_windows(), visible_windows()
    print("Прошло открытие Штаба, обе темы, перенос, повторный вход, черновик, сворачивание, память окна и закрытие")


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run()
