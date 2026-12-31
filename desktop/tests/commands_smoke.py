"""Команды чата в настоящем окне: список по «/», сжатие, вопрос в сторону, сброс, копирование, второй чат. Без сети и модели."""
import os
from pathlib import Path

import browser_smoke
from claude_fixture import INPUT

CLAUDE = r'''
use std::{io::Write,fs::OpenOptions,env,thread::sleep,time::Duration};
fn main(){
    let args=env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a|a=="haiku") || !args.iter().any(|a|a=="-p") {return;}
    for ask in asks() {
        match ask {
            Ask::Turn(text)=>turn(&args,&text),
            Ask::Catalog(_)=>{},
            // После сжатия Claude Code называет полный размер окна: правила и инструменты никуда не делись.
            Ask::Context(id)=>println!(r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"{id}","response":{{"categories":[{{"id":"system_prompt","name":"p","tokens":20000,"kind":"used"}},{{"id":"messages","name":"m","tokens":8212,"kind":"used"}}],"totalTokens":28212,"rawMaxTokens":633000}}}}}}"#),
        }
    }
}
fn turn(args:&[String],text:&str){
    let home=env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let mut f=OpenOptions::new().create(true).append(true).open(home.join("claude.log")).unwrap();
    writeln!(f,"pid={} {} ||| {}",std::process::id(),args.join(" ").replace(['\r','\n']," "),text.replace(['\r','\n']," ")).unwrap();
    let aside=args.iter().any(|a|a=="--fork-session");
    println!("{}",r#"{"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"}"#);
    if text.starts_with("/compact") {
        sleep(Duration::from_millis(500));
        println!("{}",r#"{"type":"system","subtype":"compact_boundary","compact_metadata":{"pre_tokens":456000,"post_tokens":8212}}"#);
        println!("{}",r#"{"type":"result","is_error":false,"result":"","modelUsage":{}}"#);
        return;
    }
    if !aside && text.contains("долгая сборка") {
        println!("{}",r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"cmd","name":"Bash","input":{"command":"python - <<'EOF'\ndef edit(path, pairs):\n    pass\nEOF","description":"Сборка проекта"}}]}}"#);
        println!("{}",r#"{"type":"tool_progress","tool_use_id":"cmd","tool_name":"Bash","elapsed_time_seconds":30}"#);
        for _ in 0..250 {
            if home.join("finish-build").exists() {break;}
            sleep(Duration::from_millis(100));
        }
        println!("{}",r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"cmd","content":"ok"}]}}"#);
        println!("{}",r#"{"type":"system","subtype":"status","status":"requesting"}"#);
    }
    if aside {
        sleep(Duration::from_millis(300));
        println!("{}",r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Сервер слушает"}}}"#);
        if text.contains("какой план дальше") {
            for _ in 0..120 {
                if home.join("finish-aside").exists() {break;}
                sleep(Duration::from_millis(100));
            }
        } else {sleep(Duration::from_millis(700));}
    }
    let answer=if aside {"Сервер слушает порт **5173**.\\n\\n```sh\\nnpm run dev\\n```"} else {"Готово"};
    println!(r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"{answer}"}}],"usage":{{"input_tokens":456000,"output_tokens":9}}}}}}"#);
    println!("{}",r#"{"type":"result","is_error":false,"modelUsage":{"m":{"contextWindow":1000000}}}"#);
}
''' + INPUT


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)

    def wait(expr):
        for _ in range(150):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(50)
        raise AssertionError((expr, errors, page.locator("#inline-error").text_content()))

    def log():
        path = folder.parent / "claude.log"
        return path.read_text(encoding="utf-8").splitlines() if path.exists() else []

    def idle():
        wait("!rooms.get(activeId).busy.length && !sending.size")

    def type_and_enter(text):
        draft.fill(text)
        draft.press("Enter")

    out = Path("target/qa-commands")
    out.mkdir(exist_ok=True, parents=True)
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    room = page.evaluate("folder=>createQuickChat(folder)", str(folder))
    draft, menu, error = page.locator("#draft"), page.locator("#mention-list"), page.locator("#inline-error")
    total = page.evaluate("chatCommands.length")

    # На стартовом экране поле стоит выше, список всё равно помещается; команда без чата объясняет отказ.
    page.evaluate("selectRoom(null)")
    draft.click()
    draft.press_sequentially("/")
    menu.wait_for()
    assert menu.evaluate("m=>m.getBoundingClientRect().top") >= 0
    page.screenshot(path=str(out / "home.png"), animations="disabled")
    type_and_enter("/clear")
    wait("$('inline-error').textContent.includes('Сначала откройте чат')")
    draft.fill("")
    page.evaluate("id=>selectRoom(id)", room)

    # Список: открывается по «/», сужается, Tab дописывает, Escape закрывает, путь его не открывает.
    draft.click()
    draft.press_sequentially("/")
    menu.wait_for()
    assert menu.locator(".mention-option").count() == total and menu.get_attribute("aria-label") == "Команды"
    for theme in ("dark", "light"):
        page.evaluate("mode=>{settingsPreferences.colorMode=mode;applyColorMode()}", theme)
        for width, height in [(1280, 800), (640, 540), (390, 640)]:
            page.set_viewport_size({"width": width, "height": height})
            page.wait_for_timeout(200)
            box = menu.evaluate("m=>{const r=m.getBoundingClientRect();return [r.left,r.top,innerWidth-r.right,innerHeight-r.bottom,m.scrollWidth-m.offsetWidth]}")
            assert min(box[:4]) >= 0 and box[4] <= 1, (theme, width, box)
            page.screenshot(path=str(out / f"menu-{theme}-{width}.png"), animations="disabled")
    page.set_viewport_size({"width": 1280, "height": 800})
    # Последняя команда видна, когда до неё дошли стрелкой.
    draft.press("ArrowUp")
    assert menu.evaluate("m=>{const a=m.querySelector('[aria-selected=true]').getBoundingClientRect(),b=m.getBoundingClientRect();return a.top>=b.top-1&&a.bottom<=b.bottom+1}")
    assert "/help" in menu.locator("[aria-selected=true]").inner_text()
    draft.press_sequentially("bt")
    assert menu.locator(".mention-option").count() == 1
    draft.press("Tab")
    assert draft.input_value() == "/btw " and menu.is_hidden()
    draft.press("Enter")
    assert "Допишите вопрос" in error.inner_text() and draft.input_value() == "/btw "
    draft.fill("/")
    draft.press("Escape")
    assert menu.is_hidden() and draft.input_value() == "/"
    draft.fill("/api/rooms")
    assert menu.is_hidden()
    type_and_enter("/compat")
    wait("$('inline-error').textContent.includes('/compact')")
    assert draft.input_value() == "/compat" and not log()
    type_and_enter("/compact")
    wait("$('inline-error').textContent.includes('нечего')")
    assert draft.input_value() == "/compact", "после отказа набранное возвращается"
    print("PASS menu, keyboard, typo and refusal", flush=True)

    # Обычный ход, затем сжатие: размер окна 1 млн, сжатие идёт внутри той же сессии.
    type_and_enter("@claude порт 5173")
    wait("rooms.get(activeId).context?.claude?.used")
    idle()
    context = page.evaluate("rooms.get(activeId).context.claude")
    assert [context["used"], context["window"]] == [456000, 1000000], context
    page.click("#context-toggle")
    assert "Использовано: 46 %" in page.locator("#composer-context-panel").inner_text()
    first = log()[-1].split()[0]
    page.keyboard.press("Escape")
    type_and_enter("/сжать сохрани порт")
    wait("rooms.get(activeId).busy.includes('claude')")
    assert draft.input_value() == ""
    page.locator("#feed").get_by_text("456 000 → 28 212 токенов").wait_for()
    idle()
    assert log()[-1].endswith("||| /compact сохрани порт") and log()[-1].split()[0] == first, "сжатие идёт в том же процессе: " + log()[-1]
    # Полный размер окна, а не одной переписки: столько же займёт следующий запрос.
    assert page.evaluate("rooms.get(activeId).context.claude.used") == 28212
    page.screenshot(path=str(out / "compacted.png"), animations="disabled")
    print("PASS compaction keeps the session and the 1M window", flush=True)

    # Вопрос в сторону: карточка над полем ввода, история не меняется, поле сразу свободно.
    count = page.evaluate("messagesFor(activeId).size")
    type_and_enter("/btw какой порт у сервера?")
    card = page.locator(".aside-card")
    card.wait_for()
    assert "Думает" in card.inner_text() and draft.input_value() == "" and draft.is_enabled()
    card.locator("strong", has_text="5173").wait_for()
    assert "--fork-session" in log()[-1] and "--no-session-persistence" in log()[-1]
    for theme in ("dark", "light"):
        page.evaluate("mode=>{settingsPreferences.colorMode=mode;applyColorMode()}", theme)
        page.wait_for_timeout(200)
        page.screenshot(path=str(out / f"aside-{theme}.png"), animations="disabled")
    assert page.evaluate("messagesFor(activeId).size") == count
    assert card.get_by_text("Копировать код", exact=True).count() == 1 and not card.locator(".snippet-head").count()
    assert page.evaluate("nearBottom()"), "карточка не закрывает конец переписки"
    card.get_by_role("button", name="Закрыть").click()
    assert not card.count()

    # Буфер обмена общий со столом пользователя, поэтому запись в него подменяется.
    page.evaluate("navigator.clipboard.writeText=async text=>{window.copiedText=text}")
    type_and_enter("/copy")
    page.locator(".aside-note").wait_for()
    copied = page.evaluate("window.copiedText")
    assert "порт 5173" in copied and "**Claude**" in copied and "контекст сжат" not in copied, copied
    print("PASS side question and copy", flush=True)

    # Готовое задание уходит агенту один раз; Enter в списке выполняет команду.
    draft.fill("")
    draft.press_sequentially("/stat")
    draft.press("Enter")
    wait("messagesFor(activeId).size>=%d" % (count + 2))
    idle()
    assert "Коротко напиши, где мы сейчас" in log()[-1] and draft.input_value() == ""

    # Полностью набранное имя не мешает отправке одним Enter.
    draft.fill("")
    draft.press_sequentially("/compact @claude")
    menu.wait_for()
    draft.press("Enter")
    wait("rooms.get(activeId).busy.includes('claude')")
    idle()
    assert "||| /compact" in log()[-1] and draft.input_value() == ""

    calls = len(log())
    type_and_enter("/reset claude")
    page.get_by_role("button", name="Забыть", exact=True).click()
    wait("!rooms.get(activeId).sessions?.claude")
    page.locator("#feed").get_by_text("разговор до этого места забыт").last.wait_for()
    type_and_enter("@claude новая задача")
    for _ in range(100):
        if len(log()) > calls:
            break
        page.wait_for_timeout(50)
    idle()
    assert "--resume" not in log()[-1] and "5173" not in log()[-1], log()[-1]
    page.screenshot(path=str(out / "reset.png"), animations="disabled")
    print("PASS prompt command and one agent reset", flush=True)

    # Уточнение приходит во время команды, пока обычное сообщение остаётся в очереди.
    type_and_enter("@claude долгая сборка")
    page.locator(".turn-phase", has_text="Сборка проекта").wait_for()
    assert page.locator(".turn-detail").is_hidden(), "название уже сказало, что происходит"
    page.set_viewport_size({"width": 390, "height": 640})
    assert page.locator(".turn-card").evaluate("c=>c.scrollWidth<=c.clientWidth+1")
    page.set_viewport_size({"width": 1280, "height": 800})
    draft.fill("какой план дальше")
    page.locator(".turn-line").click()  # кнопки хода лежат под стрелкой
    page.get_by_role("button", name="Спросить без очереди").click()
    assert draft.input_value() == "/btw @claude какой план дальше"
    count = page.evaluate("messagesFor(activeId).size")
    draft.press("Enter")
    card.get_by_text("Сервер слушает", exact=True).wait_for()
    (folder.parent / "finish-aside").touch()
    card.locator("strong", has_text="5173").wait_for()
    assert page.evaluate("messagesFor(activeId).size") == count
    assert page.evaluate("rooms.get(activeId).busy.includes('claude') && !rooms.get(activeId).queued.length")
    aside_flags = log()[-1].split(" ||| ")[0].split()
    assert "--strict-mcp-config" not in aside_flags and "--tools" not in aside_flags
    assert "--fork-session" in aside_flags and "dontAsk" in aside_flags
    card.get_by_role("button", name="Закрыть").click()
    type_and_enter("@claude сообщение после сборки")
    page.locator(".turn-queued", has_text="в очереди").wait_for()
    page.screenshot(path=str(out / "build-queue.png"), animations="disabled")
    (folder.parent / "finish-build").touch()
    wait("!rooms.get(activeId).queued.length && !rooms.get(activeId).busy.length")
    assert "сообщение после сборки" in log()[-1]
    print("PASS streamed question during a build and ordinary follow-up in queue", flush=True)

    # Второй чат рядом: своя карточка и своё поле.
    browser_smoke.project_menu(page, "split")
    wait("splitChat.id && !splitChat.pending")
    split = page.locator("#split-draft")
    page.evaluate("async()=>{await request(roomPath(splitChat.id,'/messages'),'POST',{text:'@claude второй чат'})}")
    wait("rooms.get(splitChat.id).sessions?.claude && !rooms.get(splitChat.id).busy.length")
    # Во втором чате тот же список: стрелки, Enter и /help относятся к своему полю.
    side = page.locator("#split-mention-list")
    split.click()
    split.press_sequentially("/")
    side.wait_for()
    assert side.locator(".mention-option").count() == total and menu.is_hidden()
    top = side.evaluate("m=>m.getBoundingClientRect().top-m.closest('.conversation').getBoundingClientRect().top")
    assert top >= -1 and side.evaluate("m=>m.scrollWidth-m.offsetWidth") <= 1, top
    page.screenshot(path=str(out / "split-menu.png"), animations="disabled")
    split.press_sequentially("bt")
    split.press("Tab")
    assert split.input_value() == "/btw " and side.is_hidden() and draft.input_value() == ""
    split.fill("")
    split.press_sequentially("/hel")
    split.press("Enter")
    side.wait_for()
    assert split.input_value() == "/" and menu.is_hidden() and split.get_attribute("aria-activedescendant") == "split-mention-option-0"
    split.fill("")
    split.press_sequentially("@cla")
    side.wait_for()
    split.press("Enter")
    assert split.input_value() == "@claude " and side.is_hidden()
    split.fill("/btw порт?")
    page.locator("#split-send").click()
    page.locator("#split-chat .aside-card strong", has_text="5173").wait_for()
    assert split.input_value() == "" and not page.locator(".aside-card:not(.aside-note)").count() - 1
    page.screenshot(path=str(out / "split.png"), animations="disabled")
    area = page.locator("#split-chat .composer-area")
    assert area.evaluate("a=>a.scrollHeight-a.clientHeight") <= 1, "карточка не сдвигает поле ввода под прокрутку"
    split.fill("/clear")
    page.locator("#split-send").click()
    ask = page.get_by_role("dialog", name="Очистить контекст?")
    ask.get_by_role("button", name="Отмена").click()
    page.wait_for_timeout(300)
    assert page.evaluate("Boolean(rooms.get(splitChat.id).sessions?.claude)"), "после отмены контекст цел"
    split.fill("/clear")
    page.locator("#split-send").click()
    ask.get_by_role("button", name="Очистить", exact=True).click()
    wait("!rooms.get(splitChat.id).sessions?.claude")
    assert page.evaluate("activeId") == room and page.evaluate("Boolean(rooms.get(activeId).sessions?.claude)"), "соседний чат не тронут"
    print("PASS second chat", flush=True)
    assert not errors, errors


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLAUDE, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
