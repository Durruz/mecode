"""Спокойный Clay: инструменты в одном меню, вкладки вместо заголовка, лента держится конца. Без сети и модели."""
import json
import os
from pathlib import Path
import subprocess

import browser_smoke
from claude_fixture import INPUT

ANSWER = "\n\n".join(f"Строка ответа {n}." for n in range(1, 31))


def use(ident, name, **values):
    return {"type": "assistant", "message": {"content": [{"type": "tool_use", "id": ident, "name": name, "input": values}], "usage": {"input_tokens": 1000}}}


def done(ident):
    return {"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": ident, "content": "ok"}]}}


def say(text):
    return {"type": "assistant", "message": {"content": [{"type": "text", "text": text}], "usage": {"input_tokens": 1000}}}


# «/ФАЙЛ» — остановка: карточка хода остаётся на экране, пока проверка не создаст файл.
STEPS = [use("1", "Read", file_path="D:/shop/a.js"), done("1"), use("2", "Grep", pattern="total", path="."), done("2"),
         use("3", "Read", file_path="D:/shop/b.js"), "/go", done("3"), say(ANSWER), {"type": "result", "is_error": False}]
CLI = r'''
use std::{env,thread::sleep,time::Duration};
fn main(){
    let args=env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a|a=="haiku") || !args.iter().any(|a|a=="-p") {return;}
    let home=env::current_exe().unwrap().parent().unwrap().to_path_buf();
    for ask in asks() {
        if !matches!(ask,Ask::Turn(_)) {continue;}
        println!("{}",r#"{"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"}"#);
        for line in STEPS.lines() {
            if let Some(name)=line.strip_prefix('/') {
                while !home.join(name).exists() {sleep(Duration::from_millis(30));}
            } else {println!("{line}");}
        }
    }
}
const STEPS:&str=r##"LINES"##;
'''.replace("LINES", "\n".join(s if isinstance(s, str) else json.dumps(s, ensure_ascii=False) for s in STEPS)) + INPUT


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    shots = Path("target/window-tests")
    shots.mkdir(parents=True, exist_ok=True)
    go = folder.parent / "go"

    def wait(expr):
        for _ in range(200):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(50)
        raise AssertionError((expr, errors, page.locator("#inline-error").inner_text()))

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected && providerInfo.get('claude')?.enabled")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.set_viewport_size({"width": 1440, "height": 900})
    page.evaluate("chooseDesign('clay')")

    # Редкие кнопки убраны с панели, но каждая есть в меню с подписью.
    bar, menu = page.locator(".topbar"), page.locator("#orbit-more-menu")
    hidden = ["open-cloud", "open-services", "open-monitor", "open-project-files", "open-tasks", "open-preview", "open-run-review", "open-changes"]
    trigger = bar.locator(".orbit-more")
    assert trigger.inner_text() == "Инструменты"
    assert not any(page.locator("#" + key).is_visible() for key in hidden)
    assert page.locator("#open-inbox").is_visible() and page.locator("#inspector-toggle").is_visible()
    trigger.click()
    labels = menu.locator("button:visible").all_inner_texts()
    project = ["open-project-files", "open-preview", "open-run-review", "open-changes"]
    expected = [page.locator("#" + key).get_attribute("aria-label") for key in hidden if key not in project] + ["Дизайн", "Настройки"]
    assert sorted(labels) == sorted(expected), (labels, expected)
    page.screenshot(path=str(shots / "clay-tools.png"), animations="disabled")
    menu.get_by_role("button", name="Ресурсы и расходы").click()
    page.locator("#monitor").get_by_role("button", name="Закрыть").click()
    trigger.click()
    menu.get_by_role("button", name="Настройки").click()
    page.locator("#settings-dialog").wait_for()
    page.locator("#settings-close").click()
    # Всё о папке чата собрано в меню «Проект»: GitHub берётся из папки, сайт спрашивается один раз.
    for args in (["init", "-q"], ["remote", "add", "origin", "https://github.com/me/shop.git"]):
        subprocess.run(["git", *args], cwd=folder, check=True)
    room = page.evaluate("folder=>createQuickChat(folder)", str(folder))
    page.evaluate("""()=>{window.opened=[];const native=settingInvoke;
        settingInvoke=(name,args)=>name==='settings_open_url'?(window.opened.push(args.url),Promise.resolve()):native(name,args)}""")
    about, switch = page.locator("#project-menu"), page.locator("#open-project-menu")
    switch.click()
    about.locator("[data-item=github]", has_text="me/shop").click()
    about.wait_for(state="hidden")
    switch.click()
    about.locator("[data-item=site]", has_text="Указать адрес").click()
    asked = page.locator("dialog.project-site")
    asked.locator("input").fill("javascript:alert(1)")
    asked.get_by_role("button", name="Открыть сайт").click()
    assert asked.locator(".inline-error").inner_text()
    asked.locator("input").fill("shop.example.com")
    asked.get_by_role("button", name="Открыть сайт").click()
    asked.wait_for(state="detached")
    switch.click()
    about.locator("[data-item=site]", has_text="shop.example.com").click()
    # Перед открытием окно спрашивает, не запущен ли у проекта свой сервер.
    wait("opened.length===3")
    assert page.evaluate("opened") == ["https://github.com/me/shop", "https://shop.example.com/", "https://shop.example.com/"]
    switch.click()
    page.screenshot(path=str(shots / "clay-project.png"), animations="disabled")
    about.locator("[data-item=files]").click()
    page.locator(".project-preview").wait_for()
    page.evaluate("mecodeViews.close()")
    page.evaluate("id=>request(roomPath(id),'DELETE')", room)
    wait("!activeId || !rooms.size")
    # Кто привык к кнопкам, возвращает их в настройках.
    page.evaluate("openSettings('appearance')")
    toggle = page.locator("#settings-dialog .bb-row", has_text="Инструменты в одном меню").locator("input")
    toggle.click()
    page.locator("#settings-close").click()
    assert all(page.locator("#" + key).is_visible() for key in hidden) and trigger.is_hidden()
    page.evaluate("setDesktopPreference('toolbarMenu',true)")
    wait("document.querySelector('.topbar').hasAttribute('data-calm')")
    page.evaluate("chooseDesign('orbit')")
    wait("!document.querySelector('.topbar').hasAttribute('data-calm')")
    assert page.locator("#open-monitor").is_visible() and page.locator(".statusbar").is_visible()
    page.evaluate("chooseDesign('clay')")
    print("PASS tools live in one labelled menu and can come back", flush=True)

    # Строка состояния нужна, только когда связи нет.
    status = page.locator(".statusbar")
    assert status.is_hidden()
    page.evaluate("$('connection').classList.remove('online')")
    assert status.is_visible()
    page.evaluate("$('connection').classList.add('online')")
    print("PASS status bar appears without a connection", flush=True)

    # Карточка хода сжимает ленту, но не останавливает её: ответ виден целиком, без «К последним».
    gap = "feedScroll.scrollHeight-feedScroll.clientHeight-feedScroll.scrollTop"
    ended = "messagesFor(activeId).size&&!rooms.get(activeId).busy.length&&[...messagesFor(activeId).values()].at(-1).text.includes('ответа 30')"
    draft, jump = page.locator("#draft"), page.locator("#jump-latest")
    # Адресат новых чатов берётся из настроек, поэтому Claude получит сообщения и во вкладках ниже.
    page.evaluate("async folder=>{await saveCoreSettings({default_target:'claude'});return createQuickChat(folder)}", str(folder))
    go.touch()
    draft.fill("Первая задача")
    draft.press("Enter")
    wait(ended)
    assert page.locator(".ms-tabs").is_hidden() and page.locator("#room-title").is_visible()
    wait(gap + "<2")
    go.unlink()
    draft.fill("Вторая задача")
    draft.press("Enter")
    wait("document.querySelector('.turn-card')?.getBoundingClientRect().height>60")
    wait(gap + "<2")
    assert jump.is_hidden()
    go.touch()
    wait(ended + "&&[...messagesFor(activeId).values()].filter(m=>m.author==='user').length===2")
    wait(gap + "<2")
    assert jump.is_hidden()
    # Отлистанная вверх лента стоит на месте, пока пишет агент, а своё сообщение возвращает её вниз.
    page.evaluate("feedScroll.scrollTop=0")
    jump.wait_for()
    page.evaluate("""()=>{const all=[...messagesFor(activeId).values()],seq=all.at(-1).seq+1;
      applyEvent({type:'message',room_id:activeId,message:{seq,author:'codex',kind:'chat',ts:new Date().toISOString(),text:'Со стороны',attachments:[]}});}""")
    page.wait_for_timeout(200)
    assert page.evaluate("feedScroll.scrollTop") == 0
    draft.fill("Третья задача")
    draft.press("Enter")
    wait(gap + "<2")
    print("PASS feed follows the end until the user scrolls away", flush=True)

    # Со второй вкладкой название живёт на вкладке, и открытая вкладка видна в узком окне.
    page.evaluate("folder=>createQuickChat(folder)", str(folder))
    for name in ("Вторая вкладка с длинным названием", "Третья вкладка с длинным названием"):
        draft.fill(name)
        draft.press("Enter")
        wait(ended)
        page.evaluate("folder=>createQuickChat(folder)", str(folder))
    page.evaluate("selectRoom([...rooms.values()].find(r=>r.title.startsWith('Третья вкладка')).id)")
    tabs = page.locator(".ms-tabs")
    tabs.wait_for()
    title = page.locator("#room-title").evaluate("e=>e.parentElement.getBoundingClientRect().width")
    assert title <= 1, title
    for width in (1440, 900, 640, 390):
        page.set_viewport_size({"width": width, "height": 800})
        page.wait_for_timeout(200)
        fits = page.evaluate("""()=>{const strip=document.querySelector('.ms-tabs').getBoundingClientRect(),
          tab=document.querySelector('.ms-tab:has([aria-current])').getBoundingClientRect(),
          actions=document.querySelector('main.conversation .header-actions').getBoundingClientRect();
          return [tab.left-strip.left, Math.min(tab.width,strip.width)-(Math.min(tab.right,strip.right)-Math.max(tab.left,strip.left)), actions.left-strip.right,
            document.documentElement.scrollWidth-innerWidth]}""")
        assert fits[0] > -2 and fits[1] < 2 and fits[2] >= -1 and fits[3] <= 0, (width, fits)
        page.screenshot(path=str(shots / f"clay-tabs-{width}.png"), animations="disabled")
    print("PASS tabs replace the title and keep the open chat visible", flush=True)
    assert not errors, errors


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
