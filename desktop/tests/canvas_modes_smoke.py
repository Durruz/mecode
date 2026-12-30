"""Режимы «С проверкой», «Команда» и «Автопилот» в окнах доски: выбор, свои настройки у каждого чата и работа по проводам.

Агенты подставные. Они записывают всё, что им прислали: по журналу видно, когда сосед начал и что он получил.
"""
import modes_fixture


def check(w):
    page, agents = w.page, w.agents
    first, project = w.chat("shop")
    second, _ = w.chat("review")
    page.keyboard.press("Alt+4")
    page.locator(".canvas-guide").get_by_role("button", name="Понятно").click()

    def window(room):
        node = w.wait("async id=>(await request('/api/canvas')).boards[0].nodes.find(node=>node.room===id)?.id", room)
        return page.locator(f'.canvas-window[data-id="{node}"]')

    for room in (first, second):
        page.evaluate("id=>mecodeCanvas.show(id)", room)
        page.wait_for_timeout(500)
    a, b = window(first), window(second)
    page.get_by_role("button", name="Показать все окна").click()
    menu, role = page.locator("#chat-mode-menu"), page.locator("#composer-role-panel")

    def label(win):
        return win.locator(".chat-mode-button > span").first.inner_text()

    def pick(win, mode):
        win.locator(".chat-mode-button").click()
        menu.locator(f"[data-mode={mode}]").click()
        menu.wait_for(state="hidden")

    def cast(win, card, agent):
        win.locator(f'.mode-setup .mode-card[data-key="{card}"]').click()
        role.locator(".mode-agent", has_text=agent).click()
        page.keyboard.press("Escape")
        role.wait_for(state="hidden")

    def setup(win):
        return win.locator(".mode-setup .mode-card").evaluate_all("cards=>cards.map(card=>card.querySelector('strong').textContent+' '+card.querySelector('small').textContent)")

    def write(win, text):
        field = win.locator("[data-part=split-draft]")
        field.fill(text)
        field.press("Enter")

    def title(win, text):
        win.locator(".mode-run h3", has_text=text).wait_for()

    def inside(box, room="#canvas-view"):
        """Меню видно целиком, где бы ни стояло окно."""
        outer, inner = page.locator(room).bounding_box(), box.bounding_box()
        assert inner["x"] >= outer["x"] - 1 and inner["y"] >= outer["y"] - 1 and inner["x"] + inner["width"] <= outer["x"] + outer["width"] + 1 \
            and inner["y"] + inner["height"] <= outer["y"] + outer["height"] + 1, (inner, outer)

    def seen(who, part):
        return [ask for ask in agents.asked() if ask["who"] == who and part in ask["prompt"]]

    def mode(room):
        return page.evaluate("async id=>(await request('/api/rooms')).find(room=>room.id===id).mode||null", room)

    # Меню то же, что в обычном чате. Оно лежит поверх доски и отмечает режим того окна, где открыто.
    assert [label(a), label(b)] == ["Режим", "Режим"], [label(a), label(b)]
    a.locator(".chat-mode-button").click()
    inside(menu)
    assert menu.locator("[aria-checked=true]").get_attribute("data-mode") == "all"
    w.shot("menu")
    page.keyboard.press("Escape")
    menu.wait_for(state="hidden")
    pick(a, "pair")
    pick(b, "pair")
    assert setup(a) == setup(b) == ["Claude делает", "Codex проверяет", "Claude исправляет"], (setup(a), setup(b))
    assert a.locator(".cw-head [data-part=split-target]").is_hidden(), "получателя задают роли"
    cast(b, "doer", "DeepSeek")
    b.locator(".mode-limit[data-key=rounds]").select_option("1")
    assert setup(a)[0] == "Claude делает" and setup(b)[0] == "DeepSeek делает", (setup(a), setup(b))
    a.locator('.mode-card[data-key="reviewer"]').click()
    inside(role)
    w.shot("role")
    page.keyboard.press("Escape")
    w.wait("!savingModes.size")
    assert mode(first)["doer"] == "claude" and mode(second) == {"kind": "pair", "doer": w.api, "reviewer": "codex", "max_rounds": 1}, (mode(first), mode(second))
    page.reload()
    w.wait("typeof connected !== 'undefined' && connected && document.querySelectorAll('.canvas-window .mode-setup .mode-card').length===6")
    assert [label(a), label(b)] == ["С проверкой"] * 2 and setup(b)[0] == "DeepSeek делает", "после перезагрузки у каждого чата свой режим"
    print("PASS у каждого окна свой режим, он переживает перезагрузку", flush=True)

    # Масштаб холста и узкое окно: карточки не вылезают, меню остаётся читаемым.
    for key, times in (("+", 1), ("-", 3)):
        page.locator("#canvas-view").focus()
        for _ in range(times):
            page.keyboard.press(key)
        page.wait_for_timeout(450)
        zoom = page.locator("#canvas-view .canvas-bar").get_by_text("%").inner_text().replace("\xa0", " ").split()[0]
        assert zoom != "100"
        a.locator(".chat-mode-button").click()
        inside(menu)
        menu.evaluate("el=>Promise.all(el.getAnimations().map(animation=>animation.finished))")  # меню вырастает при открытии
        plain = menu.locator("strong").first.evaluate("el=>el.getBoundingClientRect().height/el.offsetHeight")
        assert abs(plain - 1) < .02, ("меню масштаб холста не меняет", plain)
        page.keyboard.press("Escape")
        wide = page.evaluate("()=>[...document.querySelectorAll('.canvas-window .mode-setup, .canvas-window .mode-board, .canvas-window .composer, .canvas-window .cw-head')].filter(el=>el.checkVisibility()&&el.scrollWidth>el.clientWidth+1).map(el=>el.className)")
        assert not wide, (zoom, wide)
        w.shot(f"zoom-{zoom}")
    page.get_by_role("button", name="Показать все окна").click()
    page.wait_for_timeout(500)

    # Название чата уступает место режиму.
    cut = page.evaluate("()=>[...document.querySelectorAll('.cw-head .chat-mode-button > span:first-child')].filter(el=>el.scrollWidth>el.clientWidth).map(el=>el.textContent)")
    assert not cut, cut

    # Провод с заданием: сосед начинает, когда проверка закончена целиком, и получает сделанное, а не только «Замечаний нет».
    page.evaluate("""async([from,to])=>{const view=await request('/api/canvas'),board=view.boards[0],id=room=>board.nodes.find(node=>node.room===room).id;
        await request('/api/canvas/main','PUT',{revision:view.revision,nodes:board.nodes,wires:[{from:id(from),to:id(to),wait:true,task:'Проверь работу соседа'}]})}""", [first, second])
    page.reload()
    w.wait("typeof connected !== 'undefined' && connected && document.querySelectorAll('.canvas-window .mode-setup .mode-card').length===6")
    agents.hold("claude", "codex")
    write(a, "Напиши функцию total: сумма чисел из списка")
    title(a, "Claude делает")
    w.shot("pair")
    for held, text in ((("codex",), "Codex проверяет работу Claude"), (("claude",), "Claude исправляет 2 замечания")):
        agents.hold(*held)
        title(a, text)
        assert not seen("api", "Проверь работу соседа") and not b.locator(".mode-run").count(), "сосед начал раньше конца проверки"
        assert b.locator(".cw-state").get_attribute("title") == "Начнёт сам, когда ответит «Напиши функцию total: сумма чисел из списка»"
    b.locator(".mode-gap button").click()
    w.wait("id=>rooms.get(id).chat_tools.length>0", second)
    agents.hold("api")
    title(b, "DeepSeek делает")
    a.locator(".mode-result").wait_for()
    asked = seen("api", "Проверь работу соседа")
    assert len(asked) == 1, asked
    prompt = asked[0]["prompt"]
    for part in ("Добавил функцию total", "Пустой список теперь даёт ноль", "Проверил файл total.js", "Изменённые файлы: total.js"):
        assert part in prompt, (part, prompt)
    assert "mecode-review" not in prompt and "mecode-fixes" not in prompt, prompt
    w.shot("handover")
    agents.hold()
    b.locator(".mode-result", has_text="Осталось исправить: 2").wait_for()  # у второго чата предел в одну проверку
    assert label(b) == "С проверкой" and len(seen("api", "Проверь работу соседа")) == 1
    print("PASS «С проверкой» передала готовую работу, сосед начал в своём режиме", flush=True)

    # «Автопилот»: шаги соседа не будят, работа уходит вместе с целью.
    pick(b, "single")
    w.wait("id=>!savingModes.size&&!savingTarget.size&&!rooms.get(id).mode", second)
    pick(a, "autopilot")
    a.locator(".mode-gap button").click()
    w.wait("id=>!document.querySelector('.canvas-window .mode-gap')", second)
    before = len(agents.asked())
    agents.hold("claude")
    write(a, "Сделай три файла")
    title(a, "Claude идёт к цели")
    w.shot("autopilot")
    agents.hold()
    a.locator(".mode-result", has_text="Цель достигнута").wait_for()
    w.wait("id=>[...messagesFor(id).values()].filter(m=>m.author==='user'&&m.text==='Проверь работу соседа').length===2", second)
    w.wait("id=>!rooms.get(id).busy.length&&!rooms.get(id).queued.length", second)
    late = [ask for ask in agents.asked()[before:] if "Проверь работу соседа" in ask["prompt"]]
    assert late and all("Сделай три файла — Три файла на месте" in ask["prompt"] and "- записан step-1.txt." in ask["prompt"] and "mecode-persistent" not in ask["prompt"] for ask in late), late
    assert label(a) == "Режим", "после запуска чат снова обычный"
    print("PASS «Автопилот» передал работу только у цели", flush=True)

    # «Команда»: сосед ждёт, пока правки не окажутся в проекте.
    pick(a, "team")
    # На доске состав по умолчанию подбирает главный (crew_smoke.py), здесь его называет человек.
    a.locator(".mode-limit[data-key=workers]").select_option("2")
    assert len(setup(a)) == 4, setup(a)
    w.shot("team-setup")
    before = len(agents.asked())
    write(a, "Сделай корзину: сумма и скидка")
    title(a, "План готов, проверьте задания")
    assert b.locator(".cw-state").get_attribute("title").startswith("Начнёт сам, когда ответит")
    a.get_by_role("button", name="Начать работу").click()
    a.locator(".mode-result", has_text="Команда закончила").wait_for()
    assert not [ask for ask in agents.asked()[before:] if "Проверь работу соседа" in ask["prompt"]], "правки ещё не в проекте"
    w.wait("id=>document.querySelector(`.canvas-window[data-id='${id}'] .cw-state`).title.startsWith('Ждёт, когда вы перенесёте правки команды')", b.get_attribute("data-id"))
    assert a.get_attribute("data-state") == "ask"
    w.shot("team-ready")
    a.locator(".mode-result").last.get_by_role("button", name="Перенести в проект").click()
    w.wait("id=>[...messagesFor(id).values()].filter(m=>m.author==='user'&&m.text==='Проверь работу соседа').length===3", second)
    w.wait("id=>!rooms.get(id).busy.length&&!rooms.get(id).queued.length", second)
    late = [ask for ask in agents.asked()[before:] if "Проверь работу соседа" in ask["prompt"]]
    assert late and all("Сделай корзину" in ask["prompt"] and "Обе части сходятся" in ask["prompt"] and "a.js, b.js" in ask["prompt"] for ask in late), late
    assert (project / "a.js").exists() and page.locator("#canvas-view").is_visible()
    print("PASS «Команда» передала работу после переноса правок", flush=True)

    # «Команда» по проводу: руководитель получил ответ соседа и составил план, дальше решает человек.
    pick(b, "team")
    w.wait("!savingModes.size")
    before = len(agents.asked())
    write(a, "Как устроена корзина?")
    title(b, "План готов, проверьте задания")
    asked = [ask["prompt"] for ask in agents.asked()[before:] if "Раздели работу между исполнителями" in ask["prompt"]]
    assert len(asked) == 1 and "Проверь работу соседа" in asked[0] and "<mecode_linked" in asked[0] and "Добавил функцию total" in asked[0], asked
    assert label(b) == "Команда", "режим остаётся до следующего ответа соседа"
    w.wait("id=>document.querySelector(`.canvas-window[data-id='${id}']`).dataset.state==='ask'", b.get_attribute("data-id"))
    # В маленьком окне рядом с карточкой хода остаётся поле ввода, а не настройка следующей работы.
    assert b.locator(".mode-setup").is_hidden()
    edge, field = b.bounding_box(), b.locator("[data-part=split-send]").bounding_box()
    assert field["y"] + field["height"] <= edge["y"] + edge["height"], (field, edge)
    w.shot("team-by-wire")
    b.get_by_role("button", name="Закончить").click()
    b.locator(".mode-result", has_text="Команда остановлена").wait_for()
    w.wait("id=>!rooms.get(id).teams?.length", second)
    pick(b, "single")
    w.wait("id=>!rooms.get(id).mode&&!savingModes.size&&!savingTarget.size", second)
    print("PASS «Команда» начинает по проводу и ждёт согласия на план", flush=True)

    # Развёрнутое окно и второй чат рядом пользуются тем же выбором.
    b.locator(".cw-title").dblclick()
    pick(b, "team")
    inside(b.locator(".mode-setup"))
    w.shot("full")
    page.keyboard.press("Escape")
    w.wait("!savingModes.size")
    page.evaluate("id=>selectRoom(id)", first)
    page.evaluate("id=>splitChat.open(id)", second)
    beside = page.locator("#split-chat")
    assert beside.locator(".chat-mode-button > span").first.inner_text() == "Команда" and beside.locator(".mode-setup .mode-card").count() == 4
    beside.locator(".chat-mode-button").click()
    inside(menu, "#split-chat")
    w.shot("beside")
    menu.locator("[data-mode=single]").click()
    w.wait("id=>!rooms.get(id).mode&&!savingModes.size", second)
    page.locator("#chat-mode").click()
    assert menu.locator("[aria-checked=true]").get_attribute("data-mode") == "single"
    page.keyboard.press("Escape")
    print("PASS развёрнутое окно и второй чат", flush=True)


if __name__ == "__main__":
    modes_fixture.run(check)
