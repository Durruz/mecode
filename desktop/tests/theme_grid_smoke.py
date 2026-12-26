"""Check the real settings UI in a fresh Chromium profile, with no server or model calls."""
import os
from pathlib import Path
from urllib.parse import unquote, urlsplit
from playwright.sync_api import sync_playwright

def run(ui):
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel=os.environ.get("MECODE_TEST_BROWSER", "chrome"), headless=True)
        page = browser.new_page(viewport={"width": 1280, "height": 800})
        def assets(route):
            url = urlsplit(route.request.url)
            path = (ui / (unquote(url.path).lstrip("/") or "index.html")).resolve()
            if url.netloc == "mecode.test" and path.is_relative_to(ui) and path.is_file():
                return route.fulfill(path=path)
            route.abort()
        page.route("**/*", assets)
        page.goto("http://mecode.test/", wait_until="domcontentloaded")
        page.evaluate("openSettings('appearance')")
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
        browser.close()

if __name__ == "__main__":
    import sys
    run(Path(sys.argv[1]).resolve() if len(sys.argv)>1 else Path(__file__).resolve().parents[1] / "ui")
