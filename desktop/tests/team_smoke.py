"""«Команда»: руководитель делит задачу, двое делают части в копиях проекта, проверяющий сверяет. Без сети и моделей."""
import modes_fixture


def check(w):
    page, agents = w.page, w.agents
    room, project = w.chat("shop")
    run = page.locator("#mode-run")

    # Состав виден сразу, проверяющий никогда не делает части.
    w.mode("team")
    assert w.setup() == ["Claude делит задачу", "Codex делает часть 1", "DeepSeek делает часть 2", "Claude сверяет итог"], w.setup()
    w.role("reviewer", "Codex")
    assert w.setup()[1] == "Claude делает часть 1" and w.setup()[3] == "Codex сверяет итог", w.setup()
    w.role("reviewer", "Claude")
    page.locator("#mode-setup .mode-limit[data-key=workers]").select_option("3")
    assert len(w.setup()) == 5, w.setup()
    page.locator("#mode-setup .mode-limit[data-key=workers]").select_option("2")
    w.role("0", "Codex")
    w.role("1", "DeepSeek")
    assert w.setup() == ["Claude делит задачу", "Codex делает часть 1", "DeepSeek делает часть 2", "Claude сверяет итог"], w.setup()
    w.shot("setup")
    print("PASS roles", flush=True)

    # Пока план не одобрен, никто ничего не пишет. Задание можно поправить на месте.
    agents.hold("claude")
    w.send("Сделай корзину: сумма и скидка")
    w.title("Claude делит задачу")
    assert w.cards() == ["Claude now", "Codex wait", "DeepSeek wait", "Claude wait"], w.cards()
    # Пока команда не закончила, сверху «Команда» и сменить режим нельзя. Получатель и модель чата остаются: писать ему можно.
    mode = page.locator("#chat-mode")
    held = lambda: (mode.inner_text(), mode.is_disabled(), page.locator("#chat-mode-menu [aria-checked=true]").get_attribute("data-mode"))
    assert held() == ("Команда", True, "team"), held()
    assert page.locator(".composer .targets").is_visible() and page.locator("#mode-setup").is_hidden()
    agents.hold()
    w.title("План готов, проверьте задания")
    plan = run.locator(".mode-plan")
    assert "Напиши a.js с функцией суммы." in plan.inner_text() and "b.js" in plan.inner_text()
    w.shot("plan")
    plan.get_by_role("button", name="Изменить").first.click()
    plan.locator("textarea").fill("Напиши a.js с функцией суммы и проверкой.")
    w.press("Сохранить")
    w.wait("document.querySelector('#mode-run .mode-plan').textContent.includes('и проверкой')")

    # План ждёт человека, где бы ни был открыт чат: в списке, рядом с другим чатом, на доске.
    assert page.locator("#room-list .room-working.is-asking").get_attribute("title") == "План готов, проверьте задания"
    other, _ = w.chat("other")
    page.evaluate("id=>splitChat.open(id)", room)
    beside = page.locator("#split-mode-run")
    beside.get_by_role("button", name="Начать работу").wait_for()
    assert "и проверкой" in beside.inner_text()
    assert page.locator("#split-mode").inner_text() == "Команда" and page.locator("#split-mode").is_disabled(), "и во втором чате"
    w.shot("beside")
    page.evaluate("splitChat.close()")
    page.keyboard.press("Alt+4")
    page.locator(".canvas-guide").get_by_role("button", name="Понятно").click()
    page.evaluate("id=>mecodeCanvas.show(id)", room)
    window = page.locator(".canvas-window", has=page.locator(".mode-plan"))
    window.wait_for()
    assert window.get_attribute("data-state") == "ask", window.get_attribute("data-state")
    assert window.locator("[data-part=split-mode]").inner_text() == "Команда", "и на доске"
    w.shot("board")
    page.evaluate("id=>selectRoom(id)", room)
    page.reload()
    w.title("План готов, проверьте задания")
    assert held() == ("Команда", True, "team"), "после перезапуска окна тоже"

    # Оба работают одновременно, в проекте пока пусто.
    agents.hold("codex", "api")
    w.press("Начать работу")
    w.title("Codex и DeepSeek делают свои части")
    assert w.cards() == ["Claude done", "Codex now", "DeepSeek now", "Claude wait"], w.cards()
    w.wait("document.querySelector('#mode-run .mode-facts').textContent.includes('Изменено в копиях: 2 файла')")
    assert not list(project.glob("*.js"))
    w.shot("working")
    w.press("Подробнее")
    dialog = page.locator(".mode-dialog")
    assert dialog.locator(".mode-member").count() == 4 and "и проверкой" in dialog.inner_text()
    dialog.get_by_role("button", name="Закрыть").click()

    # Пауза ждёт начатых шагов. Чат тем временем свободен.
    w.press("Пауза")
    w.title("Пауза, как только закончатся текущие шаги")
    agents.hold()
    w.title("Команда на паузе")
    assert w.cards() == ["Claude done", "Codex done", "DeepSeek done", "Claude wait"], w.cards()
    w.press("Продолжить")

    # Проверяющий нашёл ошибку, исполнитель исправил её сам, вторая сверка прошла.
    card = w.result(seconds=40)
    text = card.inner_text()
    assert card.get_attribute("data-state") == "ok" and "Команда закончила" in text, text
    assert "Claude нашёл при сверке, DeepSeek исправил" in text and "Изменено: 2 файла" in text, text
    assert not list(project.glob("*.js")), "в проект правки попадают только с согласия"
    asked = agents.asked()
    assert {ask["mode"] for ask in asked if ask["who"] == "claude"} == {"dontAsk"}, "руководитель и проверяющий только читают"
    assert all(str(project) not in ask["cwd"] for ask in asked if ask["who"] == "codex"), "исполнитель работает в копии"
    w.clean()
    assert held()[0] == "Команда", "правки ждут решения"
    w.shot("result")
    w.narrow(".mode-result, .mode-list, .mode-files, .composer-routing")

    # Просмотр, перенос и возврат.
    assert "Сумма" in text and "Codex · a.js" in text, "части названы так, как их назвал руководитель: " + text
    w.press("Посмотреть изменения", "#feed .mode-result")
    dialog.locator(".mode-patch").nth(1).wait_for()
    patch = dialog.inner_text()
    assert "a.js" in patch and "+fixed" in patch and "index 0000" not in patch, patch
    w.shot("changes")
    dialog.get_by_role("button", name="Перенести в проект").click()
    w.wait("[...document.querySelectorAll('#feed .mode-result h3')].some(title=>title.textContent==='Изменения уже в проекте')")
    assert (project / "a.js").read_text("utf-8").strip() == "draft" and (project / "b.js").read_text("utf-8").strip() == "fixed"
    assert page.locator("#feed .mode-divider", has_text="Правки команды перенесены в проект").count() == 1
    w.wait("$('chat-mode-label').textContent==='Все' && !$('chat-mode').disabled")
    w.press("Вернуть как было", "#feed .mode-result")
    w.wait("[...document.querySelectorAll('#feed .mode-result h3')].some(title=>title.textContent==='Команда закончила')")
    assert not list(project.glob("*.js"))
    print("PASS plan, parallel work, pause, fix, transfer and undo", flush=True)

    # Чаты участников в списке не мешают, но открываются из подробностей.
    names = page.locator("#room-list .room-name").all_inner_texts()
    assert not any("Сумма" in name or "Руководитель" in name or "Команда" in name for name in names), names
    w.press("Подробнее", "#feed .mode-result")
    dialog.locator(".mode-member").nth(1).get_by_role("button", name="Открыть чат").click()
    w.title("Чат участника команды")
    w.shot("member")
    w.press("К задаче")
    w.wait("id=>activeId===id", room)
    print("PASS a member chat and the way back", flush=True)


if __name__ == "__main__":
    modes_fixture.run(check)
