"""API keys and Stop in an isolated WebView2. No provider requests."""
import json
import os
import struct
import time
import urllib.error
import urllib.request
import zlib
import browser_smoke
from claude_fixture import INPUT

# Запускает «сборку» отдельным процессом и молчит, как настоящий CLI с долгой командой.
CLI = r'''
use std::{env,fs,process::{Command,Stdio},thread::sleep,time::Duration};
fn main(){
    let args:Vec<_>=env::args().skip(1).collect();
    if args.first().is_some_and(|a|a=="tick") {
        for n in 0..600 {fs::write("ticks.txt",n.to_string()).unwrap();sleep(Duration::from_millis(100));}
        return;
    }
    if !args.iter().any(|a|a=="-p") {println!("claude-fixture");return;}
    if !asks().any(|ask|matches!(ask,Ask::Turn(_))) {return;}
    println!("{}",r#"{"type":"system","subtype":"init","session_id":"s"}"#);
    println!("{}",r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t","name":"Bash","input":{"command":"build"}}]}}"#);
    #[allow(clippy::zombie_processes)]
    Command::new(env::current_exe().unwrap()).arg("tick")
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    sleep(Duration::from_secs(60));
}
''' + INPUT
folders = []


def png():
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(b"\0\xff\0\0")) + chunk(b"IEND", b""))


def check(page, folder, url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(15000)

    def wait(expr):
        for _ in range(80):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(100)
        raise AssertionError((expr, errors))

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    api, keys = page.evaluate("[apiBase, apiKeys]")
    assert len(keys["api"]) == len(keys["files"]) == 64 and keys["api"] != keys["files"]

    def call(path, method="GET", body=None, headers=None):
        request = urllib.request.Request(api + path, method=method, headers=headers or {},
                                         data=None if body is None else json.dumps(body).encode())
        if body is not None:
            request.add_header("Content-Type", "application/json")
        try:
            with urllib.request.urlopen(request, timeout=5) as reply:
                return reply.status, reply.read()
        except urllib.error.HTTPError as error:
            return error.code, error.read()

    page.evaluate("folder=>createQuickChat(folder)", str(folder))
    wait("!!activeId")
    room = page.evaluate("activeId")
    agent = f"/api/rooms/{room}/agents/claude"
    settings = {"model": "", "effort": "", "permission": "full"}
    before = page.evaluate("async id=>JSON.stringify((await request('/api/rooms')).find(r=>r.id===id).agents)", room)
    assert call("/api/rooms")[0] == 401
    assert call(agent, "PUT", settings)[0] == 401
    assert call("/api/rooms", headers={"X-Mecode-Token": keys["files"]})[0] == 401
    after = page.evaluate("async id=>JSON.stringify((await request('/api/rooms')).find(r=>r.id===id).agents)", room)
    assert before == after, "другая программа не должна менять права агента"
    assert call("/api/rooms", headers={"X-Mecode-Token": keys["api"]})[0] == 200
    assert call("/plugin-sandbox.html")[0] == 200
    print("PASS API without the key is closed, the window is connected", flush=True)

    (folder / "pic.png").write_bytes(png())
    (folder / "page.html").write_text("<h1>Страница</h1>", encoding="utf8")
    page.evaluate("openInViewer('pic.png')")
    wait("document.querySelector('img.viewer-image')?.naturalWidth === 1")
    page.evaluate("openInViewer('page.html')")
    page.frame_locator(".viewer-frame").locator("h1").wait_for()
    page.evaluate("url=>openInViewer(url)", url + "/")
    page.frame_locator(".viewer-frame").locator("#buy").wait_for()
    for frame in page.frames[1:]:
        assert frame.evaluate("window.MECODE_KEYS") is None, frame.url
    assert page.evaluate("window.MECODE_KEYS.api") == keys["api"]
    uploaded = page.evaluate("uploadCopy(activeId, new File(['x'],'note.txt'), {}, crypto.randomUUID())")
    assert uploaded["id"]
    print("PASS images, pages and uploads work, frames do not see the keys", flush=True)

    ticks = folder / "ticks.txt"
    page.locator("#draft").fill("@claude собери проект")
    page.locator("#draft").press("Enter")
    for _ in range(100):
        if ticks.exists():
            break
        page.wait_for_timeout(100)
    first = ticks.read_text()
    page.wait_for_timeout(400)
    assert ticks.read_text() != first, "фоновая команда должна работать до «Стоп»"
    page.locator("#stop").click()
    wait("async()=>(await request('/api/rooms')).every(r=>!r.busy.length)")
    time.sleep(.5)
    stopped = ticks.read_text()
    time.sleep(1)
    assert ticks.read_text() == stopped, "команда агента пережила «Стоп»"
    print("PASS Stop ends the command started by the agent", flush=True)

    # Mecode закроют посреди следующего хода: проверка продолжается после `run`.
    page.locator("#draft").fill("@claude собери ещё раз")
    page.locator("#draft").press("Enter")
    for _ in range(100):
        if ticks.read_text() != stopped:
            break
        page.wait_for_timeout(100)
    assert ticks.read_text() != stopped
    folders.append(folder)
    assert not errors, errors


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
    # Живой процесс держал бы папку проекта: она его рабочая папка.
    assert not folders[0].exists(), "команда агента пережила закрытие Mecode"
    print("PASS closing Mecode ends the running command", flush=True)
