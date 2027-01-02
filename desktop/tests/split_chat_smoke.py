"""Two real rooms in a disposable Windows profile with a loopback model."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import threading

import browser_smoke


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        model = body["model"]
        calls[model] = body["messages"][-1]["content"]
        if len(calls) == 2:
            both_started.set()
        release.wait(25)
        text = f"Ответ {model}\n\n" + "\n\n".join(f"Строка {i}" for i in range(35))
        data = json.dumps({"choices": [{"message": {"content": text}}]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def check(page, folder, _url):
    def wait(expression):
        for _ in range(120):
            if page.evaluate(expression):
                return
            page.wait_for_timeout(100)
        raise AssertionError((expression, errors))

    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.set_default_timeout(12000)
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    ids = page.evaluate("""async ([folder, base_url]) => {
        const profile = await settingInvoke('chat_save', {connection: {
          id:null, name:'Local', alias:'local', base_url, models:['Alpha','Beta'], key:null, remove_key:false
        }});
        await loadAcpProfiles();
        const left = await createQuickChat(folder);
        await changeComposerTarget(profile);
        return {left, profile};
    }""", [str(folder), f"http://127.0.0.1:{server.server_port}/v1"])
    browser_smoke.project_menu(page, "split")
    wait("splitChat.id && !splitChat.pending")
    ids["right"] = page.locator("#split-room").input_value()
    assert ids["left"] != ids["right"]
    page.locator("#split-target").select_option(ids["profile"])
    wait("!savingTarget.size")
    left, right = page.locator("#draft"), page.locator("#split-draft")
    left.fill("Задача слева")
    right.fill("Задача справа")
    # У второго чата та же панель модели, что и у первого: она открывается у его кнопки и меняет только его.
    model, panel = page.locator("#split-model"), page.locator("#composer-model-panel")
    model.click()
    panel.wait_for()
    assert page.locator("#split-form #composer-model-panel").count() == 1 and panel.locator(".picker-agents").is_visible()
    assert page.locator("#handoff").is_visible()
    page.locator("#reasoning-slider:enabled").wait_for()  # уровни есть в любом режиме
    assert model.locator(".model-level").inner_text() == "Авто"
    assert page.locator("#tune-model").is_visible(), "остальная настройка модели — в карточке подключения"
    panel.locator('.model-option[data-model="Beta"]').click()
    wait("!agentWritePending")
    page.keyboard.press("Escape")
    panel.wait_for(state="hidden")
    assert model.locator("strong").inner_text() == "Beta"
    assert "Alpha" in page.locator("#model-current").inner_text()
    page.locator("#model-toggle").click()
    panel.wait_for()
    assert page.locator("#composer #composer-model-panel").count() == 1 and panel.locator(".picker-agents").is_visible() and page.locator("#handoff").is_visible()
    assert page.locator("#reasoning-slider").get_attribute("aria-valuetext") == "Авто"
    panel.screenshot(path="target/split-model-picker.png", animations="disabled")
    page.keyboard.press("Escape")
    panel.wait_for(state="hidden")
    page.locator("#split-permission").select_option("read")
    wait("!splitChat.writing.size")
    assert page.locator("#split-permission").input_value() == "read"
    assert page.locator("#permission-current").inner_text() == "Только текст"
    # Уровень рассуждения у каждого чата свой.
    page.evaluate("([id,agent])=>persistAgent(id,agent,{...rooms.get(id).agents[agent],permission:'full',enable_files:true})", [ids["right"], ids["profile"]])
    model.click()
    page.locator("#reasoning-slider").focus()
    page.keyboard.press("End")
    wait("!agentWritePending && $('reasoning-current').textContent==='Высокое'")
    page.keyboard.press("Escape")
    assert model.locator(".model-level").inner_text() == "Высокое"
    assert page.evaluate("([left,right,agent])=>[left,right].map(id=>rooms.get(id).agents[agent]?.effort||'')", [ids["left"], ids["right"], ids["profile"]]) == ["", "high"]
    page.locator("#split-permission").select_option("text")
    wait("!splitChat.writing.size")
    page.locator("#split-attach").click()
    with page.expect_file_chooser() as picker:
        page.locator("#composer-tools-panel #attach-files").click()
    picker.value.set_files(
        {"name": "right.txt", "mimeType": "text/plain", "buffer": b"right"})
    page.evaluate("""() => appendDraftItems(activeId, [new File(['left'], 'left.txt')])""")
    page.locator("#split-close").click()
    browser_smoke.project_menu(page, "split")
    wait("!splitChat.pending")
    assert left.input_value() == "Задача слева" and right.input_value() == "Задача справа"
    assert page.locator("#split-files .file-name").all_text_contents() == ["right.txt"]
    assert page.locator("#draft-files .file-name").all_text_contents() == ["left.txt"]
    page.screenshot(path="target/split-chat-empty.png")
    print("PASS separate permissions, models, drafts and files", flush=True)
    page.locator("#send").click()
    page.locator("#split-send").click()
    assert both_started.wait(10), (calls, page.locator("#split-error").text_content())
    assert "Задача слева" in calls["Alpha"] and "Задача справа" not in calls["Alpha"]
    assert "Задача справа" in calls["Beta"] and "Задача слева" not in calls["Beta"]
    # Локальная модель отвечает целиком. Чередуем фрагменты двух подписок до её ответа.
    page.evaluate("""({left,right,profile}) => {
      for (const [room_id, text, append] of [[left,'Поток A',false], [right,'Поток B',false], [left,'2',true]])
        receivePreview({type:'preview', room_id, generation:previewRooms.get(room_id), agent:profile, text, append});
    }""", ids)
    left.focus()
    right.focus()
    page.locator("#split-live").get_by_text("Поток B", exact=True).wait_for()
    page.locator("#live-drafts").get_by_text("Поток A2", exact=True).wait_for()
    assert page.locator("#live-drafts .markdown").inner_text().strip() == "Поток A2"
    release.set()
    page.locator("#split-feed").get_by_text("Ответ Beta", exact=True).wait_for()
    page.locator("#feed").get_by_text("Ответ Alpha", exact=True).wait_for()
    assert "Ответ Beta" not in page.locator("#feed").inner_text()
    assert "Ответ Alpha" not in page.locator("#split-feed").inner_text()
    wait("!$('split-live').childElementCount && !$('live-drafts').childElementCount")
    wait("$('split-stop').hidden && $('stop').hidden")
    assert page.locator("#split-feed .file-name").all_text_contents() == ["right.txt"]
    assert page.locator("#feed .file-name").all_text_contents() == ["left.txt"]
    page.locator("#split-feed .attachment-open").click()
    page.locator("pre.viewer-text").wait_for()
    assert page.locator("pre.viewer-text").inner_text() == "right"
    assert page.evaluate("activeId") == ids["left"]
    assert page.evaluate("splitChat.id") == ids["right"]
    page.evaluate("() => { $('split-scroll').scrollTop = 0; feedScroll.scrollTop = feedScroll.scrollHeight; }")
    right.fill("Проверь результат")
    left.focus()
    assert page.evaluate("$('split-scroll').scrollTop === 0 && feedScroll.scrollTop > 0")
    page.screenshot(path="target/split-chat.png")
    page.set_viewport_size({"width": 860, "height": 900})
    wait("$('inspector').getBoundingClientRect().left >= innerWidth - 1 || !$('inspector').offsetWidth")
    wait("$('split-chat').getBoundingClientRect().top >= document.querySelector('main').getBoundingClientRect().bottom - 1")
    assert page.evaluate("""() => ['feed-scroll','split-scroll'].every(id => $(id).clientHeight > 90)
        && $('chat-panes').scrollWidth <= $('chat-panes').clientWidth + 1""")
    page.screenshot(path="target/split-chat-narrow.png")
    # Orbit uses the sidebar as a temporary drawer without overwriting the user's preference.
    page.evaluate("chooseDesign('orbit')")
    wait("$('sidebar').inert && $('chat-panes').classList.contains('stacked')")
    assert page.evaluate("$('chat-panes').getBoundingClientRect().width >= 850")
    pref = page.evaluate("localStorage.getItem(layoutKey('sidebar'))")
    right.focus()
    right.evaluate("e => e.setSelectionRange(2, 5)")
    page.locator("#navigation-toggle").click()
    wait("!$('sidebar').inert")
    page.keyboard.press("Escape")
    wait("$('sidebar').inert && document.activeElement === $('split-draft')")
    assert right.evaluate("e => [e.selectionStart, e.selectionEnd]") == [2, 5]
    for room_id, draft_id in [(ids["left"], "draft"), (ids["right"], "split-draft")]:
        page.locator("#navigation-toggle").click()
        page.locator(f'#room-list button[data-room="{room_id}"]').first.click()
        wait(f"$('sidebar').inert && document.activeElement === $('{draft_id}')")
    assert right.input_value() == "Проверь результат"
    assert page.evaluate("""() => {
        const rect = id => $(id).getBoundingClientRect(), visible = el => el.getClientRects().length;
        const a = rect('split-target'), b = rect('split-draft'), c = rect('split-model'), d = rect('split-permission');
        const label = id => $(id).closest('label').querySelector('.routing-caption');
        return [label('split-target'), label('split-model')].every(visible)
          && a.y < b.y && c.y >= b.bottom - 1 && c.x < d.x && d.right <= rect('split-form').right;
    }""")
    page.screenshot(path="target/orbit-split-audit-860.png", animations="disabled")
    page.locator("#split-close").click()
    wait("!$('sidebar').inert && document.activeElement === $('draft')")
    assert page.evaluate("localStorage.getItem(layoutKey('sidebar'))") == pref
    browser_smoke.project_menu(page, "split")
    wait("!splitChat.pending && $('sidebar').inert && document.activeElement === $('split-draft')")
    assert right.input_value() == "Проверь результат"
    page.evaluate("chooseDesign('classic')")
    print("PASS Orbit split 860px: temporary chat drawer, ordered controls, draft selection/focus, restored sidebar", flush=True)
    page.evaluate("""() => {
        window.actualProfiles = acpProfiles;
        acpProfiles = Array.from({length: 24}, (_, i) =>
          ({enabled: true, alias: 'test' + i, name: 'Профиль ' + i}));
    }""")
    left.fill("@test")
    page.locator("#mention-list").wait_for()
    left.press("ArrowUp")
    assert page.evaluate("""() => {
        const bounds = $('mention-list').getBoundingClientRect();
        const option = $('mention-option-23').getBoundingClientRect();
        return bounds.top >= document.querySelector('main').getBoundingClientRect().top
            && option.bottom <= bounds.bottom && option.top >= bounds.top;
    }"""), "Selected mention must be visible in the upper pane"
    left.press("Escape")
    left.fill("")
    page.evaluate("() => { acpProfiles = window.actualProfiles; }")
    print("PASS stacked chats and keyboard navigation through 24 mentions", flush=True)
    page.set_viewport_size({"width": 1440, "height": 900})
    wait("Math.abs($('split-chat').getBoundingClientRect().top - document.querySelector('main').getBoundingClientRect().top) < 1")
    page.locator("#split-close").click()
    page.locator(f'.room-button[data-room="{ids["right"]}"]').click(button="right")
    page.get_by_role("menuitem", name="Открыть рядом").click()
    wait("!splitChat.pending && splitChat.id !== null")
    assert right.input_value() == "Проверь результат"
    assert "Ответ Beta" in page.locator("#split-feed").inner_text()
    # A slow history response from a closed pane must not replace the same room in the main view.
    for suffix in ("-3", "-4"):
        page.locator("#pane-add").click()
        page.locator("#split-chat"+suffix).wait_for()
        page.locator("#split-draft"+suffix).fill("Черновик "+suffix)
    wait("chatPanes.every(p => p.id && !p.pending)")
    assert page.evaluate("""() => {
        const areas=[...document.querySelectorAll('#chat-panes > .conversation')].map(e=>e.getBoundingClientRect());
        return new Set([activeId,...chatPanes.map(p=>p.id)]).size===4 &&
          new Set(areas.map(r=>[r.x,r.y].join(','))).size===4 &&
          areas.every(r=>r.height>180 && r.width>240);
    }""")
    page.locator("#split-chat-4 .pane-max").click()
    assert page.locator("#split-chat-4").is_visible() and not left.is_visible()
    page.locator("#split-chat-4 .pane-max").click()
    before = page.locator("main").bounding_box()
    page.locator("main .pane-grip").drag_to(page.locator("#split-chat-4 .conversation-header"))
    assert page.locator("main").bounding_box()["x"] > before["x"]
    page.locator("main .pane-grip").drag_to(page.locator("#split-chat-4 .conversation-header"))
    assert page.locator("main").bounding_box()["x"] == before["x"]
    page.locator("#pane-resize").press("ArrowLeft")
    assert page.locator("#pane-resize").get_attribute("aria-valuenow") == "45"
    page.screenshot(path="target/four-chats.png", animations="disabled")
    page.locator("#split-close-4").click()
    page.locator("#split-close-3").click()
    assert right.input_value() == "Проверь результат"
    # После заполнения двух страниц лента пересобирается один раз за весь поток.
    assert page.evaluate("""() => {
        const pane = splitChat, id = pane.id, latest = historyPages.get(id).latest;
        const render = pane.renderHistory;
        let count = 0;
        pane.renderHistory = function(bottom) { count++; render.call(this, bottom); };
        const collapsed = settingsPreferences.collapseCodex;
        settingsPreferences.collapseCodex = false;
        pane.toEnd();
        for (let i=1; i<=300; i++) pane.receive({
            seq:latest+i, ts:new Date().toISOString(), kind:'activity', author:'codex', text:'Read: file'+i
        });
        settingsPreferences.collapseCodex = collapsed;
        delete pane.renderHistory;
        return count===1 && history.get(id).size<=240 && history.get(id).has(latest+300);
    }""")
    wait("""splitChat.scroll.scrollTop > 0 &&
        Math.abs(splitChat.scroll.scrollHeight-splitChat.scroll.scrollTop-splitChat.scroll.clientHeight)<=1""")
    page.evaluate("splitChat.scroll.scrollTop=0")
    wait("!splitChat.follow.end")
    page.evaluate("""() => {
        const id = splitChat.id;
        splitChat.receive({seq:historyPages.get(id).latest+1, ts:new Date().toISOString(),
            kind:'activity', author:'codex', text:'Read: next'});
        updatePreview(id, 'codex', 'Ещё работаю');
    }""")
    wait("$('split-live').textContent.includes('Ещё работаю')")
    assert page.evaluate("splitChat.scroll.scrollTop===0 && streams.has(splitChat.id)")
    page.evaluate("""() => {
        const original = request;
        const late = Promise.withResolvers();
        request = () => late.promise;
        const pending = splitChat.load();
        request = original;
        window.finishHistory = () => {
            late.resolve({rows: [], latest: 0, next: null});
            return pending;
        };
    }""")
    page.locator("#split-close").click()
    assert page.evaluate("id => !history.has(id) && !historyPages.has(id) && !streams.has(id) && !previewRooms.has(id)", ids["right"])
    page.evaluate("id => selectRoom(id)", ids["right"])
    wait("!historyRequest")
    page.evaluate("finishHistory()")
    assert page.evaluate("history.get(activeId).size >= 2")
    assert "Ответ Beta" in page.locator("#feed").inner_text()
    assert left.input_value() == "Проверь результат"
    assert not errors, errors
    print("PASS concurrent replies, interleaved previews, focus, scroll and return to one pane")


if __name__ == "__main__":
    calls = {}
    both_started = threading.Event()
    release = threading.Event()
    with ThreadingHTTPServer(("127.0.0.1", 0), Model) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        browser_smoke.check = check
        try:
            browser_smoke.run()
        finally:
            release.set()
            server.shutdown()
