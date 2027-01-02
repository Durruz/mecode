"""«Штаб» в настоящем окне: поле задач, разделы справа, подключение агента, письмо для Dot."""
import json
import re
from pathlib import Path

import browser_smoke
from shtab_smoke import open_tab, wait_for

SHOTS = Path("target/window-tests")
SIDES = """() => {
  const box = q => { const e = document.querySelector('#shtab-panel ' + q); if (!e) return null; const r = e.getBoundingClientRect(); return {x: r.x, y: r.y, w: r.width, h: r.height, b: r.bottom, over: e.scrollWidth - e.clientWidth}; };
  const panel = document.querySelector('#shtab-panel').getBoundingClientRect();
  return {panel: {b: panel.bottom, r: panel.right}, stage: box('.shtab-stage-host'), dock: box('.shtab-dock'), tabs: box('.shtab-tabs'), side: box('.shtab-section-host'), scroll: box('.shtab-scroll'), section: box('.shtab-section')};
}"""


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)[:300]))
    page.set_default_timeout(8000)
    SHOTS.mkdir(parents=True, exist_ok=True)
    wait_for(page, "typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("f => createQuickChat(f)", str(folder))
    act = lambda **c: page.evaluate("c => request('/api/shtab/action', 'POST', c)", c)["result"]
    shared = lambda: page.evaluate("async () => (await request('/api/shtab')).shared")
    dot = act(op="add", kind="dot")["id"]
    act(op="profile", id=dot, name="Новости", job="Ищет новости", look=3)
    act(op="propose", title="Созвон", start=page.evaluate("new Date(Date.now() + 864e5).toISOString()"), end=page.evaluate("new Date(Date.now() + 9e7).toISOString()"))
    assert page.evaluate("window.__TAURI__.core.invoke('shtab_drive', {op:'status'})") == {"connected": False, "folder": None, "agents": []}
    # Письмо и адрес не уходят наружу: окно обращается к подставным командам.
    page.evaluate("""() => {
      window.calls = []; window.copied = ''; window.address = 'https://one.example.com';
      window.driveCalls = [];
      const drive = {connected: false, folder: null, agents: []};
      const original = window.__TAURI__.core.invoke;
      const fake = (name, args) => name === 'phone_status' ? Promise.resolve({url: address, agents: true})
        : name === 'shtab_mail' ? (calls.push(args), Promise.resolve())
        : name === 'shtab_drive' ? fakeDrive(args) : original(name, args);
      function fakeDrive(args) {
        driveCalls.push(args);
        if (args.op === 'connect') drive.connected = true;
        if (args.op === 'select') { drive.folder = 'Проекты'; drive.agents = []; }
        if (args.op === 'grant') drive.agents = args.allow ? [args.agent] : [];
        if (args.op === 'disconnect') Object.assign(drive, {connected: false, folder: null, agents: []});
        return Promise.resolve({...drive});
      }
      window.__TAURI__ = {...window.__TAURI__, core: {...window.__TAURI__.core, invoke: fake}};
      Object.defineProperty(navigator, 'clipboard', {configurable: true, value: {writeText: async text => { copied = text; }}});
    }""")
    page.locator("#nav-shtab").click()
    panel = page.locator("#shtab-panel")
    key = lambda name: panel.locator(f'[data-shtab-key="{name}"]')
    button = lambda text: panel.get_by_role("button", name=text, exact=True)
    panel.wait_for()

    # Разделы занимают рабочую область. Комната и поручения открываются отдельно.
    page.set_viewport_size({"width": 1440, "height": 900})
    page.wait_for_timeout(500)
    for tab in ("talk", "waiting", "agents", "tasks", "projects", "events", "day", "plan", "files", "log"):
        open_tab(panel, tab)
        page.wait_for_timeout(120)
        box = page.evaluate(SIDES)
        assert box["stage"]["w"] == 0 and box["side"]["w"] >= box["scroll"]["w"] - 1, box
        if tab == "tasks":
            assert len(set(panel.locator(".shtab-col-head").evaluate_all("els => els.map(el => el.getBoundingClientRect().top)"))) == 1
        else:
            assert not panel.locator(".shtab-dock").is_visible()
        if tab == "plan":
            assert panel.locator(".shtab-month").bounding_box()["x"] < panel.locator(".shtab-agenda").bounding_box()["x"]
        assert box["section"]["y"] < 400 and (not box["dock"] or box["dock"]["b"] <= box["panel"]["b"] + 1), (tab, box)
        assert max(box[part]["over"] for part in ("stage", "side", "scroll", "section")) <= 0, (tab, box)
    open_tab(panel, "day")
    panel.locator(".shtab-plan--proposal").get_by_text("Созвон").wait_for()
    for theme in ("day", "night"):
        if panel.get_attribute("data-theme") != theme:
            key("theme").click()
        page.wait_for_timeout(350)
        page.screenshot(path=SHOTS / f"shtab-desk-{theme}.png")

    # Длинная задача уходит целиком, снимки не сбивают набранный текст.
    open_tab(panel, "tasks")
    long = "Сводка\n" + "я" * 15_000
    key("dispatch").fill(long)
    panel.locator(".shtab-count").get_by_text(re.compile("15.007 из 100 000")).wait_for()
    key("who-" + dot).check()
    act(op="note", text="Снимок посреди набора")
    page.wait_for_timeout(300)
    assert key("dispatch").input_value() == long and key("who-" + dot).is_checked()
    button("Оставить в очереди").click()
    wait_for(page, "() => !document.querySelector('[data-shtab-key=dispatch]').value")
    assert list(shared()["texts"].values()) == [long]
    key("dispatch").fill("я" * 100_001)
    key("who-" + dot).check()
    button("Оставить в очереди").click()
    panel.locator(".shtab-error").get_by_text("длиннее 100 000").wait_for()
    assert len(key("dispatch").input_value()) == 100_001, "отклонённый текст не пропадает"
    key("dispatch").fill("")
    key("who-" + dot).uncheck()
    assert panel.locator(".shtab-error").first.is_hidden()

    # Подключение: ссылка, расписание, фраза, смена адреса.
    key("view-rooms").click()
    key("view-list").click()
    key("row-" + dot).click()
    key("card-links").click()
    button("Создать ссылку").click()
    link = panel.get_by_label("Личная ссылка")
    link.wait_for()
    assert re.fullmatch(r"https://one\.example\.com/shtab/mcp/[0-9a-f]{64}", link.input_value()), link.input_value()
    assert shared()["bases"] == {dot: "https://one.example.com"}
    key("plan-" + dot).select_option("custom")
    hours = key("plan-hours-" + dot)
    hours.fill("5")
    panel.get_by_text("Запусков в сутки: 4.").wait_for()
    hours.fill("0")
    panel.get_by_text("Укажите от 1 до 24 часов.").first.wait_for()
    hours.fill("8")
    button("Скопировать фразу для агента").click()
    wait_for(page, "() => copied")
    phrase = page.evaluate("copied")
    assert link.input_value() in phrase and "take_task" in phrase and "часов между запусками: 8" in phrase, phrase
    page.screenshot(path=SHOTS / "shtab-desk-links.png")
    page.evaluate("() => { address = 'https://two.example.com'; }")
    key("card-tasks").click()
    key("card-links").click()
    panel.get_by_text("Адрес Mecode сменился").wait_for()
    assert panel.get_by_label("Личная ссылка").count() == 0, "ссылка видна только сразу после создания"

    # Письмо: только на сохранённый адрес.
    assert button("Поторопить письмом").count() == 0
    key("mail-" + dot).fill("dot@example.com")
    button("Сохранить почту").click()
    button("Поторопить письмом").click()
    wait_for(page, "() => calls.length === 1")
    assert page.evaluate("calls[0].to") == "dot@example.com" and "changes" in page.evaluate("calls[0].body")
    page.keyboard.press("Escape")

    # Узкое окно и широкий монитор. История не вытесняет доску за нижний край.
    key("view-rooms").click()
    page.set_viewport_size({"width": 1000, "height": 800})
    page.wait_for_timeout(500)
    key("tab-tasks").click()
    page.wait_for_timeout(900)
    box = page.evaluate(SIDES)
    assert box["section"]["y"] < 500 and box["scroll"]["over"] <= 0, box
    page.screenshot(path=SHOTS / "shtab-desk-narrow.png")
    key("task-new").fill("я" * 301)
    key("task-add").click()
    assert key("task-new").input_value() == "я" * 301
    assert key("task-new").get_attribute("aria-invalid") == "true"
    for title in ("я" * 300, "Сводка", "Запрос", "Целевая карточка"):
        key("task-new").fill(title)
        key("task-add").click()
    wait_for(page, "async () => (await request('/api/shtab')).tasks.length === 5")
    saved = page.evaluate("async () => (await request('/api/shtab')).tasks")
    assert saved[1]["title"] == "я" * 300 and saved[-1]["title"] == "Целевая карточка"
    for width, height in ((850, 620), (1024, 768), (1366, 768), (1920, 1080)):
        page.set_viewport_size({"width": width, "height": height})
        page.wait_for_timeout(120)
        headers = panel.locator(".shtab-col-head").evaluate_all("els => els.map(el => el.getBoundingClientRect().toJSON())")
        assert len(headers) == 4 and len({h["top"] for h in headers}) == 1, headers
        assert headers[0]["bottom"] < height, headers
        if width >= 1024:
            assert headers[-1]["right"] <= width, headers
        if width == 850:
            panel.get_by_role("button", name="Следующие разделы").click()
            wait_for(page, "document.querySelector('.shtab-tabs').scrollLeft > 0")
    heights = panel.locator("select.shtab-field").evaluate_all("els => els.map(el => el.offsetHeight).filter(Boolean)")
    assert heights and max(heights) < 46, ("стрелка списка ушла на вторую строку", heights)
    page.screenshot(path=SHOTS / "shtab-board-wide.png")

    def search(text):
        key("search").fill(text)
        panel.locator(".shtab-found").filter(has_text=text).click()
        hit = panel.locator(".shtab-search-hit")
        hit.wait_for()
        assert hit.evaluate("""el => {
          const r = el.getBoundingClientRect();
          return el.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
        }"""), (text, hit.bounding_box())

    page.set_viewport_size({"width": 1024, "height": 768})
    search("Целевая карточка")
    assert panel.locator(".shtab-search-hit").get_attribute("data-task-id") == saved[-1]["id"]
    key("tab-plan").click()
    assert 28 <= panel.locator(".shtab-date").count() <= 42
    today = key("event-start").input_value()[:10]
    key("month-next").click()
    assert key("event-start").input_value()[:7] != today[:7]
    key("calendar-today").click()
    assert key("event-start").input_value()[:10] == today
    page.keyboard.press("ArrowRight")
    panel.locator(".shtab-agenda").get_by_text("Созвон", exact=True).wait_for()
    page.screenshot(path=SHOTS / "shtab-calendar.png")
    # Без Google: своя встреча сохраняется сразу, предложение принимают, удаление переспрашивает.
    agenda = panel.locator(".shtab-agenda")
    key("event-title").fill("Своя встреча")
    key("event-submit").click()
    mine = agenda.locator(".shtab-calendar-event", has_text="Своя встреча")
    mine.get_by_text("В Штабе", exact=True).wait_for()
    assert key("event-title").input_value() == ""
    page.set_viewport_size({"width": 1440, "height": 900})
    for theme in ("night", "day"):
        if panel.get_attribute("data-theme") != theme:
            key("theme").click()
        page.wait_for_timeout(350)
        page.screenshot(path=SHOTS / f"shtab-calendar-{theme}.png")
    page.set_viewport_size({"width": 1024, "height": 768})
    agenda.get_by_role("button", name="Принять в Штаб", exact=True).click()
    wait_for(page, "async () => (await request('/api/shtab')).shared.proposals.every(e => e.local)")
    mine.get_by_role("button", name="Удалить", exact=True).click()
    mine.get_by_role("button", name="Удалить встречу", exact=True).click()
    mine.wait_for(state="detached")
    assert [e["title"] for e in shared()["proposals"]] == ["Созвон"]
    key("calendar-setup").click()
    key("calendar-client").fill("test-client")
    key("calendar-secret").fill("test-only")
    for i in range(5):
        act(op="note", text=f"Запись {i}")
    version = act(op="file_write", name="Новости.md", text="первая", version="")["version"]
    act(op="file_write", name="Новости.md", text="вторая", version=version)
    assert key("calendar-secret").input_value() == "test-only"
    key("tab-files").click()
    # OAuth и Drive здесь подставные. Проверяем путь владельца в настоящем WebView2.
    act(op="permission", id=dot, mode="write")
    key("drive-setup").click()
    key("drive-client").fill("test-drive-client")
    key("drive-secret").fill("test-drive-secret")
    key("drive-connect").click()
    folder_url = "https://drive.google.com/drive/folders/test-folder"
    key("drive-folder").fill(folder_url)
    key("drive-select").click()
    panel.get_by_text("Папка на Google Диске · Проекты", exact=True).wait_for()
    agent_access = key("drive-agent-" + dot)
    agent_access.check()
    agent_access.wait_for()
    assert agent_access.is_checked()
    panel.get_by_text("Новости · Чтение и создание документов", exact=True).wait_for()
    key("drive-setup").evaluate("el => { el.closest('.shtab-scroll').scrollTop = 0; }")
    page.screenshot(path=SHOTS / "shtab-drive.png")
    agent_access.uncheck()
    agent_access.wait_for()
    assert not agent_access.is_checked()
    key("drive-disconnect").click()
    assert key("drive-secret").input_value() == ""
    assert page.evaluate("driveCalls.filter(({op}) => op !== 'status')") == [
        {"op": "connect", "client": "test-drive-client", "secret": "test-drive-secret"},
        {"op": "select", "folder": folder_url},
        {"op": "grant", "agent": dot, "allow": True},
        {"op": "grant", "agent": dot, "allow": False},
        {"op": "disconnect"},
    ]
    key("file-name").fill("Черновик.md")
    key("file-content").fill("Незаконченный текст")
    search("Новости.md")
    history = panel.locator(".shtab-file[open]")
    history.get_by_text("Версия 2 · Текущая", exact=True).wait_for()
    act(op="note", text="Обновление в другом окне")
    history.get_by_role("button", name="Открыть", exact=True).last.click()
    panel.locator(".shtab-file-prompt").get_by_role("button", name="Отмена").click()
    assert key("file-name").input_value() == "Черновик.md"
    assert key("file-content").input_value() == "Незаконченный текст"
    key("tab-plan").click()
    assert key("calendar-secret").input_value() == ""

    act(op="profile", id=dot, name="Dot", job="Ищет новости", look=0)
    open_tab(panel, "talk")
    key("talk-input").fill("@Dot отчёт")
    panel.get_by_text("Несколько совпадений", exact=False).wait_for()
    assert key("talk-send").is_disabled()
    choices = panel.locator(".shtab-talk-people button").all_text_contents()
    assert len(choices) == len(set(choices)) == 2, choices
    assert not errors, errors
    print("Прошло: поле задач, разделы справа, подключение и письмо")


browser_smoke.check = check
if __name__ == "__main__":
    browser_smoke.run()
