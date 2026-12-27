"""Windows E2E for model profiles. Uses a loopback fixture only, no real provider or key."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import secrets
import threading
import browser_smoke

calls = []
demo_token = secrets.token_hex(16)


class Chat(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def send(self, data, status=200):
        raw = json.dumps(data).encode()
        self.send_response(status)
        self.send_header("Content-Type","application/json")
        self.send_header("Content-Length",str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def do_GET(self):
        calls.append((self.path, self.headers.get("Authorization"), None))
        if self.path == "/redirect/models":
            self.send_response(302)
            self.send_header("Location","/secret/models")
            self.end_headers()
        elif self.path == "/reject/models":
            self.send({"error":demo_token},401)
        elif self.path == "/v1/models":
            self.send({"data":[{"id":"Qwen Local"},{"id":"provider/demo:free"},{"id":"Qwen Local"}]})
        else:
            self.send({},404)

    def do_POST(self):
        payload=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        calls.append((self.path,self.headers.get("Authorization"),payload))
        if self.path != "/v1/chat/completions" or payload["model"] not in ("Qwen Local","provider/demo:free"):
            return self.send({},404)
        text=payload["messages"][-1]["content"]
        if "Reply with OK only" in text:
            answer="OK"
        elif "PHASE_B" in text:
            answer="COMPLETE" if "PHASE_A_OK" in text else "NO_HANDOFF"
        elif "PHASE_A" in text:
            answer="PHASE_A_OK"
        elif "SECOND" in text:
            answer="HAS_CONTEXT" if "FIRST_ANSWER" in text and "TEST_FIRST" in text else "NO_CONTEXT"
        else:
            answer="FIRST_ANSWER"
        self.send({"choices":[{"message":{"role":"assistant","content":answer},"finish_reason":"stop"}],
                   "usage":{"prompt_tokens":50,"completion_tokens":9,"prompt_tokens_details":{"cached_tokens":30}}})


def check(page, folder, _url):
    root=f"http://127.0.0.1:{server.server_port}"
    def wait(expr):
        for _ in range(220):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(200)
        raise AssertionError(expr)

    page.set_default_timeout(45000)
    errors=[]
    page.on("pageerror",lambda e: errors.append(str(e)[:200]))
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected!=='undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    room=page.evaluate("folder=>createQuickChat(folder)",str(folder))
    assert room
    for route,status in [("/redirect","302"),("/reject","401")]:
        result=page.evaluate("""async x=>{try{await settingInvoke('chat_catalog',{id:null,baseUrl:x[0],key:x[1]});return '';}
            catch(e){return String(e)}}""",[root+route,demo_token])
        assert status in result and demo_token not in result
    assert len(calls)==2 and all(c[1]=="Bearer "+demo_token for c in calls)
    print("PASS error privacy, explicit bearer and redirect rejection",flush=True)
    page.evaluate("openSettings('connections')")
    pane=page.locator("[data-pane='connections']")
    pane.get_by_text("llama.cpp",exact=True).click()
    assert pane.get_by_label("Базовый URL").input_value().endswith(":8080/v1")
    pane.get_by_label("Базовый URL").fill(root+"/v1")
    pane.get_by_label("Формат API").select_option("openai")  # по незнакомому адресу формат не определяется
    pane.get_by_text("Загрузить модели",exact=True).click()
    pane.get_by_text("Qwen Local",exact=True).first.wait_for()
    assert pane.locator(".cx-catalog button").count()==2
    pane.get_by_text("Проверить модель",exact=True).click()
    page.locator(".chat-confirm .send").click()
    pane.get_by_text("Модель ответила",exact=False).wait_for()
    page.locator("#settings-dialog").screenshot(path="target/connections096.png")
    pane.locator(".cx-generation summary").click()
    pane.locator(".cx-generation input[type=checkbox]").check()
    pane.get_by_label("Температура").fill("0.45")
    pane.get_by_label("Лимит токенов ответа").fill("128")
    pane.get_by_text("Сохранить профиль",exact=True).click()
    pane.get_by_text("Отключить",exact=True).click()
    pane.get_by_text("Включить",exact=True).click()
    pane.get_by_text("Отключить",exact=True).wait_for()
    profile=page.evaluate("async()=>{await loadAcpProfiles();return [...providerInfo.values()].find(x=>x.chat_api)}")
    assert profile["enabled"] and profile["capabilities"]["permissions"]==["read","edits","auto","full"]
    pid=profile["id"]
    assert page.evaluate("""async ([id,baseUrl])=>{try{await settingInvoke('chat_catalog',{id,baseUrl,key:null});return false}
        catch(e){return String(e).includes("другого адреса")}}""",[pid,root+"/wrong"])
    # Проверка модели шлёт два запроса: обычный ответ и вызов инструмента.
    assert len(calls)==5 and all(c[2]["model"]=="Qwen Local" for c in calls[-2:]),calls
    print("PASS catalog, probe, profile toggle, address binding and text-only access",flush=True)
    saved=page.evaluate("async id=>(await request('/api/settings')).acp_profiles.entries[id].chat_api",pid)
    assert saved["generation"]=={"max_tokens":128,"temperature_percent":45,"top_p_percent":95}
    temporary={"generation":saved["generation"],"id":pid,"base_url":root+"/v1","name":"llama.cpp","alias":"llama",
               "models":["Qwen Local","provider/demo:free"],"key":demo_token}
    page.evaluate("connection=>settingInvoke('chat_save',{connection})",temporary)
    try:
        assert demo_token not in (folder.parent/"profile"/"preferences.json").read_text(encoding="utf8")
        await_catalog="args=>settingInvoke('chat_catalog',args)"
        page.evaluate(await_catalog,{"id":pid,"baseUrl":root+"/v1","key":None})
        assert calls[-1][1]=="Bearer "+demo_token
    finally:
        temporary.update(key=None,remove_key=True)
        page.evaluate("connection=>settingInvoke('chat_save',{connection})",temporary)
    page.evaluate(await_catalog,{"id":pid,"baseUrl":root+"/v1","key":None})
    assert calls[-1][1] is None
    print("PASS isolated Windows credential round trip, no secret in profile",flush=True)
    page.evaluate("document.getElementById('settings-dialog').close()")
    page.evaluate("id=>changeComposerTarget(id)",pid)
    page.locator("#model-toggle").click()
    page.locator(".model-option[data-model='provider/demo:free']").click()
    wait("rooms.get(activeId).agents[composerAgent]?.model==='provider/demo:free'")
    page.evaluate("closeComposerPopover()")
    for query,answer in [("TEST_FIRST","FIRST_ANSWER"),("SECOND","HAS_CONTEXT")]:
        page.locator("#draft").fill(query)
        page.locator("#send").click()
        wait("!rooms.get(activeId).busy.length && document.querySelector('#feed').innerText.includes('"+answer+"')")
    assert calls[-1][2]["model"]=="provider/demo:free"
    assert calls[-1][2]["max_tokens"]==128 and calls[-1][2]["temperature"]==.45 and calls[-1][2]["top_p"]==.95
    print("PASS saved sampling options delivered to Chat Completions")
    log=folder.parent/"profile"/"tokens.jsonl"
    entries=[json.loads(line) for line in log.read_text(encoding="utf8").splitlines()]
    assert len(entries)==2 and all(t["profile"]==pid and t["exact"] and t["input_tokens"]==20
        and t["cache_read_tokens"]==30 and t["output_tokens"]==9 for t in entries)
    print("PASS model selector, conversation context and token accounting",flush=True)
    page.locator("#draft").fill("Проверь передачу данных")
    page.locator("#chat-mode").click()
    page.locator('#chat-mode-menu [data-mode="autopilot"]').click()
    board=page.locator("#team-dialog")
    board.get_by_label("Агент автопилота").select_option(pid)
    board.get_by_label("Шаги автопилота").fill("PHASE_A\nPHASE_B")
    board.get_by_label("Изолировать в Git Worktree").uncheck()
    board.get_by_text("Согласовать план",exact=True).click()
    page.locator(".chat-confirm .send").click()
    board.locator(".team-done").nth(1).wait_for()
    state=page.evaluate("async()=> (await settingInvoke('list_workflow_runs'))[0]")
    assert state["team"]["tasks"][1]["result"]["answer"]=="COMPLETE"
    board.get_by_role("button",name="Закрыть").click()
    result=page.evaluate("""async id=>settingInvoke('start_team',{roomId:activeId,team:{goal:'Review',
       tasks:[{target:id,role:'Review',instruction:'PHASE_A'},{target:id,role:'Report',instruction:'PHASE_B'}]}})""",pid)
    for _ in range(160):
        run=page.evaluate("async id=>(await settingInvoke('list_workflow_runs')).find(r=>r.id===id)",result["id"])
        if run["status"] in ["completed","failed","paused"]:
            break
        page.wait_for_timeout(250)
    assert run["status"]=="completed" and run["team"]["tasks"][1]["result"]["answer"]=="COMPLETE",run.get("error")
    assert all(c[1] is None for c in calls[2:] if c[2] is not None)
    assert not errors,errors
    print("PASS team and autopilot handoff, no implicit credentials",flush=True)


if __name__=="__main__":
    with ThreadingHTTPServer(("127.0.0.1",0),Chat) as server:
        threading.Thread(target=server.serve_forever,daemon=True).start()
        browser_smoke.check=check
        try:
            browser_smoke.run()
        finally:
            server.shutdown()
