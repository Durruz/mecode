"""Offline desktop checks in a disposable profile. No real CLI, no updates."""
import os
import subprocess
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
    subprocess.run(["git","init","-q"],cwd=folder,check=True)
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
    check_row = dlg.locator(".desk-row").filter(has_text="git diff --check")
    dialog=page.locator("dialog.chat-confirm")
    check_row.get_by_role("switch").click()
    dialog.get_by_role("button",name="Отмена").click()
    check_row.locator("input:enabled:not(:checked)").wait_for(timeout=2500)
    check_row.get_by_role("button", name="Запустить").click()
    dialog.get_by_role("button",name="Запустить").click()
    dlg.locator(".desk-logs summary").filter(has_text="git diff --check · успешно").wait_for()
    check_row.get_by_role("switch").click()
    dialog.get_by_role("button",name="Включить").click()
    check_row.locator("input:enabled:checked").wait_for(timeout=2500)
    tab("tabs")
    assert dlg.locator(".desk-chats button").count()
    dlg.get_by_text("Закрепить папку",exact=True).click()
    dlg.get_by_text("Открепить папку",exact=True).wait_for()
    # Папка и путь к ней видны без служебного префикса Windows.
    assert "?" not in dlg.locator(".desk-path").inner_text(),dlg.locator(".desk-path").inner_text()
    tab("system")
    # Процессы собраны по программам, внутри строки видны отдельные PID.
    dlg.locator(".desk-hardware summary").get_by_text("Mecode",exact=True).click()
    dlg.locator(".desk-program[open]").get_by_text("PID",exact=False).first.wait_for()
    assert dlg.locator(".desk-program").count()<=4,dlg.locator(".desk-hardware").inner_text()
    dlg.get_by_text("Освободить память",exact=True).click()
    dlg.get_by_text("Сжато чатов —",exact=False).wait_for()
    page.keyboard.press("Escape")
    # Вид рабочего места настраивается там же, где остальное оформление.
    page.evaluate("openSettings('appearance')")
    look=page.locator("#settings-dialog .bb-card",has_text="Рабочее место")
    swap=look.locator(".bb-row",has_text="Чаты справа, инструменты слева").get_by_role("switch")
    swap.click()
    wait("document.documentElement.dataset.swap==='yes'")
    look.locator("select").select_option(label="Мятный")
    page.keyboard.press("Escape")
    page.set_viewport_size({"width":1360,"height":810})
    first=page.evaluate("activeId")
    page.evaluate("""async()=>{
        await request(roomPath(activeId,'/messages'),'POST',{text:'@codex ORANGE_PEBBLE'});
    }""")
    wait("Array.from(messagesFor(activeId).values()).some(m=>m.text==='LOCAL_OK')")
    wait("!rooms.get(activeId).busy.length")
    wait("notices.filter(n=>n.source==='Проверка проекта' && n.label.includes('успешно')).length===2")
    page.evaluate("f=>createQuickChat(f)",str(folder))
    wait("document.querySelectorAll('.ms-tab').length===2")
    page.keyboard.press("Control+Shift+f")
    page.keyboard.type("ORANGE_PEBBLE")
    page.locator("#room-list button[data-seq]").first.click()
    wait("id=>activeId===id".replace("id=>activeId===id","activeId==='"+first+"'"))
    assert page.evaluate("activeId")==first
    wait("historySync===null")
    page.locator("#draft").fill("Проверь последние изменения в проекте")
    page.wait_for_timeout(350)
    if os.getenv("MECODE_SHOTS"):
        page.screenshot(path=str(Path(os.getenv("MECODE_SHOTS"))/"client.png"))
    page.keyboard.press("Control+Shift+j")
    news=page.locator("#inbox-dialog")
    news.locator(".inbox-row").first.wait_for()
    # Отбор и счётчик непрочитанного: прочитанное исчезает из отбора и с колокольчика.
    assert page.locator("#inbox-count").is_visible()
    news.get_by_role("button",name="Новые",exact=True).click()
    news.locator(".inbox-row.unread").first.wait_for()
    news.get_by_role("button",name="Прочитать все",exact=True).click()
    news.get_by_text("Таких уведомлений нет.",exact=True).wait_for()
    assert page.locator("#inbox-count").is_hidden()
    news.get_by_role("button",name="Все",exact=True).click()
    # Одинаковые уведомления подряд стоят одной строкой со счётчиком.
    page.evaluate("[1,2].forEach(n=>pushNotice({id:'twin'+n,label:'Повтор',room:activeId,at:Date.now()+n,kind:'done'}))")
    twins=news.locator(".inbox-row",has_text="Повтор")
    assert twins.count()==1 and "×2" in twins.inner_text(),news.inner_text()
    page.keyboard.press("Escape")
    news.wait_for(state="hidden")
    page.evaluate("openSettings('appearance')")
    swap.click()
    look.locator("select").select_option(label="Как в теме")
    page.keyboard.press("Escape")
    page.locator("#settings-dialog").wait_for(state="hidden")
    page.keyboard.press("Control+Shift+k")
    dlg.wait_for()
    for width,height in [(640,540),(1280,800)]:
        page.set_viewport_size({"width":width,"height":height})
        for item in dlg.locator("nav button").all():
            tab(item.get_attribute("data-page"))
            page.wait_for_timeout(550 if item.get_attribute("data-page")=="system" else 180)
            assert dlg.locator(".desk-body").evaluate("el=>el.scrollWidth<=el.clientWidth+1"),item.inner_text()
            assert not dlg.locator(".desk-error").inner_text(),dlg.locator(".desk-error").inner_text()
            if width==640:shot("narrow-"+item.get_attribute("data-page"))
    page.keyboard.press("Escape")
    handles=page.evaluate("mecodeDesk.get('tabsOpen',[])")
    assert len(handles)==2
    page.reload()
    wait("typeof connected!=='undefined' && connected && !!activeId && document.querySelectorAll('.ms-tab').length===2")
    assert page.evaluate("mecodeDesk.get('tabsOpen',[])")==handles
    page.locator(".ms-tab").filter(has=page.locator("[aria-current]")).locator(".ms-tab-close").click()
    wait("document.querySelectorAll('.ms-tab').length===1")
    assert page.evaluate("ids=>ids.every(id=>rooms.has(id))",handles)
    assert not errors,errors
    print("Workspace, snapshot, projects and responsive layouts OK")

if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run(codex_cli=CLI,executable=os.environ["MECODE_TEST_EXE"])
