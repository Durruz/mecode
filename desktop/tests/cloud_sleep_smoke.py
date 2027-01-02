"""Сайты Dot и Duet в настоящем окне: скрытая страница засыпает и просыпается той же, лишняя закрывается. Без входа."""
import os
import socket

from playwright.sync_api import Error

with socket.socket() as probe:
    probe.bind(("127.0.0.1", 0))
    PORT = probe.getsockname()[1]
os.environ["MECODE_CLOUD_SLEEP_MS"] = "700"

import browser_smoke
from shtab_smoke import wait_for
import speech_cloud_smoke

os.environ["MECODE_CLOUD_WEBVIEW2_ARGS"] = f"--remote-debugging-port={PORT} --remote-debugging-address=127.0.0.1"  # соседний сценарий ставит свой


def agent_window(name):
    try:
        return speech_cloud_smoke.agent_window(name)
    except AssertionError:  # окно ещё создаётся
        return None


def check(page, folder, _url):
    page.set_default_timeout(15000)
    wait_for(page, "typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    assert page.evaluate("settingsPreferences.cloudLive") == 3

    def shown(name):
        for _ in range(100):
            if agent_window(name):
                return
            page.wait_for_timeout(200)
        raise AssertionError((name, "сайт не показан"))

    page.evaluate("mecodeCloud.open('dot')")
    shown("Dot")
    def connect():
        for _ in range(40):
            try:
                cloud = page.context.browser.browser_type.connect_over_cdp(f"http://127.0.0.1:{PORT}", timeout=2500)
                site = next(p for c in cloud.contexts for p in c.pages if "chatgpt.com" in p.url)
                site.wait_for_load_state("load")
                return cloud, site
            except (Error, StopIteration):
                page.wait_for_timeout(500)
        raise AssertionError("к сайту не подключиться")

    cloud, site = connect()
    site.evaluate("() => { window.stillHere = 1; window.ticks = 0; window.gap = 0; let last = Date.now(); setInterval(() => { const now = Date.now(); window.gap = Math.max(window.gap, now - last); last = now; window.ticks++; }, 50); }")
    page.wait_for_timeout(1000)
    awake = site.evaluate("ticks")
    assert awake > 8, awake

    # Закрыли раздел: через 0,7 с страница останавливается. Пока подключён отладчик, WebView2 её не усыпляет.
    cloud.close()
    page.evaluate("mecodeCloud.close()")
    page.wait_for_timeout(6000)
    page.evaluate("mecodeCloud.open('dot')")
    shown("Dot")
    page.wait_for_timeout(300)
    cloud, site = connect()
    after = site.evaluate("[window.stillHere, ticks, gap]")
    assert after[0] == 1, "проснулась та же страница, без перезагрузки"
    # У скрытой, но не спящей страницы таймер идёт раз в секунду, у спящей молчит всё время сна.
    assert after[2] > 3500, ("страница не спала", after)
    page.wait_for_timeout(1000)
    assert site.evaluate("ticks") > after[1] + 8, "после показа страница снова живая"
    print("PASS страница спит и просыпается", f"самая долгая тишина {after[2]} мс", flush=True)

    # Три сайта помещаются. Четвёртый закрывает самый давний.
    second = page.evaluate("request('/api/shtab/action','POST',{op:'add',kind:'dot'})")["result"]["id"]
    third = page.evaluate("request('/api/shtab/action','POST',{op:'add',kind:'dot'})")["result"]["id"]
    fourth = page.evaluate("request('/api/shtab/action','POST',{op:'add',kind:'dot'})")["result"]["id"]
    page.locator("#nav-shtab").click()
    panel = page.locator("#shtab-panel")
    panel.locator('[data-shtab-key="view-rooms"]').click()
    panel.locator('[data-shtab-key="view-list"]').click()
    panel.locator(f'[data-shtab-key="row-{fourth}"]').wait_for()

    def show_dot(id, title):
        page.evaluate("([id, title]) => mecodeCloud.open(id, title)", [id, title])
        wait_for(page, "id => mecodeShtab.lastOpened() === id", id)

    show_dot(second, "Второй Dot")
    show_dot(third, "Третий Dot")
    assert not site.is_closed(), "третий сайт не должен вытеснять первый"
    show_dot(fourth, "Четвёртый Dot")
    for _ in range(50):
        if site.is_closed():
            break
        page.wait_for_timeout(200)
    assert site.is_closed(), "самый давний сайт должен закрыться"
    print("PASS три сайта остаются, четвёртый вытесняет первый", flush=True)


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(executable=os.environ.get("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
