"""Opt-in Windows E2E: python desktop/tests/team_smoke.py (Playwright, Git, built release)."""
from pathlib import Path
import json, os, socket, subprocess, sys, tempfile, time
from playwright.sync_api import sync_playwright

AGENT = r'''
import json, sys, time
from pathlib import Path
for line in sys.stdin:
    msg=json.loads(line)
    if 'id' not in msg: continue
    method=msg['method']
    result={}
    if method=='initialize':result={'protocolVersion':1,'agentCapabilities':{}}
    if method=='session/new':result={'sessionId':'dev'}
    if method=='session/prompt':
        prompt=str(msg['params']['prompt'])
        if 'SLOW_TEST' in prompt: time.sleep(20)
        if 'ACTIVITY_TEST' in prompt:
            for title in ['Read: src/main.rs','Edit: src/lib.rs','PowerShell: cargo test --workspace']:
                print(json.dumps({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':'dev','update':{'sessionUpdate':'tool_call','title':title}}}),flush=True)
                time.sleep(.2)
            time.sleep(4)
            text='RESULT_ACTIVITY'
        elif 'LEADER_TEST' in prompt.split('Отчёт участника')[0]:
            text=json.dumps([{'step':2,'instruction':'WORK_A'},{'step':3,'instruction':'WORK_B'}])
        elif 'WORK_A' in prompt.split('Отчёт участника')[0]:
            Path('a.txt').write_text('alpha')
            time.sleep(4)
            text='RESULT_A'
        elif 'WORK_B' in prompt.split('Отчёт участника')[0]:
            Path('b.txt').write_text('beta')
            time.sleep(3)
            text='RESULT_B'
        else:
            text='RESULT_FINAL' if all(x in prompt for x in ('RESULT_A','RESULT_B')) and Path('a.txt').read_text()=='alpha' and Path('b.txt').read_text()=='beta' else 'FAILED'
        print(json.dumps({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':'dev','update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':text}}}}),flush=True)
        result={'stopReason':'end_turn'}
    print(json.dumps({'jsonrpc':'2.0','id':msg['id'],'result':result}),flush=True)
'''
def git(cwd,*args):
    subprocess.run(['git','-c','user.name=Mecode','-c','user.email=test@localhost','-c','commit.gpgSign=false',*args],cwd=cwd,check=True)
with socket.socket() as sock:
    sock.bind(('127.0.0.1',0))
    port=sock.getsockname()[1]
with tempfile.TemporaryDirectory(prefix='mecode-team-qa-',ignore_cleanup_errors=True) as tmp:
    root=Path(tmp)
    data=root/'profile'
    data.mkdir()
    folder=root/'Проект'
    folder.mkdir()
    git(folder,'init','-q')
    (folder/'README.md').write_text('Test')
    git(folder,'add','.')
    git(folder,'commit','-qm','Initial')
    script=root/'agent.py'
    script.write_text(AGENT,encoding='utf8')
    (data/'config.json').write_text(json.dumps({'codex':{'bin':'no-codex-test'}, 'claude':{'bin':'no-claude-test'}}))
    env={**os.environ,'MECODE_WEBVIEW2_ARGS':f'--remote-debugging-port={port} --remote-debugging-address=127.0.0.1 --lang=ru'}
    for key in ['MECODE_FREEHAND_API_KEY','OPENAI_API_KEY','ANTHROPIC_API_KEY']:env.pop(key,None)
    exe=Path(os.environ.get('MECODE_TEST_EXE','desktop/target/release/mecode.exe')).resolve()
    proc=subprocess.Popen([str(exe),'--data-dir',str(data)],env=env)
    try:
        with sync_playwright() as pw:
            for _ in range(80):
                try:
                    browser=pw.chromium.connect_over_cdp(f'http://127.0.0.1:{port}',timeout=2500)
                    break
                except Exception:
                    if proc.poll() is not None: raise RuntimeError('Mecode exited')
                    time.sleep(.5)
            else:raise RuntimeError('WebView2 unavailable')
            context=browser.contexts[0]
            if not context.pages:context.wait_for_event('page',timeout=15000)
            page=context.pages[0]
            page.set_default_timeout(30000)
            page.locator('#chat-mode').wait_for(state='attached')
            page.on('pageerror',lambda e: print('UI ERROR',str(e)[:300],flush=True))
            def wait(expr):
                for _ in range(400):
                    if page.evaluate(expr):return
                    page.wait_for_timeout(200)
                raise AssertionError(expr+' '+page.locator('body').inner_text()[-1300:])
            wait('typeof connected!=="undefined"&&connected')
            page.locator('#setup-wizard').get_by_text('Пропустить',exact=True).click()
            page.evaluate('(folder)=>createQuickChat(folder)',str(folder))
            page.evaluate("async x=>{await saveCoreSettings({acp_agent:{bin:x[0],args:['-I','-B','-X','utf8',x[1]]}});await loadAcpProfiles()}",[sys.executable,str(script)])
            page.evaluate("chooseDesign('orbit')")
            mount=page.locator('#turn-activity')
            page.evaluate("()=>changeComposerTarget('acp')")
            page.locator('#draft').fill('ACTIVITY_TEST')
            page.locator('#send').click()
            wait("document.querySelector('.turn-phase')?.innerText.includes('Запускает тесты')")
            # Шаги видны без раскрытия: файлы по именам, команда по цели, исходная строка в подсказке.
            wait("document.querySelector('.turn-time')?.innerText !== '0 с'")
            assert 'main.rs' in mount.inner_text() and 'lib.rs' in mount.inner_text(), mount.inner_text()
            assert 'Запуск тестов' in mount.inner_text() or 'Запускает тесты' in mount.inner_text(), mount.inner_text()
            assert 'cargo test --workspace' in mount.evaluate('m=>m.innerText+[...m.querySelectorAll("li")].map(e=>e.title).join()')
            wait("document.querySelector('#turn-activity').hidden")
            print('PASS: live activity, recent actions, timer and cleanup',flush=True)
            page.locator('#chat-mode').click()
            page.locator('#chat-mode-menu [data-mode="team"]').click()
            board=page.locator('#team-dialog')
            board.locator('textarea').first.fill('Подготовить каталог товаров и проверить фильтры')
            board.get_by_text('Параллельно',exact=True).click()
            for i,(prompt,path) in enumerate([('WORK_A','a.txt'),('WORK_B','b.txt'),('VERIFY','')]):
                board.locator('.team-fields select').nth(i).select_option('acp')
                board.get_by_label('Задание '+str(i+1),exact=True).fill(prompt)
                if path:
                    card=board.locator('article').nth(i)
                    card.locator('summary').click()
                    card.locator('.team-files').fill(path)
                    card.locator('summary').click()
            board.locator('.brain-body').evaluate('el=>el.scrollTop=0')
            board.screenshot(path='target/team086-editor.png')
            if desktop:=os.getenv('MECODE_TEST_DESKTOP'):
                windows=json.loads(subprocess.check_output([desktop,'list-windows','--app','mecode'],encoding='utf8'))
                items=windows.get('data',{})
                if isinstance(items,dict):items=items.get('windows',[])
                for item in items:
                    if item.get('pid')==proc.pid:
                        wid=item.get('window_id',item.get('id'))
                        if wid:
                            tree=json.loads(subprocess.run([desktop,'snapshot','--window-id',str(wid),'--compact','--max-depth','16'],capture_output=True,encoding='utf8').stdout)
                            print('Windows UIA',tree['ok'],tree.get('error',{}).get('code'),'Команда' in str(tree),flush=True)
            board.get_by_text('Проверить и запустить',exact=True).click()
            page.locator('.chat-confirm .send').click()
            wait("document.querySelectorAll('.team-running').length===2 || document.querySelector('#team-dialog .inline-error').textContent.length>0")
            assert board.locator('.team-running').count()==2,board.inner_text()
            wait("document.querySelectorAll('#turn-activity .turn-board').length===2")
            board.screenshot(path='target/team086-board.png')
            board.get_by_text('Пауза',exact=True).click()
            wait("document.querySelector('#team-title').textContent.includes('На паузе') || document.querySelector('.team-blocked')")
            print(board.inner_text(),flush=True)
            assert board.locator('.team-done').count()==2
            assert not (folder/'a.txt').exists()
            board.get_by_text('Продолжить',exact=True).click()
            page.locator('.chat-confirm .send').click()
            wait("document.querySelectorAll('.team-done').length===3 || document.querySelector('.team-blocked')")
            run=page.evaluate("async()=> (await settingInvoke('list_workflow_runs'))[0]")
            assert run['team']['tasks'][2]['result']['answer']=='RESULT_FINAL',run['error']
            board.get_by_text('Просмотреть изменения',exact=True).click()
            assert 'alpha' in board.locator('pre').inner_text()
            assert not (folder/'a.txt').exists()
            board.get_by_text('Применить к проекту',exact=True).click()
            page.locator('.chat-confirm .send').click()
            board.get_by_text('Перенесено · просмотр',exact=True).wait_for()
            assert (folder/'a.txt').read_text()=='alpha' and (folder/'b.txt').read_text()=='beta'
            print('PASS: parallel, pause, resume, handoff, preview, apply',flush=True)
            board.get_by_role("button", name="Закрыть").click()
            def start(instructions, **options):
                plan={'goal':'Test', 'tasks':[dict(role='Agent '+str(i),target='acp',instruction=x) for i,x in enumerate(instructions)],**options}
                return page.evaluate("team=>settingInvoke('start_team',{roomId:activeId,team})",plan)['id']
            def get(run_id):
                return page.evaluate("async id=>(await settingInvoke('list_workflow_runs')).find(r=>r.id===id)",run_id)
            def until(run_id,status):
                for _ in range(160):
                    item=get(run_id)
                    if item['status']==status:return item
                    if item['status']=='failed':raise RuntimeError(item['error'])
                    page.wait_for_timeout(200)
                raise AssertionError(str(item['status'])+' expected '+status)
            def command(run_id,action,index=None,payload=None):
                return page.evaluate("a=>settingInvoke('team_action',a)",dict(runId=run_id,action=action,index=index,payload=payload))
            def cancel(run_id):
                page.evaluate("runId=>settingInvoke('cancel_workflow',{runId})",run_id)
            leader=start(['LEADER_TEST','raw','raw'],leader=True)
            leader_run=until(leader,'paused')
            assert [x['instruction'] for x in leader_run['team']['tasks'][1:]]==['WORK_A','WORK_B'],leader_run['team']['log']
            assert leader_run['completed_steps']==1
            command(leader,'edit',1,dict(task=dict(role='Updated',target='acp',instruction='VERIFY')))
            command(leader,'move',1,dict(to=2))
            command(leader,'add',payload=dict(task=dict(role='Extra',target='acp',instruction='VERIFY')))
            assert get(leader)['team']['tasks'][2]['role']=='Updated'
            print('PASS: leader, approval pause, edit, move, add',flush=True)
            budget=start(['VERIFY','VERIFY'],max_tokens=1)
            assert until(budget,'paused')['completed_steps']==1
            command(budget,'limits',payload=dict(turns=3,tokens=0))
            page.evaluate("runId=>settingInvoke('resume_workflow',{runId})",budget)
            assert until(budget,'completed')['team']['turns']==2
            print('PASS: token budget and controlled continuation',flush=True)
            stop=start(['SLOW_TEST','VERIFY'])
            until(stop,'running')
            command(stop,'stop',0)
            stopped=until(stop,'failed')
            assert stopped['steps'][0]['status']=='canceled' and stopped['team']['turns']==1
            all_stop=start(['SLOW_TEST'])
            until(all_stop,'running')
            cancel(all_stop)
            assert until(all_stop,'canceled')['completed_steps']==0
            print('PASS: individual and whole-team stop',flush=True)
            browser.close()
    finally:
        if proc.poll() is None:proc.terminate()
        proc.wait(timeout=15)
