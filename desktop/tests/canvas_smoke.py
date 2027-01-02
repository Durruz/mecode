"""Доска чатов в собранном Mecode: живые окна, контекст по проводам, перезапуск окна и удаление чата.

Отвечает подставная модель на локальном адресе. Она записывает запросы, поэтому видно, что именно ушло агенту.
"""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import re
import threading
from unittest.mock import patch

import browser_smoke
from playwright.sync_api import expect

ANSWER = "Кольца готовы, пароль ОРБИТА-42."
RETRY_PROMPT = "Проверь повтор в окне доски"
asked = []
together = threading.Barrier(3, timeout=15)
gate = threading.Event()  # держит ответ на «Долгий облёт», чтобы застать соседний чат в ожидании
fuel = [7, 5]


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        prompt = body["messages"][-1]["content"]
        asked.append(prompt)
        if RETRY_PROMPT in prompt:
            text = f"Ответ номер {len(asked)}"
        elif tags := re.findall(r"Разом (\w+)", prompt):
            together.wait()  # ответ уйдёт, только когда ждут все три чата
            text = f"Принято: {tags[-1]}"
        elif "Долгий облёт" in prompt and "<mecode_linked" not in prompt:
            gate.wait(30)
            text = f"Облёт закончен, топлива {fuel.pop(0)} процентов."
        elif "Построй кольца" in prompt and "<mecode_linked" not in prompt:
            text = ANSWER
        else:
            text = f"Ответ номер {len(asked)}"
        data = json.dumps({"choices": [{"message": {"content": text}}]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def middle(locator):
    box = locator.bounding_box()
    return box["x"] + box["width"] / 2, box["y"] + box["height"] / 2


def check(page, folder, url):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.set_default_timeout(12000)
    page.emulate_media(reduced_motion="reduce")
    page.set_viewport_size({"width": 1500, "height": 900})
    Path("target").mkdir(exist_ok=True)

    def wait(expression, arg=None):
        for _ in range(150):
            if page.evaluate(expression, arg):
                return
            page.wait_for_timeout(80)
        raise AssertionError((expression, errors))

    def ready():
        page.locator("#chat-mode").wait_for(state="attached")
        wait("typeof connected !== 'undefined' && connected")

    def board():
        page.wait_for_timeout(700)  # правки уходят в ядро с задержкой
        return page.evaluate("request('/api/canvas')")["boards"][0]

    def window(name):
        return page.locator(".canvas-window", has=page.locator(".cw-title", has_text=name))

    def seat(name):
        """То же окно по ID: название меняется с первым сообщением."""
        return page.locator(f'.canvas-window[data-id="{window(name).get_attribute("data-id")}"]')

    def feed(chat):
        return chat.locator("[data-part=split-feed]")

    def say(chat, text):
        before = len(asked)
        field = chat.locator("[data-part=split-draft]")
        field.fill(text)
        field.press("Enter")
        for _ in range(150):
            if len(asked) > before:
                break
            page.wait_for_timeout(80)
        feed(chat).get_by_text(f"Ответ номер {len(asked)}").wait_for()
        return asked[-1]

    ready()
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    ids = page.evaluate("""async ([folder, base_url]) => {
        const profile = await settingInvoke('chat_save', {connection: {
          id:null, name:'Local', alias:'local', base_url, models:['Alpha'], key:null, remove_key:false
        }});
        await loadAcpProfiles();
        const first = await createQuickChat(folder);
        await changeComposerTarget(profile);
        return {first, profile};
    }""", [str(folder), f"http://127.0.0.1:{server.server_port}/v1"])
    page.locator("#draft").fill("Построй кольца")
    page.locator("#send").click()
    page.locator("#feed").get_by_text(ANSWER).wait_for()

    # Поле ввода растёт под длинный текст и сжимается обратно.
    def grows(field, label):
        low = field.bounding_box()["height"]
        field.fill("\n".join(f"строка {i}" for i in range(30)))
        tall = field.bounding_box()["height"]
        field.fill("")
        assert tall > low * 2 and abs(field.bounding_box()["height"] - low) < 2, (label, low, tall)

    grows(page.locator("#draft"), "чат")

    page.keyboard.press("Alt+4")
    guide = page.locator(".canvas-guide")
    guide.get_by_text("Как работает доска").wait_for()
    guide.get_by_role("button", name="Понятно").click()
    guide.wait_for(state="detached")
    rings = window("Построй кольца")
    feed(rings).get_by_text(ANSWER).wait_for()
    assert page.locator("#chat-panes").is_hidden() and page.evaluate("activeId") is None
    print("PASS недавний чат сам встал на доску, лента загружена", flush=True)

    grows(rings.locator("[data-part=split-draft]"), "окно доски")
    rings.get_by_role("button", name="Развернуть").click()
    full = page.locator(".canvas-window.is-full")
    grows(full.locator("[data-part=split-draft]"), "развёрнутое окно")
    full.get_by_role("button", name="Свернуть").click()
    print("PASS поле ввода растёт под длинный текст в чате и в окне доски", flush=True)

    # Растянутое окно: переписка и поле ввода занимают всю его ширину, а не узкую полосу по центру.
    spread = rings.evaluate("""w => { const was = w.style.width; w.style.width = '1800px';
        const sizes = ['.feed', '.composer'].map(part => w.querySelector(part).offsetWidth); w.style.width = was; return sizes; }""")
    assert min(spread) > 1700, ("ширина текста в растянутом окне", spread)
    print("PASS растянутое окно отдаёт тексту всю ширину", flush=True)

    page.get_by_role("button", name="Новый чат на доске").click()
    window("Новый чат").wait_for()
    fresh = seat("Новый чат")
    fresh.locator("[data-part=split-target]").select_option(ids["profile"])
    wait("!savingTarget.size")
    page.keyboard.press("Escape")
    page.get_by_role("button", name="Показать все окна").click()

    def link(source, target):
        source.locator(".cw-head").hover()
        page.mouse.move(*middle(source.locator(".cw-port[data-side=top]")))
        page.mouse.down()
        page.mouse.move(*middle(target.locator(".cw-body")), steps=8)
        page.mouse.up()

    link(rings, fresh)
    state = board()
    by_room = {node.get("room"): node["id"] for node in state["nodes"]}
    assert state["wires"] == [{"from": by_room[ids["first"]], "to": state["nodes"][-1]["id"], "wait": False}], state
    fresh.get_by_text("получит содержимое связанных окон").wait_for()
    before = len(asked)
    prompt = say(fresh, "Какой пароль?")
    assert len(asked) == before + 1, asked
    assert "<mecode_linked" in prompt and "ОРБИТА-42" in prompt and "Какой пароль?" in prompt, prompt
    camera = window("Какой пароль?")
    camera.wait_for()
    feed(camera).get_by_text("С доски: чат «Построй кольца»").first.wait_for()
    page.screenshot(path="target/canvas.png", animations="disabled")
    print("PASS ответ соседнего чата дошёл до модели по проводу", flush=True)

    # События двух чатов обновляют свои индикаторы, даже когда главного чата нет.
    def report_context(chat, agent, percent):
        chat.locator("[data-part=split-draft]").evaluate("""(draft, [agent, percent]) => {
            applyEvent({type: 'context_updated', room_id: mecodeCanvas.paneAt(draft).id, agent,
                usage: {used: percent * 10, window: 1000}});
        }""", [agent, percent])

    def check_context(chat, percent):
        toggle = chat.locator("[data-part=split-context]")
        expect(toggle.locator(".context-value")).to_have_text(f"{percent}%")
        toggle.click()
        popup = page.locator("#canvas-view > #composer-context-panel")
        local = popup.locator(".context-agent", has=page.get_by_role("heading", name="Local", exact=True))
        local.get_by_role("img", name=f"Занято {percent} % окна", exact=True).wait_for()
        page.keyboard.press("Escape")
        expect(popup).to_be_hidden()

    for chat, percent in ((rings, 21), (camera, 47)):
        report_context(chat, "codex", 10)
        report_context(chat, ids["profile"], percent)
    check_context(rings, 21)
    tools = page.locator("#composer-tools-panel")
    rings.locator("[data-part=split-attach]").click()
    expect(page.locator("#canvas-view > #composer-tools-panel")).to_be_visible()
    tools.locator("#toggle-plan").click()
    expect(rings.locator("[data-part=split-plan]")).to_be_visible()
    expect(camera.locator("[data-part=split-plan]")).to_be_hidden()
    rings.locator("[data-part=split-plan]").click()

    camera.get_by_role("button", name="Развернуть").click()
    check_context(full, 47)
    page.evaluate("request('/api/prompts', 'POST', {title:'Промпт для доски', text:'Текст в правом чате'})")
    full.locator("[data-part=split-attach]").click()
    with page.expect_file_chooser() as picker:
        tools.locator("#attach-files").click()
    picker.value.set_files({"name": "board.txt", "mimeType": "text/plain", "buffer": b"board"})
    expect(full.locator("[data-part=split-draft-bar]")).to_contain_text("Вложения: 1")
    expect(rings.locator("[data-part=split-files] .file-name")).to_have_count(0)
    full.locator("[data-part=split-files]").get_by_role("button", name="Убрать board.txt").click()

    full.locator("[data-part=split-attach]").click()
    tools.locator("#open-prompts").click()
    page.locator("#prompts-dialog").get_by_role("button", name="Промпт для доски", exact=True).click()
    expect(full.locator("[data-part=split-draft]")).to_have_value("Текст в правом чате")
    expect(rings.locator("[data-part=split-draft]")).to_have_value("")
    full.locator("[data-part=split-draft]").fill("")
    full.get_by_role("button", name="Свернуть").click()
    print("PASS контекст, план, файлы и промпты остаются в своём чате", flush=True)

    # «Ждать ответа»: второй чат получил сообщение, но молчит, пока первый не договорит.
    def pick_wire():
        x, y = page.evaluate("""() => {
            const path = [...document.querySelectorAll(".canvas-wire .cwire-hit")].at(-1), at = path.getPointAtLength(path.getTotalLength() / 2);
            const p = new DOMPoint(at.x, at.y).matrixTransform(path.getScreenCTM());
            return [p.x, p.y];
        }""")
        page.mouse.click(x, y)

    def arrived(count):
        for _ in range(150):
            if len(asked) >= count:
                break
            page.wait_for_timeout(80)
        assert len(asked) == count, asked

    def write(chat, text):
        field = chat.locator("[data-part=split-draft]")
        field.fill(text)
        field.press("Enter")

    waits = page.get_by_label("Ждать ответа")
    pick_wire()
    waits.check()
    assert board()["wires"][0]["wait"] is True
    before = len(asked)
    write(rings, "Долгий облёт")
    arrived(before + 1)
    write(camera, "Сколько топлива?")
    camera.locator(".cw-turn").get_by_text("Ждёт ответа из «Построй кольца»").wait_for()
    assert camera.get_attribute("data-state") == "wait"

    # Строка работы по ширине совпадает с полем ввода: узкое, широкое и развёрнутое окно.
    def turn_edges(chat):
        turn = chat.locator(".cw-turn")
        turn.wait_for(state="visible")
        box = turn.bounding_box()
        field = chat.locator(".composer-area").bounding_box()
        assert box and field, (box, field)
        assert turn.evaluate("""el=>{
            const feed = el.closest(".conversation").querySelector(".feed");
            const style = getComputedStyle(el), messages = getComputedStyle(feed);
            const middle = x => { const box = x.getBoundingClientRect(); return box.left + box.width / 2; };
            return style.paddingLeft === messages.paddingLeft && style.paddingRight === messages.paddingRight
                && Math.abs(el.offsetWidth - feed.offsetWidth) <= 1 + feed.parentElement.offsetWidth - feed.parentElement.clientWidth
                && Math.abs(middle(el) - middle(feed)) <= 1 && Math.abs(middle(el) - middle(el.parentElement)) <= 1;
        }"""), "строка работы должна совпадать с отступами ленты и стоять по центру"
        assert abs(box["x"] - field["x"]) <= 1, (box, field)
        assert abs(box["x"] + box["width"] - field["x"] - field["width"]) <= 1, (box, field)

    turn_edges(camera)
    original = camera.evaluate("el=>el.style.width")
    for width in ("420px", "1300px"):
        camera.evaluate("(el,w)=>{el.style.width=w}", width)
        page.wait_for_timeout(250)
        turn_edges(camera)
    camera.evaluate("(el,w)=>{el.style.width=w}", original)
    page.wait_for_timeout(250)
    turn_edges(camera)
    camera.get_by_role("button", name="Развернуть").click()
    page.wait_for_timeout(300)
    turn_edges(page.locator(".canvas-window.is-full"))
    page.locator(".canvas-window.is-full").get_by_role("button", name="Свернуть").click()
    page.wait_for_timeout(300)
    print("PASS строка работы совпадает с полем ввода в узком, широком и развёрнутом окне", flush=True)

    page.wait_for_timeout(1000)
    page.screenshot(path="target/canvas-wait.png", animations="disabled")
    arrived(before + 1)
    gate.set()
    arrived(before + 2)
    assert "топлива 7 процентов" in asked[-1] and "Сколько топлива?" in asked[-1], asked[-1]
    feed(camera).get_by_text(f"Ответ номер {len(asked)}").wait_for()
    print("PASS второй чат дождался ответа первого и начал сам", flush=True)

    link(camera, rings)
    pick_wire()
    waits.click()
    page.get_by_text("Чаты ждали бы друг друга вечно").wait_for()
    assert not waits.is_checked() and [wire["wait"] for wire in board()["wires"]] == [True, False]
    page.locator(".canvas-pill").get_by_role("button", name="Убрать").click()
    print("PASS чаты не могут ждать друг друга по кругу", flush=True)

    # Задание на проводе: первый чат ответил, и второй начинает без сообщения человека.
    pick_wire()
    page.get_by_label("Задание на проводе").click()
    page.keyboard.type("Проверь расчёт 10")
    for _ in range(3):
        page.keyboard.press("Backspace")  # в поле это правка текста, а не удаление провода
    page.get_by_text("«Какой пароль?» начнёт сам с этим заданием").wait_for()
    page.screenshot(path="target/canvas-task.png", animations="disabled")
    page.keyboard.press("Escape")
    page.locator(".canvas-pill").wait_for(state="hidden")
    page.locator(".cwire-task").get_by_text("Проверь расчёт", exact=True).wait_for()
    assert [wire.get("task") for wire in board()["wires"]] == ["Проверь расчёт"]
    gate.clear()
    before = len(asked)
    write(rings, "Ещё виток")
    arrived(before + 1)
    camera.locator('.cw-state[title="Начнёт сам, когда ответит «Построй кольца»"]').wait_for()
    page.screenshot(path="target/canvas-start.png", animations="disabled")
    gate.set()
    arrived(before + 2)
    assert "топлива 5 процентов" in asked[-1] and "Проверь расчёт" in asked[-1], asked[-1]
    feed(camera).get_by_text(f"Ответ номер {len(asked)}").wait_for()
    assert feed(camera).get_by_text("Проверь расчёт", exact=True).count() == 1
    page.wait_for_timeout(500)
    arrived(before + 2)
    page.screenshot(path="target/canvas-started.png", animations="disabled")
    pick_wire()
    waits.uncheck()
    assert [wire["wait"] for wire in board()["wires"]] == [False]
    print("PASS второй чат сам начал с заданием с провода, когда первый ответил", flush=True)

    page.get_by_role("button", name="Новая заметка").click()
    page.keyboard.type("Облёт заканчиваем у луны")
    note = window("Облёт заканчиваем у луны")
    note.get_by_role("button", name="Действия с окном").click()
    page.get_by_role("menuitem", name="Связать с чатом…").click()
    page.keyboard.press("1")
    camera.locator(".cw-title").click()
    assert len(board()["wires"]) == 2
    camera.locator("[data-part=split-draft]").click()
    assert "Облёт заканчиваем у луны" in say(camera, "Где закончить?")
    print("PASS заметка ушла вместе с запросом", flush=True)

    # Кнопка в углу разворачивает окно и она же сворачивает, двойной щелчок и Esc делают то же.
    whole = page.locator(".canvas-window.is-full")
    place = camera.bounding_box()
    camera.get_by_role("button", name="Развернуть").click()
    view, big = page.locator("#canvas-view").bounding_box(), whole.bounding_box()
    assert all(abs(view[side] - big[side]) <= 1 for side in view), (view, big)
    assert page.locator(".canvas-bar").is_hidden() and not rings.locator(".cw-title").is_visible()
    whole.get_by_role("button", name="Свернуть").click()
    assert whole.count() == 0 and camera.bounding_box() == place, (camera.bounding_box(), place)
    camera.locator(".cw-title").dblclick()
    whole.locator("[data-part=split-draft]").fill("Черновик")
    page.keyboard.press("Escape")
    assert whole.count() == 0 and camera.locator("[data-part=split-draft]").input_value() == "Черновик"
    camera.locator("[data-part=split-draft]").fill("")
    print("PASS окно разворачивается и сворачивается одной кнопкой", flush=True)

    # Круг растёт из самой кнопки и стягивается в неё же, в том числе при увеличенном интерфейсе.
    page.emulate_media(reduced_motion="no-preference")
    page.evaluate("""()=>{window.circles=[];const play=Element.prototype.animate;
        Element.prototype.animate=function(frames,options){if(options?.pseudoElement)circles.push(frames.clipPath);return play.call(this,frames,options)}}""")
    for scale in (1, 1.25):
        page.evaluate("z=>{document.documentElement.style.zoom=z;circles.length=0}", scale)
        page.get_by_role("button", name="Показать все окна").click()
        page.wait_for_timeout(600)
        button = middle(camera.locator(".cw-expand"))
        for step, name in enumerate(("Развернуть", "Свернуть")):
            camera.get_by_role("button", name=name).click()
            wait("n=>circles.length>n&&!document.documentElement.dataset.unfold", step)
            small = page.evaluate("n=>circles[n][n?1:0].match(/[\\d.]+/g).map(Number)", step)
            assert small[0] == 0 and all(abs(small[i + 1] * scale - button[i]) < 2 for i in (0, 1)), (scale, name, small, button)
    page.evaluate("document.documentElement.style.zoom=''")
    page.emulate_media(reduced_motion="reduce")
    print("PASS круг разворачивания растёт из кнопки при масштабе 100 и 125 %", flush=True)

    # Инструменты справа работают с выбранным окном: главного чата на доске нет.
    (folder / "rings.txt").write_text("кольца", encoding="utf8")
    page.evaluate("()=>{setPanelVisibility($('inspector'),true);selectPanel('files')}")
    page.locator("#panel-content").get_by_text("rings.txt").wait_for()
    assert "Какой пароль?" in page.locator("#tool-title").inner_text()
    page.evaluate("()=>setPanelVisibility($('inspector'),false)")
    print("PASS файлы справа — из папки выбранного окна", flush=True)

    page.get_by_role("button", name="Открыть сайт на доске").click()
    page.keyboard.type("http://example.test/")
    page.keyboard.press("Enter")
    site = page.locator(".canvas-window[data-kind=site]")
    site.get_by_text("Разрешены HTTPS и локальные HTTP-адреса").wait_for()
    site.locator(".cw-address").fill(url + "/")
    page.keyboard.press("Enter")
    page.frame_locator(".cw-site").locator("#buy").wait_for()
    assert any(node.get("url") == url + "/" for node in board()["nodes"])
    print("PASS локальный сайт открыт, чужой HTTP отклонён", flush=True)

    page.get_by_role("button", name="Показать все окна").click()
    page.keyboard.press("Control+a")
    page.get_by_role("button", name="Обсудить вместе").click()
    window("Обсуждение").wait_for()
    talk = seat("Обсуждение")
    talk_room = next(node["room"] for node in board()["nodes"] if node["id"] == talk.get_attribute("data-id"))
    assert page.evaluate("id => rooms.get(id).default_target", talk_room) == "all"
    talk.locator("[data-part=split-target]").select_option(ids["profile"])
    wait("!savingTarget.size")
    prompt = say(talk, "Сравните решения")
    for part in ["чат «Построй кольца»", "чат «Какой пароль?»", "заметка «Облёт заканчиваем у луны»", url]:
        assert part in prompt, (part, prompt)
    print("PASS обсуждение получило материалы всех выбранных окон", flush=True)

    camera_room = next(node["room"] for node in board()["nodes"] if node["id"] == camera.get_attribute("data-id"))
    crowd = [(rings, ids["first"], "кольца"), (camera, camera_room, "камера"), (talk, talk_room, "обсуждение")]
    for chat, room, tag in crowd:
        page.locator(f'#room-list .room-button[data-room="{room}"]').click()
        field = chat.locator("[data-part=split-draft]")
        field.fill(f"Разом {tag}")
        field.press("Enter")
    for chat, _, tag in crowd:
        feed(chat).get_by_text(f"Принято: {tag}").wait_for()
        assert feed(chat).get_by_text("Принято: ").count() == 1
    page.keyboard.press("Escape")
    page.keyboard.press("Control+z")
    talk.wait_for(state="detached")
    state = board()
    assert len(state["nodes"]) == 4 and len(state["wires"]) == 2, state
    print("PASS три чата отвечают одновременно, Ctrl+Z убирает обсуждение с доски", flush=True)

    # Масштаб интерфейса меняет экранные точки: окно всё равно едет ровно за мышью.
    page.evaluate("document.documentElement.style.zoom = 1.25")
    page.get_by_role("button", name="Показать все окна").click()
    page.wait_for_timeout(250)
    grip = note.locator(".cw-card" if page.locator("#canvas-view[data-far]").count() else ".cw-title")
    x, y = middle(grip)
    page.keyboard.down("Alt")
    page.mouse.move(x, y)
    page.mouse.down()
    page.mouse.move(x + 90, y + 45, steps=6)
    page.mouse.up()
    page.keyboard.up("Alt")
    moved = middle(grip)
    assert abs(moved[0] - x - 90) < 3 and abs(moved[1] - y - 45) < 3, (x, y, moved)
    page.evaluate("document.documentElement.style.zoom = ''")
    print("PASS окно идёт за мышью при масштабе интерфейса 125 %", flush=True)

    places = lambda nodes: sorted((n["id"], n["x"], n["y"], n["w"], n["h"]) for n in nodes)
    before = places(board()["nodes"])
    page.reload()
    ready()
    rings.wait_for()
    assert places(board()["nodes"]) == before and page.locator(".canvas-wire").count() == 2
    rings.locator(".cw-title, .cw-card strong").first.click(force=True)  # выбор окна сохраняет доску заново
    assert "Проверь расчёт" in [wire.get("task") for wire in board()["wires"]]
    print("PASS после перезагрузки окна доска на месте", flush=True)

    page.set_viewport_size({"width": 390, "height": 760})
    page.wait_for_timeout(300)
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth + 1")
    bar = page.locator(".canvas-bar").bounding_box()
    assert bar["x"] >= 0 and bar["x"] + bar["width"] <= 391, bar
    page.set_viewport_size({"width": 1500, "height": 900})

    page.evaluate("id => request(roomPath(id), 'DELETE')", ids["first"])
    rings.wait_for(state="detached")
    state = board()
    assert ids["first"] not in {node.get("room") for node in state["nodes"]} and len(state["wires"]) == 1, state
    page.get_by_role("button", name="Показать все окна").click()
    page.wait_for_timeout(250)
    camera.locator(".cw-title, .cw-card strong").first.click(force=True)
    page.keyboard.press("Alt+1")
    page.locator("#feed").get_by_text("Где закончить?").wait_for()
    assert page.locator("#canvas-view").is_hidden() and page.evaluate("mecodeCanvas.panes().length") == 0
    assert not errors, errors
    print("PASS удалённый чат ушёл с доски, выбранный открылся в диалоге", flush=True)

    # Обычное уменьшенное окно, как на доске пользователя: инструменты остаются в своём чате.
    source = page.evaluate("activeId")
    page.evaluate("settingsPreferences.colorMode = 'dark'; applySettingsPreferences()")
    page.set_viewport_size({"width": 1107, "height": 808})
    page.keyboard.press("Alt+4")
    camera = seat("Какой пароль?")
    zoom = page.locator(".canvas-zoom")
    zoom.click()
    for _ in range(2):
        page.get_by_role("button", name="Мельче", exact=True).click()
    expect(zoom).to_have_text("64 %")
    expect(camera).not_to_have_class(re.compile(r"\bis-full\b"))
    report_context(camera, "codex", 10)
    report_context(camera, ids["profile"], 47)
    check_context(camera, 47)
    expect(camera.locator("[data-part=split-voice]")).to_be_visible()
    timeline = camera.locator("[data-part=split-chat-timeline] button")
    for marker in (timeline.first, timeline.last):
        seq = marker.get_attribute("data-seq")
        marker.click()
        expect(feed(camera).locator(f'[data-seq="{seq}"]')).to_be_focused()

    field = camera.locator("[data-part=split-draft]")
    answer = feed(camera).locator(".chat-tools").filter(has=page.locator('[data-icon="quote"]')).last
    answer.hover()
    answer.locator('[data-icon="quote"]').click()
    expect(field).to_have_value(re.compile(r"^Цитата №"))
    assert page.locator("#draft").input_value() == ""
    field.fill("")

    page.evaluate("""id => appendDraftItems(id, [new File([Uint8Array.from(
        atob('iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEklEQVR4nGP4z8DwHxsGk/gkAN7ZH+HcQj0yAAAAAElFTkSuQmCC'),
        c => c.charCodeAt(0))], 'canvas-draft.png', {type:'image/png'})])""", source)
    files = camera.locator("[data-part=split-files]")
    files.get_by_role("button", name="Открыть крупно: canvas-draft.png").click()
    picture = page.locator("dialog.draft-gallery[open] img")
    picture.wait_for()
    wait("document.querySelector('dialog.draft-gallery[open] img')?.naturalWidth === 8")
    page.keyboard.press("Escape")
    files.get_by_role("button", name="Убрать canvas-draft.png").click()

    def room_action(label):
        camera.get_by_role("button", name="Действия с окном", exact=True).click()
        menu = page.locator(".canvas-menu")
        menu.get_by_role("menuitem", name="Действия с чатом", exact=True).click()
        menu.get_by_role("menuitem", name=label, exact=True).click()

    for label, dialog in [("Расход токенов", "tokens"), ("Журнал запусков", "runs"), ("Снимки файлов", "checkpoints"),
                          ("Code Mode (файлы и логи)", "code"), ("Веб-поиск с источниками", "research")]:
        room_action(label)
        expect(page.locator(f"#{dialog}-dialog")).to_be_visible()
        page.locator(f"#close-{dialog}").click()
    room_action("Результаты")
    page.locator("#artifact-title").fill("Результат из окна на доске")
    page.locator("#artifact-text").fill("Проверка выбранного чата")
    page.locator("#artifact-create").click()
    expect(page.locator("#artifacts-list")).to_contain_text("Результат из окна на доске")
    assert page.evaluate("async id => (await request(roomPath(id, '/artifacts'))).some(a => a.title === 'Результат из окна на доске')", source)
    page.locator("#close-artifacts").click()

    camera.locator("[data-part=split-context]").click()
    page.screenshot(path="target/window-tests/canvas-compact-context.png", animations="disabled")
    page.keyboard.press("Escape")

    assert RETRY_PROMPT in say(camera, RETRY_PROMPT)
    # Имитируем старую страницу: скрываем последний ответ, оставляя сообщение для повтора.
    last_answer = f"Ответ номер {len(asked)}"
    page.evaluate("""([id, text]) => {
        const messages = messagesFor(id);
        const answer = [...messages.values()].find(message => message.text === text);
        historyPages.get(id).next = answer.seq;
        messages.delete(answer.seq);
        mecodeCanvas.paneFor(id).renderHistory(true);
    }""", [source, last_answer])
    expect(feed(camera).get_by_text(last_answer, exact=True)).to_have_count(0)
    sent = feed(camera).locator(".message.user", has_text=RETRY_PROMPT)
    sent.hover()
    sent.locator('[data-icon="retry"]').click()
    expected_answer = f"Ответ номер {len(asked) + 1}"
    page.get_by_role("button", name="Повторить", exact=True).click()
    expect(feed(camera).get_by_text(expected_answer, exact=True)).to_be_visible()
    expect(feed(camera).get_by_text(last_answer, exact=True)).to_be_visible()
    expect(sent).to_have_count(2)
    assert RETRY_PROMPT in asked[-1] and page.locator("#draft").input_value() == ""

    sent.last.hover()
    sent.last.locator('[data-icon="edit"]').click()
    page.get_by_role("button", name="Изменить", exact=True).click()
    edited = page.locator(".canvas-window:focus-within [data-part=split-draft]")
    expect(edited).to_have_value(RETRY_PROMPT)
    edited_id = edited.evaluate("draft => mecodeCanvas.paneAt(draft).id")
    assert edited_id != source and page.evaluate("id => rooms.get(id)?.parent_id", edited_id) == source
    expect(field).to_have_value("")
    expect(sent).to_have_count(2)

    edited_feed = feed(page.locator(".canvas-window:focus-within"))
    answer_in_branch = edited_feed.locator(".chat-tools").filter(has=page.locator('[data-icon="quote"]')).last
    answer_in_branch.hover()
    answer_in_branch.locator('[data-icon="branch"]').click()
    page.get_by_role("button", name="Создать ветку", exact=True).click()
    wait("id => rooms.get(mecodeCanvas.current())?.parent_id === id", edited_id)
    expect(page.locator("#canvas-view")).to_be_visible()
    assert not errors, errors
    print("PASS в окне доски при 64% работают история, цитата, фото, действия чата, повтор и ветки", flush=True)


if __name__ == "__main__":
    server = ThreadingHTTPServer(("127.0.0.1", 0), Model)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        with patch.object(browser_smoke, "check", check):
            browser_smoke.run()
    finally:
        server.shutdown()
        server.server_close()
