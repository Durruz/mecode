"""Test the local JSONL -> Hub -> Tauri -> inspector path with an isolated profile."""
import browser_smoke

FIXTURE = r'''
import json, os, sys, time, subprocess
assert "--fixture" in sys.argv
sys.stdin.buffer.read()
def emit(kind, **fields):
    print(json.dumps(dict(type=kind, **fields)), flush=True)
for i, script in enumerate(["print('Mecode terminal ready')", "import sys; sys.exit(7)"]):
    item = dict(type="command_execution", id=f"test{i}", command=f'python -c "{script}"')
    emit("item.started", item=item)
    while i == 0 and not os.path.exists("continue"):
        time.sleep(.05)
    proc = subprocess.run([sys.executable, "-c", script], capture_output=True, text=True)
    output = proc.stdout + proc.stderr
    if i == 1:
        output += "fixture stderr\n<em>plain text</em>\nAuthorization: Bearer private-demo"
    emit("item.completed", item=dict(item, aggregated_output=output, exit_code=proc.returncode))
emit("item.completed", item={"type":"agent_message","text":"TEST_REPLY"})
emit("turn.completed", usage={})
'''


def check(page, folder, _url):
    page.set_default_timeout(15000)
    page.locator("#chat-mode").wait_for(state="attached")
    for _ in range(120):
        if page.evaluate("typeof connected !== 'undefined' && connected"):
            break
        page.wait_for_timeout(150)
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    assert page.evaluate("folder => createQuickChat(folder)", str(folder))
    room = page.evaluate("activeId")
    page.evaluate("changeComposerTarget('codex')")
    page.locator("#draft").fill("Проверь запуск Python")
    page.locator("#send").click()
    page.locator(".turn-line").click()
    page.locator(".turn-terminal").click()
    panel = page.locator("#panel-content")
    panel.locator('.shell-entry[data-state=running]').wait_for()
    assert panel.locator(".shell-cmd").inner_text().startswith("python -c")
    assert page.evaluate("terminalSessions.size") == 0
    (folder / "continue").touch()
    page.locator("#feed").get_by_text("TEST_REPLY", exact=True).wait_for()
    panel.locator('.shell-entry[data-state=failed]').wait_for()
    assert panel.locator(".shell-entry").count() == 2
    assert panel.locator(".shell-output").first.inner_text().strip() == "Mecode terminal ready"
    assert panel.locator(".shell-status").last.inner_text() == "Код 7"
    assert "<em>plain text</em>" in panel.inner_text() and panel.locator(".shell-output em").count() == 0
    assert "private-demo" not in panel.inner_text()
    assert "fixture stderr" not in page.locator("#feed").text_content()
    assert all("fixture stderr" not in f.read_text(encoding="utf-8") for f in (folder.parent/"profile").rglob("messages.jsonl"))
    page.locator("#inspector").screenshot(path="target/agent-terminal-qa/inspector.png")
    panel.get_by_text("Мой терминал", exact=True).click()
    panel.locator(".terminal-host .xterm").wait_for()
    panel.get_by_text("Агент", exact=True).click()
    panel.locator(".shell-output").last.wait_for()
    assert page.evaluate("folder => createQuickChat(folder)", str(folder))
    assert room != page.evaluate("activeId")
    panel.locator(".shell-empty").wait_for()
    assert panel.locator(".shell-entry").count() == 0
    page.evaluate("room => selectRoom(room)", room)
    panel.locator(".shell-output").last.wait_for()
    assert panel.locator(".shell-entry").count() == 2
    print("PASS start, command output, status, no duplicate execution, redaction, chat isolation, manual tab and replay")


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(codex_fixture=FIXTURE)
