"""Native companion WebView2, synthetic local endpoints, no microphone or model required."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import json
from pathlib import Path
import threading
import wave
import browser_smoke

calls = []
png = Path("desktop/ui/mecode-mark.png").read_bytes()


class LocalServer(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def send(self, data, status=200):
        raw = data if isinstance(data, bytes) else json.dumps(data).encode()
        self.send_response(status)
        self.send_header("Content-Type","image/png" if isinstance(data,bytes) else "application/json")
        self.send_header("Content-Length",str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def do_GET(self):
        calls.append(self.path)
        if self.path == "/v1/models":
            self.send({"data":[{"id":"local-model"}]})
        elif self.path == "/object_info/CheckpointLoaderSimple":
            self.send({"CheckpointLoaderSimple":{"input":{"required":{"ckpt_name":[["demo.safetensors"]]}}}})
        elif self.path == "/history/job-1":
            if calls.count(self.path)==1:
                return self.send({})
            self.send({"job-1":{"outputs":{"9":{"images":[{"filename":"demo.png","type":"output","subfolder":"demo"}]}}}})
        elif self.path.startswith("/view?") and "filename=demo.png" in self.path and "subfolder=demo" in self.path:
            self.send(png)
        elif self.path == "/":
            self.send({"server":"whisper.cpp"})
        else:
            self.send({},404)

    def do_POST(self):
        raw = self.rfile.read(int(self.headers["Content-Length"]))
        calls.append(self.path)
        if self.path == "/prompt":
            graph=json.loads(raw)["prompt"]
            assert graph["4"]["inputs"]["ckpt_name"]=="demo.safetensors"
            assert graph["6"]["inputs"]["text"]=="Тест сервиса"
            assert graph["9"]["class_type"]=="SaveImage"
            self.send({"prompt_id":"job-1"})
        elif self.path == "/inference":
            assert "multipart/form-data; boundary=" in self.headers["Content-Type"]
            assert b'name="language"\r\n\r\nru\r\n' in raw
            assert b'filename="speech.wav"' in raw
            with wave.open(io.BytesIO(raw[raw.index(b"RIFF"):])) as audio:
                assert audio.getnchannels()==1 and audio.getframerate()==16000 and audio.getsampwidth()==2
                assert audio.getnframes()==16000 if calls.count(self.path)==1 else audio.getnframes()>0
            self.send({"text":"Тест распознавания"})
        else:
            self.send({},404)


def wait_for(page, expr, timeout=16000):
    for _ in range(timeout//200):
        if page.evaluate(expr):
            return
        page.wait_for_timeout(200)
    raise AssertionError(expr)


def check(page, folder, _url):
    root=f"http://127.0.0.1:{server.server_port}"
    page.set_default_timeout(15000)
    page.locator("#chat-mode").wait_for(state="attached")
    for _ in range(120):
        if page.evaluate("typeof connected!=='undefined' && connected"):
            break
        page.wait_for_timeout(200)
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    assert page.evaluate("folder=>createQuickChat(folder)",str(folder))
    page.locator("#draft").fill("Начало")
    errors=[]
    page.on("pageerror",lambda e: errors.append(str(e)))
    page.locator(".topbar .orbit-more").click()
    page.locator("#orbit-more-menu").get_by_role("button",name="Локальные сервисы").click()
    for _ in range(100):
        windows=[p for ctx in page.context.browser.contexts for p in ctx.pages if "services.html" in p.url]
        if windows:
            break
        page.wait_for_timeout(200)
    else:
        raise AssertionError(([p.url for p in page.context.pages],page.locator("#inline-error").inner_text()))
    child=windows[0]
    child.set_default_timeout(12000)
    child.on("pageerror",lambda e: errors.append(str(e)))
    def snap(name):
        child.screenshot(path="target/services096-"+name+".png",full_page=True)

    try:
        child.locator("#models").get_by_text("llama.cpp",exact=True).click()
        child.get_by_text("8083",exact=True).click()
        url=child.get_by_label("Базовый URL")
        assert url.input_value()=="http://127.0.0.1:8083/v1"
        assert child.locator(".cx-presets button").count()==4
        for service,port in (("Ollama",11434),("LM Studio",1234),("vLLM",8000)):
            child.locator("#models").get_by_text(service,exact=True).click()
            assert url.input_value()==f"http://127.0.0.1:{port}/v1"
        url.fill("https://example.org/v1")
        child.get_by_text("Загрузить модели",exact=True).click()
        child.locator(".cx-status.failed").wait_for()
        assert not calls
        url.fill(root+"/v1")
        child.get_by_text("Загрузить модели",exact=True).click()
        child.get_by_text("local-model",exact=True).wait_for()
        snap("models")
        child.get_by_text("Сохранить профиль",exact=True).click()
        child.get_by_text("Отключить",exact=True).wait_for()
        wait_for(page,"[...providerInfo.values()].some(p=>p.chat_api && p.enabled)")
        child.get_by_text("Отключить",exact=True).click()
        child.get_by_text("Включить",exact=True).wait_for()
        wait_for(page,"![...providerInfo.values()].some(p=>p.chat_api && p.enabled)")
        page.evaluate("settingInvoke('open_local_services')")
        assert len([p for p in page.context.pages if "services.html" in p.url])==1
        print("PASS native window reuse, four local presets, port, loopback restriction and profile sync")
        page.evaluate("""text=>messageTools({text,author:"codex",kind:"chat",seq:2})
          .querySelector('[aria-label*="ComfyUI"]').click()""","Описание\n```mecode-image\nТест сервиса\n```")
        child.locator("#positive").wait_for()
        assert child.locator("#positive").input_value()=="Тест сервиса"
        assert "/prompt" not in calls
        print("PASS agent image proposal requires review before generation")
        child.locator("#comfy-url").fill(root)
        child.locator("#comfy-check").click()
        child.get_by_text("ComfyUI подключён",exact=False).wait_for()
        child.locator("#generate").click()
        child.locator("#preview").wait_for()
        assert child.locator("#preview").evaluate("el=>el.naturalWidth>0")
        assert child.locator("#image-save").is_enabled()
        child.locator("#image-chat").click()
        child.locator("#image-status").filter(has_text="Добавлено в черновик").wait_for()
        assert page.evaluate("pendingFiles.get(activeId)[0].file.size")==len(png)
        snap("images")
        print("PASS ComfyUI checkpoint, graph, queue, image preview and file transfer")
        child.locator("[data-target=speech]").click()
        child.locator("#whisper-url").fill(root+"/inference")
        child.locator("#whisper-check").click()
        child.get_by_text("Сервер whisper.cpp доступен",exact=False).wait_for()
        path=folder/"sample.wav"
        with wave.open(str(path),"wb") as w:
            w.setparams((2,2,48000,0,"NONE","not compressed"))
            w.writeframes(bytes(48000*4))
        child.locator("#audio-file").set_input_files(str(path))
        child.locator("#transcribe").click()
        child.locator("#speech-status").filter(has_text="Текст добавлен").wait_for()
        assert child.locator("#transcript").input_value()=="Тест распознавания"
        child.locator("#speech-chat").click()
        child.locator("#speech-status").filter(has_text="Добавлено в черновик").wait_for()
        assert page.locator("#draft").input_value()=="Начало\nТест распознавания"
        assert all("/chat/completions" not in p for p in calls)
        snap("speech")
        # No device access. Chromium encodes a silent Web Audio stream in the actual recorder.
        child.evaluate("""()=>{
          if(!navigator.mediaDevices?.getUserMedia)throw Error("No microphone API");
          const ctx=new AudioContext(),dest=ctx.createMediaStreamDestination();
          window.testMic=dest.stream;
          window.testAudioContext=ctx;
          navigator.mediaDevices.getUserMedia=async()=>dest.stream;
          return ctx.resume();
        }""")
        child.locator("#mic").click()
        child.locator("#mic.active").wait_for()
        child.wait_for_timeout(750)
        child.locator("[data-target=models]").click()
        wait_for(child,"window.testMic.getTracks().every(t=>t.readyState==='ended') && recorder===null")
        child.locator("[data-target=speech]").click()
        child.locator("#track-name").filter(has_text="Запись с микрофона").wait_for()
        child.evaluate("window.testAudioContext.close()")
        print("PASS synthetic microphone recording, track cleanup and automatic stop on tab change")
        page.evaluate("""()=>{
          const ctx=new AudioContext(),dest=ctx.createMediaStreamDestination();
          const oscillator=ctx.createOscillator();
          oscillator.connect(dest);oscillator.start();
          window.testMic=dest.stream;window.testAudioContext=ctx;
          navigator.mediaDevices.getUserMedia=async()=>dest.stream;
          return ctx.resume();
        }""")
        page.locator("#voice-input").click()
        page.locator("#voice-input[aria-pressed=true]").wait_for()
        page.wait_for_timeout(1700)
        page.locator("#voice-input").click()
        wait_for(page,"document.getElementById('draft').value.endsWith('распознавания Тест распознавания')")
        assert page.evaluate("window.testMic.getTracks().every(t=>t.readyState==='ended')")
        page.evaluate("window.testAudioContext.close()")
        assert calls.count("/inference")==2
        print("PASS composer dictation with synthetic microphone and shared endpoint")
        child.locator("[data-target=servers]").click()
        child.locator("#runtime-program").wait_for()
        assert child.locator("#runtime-list button").count()==6
        child.locator("[data-kind=whisper]").click()
        child.locator("#runtime-port").fill(str(server.server_port))
        child.locator("#runtime-link").click()
        assert child.locator("#whisper-url").input_value()==root
        child.locator("[data-target=servers]").click()
        child.locator("[data-kind=llama]").click()
        child.locator("#runtime-port").fill(str(server.server_port))
        child.locator("#runtime-link").click()
        assert url.input_value()==root+"/v1"
        assert child.locator(".cx-presets [aria-pressed=true]").inner_text()=="llama.cpp"
        print("PASS server manager and connection handoff")
        assert not errors,errors
        print("PASS whisper.cpp resampling, multipart, editable transcript, draft preserved without sending")
    except Exception:
        print("Composer",page.locator("#inline-error").inner_text())
        print("Errors",errors,"Requests",calls,"UI",child.locator("body").inner_text()[:1400])
        snap("failure")
        raise


if __name__=="__main__":
    with ThreadingHTTPServer(("127.0.0.1",0),LocalServer) as server:
        threading.Thread(target=server.serve_forever,daemon=True).start()
        browser_smoke.check=check
        try:
            browser_smoke.run()
        finally:
            server.shutdown()
