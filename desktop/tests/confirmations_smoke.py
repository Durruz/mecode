"""Опасные действия ждут ответа в окне Mecode: «Отмена» ничего не делает. Заодно один заголовок у блока кода. Без сети и модели."""
import os
from pathlib import Path

import browser_smoke
from commands_smoke import CLAUDE

FIXTURE = CLAUDE.replace('else {"Готово"}', r'else {"Вот:\\n\\n```sh\\nnpm run dev\\n```\\n\\nИ ещё:\\n\\n    старый стиль"}')
assert FIXTURE != CLAUDE

# Ядро не трогаем: опасные вызовы записываются, а разделы получают готовые данные.
STUB = """()=>{
  window.calls=[];
  const command={kind:'command',program:'cmd',args:['/c','echo '+'длинный-аргумент-'.repeat(60)]};
  window.testEntry={enabled:true,commands_enabled:true,code_enabled:false,code_source:'1',plugin:{id:'p',name:'Плагин',version:'1.0',description:'',
    prompts:[],panels:[],commands:[{id:'c',title:'Список',action:command}]}};
  window.testCommand=command;
  const data={
    project_files_list:()=>[{id:'f',name:'план.txt',size:2048,added_at:new Date().toISOString()}],
    automations_list:()=>[{id:'a',title:'Отчёт',room_id:activeId,schedule:{kind:'interval',minutes:60},enabled:true}],
    extensions_list:()=>({installed:[testEntry],catalogs:[]}),
    list_library:()=>[{id:'w',title:'Проверка',text:'шаг'}]};
  const writes={project_file_remove:1,automations_delete:1,extensions_uninstall:1,extensions_set_code_enabled:1,extensions_run_action:1,
    start_workflow:1,ui_config_run:1,workspace_create_worktree:1};
  const invoke=settingInvoke,send=request;
  settingInvoke=async(name,args)=>{
    if(data[name]) return data[name]();
    if(!writes[name]) return invoke(name,args);
    calls.push(name);
    if(name.startsWith('extensions_')) return data.extensions_list();
    if(name==='start_workflow'||name==='workspace_create_worktree') throw Error('проверка');
  };
  request=async(path,method,...rest)=>{
    if(!/\\/checkpoints\\/.*restore$|\\/archive$/.test(path)) return send(path,method,...rest);
    calls.push(path.split('/').pop());
    return path.endsWith('restore')?{restored:['a.txt'],skipped:[]}:rooms.get(activeId);
  };
}"""


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.set_default_timeout(8000)

    def wait(expr):
        for _ in range(120):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(50)
        raise AssertionError((expr, errors))

    out = Path("target/qa-commands")
    out.mkdir(exist_ok=True, parents=True)
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    room = page.evaluate("folder=>createQuickChat(folder)", str(folder))
    page.evaluate("()=>request(roomPath(activeId,'/messages'),'POST',{text:'@claude код'})")
    page.locator("#feed .code-block").wait_for()
    wait("!rooms.get(activeId).busy.length")
    heads = page.evaluate("[...document.querySelectorAll('#feed .code-heading,#feed .snippet-head')].map(e=>e.className)")
    assert heads == ["code-heading", "snippet-head"], heads  # у ``` и у кода с отступом — по одному
    page.locator("#feed").screenshot(path=str(out / "code.png"))
    print("PASS one header per code block", flush=True)

    child = page.evaluate("folder=>request('/api/rooms','POST',{title:'Дочерний',workspace:folder})", str(folder))
    page.evaluate("([child,parent])=>request(roomPath(child,'/parent'),'PUT',{parent_id:parent})", [child["id"], room])
    wait("[...rooms.values()].some(r=>r.parent_id===activeId)")
    page.evaluate(STUB)
    dialog = page.locator("dialog.chat-confirm")

    def ask(title, call, trigger, accept, part="", shot=None):
        for agree in (False, True):
            page.evaluate("calls.length=0")
            trigger()
            dialog.wait_for()
            assert dialog.get_attribute("aria-label") == title, (title, dialog.get_attribute("aria-label"))
            assert part in dialog.inner_text(), (title, dialog.inner_text())
            box = dialog.evaluate("d=>{const r=d.getBoundingClientRect();return [r.top,r.left,innerWidth-r.right,innerHeight-r.bottom,d.scrollWidth-d.clientWidth]}")
            assert min(box[:4]) >= 0 and box[4] <= 1, (title, box)
            if shot and agree:
                page.screenshot(path=str(out / shot), animations="disabled")
            assert page.evaluate("calls.length") == 0, title
            dialog.get_by_role("button", name=accept if agree else "Отмена", exact=True).click()
            dialog.wait_for(state="hidden")
            if agree:
                wait(f"calls.includes('{call}')")
                assert page.evaluate("calls.length") == 1, (title, page.evaluate("calls"))
            else:
                page.wait_for_timeout(120)
                assert page.evaluate("calls.length") == 0, (title, "отмена выполнила действие")
        done.append(title)

    done = []
    js = lambda code: lambda: page.evaluate("()=>{" + code + "}")
    ask("Архивировать «Новый чат»?" if page.evaluate("rooms.get(activeId).title") == "Новый чат" else f"Архивировать «{page.evaluate('rooms.get(activeId).title')}»?",
        "archive", js("void setRoomArchived(activeId,true)"), "Архивировать", "дочерние чаты: 1")
    page.evaluate("() => { uiConfigState = {...uiConfigState, buttons:[{id:'b',label:'Сборка',action:testCommand}]}; renderCustomActions(); }")
    ask("Запустить команду?", "ui_config_run", page.locator("#custom-actions").get_by_role("button", name="Сборка").click,
        "Запустить", "Папка: ", "confirm-command.png")
    page.evaluate("""async()=>{await openCheckpoints();
        checkpointState.selected={id:'k',created:new Date().toISOString(),workspace:'D:/p',files:[{path:'a.txt',bytes:5}]};
        checkpointState.checked=new Set(['a.txt']);renderCheckpointDetail()}""")
    ask("Вернуть файлы к снимку?", "restore",
        page.locator("#checkpoints-detail").get_by_role("button", name="Вернуть выбранные (1)").click, "Вернуть", "файлов: 1")
    page.evaluate("checkpointsDialog.close()")
    ask("Создать ветку и чат?", "workspace_create_worktree", js("void createWorktreeChat(rooms.get(activeId))"), "Создать")
    ask("Запустить команду плагина?", "extensions_run_action", js("void runPluginAction(testEntry,testCommand)"), "Запустить", "Плагин: Список")

    page.evaluate("""()=>{localStorage.setItem(boardStorageKey(rooms.get(activeId)),JSON.stringify([{id:'t',title:'Купить лампу',date:'',stage:'todo'}]));
        const host=node('div','test-board');host.style='position:fixed;inset:0;z-index:9;background:var(--panel)';host.append(renderTaskBoard(rooms.get(activeId)));document.body.append(host)}""")
    board, remove = page.locator(".test-board"), page.locator(".test-board").get_by_role("button", name="Удалить", exact=True)
    remove.click()
    dialog.get_by_role("button", name="Отмена").click()
    assert board.get_by_text("Купить лампу").count() == 1
    remove.click()
    dialog.get_by_role("button", name="Удалить", exact=True).click()
    page.wait_for_timeout(100)
    assert not board.get_by_text("Купить лампу").count()
    board.evaluate("e=>e.remove()")
    done.append("Удалить задачу?")

    page.evaluate("()=>{setPanelVisibility($('inspector'),true,$('open-project-files'));selectPanel('project-files')}")
    ask("Удалить файл из проекта?", "project_file_remove", page.locator(".project-file").get_by_role("button", name="Удалить", exact=True).click, "Удалить", "план.txt")
    page.evaluate("async()=>{await refreshPlugins();selectPanel('plugins')}")
    ask("Включить код плагина?", "extensions_set_code_enabled", page.locator(".plugin-code-off").get_by_role("button").first.click, "Включить", "песочнице")

    page.evaluate("openSettings('automations')")
    ask("Удалить автоматизацию?", "automations_delete", page.locator("#settings-dialog .auto-card").get_by_role("button", name="Удалить", exact=True).click, "Удалить", "Отчёт")
    page.evaluate("openSettings('extensions')")
    plugin = page.locator("#settings-dialog li", has_text="Плагин · 1.0")
    ask("Включить код плагина?", "extensions_set_code_enabled", plugin.get_by_role("button", name="Включить код…").click, "Включить", "iframe", "confirm-settings.png")
    ask("Удалить расширение?", "extensions_uninstall", plugin.get_by_role("button", name="Удалить", exact=True).click, "Удалить", "Плагин")
    page.evaluate("openSettings('workflows')")
    ask("Запустить процесс?", "start_workflow", page.locator("#settings-dialog li", has_text="Проверка").get_by_role("button", name="Запустить", exact=True).click, "Запустить", "Агент: Claude")
    assert len(done) == 12, done
    print("PASS all 12 actions wait for an answer", flush=True)

    # Escape — это отказ; prompt у «Продолжить» процесса остаётся системным и должен открываться.
    page.evaluate("window.answer=null;void confirmChatAction('Проверка','текст','Да').then(value=>window.answer=value)")
    page.keyboard.press("Escape")
    wait("window.answer===false")
    seen = []
    page.once("dialog", lambda d: (seen.append(d.type), d.accept("3")))
    assert page.evaluate("window.prompt('Шаг?','1')") == "3" and seen == ["prompt"], seen
    print("PASS Escape and system prompt", flush=True)
    assert not errors, errors


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(claude_fixture=FIXTURE, executable=os.getenv("MECODE_TEST_EXE", "desktop/target/release/mecode.exe"))
