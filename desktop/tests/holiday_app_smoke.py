"""Новогоднее оформление в собранной программе: игра на стартовом экране, отправка сообщения во время катания, переписка и новый чат. Без сети и модели."""
import os
from pathlib import Path

import browser_smoke
from clay_smoke import CLI
from holiday_play_smoke import BALL, BODY, HAT, HEIGHTS, MAN

# Что видно: стартовый экран, персонаж, какой из двух снеговиков, держит ли рука шар.
SCENE = """()=>{const shown=s=>Boolean(document.querySelector(s)?.checkVisibility());
    return {home:Boolean(document.querySelector('main .home-idle')),critter:shown('.critter'),pixels:shown('main > .snowman .snowman-pixels'),soft:shown('main > .snowman .snowman-soft'),held:document.querySelectorAll('.snow-grip .is-held').length}}"""
START = {"home": True, "critter": True, "pixels": True, "soft": False, "held": 0}
CHAT = {"home": False, "critter": False, "pixels": False, "soft": True, "held": 0}


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    shots = Path("target/window-tests")
    shots.mkdir(parents=True, exist_ok=True)

    def wait(expr, title):
        for _ in range(200):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(50)
        raise AssertionError((title, errors, page.evaluate(SCENE)))

    page.locator("#chat-mode").wait_for(state="attached")  # окно сначала открывает пустую страницу
    wait("typeof connected !== 'undefined' && connected && providerInfo.get('claude')?.enabled", "связь")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.set_viewport_size({"width": 1280, "height": 800})
    page.evaluate("chooseDesign('clay');setDesktopPreference('colorMode','dark');setDesktopPreference('holiday',true)")
    page.wait_for_timeout(600)
    assert page.evaluate(SCENE) == START, page.evaluate(SCENE)
    mouse = page.mouse

    def roll(start, end):
        at = page.locator("#composer").bounding_box()
        x, y, stop = at["x"] + at["width"] * start, at["y"] - 6, at["x"] + at["width"] * end
        mouse.move(x, y)
        mouse.down()
        while x > stop:
            x -= 8
            mouse.move(x, y)
        page.wait_for_timeout(150)
        return x

    def heights(*parts):
        return page.evaluate(HEIGHTS, ["#composer", list(parts)])

    # Шар растёт под курсором, позади колея.
    x = roll(.6, .3)
    ball = page.evaluate(BALL)
    assert ball and abs(ball["x"] - x) < 6 and ball["size"] > 20 and heights(.45)[0] < 3.5, (ball, x, heights(.45))
    page.screenshot(path=str(shots / "holiday-app-ball.png"))
    mouse.up()
    wait("document.querySelector('.snowplay').hidden", "снег улёгся")
    # Шапка и сборка снеговика.
    man = page.evaluate(MAN)
    mouse.click(*page.evaluate(BODY))
    page.wait_for_timeout(900)
    assert page.evaluate(HAT) and page.evaluate(MAN).strip("|") == ""
    mouse.click(*page.evaluate(BODY))
    page.wait_for_timeout(1500)
    assert not page.evaluate(HAT) and page.evaluate(MAN) == man
    print("PASS шар и персонаж в окне программы", flush=True)

    # Сообщение уходит, пока шар в руке: жест прерван, стартовый экран сменился перепиской.
    page.evaluate("composerAgent=homeTarget='claude'")
    page.locator("#draft").fill("Посчитай сумму заказа")
    page.locator("#draft").focus()
    mouse.click(*page.evaluate(BODY))  # персонаж в шапке: после возвращения сцена должна начаться сначала
    page.wait_for_timeout(900)
    roll(.6, .4)
    page.keyboard.press("Enter")
    wait("!document.querySelector('main .home-idle') && !$('turn-activity').hidden", "переписка")
    mouse.up()
    page.wait_for_timeout(700)
    assert page.evaluate(SCENE) == CHAT, page.evaluate(SCENE)
    card, stands = page.evaluate("()=>['#composer','main > .snowman'].map(s=>document.querySelector(s).getBoundingClientRect()).map((r,i)=>i?r.bottom:r.top)")
    # Строка о работе агента не полка: снеговик остаётся на снегу.
    assert -20 < stands - card < 7, (card, stands)
    page.screenshot(path=str(shots / "holiday-app-chat.png"))
    (folder.parent / "go").touch()
    wait("$('turn-activity').hidden && $('feed').innerText.includes('Строка ответа 30.')", "ответ")
    page.wait_for_timeout(300)
    top, stands = page.evaluate("()=>[$('composer').getBoundingClientRect().top,document.querySelector('main > .snowman').getBoundingClientRect().bottom]")
    assert -20 < stands - top < 7, (top, stands)
    # В переписке снег катают так же.
    x = roll(.6, .35)
    ball = page.evaluate(BALL)
    assert ball and abs(ball["x"] - x) < 6, (ball, x)
    mouse.up()
    print("PASS отправка во время катания и переписка", flush=True)

    # Новый чат: снова пиксельная сцена, с начала.
    page.evaluate("selectRoom(null)")
    page.wait_for_timeout(500)
    assert page.evaluate(SCENE) == START and not page.evaluate(HAT) and page.evaluate(MAN) == man, page.evaluate(SCENE)
    assert not errors, errors
    print("PASS новый чат начинает сцену сначала", flush=True)


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
