"""Круг на доске: один чат делает, второй проверяет, замечания возвращаются сами, пока цель не достигнута.

Заодно провод от чата к сайту: его ведут с любого конца, а адрес всегда получает чат.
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

    def lay(nodes):
        """Кладёт окна на доску и открывает её заново."""
        page.evaluate("""async nodes=>{const view=await request('/api/canvas');await request('/api/canvas/main','PUT',{revision:view.revision,wires:view.boards[0].wires,
            nodes:nodes.map(node=>({...view.boards[0].nodes.find(old=>old.id===node.id),...node}))})}""", nodes)
        page.reload()
        w.wait("n=>typeof connected!=='undefined'&&connected&&document.querySelectorAll('.canvas-window').length===n", len(nodes))
        page.get_by_role("button", name="Показать все окна").click()
        page.wait_for_timeout(300)

    def wires():
        page.wait_for_timeout(600)  # правки уходят в ядро с задержкой
        return page.evaluate("request('/api/canvas')")["boards"][0]["wires"]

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

    # Без предела кругов остаётся предел токенов.
    pill.locator("[data-key=rounds]").select_option("0")
    pill.locator("[data-key=tokens]").select_option("0")
    page.get_by_text("Без предела кругов остаётся предел токенов").wait_for()
    assert wires()[0]["cycle"]["tokens"] == 1000000
    pill.locator("[data-key=rounds]").select_option("5")
    page.keyboard.press("Escape")
    page.keyboard.press("Escape")

    w.agents.hold("codex")
    draft = page.locator('.canvas-window[data-id="a"] [data-part=split-draft]')
    draft.fill("Добавь функцию суммы корзины")
    draft.press("Enter")
    w.wait("text=>document.querySelector('.canvas-wire.is-cycle .cwire-task').textContent.startsWith(text)", "Круг 1 из 5 · Codex проверяет", 30)
    w.shot("round")
    w.agents.hold()
    w.wait("id=>rooms.get(id).cycle?.state==='done'", first, 40)
    run = page.evaluate("id=>rooms.get(id).cycle", first)
    assert run["pair"]["approved"] and run["pair"]["round"] == 2 and run["pair"]["spent"] > 0, run
    assert label.text_content().startswith("Цель достигнута · 2 круга"), label.text_content()
    assert (project / "total.js").read_text(encoding="utf8") == "fixed\n", "замечания проверяющего исправлены"
    asked = [row for row in w.agents.asked() if "<mecode_review" in row["prompt"]]
    assert len(asked) == 2 and all(row["who"] == "codex" and "пустая корзина даёт ноль" in row["prompt"] and "Добавь функцию суммы корзины" in row["prompt"] for row in asked), asked
    page.locator('.canvas-window[data-id="a"]').get_by_text("Цель достигнута").first.wait_for()
    w.shot("done")
    print("PASS круг между двумя чатами дошёл до цели сам", flush=True)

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


if __name__ == "__main__":
    modes_fixture.run(check)
