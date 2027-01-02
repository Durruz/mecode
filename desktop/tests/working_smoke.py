"""«Сейчас работают»: кнопка появляется, когда кто-то занят или ждёт человека, список показывает кто и чем занят, «Стоп» и «Открыть» действуют."""
import json
import os
from pathlib import Path

from playwright.sync_api import expect

import agent_steps_smoke
import browser_smoke
from claude_fixture import INPUT

# Что ответить, агент читает из файла рядом с собой: «/имя» ждёт появления файла с этим именем.
CLI = agent_steps_smoke.CLI.split("const STEPS")[0].replace(
    "for line in STEPS.lines()", 'for line in std::fs::read_to_string(home.join("script.txt")).unwrap_or_default().lines()') + INPUT
END = {"type": "result", "is_error": False, "modelUsage": {"m": {"contextWindow": 1000000}}}
QUESTION = 'Нужно выбрать.\n\n```mecode-question\n{"question":"Какой цвет взять?","options":["Синий","Зелёный"]}\n```'


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.set_default_timeout(12000)
    page.emulate_media(reduced_motion="reduce")
    shots = Path("target/window-tests")
    use, say = agent_steps_smoke.use, agent_steps_smoke.say

    def wait(expression, arg=None):
        for _ in range(150):
            if page.evaluate(expression, arg):
                return
            page.wait_for_timeout(80)
        raise AssertionError((expression, errors, page.locator("#inline-error").inner_text(), page.locator(".working-hub").get_attribute("title"), page.locator("#feed").inner_text()[-300:]))

    def script(*steps):
        (folder.parent / "script.txt").write_text("\n".join(step if isinstance(step, str) else json.dumps(step, ensure_ascii=False) for step in (*steps, END)), "utf8")

    def start(title, *steps):
        script(*steps)
        room = page.evaluate("folder=>createQuickChat(folder)", str(folder))
        page.evaluate("changeComposerTarget('claude')")
        page.evaluate("([id,title])=>request(roomPath(id),'PATCH',{title})", [room, title])
        page.locator("#draft").fill("Начни")
        page.locator("#send").click()
        return room

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected && providerInfo.get('claude')?.enabled")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.set_viewport_size({"width": 1360, "height": 860})
    page.evaluate("chooseDesign('clay')")
    hub, menu = page.locator(".working-hub"), page.locator("#working-now")
    assert hub.is_hidden(), "никто не работает, и кнопки нет"

    first = start("Тесты корзины", use("1", "Bash", command="cargo test --workspace", description="Прогнать тесты ядра"), "/one", say("Тесты прошли."))
    wait("id=>rooms.get(id).busy.length&&turnEntry(id,'claude')?.action", first)
    second = start("Правки сайта", use("1", "Read", file_path=str(folder / "index.html")), "/two", say("Готово."))
    wait("id=>rooms.get(id).busy.length&&turnEntry(id,'claude')?.action", second)
    hub.wait_for()
    wait("document.querySelector('.working-hub').title.includes('Работают 2')")
    assert not hub.evaluate("button=>button.hasAttribute('data-waits')")
    hub.click()
    rows = menu.locator(".work-now")
    expect(rows).to_have_count(2)
    assert page.locator("dialog[open]").count() == 0, "список открывается без отдельного окна"
    texts = rows.all_inner_texts()
    assert any("Тесты корзины" in text and "Прогнать тесты ядра" in text for text in texts), texts
    assert any("Правки сайта" in text and "index.html" in text for text in texts), texts
    assert all("Claude" in text and any(mark in text for mark in (" с", ":")) for text in texts), texts
    page.screenshot(path=str(shots / "working.png"))

    # «Открыть» ведёт в чат, «Стоп» останавливает только его.
    rows.filter(has_text="Тесты корзины").get_by_role("button", name="Открыть").click()
    wait("id=>activeId===id", first)
    assert menu.is_hidden()
    hub.click()
    rows.filter(has_text="Правки сайта").get_by_role("button", name="Стоп").click()
    wait("id=>!rooms.get(id).busy.length", second)
    wait("()=>document.querySelectorAll('#working-now .work-now').length===1")
    assert page.evaluate("id=>rooms.get(id).busy.length", first) == 1
    page.keyboard.press("Escape")

    # Кто ждёт ответа, стоит первым, и кнопка это говорит.
    third = start("Выбор темы", "/three", say(QUESTION))
    page.evaluate("id=>selectRoom(id)", first)
    (folder.parent / "three").touch()
    wait("id=>!rooms.get(id).busy.length", third)
    wait("document.querySelector('.working-hub').title.includes('ждёт вас 1')")
    assert "Работает 1" in hub.get_attribute("title") and hub.evaluate("button=>button.hasAttribute('data-waits')")
    hub.click()
    assert "Выбор темы" in rows.first.inner_text() and rows.first.get_by_role("button", name="Стоп").is_hidden(), rows.all_inner_texts()
    page.screenshot(path=str(shots / "working-waits.png"))
    page.keyboard.press("Escape")
    (folder.parent / "one").touch()
    wait("id=>!rooms.get(id).busy.length", first)
    wait("!document.querySelector('.working-hub').title.includes('Работает')")
    print("PASS who works, who waits, open and stop from one short list", flush=True)

    script(say("Беру синий."))
    page.evaluate("id=>selectRoom(id)", third)
    page.locator("#draft").fill("Синий")
    page.locator("#send").click()
    wait("id=>!rooms.get(id).busy.length&&[...messagesFor(id).values()].some(m=>m.text==='Беру синий.')", third)
    wait("document.querySelector('.working-hub').hidden")
    assert not errors, errors
    print("PASS the button leaves when nobody works or waits", flush=True)


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
