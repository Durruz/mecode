"""No external providers. The local model attempts to mention every agent."""
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import browser_smoke

calls=[]


class LocalModel(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        request=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        calls.append(request["messages"][-1]["content"])
        if "NOT_READY" in calls[-1]:
            status=400
            data={"error":{"message":"This model is not ready."}}
        else:
            status=200
            data={"choices":[{"message":{"content":"Local reply @claude @codex @all"}}]}
        raw=json.dumps(data).encode()
        self.send_response(status)
        self.send_header("Content-Type","application/json")
        self.send_header("Content-Length",str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)


def check(page, folder, _url):
    page.set_default_timeout(12000)
    page.locator("#chat-mode").wait_for(state="attached")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    assert page.evaluate("folder=>createQuickChat(folder)",str(folder))
    profile=page.evaluate("""async base_url=>{
        const id=await settingInvoke('chat_save',{connection:{id:null,name:'Local',alias:'local',
          base_url,models:['qwen'],key:null,remove_key:false}});
        await loadAcpProfiles();
        await changeComposerTarget(id);
        return id;
    }""",f"http://127.0.0.1:{server.server_port}/v1")
    for text,expected in [("CHECK @claude @all","Local reply"),("NOT_READY","Локальная модель не готова")]:
        page.locator("#draft").fill(text)
        page.locator("#send").click()
        page.locator("#feed").get_by_text(expected,exact=False).first.wait_for()
        page.wait_for_timeout(500)
    assert len(calls)==2 and "CHECK @claude @all" in calls[0]
    assert page.locator("#feed .message.error").count()==1
    records=(folder.parent/"profile"/"tokens.jsonl").read_text(encoding="utf8").splitlines()
    assert [json.loads(row)["agent"] for row in records]==[profile,profile]
    page.screenshot(path="target/local-routing-fix.png")
    print("PASS local only for user and assistant mentions, single HTTP 400 diagnostic")


if __name__=="__main__":
    with ThreadingHTTPServer(("127.0.0.1",0),LocalModel) as server:
        threading.Thread(target=server.serve_forever,daemon=True).start()
        browser_smoke.check=check
        try:
            browser_smoke.run()
        finally:
            server.shutdown()
