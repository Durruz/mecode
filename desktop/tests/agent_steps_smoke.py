"""Понятно ли по карточке и ленте, что делает агент: текущее действие, законченные шаги, помощник и сбой. Без сети и модели."""
import json
import os
from pathlib import Path

import browser_smoke
from claude_fixture import INPUT

ROOT = "D:/work/crates/mecode-core/src/"


def use(ident, name, parent=None, **values):
    return {"type":"assistant","parent_tool_use_id":parent,"message":{"content":[{"type":"tool_use","id":ident,"name":name,"input":values}],
            "usage":{"input_tokens":20000 if parent else 52000}}}


def done(ident, parent=None, **values):
    return {"type":"user","parent_tool_use_id":parent,"message":{"content":[{"type":"tool_result","tool_use_id":ident,"content":"ok",**values}]}}


def say(text):
    return {"type":"assistant","message":{"content":[{"type":"text","text":text}],"usage":{"input_tokens":52000}}}


PREPARE = {"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"tool_use","name":"Write"}}}
WAIT = {"type":"system","subtype":"status","status":"requesting"}
# «/ФАЙЛ» — остановка: сценарий продолжается, когда проверка создаст файл.
STEPS = [
    use("1","Read",file_path=ROOT+"tokens.rs",offset=100,limit=61), done("1"), use("2","Read",file_path=ROOT+"hub.rs"), done("2"), WAIT,
    use("3","Grep",pattern="fn estimate",path="crates"), done("3"), WAIT,
    say("Нашёл место, правлю подсчёт."),
    use("4","Edit",file_path=ROOT+"tokens.rs",old_string="a\nold\nz",new_string="a\nnew\nmore\nz"), done("4"), WAIT,
    use("5","Bash",command="cargo test --workspace",description="Прогнать тесты ядра"), "/one", done("5"), WAIT,
    say("Тесты прошли. Проверяю **крайние случаи**."),
    use("6","Agent",description="Проверить крайние случаи",prompt="..."),
    use("7","Read",parent="6",file_path=ROOT+"runs.rs"), "/two", done("7",parent="6",is_error=True), done("6"), WAIT,
    use("8","Bash",command="curl -H 'Authorization: Bearer abcdef123' https://example.test"), done("8"), WAIT,
    PREPARE, "/three",
    use("9","Write",file_path=ROOT+"notes.md",content="1\n2\n3"), done("9"), WAIT,
    {"type":"assistant","message":{"content":[{"type":"text","text":"Исправил подсчёт токенов. Тесты прошли."}],"usage":{"input_tokens":53000}}},
    {"type":"result","is_error":False,"modelUsage":{"m":{"contextWindow":1000000}}},
]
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
'''.replace("LINES", "\n".join(step if isinstance(step, str) else json.dumps(step, ensure_ascii=False) for step in STEPS)) + INPUT


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    out = Path("target/window-tests")
    out.mkdir(parents=True, exist_ok=True)

    def wait(expr):
        for _ in range(150):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(50)
        raise AssertionError((expr, errors, page.locator("#turn-activity").inner_text()))

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("folder=>createQuickChat(folder)", str(folder))
    page.evaluate("changeComposerTarget('claude')")
    page.locator("#draft").fill("Исправь подсчёт токенов")
    page.locator("#draft").press("Enter")
    card = page.locator(".turn-card")

    steps = card.locator(".turn-recent")

    def log():
        return [" ".join(text.split()) for text in steps.locator(".turn-step-text").evaluate_all("all=>all.map(e=>e.textContent)")]

    # Команда идёт: видно одно текущее действие, а сделанное раньше свёрнуто.
    page.locator(".turn-phase", has_text="Прогнать тесты ядра").wait_for()
    assert card.locator(".turn-detail").is_hidden() and "cargo test" not in card.inner_text(), card.inner_text()
    # Одна строка без рамки: точки, действие, время. Имя агента не нужно, пока работает он один.
    assert steps.locator("ol").is_hidden() and card.locator(".turn-name").is_hidden() and card.bounding_box()["height"] < 40, card.bounding_box()
    assert card.locator(".turn-dots i").count() == 4 and card.locator(".turn-count").text_content() == "Все шаги · 5"
    assert log() == ["Чтение tokens.rs, hub.rs", "Поиск «fn estimate»", "Правка tokens.rs · +2 −1"], log()
    page.wait_for_timeout(1200)
    page.screenshot(path=str(out / "steps-card.png"), animations="disabled")
    # Первая реплика осталась на месте, хотя агент уже работает дальше: сверху шаги до неё, снизу после.
    first = page.locator("#feed").get_by_text("Нашёл место, правлю подсчёт.")
    assert first.is_visible()
    (folder.parent / "one").touch()

    # Помощник: его шаг с отступом, его контекст не подменяет контекст чата.
    page.locator(".turn-phase", has_text="Читает файл").wait_for()
    assert "runs.rs" in card.locator(".turn-detail").inner_text()
    wait("rooms.get(activeId).context?.claude?.used===52000")
    (folder.parent / "two").touch()

    # Файл ещё пишется, его параметров нет, но действие уже названо. Токен из команды не виден нигде в карточке.
    page.locator(".turn-phase", has_text="Пишет файл").wait_for()
    assert "Прогнать тесты ядра" in log() and "Помощник: Проверить крайние случаи" in log() and "Действие с закрытыми данными" in log(), log()
    assert steps.locator(".is-helper").count() == 1 and steps.locator(".is-failed .turn-step-text").all_text_contents() == ["Чтение runs.rs"]
    assert "abcdef123" not in card.evaluate("card=>card.outerHTML")
    steps.locator("summary").click()
    assert card.locator(".turn-count").inner_text() == "Все шаги · 8"
    assert card.locator(".turn-recent li").count() == 7
    page.screenshot(path=str(out / "steps-all.png"), animations="disabled")
    for width in (390, 640):
        page.set_viewport_size({"width": width, "height": 700})
        assert card.evaluate("c=>c.scrollWidth<=c.clientWidth+1"), width
    page.set_viewport_size({"width": 1280, "height": 800})
    (folder.parent / "three").touch()

    # После ответа в одной реплике видны все сообщения агента по порядку, между ними свёрнутые шаги.
    wait("!rooms.get(activeId).busy.length")
    assert page.locator("#feed .agent-reply").count() == 1
    order = page.evaluate("""()=>[...document.querySelector('#feed .agent-reply .message-content').children].filter(e=>e.matches('.reply-steps,.reply-part'))
      .map(e=>e.matches('.reply-part')?e.querySelector('.markdown').innerText.trim():'· '+e.querySelector('.step-count').innerText)""")
    assert order == ["· Прочитано 2 файла, 1 поиск", "Нашёл место, правлю подсчёт.", "· Выполнена 1 команда, изменён tokens.rs", "Тесты прошли. Проверяю крайние случаи.",
                     "· Создан notes.md, прочитан runs.rs, 1 задача помощнику, 1 действие, 1 ошибка", "Исправил подсчёт токенов. Тесты прошли."], order
    # Сбой отмечен у самого действия, лишней строки о нём нет.
    failed = page.locator("#feed .reply-steps").nth(2).locator(".activity-details")
    assert failed.evaluate_all("all=>all.map(e=>[e.querySelector('summary').textContent,e.classList.contains('is-failed')])") == [
        ["Помощник: Проверить крайние случаи", False], ["Чтение runs.rs", True], ["Действие с закрытыми данными", False], ["Правка notes.md · +3", False]]
    parts = page.locator("#feed .reply-part")
    assert all(parts.nth(i).is_visible() for i in range(3)) and page.locator("#feed .reply-steps[open]").count() == 0
    # Кнопки всегда стоят только под последней репликой, у остальных появляются при наведении и ленту не двигают.
    tools = "e=>getComputedStyle(e.querySelector('.chat-tools')).opacity"
    page.mouse.move(2, 2)
    assert [parts.nth(i).evaluate(tools) for i in range(3)] == ["0", "0", "1"]
    height = page.evaluate("document.querySelector('#feed').scrollHeight")
    parts.first.hover()
    assert parts.first.evaluate(tools) == "1" and page.evaluate("document.querySelector('#feed').scrollHeight") == height
    # Перерисовка ленты сохраняет, какой блок шагов открыт.
    steps = page.locator("#feed .reply-steps")
    steps.nth(1).locator("summary").first.click()
    page.evaluate("renderFeed(false)")
    assert [steps.nth(i).evaluate("e=>e.open") for i in range(3)] == [False, True, False]
    names = steps.nth(1).locator(".activity-details > summary").all_inner_texts()
    assert names == ["Правка tokens.rs · +2 −1", "Прогнать тесты ядра"], names
    assert steps.nth(1).locator("summary .change-plus").inner_text() == "+2"
    page.screenshot(path=str(out / "steps-feed.png"), animations="disabled")
    print("PASS readable steps", flush=True)
    assert not errors, errors


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
