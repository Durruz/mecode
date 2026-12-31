"""«С проверкой», «Команда» и «Автопилот» в английском окне: подписи, ошибки, итоги и инструкции агентам без русских слов."""
import modes_fixture
from english_smoke import CUT, LEFT


def check(w):
    page, agents, found = w.page, w.agents, {}

    def look(place):
        left, cut = page.evaluate(LEFT, w.folder.name.lower()), page.evaluate(CUT)
        if left or cut:
            found[place] = {"по-русски": left, "не помещается": cut}
        w.shot(place)

    def bottom():
        page.wait_for_timeout(200)
        page.evaluate("$('feed-scroll').scrollTop=1e6")

    w.chat("shop")
    page.locator("#chat-mode").click()
    look("menu")
    page.keyboard.press("Escape")

    # With review: роли, вопрос, итог, сбой.
    w.mode("pair")
    look("pair-setup")
    for card in ("doer", "reviewer"):
        page.locator(f'#mode-setup .mode-card[data-key="{card}"]').click()
        look(f"pair-{card}")
        page.keyboard.press("Escape")
    agents.hold("claude", "codex")
    w.send("Write a function total: the sum of a list. ASK first")
    w.title("Claude is working")
    look("pair-working")
    agents.hold()
    w.title("Claude is waiting for your reply")
    bottom()
    look("pair-question")
    w.answer("Blue")
    assert "Done and reviewed" in w.result().inner_text()
    look("pair-result")
    w.send("CRASH")
    w.result(2)
    bottom()
    look("pair-failed")

    # Team: план, работа, подробности, правки, перенос.
    w.mode("team")
    look("team-setup")
    for card in ("lead", "0", "reviewer"):
        page.locator(f'#mode-setup .mode-card[data-key="{card}"]').click()
        look(f"team-{card}")
        page.keyboard.press("Escape")
    w.send("Make a cart with a discount")
    w.title("The plan is ready, check the tasks")
    page.locator("#mode-run .mode-plan").get_by_role("button", name="Edit").first.click()
    look("team-plan")
    w.press("Cancel")
    agents.hold("codex", "api")
    w.press("Start work")
    w.title("Codex and DeepSeek are working on their parts")
    look("team-working")
    w.press("Details")
    dialog = page.locator(".mode-dialog")
    dialog.locator("details").evaluate_all("all=>all.forEach(details=>details.open=true)")
    page.wait_for_timeout(300)
    look("team-details")
    dialog.get_by_role("button", name="Close").click()
    w.press("Pause")
    w.title("Will pause when the current steps finish")
    agents.hold()
    w.title("The team is paused")
    look("team-paused")
    w.press("Continue")
    assert "The team finished" in w.result(3, seconds=40).inner_text()
    bottom()
    look("team-result")
    w.press("View changes", "#feed .mode-result")
    dialog.locator(".mode-patch").nth(1).wait_for()
    look("team-changes")
    dialog.get_by_role("button", name="Move to the project").click()
    w.wait("[...document.querySelectorAll('#feed .mode-result h3')].some(title=>title.textContent==='The changes are in the project')")
    look("team-applied")

    # Autopilot: доступ, пауза, сбой, остановка, итог.
    w.mode("autopilot")
    look("pilot-setup")
    page.locator('#mode-setup .mode-card[data-key="agent"]').click()
    look("pilot-role")
    page.keyboard.press("Escape")
    agents.hold("claude")
    w.send("Make three files")
    w.title("Claude is working towards the goal")
    w.press("Pause")
    agents.hold()
    w.title("Autopilot is paused")
    look("pilot-paused")
    w.press("Continue")
    assert "Goal reached" in w.result(4).inner_text()
    bottom()
    look("pilot-result")
    w.mode("autopilot")
    w.send("CRASH")
    w.title("Something failed, the agent will try again")
    look("pilot-retry")
    w.press("Stop")
    assert "Autopilot was stopped" in w.result(5).inner_text()
    look("pilot-stopped")
    page.locator("#open-inbox").click()
    look("inbox")
    page.keyboard.press("Escape")
    page.locator("#inbox-dialog").wait_for(state="hidden")
    w.clean()

    russian = {ask["who"]: ask for ask in agents.asked() if any("а" <= letter.lower() <= "я" for letter in ask["system"] + ask["prompt"])}
    assert not russian, russian
    for place, what in found.items():
        print(place, what, flush=True)
    assert not found, list(found)
    print("PASS three modes in the English window", flush=True)


if __name__ == "__main__":
    modes_fixture.run(check, english=True)
