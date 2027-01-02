"""Картинки Codex в чате и порог сжатия Claude: настоящее окно, поддельный Codex без сети.

python desktop/tests/separate_desktop.py desktop/tests/codex_picture_smoke.py
"""
import json
import os
from pathlib import Path
import struct
from urllib.parse import quote
import zlib

import browser_smoke

# Отвечает по протоколу app-server. Что прислать в ходе, решает проверка: события лежат в файле events.
FIXTURE = r'''
use std::{io::{self,BufRead,Write},fs,env,path::PathBuf};
fn send(s:&str){let mut o=io::stdout();writeln!(o,"{}",s).unwrap();o.flush().unwrap();}
fn field(m:&str,name:&str)->String{
    let key=format!("\"{}\":\"",name);
    m.find(&key).map(|i|m[i+key.len()..].split('"').next().unwrap().to_string()).unwrap_or_default()
}
fn main(){
    let home=PathBuf::from(env::var_os("CODEX_HOME").unwrap());
    if env::args().nth(1).as_deref()!=Some("app-server"){println!("codex-fixture");return;}
    for m in io::stdin().lock().lines().map_while(Result::ok){
        let Some(at)=m.find("\"id\":") else{continue};
        let id:String=m[at+5..].chars().take_while(|c|c.is_ascii_digit()).collect();
        if id.is_empty(){continue;}
        let method=field(&m,"method");
        let result=match method.as_str(){
            "thread/start"|"thread/resume"=>{
                let kind=match field(&m,"sandbox").as_str(){"read-only"=>"readOnly","workspace-write"=>"workspaceWrite",_=>"dangerFullAccess"};
                format!(r#"{{"thread":{{"id":"s"}},"sandbox":{{"type":"{}"}},"approvalPolicy":"{}","approvalsReviewer":"{}"}}"#,
                    kind,field(&m,"approvalPolicy"),field(&m,"approvalsReviewer"))
            }
            "turn/start"=>r#"{"turn":{"id":"t"}}"#.into(),
            "model/list"=>r#"{"data":[{"id":"gpt-test","isDefault":true}]}"#.into(),
            "account/rateLimits/read"=>r#"{"rateLimits":{"primary":{"usedPercent":15}}}"#.into(),
            "account/read"=>r#"{"account":{"type":"chatgpt"}}"#.into(),
            _=>"{}".into(),
        };
        send(&format!(r#"{{"id":{},"result":{}}}"#,id,result));
        if method=="turn/start"{
            for line in fs::read_to_string(home.join("events")).unwrap().lines(){send(line);}
            send(r#"{"method":"turn/completed","params":{"threadId":"s","turn":{"id":"t","status":"completed"}}}"#);
        }
    }
}
'''


def png(path, width, height, hue):
    """Спокойный градиент: по нему видно, что картинка показана целиком."""
    rows = b"".join(b"\0" + b"".join(bytes(((x * 90 // width + hue) % 256, 70 + y * 90 // height, 150 + x * 60 // width))
                                      for x in range(width)) for y in range(height))
    chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(rows, 6)) + chunk(b"IEND", b""))


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    home = folder.parent / "profile" / "main"
    shots = Path("target/pictures")
    shots.mkdir(parents=True, exist_ok=True)

    def wait(expr, arg=None):
        for _ in range(120):
            if page.evaluate(expr, arg):
                return
            page.wait_for_timeout(80)
        raise AssertionError((expr, errors, page.locator("#feed").inner_text()[-600:]))

    def turn(text, *items):
        lines = [json.dumps({"method": "item/completed", "params": {"threadId": "s", "turnId": "t", "item": item}}, ensure_ascii=False)
                 for item in items]
        (home / "events").write_text("\n".join(lines), encoding="utf8")
        page.evaluate("text=>request(roomPath(activeId,'/messages'),'POST',{text})", text)
        wait("text=>[...document.querySelectorAll('#feed .message.user')].some(e=>e.textContent.includes(text))", text)
        wait("!rooms.get(activeId).busy.includes('codex')")
        page.wait_for_timeout(300)

    say = lambda text: {"type": "agentMessage", "id": "m", "text": text}
    last = page.locator("#feed .message.codex").last
    loaded = "() => { const i=[...document.querySelectorAll('#feed .message.codex')].at(-1)?.querySelector('.markdown img, .chat-picture img'); return i?.complete && i.naturalWidth; }"

    if os.environ.get("LIVE"):  # файлы окна из рабочей папки, без пересборки программы
        import mimetypes

        def live(route):
            file = Path("desktop/ui") / (route.request.url.split("://", 1)[1].split("/", 1)[1].split("?")[0] or "index.html")
            if file.is_file():
                route.fulfill(status=200, body=file.read_bytes(), content_type=mimetypes.guess_type(file.name)[0] or "text/plain")
            else:
                route.continue_()
        page.route("http://tauri.localhost/**", live)
        page.reload()
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    assert page.evaluate("folder=>createQuickChat(folder)", str(folder))
    assert page.evaluate("changeComposerTarget('codex')")

    # Codex нарисовал: файл лежит в папке его аккаунта, окну она закрыта.
    drawn = home / "generated_images" / "s" / "exec-1.png"
    png(drawn, 1100, 760, 20)
    turn("НАРИСУЙ", {"type": "imageGeneration", "id": "exec-1", "status": "completed", "failure": None, "result": "", "savedPath": str(drawn)},
         say("Вот картинка! Ночной маяк в пикселях."))
    wait(loaded)
    picture = last.locator(".chat-picture img")
    assert picture.count() == 1 and page.evaluate(loaded) == 1100
    box = picture.bounding_box()
    assert box["width"] > 300 and 200 < box["height"] <= 461, box
    assert last.get_by_role("button", name="Скачать картинку в оригинальном качестве (PNG)").is_visible()
    assert page.evaluate("()=>{const s=document.querySelector('#feed-scroll');return s.scrollHeight-s.clientHeight-s.scrollTop}") < 60, "картинка не увела чат от последнего ответа"
    page.screenshot(path=str(shots / "generated.png"))
    # Сохраняются байты исходника, а не уменьшенная копия.
    sent = page.evaluate("""async()=>{const real=settingInvoke;let got;settingInvoke=(name,args)=>{got=[name,args.bytes];return Promise.resolve(true)};
        try{document.querySelector('#feed .chat-picture-save').click();for(let i=0;i<60&&!got;i++)await new Promise(r=>setTimeout(r,50));}finally{settingInvoke=real}return got}""")
    import base64
    assert sent[0] == "save_comfy_image" and base64.b64decode(sent[1]) == drawn.read_bytes()
    print("PASS generated picture is shown large and saved untouched", flush=True)

    # Клик открывает оригинал, а Проводник получает путь к копии, сохранённой в чате.
    source_path = picture.evaluate("img=>new URL(img.src).searchParams.get('path')")
    assert Path(source_path).parent.name == "attachments"
    last.locator(".chat-picture-open").click()
    gallery = page.get_by_role("dialog", name="Просмотр фото")
    photo = gallery.locator("img")
    wait("document.querySelector('.draft-gallery[open] img')?.naturalWidth === 1100")
    assert photo.is_visible()
    fitted = photo.bounding_box()["width"]
    gallery.get_by_role("button", name="Приблизить", exact=True).click()
    assert photo.bounding_box()["width"] > fitted
    photo.hover()
    page.mouse.wheel(0, -360)
    wait("document.querySelector('.gallery-viewport').scrollWidth > document.querySelector('.gallery-viewport').clientWidth")
    area = gallery.locator(".gallery-viewport")
    before = area.evaluate("el=>el.scrollLeft")
    x, y = area.bounding_box()["x"] + 150, area.bounding_box()["y"] + 150
    page.mouse.move(x, y)
    page.mouse.down()
    page.mouse.move(x - 70, y, steps=4)
    page.mouse.up()
    assert area.evaluate("el=>el.scrollLeft") > before
    fit = gallery.get_by_role("button", name="По размеру окна")
    fit.click()
    assert fit.get_attribute("aria-pressed") == "true"
    actual, expected = photo.evaluate("""img => {
      const viewport = img.closest('.gallery-viewport');
      return [img.getBoundingClientRect().width,
        Math.min(img.naturalWidth, viewport.clientWidth, viewport.clientHeight * img.naturalWidth / img.naturalHeight) * (viewport.currentCSSZoom || 1)];
    }""")
    assert abs(actual - expected) <= 1, (actual, expected)
    call = gallery.get_by_role("button", name="Показать в Проводнике").evaluate("""async button=>{
        const real=settingInvoke;let got;settingInvoke=async(name,args)=>{got=[name,args]};
        try{button.click();await Promise.resolve();return got}finally{settingInvoke=real}
    }""")
    assert call == ["workspace_reveal_file", {"roomId": page.evaluate("activeId"), "path": source_path, "revealOnly": True}]
    assert last.get_by_role("button", name="Показать в Проводнике").is_visible()
    page.screenshot(path=str(shots / "gallery.png"))
    page.keyboard.press("Escape")
    gallery.wait_for(state="hidden")
    print("PASS fullscreen picture zoom, drag, fit, and reveal", flush=True)

    # Codex ещё и сослался на исходник в тексте: одна картинка, а не битая и целая рядом.
    turn("ПОВТОР", {"type": "imageGeneration", "id": "exec-1", "status": "completed", "failure": None, "savedPath": str(drawn)},
         say(f"![Маяк](<{drawn.as_posix()}>)"))
    wait(loaded)
    shape = last.evaluate("e=>[...e.querySelectorAll('img')].map(i=>[i.alt,i.closest('.markdown')!==null,i.naturalWidth])")
    assert shape == [["Маяк", True, 1100]], (shape, last.inner_html()[:1500])
    print("PASS a reference to the original file is not duplicated", flush=True)

    # Как в жалобе: ссылка с закодированными пробелами, кириллицей и скобками.
    shown = folder / "outputs (beta)" / "маяк ночь.png"
    png(shown, 900, 1400, 120)
    turn("ССЫЛКА", say(f"Сохранил в проекте.\n\n**[Посмотреть дизайн «Маяк» 🖼️]({quote(shown.as_posix(), safe='/:')})**\n\nСкажите, если нужен другой."))
    wait(loaded)
    assert last.locator(".chat-picture img").count() == 1
    assert last.locator(".chat-picture img").bounding_box()["height"] <= 461
    order = last.locator(".markdown").evaluate("e=>[...e.children].map(c=>c.tagName)")
    assert order == ["P", "P", "FIGURE", "P"], order
    page.screenshot(path=str(shots / "link.png"))
    last.locator(".chat-picture-open").click()
    gallery.get_by_role("button", name="Открыть в панели чата").click()
    page.locator("img.viewer-image").wait_for()
    wait("()=>document.querySelector('img.viewer-image')?.naturalWidth===900")
    page.evaluate("()=>document.querySelector('#inspector-toggle').getAttribute('aria-expanded')==='true'&&document.querySelector('#inspector-toggle').click()")
    print("PASS a percent-encoded link shows a preview and opens", flush=True)

    # Подпись вместо пути без угловых скобок, несколько картинок в списке, порядок сохраняется.
    second = folder / "b.png"
    png(second, 600, 300, 200)
    turn("СПИСОК", say(f"Варианты:\n\n- ночь ![ночь]({shown.as_posix()})\n- день ![день](b.png)"))
    wait("()=>{const i=[...document.querySelectorAll('#feed .message.codex')].at(-1).querySelectorAll('.chat-picture img');return i.length===2&&[...i].every(x=>x.naturalWidth)}")
    assert last.evaluate("e=>[...e.querySelectorAll('li')].map(li=>li.querySelector('img').alt)") == ["ночь", "день"]
    print("PASS pictures stay inside their list items", flush=True)

    # Чужая или пропавшая картинка не оставляет пустой рамки, ссылка остаётся.
    outside = folder.parent / "outside.png"
    png(outside, 40, 40, 0)
    turn("ЧУЖАЯ", say(f"[вне проекта](<{outside.as_posix()}>) и [нет файла](outputs/нет.png)\n\n![Схема](нет.png)\n\n![с сайта](https://example.test/a.png)"))
    # WebView2 начинает загрузку lazy-изображений только вблизи видимой области.
    last.scroll_into_view_if_needed()
    last.get_by_text("Схема (файл недоступен)", exact=True).wait_for()
    last.locator("img").first.wait_for(state="detached")
    assert last.locator(".markdown-link").count() == 2 and last.locator("img").count() == 0
    assert "Схема (файл недоступен)" in last.inner_text() and "с сайта" in last.inner_text()
    turn("ЛИМИТ", {"type": "imageGeneration", "id": "exec-2", "status": "failed", "failure": {"type": "usageLimitExceeded", "limitId": "x"}},
         say("Не получилось."))
    assert "закончился лимит изображений" in page.locator("#feed").text_content()
    print("PASS missing pictures leave no empty frame", flush=True)

    # Узкое окно: картинка не шире чата.
    page.set_viewport_size({"width": 520, "height": 700})
    page.wait_for_timeout(400)
    assert page.locator("#feed .chat-picture").evaluate_all("list=>list.every(e=>e.getBoundingClientRect().right<=innerWidth+1&&e.scrollWidth<=e.clientWidth+1)")
    page.locator("#feed .chat-picture").last.scroll_into_view_if_needed()
    page.screenshot(path=str(shots / "narrow.png"))
    page.set_viewport_size({"width": 1280, "height": 860})

    # Порог сжатия Claude: по умолчанию 600 тыс., выбор сохраняется.
    page.evaluate("()=>{const d=document.createElement('div');d.id='probe';d.className='settings-page';document.body.append(d);d.style.cssText='position:fixed;inset:40px;overflow:auto;background:var(--page);z-index:9999;padding:20px';return contextSettings.render(d)}")
    choice = page.get_by_label("Сжимать контекст Claude Code")
    assert choice.input_value() == "600000", choice.input_value()
    page.screenshot(path=str(shots / "compact.png"))
    choice.select_option("400000")
    wait("async()=>(await request('/api/settings')).provider_options.claude_compact_at===400000")
    choice.select_option("600000")
    wait("async()=>(await request('/api/settings')).provider_options.claude_compact_at===600000")
    print("PASS Claude compaction limit is chosen in settings", flush=True)
    assert not errors, errors


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(codex_cli=FIXTURE, codex_server=True, executable=os.environ["MECODE_TEST_EXE"])
