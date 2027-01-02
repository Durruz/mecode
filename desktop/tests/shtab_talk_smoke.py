"""Общий и личный чаты, два локальных исполнителя, поиск и разделы «Штаба» в настоящем окне."""
import re
from pathlib import Path

import browser_smoke
from accounts_codex_smoke import CLI
from claude_fixture import INPUT
from shtab_smoke import open_tab, wait_for

SHOTS = Path("target/window-tests")

CLAUDE = r'''
fn main() {
    if !std::env::args().any(|a| a == "-p") { return; }
    for ask in asks() {
        let Ask::Turn(text) = ask else { continue };
        assert!(!text.contains("PERSONAL_ONLY"));
        println!("{}", r#"{"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"}"#);
        println!("{}", r#"{"type":"assistant","message":{"content":[{"type":"text","text":"CLAUDE_OK"}]}}"#);
        println!("{}", r#"{"type":"result","is_error":false,"result":"CLAUDE_OK"}"#);
    }
}
''' + INPUT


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
    act(op="profile", id=dot, name="Лиса", job="Ищет новости", look=3)
    act(op="add_task", title="Сводка недели")
    page.evaluate("""() => {
      window.copied = ''; window.sites = []; window.switched = []; window.address = null;
      const original = window.__TAURI__.core.invoke;
      const fake = (name, args) => name === 'phone_status' ? Promise.resolve({url: address || 'https://phone.example.com', agents: !!address})
        : name === 'shtab_oauth' ? (window.oauthRequest=args, request('/api/shtab/action','POST',{op:'rotate',id:args.id,base:args.base,oauth:true}).then(()=>({pin: 'test-only'})))
        : name === 'phone_agents' ? (switched.push(args.on), address = args.on ? 'https://one.example.com' : null, Promise.resolve({})) : original(name, args);
      window.__TAURI__ = {...window.__TAURI__, core: {...window.__TAURI__.core, invoke: fake}};
      Object.defineProperty(navigator, 'clipboard', {configurable: true, value: {writeText: async text => { copied = text; }}});
      mecodeCloud.open = id => sites.push(id);
      mecodeCloud.embed = (id, _name, slot) => { sites.push(id); slot.textContent = 'сайт'; };
      mecodeCloud.unembed = () => {};
    }""")
    page.set_viewport_size({"width": 1440, "height": 900})
    # Ни один чат не открыт: первый вопрос создаёт «Общий чат», и «Штаб» при этом не закрывается.
    page.evaluate("selectRoom(null)")
    page.locator("#nav-shtab").click()
    panel = page.locator("#shtab-panel")
    key = lambda name: panel.locator(f'[data-shtab-key="{name}"]')

    # Один вопрос: над полем видно, кто ответит, ответ приходит в ту же ленту.
    open_tab(panel, "talk")
    key("talk-direct-" + dot).get_by_text("На сайте").wait_for()
    key("talk-input").fill("@codex привет, проверка связи")
    panel.locator(".shtab-talk-next").get_by_text("Ответит Codex").wait_for()
    page.screenshot(path=SHOTS / "shtab-talk-before.png")
    key("talk-input").press("Enter")
    panel.locator(".shtab-talk-row").get_by_text("LOCAL_OK").wait_for()
    panel.locator(".shtab-talk-state--done").get_by_text(re.compile("Codex ответил за")).wait_for()
    talk = shared()["talk"]
    assert [row["author"] for row in talk] == ["user", "codex"] and [t["id"] for t in talk[0]["to"]] == ["codex"], talk
    assert key("talk-input").input_value() == ""

    # Dot без подписки ответить не может. Явное действие копирует текст и открывает сайт.
    key("talk-input").fill("@Лиса найди новости")
    panel.locator(".shtab-talk-next").get_by_text("Лиса пока только лично").wait_for()
    refused = page.evaluate("id => request('/api/shtab/action', 'POST', {op: 'say', text: 'x', to: [id]}).then(() => '', e => String(e.message || e))", dot)
    assert refused and len(shared()["talk"]) == 2, refused
    assert panel.get_by_role("button", name="Отправить", exact=True).is_disabled()
    page.screenshot(path=SHOTS / "shtab-talk-private.png")
    panel.get_by_role("button", name="Скопировать и открыть Лиса", exact=True).click()
    wait_for(page, "id => sites.includes(id)", dot)
    assert page.evaluate("copied") == "@Лиса найди новости"
    page.evaluate("mecodeShtab.show()")
    key("talk-input").wait_for()
    assert key("talk-input").input_value() == "@Лиса найди новости", "набранное не пропадает"
    page.screenshot(path=SHOTS / "shtab-talk.png")

    # Две минуты тишины: предлагаем другого, сами никого не переключаем.
    moved = page.evaluate("""() => {
      const calls = [], old = new Date(Date.now() - 125000).toISOString();
      const talk = shtabTalk.createTalk({action: async c => { calls.push(c); }, error: e => { throw e; }, now: Date.now, nameOf: () => '', changed() {}, openPrivate() {},
        locals: () => [{id: 'claude', name: 'Claude'}, {id: 'codex', name: 'Codex'}]});
      const show = at => talk.update({agents: [], shared: {talk: [{id: 'q', author: 'user', text: 'Вопрос', at, to: [{id: 'claude', state: 'wait', at}]}]}});
      show(new Date().toISOString());
      const early = talk.el.querySelector('[data-shtab-key="talk-move-q"]');
      show(old);
      const late = talk.el.querySelector('[data-shtab-key="talk-move-q"]'), silent = calls.length;
      late.click();
      return {early: Boolean(early), text: late.textContent, silent, calls};
    }""")
    assert moved == {"early": False, "text": "Молчит. Спросить Codex", "silent": 0, "calls": [{"op": "talk_move", "id": "q", "from": "claude", "to": "codex"}]}, moved

    # Адресат пропал в другом окне. Личный текст остаётся у него, кнопка перевода вопроса скрыта.
    closed = page.evaluate("""() => {
      const old = new Date(Date.now() - 125000).toISOString();
      const talk = shtabTalk.createTalk({action: async () => { throw Error('unexpected send'); }, error: e => { throw e; },
        now: Date.now, nameOf: () => '', changed() {}, openPrivate() {}, locals: () => [{id: 'codex', name: 'Codex'}]});
      const direct = {d1: [{id: 'q', author: 'user', text: 'Вопрос', at: old, to: [{id: 'd1', state: 'wait', at: old}]}]};
      const find = id => talk.el.querySelector('[data-shtab-key="talk-' + id + '"]');
      talk.update({agents: [{kind: 'dot', id: 'd1', name: 'Dot', listens: true}], shared: {direct}});
      find('direct-d1').click();
      find('input').value = 'PERSONAL_ONLY';
      find('input').dispatchEvent(new Event('input'));
      const before = !find('send').disabled;
      talk.update({agents: [], shared: {direct}});
      const blocked = find('send').disabled && !find('move-q');
      find('group').click();
      const group = find('input').value;
      find('direct-d1').click();
      return {before, blocked, group, draft: find('input').value};
    }""")
    assert closed == {"before": True, "blocked": True, "group": "", "draft": "PERSONAL_ONLY"}, closed

    # Разделы: каждый открывается и ничего не вылезает за край.
    for tab in ("agents", "tasks", "projects", "events", "day", "plan", "files", "log"):
        key("tab-" + tab).click()
        page.wait_for_timeout(150)
        over = page.evaluate("() => { const s = document.querySelector('#shtab-panel .shtab-section'); return s.scrollWidth - s.clientWidth; }")
        assert panel.locator(f".shtab-section--{tab}").count() == 1 and over <= 0, (tab, over)
        page.screenshot(path=SHOTS / f"shtab-part-{tab}.png")

    # Задача без исполнителя: следующий шаг написан, поручить можно прямо с карточки.
    key("tab-tasks").click()
    panel.locator(".shtab-task-next").get_by_text("Выберите, кому поручить.").wait_for()
    task = shared_task = page.evaluate("async () => (await request('/api/shtab')).tasks[0].id")
    key("assign-" + task).select_option(dot)
    panel.locator(f'.shtab-task[data-task-id="{shared_task}"]').get_by_role("button", name="Оставить в очереди", exact=True).click()
    wait_for(page, "async id => (await request('/api/shtab')).tasks[0].agent_id === id", dot)

    # Проект ведёт в чат, поиск находит агента и открывает его.
    key("search").fill("лиса")
    panel.locator(".shtab-found").get_by_text("Лиса").click()
    panel.locator(".shtab-side").wait_for()
    assert key("search").input_value() == ""
    key("room-back").click()

    # Адрес наружу открывает только нажатие, и его можно закрыть.
    key("view-rooms").click()
    key("view-list").click()
    key("row-" + dot).click()
    key("card-links").click()
    key("address-open").wait_for()
    assert page.evaluate("switched") == []
    key("link-create").click()
    alert = panel.locator(".shtab-card-alert")
    alert.wait_for()
    assert "Сначала откройте адрес" in alert.inner_text()
    assert key("link-create").evaluate("el => el === document.activeElement")
    page.keyboard.press("Escape")
    panel.locator(".shtab-modal").wait_for(state="hidden")
    key("row-" + dot).click()
    key("card-links").click()
    key("address-open").wait_for()
    page.screenshot(path=SHOTS / "shtab-address.png")
    key("address-open").click()
    key("address-close").wait_for()
    assert key("oauth-open").count() == 0
    panel.get_by_role("button", name="Чтение и запись", exact=True).click()
    key("oauth-open").click()
    key("oauth-redirect-" + dot).fill("https://client.example.org/oauth")
    page.screenshot(path=SHOTS / "shtab-oauth.png")
    key("oauth-issue").click()
    key("oauth-copy").click()
    assert page.evaluate("copied === 'test-only'")
    assert page.evaluate("oauthRequest") == {"id": dot, "base": "https://one.example.com", "redirect": "https://client.example.org/oauth"}
    panel.get_by_role("button", name="Скопировать фразу для агента", exact=True).click()
    wait_for(page, "() => copied.includes('message.created')")
    assert page.evaluate("!copied.includes('test-only') && !copied.includes('/shtab/mcp/')")
    key("card-tasks").click()
    key("card-links").click()
    assert key("oauth-copy").count() == 0
    panel.get_by_role("button", name="Отозвать", exact=True).click()
    wait_for(page, "async id => !(await request('/api/shtab')).shared.linked.includes(id)", dot)
    key("address-close").click()
    key("address-open").wait_for()
    assert page.evaluate("switched") == [True, False]
    page.keyboard.press("Escape")

    # Длинная лента. Следуем за ответами, пока не начали читать историю.
    open_tab(panel, "talk")
    feed = panel.locator(".shtab-talk-feed")
    gap = lambda: feed.evaluate("el => el.scrollHeight - el.clientHeight - el.scrollTop")
    def say(number):
        key("talk-input").fill("@codex " + str(number) + " — " + "длинный текст " * 18)
        key("talk-input").press("Enter")
        feed.locator(".shtab-talk-state--done").nth(number - 1).wait_for()
        feed.locator(".shtab-talk-row").nth(2 * number - 1).wait_for()

    for i in range(2, 6):
        say(i)
        assert gap() < 3, (i, gap())
    feed.evaluate("el => el.scrollTop = 90")
    assert gap() > 200
    say(6)
    key("talk-unread").wait_for()
    assert abs(feed.evaluate("el => el.scrollTop") - 90) < 3
    key("talk-unread").click()
    assert gap() < 3
    assert key("talk-send").is_disabled()

    # Черновики, чтение истории и ответы хранятся для каждого диалога отдельно.
    feed.evaluate("el => el.scrollTop = 90")
    key("talk-input").fill("Вопрос команде")
    key("talk-to-all").click()
    panel.locator(".shtab-talk-next").get_by_text("Ответят все: 2").wait_for()
    key("talk-direct-claude").click()
    key("talk-input").fill("Черновик для Claude")
    key("talk-direct-codex").click()
    assert key("talk-input").input_value() == ""
    key("talk-input").fill("@Claude PERSONAL_ONLY")
    key("talk-send").click()
    feed.get_by_text("LOCAL_OK", exact=True).wait_for()
    page.screenshot(path=SHOTS / "shtab-talk-direct.png")
    data = shared()
    assert len(data["talk"]) == 12
    thread = data["direct"]["codex"]
    assert len(thread) == 2 and thread[0]["text"] == "@Claude PERSONAL_ONLY"
    assert thread[1]["author"] == "codex" and thread[1]["re"] == thread[0]["id"]
    key("talk-direct-claude").click()
    assert key("talk-input").input_value() == "Черновик для Claude"
    assert not feed.locator(".shtab-talk-row").count()
    key("talk-group").click()
    assert not feed.get_by_text("PERSONAL_ONLY").count()
    assert abs(feed.evaluate("el => el.scrollTop") - 90) < 3
    assert key("talk-input").input_value() == "Вопрос команде"
    assert key("talk-to-all").get_attribute("aria-pressed") == "true"
    feed.evaluate("el => el.scrollTop = el.scrollHeight")
    key("talk-send").click()
    feed.get_by_text("CLAUDE_OK", exact=True).wait_for()
    feed.get_by_text("LOCAL_OK", exact=True).nth(6).wait_for()
    rows = shared()["talk"]
    request, replies = rows[12], rows[13:]
    assert len(replies) == 2 and {r["author"] for r in replies} == {"codex", "claude"}, replies
    assert all(r["re"] == request["id"] for r in replies)
    assert sorted((t["id"], t["state"]) for t in request["to"]) == [("claude", "done"), ("codex", "done")]
    assert all("PERSONAL_ONLY" not in row["text"] for row in rows)
    page.screenshot(path=SHOTS / "shtab-talk-all.png")

    # История исходного чата не перехватывает нажатия в его заголовке.
    key("tab-projects").click()
    key("project-open-" + shared()["talk_room"]).click()
    panel.locator(".shtab-chat .feed").get_by_text("LOCAL_OK", exact=True).last.wait_for()
    for width, height in ((1440, 900), (1366, 768)):
        page.set_viewport_size({"width": width, "height": height})
        for name in ("side-card", "side-full"):
            key(name).click(trial=True)
            assert key(name).evaluate("""el => {
              const {x,y,width,height} = el.getBoundingClientRect();
              return el.contains(document.elementFromPoint(x + width/2, y + height/2));
            }"""), (width, name)
    key("side-card").click()
    panel.locator(".shtab-modal").wait_for()
    page.keyboard.press("Escape")
    key("room-back").click()
    panel.locator(".shtab-section--projects").wait_for()
    assert not errors, errors
    print("Прошло: общий и личный чаты, ответ каждого, разделы, поиск и адрес для Dot")


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(codex_cli=CLI, claude_fixture=CLAUDE)
