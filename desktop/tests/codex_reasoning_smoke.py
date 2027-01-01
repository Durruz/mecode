"""Check effort, speed and persistent using an offline Codex fixture in WebView2."""
import json
import os

import browser_smoke
from accounts_codex_smoke import CLI

ASTRA = "gpt-6.3-astra"
REGULAR = "gpt-6.2-sol"
PLAIN = "other"
LEVELS = [{"reasoningEffort":level} for level in ("low","medium","high","xhigh","max","ultra")]
CATALOG = {"data":[
    {"id":ASTRA,"isDefault":True,"displayName":"GPT-6.3 Astra",
     "supportedReasoningEfforts":LEVELS+[{"reasoningEffort":"persistent"}],
     "serviceTiers":[{"id":"priority","description":"2x speed, increased usage"}]},
    {"id":REGULAR,"displayName":"GPT-6.2 Sol","supportedReasoningEfforts":LEVELS,
     "serviceTiers":[{"id":"priority","description":"1.5x speed"}]},
    {"id":PLAIN,"displayName":"Без ускорения","supportedReasoningEfforts":LEVELS[:3],
     "serviceTiers":[],"additionalSpeedTiers":["fast"]},
]}
FIXTURE = CLI.replace('fs::write(home.join("test-message"),text).unwrap();',r'''
        fs::write(home.join("flags"),env::args().skip(1).collect::<Vec<_>>().join("\n")).unwrap();
        fs::write(home.join("test-message"),text).unwrap();
''').replace('}else if msg.contains("model/list"){',r'''
        }else if msg.contains("config/read"){
            r#"{"config":{"model":"gpt-6.3-astra"}}"#.to_string()
        }else if msg.contains("model/list"){
            if home.file_name().unwrap()=="main" {r#"CATALOG"#.to_string()}
            else {r#"{"data":[{"id":"gpt-6.3-astra","supportedReasoningEfforts":[{"reasoningEffort":"high"}]}]}"#.to_string()}
        }else if msg.contains("unused"){'''.replace("CATALOG",json.dumps(CATALOG)))

def check(page, folder, _url):
    errors=[]
    page.on("pageerror",lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    def wait(expr):
        for _ in range(120):
            if page.evaluate(expr):return
            page.wait_for_timeout(80)
        raise AssertionError((expr,errors))
    home=folder.parent/"profile"/"main"
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    assert page.evaluate("folder=>createQuickChat(folder)",str(folder))
    assert page.evaluate("changeComposerTarget('codex')")
    slider=page.locator("#reasoning-slider")
    fast=page.locator("#fast-mode")
    persistent=page.locator("#persistent-mode")
    def ready():
        wait("!!modelEdit && !modelEdit.loading && !agentWritePending")
    def select(model):
        page.click('.model-option[data-model="'+model+'"]')
        ready()
        assert state()["model"]==model
    def state():
        return page.evaluate("rooms.get(activeId).agents.codex")
    def shot(name):
        page.wait_for_timeout(270)
        page.locator("#composer-model-panel").screenshot(path="target/reasoning-"+name+".png")
    def open_model():
        page.click("#model-toggle")
        ready()
    def close_model():
        page.keyboard.press("Escape")
        page.locator("#composer-model-panel").wait_for(state="hidden")
    def send(text):
        page.evaluate("text=>request(roomPath(activeId,'/messages'),'POST',{text})",text)
        for _ in range(120):
            if (home/"test-message").exists() and text in (home/"test-message").read_text(encoding="utf-8"):
                break
            page.wait_for_timeout(100)
        assert text in (home/"test-message").read_text(encoding="utf-8"),errors
        wait("!rooms.get(activeId).busy.includes('codex')")
        return (home/"flags").read_text(encoding="utf-8")
    open_model()
    assert fast.is_visible() and persistent.is_visible()
    select(ASTRA)
    assert slider.get_attribute("max")=="6"
    slider.press("End")
    ready()
    assert state()["effort"]=="ultra"
    assert slider.get_attribute("aria-valuetext")=="Ультра"
    slider.evaluate("el=>el.blur()")
    page.mouse.move(8,8)
    shot("ultra")
    page.evaluate("setDesktopPreference('colorMode','dark')")
    shot("dark")
    fast.hover()
    assert "2×" in page.locator("#fast-hint").inner_text()
    shot("speed")
    fast.click()
    ready()
    assert state()["fast"]
    persistent.click()
    ready()
    assert state()["effort"]=="persistent" and slider.is_disabled()
    assert page.locator("#reasoning-current").inner_text()=="Persistent"
    page.mouse.move(8,8)
    shot("persistent")
    close_model()
    flags=send("PERSISTENT_ON")
    assert 'model_reasoning_effort="persistent"' in flags and 'service_tier="priority"' in flags
    open_model()
    assert persistent.get_attribute("aria-pressed")=="true"
    persistent.press("Space")
    ready()
    assert state()["effort"]=="ultra" and not slider.is_disabled()
    select(REGULAR)
    assert persistent.is_hidden() and fast.is_visible()
    assert "1,5×" in page.locator("#fast-hint").text_content()
    assert not state()["effort"]
    select(PLAIN)
    assert fast.is_hidden() and persistent.is_hidden() and not state()["fast"]
    close_model()
    flags=send("ORDINARY_SPEED")
    assert 'service_tier="priority"' not in flags and "persistent" not in flags
    open_model()
    select(ASTRA)
    page.evaluate("setDesktopPreference('allowFast',false);renderModelPicker()")
    assert fast.is_hidden() and persistent.is_visible()
    page.evaluate("setDesktopPreference('allowFast',true);renderModelPicker()")
    page.emulate_media(reduced_motion="reduce")
    page.set_viewport_size({"width":640,"height":540})
    page.wait_for_timeout(300)
    assert page.locator(".reasoning-controls").evaluate("el=>el.scrollWidth <= el.clientWidth+1")
    assert page.locator(".reasoning-options").evaluate("el=>getComputedStyle(el).transitionDuration")== "0s"
    assert page.locator("#composer-model-panel").evaluate("el=>el.getBoundingClientRect().right<=innerWidth+1")
    # Проверяем все три подсказки в узком окне. Ультракод обычно доступен только у Claude.
    panel=page.locator("#composer-model-panel")
    page.evaluate("document.getElementById('ultracode-option').hidden=false;document.getElementById('ultracode-mode').disabled=false")
    try:
        actions=panel.locator(".reasoning-controls .reasoning-action")
        assert actions.count()==3
        for action in actions.all():
            button=action.locator("button")
            if page.evaluate("matchMedia('(hover:hover)').matches"):
                button.hover(timeout=2500)
            else:
                page.keyboard.press("Tab")
                button.focus(timeout=2500)
            hint=action.locator(".reasoning-hint")
            hint.wait_for(state="visible",timeout=2500)
            box,frame=hint.bounding_box(),panel.bounding_box()
            for axis,size in (("x","width"),("y","height")):
                assert box[axis]>=frame[axis]-1 and box[axis]+box[size]<=frame[axis]+frame[size]+1,(box,frame)
            assert panel.evaluate("el=>el.scrollWidth<=el.clientWidth+1"),"панель прокручивается вбок"
    finally:
        page.mouse.move(8,8)
        page.evaluate("renderModelPicker()")
    persistent.click()
    ready()
    assert state()["effort"]=="persistent"
    close_model()
    def account(action,**fields):
        # На ожидание Promise в evaluate тайм-аут Playwright не распространяется.
        return page.evaluate("""async op=>{
            let timer;
            const timeout = new Promise((_,reject)=>{
                timer=setTimeout(()=>reject(Error("cli_accounts: "+op.action)),15000);
            });
            try {
                const request = op.action==="sync" ? cliAccounts.sync("codex") : settingInvoke("cli_accounts",{provider:"codex",op});
                return await Promise.race([request,timeout]);
            } finally { clearTimeout(timer); }
        }""",dict(action=action,**fields))
    profile=account("add",name="Другой")["created"]
    account("login",id=profile)
    account("select",id=profile)
    assert account("sync")["active"]==profile
    open_model()
    assert fast.is_hidden() and persistent.is_hidden()
    page.click("#reset-effort")
    ready()
    assert state()["effort"]=="" and not state()["fast"]
    assert not errors,errors
    print("Codex only: star slider, fast tiers, persistent toggle & restore, CLI flags, model change, 640x540, reduced motion, hint inside panel OK")
if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run(codex_cli=FIXTURE, executable=os.environ["MECODE_TEST_EXE"])
