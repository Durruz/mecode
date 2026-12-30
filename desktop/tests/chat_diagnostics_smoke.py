"""Reproduce the Codex handoff and Claude CLI error with local fixtures."""
import json
import browser_smoke

CODEX = r'''
import json, sys
from pathlib import Path
prompt = sys.stdin.buffer.read()
def message(text):
    print(json.dumps({"type":"item.completed","item":{"type":"agent_message","text":text}}))
if "Передай на проверку" in prompt.decode("utf8"):
    message("@claude Проверь файл.")
else:
    message("Добавлю краткий рассказ. @claude, сообщи, если редактируешь этот файл.")
    print(json.dumps({"type":"item.completed","item":{"type":"command_execution","command":"dir","exit_code":0}}))
    path = Path.cwd() / "Защита проекта (итоги)" / "Рассказ о проекте.txt"
    path.parent.mkdir(exist_ok=True)
    path.write_text("План выступления", encoding="utf8")
    message(f"Создал файл [Рассказ о проекте.txt]({path}). В нём есть цель, задачи и результаты работы.")
print(json.dumps({"type":"turn.completed","usage":{}}))
'''

CLAUDE = r'''
fn main() {
    if !std::env::args().any(|arg| arg == "-p") { return; }
    let error = "API Error: Request blocked before it reached Anthropic's API (HTTP 403) · the network this request came from isn't allowed";
    println!(r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"{}"}}]}}}}"#, error);
    println!(r#"{{"type":"result","is_error":true,"result":"{}"}}"#, error);
    std::process::exit(1);
}
'''


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.set_default_timeout(10000)

    def wait(expression):
        for _ in range(100):
            if page.evaluate(expression):
                return
            page.wait_for_timeout(100)
        raise AssertionError((expression, errors))

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    room = page.evaluate("folder => createQuickChat(folder)", str(folder))
    assert page.evaluate("changeComposerTarget('codex')")
    feed = page.locator("#feed")
    page.locator("#draft").fill("Сделай ещё файл с рассказом о проекте для защиты")
    page.locator("#send").click()
    link = feed.get_by_role("link", name="Рассказ о проекте.txt")
    link.wait_for()
    expected = folder / "Защита проекта (итоги)" / "Рассказ о проекте.txt"
    assert link.get_attribute("data-workspace-path") == str(expected)
    page.evaluate("""() => {
        const invoke = settingInvoke;
        settingInvoke = async (command, args) => {
            if (command === 'workspace_reveal_file') window.clickedFile = args;
            else return invoke(command, args);
        };
    }""")
    link.press("Enter")
    assert page.evaluate("window.clickedFile") == {"roomId": room, "path": str(expected)}
    wait("!rooms.get(activeId).busy.length && !rooms.get(activeId).queued.length")
    assert feed.locator(".message.claude").count() == 0
    assert not page.evaluate("rooms.get(activeId).cursors.claude")
    print("PASS intermediate mention stays in Codex, Windows link resolves")

    page.locator("#draft").fill("Передай на проверку")
    page.locator("#send").click()
    card = feed.locator(".provider-diagnostic")
    card.wait_for()
    wait("!rooms.get(activeId).busy.length && !rooms.get(activeId).queued.length")
    assert feed.locator(".message.claude").count() == 1
    assert card.locator("pre").is_hidden()
    assert "HTTP 403" in card.inner_text()
    page.screenshot(path="target/chat-diagnostics.png")
    card.locator("summary").press("Enter")
    assert "Request blocked" in card.locator("pre").inner_text()
    rows = (folder.parent / "profile" / "rooms" / room / "messages.jsonl").read_text(encoding="utf8")
    claude = [m for m in map(json.loads, rows.splitlines()) if m["author"] == "claude"]
    assert len(claude) == 1 and claude[0]["kind"] == "error"
    assert "Some(1)" not in claude[0]["text"]
    runs = (folder.parent / "profile" / "runs.jsonl").read_text(encoding="utf8")
    last = [r for r in map(json.loads, runs.splitlines()) if r["agent"] == "claude"][-1]
    assert last["status"] == "failed" and "HTTP 403" in last["error"]
    print("PASS explicit final handoff, one error in history and failed run with provider reason")

    page.evaluate("""error => {
        const rows = history.get(activeId);
        rows.set(error.seq, {...error, kind:'chat'});
        rows.set(error.seq+1, {...error, seq:error.seq+1, issue:{id:'network'}});  // разбор присылает ядро, на диске его нет
        rows.set(error.seq+2, {...error, seq:error.seq+2, text:'\u0060claude\u0060 завершился с кодом Some(1)\\n'});
        renderFeed(true);
    }""", claude[0])
    assert feed.locator(".message.claude").count() == 1
    assert feed.locator(".diagnostic-anchor").count() == 2
    for theme in ["paper", "studio", "classic", "orbit"]:
        page.evaluate("theme=>chooseDesign(theme)", theme)
        wait("document.documentElement.dataset.design === " + json.dumps(theme))
        assert card.evaluate("el => el.scrollWidth <= el.clientWidth + 1")
        assert card.is_visible()
    page.set_viewport_size({"width": 720, "height": 620})
    card.locator("summary").click()
    card.locator("pre").wait_for(state="visible")  # блок раскрывается плавно
    assert card.evaluate("el => el.scrollWidth <= el.clientWidth + 1")
    page.screenshot(path="target/chat-diagnostics-narrow.png")
    assert not errors, errors
    print("PASS legacy triple display merged, four themes, no UI errors")


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(codex_fixture=CODEX, claude_fixture=CLAUDE)
