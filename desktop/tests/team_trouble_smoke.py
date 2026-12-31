"""Сбой исполнителя «Команды»: второй работает дальше, а сорвавшуюся часть отдают другой модели прямо на карточке."""
import modes_fixture


def check(w):
    page, agents = w.page, w.agents
    room, project = w.chat("shop")
    run = page.locator("#mode-run")
    w.mode("team")
    access = lambda place="#mode-setup": page.locator(f"{place} .mode-access").evaluate_all("items=>items.map(item=>[item.dataset.level,item.textContent])")
    assert access() == [["read", "Только чтение"], ["full", "Полный доступ"], ["edits", "Правки в копии"], ["read", "Только чтение"]], access()
    page.locator('#mode-setup .mode-card[data-key="reviewer"]').click()
    page.locator("#composer-role-panel [data-key=watch]").select_option("auto")
    page.keyboard.press("Escape")
    assert access()[3] == ["auto", "Чтение и проверки"], access()
    w.shot("access")

    w.send("Сделай корзину: сумма и скидка")
    w.title("План готов, проверьте задания")
    run.locator(".mode-plan").get_by_role("button", name="Изменить").first.click()
    run.locator(".mode-plan textarea").fill("СБОЙ: напиши a.js с функцией суммы.")
    w.press("Сохранить")
    w.wait("document.querySelector('#mode-run .mode-plan').textContent.includes('СБОЙ')")

    # Codex сорвался, DeepSeek ещё работает: решать можно сразу, никого не останавливая.
    agents.hold("api")
    w.press("Начать работу")
    trouble = run.locator(".mode-trouble")
    trouble.get_by_text("Сервис не принял запрос").wait_for()
    assert w.cards()[1:3] == ["Codex warn", "DeepSeek now"], w.cards()
    text = trouble.inner_text()
    assert "Сделанные правки сохранены: a.js" in text and trouble.get_by_role("button", name="Повторить").is_visible() and trouble.get_by_role("button", name="Отдать другим").is_visible(), text
    w.shot("failed")
    member = lambda: page.evaluate("()=>[...workflowRunsByRoom.values()].find(run=>run.team).team.tasks[2].result.room")
    busy = member()
    trouble.get_by_role("button", name="Сменить модель").click()
    names = trouble.locator("[data-key=agent] option").all_inner_texts()
    assert "Claude" not in names, f"проверяющий сам себе часть не делает: {names}"
    trouble.locator("[data-key=agent]").select_option(label="DeepSeek")
    w.shot("swap")
    trouble.get_by_role("button", name="Запустить с этой моделью").click()
    w.wait("()=>[...document.querySelectorAll('#mode-run .mode-card')].slice(1,3).every(card=>card.dataset.state==='now'&&card.textContent.includes('DeepSeek'))")
    assert member() == busy, "тот, кто работал, продолжает в своём чате"
    agents.hold()
    card = w.result(seconds=40)
    assert card.get_attribute("data-state") == "ok", card.inner_text()
    asked = agents.asked()
    again = [ask for ask in asked if "начинал другой исполнитель" in ask["prompt"]]
    assert len(again) == 1 and again[0]["who"] == "api" and "HTTP 400" in again[0]["prompt"] and "a.js" in again[0]["prompt"].split("начинал другой")[1], again
    review = [ask["mode"] for ask in asked if ask["who"] == "claude" and "MECODE_REVIEW: PASS" in ask["prompt"]]
    lead = [ask["mode"] for ask in asked if ask["who"] == "claude" and "Раздели работу между исполнителями" in ask["prompt"]]
    assert set(review) == {"auto"} and set(lead) == {"dontAsk"}, ("доступ на карточке — тот, что ушёл агенту", review, lead)
    w.shot("done")
    print("PASS failed worker, new model in place, access as shown", flush=True)


if __name__ == "__main__":
    modes_fixture.run(check)
