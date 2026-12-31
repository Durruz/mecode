"""Verify the login channel without opening a browser or touching the system clipboard."""
import os
from pathlib import Path
import browser_smoke
from accounts_codex_smoke import CLI

# A test account waits for confirmation from the test harness, like the real
# loopback callback. Send a duplicate and a completion for an unrelated login.
FIXTURE = CLI.replace('let ans=if msg.contains("rateLimits/read"){',r'''
        if msg.contains("account/login/start") {
            if home.join("legacy").exists(){
                println!("{}",r#"{"id":2,"error":{"code":-32601}}"#);
                return;
            }
            for _ in 0..2 {
                println!("{}",r#"{"id":2,"result":{"type":"chatgpt","loginId":"test","authUrl":"https://auth.openai.com/oauth/authorize?state=mecode-test&client_id=fixture"}}"#);
            }
            println!("{}",r#"{"method":"account/login/completed","params":{"loginId":"ignored","success":true}}"#);
            for _ in 0..300 {
                if home.join("finish").exists(){
                    println!("{}",r#"{"method":"account/login/completed","params":{"loginId":"test","success":true}}"#);
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            return;
        }
        let ans=if msg.contains("rateLimits/read"){
''').replace('if cmd=="login" {',r'''
    if cmd=="login" {
        eprintln!("If needed: https://auth.openai.com/oauth/authorize?state=mecode-test&client_id=fixture");
        for _ in 0..300 {
            if home.join("finish").exists(){break;}
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
''')

def check(page, folder, _url):
    root=folder.parent/"profile"
    shots=Path("target/login-link-0112")
    shots.mkdir(parents=True,exist_ok=True)
    page.set_default_timeout(10000)
    errors=[]
    page.on("pageerror",lambda e: errors.append(str(e)))
    page.locator("#chat-mode").wait_for(state="attached")
    def wait(expr):
        for _ in range(120):
            if page.evaluate(expr): return
            page.wait_for_timeout(100)
        raise AssertionError((expr,errors,page.locator(".ca-status").all_text_contents()))
    wait("typeof connected!=='undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    page.evaluate("""()=>{
        const real=settingInvoke;
        window.copyOK=true;window.openOK=true;window.calls=[];
        settingInvoke=async (cmd,args)=>{
          if(cmd==='copy_login_link'||cmd==='settings_open_url'){
            if(args.url!=='https://auth.openai.com/oauth/authorize?state=mecode-test&client_id=fixture') throw Error('unexpected URL');
            window.calls.push(cmd);
            if(cmd==='copy_login_link'?!copyOK:!openOK)throw Error('test failure');
            return;
          }
          return real(cmd,args);
        };
        chooseDesign('orbit');
    }""")
    page.keyboard.press("Control+Shift+u")
    page.locator(".ca-page").wait_for()
    page.get_by_role("button",name="Добавить аккаунт",exact=True).click()
    page.fill(".ca-editor input[name=name]","Тест")
    page.click(".ca-editor button[type=submit]")
    notice=page.locator("#ca-notice")
    tools=page.locator(".ca-login-tools")
    tools.wait_for()
    expected="Ссылка скопирована в буфер обмена"
    wait("calls.length===2")
    assert page.evaluate("calls")==["copy_login_link","settings_open_url"]
    assert notice.inner_text()==expected
    page.get_by_role("button",name="Действия с аккаунтом · Тест",exact=True).click()
    assert page.locator(".pop-menu").get_by_role("menuitem",name="Удалить…",exact=True).is_disabled()
    page.keyboard.press("Escape")
    assert notice.evaluate("el=>el.matches(':popover-open') && el.getBoundingClientRect().bottom>=innerHeight-60")
    assert "mecode-test" not in page.locator("body").inner_text()
    page.screenshot(path=str(shots/"login.png"))
    page.set_viewport_size({"width":640,"height":540})
    assert notice.evaluate("el=>el.getBoundingClientRect().left>=0 && el.getBoundingClientRect().right<=innerWidth")
    assert tools.evaluate("el=>el.scrollWidth<=el.clientWidth+1")
    page.screenshot(path=str(shots/"small.png"))
    tools.get_by_role("button",name="Скопировать ссылку").click()
    tools.get_by_role("button",name="Открыть в браузере").click()
    wait("calls.length===4")
    assert page.evaluate("calls")==["copy_login_link","settings_open_url"]*2
    homes=list((root/"cli-accounts"/"codex").iterdir())
    assert len(homes)==1
    (homes[0]/"finish").touch()
    tools.wait_for(state="hidden")
    page.locator(".ca-status").filter(has_text="Аккаунт подключён").wait_for()
    def relog():
        page.get_by_role("button",name="Действия с аккаунтом · Основной",exact=True).click()
        page.locator(".pop-menu").get_by_role("menuitem",name="Сменить вход",exact=True).click()
        page.locator("dialog.chat-confirm").get_by_role("button",name="Продолжить").click()
        tools.wait_for()
    def finish():
        (root/"main"/"finish").touch()
        page.locator(".ca-status").filter(has_text="Codex подтвердил").wait_for()
        tools.wait_for(state="hidden")
        (root/"main"/"finish").unlink()
    page.evaluate("()=>{window.calls=[];window.copyOK=false;}")
    relog()
    wait("calls.length===2")
    assert "Не удалось скопировать" in notice.inner_text()
    assert page.evaluate("calls")==["copy_login_link","settings_open_url"]
    page.evaluate("()=>{window.copyOK=true;}")
    tools.get_by_role("button",name="Скопировать ссылку").click()
    wait("document.getElementById('ca-notice').innerText.startsWith('Ссылка скопирована')")
    finish()
    page.evaluate("()=>{window.calls=[];window.openOK=false;}")
    relog()
    wait("document.getElementById('ca-notice').innerText.includes('Браузер не открылся')")
    assert expected in notice.inner_text()
    finish()
    (root/"main"/"legacy").touch()
    page.evaluate("()=>{window.calls=[];window.openOK=true;}")
    relog()
    wait("calls.length===1")
    assert page.evaluate("calls")==["copy_login_link"]
    finish()
    assert not errors,errors
    assert "mecode-test" not in (root/"cli-accounts.json").read_text(encoding="utf-8")
    print("Codex only: isolated sign-in, duplicate URL, callback matching, bottom toast, manual retry, failures and legacy CLI OK")

if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run(codex_cli=FIXTURE, executable=os.environ["MECODE_TEST_EXE"])
