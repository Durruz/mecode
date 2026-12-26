"""«Отправить сразу»: сообщение доходит до работающего Claude, не прерывая его. Без сети и модели."""
import os
from pathlib import Path

import browser_smoke
from claude_fixture import INPUT

# Каждый ход ждёт сообщение посреди работы и отмечает его прочитанным, когда проверка создаст файл.
CLI = r'''
use std::{env,fs,io::Write,thread::sleep,time::Duration};
fn say(text:&str){println!("{{\"type\":\"assistant\",\"message\":{{\"content\":[{{\"type\":\"text\",\"text\":\"{text}\"}}],\"usage\":{{\"input_tokens\":1000}}}}}}");}
fn main(){
    let args=env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a|a=="haiku") || !args.iter().any(|a|a=="-p") {return;}
    let home=env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let log=|line:&str|{writeln!(fs::OpenOptions::new().create(true).append(true).open(home.join("turns.log")).unwrap(),"{line}").unwrap();};
    let mut lines=std::io::stdin().lines().map_while(Result::ok).filter(|l|l.contains("\"type\":\"user\""));
    let mut count=0;
    while let Some(line)=lines.next() {
        log(&format!("ход {}",field(&line,"content").replace('\n'," ")));
        println!("{}",r#"{"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"}"#);
        if line.contains("Быстрая") {say("Готово");println!("{}",r#"{"type":"result","is_error":false}"#);continue;}
        println!("{}",r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"1","name":"Bash","input":{"command":"cargo build","description":"Собрать проект"}}],"usage":{"input_tokens":1000}}}"#);
        let Some(passed)=lines.next() else {return};
        count+=1;
        while !home.join(format!("read{count}")).exists() {sleep(Duration::from_millis(30));}
        log(&format!("сразу {}",field(&passed,"content").replace('\n'," ")));
        println!("{{\"type\":\"command_lifecycle\",\"command_uuid\":\"{}\",\"state\":\"started\"}}",field(&passed,"uuid"));
        while !home.join(format!("done{count}")).exists() {sleep(Duration::from_millis(30));}
        say("Учёл и закончил");
        println!("{}",r#"{"type":"result","is_error":false}"#);
    }
}
''' + INPUT


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    out = Path("target/window-tests")
    out.mkdir(parents=True, exist_ok=True)
    home = folder.parent

    def wait(expr):
        for _ in range(150):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(50)
        raise AssertionError((expr, errors, page.locator("#inline-error").inner_text()))

    def turns():
        return (home / "turns.log").read_text("utf-8").splitlines()

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("folder=>createQuickChat(folder)", str(folder))
    page.evaluate("changeComposerTarget('claude')")
    draft, now, status = page.locator("#draft"), page.locator("#send-now"), page.locator("#queue-status")
    assert now.is_hidden()
    draft.fill("Долгая задача")
    draft.press("Enter")
    page.locator(".turn-phase", has_text="Собрать проект").wait_for()
    assert now.is_visible() and now.is_disabled()

    draft.fill("Добавь ещё тесты")
    assert now.is_enabled()
    for width in (1280, 900, 640, 390):
        page.set_viewport_size({"width": width, "height": 760})
        page.wait_for_timeout(150)
        box = page.evaluate("""()=>{const f=document.querySelector('#composer .composer-footer')||$('send').closest('.composer-footer');
          const now=$('send-now').getBoundingClientRect(),send=$('send').getBoundingClientRect(),foot=f.getBoundingClientRect();
          return {fits:f.scrollWidth<=f.clientWidth+1,inside:send.right<=foot.right+1&&now.left>=foot.left-1,apart:now.right<=send.left||now.bottom<=send.top||now.top>=send.bottom,width:now.width}}""")
        page.screenshot(path=str(out / f"send-now-{width}.png"), animations="disabled")
        assert box["fits"] and box["inside"] and box["apart"] and box["width"] >= 28, (width, box)
    page.set_viewport_size({"width": 1280, "height": 800})

    # Работа не прервана, в очереди ничего нет, видно, когда сообщение будет прочитано.
    now.click()
    status.filter(has_text="Claude прочтёт сообщение").wait_for()
    assert draft.input_value() == ""
    assert page.evaluate("[rooms.get(activeId).busy.join(),rooms.get(activeId).queued.length]") == ["claude", 0]
    page.screenshot(path=str(out / "send-now-passed.png"), animations="disabled")
    (home / "read1").touch()
    wait("!$('queue-status').textContent")
    (home / "done1").touch()
    wait("!rooms.get(activeId).busy.length")
    assert now.is_hidden()
    log = turns()
    assert len(log) == 2 and log[1].startswith("сразу") and "Добавь ещё тесты" in log[1], log
    page.locator("#feed").get_by_text("Учёл и закончил").wait_for()
    print("PASS message reaches working Claude", flush=True)

    # Enter по-прежнему ставит в очередь, Ctrl+Enter отправляет сразу вместе с ней.
    draft.fill("Ещё одна долгая задача")
    draft.press("Enter")
    wait("rooms.get(activeId).busy.length && document.querySelector('.turn-phase')?.textContent.includes('Собрать')")
    draft.fill("Быстрая из очереди")
    draft.press("Enter")
    wait("rooms.get(activeId).queued.includes('claude')")
    draft.fill("И это сразу")
    draft.press("Control+Enter")
    wait("!rooms.get(activeId).queued.length && $('queue-status').textContent")
    (home / "read2").touch()
    (home / "done2").touch()
    wait("!rooms.get(activeId).busy.length")
    page.wait_for_timeout(400)
    log = turns()
    assert len(log) == 4 and "Быстрая из очереди" in log[3] and "И это сразу" in log[3], log
    print("PASS queue goes along with the message", flush=True)

    # Второй чат рядом: своя кнопка для своего агента.
    first = page.evaluate("activeId")
    page.evaluate("folder=>createQuickChat(folder)", str(folder))
    wait(f"activeId!=='{first}'")
    page.evaluate("id=>splitChat.open(id)", first)
    split = page.locator("#split-draft")
    split.fill("Долгая задача рядом")
    page.locator("#split-send").click()
    wait(f"rooms.get('{first}').busy.length")
    split.fill("Сразу во второй чат")
    side = page.locator("#split-now")
    side.wait_for()
    assert now.is_hidden()
    page.screenshot(path=str(out / "send-now-split.png"), animations="disabled")
    wait("!$('split-now').disabled")
    side.click()
    wait("$('split-draft').value===''")
    (home / "read3").touch()
    (home / "done3").touch()
    wait(f"!rooms.get('{first}').busy.length")
    assert "Сразу во второй чат" in turns()[-1], turns()
    print("PASS second chat", flush=True)
    assert not errors, errors


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
