"""Первый шаг мастера: проверка и установка WebView2, Git Bash, Node.js, Python и uv одной кнопкой.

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
  window.setupFixture={winget:true,missing:[],old:[],updates:{},fail:{},calls:[],release:null};
  const item=key=>{
    const f=window.setupFixture;
    if(f.missing.includes(key))return {key,state:'missing',version:null,minimum:''};
    if(f.old.includes(key))return {key,state:'old',version:'22.1.0',minimum:'24.15'};
    return {key,state:'ready',version:'30.0.1',minimum:''};
  };
  settingInvoke=async(name,args)=>{
    const f=window.setupFixture;
    if(name==='setup_essentials')return {winget:f.winget,items:['webview2','git','node','python','uv'].map(item)};
    if(name==='setup_updates'){
      await new Promise(resolve=>setTimeout(resolve,150));
      if(f.updates.error)throw f.updates.error;
      return {...f.updates};
    }
    if(name!=='setup_essential')return native(name,args);
    f.calls.push((args.upgrade?'+':'')+args.key);
    await new Promise(resolve=>f.release=resolve);
    if(f.fail[args.key])throw f.fail[args.key];
    f.missing=f.missing.filter(key=>key!==args.key);f.old=f.old.filter(key=>key!==args.key);delete f.updates[args.key];
    return item(args.key);
  };
}"""


def check(page, _folder, _url):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.set_default_timeout(15000)
    SHOTS.mkdir(parents=True, exist_ok=True)
    wizard = page.locator("#setup-wizard")
    send = wizard.locator(".setup-footer .send")
    row = lambda key: wizard.locator(f"[data-need={key}]")
    states = lambda: [row(key).get_attribute("data-state") for key in KEYS]

    def until(test, what):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            if test():
                return
            page.wait_for_timeout(50)
        raise AssertionError((what, states() if wizard.count() else "мастер закрыт", errors))

    def button(name):
        return wizard.get_by_role("button", name=name, exact=True)

    def setup(**values):
        page.evaluate("values=>Object.assign(setupFixture,{winget:true,missing:[],old:[],updates:{},fail:{},calls:[]},values)", values)

    # Настоящая проверка: Mecode запущен с урезанным PATH и находит программы по записям Windows.
    wizard.wait_for()
    assert wizard.locator("[aria-current=step]").inner_text().endswith("Основа")
    until(lambda: "checking" not in states(), "проверка не закончилась")
    real = page.evaluate("async()=>{const t=performance.now(),found=await settingInvoke('setup_essentials');return {ms:Math.round(performance.now()-t),...found}}")
    print("на этом компьютере:", real, flush=True)
    assert [item["key"] for item in real["items"]] == KEYS
    assert real["items"][0]["state"] == "ready", "окно уже работает на WebView2"
    assert real["ms"] < 9000, real["ms"]
    if real["winget"]:
        newer = page.evaluate("async()=>{const t=performance.now();try{return {found:await settingInvoke('setup_updates'),ms:Math.round(performance.now()-t)}}catch(e){return {error:String(e)}}}")
        print("новые версии:", newer, flush=True)
        assert "error" in newer or set(newer["found"]) <= set(KEYS), newer
    page.screenshot(path=SHOTS / "essentials-real.png")
    if os.getenv("MECODE_TEST_INSTALL"):
        missing = [item["key"] for item in real["items"] if item["state"] != "ready"]
        print("нужно поставить:", missing, "WinGet:", real["winget"], flush=True)
        assert real["winget"] or not missing, "без WinGet настоящую установку не проверить"
        if missing:
            send.click()
            deadline = time.monotonic() + 600
            while time.monotonic() < deadline and send.is_disabled():
                page.wait_for_timeout(500)
            page.screenshot(path=SHOTS / "essentials-installed.png")
            print("после установки:", [row(key).inner_text() for key in KEYS], flush=True)
            assert states() == ["ready"] * 5, states()
    else:
        assert states() == ["ready"] * 5, "PATH не дополнен из записей Windows"
    button("Пропустить").click()
    wizard.wait_for(state="detached")

    # Одна кнопка ставит всё по очереди, ошибка одной программы не мешает остальным.
    page.evaluate(FIXTURE)
    setup(missing=["git", "uv"], old=["node"], fail={"node": "WinGet 0x8A150107: нет связи с сервером загрузки. Проверьте интернет."})
    page.evaluate("openSetupWizard('check',{only:true})")
    until(lambda: send.inner_text() == "Установить недостающее · 3", "кнопка установки")
    assert "нужна 24.15" in row("node").inner_text()
    page.wait_for_timeout(500)
    assert page.evaluate("document.activeElement.textContent") == "Установить недостающее · 3"
    page.screenshot(path=SHOTS / "essentials-missing.png")
    send.click()
    for key in ["git", "node", "uv"]:
        until(lambda: row(key).get_attribute("data-state") == "installing", key)
        assert send.is_disabled() and not button("Закрыть").is_visible()
        page.keyboard.press("Escape")
        page.keyboard.press("Escape")
        assert wizard.is_visible(), "установку нельзя закрыть на середине"
        if key == "node":
            page.screenshot(path=SHOTS / "essentials-installing.png")
        page.evaluate("setupFixture.release()")
    until(lambda: send.inner_text() == "Установить недостающее · 1", "осталась одна")
    assert states() == ["ready", "ready", "old", "ready", "ready"], states()
    assert "Проверьте интернет" in row("node").inner_text()
    assert row("node").get_by_role("button", name="Скачать").is_visible()
    page.screenshot(path=SHOTS / "essentials-error.png")
    page.evaluate("setupFixture.fail={}")
    send.click()
    until(lambda: row("node").get_attribute("data-state") == "installing", "повтор")
    page.evaluate("setupFixture.release()")
    until(lambda: send.inner_text() == "Готово", "всё установлено")
    assert page.evaluate("setupFixture.calls") == ["git", "node", "uv", "node"]
    assert states() == ["ready"] * 5
    send.click()
    wizard.wait_for(state="detached")

    # Обновления приходят позже проверки. «Готово» при этом остаётся «Готово», обновляет отдельная кнопка.
    setup(updates={"git": "31.0", "node": "32.0"}, fail={"node": "WinGet 0x8A15010C: установка отменена."})
    page.evaluate("openSetupWizard('check',{only:true})")
    until(lambda: "Ищем обновления" in wizard.inner_text(), "поиск обновлений")
    button("Обновить · 2").wait_for()
    assert send.inner_text() == "Готово" and "30.0.1 → 31.0" in row("git").inner_text()
    page.wait_for_timeout(500)
    page.screenshot(path=SHOTS / "essentials-updates.png")
    page.evaluate("rooms.set('busy-probe',{busy:['codex']})")
    button("Обновить · 2").click()
    until(lambda: "Агенты ещё работают" in wizard.inner_text(), "агенты заняты")
    assert page.evaluate("setupFixture.calls") == []
    page.evaluate("rooms.delete('busy-probe')")
    button("Обновить · 2").click()
    for key in ["git", "node"]:
        until(lambda: "Обновляется" in row(key).inner_text(), key)
        page.evaluate("setupFixture.release()")
    button("Обновить · 1").wait_for()
    assert page.evaluate("setupFixture.calls") == ["+git", "+node"]
    assert "установка отменена" in row("node").inner_text() and states() == ["ready"] * 5
    assert "Агенты ещё работают" not in wizard.inner_text()
    button("Закрыть").click()
    wizard.wait_for(state="detached")

    # Недостающее и новые версии ставит одна кнопка: сначала то, без чего не работает.
    setup(missing=["uv"], updates={"git": "31.0"})
    page.evaluate("openSetupWizard('check',{only:true})")
    until(lambda: send.inner_text() == "Установить и обновить · 2", "общая кнопка")
    send.click()
    for key in ["uv", "git"]:
        until(lambda: row(key).get_attribute("data-state") == "installing", key)
        page.evaluate("setupFixture.release()")
    until(lambda: send.inner_text() == "Готово", "всё поставлено")
    assert page.evaluate("setupFixture.calls") == ["uv", "+git"]
    until(lambda: "Обновлений нет" in wizard.inner_text(), "повторный поиск после установки")
    send.click()
    wizard.wait_for(state="detached")

    # Каталог не ответил: проверка всё равно полезна, причина видна.
    setup(updates={"error": "Истекло время проверки WinGet."})
    page.evaluate("openSetupWizard('check',{only:true})")
    until(lambda: "Истекло время" in wizard.inner_text(), "ошибка каталога")
    assert send.inner_text() == "Готово" and send.is_enabled()
    send.click()
    wizard.wait_for(state="detached")

    # После обновления Mecode проверка открывается сама, но об одном и том же спрашивает один раз.
    page.evaluate("checkEssentials()")
    page.wait_for_timeout(200)
    assert not wizard.count(), "всё на месте, окно не нужно"
    setup(missing=["uv"])
    page.evaluate("checkEssentials()")
    until(lambda: send.inner_text() == "Установить недостающее · 1", "проверка при запуске")
    button("Закрыть").click()
    wizard.wait_for(state="detached")
    page.evaluate("checkEssentials()")
    page.wait_for_timeout(200)
    assert not wizard.count(), "повторный вопрос о том же"
    setup(missing=["uv", "python"])
    page.evaluate("checkEssentials()")
    wizard.wait_for()
    button("Закрыть").click()

    # Без WinGet кнопки установки нет, но видно, где взять каждую программу.
    setup(winget=False, missing=["node", "uv"])
    page.evaluate("openSetupWizard()")
    until(lambda: send.inner_text() == "Далее →", "без WinGet")
    assert wizard.get_by_role("button", name="Скачать", exact=True).count() == 2
    assert button("Скачать App Installer").is_visible()
    page.set_viewport_size({"width": 430, "height": 760})
    page.wait_for_timeout(500)
    page.screenshot(path=SHOTS / "essentials-narrow.png")
    assert wizard.evaluate("d=>[...d.querySelectorAll('.setup-need')].every(r=>r.scrollWidth<=r.clientWidth+1)")
    button("Проверить заново").click()
    until(lambda: send.is_enabled() and send.inner_text() == "Далее →", "повторная проверка")
    page.set_viewport_size({"width": 1280, "height": 800})
    button("Пропустить").click()
    wizard.wait_for(state="detached")

    # Отказ не запирает: мастер идёт дальше, остальные шаги на месте.
    setup(missing=["uv"])
    page.evaluate("openSetupWizard()")
    button("Продолжить без них").click()
    for name in ["Дизайн", "Программы", "Расширения", "Подтверждение"]:
        until(lambda: wizard.locator("[aria-current=step]").inner_text().endswith(name), name)
        if name != "Подтверждение":
            until(send.is_enabled, name)
            send.click()
    assert send.inner_text() == "Сохранить дизайн"
    button("Пропустить").click()
    assert not errors, errors
    print("PASS essentials", flush=True)


if __name__ == "__main__":
    # Как у программы, запущенной до установки остальных.
    root = os.environ["SystemRoot"]
    os.environ["PATH"] = os.pathsep.join([rf"{root}\\System32", root, rf"{root}\\System32\\WindowsPowerShell\\v1.0"])
    browser_smoke.check = check
    browser_smoke.run(executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
