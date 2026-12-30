"""Управление компьютером: переключатель, вопрос о программе, полоса «Стоп», запись в чате и настройки.

Рабочий стол подставной (fake_desktop.py): ни одно настоящее окно сценарий не трогает.
"""
import os
import shutil
from pathlib import Path

import browser_smoke

HERE = Path(__file__).resolve().parent
# Пробный Claude подключается к MCP так же, как настоящий: читает --mcp-config и запускает посредника.
CLI = r'''
use std::io::{self,BufRead,BufReader,Read,Write};
use std::process::{Command,Stdio};
fn out(s:&str){let mut o=io::stdout();writeln!(o,"{}",s).unwrap();o.flush().unwrap();}
fn value(name:&str)->String{let a:Vec<String>=std::env::args().collect();a.iter().position(|x|x==name).and_then(|i|a.get(i+1)).cloned().unwrap_or_default()}
fn answer(t:&str){
  let t=t.replace('\\',"\\\\").replace('"',"\\\"").replace('\n',"\\n");
  out(&format!(r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"{t}"}}],"usage":{{"input_tokens":10}}}}}}"#));
  out(&format!(r#"{{"type":"result","subtype":"success","is_error":false,"result":"{t}","session_id":"s"}}"#));
}
fn reply(ask:&str){
  let config=value("--mcp-config");
  let Some(from)=config.find("\"mecode_Computer\"") else {return answer("Компьютера у меня нет");};
  if !value("--allowedTools").contains("mcp__mecode_Computer"){return answer("Инструменты не разрешены");}
  let part=&config[from..];
  let at=part.find("\"command\":\"").unwrap()+11;
  let program=part[at..].split('"').next().unwrap().replace("\\\\","\\");
  let mut child=Command::new(program).arg("--mcp-computer").env("MECODE_COMPUTER",std::env::var("MECODE_MCP_mecode_Computer_0").unwrap())
    .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
  let mut input=child.stdin.take().unwrap();let mut lines=BufReader::new(child.stdout.take().unwrap()).lines();
  let mut call=|body:&str|->String{writeln!(input,"{}",body).unwrap();input.flush().unwrap();lines.next().unwrap().unwrap()};
  let tool=|name:&str,args:&str|format!(r#"{{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{{"name":"{name}","arguments":{args}}}}}"#);
  let hello=call(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#);
  if !hello.contains("mecode-computer"){return answer(&format!("Плохое начало: {hello}"));}
  out(r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"mcp__mecode_Computer__look","input":{"program":"x"}}]}}"#);
  if ask.contains("телеграм"){let text=call(&tool("look",r#"{"program":"Telegram"}"#));return answer(if text.contains("\"isError\":false"){"Вижу Telegram"}else{"Нельзя"});}
  let seen=call(&tool("look",r#"{"program":"Блокнот"}"#));
  if seen.contains("\"isError\":true"){return answer(&seen);}
  call(&tool("type",r#"{"element":4,"text":"Купить молоко"}"#));
  let end=call(&tool("click",r#"{"element":2}"#));
  answer(if end.contains("Сохранить файл"){"Записал заметку, осталось сохранить файл"}else{&end});
}
fn main(){
  if std::env::args().any(|x|x=="--version"){println!("2.1.356 (Claude Code)");return;}
  if !std::env::args().any(|x|x=="--input-format"){let mut t=String::new();io::stdin().read_to_string(&mut t).unwrap();return reply(&t);}
  for l in io::stdin().lock().lines().map_while(Result::ok){if l.contains("\"type\":\"user\""){reply(&l);}}
}
'''


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(15000)
    shots = Path(os.getenv("MECODE_SHOTS", "target/window-tests"))
    shots.mkdir(parents=True, exist_ok=True)

    def wait(expr, arg=None):
        for _ in range(200):
            if page.evaluate(expr, arg):
                return
            page.wait_for_timeout(100)
        raise AssertionError((expr, errors, page.locator("#feed").inner_text()[-900:]))

    def strip():
        for _ in range(100):
            for other in page.context.pages:
                if other.url.endswith("/computer-strip.html"):
                    return other
            page.wait_for_timeout(100)
        raise AssertionError("полоса не появилась")

    def switch():
        page.locator("#tools-toggle").click()
        page.locator("#toggle-computer").click()

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected!=='undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    assert page.evaluate("f=>createQuickChat(f)", str(folder))
    page.locator('.targets label:has(input[value="claude"])').click()
    wait("rooms.get(activeId)?.default_target==='claude'")

    # Драйвера нет: вместо включения открывается страница, где его ставят.
    switch()
    page.locator("#settings-page-title").get_by_text("Управление компьютером", exact=True).wait_for()
    page.get_by_role("button", name="Установить", exact=True).wait_for()
    assert page.get_by_text("Не установлена", exact=True).is_visible()
    page.screenshot(path=str(shots / "computer-settings-empty.png"))
    page.keyboard.press("Escape")
    assert page.locator("#computer-chip").is_hidden()

    desktop = folder.parent / "desktop"
    desktop.mkdir()
    shutil.copy(HERE / "fake_desktop.py", desktop)
    page.evaluate("path=>saveCoreSettings({computer:{driver:path}}).then(loadComputer)", str(desktop / "fake_desktop.py"))
    wait("computerControl.state.ready")
    switch()
    page.locator("#computer-chip").wait_for()
    wait("rooms.get(activeId).computer")

    # Агент просит программу: карточка в чате, полоса поверх окон.
    page.locator("#draft").fill("Запиши в блокнот: купить молоко")
    page.locator("#send").click()
    card = page.locator(".computer-ask")
    card.wait_for()
    text = card.inner_text()
    assert "Claude хочет управлять программой «Блокнот»" in text and "notepad.exe" in text, text
    bar = strip()
    bar.locator("#title").get_by_text("Claude управляет компьютером", exact=True).wait_for()
    page.screenshot(path=str(shots / "computer-ask.png"))
    # Карточка есть и в другом чате, но отвечать там нельзя: видно не всё.
    first = page.evaluate("activeId")
    page.evaluate("f=>createQuickChat(f)", str(folder))
    wait("id=>activeId!==id", first)
    page.locator(".computer-ask").get_by_role("button", name="Открыть чат", exact=True).click()
    wait("id=>activeId===id", first)
    card.get_by_role("button", name="Разрешить", exact=True).click()
    bar.locator("#title").get_by_text("Claude · Блокнот", exact=True).wait_for()
    assert bar.locator("#stop").inner_text() == "Стоп"
    bar.screenshot(path=str(shots / "computer-strip.png"))
    wait("Array.from(messagesFor(activeId).values()).some(m=>m.kind==='chat'&&m.text.startsWith('Записал заметку'))")
    wait("!rooms.get(activeId).busy.length && !computerControl.state.holder")
    said = page.evaluate("Array.from(messagesFor(activeId).values()).filter(m=>m.kind==='activity').map(m=>m.text)")
    assert said == ["Компьютер · Блокнот: смотрит окно «Безымянный – Блокнот»", "Компьютер · Блокнот: печатает «Купить молоко» в «Текстовый редактор»",
                    "Компьютер · Блокнот: нажимает «Сохранить»"], said
    page.wait_for_timeout(300)
    assert not any(other.url.endswith("/computer-strip.html") for other in page.context.pages), "после ответа полосы нет"
    page.screenshot(path=str(shots / "computer-done.png"))

    # «Стоп» на полосе останавливает агента, даже когда он ждёт ответа.
    page.locator("#draft").fill("Посмотри телеграм")
    page.locator("#send").click()
    page.locator(".computer-ask").get_by_text("Telegram", exact=False).first.wait_for()
    strip().locator("#stop").click()
    wait("!rooms.get(activeId).busy.length && !document.querySelector('.computer-ask')")

    # «Всегда» запоминается, в настройках это можно забыть.
    page.locator("#draft").fill("Ещё раз телеграм")
    page.locator("#send").click()
    page.locator(".computer-ask").get_by_role("button", name="Разрешать всегда", exact=True).click()
    wait("Array.from(messagesFor(activeId).values()).some(m=>m.text==='Вижу Telegram')")
    page.evaluate("openSettings('computer')")
    page.get_by_role("button", name="Больше не разрешать «Telegram» без вопроса", exact=True).wait_for()
    page.screenshot(path=str(shots / "computer-settings.png"))
    page.get_by_role("button", name="Больше не разрешать «Telegram» без вопроса", exact=True).click()
    wait("async()=>!Object.keys((await request('/api/settings')).computer.allowed).length")
    hands = page.get_by_role("switch", name="Брать мышь и клавиатуру", exact=True)
    assert hands.is_checked()
    hands.uncheck()
    wait("async()=>(await request('/api/settings')).computer.hands===false")
    page.keyboard.press("Escape")

    # Выключили: у агента инструментов больше нет.
    page.locator("#computer-chip").click()
    wait("!rooms.get(activeId).computer")
    page.locator("#draft").fill("Запиши ещё раз")
    page.locator("#send").click()
    wait("Array.from(messagesFor(activeId).values()).some(m=>m.text==='Компьютера у меня нет')")
    assert not errors, errors
    print("Computer control: switch, question, strip, stop, record and settings OK")


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI, executable=os.environ["MECODE_TEST_EXE"])
