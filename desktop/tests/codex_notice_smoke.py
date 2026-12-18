"""Exercise the Codex JSONL path with a local stand-in, without credentials or network."""
import browser_smoke

FIXTURE=r'''
import json,sys
assert "--fixture" in sys.argv
prompt=sys.stdin.buffer.read()
def emit(kind,**extra):
    print(json.dumps(dict(type=kind,**extra)),flush=True)
notice="Codex is ignoring 1 unrecognized configuration setting. Check for typos or deprecated settings.\n  user (config.toml): `computer_use.windows.always_allowed_app_ids` is ignored."
emit("error",message=notice)
emit("item.completed",item={"type":"error","message":notice})
if b"FAIL_NOW" in prompt:
    emit("turn.failed",error={"message":"401 Unauthorized"})
else:
    emit("item.completed",item={"type":"agent_message","text":"TEST_REPLY"})
    emit("turn.completed",usage={})
'''


def check(page,folder,_url):
    page.set_default_timeout(12000)
    page.locator("#chat-mode").wait_for(state="attached")
    for _ in range(120):
        if page.evaluate("typeof connected!=='undefined' && connected"):
            break
        page.wait_for_timeout(200)
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    assert page.evaluate("folder=>createQuickChat(folder)",str(folder))
    page.evaluate("changeComposerTarget('codex')")
    def submit(text):
        page.locator("#draft").fill(text)
        page.locator("#send").click()
    feed=page.locator("#feed")
    warnings=feed.locator(".message.codex .reply-steps .activity-details").filter(has_text="always_allowed_app_ids")
    for n in range(2):
        submit("CHECK_"+str(n))
        feed.get_by_text("TEST_REPLY",exact=True).nth(n).wait_for()
        assert warnings.count()==1
        assert feed.locator(".message.error").count()==0
    page.screenshot(path="target/codex-notice-fix.png")
    print("PASS one collapsed diagnostic across two turns, real answer remains visible")
    room=page.evaluate("activeId")
    result=page.evaluate("""()=>settingInvoke('start_team',{roomId:activeId,team:{goal:'Review',
       tasks:[{target:'codex',role:'Review',instruction:'PHASE_A'},
              {target:'codex',role:'Report',instruction:'PHASE_B'}]}})""")
    for _ in range(120):
        run=page.evaluate("async id=>(await settingInvoke('list_workflow_runs')).find(r=>r.id===id)",result["id"])
        if run["status"] in ["completed","failed","paused"]:
            break
        page.wait_for_timeout(200)
    assert run["status"]=="completed" and run["team"]["tasks"][1]["result"]["answer"]=="TEST_REPLY",run.get("error")
    print("PASS configuration notice does not fail team steps")
    assert page.evaluate("activeId")==room
    submit("FAIL_NOW")
    feed.locator(".message.codex.error").filter(has_text="401 Unauthorized").wait_for()
    assert warnings.count()==1
    print("PASS real provider failure still appears")


if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run(codex_fixture=FIXTURE)
