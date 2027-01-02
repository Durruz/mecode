"""Английское окно: выбор языка в мастере, чат, ошибки, все разделы настроек и дизайны без русских слов, возврат к русскому. Без сети и модели."""
import os
from pathlib import Path

from playwright.sync_api import Error

import browser_smoke
from claude_fixture import INPUT
from shtab_smoke import open_tab

CLI = r'''
use std::{env,fs};
fn main(){
    let args=env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a|a=="haiku") || !args.iter().any(|a|a=="-p") {return;}
    let home=env::current_exe().unwrap().parent().unwrap().to_path_buf();
    for ask in asks() {
        let Ask::Turn(prompt)=ask else {continue};
        let n=(1..).find(|n|!home.join(format!("prompt-{n}.txt")).exists()).unwrap();
        fs::write(home.join(format!("prompt-{n}.txt")),format!("{}\n{prompt}",args.join("\n"))).unwrap();
        println!("{}",r#"{"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"}"#);
        if n==2 {std::process::exit(3);}
        println!("{}",r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"hm"},{"type":"tool_use","id":"a","name":"Read","input":{"file_path":"D:/work/src/cart.py","offset":10,"limit":31}}]}}"#);
        println!("{}",r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"a","content":"ok"}]}}"#);
        println!("{}",r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"b","name":"Bash","input":{"command":"cargo test"}}]}}"#);
        println!("{}",r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"b","content":"ok"}]}}"#);
        println!("{}",r#"{"type":"assistant","message":{"content":[{"type":"text","text":"The total was rounded twice. Fixed."}]}}"#);
        println!("{}",r#"{"type":"result","is_error":false,"modelUsage":{"m":{"contextWindow":1000000}}}"#);
    }
}
''' + INPUT

# Русские слова в видимом тексте, подсказках и подписях. Название языка на нём самом и содержимое файлов не считаются.
LEFT = """folder=>{
  const out=new Set(),bad=/[а-яё]/i,clean=s=>s.toLowerCase().replaceAll(folder,''),own=e=>e.closest('script,style,[lang=ru],[data-language],#ui-language');
  const walker=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT|NodeFilter.SHOW_ELEMENT);
  for(let n=walker.nextNode();n;n=walker.nextNode()){
    const e=n.nodeType===3?n.parentElement:n;
    if(own(e))continue;
    if(n.nodeType===3){if(bad.test(clean(n.data)))out.add(n.data.trim().slice(0,120));continue}
    for(const a of n.attributes)if(/^(title|placeholder|alt|aria-label|value|data-short)$/.test(a.name)&&bad.test(clean(a.value)))out.add(a.name+'='+a.value.slice(0,120));
  }
  return [...out]
}"""
# Надпись не помещается в свою кнопку.
CUT = """()=>[...document.querySelectorAll('button:not(.icon-button),summary,select,.setup-steps li')].filter(e=>e.checkVisibility()&&e.clientWidth>0&&e.textContent.trim()
  &&getComputedStyle(e).textOverflow!=='ellipsis'&&e.scrollWidth>e.clientWidth+2).map(e=>(e.id||e.className||e.tagName)+': '+e.textContent.trim().slice(0,60))
  .concat([...document.querySelectorAll('.sidebar-nav')].filter(e=>e.checkVisibility()&&e.scrollWidth>e.clientWidth+1).map(e=>'ряд кнопок: '+e.scrollWidth+' из '+e.clientWidth))"""


def check(page, folder, _url):
    errors, found = [], {}
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(15000)
    out = Path("target/window-tests")
    out.mkdir(parents=True, exist_ok=True)

    def wait(expr, tries=300):
        for _ in range(tries):
            try:
                if page.evaluate(expr):
                    return
            except Error:  # окно как раз перезагружается
                pass
            page.wait_for_timeout(50)
        raise AssertionError((expr, errors))

    def look(place):
        left, cut = page.evaluate(LEFT, folder.name.lower()), page.evaluate(CUT)
        if left or cut:
            found[place] = {"по-русски": left, "не помещается": cut}

    ready = "typeof connected !== 'undefined' && connected"
    page.locator("#chat-mode").wait_for(state="attached")
    wait(ready)

    # Первый запуск: язык взят из Windows, выбрать можно сразу.
    wizard = page.locator("#setup-wizard")
    assert wizard.locator("[role=radio][aria-checked=true]").inner_text().split("\n")[0] == "English"
    assert page.evaluate("document.documentElement.lang") == "en"
    look("мастер, язык")
    page.screenshot(path=str(out / "english-wizard.png"), animations="disabled")
    page.locator("#setup-wizard").get_by_role("button", name="Next").click()
    wait("document.querySelector('#setup-wizard').dataset.step==='check'")
    look("мастер, основа")
    wizard.get_by_text("Skip", exact=True).click()
    page.evaluate("setupSave(setupAskedKey, Object.keys(setupEssentials))")

    # Агент получает английские инструкции, а его шаги подписаны по-английски.
    page.evaluate("folder=>createQuickChat(folder)", str(folder))
    page.evaluate("changeComposerTarget('claude')")
    page.locator("#draft").fill("Fix the rounding")
    page.locator("#draft").press("Enter")
    wait("activeId&&[...history.get(activeId).values()].some(m=>m.author==='claude'&&m.kind==='chat')&&!rooms.get(activeId).busy.length")
    prompt = (folder.parent / "prompt-1.txt").read_text("utf-8")
    assert "If the latest [user] message is in English" in prompt and "Fix the rounding" in prompt, prompt
    assert not any("а" <= c.lower() <= "я" for c in prompt), prompt
    page.locator("#feed details").evaluate_all("all=>all.forEach(d=>d.open=true)")
    look("чат")
    page.screenshot(path=str(out / "english-chat.png"), animations="disabled")

    # Ошибка ядра переведена при показе, в истории она остаётся русской.
    page.locator("#draft").fill("Again")
    page.locator("#draft").press("Enter")
    wait("[...history.get(activeId).values()].some(m=>m.kind==='error')&&!rooms.get(activeId).busy.length")
    page.locator("#feed details").evaluate_all("all=>all.forEach(d=>d.open=true)")
    look("ошибка агента")

    for name in page.evaluate("[...document.querySelectorAll('[data-panel]')].map(b=>b.dataset.panel)"):
        page.evaluate("n=>{setPanelVisibility(document.querySelector('#inspector'),true,document.querySelector('#inspector-toggle'));selectPanel(n)}", name)
        page.wait_for_timeout(250)
        look(f"панель {name}")

    for design in ("clay", "classic", "orbit", "studio", "paper", "focus", "terminal"):
        for mode in ("dark", "light"):
            page.evaluate("([d,m])=>{setDesktopPreference('colorMode',m);if(savedDesign()!==d)chooseDesign(d)}", [design, mode])
        page.wait_for_timeout(150)
        look(f"{design}, чат")
        page.screenshot(path=str(out / f"english-{design}.png"), animations="disabled")
    page.evaluate("chooseDesign('clay')")

    for section in page.evaluate("settingsSections.map(([id])=>id)"):
        page.evaluate("id=>openSettingsPage(id)", section)
        page.wait_for_timeout(350)
        page.locator("dialog[open] details").evaluate_all("all=>all.forEach(d=>d.open=true)")
        look(f"настройки {section}")
    page.evaluate("openSettingsPage('general')")
    page.locator("#ui-language").wait_for()
    page.screenshot(path=str(out / "english-settings.png"), animations="disabled")

    # «Штаб» со всеми разделами и карточкой Dot: он собирает надписи сам, а не из готовой разметки.
    page.evaluate("document.querySelectorAll('dialog[open]').forEach(d=>d.close())")
    page.evaluate("request('/api/shtab/action','POST',{op:'dispatch',title:'Weekly news',targets:['dot']})")
    page.evaluate("request('/api/shtab/action','POST',{op:'propose',title:'Call',start:new Date(Date.now()+864e5).toISOString(),end:new Date(Date.now()+9e7).toISOString()})")
    page.locator("#nav-shtab").click()
    panel = page.locator("#shtab-panel")
    key = lambda name: panel.locator(f'[data-shtab-key="{name}"]').first
    for tab in ("talk", "waiting", "agents", "tasks", "projects", "events", "day", "plan", "files", "log"):
        open_tab(panel, tab)
        page.wait_for_timeout(300)
        look(f"Штаб, {tab}")
        page.screenshot(path=str(out / f"english-shtab-{tab}.png"), animations="disabled")
    key("view-rooms").click()
    key("view-list").click()
    look("Штаб, список")
    key("row-dot").click()
    for part in ("prompt", "links", "tasks"):
        key(f"card-{part}").click()
        page.wait_for_timeout(300)
        look(f"Штаб, карточка {part}")
        page.screenshot(path=str(out / f"english-shtab-card-{part}.png"), animations="disabled")
    page.keyboard.press("Escape")
    page.locator("#nav-shtab").click()
    page.evaluate("openSettingsPage('general')")

    for place, what in found.items():
        print(place, what, flush=True)

    # Обратно на русский: окно перезагружается, язык узнаёт и ядро.
    page.locator("#ui-language").select_option("ru")
    wait(f"{ready} && document.documentElement.lang==='ru'")
    wait("request('/api/settings').then(c=>c.language==='ru')")
    assert page.locator("#new-room").inner_text().strip().startswith("Новый чат")
    assert not errors, errors
    assert not found, list(found)
    print("PASS english window", flush=True)


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"), language="en-US")
