"""Use the actual beta WebView2 app with an isolated, offline Codex fixture."""
import json
import os
from pathlib import Path
import browser_smoke

CLI = r'''
use std::{io::{self,BufRead,Read},fs,env,path::PathBuf};
fn main(){
    let home=PathBuf::from(env::var_os("CODEX_HOME").unwrap());
    let cmd=env::args().nth(1).unwrap_or_default();
    if cmd=="login" {
        if home.join("deny-login").exists(){std::process::exit(1);}
        fs::write(home.join("test-login"),"ok").unwrap();return;
    }
    if cmd=="exec" {
        let mut text=String::new();
        io::stdin().read_to_string(&mut text).unwrap();
        fs::write(home.join("test-message"),text).unwrap();
        println!("{}",r#"{"type":"item.completed","item":{"type":"agent_message","text":"LOCAL_OK"}}"#);
        println!("{}",r#"{"type":"turn.completed","usage":{}}"#);
        return;
    }
    if cmd!="app-server" {println!("codex-fixture");return;}
    for msg in io::stdin().lock().lines().map_while(Result::ok) {
        if !msg.contains("\"id\":2") {continue;}
        let ans=if msg.contains("rateLimits/read"){
            fs::read_to_string(home.join("quota.json")).unwrap_or_else(|_|r#"{"rateLimits":{"primary":{"usedPercent":15},"secondary":{"usedPercent":25}}}"#.into())
        }else if msg.contains("model/list"){
            format!(r#"{{"data":[{{"id":"{}","isDefault":true}}]}}"#,home.file_name().unwrap().to_string_lossy())
        }else{r#"{"account":{"type":"chatgpt"}}"#.into()};
        println!(r#"{{"id":2,"result":{}}}"#,ans);
        break;
    }
}
'''

def check(page, folder, _url):
    profile=folder.parent/"profile"
    errors=[]
    page.on("pageerror",lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    def wait(fn):
        for _ in range(100):
            if fn():return
            page.wait_for_timeout(100)
        raise AssertionError((errors,page.locator("body").inner_text()[-650:]))
    def state():
        return page.evaluate("settingInvoke('cli_accounts',{provider:'codex',op:{action:'list'}})")
    def write_quota(account,h,w):
        home=profile/"main" if account=="main" else profile/"cli-accounts"/"codex"/account
        limits={"primary":{"usedPercent":100-h},"secondary":{"usedPercent":100-w}}
        (home/"quota.json").write_text(json.dumps({"rateLimits":limits}))
    def wait_quota(account,h,w):
        def loaded():
            book=state()
            windows=(book["limits"] or {}).get("windows",[])
            return book["active"]==account and [item["used_percent"] for item in windows]==[100-h,100-w]
        wait(loaded)
    def select_main(h,w):
        # Выбор сам запрашивает лимиты. Данные нужны до клика, иначе ядро может
        # объединить ручное обновление с уже начавшимся чтением старых значений.
        write_quota("main",h,w)
        page.click('.ca-select[data-profile=main]')
        wait_quota("main",h,w)
    def quota(account,h,w):
        write_quota(account,h,w)
        wait(lambda:page.evaluate("!quotaRequest"))
        page.evaluate("loadLimits(true,'codex')")
        wait_quota(account,h,w)
    def screenshot(name):
        page.wait_for_timeout(300)
        out=Path("target/accounts-0111")
        out.mkdir(parents=True,exist_ok=True)
        page.screenshot(path=str(out/(name+".png")))
    def act(account,action):
        """Редкие действия с аккаунтом лежат в меню у его карточки."""
        page.get_by_role("button",name="Действия с аккаунтом · "+account,exact=True).click()
        page.locator(".pop-menu").get_by_role("menuitem",name=action,exact=True).click()
        page.locator(".pop-menu").wait_for(state="detached")
    page.locator("#chat-mode").wait_for(state="attached")
    wait(lambda:page.evaluate("typeof connected !== 'undefined' && connected"))
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    page.keyboard.press("Control+Shift+u")
    page.locator(".ca-page").wait_for()
    for name in ["Рабочий","Личный"]:
        page.get_by_role("button",name="Добавить аккаунт",exact=True).click()
        page.fill(".ca-editor input[name=name]",name)
        page.click(".ca-editor button[type=submit]")
        wait(lambda:len(state()["profiles"]) >= (2 if name=="Рабочий" else 3) and state()["profiles"][-1]["ready"])
        page.locator(".ca-status").filter(has_text="Аккаунт подключён").wait_for()
    _,work,personal=state()["profiles"]
    work,personal=work["id"],personal["id"]
    for ident in [work,personal]:
        assert (profile/"cli-accounts"/"codex"/ident/"test-login").is_file()
    page.locator("#ca-auto").check()
    wait(lambda:state()["auto"] and state()["limits"] is not None)
    act("Основной","Пороги…")
    page.get_by_role("button",name="Оставить 20% и 10%").click()
    screenshot("rules")
    page.click(".ca-editor button[type=submit]")
    wait(lambda:state()["profiles"][0]["hours"]==20)
    assert state()["profiles"][0]["week"]==10
    for label in ["Основной","Рабочий"]:
        act(label,"Обновить лимиты")
        page.locator(".ca-status").filter(has_text="«"+label+"» обновлены").wait_for()
    page.get_by_role("button",name="Обновить все",exact=True).click()
    page.locator(".ca-status").filter(has_text="Лимиты всех аккаунтов обновлены").wait_for()
    # Карточка: имя с одной кнопкой и две полоски. Сброс и остаток стоят рядом с названием окна.
    assert page.locator(".ca-row").first.evaluate("row=>row.children.length")==2
    assert "осталось 85%" in page.locator(".ca-account[data-id=main] .ca-meter-head").first.inner_text()
    assert page.locator(".ca-tools input").is_hidden(),"поиск нужен, когда аккаунтов больше пяти"
    # Порядок с клавиатуры: активный всегда первый, меняются местами остальные.
    cards=lambda:page.locator(".ca-account").evaluate_all("rows=>rows.map(r=>r.dataset.id)")
    assert cards()==["main",work,personal]
    page.locator('.ca-account[data-id="'+personal+'"] .ca-grip').focus()
    page.keyboard.press("ArrowUp")
    wait(lambda:cards()==["main",personal,work])
    assert page.evaluate("document.activeElement.className")=="ca-grip","фокус остаётся на том же аккаунте"
    page.keyboard.press("ArrowDown")
    wait(lambda:cards()==["main",work,personal])
    screenshot("profiles")
    viewport = page.evaluate("({width:innerWidth,height:innerHeight})")
    for width,height in [(750,620),(640,540)]:
        page.set_viewport_size({"width":width,"height":height})
        page.wait_for_timeout(300)
        assert page.locator(".ca-page").evaluate("el=>el.scrollWidth <= el.clientWidth + 1")
        if width==640:screenshot("narrow")
        assert page.locator(".ca-row").evaluate_all("rows=>rows.every(r=>r.scrollWidth <= r.clientWidth + 1)")
    page.set_viewport_size(viewport)
    page.click('.ca-select[data-profile="'+work+'"]')
    wait(lambda:state()["active"]==work)
    wait(lambda:cards()[0]==work)
    wait(lambda:page.evaluate("modelCatalog?.codex?.some(m=>m.id==='"+work+"')"))
    select_main(21,11)
    page.keyboard.press("Escape")
    wait(lambda:not page.locator("#settings-dialog").is_visible())
    page.wait_for_timeout(850)
    assert state()["active"]=="main"
    quota("main",20,65)
    wait(lambda:state()["active"]==work)
    quota(work,0.4,1)
    page.wait_for_timeout(850)
    assert state()["active"]==work
    quota(work,0,1)
    wait(lambda:state()["active"]==personal)
    # A real local turn routed through the selected child environment.
    room_id = page.evaluate("""async path=>{
      const r=await request('/api/rooms','POST',{title:'Accounts',workspace:path});
      await request('/api/rooms/'+r.id+'/messages','POST',{text:'@codex LOCAL_FIXTURE'});
      return r.id;
    }""",str(folder))
    wait(lambda:(profile/"cli-accounts"/"codex"/personal/"test-message").exists())
    assert not (profile/"main"/"test-message").exists()
    assert not (profile/"cli-accounts"/"codex"/work/"test-message").exists()
    wait(lambda:page.evaluate("![...rooms.values()].some(r=>r.busy?.includes('codex'))"))
    page.keyboard.press("Control+Shift+u")
    page.locator(".ca-page").wait_for()
    select_main(65,11)
    page.keyboard.press("Escape")
    page.wait_for_timeout(650)
    quota("main",65,10)
    wait(lambda:state()["active"]==personal)
    quota(personal,0,0)
    page.wait_for_timeout(1100)
    assert state()["active"]==personal and state()["reached"]
    blocked = page.evaluate("""async id=>{
      try {
        await request('/api/rooms/'+id+'/messages','POST',{text:'@codex MUST_NOT_RUN'});
        return false;
      } catch(e) {return String(e).includes("порог");}
    }""",room_id)
    assert blocked and "MUST_NOT_RUN" not in (profile/"cli-accounts"/"codex"/personal/"test-message").read_text(encoding="utf8")
    assert state()["profiles"][-1]["days"]
    def op(action,**fields):
        return page.evaluate("op=>settingInvoke('cli_accounts',{provider:'codex',op})",dict(action=action,**fields))
    assert op("order",id=work,position=0)["profiles"][0]["id"]==work
    assert op("pin",room=room_id,id=work)["pins"][room_id]==work
    catalog=op("models",room=room_id)
    assert catalog["owner"]==work
    assert [m["id"] for m in catalog["models"] if m["id"]]==[work]
    page.evaluate("()=>cliAccounts.sync('codex')")
    wait(lambda:page.evaluate("id=>modelEntries('codex',id).filter(m=>m.id).map(m=>m.id)",room_id)==[work])
    assert room_id not in op("pin",room=room_id,id="")["pins"]
    page.evaluate("()=>cliAccounts.sync('codex')")
    page.keyboard.press("Control+Shift+u")
    page.get_by_role("button",name="Сводка",exact=True).click()
    wait(lambda:page.locator(".ca-summary").count()>=4)
    # Primary login and switching are separate actions. The fake login writes
    # only a marker to the disposable CODEX_HOME, never the real user's home.
    page.get_by_role("button",name="Codex",exact=True).click()
    page.locator('.ca-row [data-profile=main]').wait_for()
    # Остаток виден полосками, основной аккаунт удалить нельзя.
    levels=page.locator('.ca-account[data-id=main] .ca-track').evaluate_all("bars=>bars.map(b=>[b.getAttribute('aria-valuenow'),b.firstElementChild.style.width])")
    assert len(levels)==2 and all(width==now+"%" for now,width in levels),levels
    page.get_by_role("button",name="Действия с аккаунтом · Основной",exact=True).click()
    entries=page.locator(".pop-menu button").all_inner_texts()
    assert entries==["Обновить лимиты","Пороги…","Сменить вход","Открыть ChatGPT","Выше","Ниже"],entries
    page.keyboard.press("Escape")
    page.locator(".pop-menu").wait_for(state="detached")
    assert page.locator("#settings-dialog").is_visible(),"Esc закрывает только меню"
    page.evaluate("""()=>{
        const real=settingInvoke;
        window.chatgptLaunches=0;
        settingInvoke=(cmd,args)=>{
          if(cmd==='open_chatgpt_desktop'){window.chatgptLaunches++;return Promise.resolve();}
          return real(cmd,args);
        };
    }""")
    act("Основной","Открыть ChatGPT")
    assert page.evaluate("window.chatgptLaunches")==1
    confirm=page.locator("dialog.chat-confirm")
    def system_login(accept):
        act("Основной","Сменить вход")
        confirm.get_by_role("button",name="Продолжить" if accept else "Отмена",exact=True).click()
        confirm.wait_for(state="hidden")
    system_login(False)
    assert not (profile/"main"/"test-login").exists()
    op("auto",enabled=False)
    page.evaluate("()=>cliAccounts.sync('codex')")
    denied=profile/"main"/"deny-login"
    denied.write_text("test")
    system_login(True)
    page.locator(".ca-status").filter(has_text="CLI не подтвердил вход").wait_for()
    assert state()["login"] is None and state()["active"]==personal
    denied.unlink()
    system_login(True)
    page.locator(".ca-status").filter(has_text="Codex подтвердил вход").wait_for()
    marker=profile/"main"/"test-login"
    assert marker.exists() and state()["active"]==personal
    stamp=marker.stat().st_mtime_ns
    page.keyboard.press("Escape")
    wait(lambda:not page.locator("#settings-dialog").is_visible())
    page.evaluate("id=>selectRoom(id)",room_id)
    def quick(ident):
        if page.locator("#limits-body").is_hidden():page.locator("#limits-collapse").click()
        page.locator("#limits-content .quota-card.codex .ca-current").click()
        dialog=page.locator("dialog.ca-quick")
        dialog.wait_for()
        assert dialog.evaluate("el=>el.scrollWidth<=el.clientWidth+1")
        dialog.screenshot(path="target/accounts-0111/quick.png")
        dialog.locator('[data-profile="'+ident+'"]').click()
        dialog.wait_for(state="hidden")
    quick(work)
    wait(lambda:state()["active"]==work)
    assert marker.stat().st_mtime_ns==stamp
    op("pin",room=room_id,id=work)
    page.evaluate("()=>cliAccounts.sync('codex')")
    quick(personal)
    wait(lambda:state()["pins"].get(room_id)==personal)
    assert state()["active"]==work
    page.keyboard.press("Control+Shift+u")
    page.locator(".ca-page").wait_for()
    personal_home=profile/"cli-accounts"/"codex"/personal
    work_home=profile/"cli-accounts"/"codex"/work
    def remove(name,accept):
        act(name,"Удалить…")
        confirm.wait_for()
        assert "Переписки" in confirm.inner_text()
        if name=="Личный":
            assert "Закреплённых чатов — 1" in confirm.inner_text()
            confirm.screenshot(path="target/accounts-0111/confirm.png")
        if name=="Рабочий": assert "Активным станет" in confirm.inner_text()
        confirm.get_by_role("button",name="Удалить" if accept else "Отмена",exact=True).click()
        confirm.wait_for(state="hidden")
        if accept:page.locator(".ca-status").filter(has_text="«"+name+"» удалён").wait_for()
    remove("Личный",False)
    assert personal_home.exists() and len(state()["profiles"])==3
    remove("Личный",True)
    assert not personal_home.exists() and work_home.exists()
    assert room_id not in state()["pins"] and state()["active"]==work
    wait(lambda:page.evaluate("id=>modelEntries('codex',id).filter(m=>m.id).map(m=>m.id)",room_id)==[work])
    remove("Рабочий",True)
    assert not work_home.exists() and state()["active"]=="main"
    assert len(state()["profiles"])==1 and state()["profiles"][0]["hours"]==20
    assert marker.stat().st_mtime_ns==stamp
    assert page.evaluate("id=>rooms.has(id)",room_id)
    incomplete=op("add",name="Без входа")["created"]
    spare=[op("add",name="Запас "+str(n))["created"] for n in range(4)]
    page.get_by_role("button",name="Сводка",exact=True).click()
    page.get_by_role("button",name="Codex",exact=True).click()
    page.locator(".ca-tools input").wait_for()
    page.fill(".ca-tools input","без")
    wait(lambda:cards()==[incomplete])
    page.fill(".ca-tools input","")
    for ident in spare: op("remove",id=ident,revision=state()["revision"],confirm=True)
    page.get_by_role("button",name="Сводка",exact=True).click()
    page.get_by_role("button",name="Codex",exact=True).click()
    remove("Без входа",True)
    assert not (profile/"cli-accounts"/"codex"/incomplete).exists()
    page.keyboard.press("Escape")
    page.reload()
    wait(lambda:page.evaluate("typeof connected !== 'undefined' && connected"))
    assert len(state()["profiles"])==1 and state()["active"]=="main"
    assert page.evaluate("id=>rooms.has(id)",room_id)
    assert not errors,errors
    print("Codex only: confirmed primary login, quick switch, pinned and active removal, cancellation, reload OK")
    print("Codex only: isolated login, manual selection, catalog, 20/10, 0/0, auto selection and local turn OK")

if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run(codex_cli=CLI,executable=os.getenv("MECODE_TEST_EXE","desktop/target/release/mecode.exe"))
