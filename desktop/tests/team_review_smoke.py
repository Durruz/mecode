"""Windows QA: three local ACP fixtures, real Tauri UI, temporary Git project.

Run from the repository root after building the release executable:
    python desktop/tests/team_review_smoke.py
"""
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time
import uuid

from playwright.sync_api import sync_playwright


FIXTURE = r'''
import json, sys, time
from pathlib import Path
root = Path(__file__).parent
who = sys.argv[1]
def send(**msg):
    print(json.dumps(dict(jsonrpc="2.0", **msg)), flush=True)
for raw in sys.stdin:
    rpc = json.loads(raw)
    m, i = rpc.get("method"), rpc.get("id")
    if m == "initialize":
        send(id=i, result=dict(protocolVersion=1, agentCapabilities={}))
    elif m == "session/new":
        send(id=i, result=dict(sessionId=who))
    elif m == "session/prompt":
        text = rpc["params"]["prompt"][0]["text"]
        if who == "lead" and "MECODE_REVIEW: PASS" in text:
            assert Path("one.txt").exists() and Path("two.txt").exists()
            assert "diff --git a/one.txt" in text and "diff --git a/two.txt" in text
            assert "done-one" in text and "done-two" in text
            ok = Path("one.txt").read_text().strip() == "fixed"
            answer = "MECODE_REVIEW: PASS\nBoth files checked." if ok else "MECODE_REVIEW: CHANGES\nFix one.txt."
        elif who == "lead":
            answer = json.dumps([dict(step=2, instruction="write-one", files=["one.txt"]),
                                 dict(step=3, instruction="write-two", files=["two.txt"])])
        elif "fix-one" in text:
            Path("one.txt").write_text("fixed\n")
            answer = "corrected"
        else:
            assert who in ("one","two") and ("write-"+who) in text
            Path(who+".txt").write_text(who+"\n")
            (root/(who+".started")).touch()
            deadline=time.monotonic()+120
            while not (root/"release").exists():
                assert time.monotonic()<deadline
                time.sleep(.1)
            answer = "done-"+who
        send(method="session/update", params=dict(sessionId=who,update=dict(
            sessionUpdate="agent_message_chunk", content=dict(type="text",text=answer))))
        send(id=i, result=dict(stopReason="end_turn"))
'''


def prepare(root):
    repo, profile = root/"Проект", root/"profile"
    repo.mkdir()
    profile.mkdir()
    (root/"agent.py").write_text(FIXTURE, encoding="utf8")
    def git(*args):
        subprocess.run(["git", "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgSign=false",
                        "-c", "user.name=QA", "-c", "user.email=qa@localhost", *args],
                       cwd=repo, check=True, capture_output=True)
    git("init", "-q")
    git("commit", "--allow-empty", "-qm", "base")
    ids = {who: "acp-"+str(uuid.uuid4()) for who in ("lead", "one", "two")}
    entries = {aid: dict(name=who, alias=who, launch=dict(bin=sys.executable,
               args=["-I", "-X", "utf8", str(root/"agent.py"), who])) for who, aid in ids.items()}
    prefs = dict(custom_instructions="", max_agent_hops=0, max_concurrent_agents=4,
                 default_target=ids["lead"], disabled_agents=["claude"],
                 agent_defaults=dict(claude={}, codex={}, acp=dict(permission="edits")),
                 acp_profiles=dict(version=1, entries=entries, removed_names={}))
    (profile/"preferences.json").write_text(json.dumps(prefs), encoding="utf8")
    return repo, profile, ids


def check(page, repo, ids):
    page.set_default_timeout(120000)
    # Политика окна запрещает eval, на котором держится wait_for_function.
    def wait(expression, arg=None):
        for _ in range(300):
            result = page.evaluate(expression, arg)
            if result:
                return result
            page.wait_for_timeout(400)
        raise AssertionError(expression)
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    assert page.evaluate("folder=>createQuickChat(folder)", str(repo))
    page.evaluate("()=>openTeam(rooms.get(activeId))")
    dialog = page.locator("#team-dialog")
    def click(label):
        dialog.get_by_role("button", name=label, exact=True).click()
    def confirm():
        page.locator("dialog.chat-confirm button.send").click()
    def wait_status(status):
        return wait("""async status=>{
            const r=(await settingInvoke('list_workflow_runs'))[0];
            return r && r.status===status && r;
        }""", status)

    dialog.get_by_label("Общая цель", exact=True).fill("QA: write both files and verify")
    click("Собрать команду")
    for label, who in [("Руководитель","lead"),("Агент 2","one"),("Агент 3","two"),("Ревьюер","lead")]:
        dialog.get_by_label(label, exact=True).select_option(ids[who])
    for n in (2,3):
        card = dialog.locator("article").nth(n-1)
        card.locator("summary").click()
        card.locator(".team-files").fill("same.txt")
    dialog.locator(".team-warning").filter(has_text="same.txt").wait_for()
    for box in dialog.locator(".team-files").all():
        box.fill("")
    dialog.get_by_label("Ходы", exact=True).fill("3")
    dialog.locator(".team-warning").filter(has_text="по лимиту").wait_for()
    click("Проверить и запустить")
    confirm()
    plan=wait_status("paused")
    assert plan["completed_steps"] == 1 and plan["team"]["turns"] == 1, (plan["completed_steps"], plan["team"]["turns"], plan.get("error"), plan["team"]["log"][-5:])
    assert [t["settings"]["permission"] for t in plan["team"]["tasks"]] == ["read","edits","edits","read"], plan["team"]["tasks"]
    assert [t["files"] for t in plan["team"]["tasks"][1:3]] == [["one.txt"],["two.txt"]]
    click("Продолжить")
    confirm()
    for name in ("one","two"):
        dialog.locator(".team-live code").filter(has_text=name+".txt").wait_for()
        assert (repo.parent/(name+".started")).exists()
    assert not (repo/"one.txt").exists()
    print("PASS assignments, overlap warning, parallel execution, live Git files", flush=True)
    (repo.parent/"release").touch()
    stopped=wait_status("paused")
    assert stopped["completed_steps"] == 3 and stopped["team"]["turns"] == 3
    dialog.get_by_text("Достигнут лимит команды.", exact=False).first.wait_for()
    click("Лимиты")
    dialog.get_by_label("Ходы",exact=True).fill("6")
    click("Сохранить")
    click("Продолжить")
    confirm()
    rejected=wait_status("failed")
    assert "CHANGES" in rejected["team"]["tasks"][-1]["result"]["answer"], rejected["error"]
    assert not (repo/"two.txt").exists()
    dialog.locator(".team-blocked").filter(has_text="Есть замечания").wait_for()
    click("Просмотреть изменения")
    assert not dialog.get_by_text("Применить к проекту").count()
    click("Назад")
    click("Перед ревью")
    dialog.get_by_label("Роль 4",exact=True).fill("Исправление")
    dialog.get_by_label("Задание 4",exact=True).fill("fix-one")
    dialog.get_by_label("Агент 4",exact=True).select_option(ids["one"])
    click("Сохранить")
    click("Продолжить")
    confirm()
    final=wait_status("completed")
    assert final["team"]["turns"]==6 and final["completed_steps"]==5
    assert "PASS" in final["team"]["tasks"][-1]["result"]["answer"]
    dialog.get_by_text("Ревью пройдено",exact=True).wait_for()
    assert not (repo/"one.txt").exists()
    click("Просмотреть изменения")
    click("Применить к проекту")
    confirm()
    dialog.get_by_text("Перенесено · просмотр",exact=True).wait_for()
    assert (repo/"one.txt").read_text().strip()=="fixed"
    assert (repo/"two.txt").read_text().strip()=="two"
    print("PASS budget, rejection, correction, second review, explicit apply",flush=True)


def run():
    with tempfile.TemporaryDirectory(prefix="mecode-team-qa-",ignore_cleanup_errors=True) as tmp:
        repo, profile, ids=prepare(Path(tmp))
        with socket.socket() as sock:
            sock.bind(("127.0.0.1",0))
            port=sock.getsockname()[1]
        env=dict(os.environ,MECODE_WEBVIEW2_ARGS=f"--remote-debugging-port={port} --remote-debugging-address=127.0.0.1 --lang=ru --disable-background-timer-throttling --disable-renderer-backgrounding")
        for key in ("OPENAI_API_KEY","ANTHROPIC_API_KEY","MECODE_FREEHAND_API_KEY"):
            env.pop(key,None)
        app=subprocess.Popen([str(Path(os.environ.get("MECODE_TEST_EXE","desktop/target/release/mecode.exe")).resolve()),"--data-dir",str(profile)],env=env)
        try:
            with sync_playwright() as pw:
                for _ in range(90):
                    try:
                        browser=pw.chromium.connect_over_cdp(f"http://127.0.0.1:{port}",timeout=2500)
                        break
                    except Exception:
                        if app.poll() is not None:
                            raise RuntimeError("Mecode exited")
                        time.sleep(.5)
                else:
                    raise RuntimeError("WebView2 unavailable")
                context=browser.contexts[0]
                page=context.pages[0] if context.pages else context.wait_for_event("page")
                page.on("pageerror",lambda e: print("UI error",str(e)[:250],flush=True))
                try:
                    check(page,repo,ids)
                except Exception:
                    print(page.locator("#team-dialog").all_inner_texts(),flush=True)
                    for path in (profile/"workflow-runs").glob("*.json"):
                        data=json.loads(path.read_text(encoding="utf8"))
                        print(data["status"],data.get("error"),data["team"]["log"][-5:],flush=True)
                    raise
                finally:
                    browser.close()
        finally:
            if app.poll() is None: app.terminate()
            app.wait(timeout=20)


if __name__=="__main__":
    run()
