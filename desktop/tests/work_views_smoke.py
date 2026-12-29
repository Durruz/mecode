"""Рабочие виды в собранном Mecode. Данные и Git-репозиторий временные."""
import os
import subprocess
from tempfile import TemporaryDirectory
from unittest.mock import patch

import browser_smoke


CODEX = r'''
import json, sys
from pathlib import Path
sys.stdin.buffer.read()
path = (Path.cwd() / "src/theme.js").as_posix()
reply = f"В [theme.js](<{path}>) по умолчанию включена светлая тема. Проверьте, как выглядит модель на светлом фоне."
print(json.dumps({"type":"item.completed","item":{"type":"agent_message","text":reply}}))
print(json.dumps({"type":"turn.completed","usage":{}}))
'''

CUBE = """v -1 -1 -1
v 1 -1 -1
v 1 1 -1
v -1 1 -1
v -1 -1 1
v 1 -1 1
v 1 1 1
v -1 1 1
f 1 4 3 2
f 5 6 7 8
f 1 5 8 4
f 2 3 7 6
f 4 8 7 3
f 1 2 6 5
"""


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.set_default_timeout(10000)
    page.emulate_media(reduced_motion="reduce")
    page.set_viewport_size({"width": 1440, "height": 900})

    def wait(expression):
        for _ in range(150):
            if page.evaluate(expression):
                return
            page.wait_for_timeout(60)
        raise AssertionError((expression, errors, page.locator("#work-view-content").inner_text()[:400]))

    def git(*args):
        subprocess.run(["git", "-c", "user.name=Mecode test", "-c", "user.email=test@example.test",
                        "-c", "commit.gpgSign=false", *args], cwd=folder, check=True, capture_output=True)

    def view(name):
        if page.locator("#work-view-toggle").is_visible():
            page.locator("#work-view-toggle").click()
        page.locator(f'#work-view-options [data-view="{name}"]').click()

    def check_layout():
        wait("""() => {
          const visible = el => {
            const r = el.getBoundingClientRect();
            return r.width > 0 && r.height > 0 && r.left >= 0 && r.right <= innerWidth + 1 &&
              r.bottom <= innerHeight + 1 && el.contains(document.elementFromPoint(r.x+r.width/2, r.y+r.height/2));
          };
          return document.documentElement.scrollWidth <= innerWidth + 1 &&
            [...document.querySelectorAll('.topbar button:not(.paper-tab button), #work-view-tools button, #send')]
              .filter(b => b.getClientRects().length && !b.disabled).every(visible);
        }""")

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected && window.mecodeViews !== undefined")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    view("project")
    page.locator(".work-empty").wait_for()
    view("chat")

    git("init", "-b", "main")
    (folder / "src").mkdir()
    code = folder / "src" / "theme.js"
    code.write_text("export const theme = 'dark';\n", encoding="utf-8")
    (folder / "README.md").write_text("Оформление проекта\n", encoding="utf-8")
    git("add", "src", "README.md")
    git("commit", "-m", "Исходная тема")
    code.write_text("export const theme = 'light';\n", encoding="utf-8")
    (folder / "README.md").write_text("Переключение темы\n", encoding="utf-8")
    (folder / "модель.obj").write_text(CUBE, encoding="utf-8")
    nested = folder / "C#" / "api"
    nested.mkdir(parents=True)
    sample = nested / "readme#1.log"
    sample.write_text("Новый файл в новой папке\n", encoding="utf-8")
    (nested / "data.zip").write_bytes(b"PK")
    picture = nested / "figure.svg"
    picture.write_text('<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"/>')
    first = page.evaluate("f => createQuickChat(f)", str(folder))
    assert first and page.evaluate("activeId") == first
    page.evaluate("changeComposerTarget('codex')")
    page.locator("#draft").fill("Проверь переключение темы")
    page.locator("#send").click()
    page.locator("#feed .message.codex .markdown").wait_for()
    wait("!rooms.get(activeId).busy.length")
    page.locator("#draft").fill("Мой черновик")
    saved_layout = "['sidebar','inspector'].map(id => localStorage.getItem(layoutKey(id)))"
    before = page.evaluate(saved_layout)

    # При изменении ширины чата длинные ответы переносятся на большее число строк.
    page.evaluate("""() => {
        const sample = document.createElement('p');
        sample.id = 'scroll-test';
        sample.textContent = 'Пример длинного ответа. '.repeat(1300);
        document.querySelector('#feed .message.codex .markdown').append(sample);
        feedScroll.scrollTop = feedScroll.scrollHeight;
    }""")
    page.keyboard.press("Alt+2")
    wait("nearBottom()")
    page.evaluate("document.getElementById('scroll-test').remove()")
    wait("!!document.querySelector('.pp-stage .model-stage canvas, .pp-stage .model-status') && !document.querySelector('.pp-stage .model-status')?.textContent.includes('Загружаем')")
    assert page.locator(".model-stage canvas").is_visible(), page.locator(".pp-stage").inner_text()
    assert page.evaluate("!!document.querySelector('.model-stage canvas').getContext('webgl2')")
    page.locator('.model-controls [aria-label="Приблизить"]').click()
    check_layout()
    page.screenshot(path="target/work-project.png", animations="disabled")
    page.evaluate("path => mecodeViews.preview(path)", str(sample))
    wait("document.querySelector('.pp-stage pre')?.textContent.includes('Новый файл')")
    page.evaluate("path => mecodeViews.preview(path)", str(nested / "data.zip"))
    page.evaluate("""() => {
        const invoke = settingInvoke;
        settingInvoke = async (command, args) => {
            if (command === 'workspace_reveal_file') window.revealed = args;
            else return invoke(command, args);
        };
    }""")
    page.get_by_role("button", name="Показать в Проводнике", exact=True).click()
    revealed = page.evaluate("window.revealed")
    assert revealed["revealOnly"] and revealed["roomId"] == first
    assert os.path.normpath(revealed["path"]) == str(nested / "data.zip")
    page.evaluate("path => mecodeViews.preview(path)", str(picture))
    wait("document.querySelector('.pp-stage img')?.naturalWidth === 32")
    picture.write_text('<svg xmlns="http://www.w3.org/2000/svg" width="65" height="32"/>')
    page.locator(".pp-refresh").click()
    wait("document.querySelector('.pp-stage img')?.naturalWidth === 65")
    page.evaluate("path => mecodeViews.preview(path)", str(folder / "README.md"))
    wait("document.querySelector('.pp-stage pre')?.textContent.includes('Переключение')")
    if page.locator(".pp-nav").is_hidden():
        page.locator(".pp-files").click()
    page.locator('.pp-entry[data-path="src"]').click()
    page.locator(".pp-filter").fill("theme")
    page.locator('.pp-entry[data-path="src/theme.js"]').click()
    wait("document.querySelector('.pp-stage pre .syntax-keyword')?.textContent === 'export'")
    shown = page.locator(".pp-stage pre").text_content()
    assert shown.encode("utf-8") == code.read_bytes(), repr(shown)
    page.locator('#work-view-tools [aria-label="Развернуть"]').click()
    assert page.locator("#draft").is_hidden()
    page.locator('#work-view-tools [aria-label="Показать чат рядом"]').click()
    assert page.locator("#draft").is_visible()
    page.locator('[data-tool="terminal"]').click()
    wait("!$('inspector').inert && panel === 'terminal'")
    page.keyboard.press("Escape")
    wait("$('inspector').inert")
    print("PASS project files, 3D, full screen and terminal", flush=True)

    page.evaluate("settingsPreferences.colorMode = 'dark'; applyColorMode()")
    page.keyboard.press("Alt+3")
    page.locator(".wr-file").filter(has_text="readme#1.log").click()
    wait("document.querySelector('.wr-diff')?.innerText.includes('Новый файл')")
    page.locator(".wr-note").fill("Оставить до коммита")
    for digit in "0151":
        page.locator(".wr-note").dispatch_event("keydown", {"altKey": True, "key": digit, "code": "Numpad" + digit})
    assert page.evaluate("document.activeElement.matches('.wr-note')")
    assert page.locator("#draft").input_value() == "Мой черновик"
    git("add", "C#")
    git("commit", "-m", "Новая папка")
    page.reload()
    wait("typeof connected !== 'undefined' && connected && window.mecodeViews !== undefined && !!activeId")
    page.keyboard.press("Alt+3")
    page.locator(".wr-scope").select_option("notes")
    assert page.locator(".wr-note").input_value() == "Оставить до коммита"
    page.locator(".wr-note").fill("")
    page.locator(".wr-scope").select_option("working")
    page.locator(".wr-file").filter(has_text="theme.js").click()
    wait("document.querySelector('.wr-diff')?.innerText.includes('light')")
    page.locator(".wr-seen").click()
    page.locator(".wr-note").fill("Сохрани выбор при перезапуске")
    check_layout()
    page.screenshot(path="target/work-review.png", animations="disabled")
    page.locator("#feed [data-workspace-path]").click()
    wait("document.querySelector('.pp-stage pre')?.textContent.includes('light')")
    assert page.locator(".pp-path").inner_text() == "src/theme.js"
    view("review")
    wait("document.querySelector('.wr-seen')?.getAttribute('aria-pressed') === 'true'")
    assert page.locator(".wr-note").input_value() == "Сохрани выбор при перезапуске"
    page.locator(".wr-note").press("Control+Enter")
    expected = "Мой черновик\n\nЗамечание к файлу src/theme.js\nСохрани выбор при перезапуске"
    assert page.locator("#draft").input_value() == expected
    assert page.locator("#work-view").is_visible()
    print("PASS Git diff, reviewed marker and note into existing draft", flush=True)

    other = folder.parent / "Второй проект"
    other.mkdir()
    (other / "README.md").write_text("Другой проект", encoding="utf-8")
    page.evaluate("f => createQuickChat(f)", str(other))
    wait("document.querySelector('.wr-status')?.textContent.includes('Git-репозиторий') && !document.querySelector('.wr-diff')")
    view("project")
    wait("document.querySelector('.pp-stage pre')?.textContent.includes('Другой проект')")
    page.evaluate("id => selectRoom(id)", first)
    wait("document.querySelector('.pp-stage pre')?.textContent.includes('light')")
    assert page.locator("#draft").input_value() == expected
    print("PASS room switching, separate paths and drafts", flush=True)

    page.keyboard.press("Alt+1")
    wait("!$('work-view').getClientRects().length")
    page.locator("#minimal-toggle").click()
    wait("$('sidebar').inert && $('inspector').inert")
    page.locator("#navigation-toggle").click()
    wait("!$('sidebar').inert")
    page.keyboard.press("Escape")
    page.locator("#minimal-toggle").click()
    assert page.evaluate(saved_layout) == before
    view("review")
    page.locator(".wr-note").wait_for()
    for theme in ("studio", "paper", "classic", "orbit"):
        page.evaluate("t => chooseDesign(t)", theme)
        for width, height, zoom in ((1280, 800, 1), (1024, 720, 1), (860, 700, 1.25), (750, 700, 1.25), (900, 720, 1.5), (390, 640, 1), (640, 390, 1.5)):
            page.set_viewport_size({"width": width, "height": height})
            page.evaluate("z => document.documentElement.style.zoom = z", zoom)
            page.wait_for_timeout(100)
            print(theme, width, zoom, flush=True)
            check_layout()
            assert page.locator(".wr-add").is_visible()
            assert page.locator("#draft").is_hidden() == (width / zoom < 900)
    page.locator(".wr-note").fill("Проверь ещё раз")
    page.locator(".wr-add").click()
    assert page.locator("#work-view").is_hidden()
    assert page.locator("#draft").input_value().endswith("Проверь ещё раз")
    view("project")
    page.locator(".pp-stage pre").wait_for()
    page.evaluate("window.MECODE_OPEN_ROOM = activeId; window.dispatchEvent(new Event('mecode-open-room'))")
    wait("!$('work-view').getClientRects().length && !!$('draft').getClientRects().length")
    page.evaluate("""() => {
        mecodeViews.show('project');
        pushNotice({id:'extra',label:'Тест перехода',room:activeId,at:Date.now(),kind:'done'});
        openInbox();
    }""")
    page.locator('.inbox-row').filter(has_text='Тест перехода').click()
    page.locator('#draft').wait_for()
    page.evaluate("() => {mecodeViews.show('review'); mecodeDesk.open('search')}")
    page.locator('.ms-query').fill('Проверь переключение темы')
    page.locator('.ms-result').first.click()
    page.locator('#draft').wait_for()
    page.evaluate("() => {mecodeViews.show('project'); mecodeDesk.open('events')}")
    page.locator('.ms-event').filter(has_text='Тест перехода').get_by_text('К чату').click()
    page.locator('#draft').wait_for()
    print("PASS inbox, search and event list reveal the chat", flush=True)
    assert not errors, errors
    print("PASS minimal layout, narrow menu, themes and zoom", flush=True)


if __name__ == "__main__":
    with TemporaryDirectory(prefix="mecode-views-webview-", ignore_cleanup_errors=True) as profile:
        env = {"WEBVIEW2_USER_DATA_FOLDER": profile}
        if os.environ.get("GITHUB_ACTIONS") == "true":
            # На сервере без GPU строим ту же модель через программный WebGL.
            env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = "--use-angle=swiftshader"
        with patch.dict(os.environ, env):
            browser_smoke.check = check
            browser_smoke.run(codex_fixture=CODEX, executable=os.environ.get("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
