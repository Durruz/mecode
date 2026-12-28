"""«Автопилот»: один агент идёт к цели шаг за шагом. Пауза, сообщение посреди работы, вопрос, сбой, предел и очередь целей."""
import modes_fixture


def check(w):
    page, agents = w.page, w.agents
    room, project = w.chat("site")
    run, state = page.locator("#mode-run"), "rooms.get(activeId).persistent"

    # Настройка: Claude не запускает команды, пока ему не разрешат. Кнопка рядом с предупреждением это исправляет.
    w.mode("autopilot")
    assert w.setup() == ["Цель напишите ниже", "Claude работает шаг за шагом", "Финиш когда цель достигнута"], w.setup()
    w.allow("Claude не сможет запускать команды и проверки.", "Разрешить команды")
    assert page.evaluate("effectivePermission(rooms.get(activeId).agents.claude,rooms.get(activeId),'claude')") == "auto"
    limits = page.locator("#mode-setup .mode-limit").all_inner_texts()
    assert page.locator("#mode-setup .mode-limit[data-key=minutes]").input_value() == "120", limits
    w.shot("setup")

    # Пауза даёт шагу закончиться, продолжение начинает следующий.
    agents.hold("claude")
    w.send("Сделай три файла")
    w.title("Claude идёт к цели")
    assert w.cards() == ["Цель ", "Claude now", "Финиш wait"], w.cards()
    w.press("Пауза")
    agents.hold()
    w.title("Автопилот на паузе")
    w.wait("!rooms.get(activeId).busy.length")
    assert page.evaluate(state + ".steps") == ["записан step-1.txt."] and "Шаг 1 из 50" in run.inner_text()
    w.shot("paused")
    agents.hold("claude")
    w.press("Продолжить")
    w.title("Claude идёт к цели")
    # Сообщение посреди шага работу не обрывает.
    w.send("УЧТИ: имена файлов латиницей")
    w.wait("[...document.querySelectorAll('#feed .message.user')].some(el=>el.textContent.includes('латиницей'))")
    agents.hold()
    card = w.result()
    text = card.inner_text()
    assert card.get_attribute("data-state") == "ok" and "Цель достигнута" in text and "Три файла на месте" in text, text
    assert "step-1.txt" in text and "Изменено: 3 файла" in text, text
    assert run.is_hidden() and sorted(path.name for path in project.glob("step-*")) == ["step-1.txt", "step-2.txt", "step-3.txt"]
    assert page.locator("#chat-mode-label").inner_text() == "Обычный", "следующее сообщение — обычное"
    w.clean()
    w.shot("result")
    w.narrow(".mode-result, .mode-list, .mode-files, .composer-routing")
    print("PASS pause, message in the middle and result", flush=True)

    # «Новая цель» возвращает режим. Вопрос агента ждёт ответа, потом работа идёт сама.
    w.press("Новая цель", "#feed .mode-result")
    w.wait("$('chat-mode-label').textContent==='Автопилот'")
    w.send("Сделай три файла, но сначала СПРОСИ меня")
    w.title("Claude ждёт вашего ответа")
    w.shot("question")
    w.answer("Синий")
    text = w.result(2).inner_text()
    assert "Цель достигнута" in text and "Нужно решение" not in text, "вопрос — не сделанный шаг: " + text

    # «Стоп» посреди шага: итог назван остановкой, а не успехом.
    agents.hold("claude")
    w.press("Новая цель", "#feed .mode-result")
    w.send("Долгая работа")
    w.title("Claude идёт к цели")
    w.press("Стоп")
    agents.hold()
    stopped = w.result(3)
    assert stopped.get_attribute("data-state") == "stopped" and "Автопилот остановлен" in stopped.inner_text(), stopped.inner_text()

    # После сбоя следующая попытка не сразу: виден отсчёт.
    w.press("Попробовать ещё раз", "#feed .mode-result")
    assert page.locator("#draft").input_value() == "Долгая работа"
    w.send("СБОЙ на сервере")
    w.title("Сбой, агент попробует ещё раз")
    assert "повтор через" in run.inner_text(), run.inner_text()
    w.shot("retry")
    w.press("Стоп")
    w.result(4)
    print("PASS question, stop and retry", flush=True)

    # Модель через API: своего длинного режима у неё нет, шаги ведёт Mecode. Предел шагов продлевается, цели идут по очереди.
    room, project = w.chat("api")
    w.mode("autopilot")
    w.role("agent", "DeepSeek")
    w.allow("DeepSeek не видит файлы проекта.", "Разрешить правки")
    page.locator("#mode-setup .mode-limit[data-key=queue]").click()
    page.locator("#mode-setup .mode-queue").fill("Напиши документацию")
    page.evaluate("modeSave(pilotChoiceKey,{...pilotChoice(),steps:10})")
    w.shot("api-setup")
    agents.hold("api")
    w.send("Собери страницу")
    w.title("DeepSeek идёт к цели")
    assert "потом ещё 1 цель" in run.inner_text(), run.inner_text()
    agents.hold()
    text = w.result().inner_text()
    assert "Цель достигнута" in text and "DeepSeek" in text, text
    assert page.evaluate(state + ".completed.length") == 2 and page.evaluate(state + ".agent") == w.api
    asked = [ask for ask in agents.asked() if ask["who"] == "api"]
    assert len(asked) >= 4 and all("write_file" in ask["tools"] and ask["key"] is None for ask in asked), asked
    assert "Уже сделано:\n1. записан step-1.txt." in asked[1]["prompt"], "модель без памяти получает журнал шагов"
    assert page.evaluate("rooms.get(activeId).default_target") == w.api, "чат остаётся за тем же агентом"

    # Предел шагов: работа ждёт, а кнопка даёт ещё столько же.
    w.mode("autopilot")
    page.evaluate("modeSave(pilotChoiceKey,{...pilotChoice(),steps:10})")
    page.evaluate("async()=>{await request(roomPath(activeId,'/persistent'),'POST',{agent:pilotChoice().agent,objective:'Ещё три файла',max_rounds:2,max_minutes:30})}")
    w.title("Автопилот дошёл до предела")
    w.shot("limit")
    w.press("Дать ещё столько же шагов")
    assert "Цель достигнута" in w.result(2).inner_text()

    # Уведомления ведут в чат и не считают паузы ошибками.
    page.locator("#open-inbox").click()
    page.locator(".inbox-row[data-kind=done]").first.wait_for()
    rows = page.locator(".inbox-row").all_inner_texts()
    assert any("Цель достигнута" in row for row in rows), rows
    page.locator("#inbox-dialog").get_by_role("button", name="Закрыть").click()
    print("PASS an API model, the queue, the limit and the inbox", flush=True)


if __name__ == "__main__":
    modes_fixture.run(check)
