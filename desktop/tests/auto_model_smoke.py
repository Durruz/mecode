"""«Подобрать самому»: быстрая модель оценивает задачу, ответ пишет подобранная, а сильнее её берут только с согласия. Без сети и модели."""
import os
from pathlib import Path

import browser_smoke

# Пробный Claude отвечает тем, с какой моделью его запустили. Просьбу оценить задачу он узнаёт по словам и отвечает «hard» на слово «платежи».
CLI = r'''
use std::io::{self,BufRead,Read,Write};
fn out(s:&str){let mut o=io::stdout();writeln!(o,"{}",s).unwrap();o.flush().unwrap();}
fn value(name:&str)->String{let a:Vec<String>=std::env::args().collect();a.iter().position(|x|x==name).and_then(|i|a.get(i+1)).cloned().unwrap_or_default()}
fn answer(t:&str){
  out(&format!(r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"{t}"}}],"usage":{{"input_tokens":10}}}}}}"#));
  out(&format!(r#"{{"type":"result","subtype":"success","is_error":false,"result":"{t}","session_id":"s"}}"#));
}
fn reply(ask:&str){
  if ask.contains("Rate how hard"){return answer(if ask.contains("платежи"){"hard"}else{"usual"});}
  answer(&format!("Работаю на {} {}",value("--model"),value("--effort")));
}
fn main(){
  if std::env::args().any(|x|x=="--version"){println!("2.1.356 (Claude Code)");return;}
  if !std::env::args().any(|x|x=="--input-format"){let mut t=String::new();io::stdin().read_to_string(&mut t).unwrap();return reply(&t);}
  for l in io::stdin().lock().lines().map_while(Result::ok){if l.contains("\"type\":\"user\""){reply(&l);}}
}
'''


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(15000)
    shots = Path(os.getenv("MECODE_SHOTS", "target/window-tests"))
    shots.mkdir(parents=True, exist_ok=True)

    def wait(expr, arg=None):
        for _ in range(200):
            if page.evaluate(expr, arg):
                return
            page.wait_for_timeout(100)
        raise AssertionError((expr, errors, page.locator("#feed").inner_text()[-600:]))

    def send(text):
        page.locator("#draft").fill(text)
        page.locator("#send").click()
        wait("t=>Array.from(messagesFor(activeId).values()).some(m=>m.author==='user'&&m.text===t)", text)
        wait("!rooms.get(activeId).busy.length && !rooms.get(activeId).queued.length")

    last = "Array.from(messagesFor(activeId).values()).filter(m=>m.author==='claude'&&m.kind==='chat').at(-1)?.text"
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected!=='undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    assert page.evaluate("f=>createQuickChat(f)", str(folder))
    page.locator('.targets label:has(input[value="claude"])').click()
    wait("rooms.get(activeId)?.default_target==='claude'")

    # Первый пункт списка моделей. Уровень рассуждений подбирается вместе с моделью.
    page.locator("#model-toggle").click()
    option = page.locator(".auto-option")
    option.click()
    wait("rooms.get(activeId).agents.claude.model==='auto'")
    assert page.locator("#reasoning-slider").is_disabled()
    assert page.locator("#reasoning-current").inner_text() == "Подберётся с моделью"
    page.locator("#composer-model-panel").screenshot(path=str(shots / "auto-model-list.png"))
    page.locator("#model-search").fill("haiku")
    assert option.count() == 0, "в поиске по моделям пункта нет"
    page.keyboard.press("Escape")
    assert "Подобрать самому" in page.locator("#model-current").inner_text()
    assert page.locator("#effort-current").is_hidden()

    # Задачу оценила быстрая модель, ответила уже подобранная.
    send("Почини платежи: иногда списывает дважды")
    assert page.evaluate(last) == "Работаю на claude-opus-5-6 high", page.evaluate(last)
    line = page.locator("#feed .auto-pick")
    assert line.count() == 1
    text = line.inner_text()
    assert "Opus 5.6 · Высокое" in text and "Сложная задача: задачу оценила Haiku 5.5" in text, text
    assert "Opus 5.6" in page.locator("#model-current").inner_text(), "выбранная модель видна у поля ввода"
    page.screenshot(path=str(shots / "auto-model-hard.png"))
    line.get_by_role("button", name="Сменить", exact=True).click()
    page.locator("#composer-model-panel").wait_for()
    page.keyboard.press("Escape")

    # Новый чат, обычная задача. Дальше модель не меняется, пока человек не согласится.
    page.evaluate("f=>createQuickChat(f)", str(folder))
    wait("!Array.from(messagesFor(activeId).values()).length")
    page.evaluate("()=>persistAgent(activeId,'claude',{...rooms.get(activeId).agents.claude,model:'auto',effort:''})")
    page.locator('.targets label:has(input[value="claude"])').click()
    wait("rooms.get(activeId)?.default_target==='claude'")
    send("Добавь фильтр по дате в список заказов")
    assert page.evaluate(last) == "Работаю на claude-sonnet-5-6 medium", page.evaluate(last)
    assert page.locator(".auto-offer").count() == 0
    send("Не работает, список пустой")
    assert page.evaluate(last) == "Работаю на claude-sonnet-5-6 medium"
    offer = page.locator(".auto-offer")
    offer.wait_for()
    assert "Opus 5.6 · Высокое" in offer.inner_text(), offer.inner_text()
    page.screenshot(path=str(shots / "auto-model-offer.png"))
    offer.get_by_role("button", name="Взять и решить заново", exact=True).click()
    wait(last + "==='Работаю на claude-opus-5-6 high'")
    wait("!document.querySelector('.auto-offer')")
    assert page.locator("#feed .auto-pick").count() == 2

    # Таблица в настройках: своя модель для простых задач.
    page.evaluate("openSettings('providers')")
    table = page.locator("#auto-models")
    table.scroll_into_view_if_needed()
    page.get_by_role("combobox", name="Claude · Простые задачи · модель", exact=True).select_option("claude-sonnet-5-6")
    page.get_by_role("combobox", name="Claude · Простые задачи · рассуждение", exact=True).select_option("medium")
    wait("async()=>{const row=(await request('/api/settings')).auto_models.claude.simple;return row.model==='claude-sonnet-5-6'&&row.effort==='medium'}")
    page.screenshot(path=str(shots / "auto-model-settings.png"))
    page.keyboard.press("Escape")
    assert not errors, errors
    print("Automatic model: rating, record, offer and settings OK")


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI, executable=os.environ["MECODE_TEST_EXE"])
