"use strict";

// One selector for the top-bar views and the inspector's own tools.
function inspectorGlyph(name) {
  const icons = {
    back:'m14 5-7 7 7 7m-7-7h14', forward:'m10 5 7 7-7 7m7-7H3',
    reload:'M20 5v5h-5m5 0a8 8 0 1 0-1 7', close:'m6 6 12 12M18 6 6 18', up:'m5 14 7-7 7 7M12 7v14',
    play: 'M6 4v16l13-8z', stop: 'M5 5h14v14H5z', external:'M14 4h6v6m0-6L10 14m0-9H5a1 1 0 0 0-1 1v13a1 1 0 0 0 1 1h13a1 1 0 0 0 1-1v-5',
    note:'M20 14a3 3 0 0 1-3 3H9l-5 4V6a3 3 0 0 1 3-3h10a3 3 0 0 1 3 3zM8 8h8M8 12h5',
    plan:'M9 6h11M9 12h11M9 18h11M3 6l1 1 2-3M3 12l1 1 2-3M3 18l1 1 2-3',
    accept:'M4 13l5 5L20 6', edit:'M14 5l5 5M4 20l5-1L21 7l-4-4L5 15z',
    palette:'M12 3a9 9 0 1 0 0 18c1.6 0 2-1 1.6-2.2-.5-1.6.5-2.8 2.2-2.8H18a3 3 0 0 0 3-3c0-5.5-4-10-9-10zM7.5 11.5h.01M10 7.5h.01M14.5 7.5h.01',
    check:'M9 3h6v4H9zM8 5H5v16h14V5h-3M8 13l3 3 5-6',
    terminal:'M4 5l7 7-7 7m9-1h7', changes:'M6 3v12m0 0a3 3 0 1 0 .01 0M18 3a3 3 0 1 0 .01 0M18 9q0 7-10 7',
  };
  const svg = document.createElementNS('http://www.w3.org/2000/svg','svg');
  for(const [key,value] of Object.entries({viewBox:'0 0 24 24',width:16,height:16,fill:'none',stroke:'currentColor','stroke-width':1.8,'stroke-linecap':'round','stroke-linejoin':'round','aria-hidden':'true'})) svg.setAttribute(key,value);
  const path = document.createElementNS(svg.namespaceURI,'path');path.setAttribute('d',icons[name] || icons.check);svg.append(path);return svg;
}
function inspectorHeading(icon,title) {
  const head = node('div','ins-heading');head.append(inspectorGlyph(icon),node('h3','',title));return head;
}
function syncInspectorSection(current) {
  const view = current.startsWith('viewer:') ? 'browse' : current;
  const host = $('inspector');
  const dropdown = $('inspector-section');
  if (!dropdown.options.length) {
    for (const [title,views] of [[tr('Проект'),['project-files','tasks','preview','review','changes']],[tr('Инструменты'),['activity','workspace','files','terminal','browse','plugins']]]) {
      const group = node('optgroup');group.label=title;
      for(const id of views) group.append(new Option(toolTitles[id],id));
      dropdown.append(group);
    }
    dropdown.addEventListener('change',()=>selectPanel(dropdown.value));
    const plugins = $('plugins-panel-toggle');
    const sync = () => {dropdown.querySelector('[value="plugins"]').hidden = plugins.hidden;};
    new MutationObserver(sync).observe(plugins,{attributes:true,attributeFilter:['hidden']});sync();
  }
  if (host.dataset.section === view) return;
  host.dataset.section = view;
  dropdown.value = view;
  const id = {review:'open-run-review',preview:'open-preview','project-files':'open-project-files',tasks:'open-tasks'}[view];
  const glyph = document.querySelector(id ? `#${id} svg` : `.workspace-toolbar [data-panel="${view}"] svg`);
  $('inspector-symbol').replaceChildren(glyph ? glyph.cloneNode(true) : inspectorGlyph('check'));
}
