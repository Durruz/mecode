"""Check real computed theme contrast and viewport sizing, offline in Chromium."""
from pathlib import Path
from urllib.parse import unquote,urlsplit
from playwright.sync_api import sync_playwright
import sys
ui=Path(sys.argv[1]).resolve() if len(sys.argv)>1 else Path(__file__).resolve().parents[1] / "ui"
def lum(hex):
    h=hex.lstrip('#');h=''.join(c*2 for c in h) if len(h)==3 else h
    rgb=[int(h[i:i+2],16)/255 for i in (0,2,4)]
    rgb=[x/12.92 if x<=.04045 else ((x+.055)/1.055)**2.4 for x in rgb]
    return sum(c*k for c,k in zip(rgb,[.2126,.7152,.0722]))
def ratio(a,b):
    l,h=sorted([lum(a),lum(b)]);return (h+.05)/(l+.05)
with sync_playwright() as pw:
    browser=pw.chromium.launch(channel='chrome',headless=True)
    page=browser.new_page(viewport={'width':1280,'height':800})
    def assets(route):
        u=urlsplit(route.request.url); p=(ui/(unquote(u.path).lstrip('/') or 'index.html')).resolve()
        if u.netloc=='mecode.test' and p.is_relative_to(ui) and p.is_file():return route.fulfill(path=p)
        route.abort()
    page.route('**/*',assets);page.goto('http://mecode.test/',wait_until='domcontentloaded')
    cases=[(d,m,'default') for d,ms in [('orbit',['dark','light']),('studio',['dark']),('paper',['light']),('focus',['dark','light']),('terminal',['dark'])] for m in ms]+[('classic',m,p) for m in ['light','dark'] for p in ['default','nord','dracula','solarized','gruvbox','catppuccin']]
    for design,mode,palette in cases:
        page.evaluate('''([d,m,p])=>{let ds=document.documentElement.dataset;ds.design=d;ds.mode=m;ds.palette=p;document.documentElement.style.colorScheme=m}''',[design,mode,palette])
        v=page.evaluate('''() => {let s=getComputedStyle(document.documentElement);let vars=['page','panel','raised','hover','selected','text','body','muted','accent','accent-ink','accent-hover','warning','line','line-strong'];return Object.fromEntries(vars.map(v=>[v,s.getPropertyValue('--'+v).trim()]))}''')
        bad=[(fg,bg,round(ratio(v[fg],v[bg]),2)) for fg in ['text','body','muted','accent','accent-hover','warning'] for bg in ['page','panel','raised','hover','selected'] if ratio(v[fg],v[bg])<4.5]
        if ratio(v['accent'],v['accent-ink'])<4.5:bad.append(('accent-ink','accent',round(ratio(v['accent'],v['accent-ink']),2)))
        assert not bad, (design,mode,palette,bad)
        print('PASS contrast',design,mode,palette)
    page.evaluate("chooseDesign('orbit')")
    for width,height in [(1280,800),(860,700),(390,640),(640,390)]:
        page.set_viewport_size({'width':width,'height':height})
        for scale in [0.9,1,1.25,1.5]:
            page.evaluate('z=>document.documentElement.style.zoom=z',scale)
            b=page.evaluate('''()=>{let h=document.documentElement,b=document.body;return {height:innerHeight,body:b.getBoundingClientRect().height,scroll:h.scrollHeight,footer:document.querySelector('.statusbar').getBoundingClientRect().bottom}}''')
            assert abs(b['body']-height)<=1 and abs(b['footer']-height)<=1 and b['scroll']<=height+1,(width,height,scale,b)
        print('PASS zoom shell',width,height)
    page.evaluate("document.documentElement.style.zoom='1'")
    dot=page.locator('#connection .status-dot'); label=page.locator('#connection')
    for online in [False,True]:
        label.evaluate('(e,on)=>e.classList.toggle("online",on)',online)
        assert dot.evaluate('e=>getComputedStyle(e).backgroundColor')==label.evaluate('e=>getComputedStyle(e).color')
    print('PASS semantic status dot')
    browser.close()
