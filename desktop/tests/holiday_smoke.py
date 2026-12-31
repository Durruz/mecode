"""Новогоднее оформление: снег копится на поле ввода и осыпается, снеговика можно переставить, он кидает снежки. Без сервера и модели."""
from contextlib import contextmanager
import os
from pathlib import Path
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright

NODES = ".snowfall, .snow-cap, .snow-grip, .snowman, .snowplay, .critter"
# Средняя высота сугроба по его контуру.
DEPTH = """()=>{const top=[...document.querySelector('#composer > .snow-cap path').getAttribute('d').matchAll(/(-?[\\d.]+) (-?[\\d.]+)/g)]
    .map(m=>[+m[1],+m[2]]).filter(p=>p[1]<-.4&&p[0]>30);return -top.reduce((sum,p)=>sum+p[1],0)/top.length}"""
# Прямоугольники в точках окна: поле, сугроб, снеговик и то, что он не должен закрывать.
PLACE = """()=>{
    const box=e=>{const r=e.getBoundingClientRect();return {left:r.left,right:r.right,top:r.top,bottom:r.bottom,width:r.width}};
    const main=document.querySelector('#chat-panes > main'), field=main.querySelector('#composer');
    const near=[main.querySelector('.orbit-welcome h2'),...main.querySelectorAll('.composer-companion')].filter(e=>e?.checkVisibility());
    const words=e=>{const r=document.createRange();r.selectNodeContents(e);return e.matches('h2')?box(r):box(e)};
    return {field:box(field),cap:box(field.querySelector('.snow-cap path')),man:box(main.querySelector('.snowman')),near:near.map(words),zoom:Number(document.documentElement.style.zoom)||1};
}"""
SNOW = """()=>{const c=document.querySelector('main > .snowfall');if(!c.width)return null;
    const d=c.getContext('2d').getImageData(0,0,c.width,c.height).data;let n=0,sum=0;
    for(let i=3;i<d.length;i+=4)if(d[i]){n++;sum=(sum*31+i)%1000000007}return {n,sum}}"""


def settled(page, check):
    """Окно перестраивается не мгновенно. На медленной машине важно, чем всё закончилось, а не середина движения."""
    for left in range(30, -1, -1):
        try:
            return check()
        except AssertionError:
            if not left:
                raise
            page.wait_for_timeout(100)


def on_shelf(page, title, own_spot=False):
    settled(page, lambda: placed(page, title, own_spot))


def placed(page, title, own_spot):
    at = page.evaluate(PLACE)
    field, cap, man, zoom = at["field"], at["cap"], at["man"], at["zoom"]
    assert abs(cap["left"] - field["left"]) < 4 * zoom and abs(cap["right"] - field["right"]) < 4 * zoom, (title, at)
    assert cap["top"] < field["top"] - 4 * zoom and field["top"] < cap["bottom"] < field["top"] + 24 * zoom, (title, at)
    assert field["top"] - 20 * zoom < man["bottom"] < field["top"] + 7 * zoom, (title, at)
    assert field["left"] < man["left"] and man["right"] < field["right"], (title, at)
    for other in [] if own_spot else at["near"]:  # своё место человек выбирает сам
        apart = other["right"] <= man["left"] + 1 or other["left"] >= man["right"] - 1 or other["bottom"] <= man["top"] + 1
        assert apart, (title, other, man, field)


@contextmanager
def window(ui):
    """Окно Mecode без сервера: страница и список ошибок."""
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel=os.environ.get("MECODE_TEST_BROWSER", "chrome"), headless=True)
        page = browser.new_page(viewport={"width": 1280, "height": 800}, locale="ru-RU")
        page.set_default_timeout(8000)
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))

        def assets(route):
            url = urlsplit(route.request.url)
            path = (ui / (unquote(url.path).lstrip("/") or "index.html")).resolve()
            if url.netloc == "mecode.test" and path.is_relative_to(ui) and path.is_file():
                return route.fulfill(path=path)
            route.abort()

        page.route("**/*", assets)
        page.goto("http://mecode.test/", wait_until="domcontentloaded")
        page.wait_for_timeout(500)
        errors.clear()  # без сервера окно само сообщает об отсутствии связи
        yield page, errors
        browser.close()


def run(ui):
    shots = Path("target/window-tests")
    shots.mkdir(parents=True, exist_ok=True)
    with window(ui) as (page, errors):
        def moving():
            before = page.evaluate(SNOW)
            page.wait_for_timeout(350)
            after = page.evaluate(SNOW)
            assert before and before["n"] and after["n"], (before, after)
            return before["sum"] != after["sum"]

        # Сначала выключено, и от оформления нет ни одного узла.
        assert page.locator(NODES).count() == 0
        plain = page.locator("#composer").bounding_box()
        page.evaluate("openSettings('appearance')")
        toggle = page.locator(".holiday-card input")
        assert not toggle.is_checked()
        toggle.click()
        # Настройки закрывают чат, поэтому сугроб и снеговик видны прямо на карточке.
        card = page.locator(".holiday-card")
        assert card.locator(".snow-cap").is_visible() and card.locator(".snowman").is_visible()
        page.wait_for_timeout(700)
        page.screenshot(path=str(shots / "holiday-settings.png"))
        assert not moving(), "за окном настроек снег замирает"
        page.evaluate("document.getElementById('settings-dialog').close()")
        page.wait_for_timeout(200)
        assert moving(), "снег идёт"
        print("PASS включение из настроек", flush=True)

        # Снег не мешает: он под содержимым и пропускает нажатия.
        assert page.locator("main > .snowfall").evaluate("e=>[getComputedStyle(e).zIndex,getComputedStyle(e).pointerEvents]") == ["-1", "none"]
        hit = page.evaluate("""()=>['main > .snowman','#composer > .snow-cap path'].map(s=>{const r=document.querySelector(s).getBoundingClientRect();
            return document.elementFromPoint(r.left+r.width/2,r.top+r.height/2).closest('.snowman,.snow-cap')===null})""")
        assert hit == [False, True], hit  # снеговика можно взять, сугроб нажатиям не мешает

        # Снег копится сам, а при отправке сообщения осыпается.
        stage = page.locator(".snowplay")
        low = page.evaluate(DEPTH)
        page.wait_for_timeout(3200)
        grown = page.evaluate(DEPTH)
        assert grown > low + .03, (low, grown)
        page.evaluate("holiday.shed($('composer'))")
        page.wait_for_timeout(250)
        assert stage.is_visible()
        page.screenshot(path=str(shots / "holiday-shed.png"))
        page.wait_for_timeout(2300)

        def landed(low, high):
            """Комья или снежок долетели и пропали, сугроб нужной высоты."""
            def check():
                depth = page.evaluate(DEPTH)
                assert stage.is_hidden() and low < depth < high, (depth, stage.is_hidden())
            settled(page, check)
        landed(-1, 4)
        print("PASS снег копится и осыпается", flush=True)

        # Нажатие — снежок, перетаскивание — новое место, которое запоминается.
        snowman = page.locator("main > .snowman")
        def middle():
            box = snowman.bounding_box()
            return box["x"] + box["width"] / 2, box["y"] + box["height"] * .72

        def stands(left, room, title):
            """Снеговик в итоге стоит там, куда его поставили."""
            def check():
                assert abs(middle()[0] - left) < room, (title, middle(), left)
            settled(page, check)

        x, y = middle()
        page.mouse.click(x, y)
        page.wait_for_timeout(500)
        assert stage.is_visible(), "снежок летит"
        page.wait_for_timeout(2200)
        landed(1.5, 1000)
        assert page.evaluate("localStorage.getItem('mecode.holiday.snowman')") is None
        page.mouse.move(x, y)
        page.mouse.down()
        page.mouse.move(x - 240, y - 90, steps=6)
        assert abs(middle()[0] - x + 240) < 12, (middle(), x)
        page.mouse.up()
        page.wait_for_timeout(1100)
        put = middle()
        assert abs(put[0] - x + 240) < 6 and abs(put[1] - y) < 14, (put, x, y)
        page.set_viewport_size({"width": 1000, "height": 800})
        page.wait_for_timeout(300)
        on_shelf(page, "переставлен, окно уже", own_spot=True)
        page.set_viewport_size({"width": 1280, "height": 800})
        page.wait_for_timeout(300)
        stands(put[0], 3, "окно снова широкое")
        page.evaluate("localStorage.removeItem('mecode.holiday.snowman')")
        print("PASS снеговик кидает снежок и остаётся там, куда его поставили", flush=True)

        for design in page.evaluate("Object.keys(workDesigns)"):
            for mode in page.evaluate("d=>designModes[d]||['light','dark']", design):
                page.evaluate("([d,m])=>{chooseDesign(d);setDesktopPreference('colorMode',m)}", [design, mode])
                for width, height in ((1280, 800), (620, 760), (390, 760)):
                    page.set_viewport_size({"width": width, "height": height})
                    page.wait_for_timeout(260)
                    on_shelf(page, (design, mode, width))
                page.set_viewport_size({"width": 1280, "height": 800})
        page.evaluate("chooseDesign('clay')")
        page.evaluate("localStorage.setItem('mecode.display.scale','125');applyDisplayOptions()")
        page.wait_for_timeout(400)
        on_shelf(page, "масштаб 125%")
        x, y = middle()
        page.mouse.move(x, y)
        page.mouse.down()
        page.mouse.move(x - 150, y - 40, steps=5)
        page.mouse.up()
        page.wait_for_timeout(1000)
        stands(x - 150, 7, "масштаб 125%")
        page.evaluate("localStorage.removeItem('mecode.holiday.snowman')")
        page.evaluate("localStorage.removeItem('mecode.display.scale');applyDisplayOptions()")
        print("PASS сугроб и снеговик на месте во всех дизайнах", flush=True)

        # Строка о работе агента появляется над полем: снеговик остаётся на снегу и не закрывает её.
        # Меряем в том же вызове: без чата окно само прячет строку при следующей отрисовке.
        words, man, field = page.evaluate("""()=>{const box=$('turn-activity');box.innerHTML='<div class="turn-card"><span class="turn-line"><span class="turn-phase">'+'Читает файлы проекта. '.repeat(30)+'</span></span></div>';box.hidden=false;
            const at=['.turn-line','main > .snowman','#composer'].map(s=>{const r=document.querySelector(s).getBoundingClientRect();return {left:r.left,right:r.right,top:r.top,bottom:r.bottom}});
            box.hidden=true;box.replaceChildren();return at}""")
        assert abs(man["bottom"] - field["top"]) < 20 and words["right"] <= man["left"] + 1 and words["bottom"] <= field["top"], (words, man, field)

        # Без анимаций снега нет, сугроб остаётся.
        page.evaluate("document.documentElement.dataset.animations='false'")
        assert page.locator("main > .snowfall").is_hidden() and page.locator("#composer > .snow-cap").is_visible()
        page.wait_for_timeout(200)
        page.mouse.click(*middle())
        page.wait_for_timeout(500)
        assert stage.count() == 0 or stage.is_hidden(), "без анимаций ничего не летает"
        page.evaluate("delete document.documentElement.dataset.animations")
        page.wait_for_timeout(200)
        assert moving()

        # Выбор переживает перезапуск, а выключение возвращает поле на место.
        page.evaluate("chooseDesign('clay')")
        page.reload(wait_until="domcontentloaded")
        page.wait_for_timeout(500)
        assert page.locator("main > .snowman").is_visible() and moving()
        page.evaluate("setDesktopPreference('holiday',false)")
        page.wait_for_timeout(200)
        assert page.locator(NODES).count() == 0
        back = page.locator("#composer").bounding_box()
        assert all(abs(back[key] - plain[key]) < 1 for key in plain), (plain, back)
        # Быстрые переключения не оставляют лишнего.
        page.evaluate("for(let i=0;i<9;i++)setDesktopPreference('holiday',i%2===0)")
        page.wait_for_timeout(200)
        assert page.locator("main > .snowman").count() == 1 and page.locator("#composer > .snow-cap").count() == 1 and page.locator("main > .snowfall").count() == 1
        assert not [e for e in errors if "holiday" in e or "snow" in e], errors
        print("PASS без анимаций, после перезапуска и выключения", flush=True)


if __name__ == "__main__":
    run(Path(__file__).resolve().parents[1] / "ui")
