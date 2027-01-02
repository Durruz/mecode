"""Проверка привязки поручений и ответов в реальном окне с локальным исполнителем."""
from pathlib import Path

import browser_smoke
from shtab_smoke import open_tab, wait_for


# Обе комнаты временные. Первый ответ выдаётся только после отправки второго
# сообщения, даже если WebView или тестовый компьютер работают медленно.
FIXTURE = r'''
import json, re, sys, time
from pathlib import Path

assert "--fixture" in sys.argv
text = sys.stdin.buffer.read().decode("utf8")
# Без постоянного сеанса Mecode добавляет историю перед текущим поручением.
marker = re.findall(r"АЛЬФА|БЕТА|Синий|Подобрать цвет|Написать только заголовок|Включить стоимость", text)[-1]
if marker == "АЛЬФА":
    Path("started").touch()
    for _ in range(600):
        if Path("release").exists():
            break
        time.sleep(.05)
    else:
        raise RuntimeError("Второй запрос не отправлен")
    answer = "Ответ по АЛЬФА"
elif marker == "БЕТА":
    answer = "Ответ по БЕТА"
elif marker == "Синий":
    answer = "Принято"
elif marker == "Подобрать цвет":
    question = {"question": "Какой цвет выбрать?", "options": ["Синий", "Белый"]}
    answer = "```mecode-question\n" + json.dumps(question, ensure_ascii=False) + "\n```"
elif marker == "Написать только заголовок":
    answer = "Новый текст получен"
else:
    raise RuntimeError("Неожиданное поручение")
print(json.dumps({"type":"item.completed", "item":{"type":"agent_message", "text":answer}}))
print(json.dumps({"type":"turn.completed", "usage":{}}))
'''


def check(page, folder, _url):
    try:
        check_turns(page, folder)
    except Exception:
        print(page.evaluate("""async () => {
            const {tasks, shared: {results, chat_questions, talk}} = await request('/api/shtab');
            return {tasks, results, chat_questions, talk};
        }"""))
        raise


def check_turns(page, folder):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(12000)
    wait_for(page, "typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.set_viewport_size({"width": 1440, "height": 900})
    room = page.evaluate("folder => createQuickChat(folder)", str(folder))
    page.evaluate("id => request(roomPath(id, '/target'), 'PUT', {target:'codex'})", room)
    # Для общего чата создаётся отдельная комната в папке профиля.
    group = folder.parent / "profile" / "workspace"
    group.mkdir(exist_ok=True)
    (group / "exec").write_text(FIXTURE, encoding="utf8")
    page.locator("#nav-shtab").click()
    panel = page.locator("#shtab-panel")

    def key(name):
        return panel.locator(f'[data-shtab-key="{name}"]')

    def card(task, column=None):
        area = panel.locator(f'.shtab-col[data-status="{column}"]') if column else panel
        return area.locator(f'.shtab-task[data-task-id="{task}"]')

    def snapshot():
        return page.evaluate("() => request('/api/shtab')")

    def dispatch(text, target=room):
        key("dispatch").fill(text)
        key("who-" + target).check()
        action = "Оставить в очереди" if target == "dot" else "Поручить"
        panel.locator(".shtab-dock").get_by_role("button", name=action, exact=True).click()
        wait_for(page, "() => !document.querySelector('[data-shtab-key=dispatch]').value")
        return snapshot()["tasks"][-1]["id"]

    def wait_started(directory):
        for _ in range(120):
            if (directory / "started").exists():
                return
            page.wait_for_timeout(100)
        raise AssertionError(("Не начался первый запрос", snapshot()["shared"]["results"], errors))

    # Два поручения одному исполнителю. Удалять занятую карточку нельзя.
    key("tab-tasks").click()
    alpha = dispatch("Проверить бюджет АЛЬФА")
    wait_started(folder)
    beta = dispatch("Проверить сроки БЕТА")
    assert key("task-delete-" + alpha).is_disabled()
    assert [t["status"] for t in snapshot()["tasks"]] == ["working", "working"]
    (folder / "release").touch()
    card(alpha, "done").get_by_text("Ответ по АЛЬФА").wait_for()
    card(beta, "done").get_by_text("Ответ по БЕТА").wait_for()
    assert "АЛЬФА" not in card(beta).get_by_text("Ответ по БЕТА").inner_text()
    assert "Codex" in card(beta).get_by_text("Ответ по БЕТА").inner_text()
    data = snapshot()
    assert [t["status"] for t in data["tasks"]] == ["done", "done"]
    [a], [b] = (data["shared"]["results"][task] for task in (alpha, beta))
    assert a["run"] != b["run"] and a["response_seq"] != b["response_seq"], (a, b)

    # Структурированный вопрос ждёт выбора и не попадает в результаты.
    task = dispatch("Подобрать цвет для сайта")
    card(task, "waiting").get_by_text("Какой цвет выбрать?", exact=True).wait_for()
    data = snapshot()
    assert data["tasks"][-1]["status"] == "waiting" and task not in data["shared"]["results"]
    assert "mecode-question" not in card(task).inner_text()
    seq = data["shared"]["chat_questions"][task]["seq"]
    shots = Path("target/window-tests")
    shots.mkdir(parents=True, exist_ok=True)
    page.set_viewport_size({"width": 1920, "height": 1080})
    page.screenshot(path=shots / "shtab-tasks-question.png")
    page.set_viewport_size({"width": 1440, "height": 900})
    open_tab(panel, "waiting")
    panel.get_by_role("button", name="Синий", exact=True).click()
    reply = key(f"answer-{task}-{seq}")
    assert reply.input_value() == "Синий"
    reply.press("Enter")
    key("tab-tasks").click()
    card(task, "done").get_by_text("Принято").wait_for()
    data = snapshot()
    assert data["tasks"][-1]["status"] == "done" and task not in data["shared"]["chat_questions"]
    assert [result["text"] for result in data["shared"]["results"][task]] == ["Принято"]

    # Полный многострочный текст заменяется до переназначения чату.
    old = "Подготовить полный отчёт\nВключить стоимость каждой позиции"
    task = dispatch(old, "dot")
    card(task).get_by_role("button", name="Забрать").click()
    key("assign-" + task).wait_for()
    title = key("task-title-" + task)
    assert title.input_value() == old
    title.fill("Написать только заголовок")
    title.press("Enter")
    wait_for(page, "async id => !(id in (await request('/api/shtab')).shared.texts)", task)
    key("assign-" + task).select_option(room)
    card(task).get_by_role("button", name="Поручить", exact=True).click()
    card(task, "done").get_by_text("Новый текст получен").wait_for()

    # Два обращения через общий чат. Сверяем привязку к исходной реплике.
    open_tab(panel, "talk")
    for word in ("АЛЬФА", "БЕТА"):
        key("talk-input").fill("@codex Обсудим " + word)
        key("talk-input").press("Enter")
        wait_for(page, "() => !document.querySelector('[data-shtab-key=talk-input]').value")
        if word == "АЛЬФА":
            wait_started(group)
    first, second = snapshot()["shared"]["talk"]
    assert first["to"][0]["state"] == second["to"][0]["state"] == "wait"
    (group / "release").touch()
    for word in ("АЛЬФА", "БЕТА"):
        panel.locator(".shtab-talk-row").get_by_text("Ответ по " + word, exact=True).wait_for()
    rows = snapshot()["shared"]["talk"]
    assert len(rows) == 4 and {r["re"]: r["text"] for r in rows[2:]} == {
        first["id"]: "Ответ по АЛЬФА", second["id"]: "Ответ по БЕТА"
    }, rows
    assert not errors, errors
    print("Прошло: очередь задач, вопрос и ответ, замена многострочного текста, очередь общего чата")


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(codex_fixture=FIXTURE)
