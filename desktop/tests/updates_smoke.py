"""Mecode 0.10.1: a disposable WebView2 profile, no installers or live agents."""
import os
from pathlib import Path
import browser_smoke

def check(page, folder, _url):
    errors=[]
    page.on("pageerror",lambda e: errors.append(str(e)))
    page.set_default_timeout(12000)
    def wait(expr):
        for _ in range(120):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(100)
        raise AssertionError((expr,errors))
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected!=='undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    chip=page.locator("#update-chip")
    chip.wait_for()
    info=page.evaluate("settingInvoke('updates_control',{action:'info'})")
    assert chip.locator("strong").inner_text()=="v"+info["current"]
    # Суффикс предварительной сборки должен оставаться видимым рядом с настройками.
    for width in (176, 212, 220):
        assert chip.evaluate("""(button,width)=>{
            const row=button.parentElement, version=button.querySelector('strong');
            const before=row.style.width;
            row.style.width=width+'px';
            const fits=version.scrollWidth<=version.clientWidth+1 && row.scrollWidth<=row.clientWidth+1
                && button.scrollHeight<=button.clientHeight+1;
            row.style.width=before;
            return fits;
        }""",width), (width,info["current"])
    assert not info["defaultProfile"]
    assert page.evaluate("""async()=>{try{await settingInvoke('updates_control',{action:'install',version:'0.10.9'});return false}catch{return true}}""")
    if os.getenv("MECODE_TEST_CATALOG"):
        rows=page.evaluate("settingInvoke('updates_control',{action:'list'})")
        assert any(row["version"]=="0.10.0" for row in rows)
        print("Live GitHub catalog",len(rows),rows[0]["version"],flush=True)
    page.evaluate("""() => {
      const native=settingInvoke;
      window.fixture={calls:[],mode:'available',busy:'',installation:0};
      settingInvoke=async (name,args)=>{
        if(name!=='updates_control')return native(name,args);
        const f=window.fixture;
        f.calls.push(args.action);
        if(args.action==='list'){
          await new Promise(resolve=>setTimeout(resolve,240));
          if(f.mode==='offline')throw Error('Нет связи с GitHub');
          return [
            {version:'0.11.2-beta.1',newer:true,preview:true,notes:'Beta',signed:true,rollback:false,size:8400000},
            {version:'0.11.1',newer:f.mode!=='fresh',preview:false,notes:'Проверка предпросмотра <input id="unsafe">',signed:true,rollback:false,size:8400000},
            {version:'0.10.0',newer:false,preview:false,notes:'Архив',signed:false,rollback:false,size:7400000}];
        }
        if(args.action==='download'){
          await new Promise(resolve=>setTimeout(resolve,750));
          if(f.mode==='bad')throw Error('Ошибка подписи. Установка отменена.');
          return {version:'0.11.1'};
        }
        if(args.action==='progress')return {received:4200000,total:8400000};
        if(args.action==='busy')return f.busy;
        if(args.action==='install'){f.installation++;throw Error('Проверено без установки');}
      }
    }""")
    pop=page.locator("#update-pop")
    def action(name,box=pop):
        box.locator('[data-action="'+name+'"]').click()
    def capture(name):
        if not os.getenv("MECODE_UPDATE_SHOTS"):return
        path=Path(os.environ["MECODE_UPDATE_SHOTS"])
        rect=page.locator("#update-pop").bounding_box()
        button=chip.bounding_box()
        x=max(0,min(rect["x"],button["x"])-10)
        y=max(0,rect["y"]-10)
        page.screenshot(path=str(path/(name+".png")),clip={"x":x,"y":y,"width":rect["width"]+20,"height":button["y"]+button["height"]-y+8},animations="disabled")
    chip.click()
    pop.wait_for()
    capture("menu")
    for mode in ["dark","light"]:
        page.evaluate("m=>{settingsPreferences.colorMode=m;applyColorMode()}",mode)
        page.wait_for_timeout(200)
        for z in [1.25,1]:
            page.evaluate("z=>{document.documentElement.style.zoom=z;window.dispatchEvent(new Event('resize'))}",z)
            page.wait_for_timeout(250)
            if pop.is_hidden():chip.click()
            assert pop.evaluate("el=>{const r=el.getBoundingClientRect();return r.left>=0 && r.top>=0 && r.right<=innerWidth+1&&r.bottom<=innerHeight+1 && el.scrollWidth<=el.clientWidth+1}")
            capture(mode+"-"+str(z))
    page.evaluate("()=>document.documentElement.style.removeProperty('zoom')")
    action("check")
    wait("document.getElementById('update-status').textContent==='Проверка…'")
    pop.locator('[data-action=download]').wait_for()
    capture("available")
    action("notes")
    assert "<input" in pop.inner_text() and not pop.locator("#unsafe").count()
    action("back")
    action("version-0.10.0")
    assert not pop.locator('[data-action=download]').count()
    page.keyboard.press("Escape")
    assert pop.locator('[data-action=versions]').is_visible()
    page.keyboard.press("Escape")
    assert chip.evaluate("el=>el===document.activeElement")
    chip.press("ArrowUp")
    action("download")
    if info["portable"]:action("confirm")
    wait("document.querySelector('#update-pop progress')?.value===50")
    capture("download")
    action("cancel")
    page.wait_for_timeout(900)
    assert page.evaluate("fixture.installation===0")
    page.evaluate("fixture.mode='bad'")
    action("download")
    if info["portable"]:action("confirm")
    pop.get_by_text("Ошибка подписи",exact=False).wait_for()
    page.evaluate("fixture.mode='offline'")
    action("check")
    pop.get_by_text("Нет связи",exact=False).wait_for()
    page.evaluate("fixture.mode='available';fixture.busy='Выполняется задача Codex'")
    action("check")
    action("download")
    if info["portable"]:action("confirm")
    pop.locator('[data-action=queue]').wait_for()
    capture("waiting")
    action("queue")
    assert page.evaluate("fixture.installation===0")
    page.evaluate("fixture.busy=''")
    pop.get_by_text("Проверено без установки").wait_for()
    assert page.evaluate("fixture.installation===1 && !document.body.inert")
    action("cancel")
    action("skip")
    assert "Пропущено" in chip.inner_text()
    action("check")
    action("remind")
    assert "Позже" in chip.inner_text()
    page.click("#sidebar-settings-toggle")
    page.click("#prefs-version")
    settings=page.locator(".update-settings")
    settings.locator('[data-action=check]').wait_for()
    page.evaluate("fixture.mode='fresh'")
    action("check",settings)
    settings.get_by_text("Установлена последняя стабильная версия.").wait_for()
    action("channel",settings)
    settings.get_by_text("Предварительная версия · Beta",exact=True).wait_for()
    action("download",settings)
    settings.locator('[data-action="confirm"]').wait_for()
    action("back",settings)
    action("channel",settings)
    assert not settings.locator('[data-action="download"]').count()
    for w,h in [(640,540),(860,700),(1280,800)]:
        page.set_viewport_size({"width":w,"height":h})
        page.wait_for_timeout(250)
        assert settings.evaluate("box=>box.scrollWidth<=box.clientWidth+1")
    assert not errors,errors
    print("Updates: native version, unprepared install refused, menu, progress, cancel, busy, manual, offline, signature, skip, remind, keyboard, settings OK")

if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run(executable=os.environ["MECODE_TEST_EXE"])
