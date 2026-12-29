"""Mecode 0.9.4 Windows regression checks. Uses only synthetic data and a new test profile."""
from datetime import datetime, timedelta, timezone
import json
import browser_smoke


def check(page, folder, _url):
    def wait(expr):
        for _ in range(160):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(200)
        raise AssertionError(expr)

    page.set_default_timeout(30000)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)[:250]))
    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected!=='undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("folder=>createQuickChat(folder)", str(folder))
    wait("activeId && historyPages.has(activeId)")
    today = datetime.now().astimezone()
    journal = folder.parent / "profile" / "tokens.jsonl"
    with journal.open("x", encoding="utf8") as f:
        for age,agent,n in [(0,"codex",100000),(3,"claude",25000),(20,"acp",3500),(32,"acp",111111)]:
            entry = dict(ts=(today-timedelta(days=age)).astimezone(timezone.utc).isoformat(),
                         agent=agent,room_id="test",prompt_tokens=n,response_tokens=500,after_compaction=False)
            if agent == "codex":
                entry.update(exact=True,input_tokens=90000,cache_read_tokens=10000,output_tokens=500)
            f.write(json.dumps(entry)+"\n")
    page.locator(".topbar .orbit-more").click()
    page.locator("#orbit-more-menu").get_by_role("button",name="Ресурсы и расходы").click()
    panel=page.locator("#monitor")
    wait("document.querySelectorAll('.monitor-row').length===2 && document.querySelectorAll('.monitor-tile').length>=4")
    assert panel.locator("progress:visible").count()>=2,panel.inner_text()
    print("System:",panel.locator(".monitor-grid").inner_text(),flush=True)
    limit=panel.get_by_label("Одновременно")
    limit.fill("1")
    panel.get_by_text("Сохранить",exact=True).click()
    panel.get_by_text("Лимит сохранён",exact=False).wait_for()
    assert page.evaluate("async()=> (await request('/api/settings')).max_concurrent_agents") == 1
    prefs=json.loads((journal.parent/"preferences.json").read_text(encoding="utf8"))
    assert prefs["max_concurrent_agents"]==1
    panel.get_by_text("Сегодня",exact=True).click()
    assert panel.locator(".monitor-row").count()==1
    panel.locator(".monitor-row summary").click()
    for field,value in zip(panel.locator(".monitor-rates input").all(),["2","10","1","2"]):
        field.fill(value)
    panel.get_by_text("Сохранить тариф",exact=True).click()
    panel.locator(".monitor-total").get_by_text("0,195").wait_for()
    panel.get_by_text("30 дней",exact=True).click()
    assert panel.locator(".monitor-row").count()==3
    assert "1 из 3" in panel.locator(".monitor-total").inner_text()
    assert "130000" in "".join(panel.locator(".monitor-total").inner_text().split())
    panel.screenshot(path="target/monitor094.png")
    panel.get_by_role("button",name="Закрыть").click()
    page.reload()
    wait("typeof connected!=='undefined' && connected")
    page.locator(".topbar .orbit-more").click()
    page.locator("#orbit-more-menu").get_by_role("button",name="Ресурсы и расходы").click()
    wait("document.querySelector('.monitor-total')?.innerText.includes('0,195') && !document.querySelector('.monitor-flex input').disabled")
    assert limit.input_value()=="1"
    panel.get_by_text("Сегодня",exact=True).click()
    panel.locator(".monitor-row summary").click()
    assert panel.locator(".monitor-rates input").evaluate_all("inputs=>inputs.map(i=>i.value)") == ["2","10","1","2"]
    panel.get_by_text("Сбросить",exact=True).click()
    panel.locator(".monitor-total").get_by_text("Тарифы не заданы").wait_for()
    assert page.evaluate("localStorage.getItem('mecode.rates.v1.codex')") is None
    panel.get_by_text("30 дней",exact=True).click()
    assert "Тарифы не заданы" in panel.locator(".monitor-total").inner_text()
    panel.get_by_role("button",name="Закрыть").click()
    print("PASS Windows metrics, three periods, missing rates, cache, persistent tariff and global limit",flush=True)
    page.evaluate("folder=>createQuickChat(folder)",str(folder))
    wait("activeId && historyPages.has(activeId) && !historyRequest")
    sidebar = page.evaluate("""()=>{
        const start=Math.ceil(Date.now()/60000)*60000;
        const activeRow=()=>$('room-list').querySelector('.room-button[aria-current="true"]');
        let row,rebuilds=0;
        for(let i=1;i<=280;i++) {
          applyEvent({type:'message',room_id:activeId,
            message:{seq:i,ts:new Date(start+i).toISOString(),kind:'activity',author:'codex',text:'Read: item'+i}});
          if (i===1) row=activeRow();
          else if(row!==activeRow()){rebuilds++;row=activeRow();}
        }
        for(let i=1;i<=1000;i++)applyEvent({type:'delta',room_id:activeId,agent:'codex',text:'Reply '+i});
        return {rebuilds, retained:row===activeRow(), stamp:Date.parse(row?.querySelector('time')?.dateTime), expected:start+280, roomSort};
    }""")
    assert sidebar["rebuilds"] == 0 and sidebar["retained"] and sidebar["stamp"] == sidebar["expected"], sidebar
    wait("document.querySelector('#live-drafts .markdown')?.textContent.trim()==='Reply 1000'")
    assert 0<page.locator("#feed .activity-items > *").count()<=240
    assert page.evaluate("messagesFor(activeId).size<=240")
    # Повторный показ не должен обрезать пришедшие после загрузки сообщения до 120.
    page.evaluate("renderFeed(true)")
    assert page.locator("#feed .activity-items > *").count() == page.evaluate("messagesFor(activeId).size")
    page.evaluate("""()=>applyEvent({type:'message',room_id:activeId,
      message:{seq:281,ts:new Date().toISOString(),kind:'chat',author:'codex',text:'Done'}})""")
    assert page.locator("#live-drafts .markdown").count()==0
    assert page.locator("#feed .agent-reply").count()==1
    assert page.locator("#feed .reply-steps:not([open])").count()==1
    assert page.locator("#feed .reply-part:visible").inner_text().strip()=="Done"
    assert not errors,errors
    print("PASS bounded activity log, 1000 deltas, final reply and stream cleanup",flush=True)

    # Блоки кода и кнопки за экраном не должны сдвигать ленту при появлении.
    height = page.evaluate(r"""()=>{
        const rows=messagesFor(activeId);
        rows.clear();
        for(let i=1;i<=24;i++) rows.set(i,{seq:i,ts:new Date().toISOString(),kind:'chat',
          author:i%2?'user':'codex',text:i%2?'Пример '+i:'~~~js\n'+'const x = 1;\n'.repeat(100)+'~~~'});
        renderFeed(true);
        return feedScroll.scrollHeight;
    }""")
    wait("feed.querySelectorAll('pre code')[11]?.querySelector('.syntax-keyword') != null")
    assert page.evaluate("feedScroll.scrollHeight") == height
    assert page.evaluate("Math.abs(feedScroll.scrollHeight-feedScroll.scrollTop-feedScroll.clientHeight)<=1")
    assert page.evaluate("""() => {
        const bars = [...feed.querySelectorAll('.chat-tools')];
        return bars.length === 24 && bars.every(bar => +bar.dataset.actions === bar.childElementCount);
    }""")
    first = page.locator('#feed .user .chat-tool').first
    first.focus()
    wait("feed.querySelector('pre code .syntax-keyword') != null && !feed.querySelectorAll('pre code')[11].childElementCount")
    page.keyboard.press("Tab")
    assert first.evaluate("b=>b.nextElementSibling===document.activeElement && getComputedStyle(b.parentElement).contentVisibility==='visible'")
    assert page.evaluate("feedScroll.scrollHeight") == height
    page.evaluate("feedScroll.scrollTop=feedScroll.scrollHeight")
    wait("feed.querySelectorAll('pre code')[11].querySelector('.syntax-keyword') != null")
    assert page.evaluate("feedScroll.scrollHeight") == height
    quote=page.locator('#feed button[data-icon="quote"]').last
    assert quote.evaluate("b=>getComputedStyle(b,'::before').maskImage!=='none' && b.hasAttribute('aria-label')")
    quote.click()
    assert page.evaluate("draft.value.includes('> const x = 1;') && document.activeElement===draft")
    page.set_viewport_size({"width": 360, "height": 700})
    assert page.evaluate("""() => [...feed.querySelectorAll('.chat-tools')].every(bar =>
        getComputedStyle(bar).contentVisibility==='visible' && bar.scrollWidth<=bar.clientWidth+1)""")
    assert not errors,errors
    print("PASS code scrolling, highlight cleanup and quote action",flush=True)


if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run()
