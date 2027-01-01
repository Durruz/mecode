"""То же окно в телефоне: адрес, код, работа в чате и на доске, отзыв. Cloudflare подставной, телефон — обычный Chromium."""
import json
import os
import tempfile
from pathlib import Path

import browser_smoke
from phone_fixture import FRONT, Cloudflare, Telegram


CLI = r'''
use std::io::{self,BufRead,Read,Write};
fn out(s:&str){let mut o=io::stdout();writeln!(o,"{}",s).unwrap();o.flush().unwrap();}
fn answer(){
  out(r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Вижу вас. Скидка считается верно, тесты прошли."}],"usage":{"input_tokens":10}}}"#);
  out(r#"{"type":"result","subtype":"success","is_error":false,"result":"ok","session_id":"s"}"#);
}
fn main(){
  if std::env::args().any(|x|x=="--version"){println!("2.1.356 (Claude Code)");return;}
  if !std::env::args().any(|x|x=="--input-format"){let mut t=String::new();io::stdin().read_to_string(&mut t).unwrap();return answer();}
  for l in io::stdin().lock().lines().map_while(Result::ok){if l.contains("\"type\":\"user\""){answer();}}
}
'''


def check(page, folder, _url):
    errors, refused = [], []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(15000)
    shots = Path(os.getenv("MECODE_SHOTS", "target/window-tests"))
    shots.mkdir(parents=True, exist_ok=True)

    def wait(where, expr, arg=None):
        for _ in range(200):
            if where.evaluate(expr, arg):
                return
            where.wait_for_timeout(100)
        raise AssertionError((expr, errors, refused[-8:], where.url, where.locator("body").inner_text()[-500:]))

    page.locator("#chat-mode").wait_for(state="attached")
    wait(page, "typeof connected!=='undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()

    # Компьютер: включаем вход, получаем адрес и код.
    page.evaluate("openSettings('remote')")
    toggle = page.get_by_role("switch", name="Открывать Mecode с телефона", exact=True)
    toggle.click()
    page.get_by_text(f"https://{FRONT}", exact=True).wait_for()
    page.get_by_role("button", name="Подключить телефон", exact=True).click()
    page.locator(".phone-qr").wait_for()
    code = page.locator(".phone-code").inner_text()
    assert len(code) == 9, code
    page.screenshot(path=str(shots / "phone-settings.png"), animations="disabled")

    # Полный Chromium без окна: урезанный (headless shell) не принимает самоподписанный сертификат подставного адреса.
    browser = page.context.browser.browser_type.launch(channel="chromium", args=[cloudflare.rule(), "--no-proxy-server"])
    try:
        context = browser.new_context(viewport={"width": 390, "height": 844}, device_scale_factor=2, is_mobile=True, has_touch=True,
                                      ignore_https_errors=True, locale="ru-RU")
        phone = context.new_page()
        phone.set_default_timeout(15000)
        phone.on("pageerror", lambda e: errors.append("телефон: " + str(e)))

        def note(response):
            if response.url.endswith("/api/app/command") and response.status >= 400:
                refused.append(json.loads(response.request.post_data)["cmd"])
        phone.on("response", note)

        # Чужой видит только поле для кода и ничего не узнаёт о чатах.
        phone.goto(f"https://{FRONT}/")
        phone.get_by_role("heading", name="Вход в Mecode", exact=True).wait_for()
        assert phone.evaluate("async()=>(await fetch('/api/rooms')).status") == 401
        phone.screenshot(path=str(shots / "phone-code.png"))
        phone.get_by_role("textbox", name="Код с компьютера", exact=True).fill("ABCDEFGHJ")
        phone.get_by_role("button", name="Войти", exact=True).click()
        phone.get_by_text("Код не подошёл или устарел. Создайте новый на компьютере.", exact=True).wait_for()

        # Код из QR стоит в адресе: вводить ничего не нужно.
        phone.goto(f"https://{FRONT}/#{code}")
        phone.reload()
        phone.locator("#draft").wait_for()
        wait(phone, "typeof connected!=='undefined' && connected")
        # Штаб на телефоне открывается на месте чата, отдельных окон и ключей API там нет.
        assert not phone.evaluate("Boolean(window.MECODE_KEYS)")
        phone.locator("#navigation-toggle").tap()
        phone.locator("#nav-shtab").tap()
        wait(phone, "!$('shtab-panel').hidden && $('nav-shtab').getAttribute('aria-pressed')==='true'")
        wait(phone, "document.querySelectorAll('#shtab-panel .shtab-room').length===3")
        assert phone.evaluate("$('shtab-panel').getBoundingClientRect().width <= innerWidth")
        assert phone.locator('[data-shtab-key="detach"]').is_hidden()
        phone.locator("#navigation-toggle").tap()
        phone.locator("#nav-shtab").tap()
        wait(phone, "$('shtab-panel').hidden && $('nav-shtab').getAttribute('aria-pressed')==='false'")
        assert phone.evaluate("location.hash") == "", "код не остаётся в адресе"
        assert phone.evaluate("document.documentElement.scrollWidth <= innerWidth"), "страница шире экрана"
        page.get_by_role("button", name="Отвязать Телефон", exact=False).or_(page.get_by_role("button", name="Отвязать", exact=False)).first.wait_for()

        # Чат: пишем с телефона, компьютер видит то же самое.
        assert phone.evaluate("f=>createQuickChat(f)", str(folder))
        phone.locator('.targets label:has(input[value="claude"])').tap()
        wait(phone, "rooms.get(activeId)?.default_target==='claude'")
        phone.locator("#draft").fill("Привет с телефона")
        phone.locator("#send").tap()
        room = phone.evaluate("activeId")
        wait(phone, "[...messagesFor(activeId).values()].some(m=>m.author==='claude'&&m.kind==='chat')")
        page.keyboard.press("Escape")
        page.evaluate("id=>selectRoom(id)", room)
        page.locator("#feed").get_by_text("Привет с телефона", exact=True).wait_for()
        phone.wait_for_timeout(400)
        phone.screenshot(path=str(shots / "phone-chat.png"))

        # Доска: один палец двигает холст, два меняют масштаб.
        phone.evaluate("mecodeCanvas.open()")
        phone.get_by_role("button", name="Понятно", exact=True).tap()
        phone.evaluate("id=>mecodeCanvas.show(id)", room)
        phone.locator(".canvas-window").first.wait_for()
        phone.wait_for_timeout(700)
        touch = context.new_cdp_session(phone)

        def camera():
            phone.wait_for_timeout(350)
            return phone.evaluate("()=>JSON.parse(localStorage.getItem('mecode.canvas.camera'))")
        area = phone.locator(".canvas-view").bounding_box()
        area = {"x": area["x"], "y": area["y"], "w": area["width"], "h": area["height"]}
        x, y = area["x"] + 40, area["y"] + 60
        send = lambda kind, points: touch.send("Input.dispatchTouchEvent", {"type": kind, "touchPoints": [{"x": px, "y": py, "id": i} for i, (px, py) in enumerate(points)]})
        before = camera()
        send("touchStart", [(x, y)])
        for step in range(1, 6):
            send("touchMove", [(x + step * 12, y + step * 4)])
        send("touchEnd", [])
        moved = camera()
        assert abs(moved["x"] - before["x"] - 60) < 14 and moved["zoom"] == before["zoom"], (before, moved)
        middle = (area["x"] + area["w"] / 2, area["y"] + area["h"] / 2)
        fingers = lambda gap: [(middle[0] - gap, middle[1]), (middle[0] + gap, middle[1])]
        send("touchStart", fingers(40)[:1])
        send("touchStart", fingers(40))
        for gap in (50, 60, 70, 80):
            send("touchMove", fingers(gap))
        send("touchEnd", [])
        near = camera()
        assert near["zoom"] > moved["zoom"] * 1.6, (moved, near)
        phone.screenshot(path=str(shots / "phone-board.png"))

        # Терминал и ключи остаются на компьютере.
        said = phone.evaluate("async()=>{try{await settingInvoke('terminal_open',{});return 'открылся'}catch(e){return String(e)}}")
        assert said == "Это действие доступно на компьютере", said
        refused.remove("terminal_open")
        assert phone.evaluate("async()=>(await fetch('/api/mcp/servers')).status") == 403
        for section in phone.evaluate("settingsSections.map(([id])=>id)"):
            phone.evaluate("id=>openSettings(id)", section)
            phone.wait_for_timeout(250)
            assert phone.evaluate("document.documentElement.scrollWidth <= innerWidth"), f"раздел {section} шире экрана"
            problem = phone.locator("#settings-error")
            assert not problem.is_visible(), (section, problem.inner_text())
        phone.evaluate("openSettings('general')")
        phone.locator("#settings-page-title").get_by_text("Основные", exact=True).wait_for()
        phone.screenshot(path=str(shots / "phone-general.png"))
        assert not refused, f"окно телефона просит недоступное: {sorted(set(refused))}"

        # Отзыв действует сразу, даже на открытую страницу.
        page.evaluate("openSettings('remote')")
        page.get_by_role("button", name="Отвязать", exact=False).first.click()
        phone.get_by_role("heading", name="Вход в Mecode", exact=True).wait_for()

        # Бот в Telegram: ссылка с кодом, кнопка с адресом и вход без кода. Чужой не войдёт.
        page.get_by_label("Токен бота", exact=True).fill(telegram.TOKEN)
        page.get_by_role("button", name="Подключить", exact=True).click()
        link = page.locator(".phone-link").inner_text()
        page.screenshot(path=str(shots / "phone-telegram.png"), animations="disabled")
        telegram.write(5, "/start " + link.split("start=")[1])
        page.get_by_text("Подключён: Вера.", exact=False).wait_for()
        for _ in range(60):
            if any(method == "setChatMenuButton" for method, _ in telegram.asked):
                break
            page.wait_for_timeout(100)
        assert next(body for method, body in telegram.asked if method == "setChatMenuButton")["menu_button"]["web_app"]["url"] == f"https://{FRONT}/"
        mini = context.new_page()
        mini.add_init_script("window.told=[];window.TelegramWebviewProxy={postEvent:(name,body)=>told.push([name,JSON.parse(body)])}")
        mini.goto(telegram.page(7))
        mini.get_by_text("К этому Mecode подключён другой аккаунт Telegram.", exact=True).wait_for()
        mini.goto("about:blank")
        mini.goto(telegram.page(5))
        mini.locator("#draft").wait_for()
        wait(mini, "typeof connected!=='undefined' && connected")
        assert mini.evaluate("location.hash") == "" and ["web_app_setup_swipe_behavior", {"allow_vertical_swipe": False}] in mini.evaluate("told")
        page.get_by_role("button", name="Отвязать Telegram", exact=True).click()
        mini.get_by_role("heading", name="Вход в Mecode", exact=True).wait_for()
        mini.goto("about:blank")
        mini.goto(telegram.page(5))
        mini.get_by_text("Доступ из Telegram отвязан на компьютере.", exact=False).wait_for()
        page.get_by_role("button", name="Отключить", exact=True).click()
        page.get_by_label("Токен бота", exact=True).wait_for()
        assert telegram.asked[-1][0] == "setChatMenuButton" and telegram.asked[-1][1]["menu_button"]["type"] == "default"
        toggle.click()
        wait(page, "async()=>!(await settingInvoke('phone_status')).on")
    finally:
        browser.close()
        cloudflare.forget(folder.parent / "profile" / "phone")
    assert not errors, errors
    print("Phone: address, code, chat, board, refusals, revoke and Telegram OK")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="mecode-phone-", ignore_cleanup_errors=True) as home:
        cloudflare, telegram = Cloudflare(home), Telegram()
        os.environ["MECODE_TEST_CLOUDFLARE"], os.environ["MECODE_TEST_CLOUDFLARE_API"] = str(cloudflare.program), cloudflare.api
        os.environ["MECODE_TEST_TELEGRAM"] = telegram.base
        browser_smoke.check = check
        browser_smoke.run(claude_fixture=CLI, executable=os.environ["MECODE_TEST_EXE"])
