"""Поток в двух клиентах, переподключение и быстрый ответ в том же процессе."""
import browser_smoke
from claude_fixture import INPUT

CLI = r'''
use std::{env, thread::sleep, time::Duration};
fn main() {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a| a == "haiku") || !args.iter().any(|a| a == "-p") { return; }
    let home = env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let pause = |name| {
        while !home.join(name).exists() { sleep(Duration::from_millis(20)); }
    };
    let delta = |text: &str| println!(r#"{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"{}"}}}}}}"#, text);
    let mut answered = false;
    for ask in asks() {
        let Ask::Turn(text) = ask else { continue };
        println!("{}", r#"{"type":"system","subtype":"init","session_id":"11111111-1111-4111-8111-111111111111"}"#);
        if text.contains("Второе сообщение") {
            delta(if answered { "Тот же процесс" } else { "Новый процесс" });
            pause("second");
            println!("{}",r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Второй ответ"}]}}"#);
            println!("{}",r#"{"type":"result","is_error":false}"#);
            continue;
        }
        for n in 0..50 {
            delta(&format!("строка {n} 🚀 {} ", "пример ".repeat(20)));
            sleep(Duration::from_millis(45));
        }
        delta("пауза");
        pause("hidden");
        for _ in 0..8 {
            delta(" фрагмент");
            sleep(Duration::from_millis(45));
        }
        delta(" ещё немного");
        pause("online");
        delta(" последняя часть");
        pause("finish");
        println!("{}",r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Готово"}]}}"#);
        println!("{}",r#"{"type":"result","is_error":false}"#);
        answered = true;
    }
}
''' + INPUT


def check_rendering(page):
    # В настоящем WebView проверяем и содержимое, и сохранение выделения и прокрутки.
    page.evaluate(r"""() => {
        const row = document.createElement('article');
        row.className = 'message live-message';
        row.style.cssText = 'position:fixed;top:0;left:0;width:360px;display:block';
        const body = document.createElement('div'), expected = document.createElement('div');
        body.className = 'markdown';
        row.append(body);
        document.body.append(row);
        let text = '';
        const write = chunk => {
            text += chunk;
            renderMarkdown(body, text, true);
            expected.innerHTML = markdown.render(text);
            if (body.innerHTML !== expected.innerHTML) throw Error('Разметка изменилась на фрагменте ' + chunk);
        };
        const selection = getSelection();
        try {
            write('Первый');
            const paragraph = body.querySelector('p');
            write(' ');
            write('абзац');
            if (paragraph !== body.querySelector('p')) throw Error('Абзац создан заново');
            write('\n\n~~~js\nconst x = "' + 'a'.repeat(200) + '";');
            const pre = body.querySelector('pre');
            const first = body.querySelector('p').firstChild;
            selection.setBaseAndExtent(first, 0, first, first.length);
            if (selection.toString() !== 'Первый абзац') throw Error('Не удалось выделить абзац');
            pre.scrollLeft = 100;
            if (!pre.scrollLeft) throw Error('Нет горизонтальной прокрутки');
            const left = pre.scrollLeft;
            for (const chunk of [' // 🚀', '\n\n', '<img onerror=alert(1)>', '\n', 'x += 1;']) write(chunk);
            if (body.querySelector('pre') !== pre || pre.scrollLeft !== left) throw Error('Сбросилась прокрутка кода');
            for (const chunk of ['\n  ', 'x', '\n~', '~~', '\n\nОтвет', ' 🚀', ' **готов**', ' &amp;', ' <b>']) write(chunk);
            if (selection.toString() !== 'Первый абзац') throw Error('Потеряно выделение');
            for (const chunk of ['\n\n    ~~~', '\n    x', '\n\n~~~js\nкод\r', '\nещё', '\n~~~']) write(chunk);
        } finally {
            selection.removeAllRanges();
            row.remove();
        }
    }""")


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))

    def wait(expr):
        for _ in range(250):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(50)
        raise AssertionError((expr, errors))

    # WebView2 может присоединиться к отладчику ещё на стартовой странице.
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("folder=>createQuickChat(folder)", str(folder))
    page.evaluate("changeComposerTarget('claude')")
    wait("!historyRequest && previewRooms.has(activeId)")
    check_rendering(page)
    page.evaluate("""() => {
        window.room = activeId;
        window.record = {normal: 0, compact: 0, full: '', writing: 0, deltas: 0, scans: 0};
        const participants = activeParticipants;
        activeParticipants = (...args) => {
            if (record.deltas) record.scans++;
            return participants(...args);
        };
        const listen = ({data}) => {
            const event = JSON.parse(data);
            if (event.room_id !== window.room) return;
            if (event.type === 'delta') {
                record.normal += new TextEncoder().encode(data).length;
                record.full = event.text;
                record.deltas++;
            }
            if (event.type === 'preview') record.compact += new TextEncoder().encode(data).length;
            if (event.type === 'writing') record.writing++;
        };
        previewSocket.addEventListener('message', listen);
        window.legacy = new WebSocket(previewSocket.url);
        legacy.addEventListener('message', listen);
        return new Promise(resolve => legacy.onopen = () => resolve(true));
    }""")
    page.locator("#draft").fill("Проверь поток")
    page.locator("#draft").press("Enter")
    same = "streams.get(window.room)?.get('claude')===record.full"
    wait("record.full.endsWith('пауза') && " + same)
    wait("""$('live-drafts').textContent.includes('пауза') && feedScroll.scrollHeight > feedScroll.clientHeight + 100
        && Math.abs(feedScroll.scrollHeight-feedScroll.scrollTop-feedScroll.clientHeight)<=1""")
    wait("""turnClock && document.querySelector('.turn-phase')?.textContent==='Пишет ответ'
        && document.querySelector('.turn-time')?.textContent!=='0 с'""")
    scans, deltas = page.evaluate("[record.scans,record.deltas]")
    assert 0 < scans < deltas / 2, (scans, deltas)
    assert page.evaluate("""async () => {
        const path = roomPath(window.room, '/history');
        const normal = await request(path);
        const streamed = await request(path + '?' + historyQuery(null));
        return normal.previews.claude === record.full && !('previews' in streamed);
    }""")
    normal, compact = page.evaluate("[record.normal, record.compact]")
    assert 0 < compact * 5 < normal, (normal, compact)
    print(f"Preview bytes {normal} -> {compact}", flush=True)

    page.evaluate("selectRoom(null)")
    before = page.evaluate("record.deltas")
    (folder.parent / "hidden").touch()
    wait("record.full.endsWith('ещё немного') && record.writing>0")
    assert page.evaluate("!streams.has(window.room)")
    assert page.evaluate("record.compact") == compact
    written, deltas = page.evaluate("[record.writing, record.deltas]")
    assert 0 < written < deltas - before, (written, deltas - before)
    page.evaluate("selectRoom(window.room)")
    wait("!historyRequest && " + same)
    page.evaluate("previewSocket.close()")
    wait("!connected")
    wait("connected && previewRooms.has(window.room) && " + same)
    wait("$('live-drafts').textContent.includes('ещё немного') && feedScroll.scrollTop > 100")
    assert page.locator(".turn-phase").inner_text() == "Пишет ответ"
    page.evaluate("""() => {
        feedScroll.scrollTop = 0;
        turnEntry(activeId,'claude').last = Date.now() - 31000;
    }""")
    wait("!feedFollow.end && document.querySelector('.turn-card')?.dataset.phase==='stalled'")
    (folder.parent / "online").touch()
    wait("record.full.endsWith('последняя часть') && " + same)
    wait("$('live-drafts').textContent.includes('последняя часть') && document.querySelector('.turn-card')?.dataset.phase==='writing'")
    assert page.evaluate("feedScroll.scrollTop===0 && document.querySelector('.turn-warning').hidden")
    (folder.parent / "finish").touch()
    wait("!rooms.get(window.room).busy.length && !streams.has(window.room) && feed.textContent.includes('Готово')")

    # Отписка окна от ленты не должна закрывать процесс, оставленный на пять минут.
    page.evaluate("selectRoom(null)")
    wait("!previewRooms.has(window.room)")
    page.evaluate("selectRoom(window.room)")
    wait("!historyRequest && previewRooms.has(window.room)")
    page.locator("#draft").fill("Второе сообщение")
    page.locator("#draft").press("Enter")
    wait("record.full.endsWith('процесс') && " + same)
    assert page.evaluate("record.full") == "Тот же процесс"
    wait("document.querySelector('#live-drafts .markdown')?.textContent.trim()==='Тот же процесс'")
    (folder.parent / "second").touch()
    wait("!streams.has(window.room) && feed.textContent.includes('Второй ответ') && !turnClock")
    page.evaluate("legacy.close()")
    assert not errors, errors


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=CLI)
