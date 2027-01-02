"""Ход работы одной строкой и карточка изменений под ответом: счёт строк, разница, «Отменить» и «Вернуть». Без сети и модели."""
import base64
import os
from pathlib import Path
import subprocess

import browser_smoke

PNG = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEklEQVR4nGP4z8DwHxsGk/gkAN7ZH+HcQj0yAAAAAElFTkSuQmCC")
OLD = "fn total() {\n    let mut sum = 0;\n    for t in list() {\n        sum += t;\n    }\n    sum\n}\n"
# Агент меняет один файл, создаёт четыре, удаляет один и смотрит четыре картинки.
CLI = r'''
use std::io::{self,BufRead,Write};use std::fs;
fn out(s:&str){let mut o=io::stdout();writeln!(o,"{}",s).unwrap();o.flush().unwrap();}
fn tool(id:&str,name:&str,input:&str){
  out(&format!(r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","id":"{id}","name":"{name}","input":{input}}}],"usage":{{"input_tokens":10}}}}}}"#));
  out(&format!(r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"{id}","content":"ok"}}]}}}}"#));
}
fn text(t:&str){out(&format!(r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"{t}"}}],"usage":{{"input_tokens":10}}}}}}"#));}
fn main(){
  if std::env::args().any(|x|x=="--version"){println!("2.1.356 (Claude Code)");return;}
  for l in io::stdin().lock().lines().map_while(Result::ok){
    if !l.contains("\"user\""){continue;}
    if l.contains("только ответь"){
      text("Ничего не менял.");
      out(r#"{"type":"result","subtype":"success","is_error":false,"result":"Ничего не менял.","session_id":"s"}"#);
      continue;
    }
    // Снимок папки делается сразу, а настоящий агент первые секунды думает.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    text("Смотрю, как считается сумма.");
    for i in 0..9{tool(&format!("a{i}"),"Bash",r#"{"command":"rg total src"}"#);}
    text("Исправляю подсчёт.");
    for i in 0..4{fs::write(format!("src/part{i}.rs"),"let line = 1;\n".repeat((i+1)*10)).unwrap();}
    fs::write("src/tokens.rs","fn total() {\n    list().sum()\n}\n").unwrap();
    fs::remove_file("src/old.rs").unwrap();
    tool("e","Edit",r#"{"file_path":"src/tokens.rs","old_string":"a\nb\nc","new_string":"d"}"#);
    for i in 0..4{tool(&format!("w{i}"),"Write",&format!(r#"{{"file_path":"src/part{i}.rs","content":"x\ny"}}"#));}
    for n in ["one","two","three","four"]{tool(n,"Read",&format!(r#"{{"file_path":"{n}.png"}}"#));}
    text("Готово.");
    out(r#"{"type":"result","subtype":"success","is_error":false,"result":"Готово.","session_id":"s"}"#);
  }
}
'''


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(15000)
    shots = Path(os.getenv("MECODE_SHOTS", "target/window-tests"))
    shots.mkdir(parents=True, exist_ok=True)

    def wait(expr):
        for _ in range(150):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(100)
        raise AssertionError((expr, errors, page.locator("#inline-error").inner_text()))

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected && providerInfo.get('claude')?.enabled")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("setupSave(setupAskedKey, Object.keys(setupEssentials))")
    page.set_viewport_size({"width": 1280, "height": 900})
    source = Path(folder) / "src"
    source.mkdir()
    (source / "tokens.rs").write_text(OLD, encoding="utf8", newline="\n")
    (source / "old.rs").write_text("fn old() {}\n" * 30, encoding="utf8", newline="\n")
    for name in ("one", "two", "three", "four"):
        (Path(folder) / f"{name}.png").write_bytes(PNG)
    for args in (["init", "-q"], ["add", "-A"], ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "x"]):
        subprocess.run(["git", *args], cwd=folder, check=True, capture_output=True)
    names = lambda: sorted(path.name for path in source.iterdir())
    before = names()

    def send(text):
        page.locator("#draft").fill("@claude " + text)
        page.locator("#draft").press("Enter")
        wait("rooms.get(activeId).busy.length > 0 || messagesFor(activeId).size > 2")
        wait("!rooms.get(activeId).busy.length")

    page.evaluate("folder=>createQuickChat(folder)", str(folder))
    send("почини подсчёт")
    card = page.locator("#feed .changes-card")
    card.wait_for()
    rows = page.locator("#feed .step-count").all_inner_texts()
    assert rows == ["Выполнено 9 команд", "Изменён tokens.rs, создано 4 файла, прочитано 4 файла"], rows
    last = page.locator("#feed .reply-steps > summary").last
    assert last.locator(".change-plus").inner_text() == "+9" and last.locator(".change-minus").inner_text() == "−3"
    wait("document.querySelectorAll('#feed .step-shot img').length === 3 && [...document.querySelectorAll('#feed .step-shot img')].every(i=>i.naturalWidth)")
    assert last.locator(".step-more").inner_text() == "+1" and page.locator("#feed .reply-steps[open]").count() == 0
    head = card.locator("header").inner_text().split("\n")
    assert head == ["Изменено 6 файлов", "+101", "−35", "Отменить"], head
    assert card.locator(".change-row").count() == 3
    page.screenshot(path=str(shots / "changes-card.png"), animations="disabled")
    card.locator(".change-more").click()
    assert card.locator(".change-row").count() == 6 and card.locator(".change-more").count() == 0
    card.locator(".change-row", has_text="tokens.rs").click()
    diff = card.locator(".change-diff")
    diff.locator(".is-added", has_text="list().sum()").wait_for()
    assert "let mut sum" in diff.locator(".is-removed").first.inner_text()
    print("PASS one line per step and the card with real line counts", flush=True)

    def undo():
        card.get_by_role("button", name="Отменить", exact=True).click()
        page.locator("dialog.chat-confirm").get_by_role("button", name="Отменить правки").click()

    after = names()
    undo()
    card.get_by_role("button", name="Вернуть", exact=True).wait_for()
    assert names() == before and (source / "tokens.rs").read_text("utf8") == OLD
    # Перерисовка и перезапуск окна помнят, что правки отменены.
    page.evaluate("renderFeed(false)")
    card.get_by_role("button", name="Вернуть", exact=True).click()
    card.get_by_role("button", name="Отменить", exact=True).wait_for()
    assert names() == after
    (source / "tokens.rs").write_text("моя правка", encoding="utf8")
    undo()
    card.locator(".inline-error:visible").wait_for()
    assert "src/tokens.rs" in card.locator(".inline-error").inner_text() and names() == after
    assert (source / "tokens.rs").read_text("utf8") == "моя правка"
    assert subprocess.run(["git", "diff", "--cached", "--name-only"], cwd=folder, capture_output=True, text=True).stdout == ""
    print("PASS undo brings the files back, never touches newer edits", flush=True)

    # Миниатюра открывает галерею поверх окна: стрелки листают, кнопка закрытия и Esc закрывают.
    gallery = page.locator("dialog.draft-gallery")

    def enlarge(shot):
        shot.click()
        wait("document.querySelector('dialog.draft-gallery img')?.naturalWidth > 0")
        width, height = page.evaluate("[innerWidth, innerHeight]")
        box = gallery.bounding_box()
        assert width * .9 < box["width"] <= width and height * .9 < box["height"] <= height, box
        image = gallery.locator("img")
        image_box = image.bounding_box()
        assert (image_box["width"], image_box["height"]) == (8, 8), image_box
        assert gallery.locator("strong").inner_text() == "4 / 4 · four.png"

    enlarge(page.locator("#feed .step-shot").last)
    (Path(folder) / "one.png").unlink()
    page.keyboard.press("ArrowRight")
    gallery.get_by_text("Не удалось показать изображение").wait_for()
    page.keyboard.press("ArrowRight")
    wait("document.querySelector('dialog.draft-gallery img')?.alt === 'two.png'")
    gallery.get_by_role("button", name="Закрыть просмотр").click()
    gallery.wait_for(state="detached")
    print("PASS a thumbnail opens the picture large, a deleted file says so", flush=True)

    # Минимальный вид: обе панели выезжают поверх чата и должны быть видны.
    page.evaluate("window.mecodeViews.toggleMinimal()")
    wide = "document.querySelector('%s').getBoundingClientRect().width > 200"
    page.evaluate("openInViewer('two.png')")
    wait(wide % "#inspector")
    page.locator("#panel-content img.viewer-image").wait_for()
    page.locator("#navigation-toggle").click()
    wait(wide % "#sidebar")
    # То же самое на доске.
    page.keyboard.press("Alt+4")
    guide = page.locator(".canvas-guide")
    guide.get_by_role("button", name="Понятно").click()
    guide.wait_for(state="detached")
    page.evaluate("selectPanel('activity'); setPanelVisibility(document.querySelector('#inspector'), false)")
    enlarge(page.locator(".canvas-window .step-shot").last)
    page.keyboard.press("Escape")
    gallery.wait_for(state="detached")
    # То же в окне, развёрнутом на весь холст.
    page.locator(".canvas-window").first.get_by_role("button", name="Развернуть").click()
    full = page.locator(".canvas-window.is-full")
    enlarge(full.locator(".step-shot").last)
    page.keyboard.press("Escape")
    gallery.wait_for(state="detached")
    assert full.count() == 1, "Esc закрыл фото, а окно осталось развёрнутым"
    full.get_by_role("button", name="Свернуть").click()
    page.keyboard.press("Alt+1")
    page.evaluate("window.mecodeViews.toggleMinimal()")
    print("PASS in the minimal view the panels have width and a picture opens large on the board", flush=True)

    send("только ответь")
    assert page.locator("#feed .changes-card").count() == 1, "без правок карточки нет"
    page.evaluate("setLanguage('en')")
    page.locator("#feed .changes-card", has_text="Changed 6 files").wait_for()
    assert "Ran 9 commands" in page.locator("#feed .step-count").first.inner_text()
    assert not errors, errors
    print("PASS no card without edits, English texts", flush=True)


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
