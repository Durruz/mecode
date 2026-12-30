"""One question to the stand-in Claude through the server API, the same way the window asks it."""
import json
import re
import sys
import time
import urllib.request

link = re.search(r"^Mecode: (http://127\.0\.0\.1:\d+)/#token=(\w+)", open(sys.argv[1], encoding="utf-8").read(), re.M)
address, key = link.groups()


def ask(method, path, body=None):
    request = urllib.request.Request(address + path, method=method, data=body and json.dumps(body).encode(),
                                     headers={"Content-Type": "application/json", "X-Mecode-Token": key})
    with urllib.request.urlopen(request, timeout=30) as reply:
        text = reply.read()
        return json.loads(text) if text else None


page = urllib.request.urlopen(address + "/", timeout=30).read()
assert b"mecode" in page.lower(), "the web page did not open"
room = ask("POST", "/api/rooms", {"title": "Linux", "workspace": sys.argv[2]})["id"]
ask("POST", f"/api/rooms/{room}/messages", {"text": "@claude hello"})
for _ in range(150):
    messages = ask("GET", f"/api/rooms/{room}/messages")
    messages = messages.get("messages", messages) if isinstance(messages, dict) else messages
    said = [m["text"] for m in messages if m["author"] == "claude"]
    if "Linux answers" in said:
        print("the agent answered")
        break
    errors = [m["text"] for m in messages if m["kind"] == "error"]
    assert not errors, errors
    time.sleep(0.2)
else:
    raise SystemExit(f"no answer from the agent: {[(m['author'], m['kind'], m['text'][:200]) for m in messages]}")
