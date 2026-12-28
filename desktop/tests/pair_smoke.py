"""«С проверкой»: один агент делает, второй проверяет только на чтение, первый исправляет. Без сети и моделей."""
import modes_fixture


def check(w):
    page, agents = w.page, w.agents
    room, project = w.chat("shop")

    # Режим выбирается в меню, сразу видно, кто что делает и сколько это займёт.
    w.mode("pair")
    assert w.setup() == ["Claude делает", "Codex проверяет", "Claude исправляет"], w.setup()
    setup = page.locator("#mode-setup")
    assert "На задачу уйдёт от 2 до 4 ответов" in setup.inner_text() and page.locator("#composer .targets").is_hidden()
    # Тот же агент на обеих ролях невозможен: роли меняются местами. Проверять умеет и модель через API.
    w.role("doer", "Codex")
    assert w.setup() == ["Codex делает", "Claude проверяет", "Codex исправляет"], w.setup()
    w.role("reviewer", "DeepSeek")
    assert w.setup()[1] == "DeepSeek проверяет", w.setup()
    w.role("doer", "Claude")
    w.role("reviewer", "Codex")
    w.shot("setup")
    print("PASS mode and roles", flush=True)

    agents.hold("claude", "codex")
    w.send("Напиши функцию total: сумма чисел из списка")
    w.title("Claude делает")
    run = page.locator("#mode-run")
    w.wait("!$('draft').value")
    assert "Проверка 1 из 2" in run.inner_text(), run.inner_text()
    assert w.cards() == ["Claude now", "Codex wait", "Claude wait"], w.cards()
    # Обычная карточка хода не повторяет то же самое, но её можно открыть.
    assert page.locator("#turn-activity .turn-card, #turn-activity > *").count() == 0 or page.locator("#turn-activity").is_hidden()
    w.shot("working")
    agents.hold("codex")
    w.title("Codex проверяет работу Claude")
    assert w.cards() == ["Claude done", "Codex now", "Claude wait"], w.cards()
    agents.hold("claude")
    w.title("Claude исправляет 2 замечания")
    notes = page.locator("#feed .mode-notes").first
    assert "2 замечания" in notes.inner_text() and "Пустой список даёт NaN" in notes.inner_text()
    w.shot("fixing")
    agents.hold()
    card = w.result()
    text = card.inner_text()
    assert run.is_hidden() and card.get_attribute("data-state") == "ok" and "Готово и проверено" in text, text
    assert "Изменено: 1 файл" in text and "total.js" in text and "2 проверки" in text, text
    assert "Claude: название задано в задаче" in text, "возражение и согласие видны в итоге"
    w.clean()
    assert page.locator("#feed .mode-divider").all_inner_texts() == ["Проверка 1 из 2", "Исправление замечаний", "Проверка 2 из 2"]
    assert (project / "total.js").read_text("utf-8").strip() == "fixed"
    codex = [ask for ask in agents.asked() if ask["who"] == "codex"]
    assert len(codex) == 2 and all(ask["mode"] == "read-only" and ask["schema"] for ask in codex), [ask["mode"] for ask in codex]
    w.shot("result")
    w.narrow(".mode-result, .mode-list, .mode-board, #mode-setup, .composer-routing")
    print("PASS work, review, fixes and result", flush=True)

    # После перезагрузки окна карточка и режим на месте.
    page.reload()
    w.wait("typeof connected !== 'undefined' && connected && document.querySelector('#feed .mode-result')")
    w.wait("$('chat-mode-label').textContent==='С проверкой'")

    # «Стоп» заканчивает обоих.
    agents.hold("claude")
    w.send("Ещё одна задача")
    w.title("Claude делает")
    w.press("Стоп")
    w.wait("id=>!rooms.get(id).busy.length&&rooms.get(id).pair.stage==='stopped'", room)
    assert run.is_hidden() and page.locator("#feed .mode-result").count() == 1
    agents.hold()

    # Вопрос исполнителя не обрывает работу: после ответа она идёт дальше.
    w.send("СПРОСИ меня про цвет")
    w.title("Claude ждёт вашего ответа")
    assert w.cards()[0] == "Claude warn", w.cards()
    w.shot("question")
    w.answer("Синий")
    assert "Готово и проверено" in w.result(2).inner_text()

    # Сбой назван словами, работу можно начать заново.
    w.send("СБОЙ сервера")
    failed = w.result(3)
    assert "Проверка остановлена" in failed.inner_text() and "не смог закончить" in failed.inner_text(), failed.inner_text()
    w.shot("failed")
    print("PASS stop, question and failure", flush=True)

    # Модель через API в обеих ролях. Файлы ей открывают прямо здесь: без них она ничего не сделала бы.
    w.role("doer", "DeepSeek")
    w.allow("DeepSeek не видит файлы проекта.", "Разрешить правки")
    for doer, reviewer in (("DeepSeek", "Claude"), ("Codex", "DeepSeek")):
        w.role("doer", doer)
        w.role("reviewer", reviewer)
        done = page.locator("#feed .mode-result").count()
        w.send(f"Задача для {doer}")
        text = w.result(done + 1).inner_text()
        assert "Готово и проверено" in text and f"{doer} сделал, {reviewer} проверил" in text, text
    print("PASS an API model works and reviews", flush=True)

    # Обычный режим возвращается одним выбором.
    w.mode("single")
    w.wait("$('chat-mode-label').textContent==='Обычный'")
    assert page.locator("#mode-setup").is_hidden() and page.locator("#composer .targets").is_visible()
    print("PASS return to the ordinary mode", flush=True)


if __name__ == "__main__":
    modes_fixture.run(check)
