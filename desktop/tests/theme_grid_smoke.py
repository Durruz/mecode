"""Check the real settings UI in a fresh Chromium profile, with no server or model calls."""
import os
from pathlib import Path
from urllib.parse import unquote, urlsplit
from playwright.sync_api import sync_playwright

def run(ui):
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel=os.environ.get("MECODE_TEST_BROWSER", "chrome"), headless=True)
        page = browser.new_page(viewport={"width": 1280, "height": 800}, locale="ru-RU")
        def assets(route):
            url = urlsplit(route.request.url)
            path = (ui / (unquote(url.path).lstrip("/") or "index.html")).resolve()
            if url.netloc == "mecode.test" and path.is_relative_to(ui) and path.is_file():
                return route.fulfill(path=path)
            route.abort()
        page.route("**/*", assets)
        page.goto("http://mecode.test/", wait_until="domcontentloaded")
        page.evaluate("openSettings('appearance')")
        page.wait_for_timeout(600)  # карточки появляются по очереди
        cards = page.locator("#settings-dialog .design-choice")
        total = page.evaluate("Object.keys(workDesigns).length")
        assert cards.count() == total == 7
        for width, ncols in [(1280,3),(1024,3),(900,2),(520,2),(390,1),(320,1)]:
            page.set_viewport_size({"width":width,"height":800})
            dims=cards.evaluate_all("""cards => cards.map(c=>{
                const b=n=>{const r=n.getBoundingClientRect();return {x:r.x,y:r.y,w:r.width,h:r.height,right:r.right,bottom:r.bottom}};
                return {c:b(c),p:b(c.querySelector('.design-preview')),n:b(c.querySelector('strong')),d:b(c.querySelector('small')),overflow:c.scrollWidth-c.clientWidth};
            })""")
            cols = len({round(d["c"]["x"]) for d in dims})
            rows = len({round(d["c"]["y"]) for d in dims})
            print(f"{width}: {cols}x{rows}, max card height {max(d['c']['h'] for d in dims):.1f}",flush=True)
            assert cols == ncols and rows == -(-total//cols), dims
            for d in dims:
                assert d["p"]["w"] > 0 and d["p"]["right"] <= d["n"]["x"]
                assert d["d"]["bottom"] <= d["c"]["bottom"] and d["overflow"] <= 1
        page.set_viewport_size({"width":1280,"height":800})
        for i in [1,3,4,0]:
            cards.nth(i).focus()
            cards.nth(i).press("Enter")
            assert cards.nth(i).get_attribute("aria-pressed") == "true"
            assert page.locator("#settings-dialog .design-choice[aria-pressed=true]").count() == 1
            assert cards.nth(i).locator("strong").evaluate("e => getComputedStyle(e,'::after').content.includes('✓')")
        # Повторное нажатие на выбранную тему меняет светлый вид на тёмный и обратно. У одновидовых не меняет ничего.
        look = lambda: page.evaluate("[document.documentElement.dataset.design,document.documentElement.dataset.mode,document.querySelector('[data-preference=colorMode]').value]")
        page.evaluate("setDesktopPreference('colorMode','dark')")
        card = lambda key: page.locator(f"#settings-dialog [data-design-choice={key}]")
        card("orbit").click()
        page.wait_for_timeout(700)
        assert look()[:2] == ["orbit", "dark"], look()
        for mode in ("light", "dark"):
            card("orbit").click()
            page.wait_for_timeout(700)
            assert look() == ["orbit", mode, mode], look()
        card("focus").click()
        page.wait_for_timeout(120)
        card("focus").click()  # второе нажатие не ждёт конца перехода
        page.wait_for_timeout(700)
        assert look() == ["focus", "light", "light"], look()
        card("terminal").click()
        page.wait_for_timeout(700)
        card("terminal").click()
        page.wait_for_timeout(300)
        assert look() == ["terminal", "dark", "light"] and not card("terminal").get_attribute("title"), look()
        card("clay").click()
        page.wait_for_timeout(700)
        assert look() == ["clay", "light", "light"] and card("clay").get_attribute("title"), look()
        shown = card("clay").locator(".design-shot").last
        assert shown.evaluate("e=>getComputedStyle(e).clipPath") != card("orbit").locator(".design-shot").last.evaluate("e=>getComputedStyle(e).clipPath")
        # Превью: где есть выбор, рядом светлая и тёмная половины с рваной границей, иначе один вид.
        halves = page.evaluate("Object.fromEntries([...document.querySelectorAll('#settings-dialog .design-choice')].map(c=>[c.dataset.designChoice,[...c.querySelectorAll('.design-shot')].map(s=>s.dataset.look.split('-').pop())]))")
        assert halves == {key: ["light"] if key == "paper" else ["dark"] if key in ("studio", "terminal") else ["light", "dark"] for key in halves}, halves
        clip = page.locator("[data-design-choice=clay] .design-shot").last.evaluate("e=>getComputedStyle(e).clipPath")
        assert clip.startswith("polygon(") and clip.count(",") >= 9, clip
        page.evaluate("document.getElementById('settings-dialog').close()")
        # Значки стоят по центру своих кнопок в каждом дизайне, а символов шрифта вместо рисунков нет.
        for design in page.evaluate("Object.keys(workDesigns)"):
            page.evaluate("d=>chooseDesign(d)", design)
            page.wait_for_timeout(200)
            wrong = page.evaluate("""()=>{const bad=[];for(const b of document.querySelectorAll('button,summary')){
                const r=b.getBoundingClientRect();if(!b.checkVisibility({visibilityProperty:true,opacityProperty:true})||!r.width||r.right<0||r.left>innerWidth)continue;
                const text=b.innerText.trim(),svg=[...b.querySelectorAll('svg')].filter(s=>s.checkVisibility());
                if(text&&/^[^\\p{L}\\p{N}]{1,4}$/u.test(text)){bad.push([b.id||b.className,'символ '+text]);continue;}
                if(text||svg.length!==1||b.closest('.chat-timeline'))continue;
                let q=null;for(const p of svg[0].querySelectorAll('path,rect,circle')){const g=p.getBBox(),m=p.getScreenCTM(),x=[m.a*g.x+m.e,m.a*(g.x+g.width)+m.e],y=[m.d*g.y+m.f,m.d*(g.y+g.height)+m.f];
                  q=q?[Math.min(q[0],...x),Math.max(q[1],...x),Math.min(q[2],...y),Math.max(q[3],...y)]:[Math.min(...x),Math.max(...x),Math.min(...y),Math.max(...y)];}
                const dx=(q[0]+q[1])/2-(r.left+r.right)/2,dy=(q[2]+q[3])/2-(r.top+r.bottom)/2;
                if(Math.abs(dx)>1.3||Math.abs(dy)>1.3)bad.push([b.id||b.className,dx.toFixed(1),dy.toFixed(1)]);}
              return bad;}""")
            assert not wrong, (design, wrong)
        print("PASS previews and icons", flush=True)
        browser.close()

if __name__ == "__main__":
    import sys
    run(Path(sys.argv[1]).resolve() if len(sys.argv)>1 else Path(__file__).resolve().parents[1] / "ui")
