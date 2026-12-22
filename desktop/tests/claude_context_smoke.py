"""Панель контекста Claude, кнопка «Ускорение» и её отсутствие у моделей без поддержки. Без сети и модели."""
import json
import os
from pathlib import Path

import browser_smoke

MODELS = [
    {"value":"default","resolvedModel":"claude-opus-5-6","displayName":"Default"},
    {"value":"opus","resolvedModel":"claude-opus-5-6","displayName":"Opus 5.6"},
    {"value":"fable","resolvedModel":"claude-fable-5-2","displayName":"Fable 5.2","supportsFastMode":True},
    {"value":"claude-opus-5-5","resolvedModel":"claude-opus-5-5","displayName":"Opus 5.5","supportsFastMode":True},
]
PARTS = [("system_prompt",3000,"used"),("system_tools",17000,"used"),("system_tools_deferred",16000,"deferred"),
         ("memory_files",2100,"used"),("custom_agents",400,"used"),("skills",8300,"used"),("messages",302500,"used"),
         ("autocompact_buffer",33000,"buffer"),("free_space",266700,"free")]
CONTEXT = {"categories":[{"id":i,"name":i,"tokens":n,"kind":k} for i,n,k in PARTS],"totalTokens":333300,
           "rawMaxTokens":633000,"autoCompactThreshold":600000,"isAutoCompactEnabled":True}

def reply(ident, body):
    return json.dumps({"type":"control_response","response":{"subtype":"success","request_id":ident,"response":body}})

CLI = r'''
use std::{io::{self,Read,Write},fs::{self,OpenOptions},env,thread::sleep,time::Duration};
fn main(){
    let home=env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let args=env::args().skip(1).collect::<Vec<_>>();
    let mut text=String::new();
    io::stdin().read_to_string(&mut text).unwrap();
    let log=|name:&str|{
        let mut f=OpenOptions::new().create(true).append(true).open(home.join(name)).unwrap();
        writeln!(f,"{}",args.join(" ").replace('\n'," ")).unwrap();
    };
    if text.contains("get_context_usage") {
        log("context.log");
        sleep(Duration::from_millis(400));
        if home.join("fail").exists() {std::process::exit(1);}
        println!("{}",r#"CONTEXT"#);
        return;
    }
    if text.contains("control_request") {println!("{}",r#"CATALOG"#);return;}
    if args.iter().any(|a|a=="haiku") || !args.iter().any(|a|a=="-p") {return;}
    log("turn.log");
    let used=fs::read_to_string(home.join("used")).unwrap_or("333298".into());
    println!("{}",r#"{"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"}"#);
    if text.contains("SLOW") {sleep(Duration::from_millis(2500));}
    println!(r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"Готово"}}],"usage":{{"input_tokens":2,"cache_read_input_tokens":{},"output_tokens":9}}}}}}"#,used.trim());
    println!("{}",r#"{"type":"result","is_error":false,"modelUsage":{"m":{"contextWindow":1000000}}}"#);
}
'''.replace("CONTEXT",reply("mecode-context",CONTEXT)).replace(
    "CATALOG",reply("mecode-models",{"models":MODELS,"fast_mode_state":"off","fast_mode_disabled_reason":"sdk_opt_in_required"}))

def check(page, folder, _url):
    errors=[]
    page.on("pageerror",lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    def wait(expr):
        for _ in range(150):
            if page.evaluate(expr): return
            page.wait_for_timeout(50)
        raise AssertionError((expr,errors))
    home=folder.parent
    def log(name):
        path=home/name
        return path.read_text(encoding="utf-8").splitlines() if path.exists() else []
    def settings():
        return page.evaluate("rooms.get(activeId).agents.claude")
    def turn(text):
        count=len(log("turn.log"))
        page.evaluate("text=>request(roomPath(activeId,'/messages'),'POST',{text})",text)
        for _ in range(150):
            if len(log("turn.log"))>count: break
            page.wait_for_timeout(50)
        wait("!rooms.get(activeId).busy.includes('claude')")
        return log("turn.log")[-1]
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    assert page.evaluate("folder=>createQuickChat(folder)",str(folder))
    assert page.evaluate("changeComposerTarget('claude')")
    wait("modelCatalog?.claude?.some(m=>m.fast)")
    fast=page.locator("#fast-toggle")
    out=Path("target/qa0114")
    out.mkdir(exist_ok=True,parents=True)

    # Модель по умолчанию ускорение не поддерживает: кнопки нет, в списке отмечены только подходящие модели.
    assert fast.is_hidden()
    def pick(model):
        page.click("#model-toggle")
        wait("!!modelEdit && !modelEdit.loading && !agentWritePending")
        page.click(f'.model-option[data-model="{model}"]')
        wait("!agentWritePending")
        assert settings()["model"]==model
    pick("claude-opus-5-6")
    assert page.locator("#fast-option").is_hidden() and fast.is_hidden()
    marked=page.evaluate("[...document.querySelectorAll('.model-option:has(.model-fast)')].map(e=>e.dataset.model)")
    assert sorted(marked)==["claude-fable-5-2","claude-opus-5-5"],marked
    page.locator("#model-options").evaluate("el=>el.scrollTop=0")
    page.wait_for_timeout(250)
    page.locator("#composer-model-panel").screenshot(path=str(out/"models.png"))
    page.keyboard.press("Escape")
    assert "fastMode" not in turn("Без ускорения")

    pick("claude-opus-5-5")
    assert page.locator("#fast-option").is_visible()
    page.keyboard.press("Escape")
    assert fast.is_visible() and fast.get_attribute("aria-pressed")=="false" and not settings()["fast"]
    fast.click()
    wait("rooms.get(activeId).agents.claude.fast && !agentWritePending")
    assert fast.get_attribute("aria-pressed")=="true" and "включено" in fast.get_attribute("title")
    flags=turn("С ускорением")
    assert '{"autoCompactWindow":633000,"fastMode":true}' in flags and "disableAllHooks" not in flags,flags
    fast.press("Space")
    wait("!rooms.get(activeId).agents.claude.fast && !agentWritePending")
    assert "fastMode" not in turn("Снова обычная скорость")
    fast.click()
    wait("rooms.get(activeId).agents.claude.fast && !agentWritePending")
    print("PASS fast button only for confirmed models",flush=True)

    # Панель контекста: разбивка приходит из отдельного запуска CLI без хуков, MCP и записи сессии.
    panel=page.locator("#composer-context-panel")
    assert not log("context.log")
    page.click("#context-toggle")
    panel.wait_for()
    assert "Считаем" in panel.inner_text()
    panel.locator(".context-items").wait_for()
    numbers=[int("".join(s.split())) for s in panel.locator(".context-items dd").all_text_contents()]
    assert numbers==[302500,17000,8300,3000,2100,400],numbers
    text=" ".join(panel.inner_text().split())
    # Окно модели 1 млн, но место считаем до сжатия: по умолчанию это 600 тыс.
    for part in ("56% занято","333 300 из 600 000 ток.","Свободно 266 700","Переписка, файлы и команды","около 600 000"):
        assert part in text,(part,text)
    flags=log("context.log")[0]
    for flag in ('"disableAllHooks":true',"--strict-mcp-config","--no-session-persistence","--no-chrome","--resume 11111111"):
        assert flag in flags,(flag,flags)
    page.keyboard.press("Escape")
    page.click("#context-toggle")
    panel.locator(".context-items").wait_for()
    page.wait_for_timeout(200)
    assert len(log("context.log"))==1,"повторное открытие не запускает подсчёт заново"

    for theme in ("dark","light"):
        page.evaluate("mode=>{settingsPreferences.colorMode=mode;applyColorMode()}",theme)
        for width,height,scale in [(1280,800,1),(860,700,1.25),(640,540,1.25),(390,640,1)]:
            page.set_viewport_size({"width":width,"height":height})
            page.evaluate("z=>document.documentElement.style.zoom=z",scale)
            page.wait_for_timeout(240)
            geom=panel.evaluate("""p=>{const r=p.getBoundingClientRect();
              return [p.scrollWidth-p.clientWidth,r.left,r.top,innerWidth-r.right,innerHeight-r.bottom]}""")
            assert geom[0]<=1 and min(geom[1:])>=-1,(theme,width,geom)
            # Кнопки нижней строки не вылезают за поле ввода и не накрывают друг друга.
            boxes=page.evaluate("""()=>{const f=document.querySelector('.composer-footer').getBoundingClientRect();
              return [...document.querySelectorAll('.composer-footer button')].filter(b=>b.offsetParent)
                .map(b=>{const r=b.getBoundingClientRect();return [b.id,r.left-f.left,f.right-r.right,r.left,r.right,r.top,r.bottom]})}""")
            assert all(b[1]>=-1 and b[2]>=-1 for b in boxes),(theme,width,boxes)
            for i,a in enumerate(boxes):
                for b in boxes[i+1:]:
                    assert min(a[4],b[4])-max(a[3],b[3])<=1 or min(a[6],b[6])-max(a[5],b[5])<=1,(theme,width,a,b)
            assert fast.is_visible()
            page.screenshot(path=str(out/f"context-{theme}-{width}.png"),animations="disabled")
    page.evaluate("document.documentElement.style.zoom=1")
    page.set_viewport_size({"width":1280,"height":800})

    # Пока агент работает и после его ответа подсчёт сам не запускается: его обновляет кнопка.
    (home/"used").write_text("559998")
    turn("SLOW ещё ход")
    wait("rooms.get(activeId).context.claude.used===560000")
    assert "Место заканчивается" in panel.inner_text()
    assert len(log("context.log"))==1
    (home/"fail").touch()
    panel.get_by_role("button",name="Обновить").click()
    panel.get_by_role("button",name="Повторить").wait_for()
    assert len(log("context.log"))==2
    (home/"fail").unlink()
    panel.get_by_role("button",name="Повторить").click()
    panel.locator(".context-items").wait_for()
    assert panel.evaluate("p=>p.contains(document.activeElement)")
    page.wait_for_timeout(200)
    page.screenshot(path=str(out/"context-full.png"),animations="disabled")
    assert panel.evaluate("p=>p.scrollHeight-p.clientHeight")<=1,"кнопка сжатия видна без прокрутки"
    assert panel.locator(".context-warning").evaluate("e=>getComputedStyle(e).color!==getComputedStyle(e.closest('.context-popover').querySelector('.context-note')).color")
    panel.locator("#context-compact").click()
    page.locator("#compact-dialog").wait_for()
    assert panel.is_hidden()
    page.keyboard.press("Escape")
    pick("claude-opus-5-6")
    page.keyboard.press("Escape")
    assert fast.is_hidden() and not settings()["fast"]
    print("PASS context panel, refresh, error and compaction",flush=True)
    assert not errors,errors

if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run(claude_fixture=CLI,executable=os.getenv("MECODE_TEST_EXE","desktop/target/release/mecode.exe"))
