"""Снежок в настоящем окне: сам летит только на стартовом экране, не поверх чата и не поверх «Штаба»."""
from pathlib import Path

import browser_smoke
from shtab_smoke import wait_for

SHOTS = Path("target/window-tests")
SEEN = "() => { const seen = window.flights; window.flights = 0; return seen; }"


def check(page, folder, _url):
    page.set_default_timeout(8000)
    SHOTS.mkdir(parents=True, exist_ok=True)
    wait_for(page, "typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    # Случай с нулём даёт самые короткие паузы: первый бросок через 7 секунд, следующий через 24.
    page.evaluate("""() => {
      Math.random = () => 0;
      window.flights = 0;
      const look = () => { const play = document.querySelector('.snowplay'); if (play && !play.hidden && play.checkVisibility()) flights++; requestAnimationFrame(look); };
      look();
      setDesktopPreference('holiday', false);
      setDesktopPreference('holiday', true);
    }""")
    page.evaluate("f => createQuickChat(f)", str(folder))
    page.wait_for_timeout(9500)
    assert page.evaluate(SEEN) > 5, "на стартовом экране снежок должен лететь, иначе проверка ничего не ловит"
    print("PASS start screen throws", flush=True)

    # «Штаб» открыли, когда снежок уже в воздухе или снеговик замахнулся.
    for pause in (60, 330):
        page.wait_for_timeout(1500)
        man = page.locator(".snowman").bounding_box()
        page.mouse.click(man["x"] + man["width"] / 2, man["y"] + man["height"] / 2)
        page.wait_for_timeout(pause)
        page.evaluate("document.querySelector('#nav-shtab').click()")
        page.locator("#shtab-panel").wait_for()
        page.wait_for_timeout(80)
        page.evaluate(SEEN)
        page.wait_for_timeout(1500)
        assert page.evaluate(SEEN) == 0, ("снежок над «Штабом»", pause)
        page.evaluate("document.querySelector('#nav-shtab').click()")
        page.locator("#shtab-panel").wait_for(state="hidden")
    page.evaluate("document.querySelector('#nav-shtab').click()")
    page.wait_for_timeout(26000)
    assert page.evaluate(SEEN) == 0, "снежок над «Штабом»"
    page.evaluate("document.querySelector('#nav-shtab').click()")
    print("PASS nothing flies over Shtab", flush=True)

    # Чат с сообщениями: агент отключён, поэтому ответ не придёт, но стартовый экран уйдёт.
    # Снежок в воздухе, когда уходит первое сообщение, поверх переписки не долетает: остаётся только осыпь сугроба.
    page.locator("#draft").fill("Привет")
    page.locator("#draft").press("Enter")
    page.locator(".message").first.wait_for()
    page.wait_for_timeout(2500)
    page.evaluate(SEEN)
    page.wait_for_timeout(26000)
    page.screenshot(path=str(SHOTS / "snowball-chat.png"))
    assert page.evaluate(SEEN) == 0, "снежок над чатом"
    print("PASS nothing flies over the chat", flush=True)


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run()
