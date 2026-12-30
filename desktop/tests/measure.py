"""Замер окна на большом профиле: запуск, память, длинный чат, доска, набор текста. Около минуты, без сети и агентов.

python desktop/tests/separate_desktop.py desktop/tests/measure.py [папка для числа]

Профиль подставной: 300 чатов, один на 6000 сообщений, на доске 24 окна. Число печатается одной строкой JSON:
так удобно сравнивать сборки до и после правки. Программу берёт из MECODE_TEST_EXE или desktop/target/release/mecode.exe.
"""
from datetime import datetime, timedelta, timezone
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
EXE = os.environ.get("MECODE_TEST_EXE") or str(ROOT / "desktop/target/release/mecode.exe")
CHATS, LONG, SEATED = 300, 6000, 24
START = datetime(2026, 11, 1, tzinfo=timezone.utc)
ANSWER = "Готово. Поправил `total` в **cart.js** и проверил запуском.\n\n```js\nexport const total = list => list.reduce((sum, item) => sum + item.price, 0);\n```\n\n- пустой список даёт ноль\n- скидка считается после суммы\n"


def profile(data, folder):
    rooms = []
    for n in range(CHATS):
        ident = f"{n:012x}"
        home = data / "rooms" / ident
        home.mkdir(parents=True)
        count = LONG if n == CHATS - 1 else 20 + n * 7 % 90
        created = START + timedelta(hours=n)
        settings = {"model": "", "effort": "", "permission": "edits", "fast": False}
        room = {"id": ident, "title": f"Чат {n}", "workspace": str(folder), "created": created.isoformat(), "default_target": "claude",
                "agents": {"claude": settings, "codex": settings, "acp": settings}}
        (home / "room.json").write_text(json.dumps(room, ensure_ascii=False), encoding="utf8")
        with (home / "messages.jsonl").open("w", encoding="utf8", newline="\n") as out:
            for seq in range(1, count + 1):
                kind = seq % 6
                author, sort, text = ("user", "chat", f"Поправь корзину, шаг {seq}") if kind == 1 else ("claude", "chat", ANSWER) if kind == 0 else ("claude", "activity", f"Edit: src/part{seq % 40}.js\n+{seq % 30} −{seq % 7}")
                out.write(json.dumps({"seq": seq, "author": author, "kind": sort, "text": text, "ts": (created + timedelta(seconds=seq * 5)).isoformat()}, ensure_ascii=False) + "\n")
        rooms.append(ident)
    nodes = [{"id": f"n{i}", "kind": "chat", "room": rooms[-2 - i], "x": i % 6 * 500, "y": i // 6 * 680, "w": 440, "h": 600} for i in range(SEATED)]
    wires = [{"from": f"n{i}", "to": f"n{i + 1}", "wait": False} for i in range(SEATED - 1)]
    (data / "canvas.json").write_text(json.dumps({"version": 1, "revision": 1, "boards": [{"id": "main", "nodes": nodes, "wires": wires}]}), encoding="utf8")
    (data / "config.json").write_text(json.dumps({name: {"bin": "disabled-test"} for name in ("claude", "codex")}))
    return rooms


def memory(root):
    """Память программы и всех её дочерних процессов, МБ."""
    out = subprocess.run(["powershell", "-NoProfile", "-Command", "Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name,WorkingSetSize | ConvertTo-Json -Compress"], capture_output=True, text=True).stdout
    rows, family = json.loads(out), {root}
    for _ in range(6):
        family |= {row["ProcessId"] for row in rows if row["ParentProcessId"] in family}
    own = [row for row in rows if row["ProcessId"] in family]
    return round(sum(row["WorkingSetSize"] for row in own) / 1048576), round(sum(row["WorkingSetSize"] for row in own if row["ProcessId"] == root) / 1048576)


def stop(program):
    """Закрывает программу вместе с её WebView2. Пока он держит профиль, следующий запуск ждал бы его секунды."""
    subprocess.run(["taskkill", "/F", "/T", "/PID", str(program.pid)], capture_output=True)
    program.wait()
    time.sleep(1.5)


FRAMES = """async move=>{const gaps=[];let last=performance.now();const until=last+2000;let i=0;
  while(performance.now()<until){move(i++);await new Promise(requestAnimationFrame);const now=performance.now();gaps.push(now-last);last=now}
  gaps.sort((a,b)=>a-b);return {fps:Math.round(gaps.length/2),p95:Math.round(gaps[Math.floor(gaps.length*.95)]),worst:Math.round(gaps.at(-1))}}"""


def main():
    result = {}
    with tempfile.TemporaryDirectory(prefix="mecode-measure-", ignore_cleanup_errors=True) as tmp:
        folder, data = Path(tmp) / "shop", Path(tmp) / "profile"
        folder.mkdir()
        data.mkdir()
        rooms = profile(data, folder)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        env = {**os.environ, "MECODE_WEBVIEW2_ARGS": f"--remote-debugging-port={port} --remote-debugging-address=127.0.0.1 --lang=ru"}
        # Первый запуск создаёт профиль WebView2 и меряет не Mecode, а его: считаем второй.
        for attempt in range(2):
            began = time.monotonic()
            program = subprocess.Popen([EXE, "--data-dir", str(data)], env=env)
            with sync_playwright() as play:
                while True:
                    try:
                        browser = play.chromium.connect_over_cdp(f"http://127.0.0.1:{port}", timeout=1500)
                        page = browser.contexts[0].pages[0]
                        page.wait_for_function("typeof connected!=='undefined' && connected && rooms.size>=" + str(CHATS), timeout=60000, polling=20)
                        break
                    except Exception:
                        if program.poll() is not None or time.monotonic() - began > 90:
                            raise
                        time.sleep(.03)
                result["start_ms"] = round((time.monotonic() - began) * 1000)
                if attempt == 0:
                    stop(program)
                    continue
                page.evaluate("()=>{document.querySelector('#setup-wizard')?.close();settingsPreferences.animations='off'}")
                page.set_viewport_size({"width": 1440, "height": 900})
                time.sleep(2)
                result["memory_mb"], result["core_mb"] = memory(program.pid)
                timed = lambda code, *args: round(page.evaluate("async arg=>{const t=performance.now();await (" + code + ")(arg);await new Promise(requestAnimationFrame);await new Promise(requestAnimationFrame);return performance.now()-t}", *args))
                open_chat = "async id=>{selectRoom(id);while(historySync||!document.querySelector('#feed .message'))await new Promise(r=>setTimeout(r,4))}"
                result["short_chat_ms"] = timed(open_chat, rooms[5])
                result["long_chat_ms"] = timed(open_chat, rooms[-1])
                result["long_chat_nodes"] = page.evaluate("document.querySelectorAll('#feed *').length")
                result["scroll"] = page.evaluate("async()=>{const view=feedScroll;return (" + FRAMES + ")(i=>{view.scrollTop=Math.max(0,view.scrollHeight-900-i*60)})}")
                result["typing_ms"] = page.evaluate("""()=>{const t=performance.now();for(let i=0;i<60;i++){draft.value+='текст ';draft.dispatchEvent(new Event('input',{bubbles:true}));void draft.offsetHeight}return Math.round((performance.now()-t)/6)/10}""")
                result["sidebar_ms"] = page.evaluate("()=>{const t=performance.now();for(let i=0;i<10;i++){renderRooms();void document.body.offsetHeight}return Math.round((performance.now()-t)/10)}")
                result["event_ms"] = page.evaluate("""()=>{const room=rooms.get(activeId),t=performance.now();for(let i=0;i<50;i++){applyEvent({type:'room_updated',room:{...room}});void document.body.offsetHeight}return Math.round((performance.now()-t)/5)/10}""")
                result["stream_ms"] = page.evaluate("""async()=>{const id=activeId;applyEvent({type:'agent_status',room_id:id,agent:'claude',busy:true});let text='',spent=0;
                    for(let i=0;i<60;i++){text+='Строка ответа с **разметкой** и `кодом`.\\n';const t=performance.now();applyEvent({type:'delta',room_id:id,agent:'claude',text});await new Promise(requestAnimationFrame);void document.body.offsetHeight;spent+=performance.now()-t}
                    applyEvent({type:'agent_status',room_id:id,agent:'claude',busy:false});return Math.round(spent/60)}""")
                result["board_ms"] = timed("async()=>{mecodeViews.show('canvas');while(document.querySelectorAll('.canvas-window').length<" + str(SEATED) + ")await new Promise(r=>setTimeout(r,4))}")
                page.wait_for_timeout(1200)
                page.evaluate("()=>{document.querySelector('.canvas-guide')?.close();document.querySelector('.canvas-bar button[aria-label=\"Показать все окна\"]').click()}")
                page.wait_for_timeout(700)
                box = "document.querySelector('#canvas-view')"
                wheel = lambda extra: page.evaluate("async()=>{const view=" + box + ";return (" + FRAMES + ")(i=>view.dispatchEvent(new WheelEvent('wheel',{bubbles:true,cancelable:true,clientX:700,clientY:450," + extra + "})))}")
                result["board_zoom"] = wheel("ctrlKey:true,deltaY:i%80<40?-9:9")
                result["board_pan"] = wheel("deltaX:i%80<40?14:-14,deltaY:3.5")
                result["memory_after_mb"], result["core_after_mb"] = memory(program.pid)
                stop(program)
    print(json.dumps(result, ensure_ascii=False), flush=True)
    if len(sys.argv) > 1:
        Path(sys.argv[1]).write_text(json.dumps(result, ensure_ascii=False, indent=1), encoding="utf8")


if __name__ == "__main__":
    main()
