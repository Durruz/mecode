"""Готовый файл в ответе: карточка с именем и размером, щелчок открывает, программа сначала спрашивает. Без сети и модели."""
import json
import os
from pathlib import Path

import browser_smoke
from claude_fixture import INPUT

CLI = r'''
use std::env;
fn main(){
    let args=env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a|a=="haiku") || !args.iter().any(|a|a=="-p") {return;}
    let answer=env::current_exe().unwrap().parent().unwrap().join("answer.jsonl");
    for ask in asks() {
        if !matches!(ask,Ask::Turn(_)) {continue;}
        println!("{}",r#"{"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"}"#);
        println!("{}",std::fs::read_to_string(&answer).unwrap());
    }
}
''' + INPUT


def check(page, folder, _url):
    page.set_default_timeout(12000)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))

    def wait(expr):
        for _ in range(200):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(50)
        raise AssertionError((expr, errors, page.locator("#inline-error").inner_text(), page.locator("#feed").inner_text()))

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected && providerInfo.get('claude')?.enabled")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    ready = folder / "Готово (31 декабря)"
    ready.mkdir()
    for name, size in {"Защита.pptx": 2048, "Рассказ.txt": 300, "Отчёт.pdf": 4096, "setup.exe": 9000, "ярлык.lnk": 10, "mecode-setup.exe": 5000}.items():
        (ready / name).write_bytes(b"x" * size)
    (folder / "app.js").write_text("let a = 1\n" * 30, "utf8")
    link = lambda name: f"[{name}](<{(ready / name).as_posix()}>)"
    text = (f"Собрал презентацию {link('Защита.pptx')}, код поправил в [app.js]({(folder / 'app.js').as_posix()}:12), а описание лежит в {link('Рассказ.txt')}.\n\n"
            f"{link('Рассказ.txt')}\n\n- {link('Отчёт.pdf')}\n- {link('setup.exe')}\n- {link('нет такого.docx')}\n- {link('ярлык.lnk')}"
            # Установщик часто называют путём в обратных кавычках: это тоже готовый файл.
            f"\n\nУстановщик: `{ready / 'mecode-setup.exe'}` (собран только что), исходник `{folder / 'app.js'}`, а `{ready / 'пропал.exe'}` уже удалён.")
    lines = [{"type": "assistant", "message": {"content": [{"type": "text", "text": text}], "usage": {"input_tokens": 100}}},
             {"type": "result", "is_error": False, "modelUsage": {"m": {"contextWindow": 200000}}}]
    (folder.parent / "answer.jsonl").write_text("\n".join(json.dumps(line, ensure_ascii=False) for line in lines), "utf8")

    page.evaluate("async folder=>{await createQuickChat(folder);await changeComposerTarget('claude')}", str(folder))
    page.locator("#draft").fill("Собери материалы")
    page.locator("#send").click()
    cards = page.locator("#feed .file-card")
    cards.nth(3).wait_for()
    # Файла «нет такого.docx» на диске нет: вместо карточки осталась ссылка. Код среди фразы тоже ссылка.
    wait("document.querySelectorAll('#feed .file-card').length===6&&[...document.querySelectorAll('#feed .file-card small')].every(e=>/Б$/.test(e.textContent))")
    assert cards.locator("strong").all_inner_texts() == ["Защита.pptx", "Рассказ.txt", "Отчёт.pdf", "setup.exe", "ярлык.lnk", "mecode-setup.exe"]
    assert cards.locator("small").all_inner_texts()[:2] == ["Презентация PPTX · 2 КиБ", "Файл TXT · 300 Б"]
    visible = page.locator("#feed .markdown-link").evaluate_all("all=>all.filter(e=>e.checkVisibility()).map(e=>e.textContent)")
    assert visible == ["Защита.pptx", "app.js", "Рассказ.txt", "нет такого.docx"], visible
    edges = page.evaluate("()=>[...document.querySelectorAll('#feed .file-card')].map(e=>Math.round(e.getBoundingClientRect().left))")
    assert max(edges) - min(edges) <= 1, edges

    page.evaluate("""()=>{window.calls=[];const native=settingInvoke;
        settingInvoke=(name,args)=>/^workspace_(open_ready|reveal_file|save_copy)$/.test(name)&&(calls.push([name,args.path.split('/').at(-1),args.run??args.revealOnly??null]),name!=='workspace_open_ready'||args.run)
          ?Promise.resolve('opened'):native(name,args)}""")
    # Текст открывается рядом с чатом сразу.
    cards.nth(1).locator(".file-card-open").click()
    page.locator(".viewer-tab", has_text="Рассказ.txt").wait_for()
    assert page.evaluate("calls") == []
    # Программа из ответа без согласия не запускается.
    program = cards.nth(3).locator(".file-card-open")
    program.click()
    ask = page.locator(".chat-confirm")
    assert "Запустить «setup.exe»?" in ask.inner_text()
    ask.get_by_role("button", name="Отмена").click()
    ask.wait_for(state="detached")
    assert page.evaluate("calls") == [["workspace_open_ready", "setup.exe", False]]
    program.press("Enter")
    ask.get_by_role("button", name="Запустить", exact=True).click()
    wait("calls.length===3")
    assert page.evaluate("calls")[1:] == [["workspace_open_ready", "setup.exe", False], ["workspace_open_ready", "setup.exe", True]]
    # Меню «⋯».
    page.evaluate("calls.length=0")
    more = cards.nth(2).locator(".file-card-more")
    more.click()
    menu = page.get_by_role("menu")
    assert menu.get_by_role("menuitem").all_inner_texts() == ["Показать в папке", "Скопировать путь", "Сохранить как…"]
    menu.get_by_role("menuitem", name="Показать в папке").click()
    more.click()
    menu.get_by_role("menuitem", name="Сохранить как…").click()
    wait("calls.length===2")
    assert page.evaluate("calls") == [["workspace_reveal_file", "Отчёт.pdf", True], ["workspace_save_copy", "Отчёт.pdf", None]]
    shots = Path(os.getenv("MECODE_SHOTS", "target/window-tests"))
    shots.mkdir(parents=True, exist_ok=True)
    page.screenshot(path=str(shots / "file-cards.png"), animations="disabled")
    # Перерисовка ленты карточки не теряет.
    page.evaluate("renderFeed()")
    wait("document.querySelectorAll('#feed .file-card').length===6")
    assert not errors, errors
    print("PASS ready files are cards, a program asks first, a missing file stays a link", flush=True)


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
