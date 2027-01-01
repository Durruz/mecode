"""Run on an isolated desktop with a copied baseline or current test executable."""
import json, statistics, sys
from pathlib import Path
import browser_smoke
from shtab_smoke import wait_for, track, find_handle, _user, SW_MINIMIZE

def check(page, folder, url):
    state = sys.argv[1]
    wait_for(page, "typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить",exact=True).click()
    tile=page.locator("#nav-shtab")
    tile.click()
    page.locator("#shtab-tab-tasks").click()
    page.wait_for_timeout(800)
    data = page.evaluate("""async() => {
      const receive = mecodeShtab.receive, bytes = x => new TextEncoder().encode(JSON.stringify(x)).length;
      let start, eventBytes;
      mecodeShtab.receive = e => {
        if(e.type==='shtab_changed'){ start=performance.now(); eventBytes=bytes(e); }
        return receive(e);
      };
      let s=await request('/api/shtab'), times=[];
      for(let i=0;i<30;i++){
        const title='Measure '+i;
        start=null;
        s=await request('/api/shtab','PUT',{revision:s.revision,tasks:[{id:'bench',title,status:'queued'}]});
        for(let j=0;j<150&&document.querySelector('.shtab-task-title')?.value!==title;j++)
          await new Promise(resolve=>setTimeout(resolve,10));
        if(!start||document.querySelector('.shtab-task-title')?.value!==title)throw Error('Missing update '+i);
        await new Promise(requestAnimationFrame);
        times.push(performance.now()-start);
      }
      return {times,eventBytes,snapshot:bytes(s)};
    }""")
    data['median']=statistics.median(data['times'])
    if state=='hidden':
        assert _user.ShowWindow(find_handle(True),SW_MINIMIZE)
    if state=='closed':
        tile.click()
        page.locator("#shtab-panel").wait_for(state="hidden")
    page.wait_for_timeout(1000)
    requests=track(page)
    messages=[]
    page.on("request",lambda req:messages.append(1) if req.method=="POST" and "/messages" in req.url else None)
    print(state,data,flush=True)
    page.wait_for_timeout(600000)
    data.update(requests=requests, messages=len(messages))
    Path(f"target/full/{sys.argv[2]}-{state}.json").write_text(json.dumps(data))
    print(state,len(requests),len(messages),flush=True)

browser_smoke.check=check
browser_smoke.run()
