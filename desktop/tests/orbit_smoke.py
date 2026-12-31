"""Verify Orbit in a disposable WebView2 profile. No external API calls."""
from datetime import datetime, timezone
import json
import browser_smoke

CODEX = r'''
import json, sys
sys.stdin.buffer.read()
reply = "В шапке остались название проекта и переключатель веток. На узком экране поиск открывается по кнопке.\n\n**Проверка**\n\n- Вкладки доступны с клавиатуры.\n- Выбранный проект сохраняется после перезапуска."
print(json.dumps({"type":"item.completed","item":{"type":"agent_message","text":reply}}))
print(json.dumps({"type":"turn.completed","usage":{}}))
'''


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.set_default_timeout(25000)

    def wait(expression, *args):
        # WebView2 can reject the eval used by Playwright's wait_for_function.
        for _ in range(160):
            if page.evaluate(expression, *args):
                return
            page.wait_for_timeout(125)
        raise AssertionError((expression, errors))
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    page.locator("#new-room").click()
    page.locator("#orbit-actions").wait_for()
    page.locator("#orbit-dashboard").wait_for()
    page.locator("#orbit-dashboard summary").click()
    controls = page.locator("#orbit-options")
    entry = dict(ts=datetime.now(timezone.utc).isoformat(), agent="codex", room_id="test",
                 prompt_tokens=0, response_tokens=0, after_compaction=False, exact=True,
                 input_tokens=180000, cache_read_tokens=800000, cache_write_tokens=20000, output_tokens=100000)
    with (folder.parent / "profile" / "tokens.jsonl").open("a", encoding="utf8") as journal:
        journal.write(json.dumps(entry)+"\n")
    for label, value in [("Вход", "2"), ("Выход", "5")]:
        field = controls.get_by_label(label, exact=True)
        field.fill(value)
        field.press("Tab")
    wait("orbitMetrics?.cost === 2.5")
    cached_price = controls.get_by_label("Кэш (чтение)", exact=True)
    cached_price.fill("0.15")
    cached_price.press("Tab")
    wait("orbitMetrics?.cost === 1.02 && document.querySelector('#orbit-usage').textContent.includes('1,02')")
    assert page.evaluate("JSON.parse(localStorage.getItem(orbitWidgetKey)).rates[2]") == 0.15
    page.evaluate("configureOrbitWidgets()")
    assert cached_price.input_value() == "0.15"
    controls.get_by_role("button", name="Агенты ниже").click()
    assert page.locator("#orbit-widgets > div").first.get_attribute("id") == "widget-servers"
    controls.get_by_role("checkbox", name="Серверы", exact=True).uncheck()
    assert page.locator("#widget-servers").is_hidden()
    controls.get_by_role("checkbox", name="Серверы", exact=True).check()
    controls.get_by_role("button", name="Агенты выше").click()
    page.locator("#orbit-dashboard summary").click()
    wait("orbitHealth !== undefined && orbitMetrics !== undefined")
    assert page.evaluate("Array.isArray(orbitHealth) && !!orbitMetrics")
    page.locator("#orbit-profile").select_option("codex")
    assert page.evaluate("homeTarget === 'codex'")
    page.locator("#orbit-profile").select_option("all")
    page.evaluate("async () => { const img = new Image(); img.src='orbit.svg'; await img.decode(); }")
    for mode, color in [("light", "#f6f7fc"), ("dark", "#12151f")]:
        page.evaluate("mode => { settingsPreferences.colorMode = mode; applyColorMode(); }", mode)
        assert page.evaluate("document.documentElement.dataset.mode") == mode
        assert page.evaluate("""mode => getComputedStyle(document.querySelector('main.conversation'),'::after').backgroundImage.includes(mode === 'light' ? 'dawn.png' : 'dusk.png')""", mode)
        assert page.evaluate("getComputedStyle(document.querySelector('.orbit-welcome'),'::before').display === 'none'")
        wait("document.querySelector('.home-ripple').clientWidth > 0 && rippleClock > 0")
        assert page.evaluate("getComputedStyle(document.documentElement).getPropertyValue('--page').trim()") == color
        for zoom in (1, 1.25):
            page.evaluate("z => document.documentElement.style.zoom = z", zoom)
            assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
            page.screenshot(path=f"target/orbit-{mode}-{zoom}.png", animations="disabled")
    page.evaluate("document.documentElement.style.removeProperty('zoom')")
    page.screenshot(path="target/orbit-empty.png", animations="disabled")
    with page.expect_file_chooser() as picker:
        page.locator("#orbit-actions [data-action=attach-files]").click()
    picker.value.set_files([])
    print("PASS first-use actions and packaged illustration", flush=True)

    for name, message in [
        ("Studio", "Проверь адаптивную вёрстку личного кабинета на экранах разной ширины"),
        ("SoundCloud", "Добавь поиск по плейлистам"),
        ("Mecode", "Упрости шапку проекта"),
    ]:
        project = folder / name
        project.mkdir()
        (project / "exec").write_text(CODEX, encoding="utf8")
        room = page.evaluate("folder => createQuickChat(folder)", str(project))
        wait("id => activeId === id", room)
        page.evaluate("changeComposerTarget('codex')")
        page.locator("#draft").fill(message)
        page.locator("#send").click()
        page.locator("#feed .message.codex .markdown").wait_for()
        wait("!rooms.get(activeId).busy.length && !rooms.get(activeId).queued.length")
        if name == "SoundCloud":
            page.locator("#draft").fill("Проверь ещё историю поиска")
    page.screenshot(path="target/orbit-chat.png", animations="disabled")
    page.locator("#new-room").click()
    page.locator("#orbit-recent button").nth(2).wait_for()
    assert page.locator("#orbit-recent .orbit-folder").all_text_contents() == ["Mecode", "SoundCloud", "Studio"]
    assert page.locator("#orbit-recent .orbit-status").inner_text() == "Черновик"
    page.locator("#history-projects").wait_for()
    page.locator("#history-projects").click()
    headings = page.locator("#room-list .history-group-label")
    assert set(headings.all_text_contents()) == {"Mecode", "SoundCloud", "Studio"}
    studio = page.locator("#room-list .room-group-title").filter(has_text="Studio")
    studio.click()
    page.evaluate("renderRooms()")
    assert studio.get_attribute("aria-expanded") == "false"
    studio.click()
    # Обычно в строке одно название, с подробностями под ним видны папка и время.
    assert page.locator("#room-list .history-details").first.is_hidden()
    page.locator("#history-detailed").click()
    assert page.locator("#room-list .history-details").first.is_visible()
    page.screenshot(path="target/orbit-project-groups.png", animations="disabled")
    page.locator("#history-detailed").click()
    page.locator("#history-projects").click()
    for design in ["paper", "studio", "classic", "orbit"]:
        page.evaluate("design => chooseDesign(design)", design)
        assert page.locator("#orbit-recent").is_visible() == (design == "orbit")
        assert page.locator("#resume-chat").is_visible() == (design != "orbit")
        assert page.locator("#orbit-fold").is_visible() == (design == "orbit")
    for width, height in [(1440,900), (1024,720), (760,620), (520,620), (390,640), (1280,800)]:
        page.set_viewport_size({"width":width, "height":height})
        if width == 390:
            row = page.locator("#orbit-recent .orbit-recent-row").first.bounding_box()
            assert row and row["y"] + row["height"] <= height, row
            # Меню «Проект» целиком доступно с клавиатуры и на узком экране.
            menu_trigger = page.locator("#open-project-menu")
            menu_trigger.focus()
            menu_trigger.press("Enter")
            entries = page.locator("#project-menu .pm-item:visible .pm-row")
            wait("document.activeElement.matches('#project-menu .pm-search')")
            page.keyboard.press("ArrowDown")
            assert entries.first.evaluate("e => e === document.activeElement")
            page.keyboard.press("End")
            assert entries.last.evaluate("e => e === document.activeElement")
            page.keyboard.press("ArrowDown")
            assert entries.first.evaluate("e => e === document.activeElement")
            page.keyboard.press("Escape")
            assert not page.locator("#project-menu").is_visible()
        page.screenshot(path=f"target/orbit-{width}.png", animations="disabled")
        assert page.evaluate("""() => {
            const pane = document.querySelector('main.conversation');
            const editor = $('composer').getBoundingClientRect();
            const time = document.querySelector('#orbit-recent .orbit-time').getBoundingClientRect();
            return editor.right - time.right < 16
              && document.documentElement.scrollWidth <= innerWidth && pane.scrollWidth <= pane.clientWidth && editor.left >= 0
              && editor.right <= innerWidth && editor.bottom < innerHeight;
        }"""), (width, height)
    page.locator("[data-quick=stats]").click()
    page.locator(".stats-back").click()
    page.locator("#draft").fill("Текст нового запроса")
    page.locator("#orbit-views [data-view=projects]").click()
    projects = page.locator("#orbit-projects")
    assert projects.locator(".orbit-more").is_visible()
    projects.get_by_role("button", name="Закрепить Studio", exact=True).click()
    assert projects.locator("strong").first.inner_text() == "Studio"
    assert projects.locator(".orbit-pin").first.get_attribute("aria-pressed") == "true"
    page.screenshot(path="target/orbit-projects.png", animations="disabled")
    projects.locator(".orbit-open").first.click()
    assert page.locator("#project-name").inner_text() == "Studio"
    assert page.locator("#draft").input_value() == "Текст нового запроса"
    assert page.evaluate("!activeId && rooms.size === 3 && document.activeElement === draft")
    page.locator("#orbit-fold").click()
    assert not projects.is_visible() and not page.locator("#orbit-actions").is_visible()
    page.locator("#orbit-fold").press("Enter")
    assert projects.is_visible()
    page.locator("#orbit-views [data-view=work]").click()
    wait("orbitLoaded && !orbitLoading")
    assert not page.evaluate("orbitLoadFailed")
    overview = page.evaluate("settingInvoke('tasks_overview')")
    assert len(overview) == 3 and all("setup" in item and "branch" in item for item in overview)
    assert page.locator("#orbit-work .orbit-resume").count() == 1
    page.evaluate("""() => {
        const room = [...rooms.values()].find(room => room.workspace.endsWith('Studio'));
        applyEvent({type:'run_updated', run:{room_id:room.id, status:'interrupted'}});
    }""")
    page.locator("#orbit-work").get_by_text("Studio · Прервано").wait_for()
    page.screenshot(path="target/orbit-work.png", animations="disabled")
    page.locator("#orbit-work .orbit-resume").filter(has_text="SoundCloud").press("Enter")
    wait("activeId && rooms.get(activeId).workspace.endsWith('SoundCloud')")
    assert page.locator("#draft").input_value() == "Проверь ещё историю поиска"
    assert not page.locator(".orbit-welcome").is_visible()
    page.locator("#new-room").click()
    assert page.locator("#draft").input_value() == "Текст нового запроса"
    page.locator("#orbit-views [data-view=projects]").click()
    page.locator("#orbit-fold").click()
    page.reload()
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#new-room").click()
    assert page.locator("#orbit-fold").get_attribute("aria-expanded") == "false"
    page.locator("#orbit-fold").click()
    projects.locator(".orbit-pin[aria-pressed=true]").wait_for()
    assert projects.locator("strong").first.inner_text() == "Studio"
    projects.get_by_role("button", name="Открепить Studio", exact=True).click()
    assert projects.locator(".orbit-pin[aria-pressed=true]").count() == 0
    print("PASS project selection, persisted pins and folding, unfinished work and draft isolation")
    page.evaluate("selectRoom([...rooms.values()].find(r => r.workspace.endsWith('Studio')).id)")
    wait("!historyRequest && !!activeId")
    page.evaluate("openSettings('appearance')")
    page.get_by_label("Шрифт интерфейса", exact=True).select_option("verdana")
    page.get_by_label("Плотность", exact=True).select_option("compact")
    page.get_by_label("Масштаб интерфейса", exact=True).select_option("110")
    assert page.evaluate("document.documentElement.dataset.density === 'compact' && document.documentElement.dataset.uiFont === 'verdana'")
    page.screenshot(path="target/orbit-settings-native.png", animations="disabled")
    page.keyboard.press("Escape")
    project = folder / page.evaluate("workspaceName(rooms.get(activeId).workspace)")
    sample = project / "sample.js"
    sample.write_bytes(b"const first = 1;\r\n")
    page.evaluate("openSettings('files')")
    page.locator("#settings-dialog button").filter(has_text="sample.js").first.click()
    editor = page.locator("#settings-dialog textarea.editor-source")
    assert editor.input_value() == "const first = 1;\n"
    page.get_by_placeholder("Найти", exact=True).fill("first")
    page.get_by_placeholder("Заменить на", exact=True).fill("second")
    page.get_by_role("button", name="Заменить все", exact=True).click()
    editor.press("Control+s")
    page.locator(".editor-status").filter(has_text="Сохранено").wait_for()
    assert sample.read_bytes() == b"const second = 1;\r\n"
    sample.write_bytes(b"const external = 2;\r\n")
    editor.fill("const second = 3;")
    editor.press("Control+s")
    wait("document.querySelector('.editor-status').textContent.includes('изменился')")
    assert sample.read_bytes() == b"const external = 2;\r\n"
    page.get_by_role("button", name="Сравнить с диском", exact=True).click()
    page.locator(".editor-source .syntax-added").wait_for()
    page.screenshot(path="target/orbit-editor-native.png", animations="disabled")
    print("PASS native preferences, editor write, CRLF and conflict protection")
    assert not errors, errors
    print("PASS three recent projects, theme switching, six sizes, keyboard and draft restore")


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(codex_fixture=CODEX)
