"""Предел запросов в минуту: поля подключения, ожидание с отсчётом и выбор вместо долгого ожидания в чате и в «Команде»."""
import modes_fixture


def check(w):
    page, agents = w.page, w.agents
    pane = page.locator("[data-pane='connections']")
    limits = pane.locator(".cx-pace")

    # Карточка подключения. Для Modular предел подсказан, второй ключ той же организации считается вместе с первым.
    page.evaluate("openSettings('connections')")
    pane.get_by_role("button", name="Настроить", exact=True).first.click()
    limits.locator("summary").click()
    limits.get_by_label("Запросов в минуту").fill("60")
    w.shot("fields")
    pane.get_by_role("button", name="Сохранить профиль").click()
    pane.get_by_text("До 60 запросов в минуту").wait_for()
    second = page.evaluate("""async base=>{const id=await settingInvoke('chat_save',{connection:{id:null,name:'DeepSeek 2',alias:'deep2',base_url:base,
        models:['deep-chat'],key:null,remove_key:false}});await loadAcpProfiles();await openSettingsSection('connections');return id}""", agents.url)
    pane.locator(".cx-saved", has_text="@deep2").get_by_role("button", name="Настроить", exact=True).click()
    limits.locator("summary").click()
    limits.get_by_label("Чей это лимит").select_option(label="Общий с «DeepSeek»")
    assert limits.get_by_label("Запросов в минуту").get_attribute("placeholder") == "60, как у общего"
    pane.get_by_role("button", name="Сохранить профиль").click()
    pane.get_by_text("До 60 запросов в минуту, общий лимит с «DeepSeek»").wait_for()
    pane.get_by_role("button", name="Добавить", exact=True).click()
    pane.get_by_label("Базовый URL").fill("https://api.modular.com/v1")
    pane.get_by_label("Формат API").select_option("openai")
    limits.locator("summary").click()
    limits.get_by_role("button", name="Подставить").click()
    assert [limits.get_by_label(name).input_value() for name in ("Запросов в минуту", "Токенов в минуту")] == ["60", "600000"]
    w.shot("modular")
    page.keyboard.press("Escape")
    page.evaluate("document.querySelector('#settings-dialog')?.close()")
    print("PASS limits of a connection, shared limit, Modular hint", flush=True)

    # Чат: сервис отказывает без объяснения. Агент ждёт, после второго отказа можно не ждать.
    agents.refuse()
    room, _ = w.chat("shop", **{w.api: "edits"})
    page.evaluate("([id,agent])=>changeComposerTarget(agent,id)", [room, w.api])
    w.send("Сделай корзину")
    w.wait("/^Ждёт лимит, \\d+ с$/.test(document.querySelector('#turn-activity .turn-phase')?.textContent||'')")
    offer = page.locator(".pace-offer")
    offer.get_by_text("Сервис снова отказал").wait_for(timeout=20000)
    w.shot("offer")
    offer.get_by_role("button", name="Другая модель").click()
    assert offer.locator("[data-key=model]").input_value() == "deep-reasoner"
    offer.get_by_role("button", name="Отмена").click()
    offer.get_by_role("button", name="Другое подключение").click()
    assert "DeepSeek 2" not in offer.locator("[data-key=agent] option:checked").inner_text(), "общий лимит: там ждали бы так же"
    offer.locator("[data-key=agent]").select_option(label="Claude")
    w.shot("swap")
    offer.get_by_role("button", name="Продолжить так").click()
    w.wait("id=>rooms.get(id).default_target==='claude'&&!rooms.get(id).busy.length", room)
    page.locator("#feed").get_by_text("Добавил функцию total").wait_for()
    assert not offer.count() and [ask for ask in agents.asked() if ask["who"] == "claude" and "DeepSeek упёрся в лимит" in ask["prompt"]], agents.asked()
    print("PASS countdown, offer after the second refusal, chat moves on", flush=True)

    # «Команда»: общий лимит виден до запуска, ждущего исполнителя меняют на карточке.
    agents.refuse(False)
    w.chat("team", **{w.api: "edits", second: "edits"})
    w.mode("team")
    w.role("0", "DeepSeek 2")
    page.locator('#mode-setup .mode-card[data-key="1"]').click()
    page.locator("#composer-role-panel .mode-agent").filter(has_text="DeepSeek").filter(has_not_text="2").click()
    page.keyboard.press("Escape")
    w.shot("shared")
    w.allow("60 запросов в минуту", "Запускать по очереди")
    assert page.locator("#mode-setup [data-key=order]").input_value() == "turn"
    w.send("Сделай корзину: сумма и скидка")
    w.title("План готов, проверьте задания")
    agents.refuse()
    w.press("Начать работу")
    w.wait("[...document.querySelectorAll('#mode-run .mode-card small')].some(text=>/^Ждёт лимит, /.test(text.textContent))")
    assert w.cards()[1:3] == ["DeepSeek 2 now", "DeepSeek wait"], w.cards()
    stuck = page.locator("#mode-run .mode-trouble")
    stuck.get_by_text("Сервис снова отказал").wait_for(timeout=20000)
    w.shot("team")
    stuck.get_by_role("button", name="Другое подключение").click()
    stuck.locator("[data-key=agent]").select_option(label="Codex")
    stuck.get_by_role("button", name="Запустить с этой моделью").click()
    # Команда при этом не останавливается, хотя работал только он.
    w.wait("[...document.querySelectorAll('#mode-run .mode-card')][1].textContent.includes('Codex')")
    agents.refuse(False)
    card = w.result(seconds=60)
    assert card.get_attribute("data-state") == "ok", card.inner_text()
    w.shot("done")
    print("PASS shared limit warning, one by one, waiting worker replaced", flush=True)


if __name__ == "__main__":
    modes_fixture.run(check)
