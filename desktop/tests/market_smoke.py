"""Run from repo root with Playwright, using an isolated WebView2 test profile."""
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
    page.set_default_timeout(30000)
    page.locator("#chat-mode").wait_for(state="attached")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    page.evaluate("folder=>createQuickChat(folder)",str(folder))
    page.evaluate("openSettings('marketplaces')")
    market=page.locator("[data-pane='marketplaces']")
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
    market.get_by_text("Skills",exact=True).click()
    market.locator('input[type="file"]').set_input_files({
        "name":"SKILL.md","mimeType":"text/markdown","buffer":"---\nname: Локальный тест\n---\nПроверь оформление".encode()
    })
    page.locator('input[placeholder="Название навыка"]').wait_for()
    market.get_by_text("Сохранить",exact=True).click()
    market.get_by_text("Локальный тест",exact=True).wait_for()
    page.evaluate("document.getElementById('settings-dialog').close()")
    page.evaluate("openSkills()")
    page.locator("#skills-list").get_by_text("Локальный тест",exact=True).click()
    assert "Проверь оформление" in page.locator("#draft").input_value()
    print("PASS SKILL.md import and draft")
    script=folder/"server.py"
    script.write_text(SERVER,encoding="utf8")
    page.evaluate("""x=>request('/api/mcp/servers/mock','PUT',{name:'Mock MCP',command:x[0],args:['-I',x[1]]})""",
                  [sys.executable,str(script)])
    page.evaluate("openSettings('marketplaces')")
    market.get_by_text("MCP",exact=True).click()
    market.get_by_text("Проверить связь",exact=True).click()
    page.locator(".chat-confirm .send").click()
    market.get_by_text("check_status",exact=False).first.wait_for()
    print("PASS MCP initialization, tool inventory")

if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run()
