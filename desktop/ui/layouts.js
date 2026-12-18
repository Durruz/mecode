'use strict';
const workDesigns = {
  classic:['Mecode','Исходный вид и ваша палитра'],
  orbit:['Orbit','Ночной пейзаж и чат'],
  studio:['Studio','Инструменты и изменения Git'],
  paper:['Paper','Светлая тема и вкладки чатов']
};
function savedDesign() {
  const key=localStorage.getItem('mecode.design');
  return Object.hasOwn(workDesigns,key) ? key : 'classic';
}
function layoutKey(name) {
  const key=savedDesign();
  return `mecode.panel.${name}`+(key==='classic'?'':'.'+key);
}
function panelDefault(name) {
  const design=savedDesign();
  return (name==='sidebar' ? !['paper','studio'].includes(design) : design==='studio')?'open':'closed';
}
function chooseDesign(key) {
  if(!Object.hasOwn(workDesigns,key)) return;
  localStorage.setItem('mecode.design',key);
  applySettingsPreferences();
  for(const id of ['sidebar','inspector']) syncPanelLayout($(id));
  if(key==='studio' && ['activity','events'].includes(panel)) selectPanel('changes');
  else if(panel==='preview' && $('inspector').inert) window.dispatchEvent(new Event('mecode-preview-panel-closed'));
  else if(!$('inspector').inert) renderContext();
  updatePaperTabs();
  window.dispatchEvent(new Event('resize'));
  document.querySelectorAll('[data-design-choice]').forEach(b=>b.setAttribute('aria-pressed',String(key===b.dataset.designChoice)));
}
function designPicker() {
  const row=node('div','design-options');
  for(const [key,[name,label]] of Object.entries(workDesigns)) {
    const b=settingsButton('',()=>chooseDesign(key),'design-choice');
    b.dataset.designChoice=key;
    b.setAttribute('aria-pressed',String(savedDesign()===key));
    b.append(node('span','design-preview'),node('strong','',name),node('small','',label));
    row.append(b);
  }
  return bbCard('Рабочее пространство',row,node('p','design-hint','Для своей темы и палитры выберите Mecode. Смена дизайна не сбрасывает ваши цвета.'));
}
function readPaperTabs() {
  try {const ids=JSON.parse(localStorage.getItem('mecode.paper.tabs'));if(Array.isArray(ids))return [...new Set(ids.filter(id=>typeof id==='string'))];} catch {}
  return [];
}
let paperIds=readPaperTabs(), lastPaperState='';
function updatePaperTabs() {
  const bar=$('paper-tabs');
  if(!bar || savedDesign()!=='paper')return;
  if(activeId && rooms.has(activeId) && !paperIds.includes(activeId)) paperIds.push(activeId);
  const ids=paperIds.filter(id=>rooms.has(id));
  const sig=JSON.stringify([activeId,ids.map(id=>[id,rooms.get(id).title])]);
  if(lastPaperState===sig)return;
  lastPaperState=sig;
  localStorage.setItem('mecode.paper.tabs',JSON.stringify(paperIds));
  const list=node('div','paper-list');
  for(const id of ids){
    const room=rooms.get(id), title=room.title || 'Новый чат';
    const tab=node('div','paper-tab');
    const open=settingsButton(title,()=>selectRoom(id),'paper-open');
    open.title=[title,room.workspace].filter(Boolean).join(' · ');
    if(id===activeId) open.setAttribute('aria-current','page');
    const close=settingsButton('×',()=>{
      const pos=ids.indexOf(id);
      paperIds=paperIds.filter(x=>x!==id);
      if(activeId===id) selectRoom(ids[pos+1]||ids[pos-1]||null);
      else updatePaperTabs();
    },'paper-close');
    close.title='Закрыть вкладку: '+title;
    close.setAttribute('aria-label',close.title);
    tab.append(open,close); list.append(tab);
  }
  const plus=settingsButton('+',openNewChatDraft,'paper-plus');plus.title='Новый чат';plus.setAttribute('aria-label',plus.title);
  bar.replaceChildren(list,plus);
  list.querySelector('[aria-current]')?.parentElement.scrollIntoView({block:'nearest',inline:'nearest'});
}
function initWorkDesigns(){
  const tabs=node('nav','paper-tabs');tabs.id='paper-tabs';tabs.setAttribute('aria-label','Вкладки чатов');
  const brand=document.querySelector('.brand');brand.after(tabs);
  const picker=settingsButton('',()=>openSettings('appearance'),'icon-button design-switch');
  picker.title='Дизайн рабочего пространства';picker.setAttribute('aria-label',picker.title);
  picker.append(node('span','design-icon'));brand.after(picker);
  const tools=node('nav','studio-rail');tools.setAttribute('aria-label','Инструменты Studio');
  for(const id of ['new-room','open-project-files','open-changes','open-run-review','open-tasks','open-preview','terminal','sidebar-settings-toggle']) {
    const terminal=id==='terminal';
    const source=terminal?document.querySelector('button[data-panel=terminal]'):$(id);
    const button=settingsButton('',()=>{
      if(!terminal)return source.click();
      setPanelVisibility($('inspector'),true,button);selectPanel('terminal');
    },'icon-button studio-action');
    const title=source.title || source.getAttribute('aria-label') || source.textContent.trim();
    button.title=title;button.setAttribute('aria-label',title);button.dataset.command=id;
    const icon=source.querySelector('svg');
    if(icon)button.append(icon.cloneNode(true));else button.textContent=terminal?'>_':'⚙';
    const refresh=()=>{button.disabled=source.disabled;button.setAttribute('aria-pressed',source.getAttribute('aria-expanded')||source.getAttribute('aria-pressed')||'false');};
    new MutationObserver(refresh).observe(source,{attributes:true,attributeFilter:['disabled','aria-expanded','aria-pressed']});refresh();tools.append(button);
  }
  document.querySelector('.shell').before(tools);
  updatePaperTabs();
}
