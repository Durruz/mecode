"""План агента: живой список в карточке хода, перезагрузка окна посреди работы, итог в чате и продолжение в следующем ходе. Без сети и модели."""
import json
import os
from pathlib import Path

import browser_smoke
from agent_steps_smoke import done, say, use
from claude_fixture import INPUT

LONG = "Проверить оформление во всех дизайнах, в узком окне и с очень длинным названием шага, которое не помещается в одну строку"


def created(number, text):
    """Ответ Claude Code 2.1.356 на TaskCreate: номер шага известен только отсюда."""
    task = {"id": str(number), "subject": text}
    return [use(f"c{number}", "TaskCreate", subject=text, description=text),
            {**done(f"c{number}"), "message": {"content": [{"type": "tool_result", "tool_use_id": f"c{number}", "content": f"Task #{number} created successfully: {text}"}]},
             "tool_use_result": {"task": task}}]


def update(number, status, ident=""):
    name = f"u{number}{status}{ident}"
    return [use(name, "TaskUpdate", taskId=str(number), status=status), done(name)]


RESULT = {"type": "result", "is_error": False, "modelUsage": {"m": {"contextWindow": 1000000}}}
FIRST = [
    use("s", "ToolSearch", query="select:TaskCreate,TaskUpdate"), done("s"),
    *created(1, "Прочитать дорожную карту"), *created(2, "Составить план"), *created(3, LONG),
    *update(1, "in_progress"), use("r", "Read", file_path="D:/work/docs/ROADMAP.md"), done("r"), "/one",
    *update(1, "completed"), *update(2, "in_progress"), use("g", "Grep", pattern="release"), done("g"), "/two",
    *update(2, "completed"), say("План готов."), RESULT,
]
SECOND = [*update(3, "in_progress"), *update(3, "completed"), say("Проверил."), RESULT]
CLI = r'''
use std::{env,thread::sleep,time::Duration};
fn main(){
    let args=env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a|a=="haiku") || !args.iter().any(|a|a=="-p") {return;}
    let home=env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let mut turns=TURNS.split("=====");
    for ask in asks() {
        if !matches!(ask,Ask::Turn(_)) {continue;}
        println!("{}",r#"{"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"}"#);
        for line in turns.next().unwrap_or_default().lines().filter(|l|!l.is_empty()) {
            if let Some(name)=line.strip_prefix('/') {
                while !home.join(name).exists() {sleep(Duration::from_millis(30));}
            } else {println!("{line}");}
        }
    }
}
const TURNS:&str=r##"LINES"##;
'''.replace("LINES", "\n=====\n".join("\n".join(step if isinstance(step, str) else json.dumps(step, ensure_ascii=False) for step in turn)
                                        for turn in (FIRST, SECOND))) + INPUT
STEPS = "box=>[...box.querySelectorAll('.plan-step')].map(s=>[s.dataset.state,s.querySelector('.plan-text').textContent,s.querySelector('.plan-mark').getAttribute('aria-label')])"


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    out = Path("target/window-tests")
    out.mkdir(parents=True, exist_ok=True)

    def wait(expr):
        for _ in range(200):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(50)
        raise AssertionError((expr, errors, page.locator("#turn-activity").inner_text()))

    def send(text):
        page.locator("#draft").fill(text)
        page.locator("#draft").press("Enter")

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("folder=>createQuickChat(folder)", str(folder))
    page.evaluate("changeComposerTarget('claude')")
    send("Какой план дальше?")
    live, kept = page.locator(".turn-card .agent-plan"), page.locator("#feed .message-content > .agent-plan")

    # Список виден целиком, текущий шаг выделен. Вызовы самого списка в действия не попадают.
    wait("document.querySelector('.turn-card .plan-step[data-state=in_progress]')&&turnEntry(activeId,'claude').recent?.length")
    assert live.evaluate(STEPS) == [["in_progress", "Прочитать дорожную карту", "Выполняется"], ["pending", "Составить план", "Ожидает"], ["pending", LONG, "Ожидает"]], live.evaluate(STEPS)
    assert live.locator(".plan-count").inner_text() == "0 из 3" and kept.count() == 0
    assert page.evaluate("[...history.get(activeId).values()].filter(m=>m.kind==='activity').map(m=>m.text)") == ["Read: D:/work/docs/ROADMAP.md"]
    # Единственный шаг ещё идёт: под стрелкой стоят только законченные.
    assert page.locator(".turn-recent ol").is_hidden() and page.locator(".turn-count").text_content() == ""
    for width in (390, 640):
        page.set_viewport_size({"width": width, "height": 700})
        assert page.locator(".turn-card").evaluate("c=>c.scrollWidth<=c.clientWidth+1"), width
    page.set_viewport_size({"width": 1280, "height": 800})

    # Строки меняются на месте: у шага тот же узел, поэтому кружок не дёргается.
    live.evaluate("box=>{window.second=box.querySelectorAll('.plan-step')[1]}")
    (folder.parent / "one").touch()
    wait("document.querySelectorAll('.turn-card .plan-step')[1]?.dataset.state==='in_progress'")
    assert page.evaluate("second.isConnected&&second===document.querySelectorAll('.turn-card .plan-step')[1]")
    page.screenshot(path=str(out / "plan-card.png"), animations="disabled")

    # Окно перезагрузили посреди работы: план на месте.
    page.reload()
    wait("typeof connected !== 'undefined' && connected && document.querySelectorAll('.turn-card .plan-step').length===3")
    assert [step[0] for step in live.evaluate(STEPS)] == ["completed", "in_progress", "pending"]
    (folder.parent / "two").touch()

    # После хода план остался в чате под ответом, кнопки ответа видны.
    wait("rooms.get(activeId)&&!rooms.get(activeId).busy.length&&document.querySelector('#feed .agent-plan')")
    assert live.count() == 0 and kept.count() == 1
    assert [step[2] for step in kept.evaluate(STEPS)] == ["Готово", "Готово", "Не начато"]
    assert kept.locator(".plan-count").inner_text() == "2 из 3"
    page.mouse.move(2, 2)
    assert page.locator("#feed .reply-part").last.evaluate("e=>getComputedStyle(e.querySelector('.chat-tools')).opacity") == "1"
    assert page.evaluate("nearBottom()"), "лента держится конца"

    # Следующий ход продолжает тот же список по номеру шага.
    page.evaluate("changeComposerTarget('claude')")
    send("Продолжай")
    wait("document.querySelectorAll('#feed .agent-plan').length===2&&!rooms.get(activeId).busy.length")
    assert kept.last.locator(".plan-count").inner_text() == "3 из 3"

    # Все дизайны, оба вида: текст не вылезает, значки разные.
    page.evaluate("room=>applyEvent({type:'agent_status',room_id:room,agent:'claude',busy:true})", page.evaluate("activeId"))
    steps = [{"text": f"Шаг {i}" if i % 5 else LONG, "state": "completed" if i < 14 else "in_progress" if i == 14 else "pending"} for i in range(20)]
    page.evaluate("steps=>applyEvent({type:'agent_plan',room_id:activeId,agent:'claude',plan:{note:'Длинный план',steps}})", steps)
    for design in ("clay", "classic", "orbit", "studio", "paper", "focus", "terminal"):
        for mode in ("dark", "light"):
            page.evaluate("([d,m])=>{setDesktopPreference('colorMode',m);if(savedDesign()!==d)chooseDesign(d)}", [design, mode])
            page.wait_for_timeout(80)
            state = page.evaluate("""()=>[...document.querySelectorAll('.agent-plan')].filter(b=>b.checkVisibility()).map(b=>{
                const l=b.querySelector('.plan-steps'),box=l.getBoundingClientRect(),now=b.querySelector('[data-state=in_progress]')?.getBoundingClientRect();
                return [b.scrollWidth<=b.clientWidth+1,l.clientHeight<=140||!b.closest('.turn-card'),!now||now.top>=box.top-1&&now.bottom<=box.bottom+1]})""")
            assert len(state) == 3 and all(all(row) for row in state), (design, mode, state)
    page.screenshot(path=str(out / "plan-long.png"), animations="disabled")
    assert not errors, errors
    print("PASS agent plan", flush=True)


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
