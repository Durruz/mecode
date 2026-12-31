"""Offline desktop check. The Codex fixture records only synthetic test messages."""
import os
import browser_smoke
from accounts_codex_smoke import CLI

FIXTURE = CLI.replace('fs::write(home.join("test-message"),text).unwrap();', r'''
        fs::write(home.join("test-message"),&text).unwrap();
        if text.contains("FILE_CHECK") {
            let args=env::args().collect::<Vec<_>>();
            let image=&args[args.iter().position(|a|a=="-i").unwrap()+1];
            assert!(fs::read(image).unwrap().starts_with(b"\x89PNG"));
            fs::write(home.join("image-flag"),"ok").unwrap();
            let file = env::current_dir().unwrap().join("fixture-created.txt");
            assert!(file.parent().unwrap().parent() == home.parent().unwrap().parent());
            fs::write(&file,"created").unwrap();
        }
        if text.contains("EDIT_CHECK") {
            let file=env::current_dir().unwrap().join("fixture-created.txt");
            assert!(file.parent().unwrap().parent() == home.parent().unwrap().parent());
            assert_eq!(fs::read_to_string(&file).unwrap(),"created");
            fs::write(&file,"edited").unwrap();
        }
        println!("{}",r#"{"type":"thread.started","thread_id":"00000000-0000-4000-8000-000000000001"}"#);
        if text.contains("SIMULATE_ERROR") {
            println!("{}",r#"{"type":"turn.failed","error":{"message":"Local test error"}}"#);
            std::process::exit(1);
        }
        if text.contains("SIMULATE_COMPACTION"){
            println!("{}",r#"{"type":"item.completed","item":{"type":"context_compaction"}}"#);
        }
        if text.contains("SIMULATE_QUESTION") {
            println!("{}",r#"{"type":"item.completed","item":{"type":"agent_message","text":"```mecode-question\n{\"question\":\"Какой цвет?\",\"options\":[\"Синий\",\"Зелёный\"]}\n```"}}"#);
            println!("{}",r#"{"type":"turn.completed","usage":{}}"#);
            return;
        }
''')

def check(page, folder, _url):
    errors=[]
    page.on("pageerror",lambda e: errors.append(str(e)))
    page.set_default_timeout(12000)
    page.locator("#chat-mode").wait_for(state="attached")
    # Политика окна запрещает eval, на котором держится wait_for_function.
    for _ in range(150):
        if page.evaluate("typeof connected !== 'undefined' && connected"):
            break
        page.wait_for_timeout(100)
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    assert page.evaluate("folder=>createQuickChat(folder)",str(folder))
    assert page.evaluate("changeComposerTarget('codex')")
    base=folder.parent/"profile"
    home=base/"main"
    delivered=0
    def wait(fn):
        for _ in range(150):
            if fn():return
            page.wait_for_timeout(80)
        raise AssertionError((errors,page.locator("body").inner_text()[-430:]))
    def preview(text,plan=False,files=None):
        return page.evaluate("v=>settingInvoke('codex_request',{op:{action:'preview',id:activeId,...v}})",{"text":text,"plan":plan,"files":files or []})
    def send(text,plan=False,files=None):
        nonlocal delivered
        data=preview(text,plan,files)
        assert data["counts"][1]==len(data["text"])==sum(data["parts"]),data
        page.evaluate("v=>request(roomPath(activeId,'/messages'),'POST',v)",{"text":text,"plan":plan,"attachments":[f["id"] for f in files or []]})
        capture=home/"test-message"
        wait(lambda:capture.is_file() and text in capture.read_text(encoding="utf-8"))
        wait(lambda:page.evaluate("!rooms.get(activeId).busy?.includes('codex')"))
        actual=capture.read_text(encoding="utf-8")
        assert actual==data["text"],(data["text"],actual)
        delivered+=1
        return actual
    def settings(mode):
        page.evaluate("openSettings('context')")
        select=page.locator("#codex-prompt-mode")
        select.wait_for()
        select.select_option(mode)
        wait(lambda:page.evaluate("async m=>(await request('/api/settings')).provider_options.codex_prompt_mode===m",mode))
        wait(lambda:select.is_enabled())
        page.keyboard.press("Escape")
        page.locator("#settings-dialog").wait_for(state="hidden")

    assert preview("тест")["mode"]=="smart"
    first=send("первое сообщение")
    assert 'mecode-question' in first and 'ComfyUI' not in first
    assert send("привет")=="привет"
    assert send("третье")=="третье"
    assert "Режим плана" in send("план",True)
    assert "mecode-image" in send("Нарисуй картину")
    assert send("Нарисуй картину ещё раз")=="Нарисуй картину ещё раз"
    page.evaluate("saveCoreSettings({custom_instructions:'RULE_1'})")
    assert "RULE_1" in send("новые правила")
    assert send("тот же запрос")=="тот же запрос"
    page.evaluate("saveCoreSettings({custom_instructions:''})")
    assert "больше не действуют" in send("удалено")
    assert send("после удаления")=="после удаления"
    assert send("SIMULATE_QUESTION")=="SIMULATE_QUESTION"
    page.get_by_text("Какой цвет?",exact=True).first.wait_for()
    print("smart, plan, image, changed instructions and question UI OK",flush=True)
    page.locator("#draft").fill("Проверь, что изменилось в проекте")
    page.click("#tools-toggle")
    page.click("#preview-codex")
    page.locator(".cp-preview pre").wait_for()
    assert page.locator(".cp-preview pre").inner_text()==page.locator("#draft").input_value()
    page.wait_for_timeout(320)
    page.screenshot(path="target/codex-preview.png")
    page.keyboard.press("Escape")
    assert page.locator("#draft").input_value()=="Проверь, что изменилось в проекте"
    page.evaluate("openSettings('context')")
    page.locator(".ctx-saved [role=row]").nth(2).wait_for()
    page.screenshot(path="target/codex-settings.png")
    budget=page.locator("#handoff-budget")
    assert budget.input_value()=="4000"
    for limit in [1000,0,4000]:
        budget.select_option(str(limit))
        wait(lambda:page.evaluate("async n=>(await request('/api/settings')).provider_options.handoff_chars===n",limit))
        wait(lambda:budget.is_enabled())
    original=page.evaluate("({width:innerWidth,height:innerHeight})")
    page.set_viewport_size({"width":640,"height":540})
    page.wait_for_timeout(240)
    assert page.locator(".ctx-saved").evaluate("el=>el.scrollWidth<=el.clientWidth+1")
    page.set_viewport_size(original)
    page.keyboard.press("Escape")
    page.locator("#settings-dialog").wait_for(state="hidden")
    assert preview("файл",files=[{"name":"test.txt"}])["approximate"]
    files=page.evaluate("""async ()=>{
      const png=await new Promise(resolve=>document.createElement('canvas').toBlob(resolve));
      const files=[new File(['test'],'proof.txt'),new File([png],'proof.png',{type:'image/png'})];
      return await Promise.all(files.map(f=>uploadCopy(activeId,f,{},crypto.randomUUID())));
    }""")
    uploaded=send("FILE_CHECK",files=files)
    assert "proof.txt" in uploaded and "proof.png" in uploaded
    assert (home/"image-flag").is_file()
    assert (folder/"fixture-created.txt").read_text()=="created"
    assert send("EDIT_CHECK")=="EDIT_CHECK"
    assert (folder/"fixture-created.txt").read_text()=="edited"
    settings("standard")
    legacy=send("как раньше")
    assert all(x in legacy for x in ["Глобальные инструкции пользователя не заданы","mecode-question","Ответь как Codex"])
    settings("clean")
    assert send("без обёртки")=="без обёртки"
    settings("standard")
    restored=send("восстановить стандартный")
    assert restored.count("mecode-question")==1 and "ComfyUI" in restored
    assert "ComfyUI" not in send("стандартный второй")
    settings("smart")
    assert "mecode-question" in send("снова умный")
    assert send("SIMULATE_ERROR")=="SIMULATE_ERROR"
    assert preview("повтор")["fallback"]
    assert "mecode-question" in send("повтор")
    assert send("SIMULATE_COMPACTION")=="SIMULATE_COMPACTION"
    assert "mecode-question" in send("восстановить")
    page.evaluate("""async()=>{
      const msg=Array.from(messagesFor(activeId).values()).findLast(m=>m.kind==="chat" && m.author==="user" && m.text.includes("восстановить"));
      await settingInvoke("codex_request",{op:{action:"pin",id:activeId,seq:msg.seq,enabled:true}});
    }""")
    page.evaluate("request(roomPath(activeId,'/compact'),'POST',{summary:'TEST_SUMMARY'})")
    compacted=send("после сжатия")
    assert "TEST_SUMMARY" in compacted and "mecode-question" in compacted and "Закреплённая цитата" in compacted
    assert send("продолжай")=="продолжай"
    page.evaluate("request(roomPath(activeId,'/clear-context'),'POST',{})")
    cleared=send("после очистки")
    assert "TEST_SUMMARY" not in cleared and "mecode-question" in cleared and "Закреплённая цитата" not in cleared
    print("preview, modes, errors, compaction and clear OK",flush=True)
    def account(action,**fields):
        return page.evaluate("op=>settingInvoke('cli_accounts',{provider:'codex',op})",dict(action=action,**fields))
    profile=account("add",name="Запасной")["created"]
    account("login",id=profile)
    account("select",id=profile)
    home=base/"cli-accounts"/"codex"/profile
    assert "mecode-question" in send("новый профиль")
    assert send("второй профиль")=="второй профиль"
    for i in range(1,51):
        text="Проверка "+str(i).zfill(2)
        assert send(text)==text
    stats=page.evaluate("settingInvoke('context_request',{op:{action:'savings'}})")["codex"]
    for turns,spared,sent in stats:
        assert turns==delivered-1 and spared>sent>0,(stats,delivered)
    page.evaluate("""async()=>{
      const msg=Array.from(messagesFor(activeId).values()).findLast(m=>m.kind==="chat" && m.author==="user");
      const op=enabled=>settingInvoke("codex_request",{op:{action:"pin",id:activeId,seq:msg.seq,enabled}});
      if(!(await op(true)).includes(msg.seq))throw Error("pin did not persist");
      if((await op(false)).includes(msg.seq))throw Error("pin did not clear");
    }""")
    assert not errors,errors
    print("Codex only, offline.",delivered,"matching previews incl. 50 consecutive raw messages. Stats",stats,flush=True)

if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run(codex_cli=FIXTURE,executable=os.environ["MECODE_TEST_EXE"])
