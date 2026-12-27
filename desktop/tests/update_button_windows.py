"""Opt-in, post-release test. Only run inside a clean GitHub-hosted Windows VM."""
import json
import os
from pathlib import Path
import socket
import subprocess
import time


def main():
    if (os.name != "nt" or os.getenv("GITHUB_ACTIONS") != "true" or
            os.getenv("RUNNER_ENVIRONMENT") != "github-hosted"):
        raise SystemExit("Requires a disposable GitHub-hosted Windows runner.")
    import winreg
    from playwright.sync_api import sync_playwright, Error

    old, expected = os.environ["MECODE_FIXTURE_VERSION"], os.environ["MECODE_EXPECTED_VERSION"]
    binary = Path(os.environ["LOCALAPPDATA"]) / "Mecode" / "mecode.exe"
    profile = Path(os.environ["APPDATA"]) / "mecode"
    if binary.exists() or profile.exists():
        raise SystemExit("Expected a clean Windows profile.")
    client = Path("desktop/target/release/bundle/nsis") / f"Mecode_{old}_x64-setup.exe"
    subprocess.run([str(client.resolve()), "/S"], check=True, timeout=150)
    assert binary.is_file()
    print("Test installation completed",old)
    profile.mkdir(exist_ok=True)
    (profile/"config.json").write_text(json.dumps({a:{"bin":"disabled-test"} for a in ["codex","claude"]}))
    project = Path(os.environ["RUNNER_TEMP"]) / "mecode-example"
    project.mkdir()
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    env = dict(os.environ, MECODE_WEBVIEW2_ARGS=f"--remote-debugging-port={port} --remote-debugging-address=127.0.0.1 --lang=ru")

    def connect(pw):
        for _ in range(80):
            try:
                c = pw.chromium.connect_over_cdp(f"http://127.0.0.1:{port}",timeout=2500)
                ctx=c.contexts[0]
                page=ctx.pages[0] if ctx.pages else ctx.wait_for_event("page",timeout=12000)
                break
            except Error as exc:
                last_error = exc
                time.sleep(.5)
        else:
            raise AssertionError("WebView2 unavailable") from last_error
        page.set_default_timeout(30000)
        page.locator("#chat-mode").wait_for(state="attached")
        for _ in range(150):
            if page.evaluate("typeof connected !== 'undefined' && connected"):
                page.locator("#update-chip").wait_for()
                return page
            time.sleep(.2)
        raise AssertionError("Mecode core connection timed out")

    def installed():
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER,r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Mecode") as key:
                return winreg.QueryValueEx(key,"DisplayVersion")[0]
        except OSError:
            return ""

    assert installed()==old
    process=subprocess.Popen([str(binary)], env=env)
    with sync_playwright() as pw:
        page=connect(pw)
        page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
        assert page.evaluate("folder=>createQuickChat(folder)",str(project))
        room=page.evaluate("activeId")
        sample="Черновик перед перезапуском"
        page.locator("#draft").fill(sample)
        page.get_by_text("v"+old,exact=True).first.wait_for()
        page.locator("#update-chip").click()
        panel=page.locator("#update-pop")
        check=panel.locator('[data-action="check"]')
        if check.is_visible() and not panel.locator('[data-action="download"]').is_visible():
            check.click()
        try:
            panel.get_by_role("button",name="Обновить до "+expected).click(timeout=40000)
        except Error:
            print(panel.inner_text())
            raise
        print("Clicked the update button, waiting for signed NSIS installation.")
        try:
            process.wait(timeout=150)
        except subprocess.TimeoutExpired:
            print(panel.inner_text())
            raise
        assert process.returncode==0
        for _ in range(90):
            if installed()==expected and binary.is_file():
                pid=subprocess.run(["powershell.exe","-NoProfile","-Command",
                     "(Get-Process -Name mecode -ErrorAction SilentlyContinue).Id"],
                     capture_output=True,text=True).stdout.strip()
                if pid and pid!=str(process.pid):
                    print("Automatic relaunch verified",expected)
                    break
            time.sleep(1)
        else:
            raise AssertionError("Updated Mecode did not restart")
        # NSIS may relaunch via Explorer without the diagnostic WebView2 flags.
        # In that case, close this disposable window gracefully and reopen it.
        time.sleep(3)
        try:
            with socket.create_connection(("127.0.0.1",port),timeout=2):
                pass
        except OSError:
            subprocess.run(["powershell.exe","-NoProfile","-Command",
                "$p=Get-Process -Name mecode; if (!$p.CloseMainWindow()) {throw 'No window'}; $p.WaitForExit(20000)"],check=True)
            subprocess.Popen([str(binary)],env=env)
        reopened=connect(pw)
        for _ in range(100):
            if reopened.evaluate("activeId") == room and reopened.locator("#draft").input_value()==sample:
                break
            time.sleep(.2)
        assert reopened.locator("#update-version").text_content()=="v"+expected
        assert reopened.evaluate("activeId")==room
        assert reopened.locator("#draft").input_value()==sample
        print("Same chat and unsent draft restored.")


if __name__ == "__main__":
    main()
