"""Вид настроек: все разделы в широком, узком и телефонном окне и в нескольких дизайнах. Ничего не вылезает за край
и не слипается, поля и кнопки одной высоты, подписи читаются, скрытое не показывается, выбранный шрифт действует везде.
Расход токенов: сумма равна сумме моделей, период переключается на месте, у каждого дня есть подсказка."""
import datetime
import json
import os
import subprocess
from pathlib import Path

import browser_smoke
from playwright.sync_api import expect

# Заполненные разделы проверяются вместе с пустыми: проект с изменениями, подключение, сервер MCP, автоматизация, запись.
SEED = """async folder=>{
  const room=activeId;
  await settingInvoke('projects_register',{workspace:folder,name:null});
  await settingInvoke('chat_save',{connection:{id:null,name:'Ollama',alias:'ollama',base_url:'http://127.0.0.1:11434/v1',models:['qwen3-coder:30b'],key:null,remove_key:false}});
  await request('/api/mcp/servers/mcpfiles','PUT',{name:'Filesystem',command:'npx',args:['-y','@modelcontextprotocol/server-filesystem','C:/Projects/shop'],env:{},disabled:false,freehand:false});
  await request('/api/settings/environment','PUT',{project:null,name:'PLAYWRIGHT_BROWSERS_PATH',value:'x'});
  for(const kind of ['skill','workflow'])await settingInvoke('save_library_entry',{entry:{kind,title:'Разбор ошибки в журнале сервера с названием на две строки, чтобы проверить перенос',text:'Шаг'}});
  await settingInvoke('automations_save',{entry:{title:'Утренняя сводка',room_id:room,prompt:'Собери изменения',schedule:{kind:'daily',time:'09:00'},weekdays:[1,2],utc_offset_minutes:180,catch_up:true,enabled:true}});
  // Проверка FreeHand запускает Python, внешнему виду она не нужна.
  const native=settingInvoke;
  settingInvoke=async(name,args)=>name==='freehand_setup'?{version:'0.1.5'}:native(name,args);
}"""

# Текст шире своего блока или блок правее страницы. Поля и код прокручиваются сами.
CUT = """()=>{const root=$('settings-content'),edge=root.getBoundingClientRect().right,name=e=>(e.className||e.tagName)+' «'+e.textContent.trim().slice(0,40)+'»';
  return [...document.querySelectorAll('#settings-dialog :is(.settings-main,.settings-sidebar) *')].filter(e=>e.checkVisibility()&&e.clientWidth>0&&!e.closest('svg,pre,.design-preview')&&!e.matches('input,textarea,select')
    &&(e.scrollWidth>e.clientWidth+1&&!/auto|scroll/.test(getComputedStyle(e).overflowX)||root.contains(e)&&e.getBoundingClientRect().right>edge+1.5)).map(name)}"""

# Соседние блоки страницы, карточки, формы и ряды кнопок стоят не вплотную. Строки карточки делит линия, их не считаем.
STUCK = """()=>{const bad=[];
  for(const box of document.querySelectorAll(['>div',...'.workspace-page-body .lan-panel .bb-card .settings-fields .settings-actions .settings-heading .settings-row .ca-page .ca-rows .ca-actions .market-view .prefs-stack .cx-editor .cx-fields .cx-actions .project-section .auto-card .prefs-quotas .usage-view'.split(' ').map(c=>' '+c)].map(c=>'#settings-content'+c).join())){
    const kids=[...box.children].filter(e=>e.checkVisibility()&&e.getBoundingClientRect().height);
    for(let i=1;i<kids.length;i++){const a=kids[i-1].getBoundingClientRect(),b=kids[i].getBoundingClientRect(),row=a.top<b.bottom&&b.top<a.bottom;
      if((row?b.left-a.right:b.top-a.bottom)<3.5&&!kids[i].matches('.bb-row'))bad.push((box.className||'страница')+': '+(kids[i].className||kids[i].tagName)+' «'+kids[i].textContent.trim().slice(0,30)+'»')}}
  return bad}"""

# Поля, списки и кнопки одной высоты. Вкладки, строки-ссылки и значки меньше намеренно.
TALL = """()=>[...document.querySelectorAll('#settings-content :is(button,select,input:not([type=checkbox],[type=file]))')].filter(e=>e.checkVisibility()
    &&!e.matches('.settings-item,.library-title,.update-row,.design-choice,.prefs-link,.help-link,.fh-option,.ms-preset,.ca-select,.ca-current,.icon-only,.review-tool,.bb-key-icon,:is(.ca-tabs,.market-tabs,.stats-tabs)>button'))
  .map(e=>[Math.round(e.getBoundingClientRect().height),e]).filter(([h])=>h!==34).map(([h,e])=>h+' '+(e.className||e.tagName)+' «'+e.textContent.trim().slice(0,30)+'»')"""

# Подпись видна на своём фоне: контраст не ниже 4.4.
FAINT = """()=>{const c=document.createElement('canvas').getContext('2d',{willReadFrequently:true}),memo=new Map();c.canvas.width=c.canvas.height=1;
  const rgb=v=>memo.get(v)??(c.clearRect(0,0,1,1),c.fillStyle=v,c.fillRect(0,0,1,1),memo.set(v,[...c.getImageData(0,0,1,1).data]),memo.get(v));
  const lum=v=>v.slice(0,3).map(x=>(x/=255)<=.03928?x/12.92:((x+.055)/1.055)**2.4).reduce((s,x,i)=>s+x*[.2126,.7152,.0722][i],0),mix=(top,a,low)=>low.map((x,i)=>top[i]*a+x*(1-a));
  const under=e=>{const v=rgb(getComputedStyle(e).backgroundColor);return v[3]===255?v.slice(0,3):mix(v,v[3]/255,e.parentElement?under(e.parentElement):[255,255,255])};
  const bad=[];for(const e of document.querySelectorAll('#settings-dialog *')){if(!e.checkVisibility()||e.closest('svg,option,:disabled,.design-preview')||![...e.childNodes].some(n=>n.nodeType===3&&n.data.trim()))continue;
    const low=under(e),t=rgb(getComputedStyle(e).color),pair=[lum(mix(t,t[3]/255,low)),lum(low)].sort((a,b)=>b-a),r=(pair[0]+.05)/(pair[1]+.05);
    if(r<4.4)bad.push((e.className||e.tagName)+' «'+e.textContent.trim().slice(0,30)+'» '+r.toFixed(2))}
  return bad}"""

# Выбран Verdana: своим шрифтом остаются только заголовки Clay и код.
FONT = """()=>[...document.querySelectorAll('#settings-dialog *')].filter(e=>e.checkVisibility()&&!e.closest('svg,option,h3,h4,code,pre,.settings-code,.pref-scope small,.editor-source,.market-tools,.provider-letter')&&[...e.childNodes].some(n=>n.nodeType===3&&n.data.trim())
  &&!/verdana/i.test(getComputedStyle(e).fontFamily)).map(e=>(e.className||e.tagName)+' '+getComputedStyle(e).fontFamily.slice(0,20))"""

SHOWN = "()=>[...document.querySelectorAll('#settings-dialog [hidden]')].filter(e=>getComputedStyle(e).display!=='none').map(e=>e.className||e.tagName)"


def usage_log():
    """Три дня работы: Opus с помощником Haiku, Codex и ответ без данных от провайдера."""
    rows = []

    def turn(days, agent, model, used, helper=None):
        ts = datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(days=days, seconds=30)
        row = {"ts": ts.isoformat(), "room_id": "qa", "agent": agent, "provider": agent.capitalize(), "prompt_tokens": 500, "response_tokens": 73,
               "context_used": None, "window": None, "after_compaction": False, "exact": model is not None}
        if model:
            row |= {"model": model, **used, "models": [{"model": model, **used}, *([{"model": "claude-haiku-5-5", **helper}] if helper else [])] if agent == "claude" else []}
        rows.append(json.dumps(row))

    turn(2, "claude", "claude-opus-5-6", {"input_tokens": 6, "output_tokens": 2597, "cache_read_tokens": 486370, "cache_write_tokens": 19624},
         {"input_tokens": 300, "output_tokens": 34, "cache_read_tokens": 160000})
    turn(1, "codex", "gpt-6.3-astra", {"input_tokens": 60646, "output_tokens": 13563, "cache_read_tokens": 329394, "cache_write_tokens": 0})
    turn(0, "claude", None, {})
    return "".join(row + "\n" for row in rows)


def check_usage(page):
    """Блок «Расход токенов» на числах из usage_log."""
    page.set_viewport_size({"width": 1280, "height": 700})
    page.evaluate("async()=>{localStorage.setItem('mecode.usagePeriod','7');const native=request;window.usageCalls=0;request=(url,...rest)=>{if(url==='/api/tokens/summary')usageCalls++;return native(url,...rest)};await openSettingsSection('usage')}")
    page.locator(".usage-models tbody tr").first.wait_for()
    number = "e=>Number(e.title.replace(/\\D/g,''))"
    total = page.locator(".usage-facts dd").first.evaluate(number)
    rows = page.locator(".usage-models tbody td[title]").evaluate_all(f"all=>all.map({number})")
    assert total == 508597 + 160334 + 403603 + 573 == sum(rows), (total, rows)
    text = page.locator(".usage-models").inner_text()
    assert all(part in text for part in ("Opus 5.6", "помогала в 1 ответе", "GPT-6.3 Astra", "Модель не указана")), text
    page.locator(".stats-tabs").scroll_into_view_if_needed()
    before = page.evaluate("()=>[document.querySelector('.settings-main').scrollTop,usageCalls]")
    assert before[1] >= 1, before
    for days in (30, 90, 7):
        page.locator(".stats-tabs button", has_text=f"{days} дней").click()
        assert page.locator(".usage-day").count() == days
        assert page.evaluate("()=>[document.querySelector('.settings-main').scrollTop,usageCalls]") == before, days
    tip = page.locator(".usage-tip")
    assert tip.is_hidden()
    page.locator(".usage-day").nth(4).hover()
    assert "Opus 5.6" in tip.inner_text() and "Haiku 5.5" in tip.inner_text(), tip.inner_text()
    page.mouse.move(2, 2)
    assert tip.is_hidden()
    page.locator(".usage-plot").focus()
    page.keyboard.press("End")
    page.keyboard.press("ArrowLeft")
    assert "GPT-6.3 Astra" in tip.inner_text() and "Opus" not in tip.inner_text(), tip.inner_text()
    page.keyboard.press("Escape")
    assert tip.is_hidden() and page.locator("#settings-dialog").is_visible()
    print("PASS usage", total, rows, flush=True)


def check(page, folder, _url):
    page.set_default_timeout(8000)
    (folder.parent / "profile" / "tokens.jsonl").write_text(usage_log(), "utf8")
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))

    def wait(expr):
        for _ in range(160):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(50)
        raise AssertionError((expr, errors, page.locator("#settings-error").inner_text()))

    # Без появления страниц: полупрозрачный текст посреди перехода не ошибка вида.
    page.emulate_media(reduced_motion="reduce")
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected!=='undefined'&&connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    shop = folder.parent / "shop"
    shop.mkdir()
    (shop / "README.md").write_text("# Магазин\n", "utf8")
    subprocess.run(["git", "-C", str(shop), "init", "-q"], check=True)
    page.evaluate("async f=>{chooseDesign('clay');await createQuickChat(f)}", str(shop))
    page.evaluate(SEED, str(shop))
    page.evaluate("openSettings('general')")
    page.mouse.move(2, 2)
    sections = page.evaluate("settingsSections.map(([id])=>id)")
    assert page.evaluate("()=>{const [a,b]=['prefs-help','settings-close'].map(id=>$(id).getBoundingClientRect());return Math.abs(a.top+a.height/2-b.top-b.height/2)<=1&&a.right<b.left}"), "«Справка» и крестик не на одной линии"

    # Обновлятор подставной, настройки Code Mode сохраняются в настоящем ядре.
    page.evaluate("""async () => {
        const invoke = settingInvoke, api = request;
        const status = {claude: 'Claude Code 1.0', codex: 'Codex 1.0'};
        request = (url, ...args) => url === '/api/health' ? Promise.resolve({...status}) : api(url, ...args);
        settingInvoke = (name, args) => name !== 'setup_update_harness' ? invoke(name, args) : new Promise(resolve => {
            window.finishHarnessUpdate = () => {
                if (args.key === 'claude') status.claude = 'Claude Code 1.1';
                resolve(args.key === 'claude' ? 'checked' : 'store');
            };
        });
        window.restoreHarnessTest = () => { settingInvoke = invoke; request = api; };
        await openSettingsSection('providers');
    }""")
    for agent, result in [("claude", "Обновлено"), ("codex", "Открыт раздел обновлений Microsoft Store")]:
        button = page.locator(f'[data-harness-update="{agent}"]')
        button.click()
        expect(button).to_be_disabled()
        page.evaluate("finishHarnessUpdate()")
        expect(button).to_be_enabled()
        expect(button.locator("xpath=ancestor::div[contains(@class,'provider-choice')]").locator("[data-harness-feedback]")).to_contain_text(result)
    expect(page.locator(".provider-choice").first).to_contain_text("Claude Code 1.1")
    page.evaluate("restoreHarnessTest()")

    for agent, section in [("claude", "claude-code"), ("codex", "codex-provider")]:
        page.evaluate("openSettingsSection", section)
        switch = page.get_by_role("switch", name="Code Mode", exact=True)
        expect(switch).not_to_be_checked()
        switch.check()
        expect(switch).to_be_enabled()
        page.evaluate("openSettingsSection", section)
        expect(switch).to_be_checked()
        assert page.evaluate("async name => (await request('/api/settings')).provider_options[name + '_code_mode']", agent)
    print("PASS обновление CLI и настройки Code Mode для двух провайдеров", flush=True)

    check_usage(page)
    views = [("clay", "dark", 1280, ""), ("clay", "light", 760, ""), ("clay", "dark", 390, ""), ("terminal", "dark", 1280, ""), ("orbit", "light", 1280, ""), ("clay", "dark", 1024, "verdana")]
    problems = []
    for design, mode, width, font in views:
        page.set_viewport_size({"width": width, "height": 900})
        page.evaluate("([d,m,f])=>{setDesktopPreference('colorMode',m);if(savedDesign()!==d)chooseDesign(d);if(f){localStorage.setItem('mecode.display.font',f);applyDisplayOptions()}}", [design, mode, font])
        checks = [("не помещается", CUT), ("слиплось", STUCK), ("высота", TALL), ("бледно", FAINT), ("скрытое видно", SHOWN)] + [("шрифт", FONT)] * bool(font)
        for section in sections:
            page.evaluate("async id=>{await openSettingsSection(id)}", section)
            page.locator("#settings-content details").evaluate_all("all=>all.forEach(d=>d.open=true)")
            page.wait_for_timeout(60)
            for what, script in checks:
                found = page.evaluate(script)
                if found:
                    problems.append((section, design, mode, width, what, found[:3]))
        print("PASS" if not problems else "FAIL", design, mode, width, font, len(sections), flush=True)
    if problems:
        out = Path("target")
        out.mkdir(exist_ok=True)
        page.evaluate("async id=>{await openSettingsSection(id)}", problems[0][0])
        page.screenshot(path=str(out / "settings-problem.png"), animations="disabled")
    assert not problems, "\n".join(map(str, problems[:40]))
    assert not errors, errors


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run(executable=os.getenv("MECODE_TEST_EXE"))
