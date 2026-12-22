"""Offline desktop checks in a disposable profile. No real CLI, no updates."""
import os
from pathlib import Path
import browser_smoke
from accounts_codex_smoke import CLI

def check(page, folder, _url):
    errors=[]
    page.on("pageerror",lambda e: errors.append(str(e)))
    page.set_default_timeout(12000)
    page.locator("#chat-mode").wait_for(state="attached")
    def wait(expr):
        for _ in range(120):
            if page.evaluate(expr):return
            page.wait_for_timeout(120)
        raise AssertionError((expr,errors))
    wait("typeof connected!=='undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    (Path(folder)/"hello.txt").write_text("Before")
    page.evaluate("chooseDesign('orbit')")
    assert page.evaluate("f=>createQuickChat(f)",str(folder))
    page.keyboard.press("Control+Shift+k")
    dlg=page.locator("#desk")
    dlg.wait_for()
    def tab(key):
        dlg.locator('nav [data-page="'+key+'"]').click()
        dlg.locator('section[data-page="'+key+'"]').wait_for()
    def shot(name):
        out=os.getenv("MECODE_SHOTS")
        if out:
            page.wait_for_timeout(200)
            dlg.screenshot(path=str(Path(out)/(name+".png")),animations="disabled")
    dlg.get_by_role("button",name="Сделать снимок",exact=True).click()
    dlg.get_by_text("Сохранено файлов",exact=False).wait_for()
    shot("project")
    tab("tabs")
    assert dlg.locator(".desk-chats button").count()
    for width,height in [(640,540),(1280,800)]:
        page.set_viewport_size({"width":width,"height":height})
        for item in dlg.locator("nav button").all():
            tab(item.get_attribute("data-page"))
            page.wait_for_timeout(180)
            assert dlg.locator(".desk-body").evaluate("el=>el.scrollWidth<=el.clientWidth+1"),item.inner_text()
            assert not dlg.locator(".desk-error").inner_text(),dlg.locator(".desk-error").inner_text()
            if width==640:shot("narrow-"+item.get_attribute("data-page"))
    page.keyboard.press("Escape")
    assert not errors,errors
    print("Workspace, snapshot, projects and responsive layouts OK")

if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run(codex_cli=CLI,executable=os.environ["MECODE_TEST_EXE"])
