"""Run from the repository root with a built Windows release and Playwright."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import mimetypes
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import threading
import time
from urllib.parse import unquote, urlsplit
from playwright.sync_api import sync_playwright

SITE = """<!doctype html><html lang="ru"><meta charset="utf-8">
<style>
body{margin:0;padding:24px;font:15px/1.5 Segoe UI,sans-serif;color:#142e38;background:#f4f7f6}
header{display:flex;justify-content:space-between;font-weight:600}
a{color:#236c64}main{margin:22px auto;padding:24px;background:#d8eee4;border-radius:20px}
h1{font-size:30px;line-height:1.15;margin:0 0 12px}
button{color:white;background:#186457;font:600 16px Segoe UI;padding:10px 24px;border:0;border-radius:8px}
</style><header>Листва <a href="/more">Каталог</a></header>
<main><h1>Зелёный уголок</h1><p>Растения для дома и офиса</p>
<button id="buy" onclick="this.textContent='Куплено'">Выбрать растение</button></main></html>"""


class Site(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type","text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(SITE.encode())

    def log_message(self, *args):
        pass


def check(page, folder, url):
    def wait(expr):
        for _ in range(150):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(150)
        raise AssertionError(expr)

    page.set_default_timeout(30000)
    page.on("pageerror", lambda e: print("UI error", str(e)[:250]))
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    page.evaluate("folder=>createQuickChat(folder)",str(folder))
    page.evaluate("chooseDesign('orbit')")
    page.locator("#draft").fill("Измени оформление")
    project_menu(page, "browser")
    root=page.locator(".project-browser")
    root.wait_for()
    page.locator("#expand-inspector").click()
    address=root.locator(".browser-address")
    address.fill("file:///invalid")
    address.press("Enter")
    assert root.locator("iframe").is_hidden()
    assert root.locator(".browser-status").inner_text()
    address.fill(url+"/?session=hidden#test")
    address.press("Enter")
    frame=page.frame_locator(".preview-frame")
    buy=frame.locator("#buy")
    buy.wait_for()
    pick=root.get_by_role("button", name="Выбрать элемент")
    wait("!document.querySelector('.browser-action button').disabled")
    print("PASS local page and blocked file URL", flush=True)
    root.locator("select").select_option("390")
    assert buy.evaluate("el=>window.innerWidth")==390
    pick.click()
    buy.click()
    root.locator(".browser-editor").wait_for()
    assert buy.inner_text()=="Выбрать растение"
    assert root.locator(".browser-selector").inner_text()=="#buy"
    root.locator('[data-css="border-radius"]').fill("24")
    root.locator('[data-css="font-size"]').fill("19")
    root.locator('[data-css="background-color"]').evaluate("""el=>{
        el.value='#6751bc';el.dispatchEvent(new Event('input'));
    }""")
    frame.locator('#buy[style*="24px"][style*="19px"]').wait_for()
    assert buy.evaluate("el=>getComputedStyle(el).backgroundColor")=="rgb(103, 81, 188)"
    Path("target").mkdir(exist_ok=True)
    root.screenshot(path="target/browser090-editor.png")
    root.get_by_text("В черновик",exact=True).click()
    value=page.locator("#draft").input_value()
    assert value.startswith("Измени оформление") and "#buy" in value and "border-radius: 24px" in value
    assert "hidden" not in value and "390 px" in value and "Выбрать растение" not in value
    root.get_by_text("В черновик",exact=True).click()
    assert page.locator("#draft").input_value()==value
    assert "border-radius: 24px" in root.locator(".browser-css").inner_text()
    root.get_by_text("Сбросить",exact=True).click()
    frame.locator('#buy:not([style*="24px"])').wait_for()
    assert buy.evaluate("el=>getComputedStyle(el).borderRadius")=="8px"
    buy.click()
    assert buy.inner_text()=="Куплено"
    pick.click()
    buy.click()
    root.locator(".browser-editor").wait_for()
    buy.evaluate("el=>el.remove()")
    root.locator(".browser-editor").wait_for(state="hidden")
    assert "изменилась" in root.locator(".browser-status").inner_text()
    print("PASS pick, style preview, draft deduplication, reset and detached element",flush=True)
    frame.locator("a").click()
    wait("document.querySelector('.browser-address').value.endsWith('/more')")
    root.get_by_role("button",name="Назад").click()
    wait("document.querySelector('.browser-address').value.includes('session=')")
    wait("!document.querySelector('.browser-action button').disabled")
    root.get_by_role("button",name="Вперёд").click()
    wait("document.querySelector('.browser-address').value.endsWith('/more')")
    root.get_by_role("button",name="Закрыть страницу").click()
    assert root.locator("iframe").is_hidden()
    print("PASS navigation, close",flush=True)
    page.route("https://example.test/**",lambda route:route.fulfill(body=SITE,content_type="text/html; charset=utf-8"))
    address.fill("https://example.test/")
    address.press("Enter")
    buy.wait_for()
    wait("document.querySelector('.browser-status').innerText.includes('только просмотр')")
    assert pick.is_disabled()
    print("PASS HTTPS fixture is view-only",flush=True)
    (folder/"index.html").write_text(SITE,encoding="utf8")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1",0))
        port=sock.getsockname()[1]
    launch=page.locator(".preview-launch")
    launch.locator(".preview-command").fill(f"python -I -m http.server {port} --bind 127.0.0.1")
    launch.locator(".preview-port").fill(str(port))
    launch.get_by_text("Запустить",exact=True).click()
    try:
        wait("document.querySelector('.preview-state').dataset.state==='running'")
        for _ in range(50):
            try:
                with socket.create_connection(("127.0.0.1",port),timeout=.4):
                    break
            except OSError:
                page.wait_for_timeout(200)
        # The panel retries while the development server starts.
        buy.wait_for()
        wait("!document.querySelector('.browser-action button').disabled")
        pick.click()
        buy.click()
        root.locator(".browser-editor").wait_for()
        root.locator('[data-css="border-radius"]').fill("24")
        root.locator('[data-css="background-color"]').evaluate("""el=>{
            el.value='#6751bc';el.dispatchEvent(new Event('input'));
        }""")
        frame.locator('#buy[style*="24px"]').wait_for()
        root.screenshot(path="target/browser090-local.png")
    finally:
        launch.get_by_text("Остановить",exact=True).click()
        launch.get_by_text("Запустить",exact=True).wait_for()
    assert root.locator("iframe").is_hidden()
    print("PASS integrated project server, reload and stop",flush=True)


def serve_ui(page, ui):
    """Берёт файлы окна с диска: правка в desktop/ui проверяется без пересборки программы."""
    kinds = {".js": "text/javascript", ".css": "text/css", ".html": "text/html", ".json": "application/json", ".svg": "image/svg+xml"}

    def serve(route):
        path = (ui / (unquote(urlsplit(route.request.url).path).lstrip("/") or "index.html")).resolve()
        if path.is_relative_to(ui) and path.is_file():
            route.fulfill(path=path, content_type=kinds.get(path.suffix) or mimetypes.guess_type(path.name)[0] or "application/octet-stream")
        else:
            route.continue_()

    page.route("http://tauri.localhost/**", serve)
    page.reload()


def project_menu(page, item):
    """Действие из меню «Проект» в верхнем ряду окна."""
    page.locator("#open-project-menu").click()
    page.locator(f"#project-menu [data-item={item}] .pm-row").click()


def run(*, codex_fixture=None, claude_fixture=None, codex_cli=None, codex_server=False, real_agents=False, executable=None, language="ru"):
    executable = executable or os.environ.get("MECODE_TEST_EXE", "desktop/target/release/mecode.exe")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1",0))
        port=sock.getsockname()[1]
    with tempfile.TemporaryDirectory(prefix="mecode-browser-",ignore_cleanup_errors=True) as tmp, SiteServer() as server:
        folder=Path(tmp)/"Проект"
        folder.mkdir()
        data=Path(tmp)/"profile"
        data.mkdir()
        config={} if real_agents else {a:{"bin":"disabled-test"} for a in ["codex","claude"]}
        if codex_cli:
            source = Path(tmp) / "codex_fixture.rs"
            binary = Path(tmp) / "codex_fixture.exe"
            source.write_text(codex_cli, encoding="utf8")
            subprocess.run(["rustc", str(source), "-o", str(binary)], check=True)
            config["codex"]={"bin":str(binary),"extra_args":[] if codex_server else ["--fixture"]}
        if codex_fixture is not None:
            (folder/"exec").write_text(codex_fixture,encoding="utf8")
            config["codex"]={"bin":sys.executable,"extra_args":["--fixture"]}
        if claude_fixture is not None:
            source = Path(tmp) / "claude.rs"
            binary = Path(tmp) / "claude.exe"
            source.write_text(claude_fixture, encoding="utf8")
            subprocess.run(["rustc", str(source), "-o", str(binary)], check=True)
            config["claude"] = {"bin": str(binary)}
        (data/"config.json").write_text(json.dumps(config))
        env={**os.environ,"MECODE_WEBVIEW2_ARGS":f"--remote-debugging-port={port} --remote-debugging-address=127.0.0.1 --lang={language}"}
        for k in ["MECODE_FREEHAND_API_KEY","OPENAI_API_KEY","ANTHROPIC_API_KEY"]:
            env.pop(k,None)
        if codex_cli:
            (data/"main").mkdir()
            env["CODEX_HOME"] = str(data/"main")
        global test_pid
        proc=subprocess.Popen([str(Path(executable).resolve()),"--data-dir",str(data)],env=env)
        test_pid = proc.pid
        try:
            with sync_playwright() as pw:
                for _ in range(60):
                    try:
                        browser=pw.chromium.connect_over_cdp(f"http://127.0.0.1:{port}",timeout=2500)
                        break
                    except Exception:
                        if proc.poll() is not None:
                            raise RuntimeError(f"Mecode exited: {proc.returncode & 0xffffffff:#x}")
                        time.sleep(.5)
                else:
                    raise RuntimeError("WebView2 unavailable")
                ctx=browser.contexts[0]
                page=ctx.pages[0] if ctx.pages else ctx.wait_for_event("page",timeout=15000)
                # Отладочная сборка читает файлы окна с диска сама. Выпускной их подменяет отладчик, и под нагрузкой это срывается.
                if (ui:=os.environ.get("MECODE_TEST_UI")) and "debug" not in Path(executable).parts:
                    serve_ui(page,Path(ui).resolve())
                try:
                    check(page,folder,f"http://127.0.0.1:{server.server_port}")
                except Exception:
                    print(page.url, page.locator("#panel-content").inner_text()[:700])
                    # Сценарии идут одновременно: у каждого свой снимок.
                    shots=Path("target/window-tests")
                    shots.mkdir(parents=True,exist_ok=True)
                    page.screenshot(path=shots/(Path(sys.argv[0]).stem+"-failure.png"))
                    raise
                browser.close()
        finally:
            if proc.poll() is None:
                proc.terminate()
            proc.wait(timeout=15)


class SiteServer(ThreadingHTTPServer):
    def __init__(self):
        super().__init__(("127.0.0.1",0),Site)
        threading.Thread(target=self.serve_forever,daemon=True).start()

    def __exit__(self,*args):
        self.shutdown()
        self.server_close()


if __name__=="__main__":
    run()
