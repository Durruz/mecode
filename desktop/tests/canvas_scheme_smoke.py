"""Схема на доске: главный чат сверху, два исполнителя под ним, снизу проверяющий, который отдаёт итог главному.

Её собирают мышью, как человек: модель и рассуждения выбирают в самом окне, провода ведут с любой стороны
и рисуют в обход соседей, готовую линию гнут и выпрямляют.
"""
import modes_fixture

PLACES = {"main": (0, 0, 940, 350), "left": (60, 520, 400, 360), "right": (520, 520, 400, 360), "low": (270, 1040, 420, 360)}


def check(w):
    page = w.page
    page.emulate_media(reduced_motion="reduce")
    rooms = {name: w.chat(name)[0] for name in PLACES}
    page.evaluate("""([main,left,right,low,api])=>Promise.all(Object.entries({[main]:'claude',[left]:'codex',[right]:api,[low]:'claude'})
        .map(([id,target])=>request(roomPath(id,'/target'),'PUT',{target})))""", [*rooms.values(), w.api])
    page.evaluate("([id,api])=>persistAgent(id,api,{...rooms.get(id).agents[api],permission:'full',enable_files:true})", [rooms["right"], w.api])
    page.keyboard.press("Alt+4")
    page.locator(".canvas-guide").get_by_role("button", name="Понятно").click()
    for room in rooms.values():
        page.evaluate("id=>mecodeCanvas.show(id)", room)
    w.wait("n=>request('/api/canvas').then(view=>view.boards[0].nodes.length===n)", len(rooms))
    ids = page.evaluate("""async places=>{const view=await request('/api/canvas'),nodes=view.boards[0].nodes,ids={};
        for(const [name,[room,x,y,w,h]] of Object.entries(places)){const node=nodes.find(node=>node.room===room);Object.assign(node,{x,y,w,h});ids[name]=node.id}
        await request('/api/canvas/main','PUT',{revision:view.revision,nodes,wires:[]});return ids}""",
                        {name: [rooms[name], *place] for name, place in PLACES.items()})

    def settle():
        w.wait("typeof connected !== 'undefined' && connected && document.querySelectorAll('.canvas-window').length===4")
        page.get_by_role("button", name="Показать все окна").click()
        w.wait("document.querySelectorAll('.canvas-window.is-awake').length===4")
        page.wait_for_timeout(250)

    page.reload()
    settle()
    win = {name: page.locator(f'.canvas-window[data-id="{key}"]') for name, key in ids.items()}
    panel, slider = page.locator("#composer-model-panel"), page.locator("#reasoning-slider")

    def settings(name, agent):
        return page.evaluate("async([id,agent])=>{const {model,effort}=(await request('/api/rooms')).find(room=>room.id===id).agents[agent];return [model,effort]}", [rooms[name], agent])

    def think(name, model, steps, label):
        """Модель и уровень рассуждения выбирают в той же панели, что и в обычном чате."""
        button = win[name].locator("[data-part=split-model]")
        button.click()
        w.wait("!!modelEdit && !modelEdit.loading && !agentWritePending")
        outer, inner = page.locator("#canvas-view").bounding_box(), panel.bounding_box()
        assert inner["x"] >= outer["x"] and inner["y"] >= outer["y"] and inner["x"] + inner["width"] <= outer["x"] + outer["width"] \
            and inner["y"] + inner["height"] <= outer["y"] + outer["height"], (inner, outer)
        assert panel.locator(".picker-agents").is_visible() and page.locator("#handoff").is_visible()
        if model:
            panel.locator(f'.model-option[data-model="{model}"]').click()
            w.wait("!!modelEdit && !agentWritePending")
        slider.focus()
        page.keyboard.press("Home")
        for _ in range(steps):
            w.wait("!agentWritePending")
            page.keyboard.press("ArrowRight")
        w.wait("text=>!agentWritePending && $('reasoning-current').textContent===text", label)
        if name == "main":
            w.shot("reasoning")
        page.keyboard.press("Escape")
        panel.wait_for(state="hidden")
        assert button.locator(".model-level").inner_text() == label, button.inner_text()

    think("main", "claude-opus-5-6", 5, "Максимум")
    think("low", "claude-opus-5-6", 3, "Высокое")
    think("right", None, 3, "Высокое")
    assert settings("main", "claude") == ["claude-opus-5-6", "max"] and settings("low", "claude") == ["claude-opus-5-6", "high"], "у каждого чата свой уровень"
    assert settings("right", w.api)[1] == "high"
    print("PASS модель и рассуждения выбираются в окне доски", flush=True)

    def wires():
        page.wait_for_timeout(600)  # правки уходят в ядро с задержкой
        names = {key: name for name, key in ids.items()}
        return {(names[wire["from"]], names[wire["to"]]): wire for wire in page.evaluate("request('/api/canvas')")["boards"][0]["wires"]}

    def at(name, x, y):
        """Точка окна на экране в долях его ширины и высоты."""
        box = win[name].bounding_box()
        return box["x"] + box["width"] * x, box["y"] + box["height"] * y

    def draw(name, side, *stops, shot=None):
        win[name].locator(".cw-head").hover()
        port = win[name].locator(f".cw-port[data-side={side}]")
        box = port.bounding_box()
        page.mouse.move(box["x"] + box["width"] / 2, box["y"] + box["height"] / 2)
        page.mouse.down()
        for x, y in stops:
            page.mouse.move(x, y, steps=14)
        if shot:
            w.shot(shot)
        page.mouse.up()
        assert not page.evaluate("getSelection().toString()"), "текст в окнах не выделяется"
        assert page.locator(".canvas-loose").get_attribute("d") is None and not page.locator(".is-target, [data-goal]").count()

    def line(source, target):
        """Точки линии на экране, как их видит человек."""
        return page.evaluate("""key=>{const path=[...document.querySelectorAll('.canvas-wire')].find(el=>el.dataset.key===key).querySelector('.cwire-line'),all=path.getTotalLength();
            return Array.from({length:61},(_,i)=>{const at=path.getPointAtLength(all*i/60),p=new DOMPoint(at.x,at.y).matrixTransform(path.getScreenCTM());return [p.x,p.y]})}""", f"{ids[source]}>{ids[target]}")

    def shape(source, target):
        """Та же линия в координатах доски: от масштаба не зависит."""
        return page.evaluate("key=>[...document.querySelectorAll('.canvas-wire')].find(el=>el.dataset.key===key).querySelector('.cwire-line').getAttribute('d')", f"{ids[source]}>{ids[target]}")

    def behind(points, name):
        box = win[name].bounding_box()
        return [p for p in points if box["x"] + 1 < p[0] < box["x"] + box["width"] - 1 and box["y"] + 1 < p[1] < box["y"] + box["height"] - 1]

    near = lambda a, b: abs(a[0] - b[0]) < 3 and abs(a[1] - b[1]) < 3
    win["main"].locator(".cw-head").hover()
    assert win["main"].locator(".cw-port").evaluate_all("ports=>ports.map(port=>port.dataset.side+getComputedStyle(port).opacity)") == ["top1", "right1", "bottom1", "left1"]

    # Обычный провод доска ведёт сама и лишнего о нём не хранит.
    draw("main", "bottom", at("left", .5, .5))
    draw("main", "bottom", at("right", .5, .5))
    assert all("from_side" not in wire and "bends" not in wire for wire in wires().values()), wires()
    # Сторону выбирает человек: здесь линия выходит сбоку.
    draw("left", "left", at("low", .3, .4))
    draw("right", "right", at("low", .985, .5))
    saved = wires()
    assert saved["left", "low"]["from_side"] == "left" and "bends" not in saved["left", "low"], saved["left", "low"]
    assert (saved["right", "low"]["from_side"], saved["right", "low"]["to_side"]) == ("right", "right"), saved["right", "low"]
    assert near(line("left", "low")[0], at("left", 0, .5)) and near(line("right", "low")[-1], at("low", 1, .5))
    print("PASS провод выходит из любой стороны и приходит к той, у которой отпустили мышь", flush=True)

    # Возврат к главному рисуют в обход исполнителя.
    outside = at("right", 1.3, .5)[0]
    around = [(outside, at("low", 1, .5)[1]), (outside, at("main", 1, .55)[1]), at("main", .985, .55)]
    draw("low", "right", *around, shot="drawing")
    back = wires()["low", "main"]
    assert (back["from_side"], back["to_side"]) == ("right", "right") and 2 <= len(back["bends"]) <= 24, back
    path, drawn = line("low", "main"), shape("low", "main")
    assert not behind(path, "right") and not behind(path, "left") and max(x for x, _ in path) > outside - 12, path
    w.shot("scheme")
    print("PASS линия в обход окон остаётся такой, как её провели", flush=True)

    # Окна двигают — линия едет за ними. После перезагрузки она та же.
    x, y = at("main", .5, .04)
    page.keyboard.down("Alt")
    page.mouse.move(x, y)
    page.mouse.down()
    page.mouse.move(x - 60, y, steps=5)
    page.mouse.up()
    page.keyboard.up("Alt")
    moved = line("low", "main")
    assert near(moved[-1], at("main", 1, .5)) and near(moved[0], at("low", 1, .5))
    assert shape("low", "main") != drawn
    page.keyboard.press("Control+z")
    assert shape("low", "main") == drawn
    page.wait_for_timeout(600)
    page.reload()
    settle()
    assert shape("low", "main") == drawn, "линия пережила перезагрузку"
    assert win["main"].locator("[data-part=split-model] .model-level").inner_text() == "Максимум"
    print("PASS линия едет за окнами и переживает перезагрузку", flush=True)

    def pick(source, target):
        x, y = line(source, target)[30]
        page.mouse.click(x, y)

    pill = page.locator(".canvas-pill")
    pick("low", "main")
    # Все чаты ещё безымянные: различить их помогает агент.
    pill.get_by_text("Последний ответ из «Новый чат · Claude» уйдёт в «Новый чат · Claude»").wait_for()
    pill.get_by_label("Ждать ответа").click()
    page.keyboard.press("Escape")
    pill.wait_for(state="hidden")  # галочку перерисовали, но клавиши остались у подсказки
    # Все провода ждут — вышел бы круг, и доска его не включает: схема сама себя бесконечно не гоняет.
    for source, target in (("main", "left"), ("left", "low")):
        pick(source, target)
        pill.get_by_label("Ждать ответа").click()
        page.keyboard.press("Escape")
    saved = wires()
    assert [saved[key]["wait"] for key in (("low", "main"), ("main", "left"), ("left", "low"))] == [True, True, False], saved
    # Задания на соседних проводах подписаны рядом и не налезают друг на друга ни в каком масштабе.
    for target, text in (("left", "Выполни часть 1 из плана главного чата и запусти тесты"), ("right", "Выполни часть 2 из плана главного чата и запусти тесты")):
        pick("main", target)
        box = pill.get_by_label("Ждать ответа")
        if not box.is_checked():
            box.click()
        pill.get_by_label("Задание на проводе").fill(text)
        page.keyboard.press("Escape")
        pill.wait_for(state="hidden")
    for zoom in (None, "Мельче", "Крупнее"):
        if zoom:
            page.get_by_role("button", name=zoom).click()
            page.wait_for_timeout(400)
        one, two = (page.locator(".cwire-task", has_text="Выполни").nth(i).bounding_box() for i in (0, 1))
        assert one["x"] + one["width"] < two["x"] or two["x"] + two["width"] < one["x"], (zoom, one, two)
    w.shot("tasks")
    page.keyboard.press("Control+z")
    page.keyboard.press("Control+z")
    page.get_by_role("button", name="Показать все окна").click()
    page.wait_for_timeout(250)
    # Провели заново с другой стороны: провод тот же, ожидание осталось.
    inside = at("left", -.3, .5)[0]
    draw("low", "left", (inside, at("low", 0, .5)[1]), (inside, at("main", 0, .5)[1]), at("main", .015, .5))
    page.get_by_text("Линия проведена заново.").wait_for()
    back = wires()["low", "main"]
    assert (back["from_side"], back["to_side"], back["wait"]) == ("left", "left", True) and len(wires()) == 5, back
    assert not behind(line("low", "main"), "left")
    print("PASS провод перерисовали, ожидание осталось", flush=True)

    # Готовую линию тянут за любое место.
    flat, plain = line("main", "right"), shape("main", "right")
    page.mouse.move(*flat[30])
    page.mouse.down()
    page.mouse.move(flat[30][0] + 170, flat[30][1] - 10, steps=8)
    page.mouse.up()
    bent = line("main", "right")
    assert len(wires()["main", "right"]["bends"]) == 1 and max(x for x, _ in bent) > max(x for x, _ in flat) + 40
    # Подсказка у края экрана видна целиком.
    outer, inner = page.locator("#canvas-view").bounding_box(), pill.bounding_box()
    assert inner["x"] >= outer["x"] and inner["x"] + inner["width"] <= outer["x"] + outer["width"], (inner, outer)
    w.shot("bent")
    pill.get_by_role("button", name="Выпрямить").click()
    assert shape("main", "right") == plain and "bends" not in wires()["main", "right"]
    # Щелчок без движения только выбирает провод, Esc посреди движения всё возвращает.
    pick("main", "right")
    pill.get_by_label("Ждать ответа").wait_for()
    page.mouse.move(*flat[30])
    page.mouse.down()
    page.mouse.move(flat[30][0] + 90, flat[30][1], steps=5)
    page.keyboard.press("Escape")
    page.mouse.up()
    assert shape("main", "right") == plain and "bends" not in wires()["main", "right"]
    print("PASS линию гнут мышью, выпрямляют кнопкой и отменяют клавишей Esc", flush=True)

    # Увеличенный интерфейс: линия идёт ровно под мышью. Подсказка провода закрыта, чтобы не лежала поверх точек окна.
    page.keyboard.press("Escape")
    page.evaluate("document.documentElement.style.zoom = 1.25")
    page.get_by_role("button", name="Показать все окна").click()
    page.wait_for_timeout(300)
    x, y = at("right", 1.12, .5)
    box = win["right"].locator(".cw-port[data-side=right]").bounding_box()
    page.mouse.move(box["x"] + box["width"] / 2, box["y"] + box["height"] / 2)
    page.mouse.down()
    page.mouse.move(x, y, steps=6)
    tip = page.evaluate("()=>{const path=document.querySelector('.canvas-loose'),at=path.getPointAtLength(path.getTotalLength()),p=new DOMPoint(at.x,at.y).matrixTransform(path.getScreenCTM());return [p.x,p.y]}")
    page.keyboard.press("Escape")
    page.mouse.up()
    assert near(tip, (x, y)), (tip, x, y)
    page.evaluate("document.documentElement.style.zoom = ''")

    # Пустой чат: протянули мышью по тексту — выделять там нечего.
    page.get_by_role("button", name="Показать все окна").click()
    page.wait_for_timeout(250)
    page.mouse.move(*at("low", .3, .25))
    page.mouse.down()
    page.mouse.move(*at("low", .8, .9), steps=10)
    page.mouse.up()
    assert not page.evaluate("getSelection().toString()"), page.evaluate("getSelection().toString()")

    # В новой раскладке обходить нечего: линии снова ведёт доска.
    page.get_by_role("button", name="Разложить окна").click()
    page.get_by_role("menuitem", name="Сетка").click()
    page.wait_for_timeout(400)
    assert not [wire for wire in wires().values() if {"from_side", "to_side", "bends"} & wire.keys()], wires()
    page.keyboard.press("Control+z")
    assert wires()["low", "main"]["bends"], "«Отменить» возвращает и рисунок линий"
    print("PASS раскладка выпрямляет линии, отмена возвращает рисунок", flush=True)

    # Узкое окно: модель, уровень и доступ помещаются.
    page.evaluate("""async id=>{const view=await request('/api/canvas'),{nodes,wires}=view.boards[0];Object.assign(nodes.find(node=>node.id===id),{w:300,h:420});
        await request('/api/canvas/main','PUT',{revision:view.revision,nodes,wires})}""", ids["right"])
    page.reload()
    settle()
    parts = win["right"].locator("[data-part=split-model] > :is(strong, .model-level), [data-part=split-permission], [data-part=split-send]")
    assert parts.evaluate_all("list=>list.length===4&&list.every(el=>el.checkVisibility()&&el.scrollWidth<=el.clientWidth+1)")
    w.shot("narrow")
    print("PASS в узком окне уровень рассуждений не пропадает", flush=True)

    # Продолжение берёт черновик исходного окна и открывается на той же доске.
    draft = win["right"].locator("[data-part=split-draft]")
    draft.fill("Сохранить этот следующий шаг")
    win["right"].locator("[data-part=split-model]").click()
    panel.locator("#handoff").click()
    panel.locator("#confirm-handoff").click()
    brief = page.get_by_role("dialog", name="Передать задачу", exact=False)
    assert "Сохранить этот следующий шаг" in brief.locator("textarea").input_value()
    brief.get_by_role("button", name="Только сводку").click()
    w.wait("source => rooms.get(mecodeCanvas.current())?.parent_id === source", rooms["right"])
    assert page.locator("#canvas-view").is_visible() and draft.input_value() == "Сохранить этот следующий шаг"
    print("PASS продолжение использует исходный черновик и открывается на доске", flush=True)


if __name__ == "__main__":
    modes_fixture.run(check)
