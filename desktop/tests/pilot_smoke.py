"""Autopilot and inbox smoke test. Local ACP server, temporary directory only."""
import sys
import browser_smoke

AGENT=r"""
import json,sys
for line in sys.stdin:
    msg=json.loads(line)
    if 'id' not in msg: continue
    method=msg['method']
    result={}
    if method=='initialize':result={'protocolVersion':1,'agentCapabilities':{}}
    if method=='session/new':result={'sessionId':'dev'}
    if method=='session/prompt':
        prompt=str(msg['params']['prompt'])
        if 'FIRST_PILOT' in prompt:
            text='FIRST_DONE'
        elif 'SECOND_PILOT' in prompt and 'FIRST_DONE' in prompt:
            text='ALL_DONE' if 'APPROVED_REPLY' in prompt else 'MECODE_INPUT: Choose color?'
        else:
            text='unexpected'
        print(json.dumps({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':'dev','update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':text}}}}),flush=True)
        result={'stopReason':'end_turn'}
    print(json.dumps({'jsonrpc':'2.0','id':msg['id'],'result':result}),flush=True)
"""

def check(page, folder, _url):
    page.set_default_timeout(25000)
    page.locator("#chat-mode").wait_for(state="attached")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    page.evaluate("folder=>createQuickChat(folder)",str(folder))
    agent=folder/"pilot_agent.py"
    agent.write_text(AGENT,encoding="utf8")
    page.evaluate("async x=>{await saveCoreSettings({acp_agent:{bin:x[0],args:['-I','-B','-X','utf8',x[1]]}});await loadAcpProfiles()}",[sys.executable,str(agent)])
    page.evaluate("()=>changeComposerTarget('acp')")
    page.locator("#draft").fill("Проверь каталог")
    page.locator("#chat-mode").click()
    page.locator('#chat-mode-menu [data-mode="autopilot"]').click()
    board=page.locator("#team-dialog")
    board.get_by_label("Агент автопилота").select_option("acp")
    board.get_by_label("Шаги автопилота").fill("FIRST_PILOT\nSECOND_PILOT")
    board.get_by_label("Изолировать в Git Worktree").uncheck()
    board.screenshot(path="target/pilot093.png")
    board.get_by_text("Согласовать план",exact=True).click()
    page.locator(".chat-confirm .send").click()
    answer=board.get_by_label("Ответ автопилоту")
    answer.wait_for()
    def state():
        return page.evaluate("async()=> (await settingInvoke('list_workflow_runs'))[0]")
    paused=state()
    assert paused["completed_steps"]==1 and paused["team"]["turns"]==2
    assert paused["team"]["autopilot"] and paused["team"]["awaiting"]
    assert board.get_by_text("Задача",exact=True).count()==0
    refused=page.evaluate("""async id=>{
        const refused=[];
        for (const [command,args] of [
            ["resume_workflow",{runId:id}],
            ["team_action",{runId:id,action:"move",index:1,payload:{to:0}}]
        ]) {
            try { await settingInvoke(command,args); }
            catch(err) { refused.push(String(err)); }
        }
        return refused;
    }""",paused["id"])
    assert len(refused)==2 and "ответьте" in refused[0] and "зафиксирован" in refused[1],refused
    print("PASS autopilot sequential steps, approval lock and input guard",flush=True)
    board.get_by_role("button",name="Закрыть").click()
    page.locator("#open-inbox").click()
    page.locator(".inbox-row[data-kind=input]").first.click()
    answer.fill("APPROVED_REPLY")
    board.get_by_text("Сохранить ответ",exact=True).click()
    board.get_by_text("Продолжить",exact=True).click()
    page.locator(".chat-confirm .send").click()
    # Чат сам обновляет общий список запусков и может узнать о завершении раньше доски.
    page.evaluate("""async id=>{
        for(let i=0;i<600;i++){
            if((await loadWorkflowRuns()).find(r=>r.id===id).status==='completed')return;
            await new Promise(done=>setTimeout(done,30));
        }
        throw Error('Автопилот не завершился');
    }""",paused["id"])
    board.locator(".team-done").nth(1).wait_for()
    result=state()
    assert result["team"]["tasks"][1]["result"]["answer"]=="ALL_DONE"
    assert result["team"]["turns"]==3 and result["status"]=="completed"
    board.get_by_role("button",name="Закрыть").click()
    page.locator("#open-inbox").click()
    page.locator(".inbox-row[data-kind=done]").first.wait_for()
    page.locator("#inbox-dialog").screenshot(path="target/inbox093.png")
    page.get_by_text("Прочитать все",exact=True).click()
    assert page.locator("#inbox-count").is_hidden()
    assert "APPROVED_REPLY" not in page.evaluate("localStorage.getItem('mecode.inbox.v1')")
    page.locator("#inbox-dialog").get_by_role("button",name="Закрыть").click()
    page.reload()
    page.locator("#open-inbox").click()
    page.locator(".inbox-row[data-kind=done]").first.wait_for()
    assert page.locator("#inbox-count").is_hidden()
    print("PASS answer, resume, delivery, inbox navigation and read state after reload",flush=True)

if __name__=="__main__":
    browser_smoke.check=check
    browser_smoke.run()
