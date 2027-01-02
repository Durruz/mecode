"""«Команда до цели» на доске: главный сам подбирает исполнителей, проверка командой, второй круг и окна под его чатом.

Агенты подставные. Проверка — настоящая команда: она не проходит, пока в a.js нет слова fixed.
"""
import sys

import modes_fixture


def check(w):
    page, agents = w.page, w.agents
    lead, project = w.chat("shop")
    (project / "check.py").write_text("import sys\ntext = open('a.js').read()\nprint('checked', text.strip())\nsys.exit(0 if 'fixed' in text else 'sum of an empty list is NaN')\n", encoding="utf8")
    page.keyboard.press("Alt+4")
    page.locator(".canvas-guide").get_by_role("button", name="Понятно").click()
    page.evaluate("id=>mecodeCanvas.show(id)", lead)

    def board():
        return page.evaluate("async()=>(await request('/api/canvas')).boards[0]")

    node = w.wait("async id=>(await request('/api/canvas')).boards[0].nodes.find(node=>node.room===id)?.id", lead)
    win = page.locator(f'.canvas-window[data-id="{node}"]')
    win.locator(".chat-mode-button").click()
    page.locator("#chat-mode-menu [data-mode=team]").click()

    def team_mode():
        """Пока команда идёт, в окне доски стоит «Команда», режим не выбрать, а писать можно."""
        button = win.locator(".chat-mode-button")
        win.locator(".chat-mode-button[data-mode=team]:disabled").wait_for(state="visible", timeout=5000)
        assert button.inner_text().strip() == "Команда", button.inner_text()
        assert button.is_disabled(), "пока идёт команда, режим не переключают"
        assert win.locator("[data-part=split-draft]").is_enabled(), "сообщения агенту принимаются"

    def plain_mode():
        """После переноса правок режим снова обычный, и его можно выбрать."""
        button = win.locator(".chat-mode-button")
        win.locator(".chat-mode-button:not([data-mode=team]):enabled").wait_for(state="visible", timeout=5000)
        assert button.inner_text().strip() == "Режим", button.inner_text()
        assert button.is_enabled(), "режим снова можно выбрать"

    # На доске состав сразу подбирает главный. Чем проверяется цель, говорит человек.
    cards = lambda place: win.locator(f"{place} .mode-card").evaluate_all("cards=>cards.map(card=>card.querySelector('strong').textContent+' '+card.querySelector('small').textContent)")
    assert win.locator(".mode-limit[data-key=workers]").input_value() == "crew"
    win.locator(".crew-field input[data-key=check]").fill(f'"{sys.executable}" -I check.py')
    win.locator(".crew-field input[data-key=done_when]").fill("сумма пустого списка равна нулю")
    win.locator("[data-part=split-draft]").click()
    w.wait("id=>rooms.get(id).mode?.crew?.done_when==='сумма пустого списка равна нулю' && !savingModes.size", lead)
    setup = cards(".mode-setup")
    assert [setup[0], setup[1].split()[0], setup[2].split()[0], setup[3]] == ["Claude главный", "Исполнители", "Проверка", "Claude подтверждает цель"], setup
    w.shot("setup")
    # Состав можно назвать и самому: тогда это обычная команда.
    win.locator(".mode-limit[data-key=workers]").select_option("2")
    w.wait("id=>document.querySelectorAll('.canvas-window .mode-setup .mode-card').length===4 && !document.querySelector('.crew-field')", lead)
    win.locator(".mode-limit[data-key=workers]").select_option("crew")
    assert win.locator(".crew-field input[data-key=check]").input_value() == "", "поля начинаются заново"
    win.locator(".crew-field input[data-key=check]").fill(f'"{sys.executable}" -I check.py')
    win.locator(".crew-field input[data-key=done_when]").fill("сумма пустого списка равна нулю")
    draft = win.locator("[data-part=split-draft]")
    draft.click()
    w.wait("id=>rooms.get(id).mode?.crew?.done_when && !savingModes.size", lead)

    # План: кто, что и насколько трудно. До согласия человека никто не начинает и окон на доске нет.
    # Длинная цель вставляется как есть: остаётся в поле, а не уходит файлом, и доходит до главного целиком.
    goal = "Собери корзину\n" + "Подробности задачи. " * 400 + "КОНЕЦ-ЦЕЛИ"
    draft.evaluate("""(field, text) => { field.focus(); const data = new DataTransfer(); data.setData('text/plain', text);
        if (field.dispatchEvent(new ClipboardEvent('paste', {clipboardData: data, bubbles: true, cancelable: true}))) document.execCommand('insertText', false, text); }""", goal)
    assert draft.input_value() == goal and not win.locator(".attachment-preview").count(), len(draft.input_value())
    draft.press("Enter")
    title = lambda text: win.locator(".mode-run h3", has_text=text).wait_for()
    title("План готов, проверьте задания")
    plan = win.locator(".mode-plan").inner_text()
    assert all(part in plan for part in ("Сумма", "простая", "Скидка", "обычная", "a.js")), plan
    assert len(board()["nodes"]) == 1 and not [ask for ask in agents.asked() if ask["who"] == "codex"]
    ask = next(ask for ask in agents.asked() if ask["who"] == "claude")
    assert "сумма пустого списка равна нулю" in ask["prompt"] and "check.py" in ask["prompt"] and "одно из: codex" in ask["prompt"], ask["prompt"]
    assert "КОНЕЦ-ЦЕЛИ" in ask["prompt"], ("цель обрезана", len(ask["prompt"]))
    w.shot("plan")
    # Пока команда идёт, в окне доски стоит «Команда»: режим не переключают, а писать можно.
    team_mode()
    win.get_by_role("button", name="Начать работу", exact=True).click()

    # Круг первый: проверка не прошла, главный раздаёт исправление той же ветке. Круг второй: цель подтверждена.
    w.wait("async()=>(await request('/api/canvas')).boards[0].nodes.length>=3", seconds=30)
    w.shot("work")
    # Окна появились сами, и доска показала команду целиком. Издалека вместо чатов видны карточки.
    w.wait("document.querySelector('.canvas-zoom').textContent!=='100 %' && document.querySelectorAll('.canvas-window').length>=3")
    page.wait_for_timeout(400)
    page.evaluate("id=>mecodeCanvas.show(id)", lead)
    team_mode()
    result = win.locator(".mode-result")
    result.wait_for(timeout=30000)
    text = result.inner_text()
    assert "Цель достигнута" in text and "2 круга" in text, text
    asked = agents.asked()
    second = next(ask["prompt"] for ask in asked if "Круг 2 из 3" in ask["prompt"])
    assert "sum of an empty list is NaN" in second and "1: Сумма (codex)" in second, second
    assert len([ask for ask in asked if ask["who"] == "codex"]) == 3, "исправляет одна ветка"
    review = [ask["prompt"] for ask in asked if "MECODE_REVIEW" in ask["prompt"]]
    assert len(review) == 1 and "checked fixed" in review[0], "другая модель смотрит только то, что прошло проверку"

    shown = board()
    team = [n for n in shown["nodes"] if n["id"].startswith("team-")]
    roles = {(wire["from"].split("-")[-1], wire["to"].split("-")[-1]): wire["role"] for wire in shown["wires"]}
    lead_id = node.split("-")[-1]
    assert len(team) == 3, shown
    assert roles == {(lead_id, "w0"): "fix", (lead_id, "w1"): "task", ("w0", "check"): "read", ("w1", "check"): "read", ("check", lead_id): "task"}, roles
    page.get_by_role("button", name="Показать все окна").click()
    page.wait_for_timeout(500)
    w.wait("document.querySelectorAll('.canvas-wire[data-role=fix]').length===1 && document.querySelectorAll('.canvas-window').length===4")
    names = page.locator(".canvas-window .cw-card strong").all_inner_texts()
    assert sorted(names) == ["Проверяющий", "Скидка", "Собери корзину", "Сумма"], names
    assert "MECODE" not in page.locator("#canvas-view").inner_text()
    w.shot("board")
    page.evaluate("id=>mecodeCanvas.show(id)", lead)

    # Запись прогона: кто когда работал и что передал. Повторить можно с любого шага.
    page.keyboard.press("Escape")
    record = page.locator("#canvas-replay")
    page.get_by_role("button", name="Запись прогона: кто когда работал и что передал").click()
    record.wait_for()
    lanes = record.locator(".replay-name").all_inner_texts()
    assert lanes == ["Собери корзину", "Сумма", "Скидка", "Проверяющий"], lanes
    assert record.locator(".replay-bar").count() == 6 and record.get_by_role("button", name="Где сломалось").is_disabled()
    note, notes = record.locator(".replay-note"), []
    for _ in range(40):
        record.get_by_role("button", name="Шаг вперёд").click()
        notes.append(note.inner_text())
        if record.locator(".replay-seek").input_value() == "1000":
            break
    told = "\n".join(notes)
    assert "Собери корзину → Сумма" in told and "Напиши a.js" in told and "Собери корзину: проверка вернула работу" in told and "sum of an empty list is NaN" in told and "Проверяющий → Собери корзину" in told, told
    record.get_by_role("button", name="Шаг назад").click()
    record.get_by_role("button", name="Скорость ×1").click()
    record.locator(".replay-seek").evaluate("input=>{input.value=80;input.dispatchEvent(new Event('input'))}")
    record.get_by_role("button", name="Смотреть", exact=True).click()
    w.wait("document.querySelector('.canvas-window.is-lit') && Number(document.querySelector('.replay-seek').value)>150")
    record.get_by_role("button", name="Пауза", exact=True).click()
    w.shot("replay")
    record.locator(".replay-lane", has_text="Проверяющий").locator(".replay-bar").click()
    record.get_by_role("button", name="Повторить отсюда").click()
    page.locator("dialog.chat-confirm").get_by_role("button", name="Повторить", exact=True).click()
    record.wait_for(state="detached")
    w.wait("async()=>true")
    for _ in range(200):
        if len([ask for ask in agents.asked() if "MECODE_REVIEW" in ask["prompt"]]) == 2:
            break
        page.wait_for_timeout(100)
    assert len([ask for ask in agents.asked() if ask["who"] == "codex"]) == 3, "исполнителей повтор проверки не трогает"
    page.evaluate("id=>mecodeCanvas.show(id)", lead)
    result.get_by_text("Цель достигнута").wait_for()

    # Правки переносит человек. Своё задание у каждого чата видно в его окне.
    result.get_by_role("button", name="Перенести в проект", exact=True).click()
    w.wait("id=>rooms.get(id) && [...document.querySelectorAll('.mode-result')].some(card=>card.textContent.includes('Изменения уже в проекте'))", lead)
    assert (project / "a.js").read_text("utf8").strip() == "fixed" and (project / "b.js").read_text("utf8").strip() == "draft"
    # Правки перенесены — команда больше не держит чат, режим снова можно выбрать.
    plain_mode()
    page.reload()
    w.wait("typeof connected !== 'undefined' && connected && document.querySelectorAll('.canvas-window').length===4")
    page.evaluate("id=>mecodeCanvas.show(id)", lead)
    plain_mode()
    print("PASS главный собрал команду, проверка вернула её на второй круг, цель подтверждена", flush=True)

    # Обычная цепочка по проводу: второй чат сорвался. Запись открывается на месте поломки, повтор начинает с него.
    first, second = w.chat("rings")[0], w.chat("camera")[0]
    page.evaluate("mecodeViews.show('canvas')")
    for room in (first, second):
        page.evaluate("async id=>{await request(roomPath(id,'/target'),'PUT',{target:'codex'});mecodeCanvas.show(id)}", room)
        page.wait_for_timeout(500)
    page.wait_for_timeout(700)
    page.evaluate("""async([a,b])=>{const view=await request('/api/canvas'),main=view.boards[0],id=room=>main.nodes.find(node=>node.room===room).id;
        await request('/api/canvas/main','PUT',{revision:view.revision,nodes:main.nodes,wires:[...main.wires,{from:id(a),to:id(b),wait:true,task:'СБОЙ посмотри кольца'}]})}""", [first, second])
    page.reload()
    w.wait("typeof connected !== 'undefined' && connected && document.querySelectorAll('.canvas-window').length===6")
    page.evaluate("id=>request(roomPath(id,'/messages'),'POST',{text:'Сделай кольца'})", first)
    w.wait("async id=>(await request(roomPath(id,'/messages'))).some(m=>m.kind==='error')", second)
    page.wait_for_timeout(600)
    page.get_by_role("button", name="Запись прогона: кто когда работал и что передал").click()
    record.wait_for()
    assert record.locator(".replay-name").count() == 2 and record.locator(".replay-bar[data-state=failed]").count() == 1
    assert "сервер не отвечает" in note.inner_text(), note.inner_text()
    record.get_by_role("button", name="Где сломалось").click()
    before = len(agents.asked())
    record.get_by_role("button", name="Повторить отсюда").click()
    page.locator("dialog.chat-confirm").get_by_role("button", name="Повторить", exact=True).click()
    for _ in range(100):
        if len(agents.asked()) > before:
            break
        page.wait_for_timeout(100)
    assert "СБОЙ посмотри кольца" in agents.asked()[-1]["prompt"], agents.asked()[-1]["prompt"]
    print("PASS запись показывает передачи и поломку, повтор начинает с выбранного шага", flush=True)


if __name__ == "__main__":
    modes_fixture.run(check)
