"""Opt-in real GGUF check. Reads only the explicit local model and uses an isolated Mecode profile."""
import os
from pathlib import Path
import socket

import browser_smoke


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1",0))
        return sock.getsockname()[1]


def listening(port):
    try:
        with socket.create_connection(("127.0.0.1",port),.25):
            return True
    except OSError:
        return False


def wait_for(page, expr, timeout=16000):
    for _ in range(timeout//200):
        if page.evaluate(expr):
            return
        page.wait_for_timeout(200)
    raise AssertionError(expr)


def check(page, folder, _url):
    exe=Path(os.environ["MECODE_TEST_LLAMA"])
    model=Path(os.environ["MECODE_TEST_GGUF"])
    assert exe.is_absolute() and exe.is_file() and exe.name=="llama-server.exe"
    assert model.is_absolute() and model.is_file() and model.suffix==".gguf"
    page.set_default_timeout(30000)
    page.locator("#chat-mode").wait_for(state="attached")
    wait_for(page,"typeof connected!=='undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    assert page.evaluate("folder=>createQuickChat(folder)",str(folder))
    page.locator(".topbar .orbit-more").click()
    page.locator("#orbit-more-menu").get_by_role("button",name="Локальные сервисы").click()
    for _ in range(120):
        tabs=[p for ctx in page.context.browser.contexts for p in ctx.pages if "services.html" in p.url]
        if tabs:
            break
        page.wait_for_timeout(200)
    child=tabs[0]
    child.set_default_timeout(20000)
    port=free_port()
    problems=[]
    child.on("pageerror",lambda e: problems.append(str(e)))
    def field(name):
        return child.locator("#runtime-"+name)
    def state():
        return child.evaluate("async p=>(await settingInvoke('runtime_status',{ports:{llama:p}})).llama",port)
    def command(name):
        field(name).click()
        child.locator("#question .primary").click()
    def wait_live(old=None):
        for _ in range(90):
            s=state()
            if s.get("error"):
                raise AssertionError(s["error"][-500:])
            if s.get("pid") and s["pid"]!=old and s["listening"]:
                return s
            child.wait_for_timeout(400)
        raise AssertionError(field("status").inner_text())
    def snap(name):
        child.screenshot(path="target/runtime096-"+name+".png",full_page=True)

    try:
        child.locator("[data-target=servers]").click()
        field("program").wait_for()
        assert child.locator("#runtime-program-list option").evaluate_all("(a,path)=>a.some(o=>o.value.replaceAll('/',String.fromCharCode(92))===path)",str(exe))
        assert child.locator("#runtime-model-list option").evaluate_all("(a,path)=>a.some(o=>o.value.replaceAll('/',String.fromCharCode(92))===path)",str(model))
        layers = int(os.environ.get("MECODE_TEST_GPU_LAYERS", "24"))
        for key,value in {"program":exe,"model":model,"context":2048,"layers":layers,"threads":2,"port":port}.items():
            field(key).fill(str(value))
        print("PASS real executable and model discovered, constrained settings",flush=True)
        command("start")
        first=wait_live()
        print("PASS managed start, pid",first["pid"],flush=True)
        field("link").click()
        assert child.get_by_label("Базовый URL").input_value()==f"http://127.0.0.1:{port}/v1"
        load=child.get_by_text("Загрузить модели",exact=True)
        for _ in range(120):
            load.click()
            wait_for(child,"!document.querySelector('.cx-fields').disabled")
            if child.locator(".cx-catalog button").count():
                break
            if not state().get("pid"):
                raise AssertionError(state().get("error"))
            child.wait_for_timeout(750)
        assert child.locator(".cx-catalog button").count()>0,child.locator(".cx-status").inner_text()
        child.get_by_text("Проверить модель",exact=True).click()
        child.locator("#question .primary").click()
        # После подтверждения форма ещё может быть доступна до начала запроса.
        wait_for(child, """() => {
            const status = document.querySelector('.cx-status');
            return status?.classList.contains('failed') || status?.textContent.includes('Модель ответила');
        }""", timeout=125000)
        assert "Модель ответила" in child.locator(".cx-status").inner_text(),child.locator(".cx-status").inner_text()
        snap("reply")
        print("PASS real llama.cpp catalog and inference via Mecode",flush=True)
        child.locator("[data-target=servers]").click()
        field("restart").wait_for()
        child.wait_for_timeout(1600)
        print("Measured VRAM bytes",state().get("vram"),flush=True)
        snap("servers")
        command("restart")
        second=wait_live(first["pid"])
        assert second["spec"]["threads"]==2
        print("PASS managed restart to a new PID",flush=True)
        wait_for(child,"!document.querySelector('#runtime-stop').disabled")
        command("stop")
        for _ in range(60):
            if not state().get("pid") and not listening(port):
                break
            child.wait_for_timeout(300)
        assert not state().get("pid") and not listening(port)
        assert not problems,problems
        print("PASS managed stop and port release",flush=True)
    except Exception:
        print("Errors",problems,"UI",child.locator("body").inner_text()[:1000],flush=True)
        snap("failure")
        raise
    finally:
        s=state()
        if s.get("spec"):
            child.evaluate("spec=>settingInvoke('runtime_manage',{action:'stop',spec})",s["spec"])


if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run()
