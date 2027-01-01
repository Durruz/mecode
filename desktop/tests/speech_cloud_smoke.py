"""Dictation and cloud agent windows in the real WebView2.

MECODE_SPEECH_LAB points to a folder with bin/ (unpacked whisper.cpp), models/small.bin and
ru8.wav. Without it only the setup dialog and the cloud windows are checked.
"""
import base64
import ctypes
from ctypes import wintypes
import os
from pathlib import Path
import shutil
import socket
import browser_smoke

lab = os.environ.get("MECODE_SPEECH_LAB")
SHOTS = Path("target/qa012")


def wait_for(page, expr, seconds=20):
    for _ in range(seconds * 5):
        if page.evaluate(expr):
            return
        page.wait_for_timeout(200)
    raise AssertionError(expr)


def windows(browser, host):
    return [p for ctx in browser.contexts for p in ctx.pages if host in p.url]


user32 = ctypes.WinDLL("user32")
user32.SetThreadDpiAwarenessContext.argtypes = [ctypes.c_void_p]
user32.SetThreadDpiAwarenessContext(ctypes.c_void_p(-4))  # physical pixels
EACH = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
user32.EnumWindows.argtypes = [EACH, wintypes.LPARAM]
user32.EnumChildWindows.argtypes = [wintypes.HWND, EACH, wintypes.LPARAM]
for name in ("GetParent", "IsWindowVisible"):
    getattr(user32, name).argtypes = [wintypes.HWND]
user32.GetParent.restype = wintypes.HWND
user32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
user32.ScreenToClient.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.POINT)]


def agent_window(name="Claude Duet"):
    """Native window of an agent: position inside the main window, or None while hidden."""
    found = []

    def top(main, _):
        def collect(handle, _):
            text = ctypes.create_unicode_buffer(200)
            user32.GetWindowTextW(handle, text, 200)
            # The browser inside has the same title but sits deeper.
            if text.value.startswith(name) and user32.GetParent(handle) == main:
                found.append(handle)
            return True
        user32.EnumChildWindows(main, EACH(collect), 0)
        return True

    user32.EnumWindows(EACH(top), 0)
    assert len(found) == 1, found
    if not user32.IsWindowVisible(found[0]):
        return None
    rect = wintypes.RECT()
    user32.GetWindowRect(found[0], ctypes.byref(rect))
    corner = wintypes.POINT(rect.left, rect.top)
    user32.ScreenToClient(user32.GetParent(found[0]), ctypes.byref(corner))
    return [corner.x, corner.y, rect.right - rect.left, rect.bottom - rect.top]


def agent_fits(page, name="Claude Duet"):
    """The native window covers exactly the panel body."""
    for _ in range(25):
        want = page.evaluate("(()=>{const a=cloudArea($('cloud-panel-host').getBoundingClientRect(),devicePixelRatio);return [a.x,a.y,a.width,a.height]})()")
        if agent_window(name) == want:
            return want
        page.wait_for_timeout(200)
    raise AssertionError((name, agent_window(name), want))


def agent_beside(page, name="Claude Duet"):
    """With the chat list open the native window starts exactly at its edge."""
    for _ in range(25):
        edge = page.evaluate("Math.round($('sidebar').getBoundingClientRect().right*devicePixelRatio)")
        shown = agent_window(name)
        if shown and shown[0] == edge:
            return
        page.wait_for_timeout(200)
    raise AssertionError((name, shown, edge))


def agent_hidden(page, name="Claude Duet"):
    for _ in range(25):
        if agent_window(name) is None:
            return
        page.wait_for_timeout(200)
    raise AssertionError(name + " is still shown")


with socket.socket() as probe:
    probe.bind(("127.0.0.1", 0))
    cloud_port = probe.getsockname()[1]
os.environ["MECODE_CLOUD_WEBVIEW2_ARGS"] = f"--remote-debugging-port={cloud_port} --remote-debugging-address=127.0.0.1"


def check(page, folder, _url):
    SHOTS.mkdir(parents=True, exist_ok=True)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(15000)
    page.locator("#chat-mode").wait_for(state="attached")
    wait_for(page, "typeof connected!=='undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    assert page.evaluate("folder=>createQuickChat(folder)", str(folder))
    page.locator("#draft").fill("Начало")

    # Synthetic input exercises device changes and the analyser without recording the tester.
    page.evaluate("""()=>{
      window.micLab={tracks:[],ctx:new AudioContext()};
      navigator.mediaDevices.enumerateDevices=async()=>[{kind:'audioinput',deviceId:'usb',label:'USB test'}];
      navigator.mediaDevices.getUserMedia=async constraints=>{
        const lab=window.micLab,osc=lab.ctx.createOscillator(),dest=lab.ctx.createMediaStreamDestination();
        osc.connect(dest);osc.start();lab.tracks.push(dest.stream.getAudioTracks()[0]);
        lab.input=constraints.audio.deviceId?.exact;
        return dest.stream;
      };
    }""")
    page.locator("#voice-input").click(button="right")
    page.locator("#speech-dialog[open]").wait_for()
    page.locator("#speech-device").select_option("usb")
    wait_for(page,"micLab.input==='usb' && micLab.tracks[0].readyState==='ended' && parseFloat($('speech-meter').style.getPropertyValue('--level'))>0")
    assert page.locator("#speech-models .speech-model").count() == 2
    assert page.locator("#speech-models .send").text_content() == "\u0421\u043a\u0430\u0447\u0430\u0442\u044c \u00b7 199 \u041c\u0411"
    assert page.evaluate("settingInvoke('speech_status')")["job"] is None
    for theme in ("orbit", "studio", "terminal", "paper"):
        page.evaluate("t=>{document.documentElement.dataset.theme=t}", theme)
        page.screenshot(path=SHOTS / f"speech-{theme}.png")
        assert page.evaluate("(()=>{const d=$('speech-dialog');return d.scrollWidth<=d.clientWidth})()"), theme
    page.locator("#speech-close").click()
    wait_for(page,"micLab.tracks.every(t=>t.readyState==='ended')")
    page.evaluate("micLab.ctx.close()")
    print("PASS microphone selection, level meter and cleanup")

    # Claude Desktop chosen but silent: the way back to Mecode's own recording is one press away.
    page.evaluate("localStorage.setItem('mecode.speech.provider','claude-quick-write')")
    page.locator("#voice-input").click()
    page.locator("#voice-switch").click()
    page.locator("#speech-dialog[open] #speech-offline[open]").wait_for()
    page.locator("#speech-message").filter(has_text="Осталось скачать модель").wait_for()
    assert page.evaluate("localStorage.getItem('mecode.speech.provider')") is None
    page.screenshot(path=SHOTS / "speech-switch.png")
    page.locator("#speech-close").click()
    print("PASS dictation moves from Claude Desktop into Mecode")

    if lab:
        profile = folder.parent / "profile" / "speech"
        shutil.copytree(Path(lab) / "bin", profile / "whisper-b5907")
        shutil.copy(Path(lab) / "models/small.bin", profile / "ggml-small-q5_1.bin")
        voice = base64.b64encode((Path(lab) / "ru8.wav").read_bytes()).decode()
        page.evaluate("""async data=>{
          const ctx=new AudioContext(),dest=ctx.createMediaStreamDestination();
          const bytes=Uint8Array.from(atob(data),c=>c.charCodeAt(0));
          window.testVoice=await ctx.decodeAudioData(bytes.buffer);
          navigator.mediaDevices.getUserMedia=async()=>{
            const dest=ctx.createMediaStreamDestination(),src=ctx.createBufferSource();
            src.buffer=window.testVoice;src.connect(dest);src.start();
            window.testMic=dest.stream;return dest.stream;
          };
          await ctx.resume();
        }""", voice)
        before = page.evaluate("document.querySelectorAll('.message').length")
        page.locator("#voice-input").click()
        page.locator("#voice-input[aria-pressed=true]").wait_for()
        page.screenshot(path=SHOTS / "recording.png")
        page.wait_for_timeout(8300)
        page.locator("#voice-input").click()
        wait_for(page, "draft.value.length>40 || !$('inline-error').hidden", 60)
        text = page.locator("#draft").input_value()
        assert text.startswith("Начало ") and "крипту" in text and "посредников" in text, (text, page.locator("#inline-error").inner_text())
        assert page.evaluate("document.querySelectorAll('.message').length") == before
        assert page.evaluate("testMic.getTracks().every(t=>t.readyState==='ended')")
        assert not list(profile.glob("record-*"))
        print("PASS real Russian dictation goes to the draft, is not sent, recording is deleted:", text)
        # Cancel while recognizing.
        page.locator("#voice-input").click()
        page.locator("#voice-input[aria-pressed=true]").wait_for()
        page.wait_for_timeout(3000)
        page.locator("#voice-input").click()
        page.locator("#voice-note").filter(has_text="Распознаём").wait_for()
        page.locator("#voice-cancel").click()
        page.wait_for_timeout(1200)
        assert page.locator("#draft").input_value() == text and page.locator("#voice-input").is_enabled()
        assert not list(profile.glob("record-*"))
        print("PASS cancelled recognition stops and leaves the draft unchanged")
        # Silence and removal.
        page.evaluate("()=>{testVoice.getChannelData(0).fill(0)}")
        page.locator("#voice-input").click()
        page.locator("#voice-input[aria-pressed=true]").wait_for()
        page.wait_for_timeout(1500)
        page.locator("#voice-input").click()
        page.locator("#inline-error").filter(has_text="тишина").wait_for()
        page.locator("#tools-toggle").click()
        page.locator("#open-speech").click()
        wait_for(page, "document.querySelectorAll('.speech-current:not(:empty)').length===1")
        page.screenshot(path=SHOTS / "speech-installed.png")
        page.get_by_label("Удалить · Быстрая").click()
        page.locator("#speech-message").filter(has_text="удалена").wait_for()
        assert not (profile / "ggml-small-q5_1.bin").exists()
        page.locator("#speech-close").click()
        print("PASS silence is explained, a model can be removed")

    # A page from another origin gets no Mecode commands even though it lives in a Mecode window.
    page.evaluate("window.mecodeCloud.open('duet')")
    wait_for(page, "$('cloud-panel') && !$('cloud-panel').hidden")
    page.screenshot(path=SHOTS / "cloud.png")
    for _ in range(100):
        try:
            agent_fits(page)
            break
        except AssertionError:  # the window is still being created
            page.wait_for_timeout(100)
    # Both agents have their own button. Dot takes the place of Duet, which keeps running behind it.
    page.evaluate("window.mecodeCloud.open('dot')")
    for _ in range(100):
        try:
            agent_fits(page, "Dot")
            break
        except AssertionError:
            page.wait_for_timeout(100)
    agent_hidden(page)
    for _ in range(40):
        try:
            cloud = page.context.browser.browser_type.connect_over_cdp(f"http://127.0.0.1:{cloud_port}", timeout=2500)
            break
        except Exception:
            page.wait_for_timeout(500)
    else:
        raise AssertionError("cloud windows did not start")
    for name, host in (("duet", "claude.ai"), ("dot", "chatgpt.com")):
        for _ in range(100):
            found = windows(cloud, host)
            if found:
                break
            page.wait_for_timeout(200)
        else:
            print("FAIL", name, "site did not open:", [p.url for c in cloud.contexts for p in c.pages])
            raise AssertionError(name)
        site = found[0]
        # A hidden agent keeps running but cannot be photographed.
        if page.locator("#cloud-panel-title").inner_text() != ("Claude Duet" if name == "duet" else "Dot"):
            page.evaluate("id=>window.mecodeCloud.open(id)", name)
        site.wait_for_timeout(3000)
        for attempt in range(5):
            try:
                result = site.evaluate("""async()=>{
                  const call=window.__TAURI__?.core?.invoke;
                  if(!call)return "no bridge";
                  const out=[];
                  for(const cmd of ["speech_status","settings_version","workspace_projects","plugin:dialog|open"]){
                    try{await call(cmd,{});out.push("ALLOWED "+cmd);}catch(e){out.push("denied");}
                  }
                  return out.join(",")+(window.MECODE_KEYS||window.MECODE_API?" KEYS":"");
                }""")
                break
            except Exception as error:  # the site may redirect to sign-in at this very moment
                if attempt == 4 or "navigation" not in str(error):
                    raise
                site.wait_for_timeout(1500)
        assert "ALLOWED" not in result and "KEYS" not in result, result
        assert site.evaluate("Notification.permission") == "granted", name
        site.screenshot(path=SHOTS / f"site-{name}.png")
        print("PASS", name, site.url.split("?")[0], "| commands:", result)
    assert page.locator("#cloud-panel-title").inner_text() == "Dot" and "chatgpt.com" in page.locator("#cloud-panel-site").inner_text()
    agent_fits(page, "Dot")
    page.screenshot(path=SHOTS / "dot-panel.png")
    dot = windows(cloud, "chatgpt.com")[0]
    dot.evaluate("window.stillHere=1")
    page.evaluate("window.mecodeCloud.open('duet')")
    agent_fits(page)
    agent_hidden(page, "Dot")
    assert dot.evaluate("window.stillHere") == 1
    assert page.locator("#cloud-panel-title").inner_text() == "Claude Duet"
    print("PASS Dot and Duet replace each other and both keep running")
    # Duet takes the place of the chat and gives way to Mecode's own menus and dialogs.
    duet = windows(cloud, "claude.ai")[0]
    assert page.locator("#cloud-panel").is_visible() and page.locator("#cloud-panel-site").inner_text() == "claude.ai"
    print("PASS Duet covers the chat area", agent_fits(page))
    page.screenshot(path=SHOTS / "duet-panel.png")
    page.evaluate("$('sidebar-settings-toggle').click()")
    page.locator("#settings-dialog[open]").wait_for()
    agent_hidden(page)
    page.evaluate("$('settings-dialog').close()")
    agent_fits(page)
    browser_smoke.project_menu(page, "panel")
    page.wait_for_timeout(500)
    agent_fits(page)
    browser_smoke.project_menu(page, "panel")
    print("PASS Duet hides under dialogs and follows the panels")
    # In the minimal layout the chat list lies over the page. It closes once an agent is chosen from it,
    # and opened later it leaves the site the space beside it.
    drawer = "$('sidebar').classList.contains('is-open')"
    page.evaluate("mecodeViews.toggleMinimal()")
    for agent, name in (("dot", "Dot"), ("duet", "Claude Duet")):
        page.evaluate("id=>window.mecodeCloud.open(id)", agent)
        agent_fits(page, name)
        page.locator("#navigation-toggle").click()
        page.wait_for_function(drawer)
        agent_beside(page, name)
        page.locator("#navigation-toggle").click()
        page.wait_for_function("!" + drawer)
        agent_fits(page, name)
    page.evaluate("window.mecodeCloud.open('duet')")
    agent_fits(page)
    page.locator("#navigation-toggle").click()
    page.wait_for_function(drawer)
    agent_beside(page)
    page.locator("#nav-projects").click()
    agent_hidden(page)
    assert not page.evaluate(drawer) and page.locator("#projects-view").is_visible()
    page.evaluate("mecodeViews.toggleMinimal()")
    page.evaluate("window.mecodeCloud.open('duet')")
    agent_fits(page)
    print("PASS the chat list does not hide Dot and Duet in the minimal layout")
    duet.evaluate("window.stillHere=1")
    page.locator(".room-button").first.click()
    agent_hidden(page)
    assert page.locator("#cloud-panel").is_hidden() and page.locator("#draft").is_editable()
    assert duet.evaluate("window.stillHere") == 1
    page.evaluate("window.mecodeCloud.open('duet')")
    agent_fits(page)
    assert duet.evaluate("window.stillHere") == 1
    page.locator("#nav-projects").click()
    agent_hidden(page)
    assert page.locator("#projects-view").is_visible()
    page.evaluate("window.mecodeCloud.open('duet')")
    agent_fits(page)
    assert page.locator("#projects-view").is_hidden()
    page.locator("#cloud-panel-reload").click()
    for _ in range(50):
        try:
            if duet.evaluate("window.stillHere") is None:
                break
        except Exception:
            pass  # the page is being replaced
        page.wait_for_timeout(200)
    else:
        raise AssertionError("Duet was not reloaded")
    page.locator("#cloud-panel-close").click()
    agent_hidden(page)
    print("PASS Duet keeps running behind the chat, projects close it, reload works")
    agent_hidden(page, "Dot")
    assert page.evaluate("""async()=>{for(const [name,args] of [['cloud_agent_browser',{}],['cloud_agent_embed',{area:{x:0,y:0,width:9,height:9},focus:false,reload:false}]])
      try{await settingInvoke(name,{id:'https://example.com',...args});return false}catch{}return true}""")
    for width in (1280, 640):
        page.set_viewport_size({"width": width, "height": 800})
        page.evaluate("window.mecodeCloud.open('duet')")
        assert page.evaluate("(()=>{const p=$('cloud-panel');return p.scrollWidth<=p.clientWidth})()")
        page.locator("#cloud-panel-close").click()
    assert not errors, errors
    print("PASS unknown agents rejected, dialogs fit, no page errors")


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(executable=os.environ.get("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
