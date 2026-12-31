"""Exercise streaming, the context panel and CLI fallback in isolated WebView2."""
import json
import os
from pathlib import Path
from statistics import median
import browser_smoke

CLI = r'''
use std::{io::{self,BufRead,Read},fs,env,path::PathBuf,time::{Duration,SystemTime,UNIX_EPOCH},thread::sleep};
fn now()->u128{SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()}
fn wait(ms:u64){sleep(Duration::from_millis(ms));}
fn main(){
    let home=PathBuf::from(env::var_os("CODEX_HOME").unwrap());
    let cmd=env::args().nth(1).unwrap_or_default();
    if cmd=="exec" {
        let mut text=String::new();
        io::stdin().read_to_string(&mut text).unwrap();
        println!(r#"{{"type":"thread.started","thread_id":"thread"}}"#);
        if text.contains("CLI_FAILED") {
            println!("{}",r#"{"type":"turn.failed","error":{"message":"Offline failure"}}"#);
            std::process::exit(1);
        }
        wait(30);
        let first=now();
        wait(320);
        println!(r#"{{"type":"item.completed","item":{{"type":"agent_message","text":"FIRST{} END"}}}}"#,first);
        println!("{}",r#"{"type":"turn.completed","usage":{"input_tokens":5000,"output_tokens":400}}"#);
        return;
    }
    if cmd!="app-server" {println!("codex-fixture");return;}
    for msg in io::stdin().lock().lines().map_while(Result::ok) {
        let Some((_,tail))=msg.split_once("\"id\":") else {continue};
        let id=tail.chars().take_while(char::is_ascii_digit).collect::<String>();
        let response=|s:&str|println!(r#"{{"id":{},"result":{}}}"#,id,s);
        if msg.contains("thread/start") || msg.contains("thread/resume") {
            let mode=if home.join("deny-write").exists(){"readOnly"}
                else if msg.contains("danger-full-access"){"dangerFullAccess"}
                else if msg.contains("read-only"){"readOnly"}else{"workspaceWrite"};
            let auto=msg.contains("on-request");
            response(&format!(r#"{{"thread":{{"id":"thread"}},"approvalPolicy":"{}","approvalsReviewer":"{}","sandbox":{{"type":"{}"}}}}"#,
                if auto {"on-request"} else {"never"},if auto {"auto_review"} else {"user"},mode));
        }else if msg.contains("turn/start"){
            assert!(!home.join("deny-write").exists(), "unexpected turn after sandbox mismatch");
            if msg.contains("localImage") {fs::write(home.join("image-flag"),"ok").unwrap();}
            response(r#"{"turn":{"id":"a"}}"#);
            wait(30);
            let first=now();
            println!(r#"{{"method":"item/agentMessage/delta","params":{{"threadId":"thread","turnId":"a","delta":"FIRST{}"}}}}"#,first);
            println!(r#"{{"method":"item/agentMessage/delta","params":{{"threadId":"thread","turnId":"a","delta":" MID"}}}}"#);
            wait(320);
            println!(r#"{{"method":"item/completed","params":{{"threadId":"thread","turnId":"a","item":{{"type":"agentMessage","text":"FIRST{} MID END"}}}}}}"#,first);
            println!(r#"{{"method":"thread/tokenUsage/updated","params":{{"threadId":"thread","turnId":"a","tokenUsage":{{"modelContextWindow":258400,"total":{{"totalTokens":{}}},"last":{{"totalTokens":35700,"inputTokens":31500,"cachedInputTokens":20900,"outputTokens":4200,"reasoningOutputTokens":1500}}}}}}}}"#,first);
            println!(r#"{{"method":"turn/completed","params":{{"threadId":"thread","turn":{{"id":"a","status":"completed"}}}}}}"#);
        }else if msg.contains("rateLimits/read"){
            response(r#"{"rateLimits":{"primary":{"usedPercent":15}}}"#);
        }else if msg.contains("model/list"){
            response(r#"{"data":[{"id":"test","isDefault":true}]}"#);
        }else{response(r#"{"config":{}}"#);}
    }
}
'''

def check(page, folder, _url):
    errors=[]
    page.on("pageerror",lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    page.locator("#chat-mode").wait_for(state="attached")
    def wait(expr):
        for _ in range(150):
            if page.evaluate(expr): return
            page.wait_for_timeout(50)
        raise AssertionError((expr,errors))
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    assert page.evaluate("folder=>createQuickChat(folder)",str(folder))
    assert page.evaluate("changeComposerTarget('codex')")
    page.wait_for_timeout(450)
    for mode in ("full","edits","auto","read"):
        page.evaluate("mode=>persistAgent(activeId,'codex',{...rooms.get(activeId).agents.codex,permission:mode})",mode)
        samples=[]
        for i in range(6):
            page.locator("#draft").fill(f"Привет, проверь проект {mode} {i}")
            row = page.evaluate(r"""async ()=>{
                const started=Date.now();
                const times=await new Promise(resolve=>{
                    let seen,lag,mid=false;
                    const observer=new MutationObserver(()=>{
                        const token=document.body.textContent.match(/FIRST(\d{13})( MID)?( END)?/g)?.at(-1);
                        if (!token || Number(token.slice(5,18)) < started) return;
                        seen ??= Date.now()-started;
                        lag ??= Date.now()-Number(token.slice(5,18));
                        if (token.endsWith(' MID')) mid=true;
                        if (token.endsWith(' END')) {
                            observer.disconnect();
                            resolve([seen,lag,Date.now()-started,mid]);
                        }
                    });
                    observer.observe(document.body,{subtree:true,childList:true,characterData:true});
                    document.querySelector('#draft').form.requestSubmit();
                    setTimeout(()=>{observer.disconnect();resolve(null)},7000);
                });
                return times;
            }""")
            assert row,(mode,errors,page.locator("body").inner_text()[-600:])
            wait("!rooms.get(activeId).busy.includes('codex') && !sending.has(activeId)")
            if not os.getenv("MECODE_BASELINE"):
                assert row[3],("missing coalesced preview",mode,row)
            samples.append(row[:3])
        print(mode,"[first DOM, delta to DOM, final DOM] ms",samples,"warm median",list(map(median,zip(*samples[1:]))),flush=True)
        if not os.getenv("MECODE_BASELINE"):
            assert all(sample[0]<sample[2] for sample in samples)
    if os.getenv("MECODE_BASELINE"): return
    page.evaluate("""async ()=>{
      const png=await new Promise(resolve=>document.createElement('canvas').toBlob(resolve));
      const file=await uploadCopy(activeId,new File([png],"тест.png",{type:"image/png"}),{},crypto.randomUUID());
      await request(roomPath(activeId,"/messages"),"POST",{text:"Опиши",attachments:[file.id]});
    }""")
    # The turn lasts 350 ms, so its busy state is easy to miss. Attachment paths appear only in this turn.
    wait("rooms.get(activeId).context.codex.prompt_chars[3] > 0")
    wait("!rooms.get(activeId).busy.includes('codex')")
    assert (folder.parent/"profile"/"main"/"image-flag").is_file()
    ctx=page.evaluate("rooms.get(activeId).context.codex")
    assert ctx["used"]==35700 and ctx["breakdown"]["reasoning"]==1500 and ctx["prompt_chars"][3]>0,ctx
    assert page.evaluate("async ()=> (await request('/api/rooms')).find(r=>r.id===activeId).context.codex") == ctx
    panel=page.locator("#composer-context-panel")
    page.locator("#context-toggle").click()
    panel.wait_for()
    counts=[int("".join(ch for ch in title if ch.isdigit())) for title in panel.locator(".context-count").evaluate_all("items=>items.map(e=>e.title)")]
    # Последняя строка — свободное место: порога автосжатия у Codex здесь нет.
    assert counts==[20900,10600,1500,2700,ctx["window"]-35700],counts
    assert "Использовано: 14 %" in panel.inner_text()
    panel.locator("summary").click()
    # Блок раскрывается плавно, на медленной машине текст появляется не сразу.
    panel.get_by_text("Пути вложений").first.wait_for()
    page.evaluate("renderContext()")
    assert panel.locator("details").evaluate("el=>el.open")
    output=Path("target/qa0113")
    output.mkdir(exist_ok=True,parents=True)
    for theme in ("dark","light"):
        page.evaluate("mode=>{settingsPreferences.colorMode=mode;applyColorMode()}",theme)
        for width,height,scale in [(1280,800,1),(860,700,1.25),(640,540,1.25),(390,640,1)]:
            page.set_viewport_size({"width":width,"height":height})
            page.evaluate("z=>document.documentElement.style.zoom=z",scale)
            page.wait_for_timeout(240)
            geom=panel.evaluate("""p=>{const r=p.getBoundingClientRect();
              return [p.scrollWidth-p.clientWidth,r.left,r.top,innerWidth-r.right,innerHeight-r.bottom]}""")
            assert geom[0]<=1 and min(geom[1:])>=-1,(theme,width,geom)
            if width in (1280,640):
                panel.screenshot(path=str(output/f"context-{theme}-{width}.png"),animations="disabled")
    page.keyboard.press("Escape")
    panel.wait_for(state="hidden")

    # A mode change forces a new server. The server confirms only read access,
    # so the first (and only) delivery should go to exec. Its reported total
    # includes earlier turns. Use the rollout's per-turn and last-call values.
    profile=folder.parent/"profile"
    home=profile/"main"
    (home/"deny-write").touch()
    day=home/"sessions"/"2026"/"01"/"01"
    day.mkdir(parents=True)
    records=[
        {"type":"event_msg","payload":{"type":"task_started"}},
        {"type":"token_usage_record","payload":{"turn_token_usage":{
            "input_tokens":170,"cached_input_tokens":100,"output_tokens":23}}},
        {"type":"event_msg","payload":{"type":"token_count","info":{
            "model_context_window":1000,"last_token_usage":{
                "input_tokens":90,"output_tokens":13,"total_tokens":103}}}},
    ]
    (day/"rollout-thread.jsonl").write_text("\n".join(map(json.dumps,records)),encoding="utf-8")
    page.evaluate("persistAgent(activeId,'codex',{...rooms.get(activeId).agents.codex,permission:'auto'})")
    def cli_turn(text):
        log=profile/"tokens.jsonl"
        size=log.stat().st_size
        page.evaluate("text=>request(roomPath(activeId,'/messages'),'POST',{text})",text)
        for _ in range(150):
            if log.stat().st_size>size: break
            page.wait_for_timeout(50)
        assert log.stat().st_size>size
        wait("!rooms.get(activeId).busy.includes('codex')")
        return json.loads(log.read_text(encoding="utf-8").splitlines()[-1])
    entry=cli_turn("CLI_OK")
    assert [entry[k] for k in ("input_tokens","cache_read_tokens","output_tokens")]==[70,100,23],entry
    snapshot=page.evaluate("rooms.get(activeId).context.codex")
    assert snapshot["used"]==103 and snapshot["window"]==1000 and snapshot["prompt_chars"][0]==6,snapshot
    assert not cli_turn("CLI_FAILED")["exact"]
    assert page.evaluate("rooms.get(activeId).context.codex")==snapshot
    print("PASS context panel, image, mode mismatch, resumed CLI totals and failed turn",flush=True)
    assert not errors,errors

if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run(codex_cli=CLI,codex_server=True,
                      executable=os.getenv("MECODE_TEST_EXE","desktop/target/release/mecode.exe"))
