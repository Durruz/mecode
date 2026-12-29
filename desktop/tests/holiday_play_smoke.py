"""Новогоднее оформление, игра со снегом: шар катают, поднимают и бросают, персонаж надевает шапку и собирает снеговика. Без сервера и модели."""
from pathlib import Path

from holiday_smoke import NODES, window

# Высота снега над полем в точках x (доли ширины) по нарисованному контуру.
HEIGHTS = """([box,parts])=>{const field=document.querySelector(box),all=[...field.querySelector(':scope > .snow-cap path').getAttribute('d').matchAll(/(-?[\\d.]+) (-?[\\d.]+)/g)]
    .map(m=>[+m[1],+m[2]]).filter(p=>p[1]<0);
    return parts.map(part=>{const x=part*field.offsetWidth;return -all.reduce((a,b)=>Math.abs(a[0]-x)<Math.abs(b[0]-x)?a:b)[1]})}"""
# Самое крупное пятно на холсте снежков: где шар и какой он ширины, в точках окна.
BALL = """()=>{const c=document.querySelector('.snowplay');if(!c||c.hidden||!c.width)return null;
    const k=c.width/c.getBoundingClientRect().width,d=c.getContext('2d').getImageData(0,0,c.width,c.height).data,seen=new Uint8Array(c.width*c.height);let best=null;
    for(let i=0;i<seen.length;i++){if(seen[i]||d[i*4+3]<200)continue;let n=0,l=1e9,r=0,t=1e9,b=0;const go=[i];seen[i]=1;
      while(go.length){const p=go.pop(),x=p%c.width,y=(p-x)/c.width;n++;l=Math.min(l,x);r=Math.max(r,x);t=Math.min(t,y);b=Math.max(b,y);
        for(const q of [p-1,p+1,p-c.width,p+c.width])if(q>=0&&q<seen.length&&!seen[q]&&d[q*4+3]>=200){seen[q]=1;go.push(q)}}
      if(!best||n>best.n)best={n,x:(l+r)/2/k,y:(t+b)/2/k,size:(r-l)/k}}
    return best}"""
LOOK = "()=>[...document.querySelectorAll('.critter [class^=px-]')].map(p=>p.getAttribute('d')).join('|')"
MAN = "()=>[...document.querySelectorAll('main > .snowman .snowman-pixels path')].map(p=>p.getAttribute('d')).join('|')"
HAT = "()=>document.querySelector('.critter .px-a').getAttribute('d')!==''"
# Где взяться за персонажа: область захвата есть в любой позе, а отдельные цвета шапка закрывает.
BODY = "()=>{const r=document.querySelector('.critter-hold').getBoundingClientRect();return [(r.left+r.right)/2,r.bottom-r.height*.35]}"


def run(ui):
    shots = Path("target/window-tests")
    shots.mkdir(parents=True, exist_ok=True)
    with window(ui) as (page, errors):
        mouse, stage, held = page.mouse, page.locator(".snowplay"), page.locator(".snow-grip .is-held")

        def field(box="#composer"):
            at = page.locator(box).bounding_box()
            return at["x"], at["y"], at["width"]

        def heights(*parts, box="#composer"):
            return page.evaluate(HEIGHTS, [box, list(parts)])

        def fresh():
            """Ровный нетронутый сугроб и пустой слой снежков."""
            mouse.move(5, 5)
            page.evaluate("setDesktopPreference('holiday',false)")
            page.wait_for_timeout(60)
            page.evaluate("setDesktopPreference('holiday',true)")
            page.wait_for_timeout(150)

        def roll(start, end, lift=0, box="#composer", step=8):
            """Взяться за снег и провести по нему. Кнопка остаётся нажатой."""
            left, top, width = field(box)
            y, x, stop = top - 6 * scale(), left + start * width, left + end * width
            mouse.move(x, y)
            mouse.down()
            while abs(stop - x) > .5:
                x += max(-step, min(step, stop - x))
                mouse.move(x, y)
            for part in range(1, 7 if lift else 1):
                mouse.move(x, y - lift * part / 6)
            page.wait_for_timeout(150)
            return x, y - lift

        def scale():
            return page.evaluate("Number(document.documentElement.style.zoom)||1")

        def calm(limit=4000):
            page.wait_for_function("()=>{const c=document.querySelector('.snowplay');return !c||c.hidden}", timeout=limit)

        page.evaluate("chooseDesign('clay');setDesktopPreference('colorMode','dark')")
        fresh()

        # Захват: только полоса над полем. Рисунок сугроба, текст и кнопки она не закрывает.
        left, top, width = field()
        over = page.evaluate("""([x,y])=>[-6,2,14].map(d=>document.elementFromPoint(x,y+d)?.closest('.snow-grip,.snow-cap')?.getAttribute('class')??null)""", [left + width * .4, top])
        assert over == ["snow-grip", None, None], over
        first = page.evaluate("""()=>['.critter .px-o','main > .snowman .snowman-pixels .px-w'].map(s=>{const r=document.querySelector(s).getBoundingClientRect();
            return Boolean(document.elementFromPoint(r.left+r.width/2,r.top+r.height*.6)?.closest('.critter,.snowman'))})""")
        assert first == [True, True], first

        # Черновик, выделение и фокус после игры те же.
        page.evaluate("()=>{const d=$('draft');d.focus();d.value='Черновик сообщения';d.setSelectionRange(3,9)}")
        draft = "()=>{const d=$('draft');return [d.value,d.selectionStart,d.selectionEnd,document.activeElement===d]}"
        kept = page.evaluate(draft)

        # Шар растёт, за ним колея, соседние холмы целы.
        before = heights(.2, .45, .7)
        x, y = roll(.6, .52)
        small = page.evaluate(BALL)
        mouse.up()
        calm()
        fresh()
        x, y = roll(.6, .3)
        big = page.evaluate(BALL)
        page.screenshot(path=str(shots / "holiday-ball.png"))
        after = heights(.2, .45, .7)
        assert held.count() == 1 and small and big and big["size"] > small["size"] + 8, (small, big)
        assert abs(big["x"] - x) < 5 and big["size"] < 46, (big, x)
        assert after[1] < 3 < before[1] and abs(after[0] - before[0]) < 1.5 and abs(after[2] - before[2]) < 1.5, (before, after)
        # Поднять: размер сохраняется, шар идёт за курсором.
        mouse.move(x + 30, y - 40, steps=4)
        mouse.move(x + 60, y - 90, steps=4)
        page.wait_for_timeout(200)
        lifted = page.evaluate(BALL)
        assert abs(lifted["size"] - big["size"]) < 4 and abs(lifted["x"] - x - 60) < 4 and abs(lifted["y"] - y + 90) < 4, (big, lifted)
        # Опустить обратно и медленно отпустить: остаётся бугорок, слой снежков засыпает.
        mouse.move(x + 60, y, steps=8)
        page.wait_for_timeout(200)
        mouse.up()
        page.wait_for_timeout(60)
        assert held.count() == 0
        calm()
        bump = heights((x + 60 - left) / width, .55)
        assert bump[0] > 7 and bump[1] < 4, bump
        assert page.evaluate(draft) == kept, (kept, page.evaluate(draft))
        print("PASS шар растёт, поднимается и ложится бугорком", flush=True)

        # Бросок: шар летит в сторону движения. За край скатывается сам и падает вниз, снег не возвращается.
        fresh()
        x, y = roll(.5, .3, lift=70)
        for part in range(1, 6):
            mouse.move(x + part * 22, y - part * 6)
        mouse.up()
        page.wait_for_timeout(50)
        flying = page.evaluate(BALL)
        assert flying and flying["x"] > x + 60, (flying, x)
        calm()
        fresh()
        x, _ = roll(.3, .004)
        mouse.move(left - 14, top - 6, steps=3)
        page.wait_for_timeout(40)
        assert held.count() == 0, "за краем опоры нет"
        falls = [page.evaluate(BALL)]
        for _ in range(3):
            page.wait_for_timeout(60)
            falls.append(page.evaluate(BALL))
        falls = [ball["y"] for ball in falls if ball and ball["size"] > 14]
        assert len(falls) >= 2 and falls == sorted(falls) and falls[-1] > top, falls
        mouse.up()
        calm()
        assert max(heights(.05, .15, .25)) < 4, heights(.05, .15, .25)
        print("PASS бросок и падение за край", flush=True)

        # Без нажатия: медленно приминает, взмахом счищает.
        def sweep(step, pause):
            fresh()
            whole = sum(heights(.3, .4, .5))
            for x in range(int(left + width * .2), int(left + width * .6), step):
                mouse.move(x, top - 6)
                page.wait_for_timeout(pause)
            return whole - sum(heights(.3, .4, .5))
        # Занятый компьютер рвёт движение на отдельные рывки, и это уже не взмах: тогда повторяем.
        for _ in range(3):
            slow, fast = sweep(4, 25), sweep(40, 5)
            if fast > slow * 2 and slow > .1:
                break
        assert fast > slow * 2 and slow > .1, (slow, fast)
        calm()

        # Поле сдвинулось под неподвижным курсором: снег на месте.
        fresh()
        mouse.move(left + width * .4, top - 6)
        whole = heights(.1, .2, .3)
        for size in (1200, 1100, 1000, 1280):
            page.set_viewport_size({"width": size, "height": 800})
            page.wait_for_timeout(60)
        assert all(now > was - .3 for was, now in zip(whole, heights(.1, .2, .3))), (whole, heights(.1, .2, .3))

        # Прерванный жест: шар рассыпается на месте и никуда не летит.
        for title, stop in (("отправка", "holiday.shed($('composer'))"), ("смена чата", "window.wasRoom=activeId;activeId='other'"), ("настройки", "openSettings('appearance')")):
            fresh()
            roll(.6, .35)
            page.evaluate(stop)
            page.wait_for_timeout(120)
            assert held.count() == 0, title
            page.evaluate("()=>{if('wasRoom' in window){activeId=window.wasRoom;delete window.wasRoom}$('settings-dialog').close()}")
            mouse.up()
            calm()
        print("PASS взмах курсором и прерванные жесты", flush=True)

        # Время нажатия бывает позже начала кадра. Раньше сцена искала кадр номер −1, и снег замирал до перезапуска.
        fresh()
        broken = len(errors)
        page.evaluate("()=>{const now=performance.now;performance.now=()=>now.call(performance)+60;try{holiday.meet()}finally{delete performance.now}}")
        page.wait_for_timeout(1000)
        assert len(errors) == broken and page.evaluate(HAT), errors[broken:]

        # Персонаж: первое нажатие — снеговик осыпался, шапка и прыжок. Второе — снеговик собран, поза исходная.
        fresh()
        page.evaluate("()=>{const d=$('draft');d.focus();d.setSelectionRange(3,9)}")
        rest, man = page.evaluate(LOOK), page.evaluate(MAN)
        # Позы записывает сама страница. Опрос снаружи на медленной машине пропускал бы кадры.
        page.evaluate("""()=>{window.poses=new Set();const add=()=>poses.add([...document.querySelectorAll('.critter [class^=px-]')].map(p=>p.getAttribute('d')).join('|'));
            new MutationObserver(add).observe(document.querySelector('.critter'),{subtree:true,attributes:true,attributeFilter:['d']})}""")

        def until(state, title):
            for _ in range(160):
                if state():
                    return
                page.wait_for_timeout(50)
            raise AssertionError((title, page.evaluate("poses.size"), page.evaluate(HAT), errors))

        mouse.click(*page.evaluate(BODY))
        until(lambda: page.evaluate(HAT) and page.evaluate(MAN).strip("|") == "", "шапка надета, снеговик осыпался")
        assert page.evaluate("poses.size") >= 2, "прыжок виден"
        page.evaluate("poses.clear()")
        until(lambda: page.evaluate("poses.size") >= 4, "в шапке персонаж двигается")
        page.screenshot(path=str(shots / "holiday-hat.png"))
        mouse.click(*page.evaluate(BODY))
        page.wait_for_timeout(300)
        mouse.click(*page.evaluate(BODY))  # повторное нажатие сборку не прерывает
        until(lambda: (page.evaluate(HAT), page.evaluate(MAN) == man, page.evaluate(LOOK) == rest) == (False, True, True), "снеговик собран, поза исходная")
        assert page.evaluate(draft) == kept
        # Перетаскивание сцену не запускает, даже если вернуться к началу. На новом месте персонаж стоит на снегу.
        x, y = page.evaluate(BODY)
        mouse.move(x, y)
        mouse.down()
        mouse.move(x - 30, y - 30, steps=4)
        mouse.move(x, y, steps=4)
        mouse.up()
        page.wait_for_timeout(500)
        assert not page.evaluate(HAT) and page.evaluate(MAN) == man
        mouse.move(x, y)
        mouse.down()
        mouse.move(x - 330, y - 30, steps=6)
        mouse.up()
        page.wait_for_timeout(500)
        moved = page.evaluate(BODY)
        assert abs(moved[0] - x + 330) < 6, (moved, x)
        feet = page.evaluate("()=>Math.max(...[...document.querySelectorAll('.critter [class^=px-]')].filter(p=>p.getAttribute('d')).map(p=>p.getBoundingClientRect().bottom))")
        ground = top - heights((moved[0] - left) / width)[0]
        assert abs(feet - ground) < 5, (feet, ground)
        print("PASS персонаж: шапка, катание, сборка снеговика, перенос", flush=True)

        # Серия нажатий на снеговика: несколько снежков в воздухе сразу.
        box = page.locator("main > .snowman").bounding_box()
        for _ in range(4):
            mouse.click(box["x"] + box["width"] / 2, box["y"] + box["height"] * .72)
        page.wait_for_timeout(620)
        assert stage.is_visible()
        page.screenshot(path=str(shots / "holiday-volley.png"))
        calm(6000)

        # Разные ширины и масштаб: шар под курсором.
        for size, zoom in ((390, 100), (620, 100), (1280, 125)):
            page.set_viewport_size({"width": size, "height": 800})
            page.evaluate("z=>{localStorage.setItem('mecode.display.scale',String(z));applyDisplayOptions()}", zoom)
            page.wait_for_timeout(300)
            fresh()
            x, _ = roll(.6, .25)
            ball = page.evaluate(BALL)
            assert ball and abs(ball["x"] - x) < 6 and ball["size"] > 12, (size, zoom, ball, x)
            mouse.up()
            calm()
            page.evaluate("()=>{const c=document.querySelector('.composer-companion.crab');delete c.dataset.offset;c.style.removeProperty('--companion-x');holiday.moved()}")
            page.wait_for_timeout(250)
            start = page.evaluate(BODY)
            mouse.move(*start)
            mouse.down()
            mouse.move(start[0] - 60, start[1] - 10, steps=5)
            mouse.up()
            page.wait_for_timeout(350)
            assert abs(page.evaluate(BODY)[0] - start[0] + 60) < 6, (size, zoom, start, page.evaluate(BODY))
        page.evaluate("localStorage.removeItem('mecode.display.scale');applyDisplayOptions()")
        page.set_viewport_size({"width": 1280, "height": 800})
        print("PASS ширина окна и масштаб", flush=True)

        # Соседняя панель: у каждой свой снег.
        page.evaluate("()=>{const p=chatPanes[0].root;p.hidden=false;$('chat-panes').classList.add('is-split');$('chat-panes').dataset.count=2}")
        page.wait_for_timeout(300)
        fresh()
        other = "#" + page.evaluate("()=>{const c=chatPanes[0].root.querySelector('.composer');c.id||='other-composer';return c.id}")
        for mine, theirs in (("#composer", other), (other, "#composer")):
            still = heights(.3, .4, .5, box=theirs)
            roll(.6, .25, box=mine)
            assert max(heights(.35, .45, box=mine)) < 3.5, (mine, heights(.35, .45, box=mine))
            mouse.up()
            calm()
            now = heights(.3, .4, .5, box=theirs)
            assert all(abs(a - b) < 1.5 for a, b in zip(still, now)), (theirs, still, now)
            fresh()
        page.evaluate("()=>{chatPanes[0].root.hidden=true;$('chat-panes').classList.remove('is-split');syncChatGrid()}")
        page.wait_for_timeout(200)
        print("PASS у каждой панели свой снег", flush=True)

        # Четыре чата открыты по-настоящему: поля помещаются в панели вместе с сугробом.
        page.evaluate("""()=>{for(const id of ['a','b','c','d'])rooms.set(id,{id,name:id,title:id,participants:[],busy:[]});activeId='a';renderFeed();
            chatPanes.forEach((pane,i)=>pane.open('bcd'[i],true))}""")
        for design in ("clay", "classic", "orbit", "studio", "paper", "focus", "terminal"):
            page.evaluate("d=>chooseDesign(d)", design)
            for height, on in ((800, True), (800, False), (725, False), (725, True)):
                page.set_viewport_size({"width": 1280, "height": height})
                page.evaluate("v=>setDesktopPreference('holiday',v)", on)
                page.wait_for_timeout(90)
                cut = page.evaluate("()=>[...document.querySelectorAll('#chat-panes > .conversation .composer-area')].map(area=>area.scrollHeight-area.clientHeight)")
                assert cut == [0] * 4, (design, height, on, cut)
        page.set_viewport_size({"width": 1280, "height": 800})
        page.evaluate("()=>{for(const pane of chatPanes)pane.close();rooms.clear();activeId=null;chooseDesign('clay');renderFeed()}")
        page.wait_for_timeout(200)
        assert page.locator("main .home-idle").count() == 1
        print("PASS четыре чата: поля видны целиком", flush=True)

        # Место снеговика вырезано из области захвата. Карточка хода забирает его к себе, и снег под ним снова можно брать.
        strips = "()=>(document.querySelector('#composer .snow-grip path').getAttribute('d').match(/M/g)||[]).length"
        page.evaluate("()=>{const f=$('feed');f.replaceChildren();for(let i=0;i<9;i++)f.append(node('div','message','Сообщение '+i))}")
        page.wait_for_timeout(200)
        assert page.evaluate(strips) == 2
        for hidden, count in ((False, 1), (True, 2)):
            # Без сервера refreshLiveTurns каждую секунду скрывает карточку. Держим её в нужном
            # состоянии до кадра, в котором изменится область захвата.
            page.wait_for_function(f"""([hidden,count])=>{{
                const card=$('turn-activity');
                if(card.hidden!==hidden) card.hidden=hidden;
                return ({strips})()===count;
            }}""", arg=[hidden, count], timeout=500)
        page.evaluate("()=>renderFeed()")
        page.wait_for_timeout(200)
        print("PASS место снеговика обновляется сразу", flush=True)

        # Без анимаций сцена стоит. После выключения возвращается обычный краб.
        page.evaluate("document.documentElement.dataset.animations='false'")
        page.wait_for_timeout(150)
        rest = page.evaluate(LOOK)
        mouse.click(*page.evaluate(BODY))
        page.wait_for_timeout(300)
        assert page.evaluate(LOOK) == rest and page.evaluate(MAN) == man
        left, top, width = field()
        roll(.6, .4)
        mouse.up()
        assert heights(.5)[0] > 4 and (stage.count() == 0 or stage.is_hidden())
        page.evaluate("delete document.documentElement.dataset.animations;chooseDesign('classic')")
        page.evaluate("setDesktopPreference('holiday',false)")
        page.wait_for_timeout(200)
        assert page.locator(NODES).count() == 0
        plain = page.evaluate("""()=>['crab','cat'].map(n=>{const e=document.querySelector('.composer-companion.'+n);return [e.offsetWidth,e.offsetHeight,getComputedStyle(e,'::before').display!=='none',e.checkVisibility()]})""")
        assert plain == [[34, 27, True, True]] * 2, plain
        assert not [e for e in errors if any(word in e for word in ("holiday", "snow", "critter", "null"))], errors
        print("PASS без анимаций и после выключения", flush=True)


if __name__ == "__main__":
    run(Path(__file__).resolve().parents[1] / "ui")
