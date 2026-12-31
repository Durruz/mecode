"""The window on Linux the way a person uses it: a chat with the stand-in Claude, the board and dictation.

WebKitWebDriver presses the buttons; it comes from the build host together with the engine. The microphone is a PulseAudio source that plays a
recording. Run inside an isolated D-Bus session and Xvfb; screenshots go to dist/window.
"""
import gzip
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parent.parent
SHOTS = ROOT / "dist/window"
# Kennedy, 1961: public domain, comes with whisper.cpp.
SPEECH = ("https://raw.githubusercontent.com/ggml-org/whisper.cpp/b5907/samples/jfk.wav",
          "59dfb9a4acb36fe2a2affc14bacbee2920ff435cb13cc314a08c13f66ba7860e")
CLAUDE = """#!/bin/sh
case " $* " in *" --version "*) echo "2.1.356 (Claude Code)"; exit 0 ;; esac
answer() {
    echo '{"type":"system","subtype":"init","session_id":"s"}'
    echo '{"type":"assistant","message":{"content":[{"type":"text","text":"Linux answers"}]}}'
    echo '{"type":"result","subtype":"success","is_error":false,"result":"Linux answers","session_id":"s"}'
}
case " $* " in
    *" --input-format "*) while IFS= read -r line; do case "$line" in *'"type":"user"'*) answer ;; esac; done ;;
    *) cat >/dev/null; answer ;;
esac
"""


class Window:
    """The few WebDriver commands this check needs."""

    def __init__(self, port, program, args):
        self.address = f"http://127.0.0.1:{port}"
        options = {"binary": str(program), "args": args}
        self.session = ""
        reply = self.send("POST", "/session", {"capabilities": {"alwaysMatch": {
            "webkitgtk:browserOptions": options, "timeouts": {"script": 240000}}}}, 120)
        self.session = "/session/" + reply["sessionId"]

    def send(self, method, path, body=None, timeout=260):
        request = urllib.request.Request(self.address + path, method=method, data=None if body is None else json.dumps(body).encode(),
                                         headers={"Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(request, timeout=timeout) as reply:
                return json.loads(reply.read())["value"]
        except urllib.error.HTTPError as error:
            raise AssertionError(f"{path}: {error.read().decode(errors='replace')[:1500]}") from None
        except TimeoutError:
            raise AssertionError(f"{path}: no answer in {timeout} s, {str(body)[:300]}") from None

    def run(self, code, *args):
        """Runs the body of an async function in the page."""
        script = ("const done=arguments[arguments.length-1],args=[...arguments].slice(0,-1);"
                  f"(async()=>{{{code}}})().then(v=>done({{ok:v??null}}),e=>done({{error:String(e?.message||e)}}));")
        reply = self.send("POST", self.session + "/execute/async", {"script": script, "args": list(args)})
        assert "error" not in reply, reply["error"]
        return reply["ok"]

    def wait(self, expression, seconds=30, every=0.25):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if value := self.run(f"return {expression}"):
                return value
            time.sleep(every)
        raise AssertionError(f"not in {seconds} s: {expression}\n" + self.run("return document.body.innerText.slice(-1500)"))

    def click(self, selector):
        """A real click: sound does not start without one."""
        found = self.send("POST", self.session + "/element", {"using": "css selector", "value": selector})
        self.send("POST", f"{self.session}/element/{next(iter(found.values()))}/click", {}, 30)

    def close(self):
        self.send("DELETE", self.session)


def picture(name):
    """The whole screen as a person sees it. The picture of the driver never comes without a graphics card."""
    time.sleep(0.6)
    subprocess.run(["import", "-window", "root", str(SHOTS / f"{name}.png")], check=False, timeout=30)


def microphone(home):
    """A sound card without hardware: what is played to `voice` is heard from the source `mic`."""
    recording = home / "speech.wav"
    with urllib.request.urlopen(SPEECH[0], timeout=60) as reply:
        recording.write_bytes(reply.read())
    assert hashlib.sha256(recording.read_bytes()).hexdigest() == SPEECH[1], "not the expected recording"
    subprocess.run(["pulseaudio", "--daemonize=yes", "--exit-idle-time=-1", "--disallow-exit=yes"], check=True)
    for module in (["module-null-sink", "sink_name=voice", "rate=48000"],
                   ["module-remap-source", "master=voice.monitor", "source_name=mic", "source_properties=device.description=Microphone"]):
        subprocess.run(["pactl", "load-module", *module], check=True, stdout=subprocess.DEVNULL)
    subprocess.run(["pactl", "set-default-source", "mic"], check=True)
    return recording


def main():
    image = next((ROOT / "dist/linux").glob(f"Mecode_*_{platform.machine()}.AppImage")).resolve()
    image.chmod(0o755)
    shutil.rmtree(SHOTS, ignore_errors=True)
    SHOTS.mkdir(parents=True)
    with tempfile.TemporaryDirectory(prefix="mecode-window-", ignore_cleanup_errors=True) as temporary:
        home = Path(temporary)
        project, agent, runtime = home / "project", home / ".local/bin/claude", home / "runtime"
        for folder in (project, agent.parent, runtime):
            folder.mkdir(parents=True)
        runtime.chmod(0o700)
        agent.write_text(CLAUDE)
        agent.chmod(0o755)
        os.environ.update(HOME=str(home), TMPDIR=str(home), XDG_RUNTIME_DIR=str(runtime), GDK_BACKEND="x11",
                          WEBKIT_DISABLE_DMABUF_RENDERER="1", TAURI_WEBVIEW_AUTOMATION="true")
        recording = microphone(home)
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
        started = []
        with open(SHOTS / "log.txt", "wb") as log:
            try:
                # Without a window manager no window has the keyboard, and the question about the microphone needs a key.
                started.append(subprocess.Popen(["openbox"], stdout=log, stderr=log))
                # The driver and the engine speak a private language: one of another version finds no commands.
                driver = ROOT / "dist/driver/WebKitWebDriver"
                if driver.is_file():
                    driver.chmod(0o755)
                started.append(subprocess.Popen([str(driver if driver.is_file() else shutil.which("WebKitWebDriver")), f"--port={port}"], stdout=log, stderr=log))
                for _ in range(50):
                    with socket.socket() as probe:
                        if probe.connect_ex(("127.0.0.1", port)) == 0:
                            break
                    time.sleep(0.1)
                check(Window(port, image, ["--appimage-extract-and-run", "--data-dir", str(home / "profile")]), project, recording)
            except BaseException:
                picture("failure")
                log.flush()
                print("--- output of the window\n" + (SHOTS / "log.txt").read_text(errors="replace")[-6000:], flush=True)
                raise
            finally:
                if os.environ.get("MECODE_SHOW"):
                    import base64
                    for shot in sorted(SHOTS.glob("*.png")):
                        small = subprocess.run(["convert", str(shot), "-resize", "1000x", "-quality", "55", "jpg:-"], capture_output=True, check=False).stdout
                        text = base64.b64encode(small).decode()
                        for at in range(0, len(text), 3000):
                            print(f"PIC {shot.stem} {at} {text[at:at + 3000]}")
                for process in reversed(started):
                    process.terminate()
                subprocess.run(["pulseaudio", "--kill"], check=False)


def phone(window):
    """The phone page through the real Cloudflare: the program is downloaded, the address answers, the code lets in."""
    window.run("await settingInvoke('phone_install')")
    window.run("await settingInvoke('phone_switch',{on:true})")
    for _ in range(100):
        state = window.run("return settingInvoke('phone_status')")
        if state["stage"] in ("on", "failed"):
            break
        time.sleep(3)
    if state["stage"] != "on":
        # Cloudflare limits how many addresses one network gets, and all the machines of GitHub share theirs.
        # The name of a new address may also take a quarter of an hour to appear.
        return print("NOTE no address from Cloudflare:", state["stage"], state["error"], flush=True)
    address = state["url"]

    def ask(path, body=None, cookie=""):
        request = urllib.request.Request(address + path, data=body and json.dumps(body).encode(),
                                         headers={"Content-Type": "application/json", "Origin": address, "Cookie": cookie, "User-Agent": "Mozilla/5.0"})
        return urllib.request.urlopen(request, timeout=30)

    for attempt in range(30):
        try:
            page = ask("/").read()
            break
        except urllib.error.URLError as error:  # a new name takes a while to appear in DNS
            if attempt == 29:
                raise AssertionError(f"{address}: {error}") from None
            time.sleep(3)
    page = (gzip.decompress(page) if page[:2] == b"\x1f\x8b" else page).decode()
    assert "phone-pair.js" in page, page[:500]
    try:
        ask("/api/rooms")
        raise AssertionError("a stranger sees the chats")
    except urllib.error.HTTPError as error:
        assert error.code == 401, error.code
    code = window.run("return (await settingInvoke('phone_code')).code")
    cookie = ask("/api/devices/pair", {"code": code, "name": "Phone"}).headers["Set-Cookie"].split(";")[0]
    rooms = json.loads(ask("/api/rooms", cookie=cookie).read())
    assert rooms, "the phone does not see the chats"
    window.run("await settingInvoke('phone_switch',{on:false})")
    print("PASS a phone signs in through Cloudflare", flush=True)


def check(window, project, recording):
    begun = time.monotonic()
    window.wait("typeof connected!=='undefined' && connected", 60)
    window.run("localStorage.setItem('mecode.setup.completed','1');localStorage.setItem('mecode.language','en');"
               "localStorage.setItem('mecode.local.language','en');"
               # The offer to install programs that this machine lacks would cover the chat.
               "localStorage.setItem('mecode.setup.asked',JSON.stringify(Object.keys(setupEssentials)));setTimeout(()=>location.reload(),50)")
    time.sleep(1)
    window.wait("typeof connected!=='undefined' && connected && uiLanguage==='en'", 60)
    engine = window.run("return navigator.userAgent.match(/AppleWebKit\\/\\S+|Version\\/\\S+/g).join(' ')")

    window.run("if(!await createQuickChat(args[0]))throw Error('no chat')", str(project))
    window.run("document.querySelector('.targets label:has(input[value=\"claude\"])').click()")
    window.wait("rooms.get(activeId)?.default_target==='claude'")
    window.run("const d=$('draft');d.value='Hello from Linux';d.dispatchEvent(new Event('input',{bubbles:true}));$('send').click()")
    window.wait("[...messagesFor(activeId).values()].some(m=>m.author==='claude'&&m.text.includes('Linux answers'))")
    window.wait("$('feed').innerText.includes('Linux answers')")
    picture("chat")
    print("PASS the window shows the answer of the agent", flush=True)

    window.run("mecodeViews.show('canvas')")
    window.wait("mecodeCanvas.isOpen()")
    # The first time the canvas explains itself in a dialog.
    window.wait("document.querySelector('dialog.canvas-guide[open]')&&1")
    window.run("[...document.querySelectorAll('dialog.canvas-guide button')].find(b=>b.textContent.trim()==='Got it').click()")
    window.wait("!document.querySelector('dialog[open]')")
    window.run("mecodeCanvas.show(args[0])", window.run("return [...rooms.keys()][0]"))
    window.wait("document.querySelector('.canvas-window .cw-body')")
    picture("board")
    window.run("mecodeViews.show('chat')")
    print("PASS the board opens the chat", flush=True)

    window.run("selectRoom([...rooms.keys()][0])")
    window.wait("activeId && !$('draft').disabled")
    window.run("settingInvoke('speech_install',{model:'small'}).catch(e=>{window.speechProblem=String(e)});return 1")
    window.wait("(()=>{if(window.speechProblem)throw Error(speechProblem);return settingInvoke('speech_status').then(s=>s.models[0].installed)})()", 180, 1)
    window.click("#voice-input")
    # GTK asks once per window: Alt+Y is «Yes».
    time.sleep(1.5)
    picture("question")
    subprocess.run(["xdotool", "key", "alt+y"], check=True)
    window.wait("(()=>{const e=$('inline-error');if(e&&!e.hidden&&e.textContent)throw Error(e.textContent);return $('voice-input').getAttribute('aria-pressed')==='true'})()", 20)
    subprocess.run(["paplay", "--device=voice", str(recording)], check=True)
    picture("voice")
    spoken = time.monotonic()
    window.click("#voice-input")
    text = window.wait("(()=>{const e=$('inline-error');if(e&&!e.hidden&&e.textContent)throw Error(e.textContent);return $('draft').value})()", 220, 0.5)
    picture("dictated")
    assert "country" in text.lower(), text
    print(f"PASS dictation in {time.monotonic() - spoken:.0f} s: {text}", flush=True)
    phone(window)
    window.close()
    system = next(line.split("=", 1)[1].strip().strip('"') for line in open("/etc/os-release") if line.startswith("PRETTY_NAME"))
    print(f"the window works on {system} {platform.machine()}, {engine}, {time.monotonic() - begun:.0f} s")


if __name__ == "__main__":
    sys.exit(main())
