"""Проверка перед выпуском с настоящими Claude Code и Codex: ответ, /btw, сообщение посреди работы, /compact и «Стоп» в собранной программе.

python desktop/tests/separate_desktop.py desktop/tests/live_agents.py [claude] [codex] [--picture] [--pair] [--steps] [--plain] [--full] [--english]

Codex идёт в режиме «Авто»: так видно, что ему доступны запись в папку и постоянный сервер.
Папку аккаунта, где песочница Windows ещё не выбрана, задаёт CODEX_HOME.
--picture просит Codex нарисовать одну картинку: она тратит лимит изображений.
--pair проверяет «Сделать и проверить»: Claude делает, Codex проверяет.
--steps просит агента вести план и проверяет, что список шагов виден в карточке и в чате.
--plain включает обычную песочницу Codex: нужно, если его песочница с правами администратора не запускается.
--full даёт Codex полный доступ, совсем без песочницы.
--english открывает окно на английском, пишет агентам по-английски и проверяет, что по-английски они и отвечают.

Нужен вход в оба CLI. Расходует немного лимита: берёт самые лёгкие модели и короткие запросы.
Профиль Mecode временный, рабочая папка тоже.
"""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

import browser_smoke

LIGHT = {"claude": "haiku", "codex": "luna"}
PERMISSION = {"claude": "full", "codex": "full" if "--full" in sys.argv else "auto"}
# На низком рассуждении Luna иногда выдумывает ответ, не открывая файл.
EFFORT = {"claude": "low", "codex": "medium"}
ENGLISH = "--english" in sys.argv


def say(russian, english):
    return english if ENGLISH else russian


def pings(tag):
    """Живые процессы ping с нашей меткой."""
    script = f"@(Get-CimInstance Win32_Process -Filter \"name='ping.exe'\" | ? CommandLine -like '*{tag}*').Count"
    return int(subprocess.run(["powershell", "-NoProfile", "-Command", script], capture_output=True, text=True).stdout.strip() or 0)


def check(page, folder, _url):
    page.set_default_timeout(20000)
    # Codex Luna выбирает язык ответа и по имени папки, а папка сценариев называется «Проект».
    if ENGLISH and "--russian-folder" not in sys.argv:
        folder = folder.parent / "shop"
        folder.mkdir()

    def wait(expression, arg=None, seconds=120, what=""):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            result = page.evaluate(expression, arg)
            if result:
                return result
            # Лимит, вход или сеть: ждать дальше нечего.
            error = page.evaluate("[...(typeof activeId==='undefined'||!activeId?[]:messagesFor(activeId).values())].find(m=>m.kind==='error')?.text")
            assert not error, (what or expression, error)
            page.wait_for_timeout(150)
        raise AssertionError((what or expression, page.evaluate("[...messagesFor(activeId).values()].slice(-4).map(m=>[m.author,m.kind,m.text.slice(0,300)])")))

    def replies(agent):
        return page.evaluate("a=>[...messagesFor(activeId).values()].filter(m=>m.author===a&&m.kind==='chat').map(m=>m.text)", agent)

    def send(text):
        draft = page.locator("#draft")
        draft.fill(text)
        draft.press("Enter")

    def english():
        """В английском окне агенты пишут по-английски. Папка проверки называется «Проект», её имя не считается."""
        if ENGLISH:
            said = page.evaluate("()=>[...messagesFor(activeId).values()].filter(m=>['claude','codex'].includes(m.author)&&m.kind==='chat').map(m=>m.text)")
            russian = [text for text in said if any("а" <= c <= "я" for c in text.lower().replace(folder.name.lower(), ""))]
            assert said and not russian, russian
            print(f"PASS ответы на английском: {len(said)}", flush=True)

    def idle(agent):
        wait("a=>!rooms.get(activeId).busy.includes(a)", agent, what=f"{agent} не закончил")

    # tempfile закрывает папку так, что в правах нет самого пользователя, и песочница Codex её не читает.
    # У настоящих проектов права обычные.
    subprocess.run(["icacls", str(folder.parent), "/grant", f"{os.environ['USERNAME']}:(OI)(CI)F"], check=True, capture_output=True)
    (folder / "note.txt").write_text(say("Сервер слушает порт 5173.\n", "The server listens on port 5173.\n"), encoding="utf8")
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text(say("Пропустить", "Skip"), exact=True).click()
    agents = [name for name in LIGHT if name in sys.argv[1:]] or list(LIGHT)
    if "--plain" in sys.argv:
        page.evaluate("saveCoreSettings({provider_options:{codex_plain_sandbox:true}})")

    def light(agent, permission):
        models = wait("async a=>{await loadModelCatalog?.();return modelCatalog?.[a]?.length&&modelCatalog[a].map(m=>m.id)}"
                      if page.evaluate("typeof loadModelCatalog==='function'") else "a=>modelCatalog?.[a]?.length&&modelCatalog[a].map(m=>m.id)", agent, what="список моделей")
        model = next((m for m in models if LIGHT[agent] in m), models[-1])
        page.evaluate("([a,model,permission,effort])=>persistAgent(activeId,a,{...rooms.get(activeId).agents[a],model,effort,fast:false,permission})", [agent, model, permission, EFFORT[agent]])
        return model

    if "--pair" in sys.argv:
        page.evaluate("folder=>createQuickChat(folder)", str(folder))
        light("claude", "edits")
        light("codex", PERMISSION["codex"])
        page.evaluate("localStorage.setItem(pairChoiceKey,JSON.stringify({doer:'claude',reviewer:'codex',max_rounds:2}));setPairMode(activeId,true);renderControls()")
        started = time.monotonic()
        send(say("Создай файл total.js с функцией total(list): она складывает числа из списка. Больше ничего не добавляй.",
                 "Create total.js with a function total(list) that adds up the numbers in the list. Do not add anything else."))
        text = wait("()=>[...messagesFor(activeId).values()].find(m=>m.kind==='pair'&&m.text.includes('mecode-pair'))?.text", seconds=300, what="итог проверки")
        page.wait_for_timeout(500)
        page.screenshot(path="target/window-tests/live-pair.png")
        assert (folder / "total.js").exists() and '"approved":true' in text, (text, replies("codex")[-1:])
        english()
        print(f"PASS «Сделать и проверить» за {time.monotonic() - started:.0f} с: {text.splitlines()[0]}", flush=True)
        agents = [name for name in LIGHT if name in sys.argv[1:]]
    for agent in agents:
        page.evaluate("folder=>createQuickChat(folder)", str(folder))
        model = light(agent, PERMISSION[agent])

        started = time.monotonic()
        send(f"@{agent} " + say("Прочитай note.txt и ответь одним числом: какой порт?", "Read note.txt and answer with one number: which port?"))
        wait("a=>[...messagesFor(activeId).values()].some(m=>m.author===a&&m.kind==='chat')", agent, what=f"{agent} не ответил")
        took = time.monotonic() - started
        idle(agent)
        assert "5173" in replies(agent)[-1], replies(agent)
        usage = page.evaluate("a=>rooms.get(activeId).context?.[a]", agent)
        assert usage and usage["used"] > 0 and usage["window"], usage
        print(f"PASS {agent} ({model}) ответил за {took:.1f} с, контекст {usage['used']} из {usage['window']}", flush=True)

        made = folder / f"{agent}.txt"
        send(f"@{agent} " + say(f"Создай в этой папке файл {made.name} с текстом ready. Больше ничего не делай.",
                                f"Create a file {made.name} in this folder with the text ready. Do nothing else."))
        for _ in range(240):
            if made.is_file() and made.stat().st_size:
                break
            page.wait_for_timeout(500)
        idle(agent)
        assert made.is_file() and b"ready" in made.read_bytes().replace(b"\0", b""), replies(agent)[-1:]
        print(f"PASS {agent} создал файл в режиме {PERMISSION[agent]}", flush=True)

        if "--steps" in sys.argv:
            (folder / "calc.py").write_text("def add(a, b):\n    return a - b\n", encoding="utf8")
            send(f"@{agent} " + say("Исправь ошибку в calc.py, добавь функцию multiply, напиши test_calc.py и запусти его. Веди план работы.",
                                    "Fix the bug in calc.py, add a multiply function, write test_calc.py and run it. Keep a plan of the work."))
            wait("()=>document.querySelector('.turn-card .plan-step')", seconds=150, what="список шагов в карточке")
            page.screenshot(path=f"target/window-tests/live-steps-{agent}.png")
            idle(agent)
            steps = page.evaluate("()=>[...(document.querySelector('#feed .agent-plan')?.querySelectorAll('.plan-step')||[])].map(s=>[s.dataset.state,s.innerText])")
            assert len(steps) >= 2 and any(state == "completed" for state, _ in steps), steps
            print(f"PASS {agent} список шагов: {steps}", flush=True)

        if agent == "codex" and "--picture" in sys.argv:
            send("@codex Нарисуй маленький синий круг на белом фоне. Одна картинка, без пояснений.")
            picture = wait("()=>[...messagesFor(activeId).values()].flatMap(m=>m.author==='codex'&&m.attachments||[]).find(a=>a.is_image)", seconds=240, what="картинка в чате")
            idle(agent)
            size = Path(picture["path"]).stat().st_size
            wait("()=>[...document.querySelectorAll('#feed img')].some(i=>i.complete&&i.naturalWidth>100)", what="картинка на экране")
            page.screenshot(path="target/window-tests/live-picture.png")
            print(f"PASS {agent} картинка в чате: {picture['name']}, {size} байт", flush=True)

        count = page.evaluate("messagesFor(activeId).size")
        send(f"/btw @{agent} " + say("какой порт у сервера? Одним числом.", "which port does the server use? One number."))
        card = page.locator(".aside-card")
        card.wait_for()
        wait("()=>/5173/.test(document.querySelector('.aside-answer')?.textContent)", what="ответ /btw")
        assert page.evaluate("messagesFor(activeId).size") == count
        card.get_by_role("button", name=say("Закрыть", "Close")).click()
        print(f"PASS {agent} /btw не попал в историю", flush=True)

        turns = page.evaluate("[...messagesFor(activeId).values()].length")
        send(f"@{agent} " + say("Выполни в терминале ping -n 12 127.0.0.1, дождись конца и ответь одним коротким предложением.",
                                "Run ping -n 12 127.0.0.1 in the terminal, wait for it to end and answer in one short sentence."))
        page.locator(".turn-phase", has_text="ping").or_(page.locator(".turn-detail", has_text="ping")).first.wait_for(timeout=60000)
        page.locator("#draft").fill(f"@{agent} " + say("Добавь в ответ слово АНАНАС.", "Add the word PINEAPPLE to your answer."))
        page.locator("#send-now").click()
        if agent == "claude":  # Codex подтверждает приём сразу, надпись не успевает появиться
            wait("word=>$('queue-status').textContent.includes(word)", say("прочтёт", "will read"), what="сообщение передано")
        idle(agent)
        after = page.evaluate("n=>[...messagesFor(activeId).values()].slice(n).map(m=>[m.author,m.kind,m.text])", turns)
        assert say("АНАНАС", "PINEAPPLE") in replies(agent)[-1].upper(), after
        assert not any("Остановлено" in text or "Неполный" in text for _, _, text in after), after
        print(f"PASS {agent} учёл сообщение посреди работы: {replies(agent)[-1][:120]}", flush=True)

        send(f"/compact @{agent}")
        text = wait("([a,n])=>[...messagesFor(activeId).values()].slice(n).find(m=>['compact','error'].includes(m.kind))?.text", [agent, count], what="сжатие")
        assert "контекст сжат" in text or "сжимать пока нечего" in text, text
        idle(agent)
        print(f"PASS {agent} /compact: {text}", flush=True)

        tag = str(20000 + os.getpid() % 9000 + len(agent))
        send(f"@{agent} " + say("Выполни в терминале ровно эту команду и дождись её конца, ничего больше не делай:",
                                "Run exactly this command in the terminal and wait for it to end, do nothing else:") + f" ping -n 90 -w {tag} 127.0.0.1")
        for _ in range(90):
            if pings(tag):
                break
            page.wait_for_timeout(500)
        else:
            raise AssertionError((f"{agent} не запустил команду", replies(agent)[-1:]))
        page.locator("#stop").click()
        idle(agent)
        page.wait_for_timeout(1500)
        left = pings(tag)
        assert not left, f"{agent}: после «Стоп» осталось процессов: {left}"
        print(f"PASS {agent} «Стоп» завершил команду", flush=True)
        english()


if __name__ == "__main__":
    browser_smoke.check = check
    try:
        browser_smoke.run(real_agents=True, language=say("ru", "en-US"), executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
    finally:
        # Claude Code хранит разговоры по папкам. Убираем только папки этой проверки.
        for path in (Path.home() / ".claude" / "projects").glob("*mecode-browser-*"):
            shutil.rmtree(path, ignore_errors=True)
