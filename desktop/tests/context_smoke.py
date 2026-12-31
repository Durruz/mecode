"""«Оптимизация контекста»: замер размера запроса до и после настроек, экономия в токенах, длинные инструкции, профили работы."""
import os
from pathlib import Path

import browser_smoke
from claude_fixture import INPUT

# Размер запроса имитация называет сама: с коротким списком навыков он меньше.
CLI = r'''
fn main(){
    let args=std::env::args().skip(1).collect::<Vec<_>>();
    if !args.iter().any(|a|a=="-p") {return;}
    let size=if args.iter().any(|a|a.contains("skillListingBudgetFraction")){24000}else{29000};
    let helper=std::env::var("CLAUDE_CODE_SUBAGENT_MODEL").unwrap_or_default();
    for ask in asks() {
        if !matches!(ask,Ask::Turn(_)) {continue;}
        println!("{}",r#"{"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"}"#);
        println!("{}",r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Помощник: HELPER"}],"usage":{"input_tokens":52000}}}"#.replace("HELPER",&helper));
        println!("{}",r#"{"type":"result","is_error":false,"usage":{"input_tokens":SIZE,"output_tokens":4},"modelUsage":{"claude-haiku-5-5":{"contextWindow":1000000,"inputTokens":SIZE,"outputTokens":4}}}"#.replace("SIZE",&size.to_string()));
    }
}
''' + INPUT


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.set_default_timeout(12000)
    page.emulate_media(reduced_motion="reduce")
    shots = Path("target/window-tests")

    def wait(expression, arg=None):
        for _ in range(150):
            if page.evaluate(expression, arg):
                return
            page.wait_for_timeout(80)
        raise AssertionError((expression, errors, page.locator("#settings-error").inner_text()))

    def send(text):
        count = page.evaluate("[...messagesFor(activeId).values()].filter(m=>m.author==='claude').length")
        page.locator("#draft").fill(text)
        page.locator("#send").click()
        wait("n=>[...messagesFor(activeId).values()].filter(m=>m.author==='claude').length>n&&!rooms.get(activeId).busy.length", count)
        return page.evaluate("[...messagesFor(activeId).values()].filter(m=>m.author==='claude').at(-1).text")

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected && providerInfo.get('claude')?.enabled")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.set_viewport_size({"width": 1360, "height": 860})
    (folder / "CLAUDE.md").write_text("Проверяй тесты перед правкой. " * 700, "utf8")
    page.evaluate("saveCoreSettings({custom_instructions:'Отвечай коротко и по делу. '.repeat(100)})")
    page.evaluate("folder=>createQuickChat(folder)", str(folder))
    page.evaluate("changeComposerTarget('claude')")
    first = send("Привет")
    assert first.strip() == "Помощник:", first
    send("Ещё раз")

    # Из окна контекста сюда ведёт одна ссылка.
    page.locator("#context-toggle").click()
    page.get_by_role("button", name="Настройки расхода").click()
    page.locator(".ctx-saved [role=row]").nth(2).wait_for()
    saved = page.locator(".ctx-saved [role=row]").nth(1).locator("[role=cell]").all_inner_texts()
    saved = [text.replace("\xa0", " ") for text in saved]
    # 2700 символов инструкций во втором сообщении не повторились: у Claude это 1080 токенов.
    assert saved == ["1,1 тыс."] * 3, saved
    assert page.locator(".ctx-saved [role=row]").nth(2).locator("[role=cell]").all_inner_texts() == ["—"] * 3
    rules = page.locator(".bb-card", has_text="Инструкции проекта")
    assert "CLAUDE.md" in rules.inner_text() and "Это много" in rules.inner_text(), rules.inner_text()

    claude = page.locator(".bb-row[data-agent=claude]")
    claude.get_by_role("button", name="Измерить").click()
    claude.get_by_text("сравнивать пока не с чем").wait_for()
    bars = lambda: [text.replace("\xa0", " ") for text in claude.locator(".ctx-bar b").all_inner_texts()]
    assert bars() == ["29 тыс."], bars()
    option = lambda key: page.locator(f"#settings-dialog [data-option={key}]")
    option("claude_short_skills").check()
    claude.get_by_text("С тех пор настройки изменились").wait_for()
    claude.get_by_role("button", name="Измерить снова").click()
    claude.get_by_text("Каждый запрос короче на 17%").wait_for()
    assert bars() == ["29 тыс.", "24 тыс."], bars()
    page.screenshot(path=str(shots / "context.png"))
    print("PASS request size before and after, saved tokens and long instructions", flush=True)

    # Профиль меняет несколько настроек, и страница сразу показывает новые значения.
    page.locator(".ms-preset", has_text="Экономия").click()
    page.get_by_text("Применён профиль «Экономия»").wait_for()
    wait("document.querySelector('[data-option=claude_subagent_model]').value==='haiku'")
    assert page.locator("#codex-prompt-mode").input_value() == "clean" and page.locator("#cp-threshold").input_value() == "65"
    assert option("claude_short_skills").is_checked()
    page.locator(".ms-preset", has_text="Максимум").click()
    wait("document.querySelector('[data-option=claude_subagent_model]').value===''")
    assert not option("claude_short_skills").is_checked() and page.locator("#cp-threshold").input_value() == "95"
    option("claude_subagent_model").select_option("sonnet")
    wait("async()=>(await request('/api/settings')).provider_options.claude_subagent_model==='sonnet'")
    # На странице провайдера осталось своё, песочницы Claude Code в Windows нет.
    page.evaluate("openSettingsSection('claude-code')")
    page.locator("[data-option=claude_keep_open]").wait_for()
    assert not page.locator("[data-option=claude_sandbox]").count() and not page.locator("[data-option=claude_disable_memory]").count()
    page.get_by_role("button", name="Оптимизация контекста").last.click()
    page.locator(".ctx-saved").wait_for()
    page.set_viewport_size({"width": 640, "height": 700})
    page.wait_for_timeout(250)
    assert page.locator("#settings-content").evaluate("el=>el.scrollWidth<=el.clientWidth+1")
    page.keyboard.press("Escape")
    page.set_viewport_size({"width": 1360, "height": 860})
    page.locator("#settings-dialog").wait_for(state="hidden")
    assert send("Кто помогает?") == "Помощник: sonnet"
    assert not errors, errors
    print("PASS profiles, subagent model and provider pages", flush=True)


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
