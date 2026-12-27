"""Первый шаг мастера: проверка, установка и обновление WebView2, Git Bash, Node.js, Python и uv одной кнопкой.

Установщики подменены. MECODE_TEST_INSTALL=1 дополнительно ставит недостающее по-настоящему: только для одноразовых машин.
"""
import os
from pathlib import Path
import time

import browser_smoke

KEYS = ["webview2", "git", "node", "python", "uv"]
SHOTS = Path("target/window-tests")

FIXTURE = """() => {
  const native=settingInvoke;
  window.setupFixture={};
  const item=key=>{
    const f=window.setupFixture;
    if(f.missing.includes(key))return {key,state:'missing',version:null,minimum:''};
    if(f.old.includes(key))return {key,state:'old',version:'22.1.0',minimum:'24.15'};
    return {key,state:'ready',version:'30.0.1',minimum:''};
  };
  settingInvoke=async(name,args)=>{
    const f=window.setupFixture;
    if(name==='setup_essentials'){
      f.checks++;f.chosen=args.chosen;
      if(f.delay)await new Promise(resolve=>setTimeout(resolve,f.delay));
      if(f.checkError)throw f.checkError;
      return {winget:f.winget,items:['webview2','git','node','python','uv'].map(item)};
    }
    if(name==='setup_updates'){
      // Проверка держит поиск столько, сколько ей нужно: иначе под нагрузкой надпись «Ищем обновления» не застать.
      while(f.holdUpdates)await new Promise(done=>setTimeout(done,20));
      await new Promise(resolve=>setTimeout(resolve,150));
      if(f.updates.error)throw f.updates.error;
      return {...f.updates};
    }
    if(name==='setup_inventory'&&f.tools){
      if(f.slow)await new Promise(resolve=>f.slow=resolve);
      return {winget:true,error:null,tools:f.tools};
    }
    if(name!=='setup_essential'&&(name!=='setup_tool'||!f.tools))return native(name,args);
    f.calls.push((args.upgrade?'+':'')+args.key);
    await new Promise(resolve=>f.release=resolve);
    if(name==='setup_tool')return;
    if(f.fail[args.key])throw f.fail[args.key];
    f.missing=f.missing.filter(key=>key!==args.key);f.old=f.old.filter(key=>key!==args.key);delete f.updates[args.key];
    return item(args.key);
  };
}"""


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.set_default_timeout(15000)
    SHOTS.mkdir(parents=True, exist_ok=True)
    wizard = page.locator("#setup-wizard")
    send = wizard.locator(".setup-footer .send")
    row = lambda key: wizard.locator(f"[data-need={key}]")
    state = lambda key: row(key).get_attribute("data-state")
    states = lambda: [state(key) for key in KEYS]
    calls = lambda: page.evaluate("setupFixture.calls")

    def until(test, what):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            if test():
                return
            page.wait_for_timeout(50)
        raise AssertionError((what, wizard.inner_text() if wizard.count() else "мастер закрыт", errors))

    def button(name):
        return wizard.get_by_role("button", name=name, exact=True)

    def setup(**values):
        page.evaluate("values=>Object.assign(setupFixture,{winget:true,missing:[],old:[],updates:{},fail:{},calls:[],checks:0,checkError:'',delay:0,tools:null,slow:false,holdUpdates:false},values)", values)

    def open_check():
        page.evaluate("openSetupWizard('check',{only:true})")

    def finish(key):
        until(lambda: state(key) == "installing", key)
        page.evaluate("setupFixture.release()")

    def shot(name):
        page.wait_for_timeout(450)
        page.screenshot(path=SHOTS / f"essentials-{name}.png")

    def close(name="Закрыть"):
        button(name).click()
        wizard.wait_for(state="detached")

    # Настоящая проверка: Mecode запущен с урезанным PATH и находит программы по записям Windows.
    wizard.wait_for()
    # Первым спрашивают язык, проверка программ в это время уже идёт.
    assert wizard.locator("[aria-current=step]").inner_text().endswith("Язык")
    send.click()
    assert wizard.locator("[aria-current=step]").inner_text().endswith("Основа")
    until(lambda: "checking" not in states(), "проверка не закончилась")
    real = page.evaluate("async()=>{const t=performance.now(),found=await settingInvoke('setup_essentials',{chosen:[]});return {ms:Math.round(performance.now()-t),...found}}")
    print("на этом компьютере:", real, flush=True)
    assert [item["key"] for item in real["items"]] == KEYS
    assert real["items"][0]["state"] == "ready", "окно уже работает на WebView2"
    assert real["ms"] < 9000, real["ms"]
    if real["winget"]:
        # На плохой сети WinGet отвечает минуты. Здесь столько не ждём.
        newer = page.evaluate("""async()=>{
          const start=performance.now(),late=new Promise(resolve=>setTimeout(()=>resolve({error:'WinGet молчит уже 40 с'}),40000));
          return Promise.race([late,settingInvoke('setup_updates').then(found=>({found,ms:Math.round(performance.now()-start)}),e=>({error:String(e)}))]);
        }""")
        print("новые версии:", newer, flush=True)
        assert set(newer.get("found", {})) <= set(KEYS), newer
        assert "WinGet" in newer.get("error", "WinGet"), newer
    shot("real")
    if os.getenv("MECODE_TEST_INSTALL"):
        missing = [item["key"] for item in real["items"] if item["state"] != "ready"]
        print("нужно поставить:", missing, "WinGet:", real["winget"], flush=True)
        assert real["winget"] or not missing, "без WinGet настоящую установку не проверить"
        if missing:
            send.click()
            deadline = time.monotonic() + 600
            while time.monotonic() < deadline and send.inner_text() != "Далее":
                assert "Установить" not in send.inner_text(), wizard.inner_text()
                page.wait_for_timeout(500)
            shot("installed")
            print("после установки:", [row(key).inner_text() for key in KEYS], flush=True)
            assert states() == ["ready"] * 5, states()
            chosen = page.evaluate("setupSaved(setupChosenKey)")
            assert sorted(chosen) == sorted(missing), (chosen, missing)
        # Агенты ставятся со следующего шага. Входа на одноразовой машине нет, и мастер должен об этом сказать.
        send.click()
        for agent in ["claude", "codex"]:
            line = wizard.locator(f"[data-agent={agent}]")
            deadline = time.monotonic() + 300
            while time.monotonic() < deadline and "Нужен вход" not in line.inner_text():
                install = line.get_by_role("button", name="Установить")
                if install.count() and not line.locator(".setup-error").count():
                    install.click()
                page.wait_for_timeout(500)
            print("агент:", line.inner_text().replace("\n", " · "), flush=True)
            assert "Нужен вход" in line.inner_text(), wizard.inner_text()
        shot("agents")
    else:
        assert states() == ["ready"] * 5, "PATH не дополнен из записей Windows"
    # FreeHand берёт первый python.exe из PATH. Им не должен стать ярлык Microsoft Store.
    print("FreeHand:", page.evaluate("settingInvoke('freehand_setup',{login:false})"), flush=True)
    close("Пропустить")

    # Одна кнопка ставит всё по очереди, ошибка одной программы не мешает остальным.
    # После реального запуска в профиле уже есть выбор пользователя. У имитации
    # своя начальная запись, чтобы проверить и её сохранность, и добавление новых.
    page.evaluate("setupSave(setupChosenKey, ['python'])")
    page.evaluate(FIXTURE)
    setup(missing=["git", "uv"], old=["node"], fail={"node": "WinGet 0x8A150107: нет связи с сервером загрузки. Проверьте интернет."})
    open_check()
    until(lambda: send.inner_text() == "Установить недостающее · 3", "кнопка установки")
    assert "нужна 24.15" in row("node").inner_text()
    shot("missing")
    send.click()
    for key in ["git", "node", "uv"]:
        until(lambda: state(key) == "installing", key)
        assert send.is_disabled()
        if key == "node":
            assert "В очереди" in row("uv").inner_text()
            shot("installing")
        page.evaluate("setupFixture.release()")
    until(lambda: send.inner_text() == "Установить недостающее · 1", "осталась одна")
    assert states() == ["ready", "ready", "old", "ready", "ready"], states()
    assert "Проверьте интернет" in row("node").inner_text()
    assert row("node").get_by_role("button", name="Скачать").is_visible()
    shot("error")
    page.evaluate("setupFixture.fail={}")
    send.click()
    finish("node")
    until(lambda: send.inner_text() == "Готово", "всё установлено")
    assert calls() == ["git", "node", "uv", "node"] and states() == ["ready"] * 5
    send.click()
    wizard.wait_for(state="detached")
    print("PASS одна кнопка, очередь, ошибка и повтор", flush=True)

    # Обновления приходят позже проверки. «Готово» при этом остаётся «Готово», обновляет отдельная кнопка.
    # У Python версия WinGet старее той, что запускает Mecode: понижать её не предлагаем.
    setup(updates={"git": "31.0", "node": "32.0", "python": "29.9"}, fail={"node": "WinGet 0x8A15010C: установка отменена."}, holdUpdates=True)
    open_check()
    until(lambda: "Ищем обновления" in wizard.inner_text(), "поиск обновлений")
    page.evaluate("setupFixture.holdUpdates=false")
    button("Обновить · 2").wait_for()
    assert send.inner_text() == "Готово" and "30.0.1 → 31.0" in row("git").inner_text()
    assert row("python").locator(".setup-tag").inner_text() == "30.0.1"
    shot("updates")
    confirm = page.locator(".chat-confirm")
    for busy, free, reason in [("rooms.set('probe',{busy:['codex']})", "rooms.delete('probe')", "Агент ещё отвечает"),
                               ("terminalSessions.set('probe',{id:1})", "terminalSessions.delete('probe')", "Открыт терминал")]:
        page.evaluate(busy + ";0")
        button("Обновить · 2").click()
        assert reason in confirm.inner_text() and "Git и Git Bash, Node.js" in confirm.inner_text()
        confirm.get_by_role("button", name="Отмена").click()
        confirm.wait_for(state="detached")
        page.evaluate(free + ";0")
        assert calls() == [], "без согласия ничего не обновляется"
    button("Обновить · 2").click()
    for key in ["git", "node"]:
        until(lambda: "Обновляется" in row(key).inner_text(), key)
        page.evaluate("setupFixture.release()")
    button("Обновить · 1").wait_for()
    assert calls() == ["+git", "+node"]
    assert "установка отменена" in row("node").inner_text() and states() == ["ready"] * 5
    close()

    # Недостающее и новые версии ставит одна кнопка: сначала то, без чего не работает. Можно взять только недостающее.
    setup(missing=["uv"], updates={"git": "31.0"})
    open_check()
    until(lambda: send.inner_text() == "Установить и обновить · 2", "общая кнопка")
    send.click()
    finish("uv")
    finish("git")
    until(lambda: send.inner_text() == "Готово", "всё поставлено")
    assert calls() == ["uv", "+git"]
    until(lambda: "Обновлений нет" in wizard.inner_text(), "повторный поиск после установки")
    close()
    setup(missing=["uv"], updates={"git": "31.0"})
    open_check()
    button("Только недостающее · 1").click()
    finish("uv")
    button("Обновить · 1").wait_for()
    assert calls() == ["uv"]
    close()
    print("PASS обновления, согласие и выбор", flush=True)

    # Установку можно скрыть: она продолжается, её видно при повторном открытии, а итог приходит в уведомления.
    setup(missing=["git", "uv"])
    open_check()
    until(lambda: send.inner_text() == "Установить недостающее · 2", "перед скрытием")
    send.click()
    until(lambda: state("git") == "installing", "началась")
    page.keyboard.press("Escape")
    wizard.wait_for(state="detached")
    page.evaluate("setupFixture.release()")
    until(lambda: len(calls()) == 2, "вторая программа без окна")
    checks = page.evaluate("setupFixture.checks")
    open_check()
    assert states() == ["ready", "ready", "ready", "ready", "installing"], states()
    assert page.evaluate("setupFixture.checks") == checks, "во время установки проверка не начинается заново"
    close("Скрыть")
    page.evaluate("setupFixture.fail={uv:'WinGet 0x8A150105: на диске не хватает места.'}")
    page.evaluate("setupFixture.release()")
    page.locator("#inbox-count:not([hidden])").wait_for()
    page.locator("#open-inbox").click()
    news = page.locator(".inbox-row[data-kind=error]").first
    assert "Программы · Не удалось: uv" in news.inner_text() and "Обязательные программы" in news.inner_text()
    news.click()
    until(lambda: send.inner_text() == "Установить недостающее · 1", "из уведомления открывается проверка")
    chosen = page.evaluate("setupFixture.chosen")
    assert sorted(chosen) == ["git", "node", "python", "uv"], ("выбор человека запоминается", chosen)
    close()
    print("PASS скрытая установка и уведомление", flush=True)

    # Последний шаг мастера тоже не держит окно: программа ставится дальше, итог приходит в уведомления.
    setup(tools=[{"key": "rg", "package": "BurntSushi.ripgrep.MSVC", "installed": False, "version": None, "update": None}])
    page.evaluate("openSetupWizard('tools')")
    wizard.locator("[data-tool=rg] input").check()
    for name in ["Расширения", "Итог"]:
        until(send.is_enabled, name)
        send.click()
        until(lambda: wizard.locator("[aria-current=step]").inner_text().endswith(name), name)
    assert send.inner_text() == "Подтвердить и применить"
    send.click()
    until(lambda: calls() == ["rg"], "программа с последнего шага")
    assert button("Скрыть").is_visible()
    page.keyboard.press("Escape")
    wizard.wait_for(state="detached")
    page.evaluate("setupFixture.release()")
    until(lambda: page.evaluate("notices[0].label") == "Готово: настройка Mecode", "итог последнего шага")

    # Каталог не ответил: проверка всё равно полезна, причина видна.
    setup(updates={"error": "WinGet не ответил вовремя."})
    open_check()
    until(lambda: "не ответил вовремя" in wizard.inner_text(), "ошибка каталога")
    assert send.inner_text() == "Готово" and send.is_enabled()
    # Не удалась сама проверка: строки не зависают на «Проверяем…», повтор действительно проверяет заново.
    page.evaluate("setupFixture.checkError='Проверка программ прервалась'")
    button("Проверить заново").click()
    until(lambda: "Проверка программ прервалась" in wizard.inner_text(), "ошибка проверки")
    assert "Не проверено" in row("git").inner_text() and send.inner_text() == "Готово"
    setup()
    button("Проверить заново").click()
    until(lambda: states() == ["ready"] * 5, "проверка после ошибки")
    assert page.evaluate("setupFixture.checks") == 1
    close()

    # После обновления Mecode окно открывается само, но о том же самом второй раз не спрашивает.
    page.evaluate("localStorage.removeItem('mecode.setup.asked')")
    start = lambda: page.evaluate("checkEssentials()")
    start()
    assert not wizard.count(), "всё на месте, окно не нужно"
    setup(missing=["python", "uv"], delay=400)
    page.evaluate("folder=>createQuickChat(folder)", str(folder))
    draft = page.locator("#draft")
    draft.focus()
    page.evaluate("()=>{window.setupStart=checkEssentials()}")
    text = "privet kak dela"  # Playwright нажимает только латинские клавиши
    for letter in text:
        page.keyboard.press("Space" if letter == " " else letter)
        page.wait_for_timeout(60)
        assert not wizard.count(), "окно мешает набирать текст"
    assert draft.input_value() == text
    wizard.wait_for()
    until(lambda: send.inner_text() == "Установить недостающее · 2", "окно после паузы")
    for key in ["Space", "Enter", "Space"]:
        page.keyboard.press(key)
    page.wait_for_timeout(300)
    assert calls() == [] and wizard.is_visible(), "случайная клавиша ничего не ставит"
    close()
    start()
    assert not wizard.count(), "повторный вопрос о том же"
    setup(missing=["python"])
    start()
    assert not wizard.count(), "осталось то, о чём уже спрашивали"
    setup(missing=["python", "uv"])
    start()
    wizard.wait_for()
    close()
    print("PASS окно открывается само один раз и не мешает набору", flush=True)

    # Без WinGet кнопки установки нет, но видно, где взять каждую программу.
    setup(winget=False, missing=["node", "uv"])
    page.evaluate("openSetupWizard('check')")
    until(lambda: send.inner_text() == "Далее", "без WinGet")
    assert wizard.get_by_role("button", name="Скачать", exact=True).count() == 2
    assert button("Скачать App Installer").is_visible()
    page.set_viewport_size({"width": 430, "height": 760})
    shot("narrow")
    assert wizard.evaluate("d=>[...d.querySelectorAll('.setup-need')].every(r=>r.scrollWidth<=r.clientWidth+1)")
    close("Пропустить")

    # Установка перерисовывает список после каждой программы, но не возвращает его к началу.
    page.set_viewport_size({"width": 430, "height": 540})
    setup(missing=["node", "uv"])
    open_check()
    until(lambda: send.inner_text() == "Установить недостающее · 2", "узкое окно")
    send.click()
    until(lambda: state("node") == "installing", "установка в узком окне")
    top = wizard.locator(".setup-body").evaluate("b=>{b.scrollTop=b.scrollHeight;return b.scrollTop}")
    page.evaluate("setupFixture.release()")
    until(lambda: state("uv") == "installing", "вторая программа в узком окне")
    now = wizard.locator(".setup-body").evaluate("b=>b.scrollTop")
    assert top > 40 and abs(now - top) < 8, f"список прыгнул к началу: был на {top}, стал на {now}"
    page.evaluate("setupFixture.release()")
    until(lambda: send.inner_text() == "Готово", "узкое окно, всё готово")
    page.set_viewport_size({"width": 1280, "height": 800})
    close()

    # Отказ не запирает: мастер идёт дальше, остальные шаги на месте. Последний шаг напоминает о недостающем.
    # Медленный WinGet тоже не держит: ответа каталога здесь так и не будет.
    setup(missing=["uv"], tools=[], slow=True)
    page.evaluate("openSetupWizard('check')")
    button("Продолжить без них").click()
    for name in ["Агенты", "Дизайн", "Программы", "Расширения", "Итог"]:
        until(lambda: wizard.locator("[aria-current=step]").inner_text().endswith(name), name)
        if name != "Итог":
            until(send.is_enabled, name)
            send.click()
    assert send.inner_text() == "Сохранить дизайн" and "Не хватает: uv" in wizard.inner_text()
    close("Пропустить")

    # Из FreeHand открываются сразу расширения: рядом стоящие uv и Node.js должны быть видны.
    plugin = lambda name: wizard.locator(".setup-choice", has_text=name)
    page.evaluate("openSetupWizard('mcp')")
    until(lambda: "Подключить" in plugin("Agent Browser").inner_text(), "Node.js найден")
    assert plugin("Agent Browser").locator("input").is_enabled()
    assert "Нужен uv" in plugin("Browser Use").inner_text() and plugin("Browser Use").locator("input").is_disabled()
    close("Пропустить")
    assert not errors, errors
    print("PASS essentials", flush=True)


if __name__ == "__main__":
    # Как у программы, запущенной до установки остальных. Ярлык Python из Microsoft Store при этом стоит первым.
    root = os.environ["SystemRoot"]
    os.environ["PATH"] = os.pathsep.join([
        os.path.expandvars(r"%LOCALAPPDATA%\Microsoft\WindowsApps"), rf"{root}\System32", root, rf"{root}\System32\WindowsPowerShell\v1.0"])
    browser_smoke.check = check
    browser_smoke.run(real_agents=bool(os.getenv("MECODE_TEST_INSTALL")), executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
