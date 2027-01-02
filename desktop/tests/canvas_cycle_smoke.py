"""Круг на доске: один чат делает, второй проверяет, замечания возвращаются сами, пока цель не достигнута.

Заодно провод от чата к сайту и к заметке: его ведут с любого конца, а адрес всегда получает чат.
"""
import modes_fixture


def check(w):
    page = w.page
    page.emulate_media(reduced_motion="reduce")
    first, project = w.chat("sum")
    second = page.evaluate("folder=>createQuickChat(folder)", str(project))
    page.evaluate("""async([a,b])=>{for(const [id,target,title] of [[a,'claude','Делает'],[b,'codex','Смотрит']]){
        await request(roomPath(id,'/target'),'PUT',{target});await request(roomPath(id),'PATCH',{title})}}""", [first, second])
    page.keyboard.press("Alt+4")
    page.locator(".canvas-guide").get_by_role("button", name="Понятно").click()

    def lay(nodes, wires=None):
        """Кладёт окна на доску и открывает её заново. Провода оставляет прежние, если не сказано иначе."""
        page.evaluate("""async([nodes,wires])=>{const view=await request('/api/canvas');await request('/api/canvas/main','PUT',{revision:view.revision,
            wires:wires??view.boards[0].wires,nodes:nodes.map(node=>({...view.boards[0].nodes.find(old=>old.id===node.id),...node}))})}""", [nodes, wires])
        page.reload()
        w.wait("n=>typeof connected!=='undefined'&&connected&&document.querySelectorAll('.canvas-window').length===n", len(nodes))
        page.get_by_role("button", name="Показать все окна").click()
        page.wait_for_timeout(300)

    def wires():
        page.wait_for_timeout(600)  # правки уходят в ядро с задержкой
        return page.evaluate("request('/api/canvas')")["boards"][0]["wires"]

    def usage(room):
        return page.evaluate("async id => (await request('/api/tokens?room_id=' + id)).entries", room)

    def tokens(row):
        return (row.get("input_tokens", row["prompt_tokens"]) + row.get("output_tokens", row["response_tokens"])
                + row.get("cache_read_tokens", 0) + row.get("cache_write_tokens", 0))

    chats = [{"id": "a", "kind": "chat", "room": first, "x": 0, "y": 0, "w": 520, "h": 620}, {"id": "b", "kind": "chat", "room": second, "x": 700, "y": 0, "w": 520, "h": 620}]
    lay(chats)
    pill, label = page.locator(".canvas-pill"), page.locator(".canvas-wire.is-cycle .cwire-task")

    # Два чата выбраны: круг включается одной кнопкой, пределы и цель стоят на проводе.
    page.locator("#canvas-view").focus()
    page.keyboard.press("Control+a")
    page.locator(".canvas-picked").get_by_role("button", name="Повторять по кругу").click()
    pill.get_by_text("«Делает» делает, «Смотрит» проверяет").wait_for()
    assert pill.get_by_label("Повторять по кругу").is_checked() and pill.get_by_label("Ждать ответа").count() == 0
    pill.locator("[data-key=done_when]").fill("пустая корзина даёт ноль")
    pill.locator("[data-key=done_when]").press("Enter")
    w.shot("setup")
    [wire] = wires()
    assert wire["cycle"] == {"rounds": 5, "tokens": 1000000, "minutes": 120, "done_when": "пустая корзина даёт ноль"} and not wire["wait"], wire
    assert label.text_content() == "По кругу, до 5 проверок"

    # Меню остаётся у линии при сужении окна и даёт добраться до кнопок на низком экране.
    for width, height in ((390, 740), (640, 380)):
        page.set_viewport_size({"width": width, "height": height})
        w.wait("""() => {
            const view = document.querySelector('#canvas-view').getBoundingClientRect();
            const pill = document.querySelector('.canvas-pill');
            const box = pill.getBoundingClientRect();
            return box.left >= view.left && box.top >= view.top && box.right <= view.right + 1
                && box.bottom <= view.bottom && pill.scrollWidth <= pill.clientWidth + 1;
        }""")
        pill.get_by_role("button", name="Убрать").scroll_into_view_if_needed()
        if width == 390:
            w.shot("narrow")
    page.set_viewport_size({"width": 1360, "height": 940})

    # Без предела кругов остаётся предел токенов.
    pill.locator("[data-key=rounds]").select_option("0")
    pill.locator("[data-key=tokens]").select_option("0")
    page.get_by_text("Без предела кругов остаётся предел токенов").wait_for()
    assert wires()[0]["cycle"]["tokens"] == 1000000
    w.agents.hold("codex")
    draft = page.locator('.canvas-window[data-id="a"] [data-part=split-draft]')
    # Отправляем сразу после смены предела, пока фоновое сохранение не успело сработать.
    pill.locator("[data-key=rounds]").select_option("5")
    draft.fill("Добавь функцию суммы корзины")
    draft.press("Enter")
    w.wait("text=>document.querySelector('.canvas-wire.is-cycle .cwire-task').textContent.startsWith(text)", "Круг 1 из 5 · Codex проверяет", 30)
    w.shot("round")
    w.agents.hold()
    w.wait("id=>rooms.get(id).cycle?.state==='done'", first, 40)
    run = page.evaluate("id=>rooms.get(id).cycle", first)
    assert run["pair"]["approved"] and run["pair"]["round"] == 2, run
    work, checks = usage(first), usage(second)
    assert len(work) == len(checks) == 2, (work, checks)
    assert checks[-1]["exact"] and tokens(checks[-1]) == 12300, checks
    metered = work[:1] + checks  # журнал возвращает новые ходы первыми, первый ответ исполнителя вне круга
    assert run["pair"]["spent"] == sum(map(tokens, metered)), (run, metered)
    assert run.get("estimated", False) == any(not row["exact"] for row in metered), (run, metered)
    assert label.text_content().startswith("Цель достигнута · 2 круга"), label.text_content()
    assert (project / "total.js").read_text(encoding="utf8") == "fixed\n", "замечания проверяющего перенесены"
    turns = w.agents.asked()
    assert [turn["who"] for turn in turns] == ["claude", "codex", "claude", "codex"], turns
    asked = [row for row in turns if "<mecode_review" in row["prompt"]]
    assert len(asked) == 2 and all(row["who"] == "codex" and "пустая корзина даёт ноль" in row["prompt"] and "Добавь функцию суммы корзины" in row["prompt"] for row in asked), asked
    page.locator('.canvas-window[data-id="a"]').get_by_text("Цель достигнута").first.wait_for()
    w.shot("done")
    print("PASS круг между двумя чатами дошёл до цели сам", flush=True)

    label.click()
    pill.get_by_label("Сколько раз проверять").select_option(label="Одна проверка")
    draft.fill("Проверь сумму для новой корзины")
    draft.press("Enter")
    w.wait("""([id, seq]) => {
        const cycle = rooms.get(id)?.cycle;
        return cycle?.state === 'done' && cycle.pair.task_seq > seq;
    }""", [first, run["pair"]["task_seq"]], 30)
    single = page.evaluate("id=>rooms.get(id).cycle", first)
    check = usage(second)[0]
    assert single["pair"]["round"] == 1 and single["pair"]["spent"] == tokens(check) and not single["pair"]["approved"], single
    assert [turn["who"] for turn in w.agents.asked()[len(turns):]] == ["claude", "codex"]
    print("PASS одна проверка закончилась без автоматического исправления", flush=True)

    # Провод ведут от чата к сайту и от сайта к чату: получается один и тот же, второй не появляется.
    lay([*chats, {"id": "s", "kind": "site", "x": 350, "y": 760, "w": 520, "h": 400, "url": "http://localhost:4173/"}])
    middle = lambda box: (box["x"] + box["width"] / 2, box["y"] + box["height"] / 2)
    win = lambda key: page.locator(f'.canvas-window[data-id="{key}"]')

    def drag(source, side, target):
        win(source).locator(".cw-head").hover()
        page.mouse.move(*middle(win(source).locator(f".cw-port[data-side={side}]").bounding_box()))
        page.mouse.down()
        page.mouse.move(*middle(win(target).bounding_box()), steps=8)
        page.mouse.up()

    drag("a", "bottom", "s")
    site = [wire for wire in wires() if "s" in (wire["from"], wire["to"])]
    assert len(site) == 1 and (site[0]["from"], site[0]["to"]) == ("s", "a"), site
    drag("s", "top", "a")
    assert len([wire for wire in wires() if "s" in (wire["from"], wire["to"])]) == 1, "тот же провод с другого конца"
    w.shot("site")
    print("PASS провод к сайту ведут с любого конца", flush=True)

    # ---- Провод между чатом и заметкой: с любой стороны, тремя способами ----
    site_node = {"id": "s", "kind": "site", "x": 350, "y": 760, "w": 520, "h": 400, "url": "http://localhost:4173/"}
    note_node = {"id": "n", "kind": "note", "x": 1000, "y": 760, "w": 280, "h": 220, "text": "План полёта"}
    board_nodes = [*chats, site_node, note_node]

    def fresh():
        """Доска заново: окна на местах, проводов нет."""
        lay(board_nodes, [])

    def note_wires():
        return [wire for wire in wires() if "n" in (wire["from"], wire["to"])]

    def one_wire():
        """Провод между заметкой и чатом ровно один, и адрес получает чат."""
        found = note_wires()
        assert len(found) == 1, f"проводов между заметкой и чатом: {found}"
        assert (found[0]["from"], found[0]["to"]) == ("n", "a"), found
        return found[0]

    def click_port(source, side):
        """Щелчок по точке окна: дальше выбирают другое окно."""
        win(source).locator(".cw-head").hover()
        win(source).locator(f".cw-port[data-side={side}]").click()

    def click_window(target):
        """Щелчок по окну: провод замыкается."""
        win(target).locator(".cw-title").click()

    def open_link_menu(source):
        """Меню окна → «Связать с …»: доска ждёт, какое окно выберут."""
        win(source).get_by_role("button", name="Действия с окном").click()
        item_name = "Связать с окном…" if source in ("a", "b") else "Связать с чатом…"
        page.get_by_role("menuitem", name=item_name, exact=True).click()
        page.locator("#canvas-view.is-linking").wait_for(state="attached", timeout=3000)

    def focus_window(target):
        """Фокус на самом окне, а не на поле ввода внутри него."""
        page.evaluate("id=>document.querySelector(`.canvas-window[data-id='${id}']`).focus()", target)

    def link_by_menu(source, target):
        """Окно выбирают с клавиатуры: фокус на нужном окне и Enter."""
        open_link_menu(source)
        focus_window(target)
        page.keyboard.press("Enter")
        page.locator('.canvas-wire[data-key="n>a"]').wait_for(state="attached", timeout=3000)
        page.locator("#canvas-view.is-linking").wait_for(state="detached", timeout=3000)

    def wait_phrase(phrase, seconds=8):
        """Слова появляются на доске или в подсказке окна."""
        page.wait_for_function(
            "text=>document.body.innerText.includes(text)||[...document.querySelectorAll('[title],[aria-label]')]"
            ".some(el=>(el.title+' '+(el.getAttribute('aria-label')||'')).includes(text))", arg=phrase, timeout=seconds * 1000)

    # Мышь: от чата к заметке и обратно — провод один, адрес получает чат.
    fresh()
    drag("a", "bottom", "n")
    one_wire()
    drag("n", "top", "a")
    one_wire()
    print("PASS заметка с чатом соединяется мышью с любого конца", flush=True)

    # Щелчок по точке, потом по окну: тот же провод, второй не появляется.
    fresh()
    click_port("a", "bottom")
    click_window("n")
    one_wire()
    click_port("n", "top")
    click_window("a")
    one_wire()
    print("PASS щелчок по точке и по окну даёт один провод", flush=True)

    # Меню окна и Enter на выбранном окне: то же самое с клавиатуры.
    fresh()
    link_by_menu("a", "n")
    one_wire()
    link_by_menu("n", "a")
    one_wire()
    w.shot("note")
    print("PASS из меню окна провод ставится с клавиатуры", flush=True)

    # Сайт с заметкой не соединяются: один конец провода должен быть у чата.
    fresh()
    drag("a", "bottom", "n")
    before = len(wires())
    assert before == 1, before
    drag("s", "top", "n")
    wait_phrase("Один конец провода должен быть у чата.")
    assert len(wires()) == before, "провод появился, а не должен был"
    drag("n", "top", "s")
    wait_phrase("Один конец провода должен быть у чата.")
    assert len(wires()) == before, "провод появился, а не должен был"
    print("PASS сайт с заметкой не соединяются", flush=True)

    # После перезагрузки провод тот же: адреса, стороны и изгибы на месте.
    fresh()
    drag("a", "left", "n")
    before_wire = one_wire()
    page.reload()
    w.wait("n=>typeof connected!=='undefined'&&connected&&document.querySelectorAll('.canvas-window').length===n", len(board_nodes))
    after_wire = one_wire()
    keys = ("from", "to", "from_side", "to_side", "bends")
    assert [after_wire.get(key) for key in keys] == [before_wire.get(key) for key in keys], (before_wire, after_wire)
    print("PASS после перезагрузки провод остался тем же", flush=True)


if __name__ == "__main__":
    modes_fixture.run(check)
