"""Панель контекста Claude, кнопка «Ускорение» и её отсутствие у моделей без поддержки. Без сети и модели."""
import json
import os
from pathlib import Path

import browser_smoke
from claude_fixture import INPUT

MODELS = [
    {"value":"default","resolvedModel":"claude-opus-5-6","displayName":"Default"},
    {"value":"opus","resolvedModel":"claude-opus-5-6","displayName":"Opus 5.6"},
    {"value":"fable","resolvedModel":"claude-fable-5-2","displayName":"Fable 5.2","supportsFastMode":True},
    {"value":"claude-opus-5-5","resolvedModel":"claude-opus-5-5","displayName":"Opus 5.5","supportsFastMode":True},
]
# Всё, кроме переписки, занимает 34 500 токенов.
FIXED = [("system_prompt",3000,"used"),("system_tools",17000,"used"),("mcp_tools",3200,"used"),("mcp_instructions",500,"used"),
         ("system_tools_deferred",16000,"deferred"),("mcp_tools_deferred",33500,"deferred"),
         ("memory_files",2100,"used"),("custom_agents",400,"used"),("skills",8300,"used")]
LISTS = {"mcpTools":[{"name":f"mcp__docs__tool_{i}","serverName":"docs","tokens":100+i,"isLoaded":i<3} for i in range(40)],
         "skills":{"skillFrontmatter":[{"name":f"навык-{i}","tokens":70+i} for i in range(12)]}}

def reply(ident, body):
    return json.dumps({"type":"control_response","response":{"subtype":"success","request_id":ident,"response":body}}, ensure_ascii=False)

CONTEXT = json.dumps([{"id":i,"name":i,"tokens":n,"kind":k} for i,n,k in FIXED])[1:-1]
CLI = r'''
use std::{io::Write,fs::{self,OpenOptions},env,thread::sleep,time::Duration,path::PathBuf};
fn home()->PathBuf{env::current_exe().unwrap().parent().unwrap().to_path_buf()}
fn log(name:&str,args:&[String]){
    let mut f=OpenOptions::new().create(true).append(true).open(home().join(name)).unwrap();
    writeln!(f,"pid={} {}",std::process::id(),args.join(" ").replace('\n'," ")).unwrap();
}
fn used()->u64{fs::read_to_string(home().join("used")).ok().and_then(|n|n.trim().parse().ok()).unwrap_or(333298)}
fn main(){
    let args=env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a|a=="haiku") || !args.iter().any(|a|a=="-p") {return;}
    for ask in asks() {
        match ask {
            Ask::Turn(text)=>turn(&args,&text),
            // Отдельный запуск ради разбивки тоже начинается с initialize, а спрашивают в нём последнее.
            Ask::Catalog(id)=>if id=="mecode-models" {println!("{}",r#"CATALOG"#)},
            Ask::Context(id)=>{
                log("context.log",&args);
                sleep(Duration::from_millis(400));
                if home().join("fail").exists() {std::process::exit(1);}
                let total=used()+2;
                println!("{}",r#"REPLY"#.replace("@ID@",&id).replace("424242",&(total-34500).to_string()).replace("434343",&total.to_string()));
            }
        }
    }
}
fn turn(args:&[String],text:&str){
    log("turn.log",args);
    println!("{}",r#"{"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"}"#);
    if text.starts_with("/compact") {
        println!("{}",r#"{"type":"system","subtype":"status","status":"compacting"}"#);
        sleep(Duration::from_millis(900));
        println!(r#"{{"type":"system","subtype":"compact_boundary","compact_metadata":{{"pre_tokens":{},"post_tokens":7500}}}}"#,used()+2);
        fs::write(home().join("used"),"41998").unwrap();
        println!("{}",r#"{"type":"result","is_error":false,"result":"","modelUsage":{}}"#);
        return;
    }
    if text.contains("SLOW") {
        println!(r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","id":"t","name":"Read","input":{{"file_path":"a.txt"}}}}],"usage":{{"input_tokens":2,"cache_read_input_tokens":{},"output_tokens":9}}}}}}"#,used());
        sleep(Duration::from_millis(2500));
    }
    println!(r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"Готово"}}],"usage":{{"input_tokens":2,"cache_read_input_tokens":{},"output_tokens":9}}}}}}"#,used());
    println!("{}",r#"{"type":"result","is_error":false,"modelUsage":{"m":{"contextWindow":1000000}}}"#);
}
'''.replace("REPLY",reply("@ID@",{"categories":["PARTS",{"id":"messages","name":"messages","tokens":424242,"kind":"used"}],
                                     "totalTokens":434343,"rawMaxTokens":633000,"autoCompactThreshold":600000,"isAutoCompactEnabled":True,**LISTS})
              .replace('"PARTS"',CONTEXT)).replace(
    "CATALOG",reply("mecode-models",{"models":MODELS,"fast_mode_state":"off","fast_mode_disabled_reason":"sdk_opt_in_required"})) + INPUT

def check(page, folder, _url):
    errors=[]
    page.on("pageerror",lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    def wait(expr):
        for _ in range(150):
            if page.evaluate(expr): return
            page.wait_for_timeout(50)
        raise AssertionError((expr,errors))
    home=folder.parent
    def log(name):
        path=home/name
        return path.read_text(encoding="utf-8").splitlines() if path.exists() else []
    def settings():
        return page.evaluate("rooms.get(activeId).agents.claude")
    def turn(text):
        count=len(log("turn.log"))
        page.evaluate("text=>request(roomPath(activeId,'/messages'),'POST',{text})",text)
        for _ in range(150):
            if len(log("turn.log"))>count: break
            page.wait_for_timeout(50)
        wait("!rooms.get(activeId).busy.includes('claude')")
        return log("turn.log")[-1]
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    assert page.evaluate("folder=>createQuickChat(folder)",str(folder))
    assert page.evaluate("changeComposerTarget('claude')")
    wait("modelCatalog?.claude?.some(m=>m.fast)")
    fast=page.locator("#fast-toggle")
    out=Path("target/qa0114")
    out.mkdir(exist_ok=True,parents=True)

    # Модель по умолчанию ускорение не поддерживает: кнопки нет, в списке отмечены только подходящие модели.
    assert fast.is_hidden()
    def pick(model):
        page.click("#model-toggle")
        wait("!!modelEdit && !modelEdit.loading && !agentWritePending")
        page.click(f'.model-option[data-model="{model}"]')
        wait("!agentWritePending")
        assert settings()["model"]==model
    pick("claude-opus-5-6")
    assert page.locator("#fast-option").is_hidden() and fast.is_hidden()
    marked=page.evaluate("[...document.querySelectorAll('.model-option:has(.model-fast)')].map(e=>e.dataset.model)")
    assert sorted(marked)==["claude-fable-5-2","claude-opus-5-5"],marked
    # Новые модели стоят первыми, а не после прежних.
    order=page.evaluate("[...document.querySelectorAll('.model-option')].map(e=>e.dataset.model)")
    assert order[:4]==["auto","","claude-opus-5-6","claude-sonnet-5-6"] and len(order)==len(set(order)),order
    page.locator("#model-options").evaluate("el=>el.scrollTop=0")
    page.wait_for_timeout(250)
    page.locator("#composer-model-panel").screenshot(path=str(out/"models.png"))
    page.keyboard.press("Escape")
    assert "fastMode" not in turn("Без ускорения")

    pick("claude-opus-5-5")
    assert page.locator("#fast-option").is_visible()
    page.keyboard.press("Escape")
    assert fast.is_visible() and fast.get_attribute("aria-pressed")=="false" and not settings()["fast"]
    fast.click()
    wait("rooms.get(activeId).agents.claude.fast && !agentWritePending")
    assert fast.get_attribute("aria-pressed")=="true" and "включено" in fast.get_attribute("title")
    flags=turn("С ускорением")
    assert '{"autoCompactWindow":633000,"fastMode":true}' in flags and "disableAllHooks" not in flags,flags
    fast.press("Space")
    wait("!rooms.get(activeId).agents.claude.fast && !agentWritePending")
    assert "fastMode" not in turn("Снова обычная скорость")
    fast.click()
    wait("rooms.get(activeId).agents.claude.fast && !agentWritePending")
    print("PASS fast button only for confirmed models",flush=True)

    # Панель контекста. Без открытого процесса разбивку считает отдельный запуск CLI без хуков, MCP и записи сессии.
    def option(**values):
        page.evaluate("values=>request('/api/settings','PATCH',{provider_options:values})",values)
    def rows():
        return page.evaluate("""()=>{const list=[...document.querySelectorAll('#composer-context-panel .context-rows > :is(dt,dd)')].map(e=>e.innerText.trim().replace(/\\s/g,' '));
          const out={};for(let i=0;i<list.length;i+=3)out[list[i]]=[list[i+1],list[i+2]];return out}""")
    option(claude_keep_open=False)
    turn("Отдельный запуск")
    panel=page.locator("#composer-context-panel")
    assert not log("context.log")
    page.click("#context-toggle")
    panel.wait_for()
    assert "Считаем" in panel.inner_text()
    panel.locator(".context-messages i").wait_for()
    text=" ".join(panel.inner_text().split())
    for part in ("Контекст","Использовано: 33 %","333,3 тыс. / 1 млн","Автосжатие при","Claude раньше создаёт сводку"):
        assert part in text,(part,text)
    table=rows()
    assert list(table)==["Сообщения","Системные инструменты","Skills","Инструменты MCP","Системный промпт","CLAUDE.md и память",
        "Инструкции MCP-сервера","Помощники","Буфер автосжатия","Свободное место",
        "Инструменты MCP (отложенная загрузка)","Системные инструменты (отложенная загрузка)"],table
    # Сжатие начинается на 600 тыс., но показываем полное окно модели: занятое, буфер и свободное складываются в миллион.
    assert table["Сообщения"]==["298,8 тыс.","29,9 %"] and table["Буфер автосжатия"]==["400 тыс.","40,0 %"],table
    assert table["Свободное место"]==["266,7 тыс.","26,7 %"] and table["Инструменты MCP (отложенная загрузка)"]==["33,5 тыс.","—"],table
    lists=[" ".join(t.split()) for t in panel.locator(".context-list summary").all_inner_texts()]
    assert lists[:3]==["Инструменты MCP 3","Skills 12","Инструменты MCP (отложенная загрузка) 37"],lists
    assert len(lists)==4 and lists[3].startswith("Что отправил Mecode"),lists
    panel.locator(".context-list summary").nth(1).click()
    assert panel.locator(".context-list").nth(1).locator("li").count()==12
    page.screenshot(path=str(out/"context-lists.png"),animations="disabled")
    panel.locator(".context-list summary").nth(1).click()
    flags=log("context.log")[0]
    for flag in ('"disableAllHooks":true',"--strict-mcp-config","--no-session-persistence","--no-chrome","--resume 11111111"):
        assert flag in flags,(flag,flags)
    page.keyboard.press("Escape")
    page.click("#context-toggle")
    panel.locator(".context-messages i").wait_for()
    page.wait_for_timeout(200)
    assert len(log("context.log"))==1,"повторное открытие не запускает подсчёт заново"
    print("PASS context menu breakdown and lists",flush=True)

    for theme in ("dark","light"):
        page.evaluate("mode=>{settingsPreferences.colorMode=mode;applyColorMode()}",theme)
        for width,height,scale in [(1280,800,1),(860,700,1.25),(640,540,1.25),(390,640,1)]:
            page.set_viewport_size({"width":width,"height":height})
            page.evaluate("z=>document.documentElement.style.zoom=z",scale)
            page.wait_for_timeout(240)
            geom=panel.evaluate("""p=>{const r=p.getBoundingClientRect();
              return [p.scrollWidth-p.clientWidth,r.left,r.top,innerWidth-r.right,innerHeight-r.bottom]}""")
            assert geom[0]<=1 and min(geom[1:])>=-1,(theme,width,geom)
            # Кнопки нижней строки не вылезают за поле ввода и не накрывают друг друга.
            boxes=page.evaluate("""()=>{const f=document.querySelector('.composer-footer').getBoundingClientRect();
              return [...document.querySelectorAll('.composer-footer button')].filter(b=>b.offsetParent)
                .map(b=>{const r=b.getBoundingClientRect();return [b.id,r.left-f.left,f.right-r.right,r.left,r.right,r.top,r.bottom]})}""")
            assert all(b[1]>=-1 and b[2]>=-1 for b in boxes),(theme,width,boxes)
            for i,a in enumerate(boxes):
                for b in boxes[i+1:]:
                    assert min(a[4],b[4])-max(a[3],b[3])<=1 or min(a[6],b[6])-max(a[5],b[5])<=1,(theme,width,a,b)
            assert fast.is_visible()
            page.screenshot(path=str(out/f"context-{theme}-{width}.png"),animations="disabled")
    page.evaluate("document.documentElement.style.zoom=1")
    page.set_viewport_size({"width":1280,"height":800})

    # Шкала идёт за агентом посреди хода, а после ответа панель сама обновляет разбивку, спрашивая открытый процесс.
    option(claude_keep_open=True)
    (home/"used").write_text("899998")
    page.evaluate("request(roomPath(activeId,'/messages'),'POST',{text:'SLOW ещё ход'})")
    wait("rooms.get(activeId).context.claude.used===900000 && rooms.get(activeId).busy.includes('claude')")
    assert "Использовано: 90 %" in panel.inner_text() and "Порог пройден" in panel.inner_text()
    assert rows()["Сообщения"][0]=="865,5 тыс.","между подсчётами растёт только переписка"
    assert len(log("context.log"))==1
    wait("!rooms.get(activeId).busy.includes('claude')")
    wait("contextReport.data?.used===900000")
    assert log("context.log")[-1].split()[0]==log("turn.log")[-1].split()[0],"разбивку назвал тот же процесс"
    page.wait_for_timeout(200)
    page.screenshot(path=str(out/"context-full.png"),animations="disabled")
    assert panel.locator(".context-warning").evaluate("e=>getComputedStyle(e).color!==getComputedStyle(e.closest('.context-popover').querySelector('.context-note')).color")

    # Порог меняется прямо в меню.
    select=panel.locator(".context-compact-at")
    assert select.input_value()=="600000" and select.locator("option").last.text_content().replace("\xa0"," ")=="1 млн"
    select.select_option("200000")
    wait("request('/api/settings').then(s=>s.provider_options.claude_compact_at===200000)")
    select.select_option("0")
    wait("request('/api/settings').then(s=>s.provider_options.claude_compact_at===0)")
    assert rows()["Буфер автосжатия"]==["33 тыс.","3,3 %"] and "Порог пройден" not in panel.inner_text(),rows()

    # Сжатие: панель остаётся открытой и сразу показывает настоящий размер, а не размер одной переписки.
    button=panel.locator("#context-compact")
    button.click()
    wait("$('context-compact').textContent==='Сжимаем…'")
    page.locator("#feed").get_by_text("900 000 → 42 000 токенов").wait_for()
    wait("contextReport.data?.used===42000 && !rooms.get(activeId).busy.length")
    assert panel.is_visible() and "Использовано: 4 %" in panel.inner_text() and rows()["Сообщения"]==["7,5 тыс.","0,8 %"],rows()
    assert button.inner_text()=="Сжать сейчас" and page.locator("#context-value").inner_text()=="4%"
    page.screenshot(path=str(out/"context-compacted.png"),animations="disabled")
    print("PASS menu follows the turn and the compaction",flush=True)

    # Сбой подсчёта объясняется и повторяется по кнопке, но не сам по себе.
    (home/"fail").touch()
    (home/"used").write_text("50000")
    turn("Ход перед сбоем")
    panel.get_by_role("button",name="Повторить").wait_for()
    calls=len(log("context.log"))
    page.wait_for_timeout(700)
    assert len(log("context.log"))==calls
    (home/"fail").unlink()
    panel.get_by_role("button",name="Повторить").click()
    panel.locator(".context-messages i").wait_for()
    assert panel.evaluate("p=>p.contains(document.activeElement)")
    page.keyboard.press("Escape")
    pick("claude-opus-5-6")
    page.keyboard.press("Escape")
    assert fast.is_hidden() and not settings()["fast"]
    print("PASS count failure and retry",flush=True)
    assert not errors,errors

if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run(claude_fixture=CLI,executable=os.getenv("MECODE_TEST_EXE","desktop/target/release/mecode.exe"))
