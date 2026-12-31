"""Путь новичка: установка и вход из мастера, первая задача в один клик, ошибки с кнопками. Без сети, WinGet и настоящих аккаунтов."""
import os
from pathlib import Path

import browser_smoke
from claude_fixture import INPUT

# Что ответить, решает файл mode рядом с программой. Файл in означает, что вход выполнен.
CLAUDE = r'''
use std::{env,fs,io::Write};
fn main(){
    let args=env::args().skip(1).collect::<Vec<_>>();
    let home=env::current_exe().unwrap().parent().unwrap().to_path_buf();
    if args.iter().any(|a|a=="--version") {println!("2.1.356 (Claude Code)");return;}
    if args.first().map(String::as_str)==Some("auth") {
        match args[1].as_str() {
            "login"=>{fs::write(home.join("in"),"").unwrap();writeln!(fs::OpenOptions::new().create(true).append(true).open(home.join("logins")).unwrap(),"1").unwrap();}
            _=>println!("{{\"loggedIn\":{}}}",home.join("in").exists()),
        }
        return;
    }
    if args.iter().any(|a|a=="haiku") || !args.iter().any(|a|a=="-p") {return;}
    for ask in asks() {
        let Ask::Turn(text)=ask else {continue};
        writeln!(fs::OpenOptions::new().create(true).append(true).open(home.join("turns.log")).unwrap(),"{:?}",(args.clone(),text)).unwrap();
        println!("{}",r#"{"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"}"#);
        let error=match fs::read_to_string(home.join("mode")).unwrap_or_default().as_str() {
            "auth"=>"API Error: 401 OAuth token has expired. Please run /login",
            "limit"=>"You've hit your limit · resets 3pm",
            "offline"=>"API Error: Connection error.",
            "strange"=>"Непонятный сбой провайдера",
            _=>"",
        };
        if error.is_empty() {
            println!("{}",r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Это небольшой проект."}],"usage":{"input_tokens":1000}}}"#);
            println!("{}",r#"{"type":"result","is_error":false}"#);
        } else {
            println!("{{\"type\":\"result\",\"is_error\":true,\"result\":\"{error}\"}}");
            std::process::exit(1);
        }
    }
}
''' + INPUT


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    shots = Path("target/window-tests")
    shots.mkdir(parents=True, exist_ok=True)
    home = folder.parent
    program, away = home / "claude.exe", home / "claude-away.exe"

    def wait(expr, arg=None):
        for _ in range(200):
            if page.evaluate(expr, arg):
                return
            page.wait_for_timeout(50)
        raise AssertionError((expr, errors, page.locator("#inline-error").inner_text(), page.locator("#feed").inner_text()[-600:]))

    def shot(name):
        page.wait_for_timeout(200)
        page.screenshot(path=str(shots / f"newcomer-{name}.png"), animations="disabled")

    def mode(name):
        (home / "mode").write_text(name, "utf-8")

    def setup_tool(key):
        """Имитация WinGet: Claude Code появляется на месте, для Codex нет сети."""
        if key == "codex":
            return "WinGet 0x8A150008: нет связи с сервером загрузки."
        away.rename(program)
        return ""

    page.expose_function("fakeWinget", setup_tool)
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected && providerInfo.get('claude')?.enabled")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("chooseDesign('clay')")
    page.evaluate("""()=>{const native=settingInvoke;settingInvoke=async(name,args)=>{
      if(name==='setup_tool'){const problem=await fakeWinget(args.key);if(problem)throw problem;return;}
      if(name==='setup_essentials')return {winget:true,items:['webview2','git','node','python','uv'].map(key=>({key,state:'ready',version:'30.0.1',minimum:''}))};
      if(name==='setup_updates')return {};
      return native(name,args);};}""")
    # Каждый ход запускает программу заново: так видно, что её убрали и вернули.
    page.evaluate("saveCoreSettings({provider_options:{claude_keep_open:false}})")

    # Мастер: программа есть, входа нет. Вход и установка идут прямо отсюда.
    page.evaluate("openSetupWizard('agents',{only:true})")
    wizard = page.locator("#setup-wizard")
    row = lambda agent: wizard.locator(f"[data-agent={agent}]")
    row("claude").get_by_text("Нужен вход").wait_for()
    row("codex").get_by_text("Не установлен").wait_for()
    shot("wizard")
    row("codex").get_by_role("button", name="Установить").click()
    row("codex").get_by_text("нет связи с сервером").wait_for()
    row("claude").get_by_role("button", name="Войти").click()
    row("claude").get_by_text("2.1.356").wait_for()
    assert (home / "logins").read_text().count("1") == 1
    assert "Одного агента достаточно" in wizard.inner_text() and "Готово 1 из 2" in wizard.inner_text()
    shot("wizard-ready")
    wizard.locator(".setup-footer .send").click()
    wizard.wait_for(state="detached")
    print("PASS wizard signs in and reports a failed install", flush=True)

    # Первая задача в один клик, без права менять файлы.
    page.evaluate("folder=>{newChatWorkspace=folder;homeTarget='all';renderControls()}", str(folder))
    starters = page.locator("#starters")
    starters.wait_for()
    shot("home")
    for width in (640, 390):
        page.set_viewport_size({"width": width, "height": 760})
        page.wait_for_timeout(150)
        assert starters.evaluate("e=>e.scrollWidth<=e.clientWidth+1"), width
    page.set_viewport_size({"width": 1280, "height": 800})
    draft = page.locator("#draft")
    draft.fill("свой текст")
    assert starters.is_hidden()
    draft.fill("")
    starters.get_by_role("button", name="Расскажи, что в этой папке").click()
    feed = page.locator("#feed")
    feed.get_by_text("Это небольшой проект.").wait_for()
    wait("!rooms.get(activeId).busy.length")
    assert starters.is_hidden()
    first = (home / "turns.log").read_text("utf-8").splitlines()[0]
    assert "Edit,Write,NotebookEdit" in first and "Расскажи простыми словами" in first, first
    assert page.evaluate("[rooms.get(activeId).default_target,rooms.get(activeId).workspace]") == ["claude", page.evaluate("defaultWorkspace")]
    # Обычное сообщение после неё снова работает с выбранным доступом.
    page.evaluate("persistAgent(activeId,'claude',{...rooms.get(activeId).agents.claude,permission:'edits'})")
    draft.fill("Теперь обычная задача")
    draft.press("Enter")
    wait("[...messagesFor(activeId).values()].filter(m=>m.author==='claude'&&m.kind==='chat').length===2&&!rooms.get(activeId).busy.length")
    assert "Edit,Write,NotebookEdit" not in (home / "turns.log").read_text("utf-8").splitlines()[1]
    print("PASS first task in one click", flush=True)

    replies = lambda: page.evaluate("[...messagesFor(activeId).values()].filter(m=>m.author==='claude'&&m.kind==='chat').length")
    actions = feed.locator(".issue-actions")

    def fails(kind, title):
        mode(kind)
        draft.fill(f"Проверка {kind}")
        draft.press("Enter")
        card = feed.locator(".message.error").last
        card.get_by_text(title).wait_for()
        wait("!rooms.get(activeId).busy.length")
        assert actions.count() == 1, "кнопки только у последней ошибки"
        return card

    def recovers(count):
        wait("n=>[...messagesFor(activeId).values()].filter(m=>m.author==='claude'&&m.kind==='chat').length===n&&!rooms.get(activeId).busy.length", count)
        assert actions.count() == 0, "после ответа кнопки не нужны"

    card = fails("offline", "Нет связи с сервисом")
    shot("offline")
    mode("")
    card.get_by_role("button", name="Повторить").click()
    recovers(3)
    card = fails("strange", "Непонятный сбой провайдера")
    mode("")
    card.get_by_role("button", name="Повторить").click()
    recovers(4)
    print("PASS retry", flush=True)

    # Вход закончился: спрашивать о смене аккаунта не нужно, запрос повторится сам.
    (home / "in").unlink()
    card = fails("auth", "Нужен вход")
    shot("auth")
    mode("")
    card.get_by_role("button", name="Войти").click()
    recovers(5)
    assert (home / "logins").read_text().count("1") == 2
    # Вход есть, но провайдер его не принял: смена системного аккаунта требует согласия.
    card = fails("auth", "Нужен вход")
    mode("")
    card.get_by_role("button", name="Войти").click()
    dialog = page.locator("dialog[open]", has_text="Сменить основной вход Claude Code?")
    dialog.wait_for()
    dialog.get_by_role("button", name="Продолжить").click()
    recovers(6)
    print("PASS sign in from the chat", flush=True)

    # Программы нет: установка, а затем повтор.
    program.rename(away)
    card = fails("", "Claude Code не найден")
    shot("missing")
    card.get_by_role("button", name="Установить Claude Code").click()
    recovers(7)
    print("PASS install from the chat", flush=True)

    # Лимит: можно передать задачу другому агенту. Перезагрузка окна кнопки не теряет.
    card = fails("limit", "Лимит исчерпан")
    assert card.get_by_role("button", name="Продолжить с Codex").is_visible()
    shot("limit")
    page.reload()
    wait("typeof connected !== 'undefined' && connected && document.querySelector('.issue-actions')")
    assert actions.count() == 1
    card = feed.locator(".message.error").last
    card.get_by_role("button", name="Продолжить с Codex").click()
    wait("[...messagesFor(activeId).values()].some(m=>m.author==='user'&&m.text.startsWith('@codex продолжи задачу'))")
    feed.get_by_text("Codex не найден").wait_for()
    assert replies() == 7
    # Чат перешёл к Codex целиком: имя сверху, модель внизу и получатель одни, сообщение без «@» тоже для него.
    assert page.evaluate("[rooms.get(activeId).default_target,composerAgent,document.querySelector('input[name=target]:checked').value,rooms.get(activeId).moved_from]") == ["codex", "codex", "codex", "claude"]
    page.evaluate("()=>{draft.value='кодекс продолжай';draft.dispatchEvent(new Event('input',{bubbles:true}));composer.requestSubmit()}")
    wait("[...messagesFor(activeId).values()].filter(m=>m.author==='codex'&&m.kind==='error').length===2")
    assert replies() == 7, "Claude не отвечает"
    # Лимит Claude снова есть: чат сам не прыгает, а предлагает вернуть.
    offer = page.locator(".return-offer")
    assert offer.count() == 0
    page.evaluate("()=>{mergeQuotas({claude:{windows:[{id:'5h',used_percent:12,resets_at:Date.now()/1000+9000}],updated_at:new Date(Date.now()+60000).toISOString()}});renderControls()}")
    assert offer.count() == 0, "проценты обещают остаток, но провайдер только что отказал"
    page.evaluate("()=>{cliAccounts.refused=()=>false;renderControls()}")
    offer.get_by_text("Лимит Claude обновился.").wait_for()
    shot("return")
    offer.get_by_role("button", name="Вернуть Claude").click()
    wait("rooms.get(activeId).default_target==='claude'&&composerAgent==='claude'")
    assert offer.count() == 0
    page.evaluate("()=>changeComposerTarget('codex')")
    print("PASS limit and handoff", flush=True)

    # Песочница Codex не запустилась: причина понятна, а другой вид включает сам человек.
    page.evaluate("""()=>{const id=activeId,seq=historyPages.get(id).latest+1;
      applyEvent({type:'message',room_id:id,message:{seq,author:'codex',kind:'error',ts:new Date().toISOString(),text:'Песочница Codex не запустилась, поэтому его команды не выполняются.',issue:{id:'sandbox'}}});}""")
    card = feed.locator(".message.error").last
    card.get_by_text("Песочница Codex не запустилась", exact=True).wait_for()
    shot("sandbox")
    card.get_by_role("button", name="Включить обычную").click()
    # Подставное сообщение заняло номер в окне, поэтому настоящее ищем на сервере.
    wait("request(roomPath(activeId,'/messages')).then(rows=>rows.some(m=>m.author==='user'&&m.text.startsWith('@codex песочница теперь запускается')))")
    assert page.evaluate("request('/api/settings').then(c=>c.provider_options.codex_plain_sandbox)") is True
    print("PASS plain sandbox by consent", flush=True)
    assert not errors, errors


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLAUDE, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
