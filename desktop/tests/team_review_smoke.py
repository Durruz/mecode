"""«Команда», когда всё идёт не гладко: замечания остались, сбой, стоп, предел, папка без Git, перезагрузка окна."""
import modes_fixture


def check(w):
    page, agents = w.page, w.agents
    room, project = w.chat("shop", git=False)
    (project / "notes.txt").write_text("черновик человека", encoding="utf8")

    # Проверяющий недоволен до конца: два исправления, потом решает человек.
    w.mode("team")
    w.send("Корзина, которая НЕ ПОДХОДИТ")
    w.title("План готов, проверьте задания")
    w.press("Начать работу")
    card = w.result(seconds=60)
    text = card.inner_text()
    assert card.get_attribute("data-state") == "open" and "замечания остались" in text and "скидка не учитывает пустую корзину" in text, text
    w.shot("remarks")
    rounds = len(agents.asked())
    w.press("Исправить ещё раз", "#feed .mode-result")
    w.wait("document.querySelector('#mode-run .mode-card')")
    w.wait("![...document.querySelectorAll('#mode-run .mode-card')].length&&document.querySelector('#feed .mode-result')", seconds=60)
    assert len(agents.asked()) == rounds + 2, "одно исправление и одна сверка"
    # Спорную работу человек может взять как есть: папка без Git, его собственный файл на месте.
    w.press("Перенести как есть", "#feed .mode-result")
    w.wait("[...document.querySelectorAll('#feed .mode-result h3')].some(title=>title.textContent==='Изменения уже в проекте')")
    assert sorted(path.name for path in project.iterdir()) == ["a.js", "b.js", "notes.txt"], list(project.iterdir())
    assert (project / "notes.txt").read_text("utf-8") == "черновик человека"
    print("PASS remarks, one more fix and a folder without Git", flush=True)

    # Стоп посреди работы, потом продолжение с того же места.
    room, project = w.chat("stop")
    w.mode("team")
    w.send("Вторая корзина")
    w.title("План готов, проверьте задания")
    agents.hold("codex", "api")
    w.press("Начать работу")
    w.title("Codex и DeepSeek делают свои части")
    page.reload()
    w.wait("typeof connected !== 'undefined' && connected && document.querySelector('#mode-run .mode-card')")
    w.title("Codex и DeepSeek делают свои части")
    w.press("Стоп")
    stopped = w.result()
    assert "Команда остановлена" in stopped.inner_text(), stopped.inner_text()
    w.shot("stopped")
    agents.hold()
    w.press("Продолжить", "#feed .mode-result")
    w.wait("[...document.querySelectorAll('#feed .mode-result h3')].some(title=>title.textContent==='Команда закончила')", seconds=60)
    print("PASS reload, stop and continuation", flush=True)

    # Сбой исполнителя назван в итоге, остальная работа не пропала.
    room, project = w.chat("crash")
    w.mode("team")
    w.send("Третья корзина")
    w.title("План готов, проверьте задания")
    page.locator("#mode-run .mode-plan").get_by_role("button", name="Изменить").last.click()
    page.locator("#mode-run .mode-plan textarea").fill("СБОЙ на сервере")
    w.press("Сохранить")
    w.wait("document.querySelector('#mode-run .mode-plan').textContent.includes('СБОЙ')&&!document.querySelector('#mode-run .mode-plan textarea')")
    w.press("Начать работу")
    failed = w.result(seconds=60)
    text = failed.inner_text()
    assert "Команда остановилась" in text and "Codex · a.js" in text and "Перенести как есть" in text, text
    w.shot("failed")

    # Предел ответов: команда ждёт решения, кнопка поднимает предел и продолжает.
    room, project = w.chat("limit")
    page.evaluate("async()=>{keepTeamRun(await settingInvoke('start_team',{roomId:activeId,goal:'Четвёртая корзина',mode:{...teamChoice(),kind:'team',turns:3},attachments:[]}))}")
    w.title("План готов, проверьте задания")
    w.press("Начать работу")
    w.title("Команда дошла до предела", 40)
    w.shot("limit")
    w.press("Продолжить с новым пределом")
    assert "Команда закончила" in w.result(seconds=60).inner_text()
    print("PASS failure and limit", flush=True)


if __name__ == "__main__":
    modes_fixture.run(check)
