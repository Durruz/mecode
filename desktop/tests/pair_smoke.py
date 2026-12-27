"""«Сделать и проверить»: Claude делает, Codex проверяет только на чтение, Claude исправляет. Без сети и моделей."""
import os
from pathlib import Path

import browser_smoke
from claude_fixture import INPUT

# Каждый ход ждёт файл с именем шага, чтобы проверка успела рассмотреть окно.
CLAUDE = r'''
use std::{env,fs,thread::sleep,time::Duration};
fn main(){
    let args=env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a|a=="haiku") || !args.iter().any(|a|a=="-p") {return;}
    let home=env::current_exe().unwrap().parent().unwrap().to_path_buf();
    for ask in asks() {
        let Ask::Turn(text)=ask else {continue};
        println!("{}",r#"{"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"}"#);
        let fixing=text.contains("<mecode_fix");
        fs::write("total.js",if fixing {"исправлено"} else {"черновик"}).unwrap();
        println!("{}",r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"1","name":"Write","input":{"file_path":"total.js","content":"x"}}],"usage":{"input_tokens":1000}}}"#);
        println!("{}",r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"1","content":"ok"}]}}"#);
        while !home.join(if fixing {"fix"} else {"work"}).exists() {sleep(Duration::from_millis(20));}
        println!("{}",if fixing {
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Пустой список больше не ломает сумму, тест добавил.\n```mecode-fixes\n{\"items\":[{\"n\":1,\"status\":\"fixed\"},{\"n\":2,\"status\":\"disputed\",\"note\":\"название задано в задаче\"}]}\n```"}],"usage":{"input_tokens":1000}}}"#
        } else {
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Добавил функцию total в файл total.js."}],"usage":{"input_tokens":1000}}}"#
        });
        println!("{}",r#"{"type":"result","is_error":false,"usage":{"input_tokens":21000,"output_tokens":900}}"#);
    }
}
''' + INPUT

CODEX = r'''
use std::{io::{self,BufRead,Write},env,path::PathBuf,thread::sleep,time::Duration};
fn send(s:&str){let mut o=io::stdout();writeln!(o,"{}",s).unwrap();o.flush().unwrap();}
fn field(m:&str,name:&str)->String{
    let key=format!("\"{}\":\"",name);
    m.find(&key).map(|i|m[i+key.len()..].split('"').next().unwrap().to_string()).unwrap_or_default()
}
fn main(){
    let home=PathBuf::from(env::var_os("CODEX_HOME").unwrap());
    if env::args().nth(1).as_deref()!=Some("app-server"){println!("codex-fixture");return;}
    for m in io::stdin().lock().lines().map_while(Result::ok){
        let Some(at)=m.find("\"id\":") else{continue};
        let id:String=m[at+5..].chars().take_while(|c|c.is_ascii_digit()).collect();
        if id.is_empty(){continue;}
        let method=field(&m,"method");
        let result=match method.as_str(){
            "thread/start"|"thread/resume"=>{
                std::fs::write(home.join("sandbox"),field(&m,"sandbox")).unwrap();
                let kind=match field(&m,"sandbox").as_str(){"read-only"=>"readOnly","workspace-write"=>"workspaceWrite",_=>"dangerFullAccess"};
                format!(r#"{{"thread":{{"id":"s"}},"sandbox":{{"type":"{}"}},"approvalPolicy":"{}","approvalsReviewer":"{}"}}"#,
                    kind,field(&m,"approvalPolicy"),field(&m,"approvalsReviewer"))
            }
            "turn/start"=>r#"{"turn":{"id":"t"}}"#.into(),
            "model/list"=>r#"{"data":[{"id":"gpt-test","isDefault":true}]}"#.into(),
            "account/read"=>r#"{"account":{"type":"chatgpt"}}"#.into(),
            _=>"{}".into(),
        };
        send(&format!(r#"{{"id":{},"result":{}}}"#,id,result));
        if method=="turn/start"{
            assert!(m.contains("outputSchema") && !m.contains("mecode-question") && !m.contains("mecode-fixes"));
            let first=m.contains(r#"mecode_review round=\"1"#);
            while !home.join(if first {"review1"} else {"review2"}).exists() {sleep(Duration::from_millis(20));}
            let text=if first {
                r#"{\"summary\":\"Функция считает верно, но есть два замечания.\",\"opened\":true,\"findings\":[{\"file\":\"total.js:3\",\"text\":\"Пустой список даёт NaN вместо нуля\",\"n\":null},{\"file\":\"total.js:1\",\"text\":\"Название функции слишком общее\",\"n\":null}]}"#
            } else { r#"{\"summary\":\"Пустой список проверен, с названием согласен.\",\"opened\":true,\"findings\":[]}"# };
            send(&format!(r#"{{"method":"item/completed","params":{{"threadId":"s","turnId":"t","item":{{"type":"agentMessage","id":"m","text":"{text}"}}}}}}"#));
            send(r#"{"method":"turn/completed","params":{"threadId":"s","turn":{"id":"t","status":"completed"}}}"#);
        }
    }
}
'''


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    shots = Path("target/window-tests")
    shots.mkdir(parents=True, exist_ok=True)
    doer, reviewer = folder.parent, folder.parent / "profile" / "main"

    def wait(expr, arg=None):
        for _ in range(200):
            if page.evaluate(expr, arg):
                return
            page.wait_for_timeout(50)
        raise AssertionError((expr, errors, page.locator("#inline-error").inner_text(), page.evaluate("JSON.stringify(rooms.get(activeId)?.pair)")))

    def shot(name):
        page.wait_for_timeout(200)
        page.screenshot(path=str(shots / f"pair-{name}.png"), animations="disabled")

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected && providerInfo.get('codex')?.enabled")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("chooseDesign('clay')")
    room = page.evaluate("folder=>createQuickChat(folder)", str(folder))
    page.evaluate("changeComposerTarget('claude')")
    page.evaluate("async()=>{const r=rooms.get(activeId);await persistAgent(r.id,'claude',{...r.agents.claude,permission:'edits'});await persistAgent(r.id,'codex',{...r.agents.codex,permission:'full'})}")

    # Режим выбирается там же, где «Команда». Первый раз сразу видно, кто что делает.
    page.locator("#chat-mode").click()
    page.locator("#chat-mode-menu [data-mode=pair]").click()
    panel = page.locator("#composer-pair-panel")
    panel.wait_for()
    assert "от 2 до 4 ответов" in panel.inner_text(), panel.inner_text()
    selects = panel.locator("select")
    assert [selects.nth(i).input_value() for i in range(3)] == ["claude", "codex", "2"]
    shot("panel")
    # Тот же агент на обеих ролях невозможен: роли меняются местами.
    selects.nth(0).select_option("codex")
    assert [selects.nth(i).input_value() for i in range(2)] == ["codex", "claude"]
    selects.nth(0).select_option("claude")
    page.keyboard.press("Escape")
    assert panel.is_hidden()
    setup = page.locator("#pair-setup")
    assert setup.inner_text() == "Claude делает, Codex проверяет" and page.locator("#composer .targets").is_hidden()
    assert page.locator("#chat-mode-label").inner_text() == "С проверкой"
    print("PASS mode and roles", flush=True)

    draft, bar = page.locator("#draft"), page.locator("#pair-progress")
    draft.fill("Напиши функцию total: сумма чисел из списка")
    draft.press("Enter")
    now = lambda text: bar.locator("[aria-current=step]", has_text=text).wait_for()
    now("Claude делает")
    assert draft.input_value() == "" and "Проверка 1 из 2" in bar.inner_text()
    shot("working")
    (doer / "work").touch()
    now("Codex проверяет")
    # Шаг виден раньше, чем процесс проверяющего успевает запуститься.
    asked = reviewer / "sandbox"
    for _ in range(200):
        if asked.exists() and asked.read_text():
            break
        page.wait_for_timeout(50)
    assert asked.read_text() == "read-only"
    (reviewer / "review1").touch()
    now("Claude исправляет")
    feed = page.locator("#feed")
    listed = feed.locator(".pair-list").first
    assert "2 замечания" in listed.inner_text() and "Пустой список даёт NaN" in listed.inner_text()
    shot("fixing")
    (doer / "fix").touch()
    now("Codex проверяет")
    assert "Проверка 2 из 2" in bar.inner_text()
    (reviewer / "review2").touch()
    card = feed.locator(".pair-card")
    card.wait_for()
    assert bar.is_hidden()
    text = card.inner_text()
    assert card.get_attribute("data-state") == "ok" and "Проверено, замечания исправлены" in text, text
    assert "1 файл изменён" in text and "total.js" in text and "2 проверки" in text, text
    # Служебный JSON и просьбы агентам в ленте не видны.
    whole = feed.inner_text()
    assert "mecode-" not in whole and "findings" not in whole and "mecode_" not in whole, whole
    assert feed.locator(".pair-divider").all_inner_texts() == ["Проверка 1 из 2", "Исправление замечаний", "Проверка 2 из 2"]
    assert (folder / "total.js").read_text("utf-8") == "исправлено"
    card.locator("summary", has_text="Снято после возражения").click()
    card.get_by_text("Claude: название задано в задаче").wait_for()  # блок раскрывается плавно
    card.scroll_into_view_if_needed()
    shot("result")
    for width in (900, 640, 390):
        page.set_viewport_size({"width": width, "height": 760})
        page.wait_for_timeout(150)
        assert page.evaluate("[...document.querySelectorAll('.pair-card,.pair-list,#composer .composer-routing')].every(e=>e.scrollWidth<=e.clientWidth+1)"), width
    shot("narrow")
    page.set_viewport_size({"width": 1280, "height": 800})
    print("PASS work, review, fixes and result", flush=True)

    # После перезагрузки окна карточка и режим на месте.
    page.reload()
    wait("typeof connected !== 'undefined' && connected && document.querySelector('.pair-card')")
    wait("$('chat-mode-label').textContent==='С проверкой'")
    assert page.locator("#setup-wizard").count() == 0

    # «Стоп» заканчивает обоих, итоговой карточки нет.
    for step in (doer / "work", reviewer / "review1"):
        step.unlink()
    draft.fill("Ещё одна задача")
    draft.press("Enter")
    now("Claude делает")
    page.locator("#stop").click()
    wait("id=>!rooms.get(id).busy.length&&rooms.get(id).pair.stage==='stopped'", room)
    assert bar.is_hidden() and feed.locator(".pair-card").count() == 1
    # Обычный режим возвращается одним выбором.
    page.locator("#chat-mode").click()
    page.locator("#chat-mode-menu [data-mode=single]").click()
    wait("$('chat-mode-label').textContent==='Обычный'")
    assert setup.is_hidden() and page.locator("#composer .targets").is_visible()
    print("PASS stop and return to the ordinary mode", flush=True)
    assert not errors, errors


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLAUDE, codex_cli=CODEX, codex_server=True, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
