"""Run from repo root with Playwright, using an isolated WebView2 test profile."""
import os
import sys
import browser_smoke

SERVER = """
import json,sys
for line in sys.stdin:
    msg=json.loads(line)
    if 'id' not in msg: continue
    if msg['method']=='initialize':
        result={'protocolVersion':'2025-06-18','capabilities':{'tools':{}}}
    elif msg['method']=='tools/list':
        result={'tools':[{'name':'check_status'}]}
    else:
        raise RuntimeError(msg['method'])
    print(json.dumps({'id':msg['id'],'jsonrpc':'2.0','result':result}),flush=True)
"""

def check(page, folder, _url):
    page.set_default_timeout(8000)
    page.locator("#chat-mode").wait_for(state="attached")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    page.evaluate("folder=>createQuickChat(folder)",str(folder))
    page.evaluate("openSettings('extensions')")
    market=page.locator("[data-pane='extensions']")
    market.get_by_role("button",name="Каталог Mecode",exact=True).click()
    search=market.get_by_label("Поиск расширений")
    search.fill("ревью")
    market.get_by_text("Установить",exact=True).first.click()
    market.get_by_text("Установлено",exact=True).first.wait_for()
    search.fill("")
    market.screenshot(path="target/market092.png")
    market.get_by_role("button",name="Установленные",exact=True).click()
    market.get_by_text("Отключить",exact=True).first.click()
    market.get_by_text("Включить",exact=True).first.click()
    market.get_by_text("Отключить",exact=True).first.wait_for()
    print("PASS install, off, on")
    page.evaluate("openSettings('ai-skills')")
    skills=page.locator("[data-pane='ai-skills']")
    skills.locator('input[type="file"]').set_input_files({
        "name":"SKILL.md","mimeType":"text/markdown","buffer":"---\nname: Локальный тест\n---\nПроверь оформление".encode()
    })
    page.locator('input[placeholder="Название навыка"]').wait_for()
    skills.get_by_text("Сохранить",exact=True).click()
    skills.get_by_role("button",name="Локальный тест",exact=True).wait_for()
    page.evaluate("document.getElementById('settings-dialog').close()")
    page.locator("#tools-toggle").click()
    page.locator("#open-skills").click()
    page.locator("#skills-list").get_by_text("Локальный тест",exact=True).click()
    assert "Проверь оформление" in page.locator("#draft").input_value()
    print("PASS SKILL.md import and draft")
    script=folder/"server.py"
    script.write_text(SERVER,encoding="utf8")
    page.evaluate("""x=>request('/api/mcp/servers/mock','PUT',{name:'Mock MCP',command:x[0],args:['-I',x[1]]})""",
                  [sys.executable,str(script)])
    page.evaluate("openSettings('ai-plugins')")
    plugins=page.locator("[data-pane='ai-plugins']")
    plugins.get_by_text("Проверить связь",exact=True).first.click()
    page.locator(".chat-confirm .send").click()
    plugins.get_by_text("check_status",exact=False).first.wait_for()
    print("PASS MCP initialization, tool inventory")
    # Claude Code и Codex получают сервер только после согласия с командой запуска.
    access=lambda: page.evaluate("async()=>{const m=(await request('/api/settings')).mcp_servers;return Object.values(m.servers).some(s=>s.name==='Mock MCP'&&s.cli_agents)}")
    assert not access()
    plugins.get_by_text("Разрешить Claude и Codex",exact=True).first.click()
    assert "server.py" in page.locator(".chat-confirm").inner_text() and not access()
    page.locator(".chat-confirm .send").click()
    plugins.get_by_text("Отключить Claude и Codex",exact=True).first.wait_for()
    assert access()
    print("PASS MCP access for Claude Code and Codex needs consent")

if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run(executable=os.getenv("MECODE_TEST_EXE","desktop/target/release/mecode.exe"))
