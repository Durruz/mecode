"use strict";
// A local day can be 23 or 25 hours. Use the calendar, not a 24h subtraction.
function usageEdges(period, today = new Date()) {
  return Array.from({length: period + 1}, (_, i) =>
    new Date(today.getFullYear(), today.getMonth(), today.getDate() - period + 1 + i).getTime());
}

function dailySummary(rows, edges, labelFor) {
  const days = new Map(), groups = new Map(), providersByName = new Map();
  const fmt = new Intl.DateTimeFormat(uiLocale, {day:'2-digit', month:'2-digit'});
  const result = {days, groups, total:0, input:0, output:0, cached:0, turns:0, estimated:0};
  rows.forEach(({providers}, i) => {
    const day = {label:fmt.format(edges[i]), total:0, groups:new Map()};
    days.set(edges[i], day);
    for (const [id, provider] of Object.entries(providers)) {
      const u = provider.usage;
      result.input += u.input_tokens;
      result.output += u.output_tokens;
      result.cached += u.cache_read_tokens;
      result.turns += u.turns;
      result.estimated += u.estimated_turns;
      const name = provider.label || labelFor(id) || id;
      providersByName.set(name,(providersByName.get(name)||0)+u.input_tokens+u.output_tokens);
      day.total += u.input_tokens + u.output_tokens;
      for (const [model, item] of Object.entries(provider.models)) {
        const key = JSON.stringify([id, model]);
        const group = groups.get(key) || {key, agent:id, provider:name, model, total:0, cached:0, turns:0, helped:0, estimated:false};
        group.total += item.tokens;
        for (const field of ['cached', 'turns', 'helped']) group[field] += item[field] || 0;
        group.estimated ||= item.estimated;
        groups.set(key, group);
        day.groups.set(key, item.tokens);
      }
    }
    result.total += day.total;
  });
  result.groupList = [...groups.values()].sort((a,b)=>b.total-a.total);
  result.providerList = [...providersByName].sort((a,b)=>b[1]-a[1]);
  return result;
}

const usagePending = new Map();
function loadTokenSummary(period) {
  // The server accepts 7, 30 or 90 days. Slice the last local calendar day
  // before aggregating, so input and output rates use only today's tokens.
  const edges = usageEdges(period === 1 ? 7 : period);
  if (period === 1) {
    return request('/api/tokens/daily', 'POST', edges).then(rows =>
      dailySummary(rows.slice(-1), edges.slice(-2), id => providerInfo.get(id)?.name || names[id]));
  }
  const key = edges.join(',');
  if (!usagePending.has(key)) {
    const query = request('/api/tokens/daily', 'POST', edges)
      .then(rows => dailySummary(rows, edges, id => providerInfo.get(id)?.name || names[id]))
      .finally(() => usagePending.delete(key));
    usagePending.set(key, query);
  }
  return usagePending.get(key);
}

// ---- Расход токенов: один вид для настроек и статистики ----
// Сразу берём 90 дней и режем их на месте: период переключается без запроса и без прыжков страницы.
const usagePeriods = [7, 30, 90];
let usageHistory = null;
async function loadUsageHistory() {
  const edges = usageEdges(90);
  const rows = await request('/api/tokens/daily', 'POST', edges);
  const labelFor = id => providerInfo.get(id)?.name || names[id];
  const slice = period => dailySummary(rows.slice(-period), edges.slice(-(period + 1)), labelFor);
  const whole = slice(90);
  const first = [...whole.days].find(([, day]) => day.total);
  usageHistory = {slice, paint: usagePaint(whole.groupList), first: first ? first[0] : null};
  return usageHistory;
}

// Цвет закреплён за моделью на все 90 дней, поэтому смена периода не перекрашивает график. Первые модели Claude и Codex
// берут цвета своих агентов, остальные — свободные. Кому цвета не хватило и кто не назвал модель, тот серый.
function usagePaint(groups) {
  const own = {claude: [1, 3], codex: [2, 4]}, spare = [5, 6, 3, 4], taken = new Set(), paint = new Map();
  for (const {key, agent, model} of groups) {
    const slot = model ? [...(own[agent] || []), ...spare].find(n => !taken.has(n)) : 0;
    if (slot) taken.add(slot);
    paint.set(key, slot || 0);
  }
  return paint;
}
// Линии шкалы стоят на круглых числах, их не больше четырёх. Самый высокий день занимает почти всю высоту.
function usageScale(peak) {
  const power = 10 ** Math.floor(Math.log10(Math.max(1, peak)));
  const step = [.25, .5, 1, 2, 2.5, 5].map(n => n * power).find(n => Number.isInteger(n) && peak / n <= 4) || 1;
  const top = Math.max(peak, step) * 1.05;
  return {top, ticks: Array.from({length: Math.floor(top / step) + 1}, (_, i) => i * step)};
}
function usageModelName(agent, id) {
  const known = typeof modelEntry === 'function' && id && modelEntry(agent, id)?.name;
  if (known) return known;
  const word = text => text[0].toUpperCase() + text.slice(1);
  const claude = /^claude-([a-z]+)-(\d+)(?:-(\d{1,2}))?(?:-\d{8})?$/.exec(id);
  if (claude) return `${word(claude[1])} ${claude[2]}${claude[3] ? '.' + claude[3] : ''}`;
  const gpt = /^gpt-([\d.]+)(?:-(.+))?$/.exec(id);
  if (gpt) return `GPT-${gpt[1]}${gpt[2] ? ' ' + gpt[2].split('-').map(word).join(' ') : ''}`;
  return id;
}
const usageShort = value => new Intl.NumberFormat(uiLocale, {notation:'compact', maximumFractionDigits:1}).format(value);
const usageFull = value => value.toLocaleString(uiLocale);
function usageShare(part, whole) {
  const percent = value => new Intl.NumberFormat(uiLocale, {style:'percent', maximumFractionDigits:1}).format(value);
  const share = whole ? part / whole : 0;
  return share && share < .001 ? `<${percent(.001)}` : percent(share);
}
const usageReplies = count => `${usageFull(count)} ${tr.count(count, 'ответ|ответа|ответов')}`;

// Модели без названия — одна строка: провайдер не прислал расход, и сколько их было, важнее, чем чьи они.
function usageRows(summary, paint) {
  const rows = [], blank = {keys:[], total:0, cached:0, turns:0, helped:0, estimated:false}, unknown = {...blank, name:tr('Модель не указана'), slot:0, keys:[]};
  for (const group of summary.groupList) {
    const row = group.model ? {...blank, name:usageModelName(group.agent, group.model), title:group.model, provider:group.provider, slot:paint.get(group.key) || 0, keys:[]} : unknown;
    row.keys.push(group.key);
    for (const field of ['total', 'cached', 'turns', 'helped']) row[field] += group[field];
    row.estimated ||= group.estimated;
    if (group.model) rows.push(row);
  }
  return unknown.keys.length ? [...rows, unknown] : rows;
}

const usageGuess = summary => tr`≈ ${usageReplies(summary.estimated)} без точных данных от провайдера: расход оценён по длине текста.`;

function usageFacts(summary) {
  const facts = node('dl', 'usage-facts');
  for (const [label, value, hint] of [
    [tr('Всего токенов'), summary.total, usageReplies(summary.turns)],
    [tr('Новый текст'), summary.input - summary.cached, tr('прочитан впервые')],
    [tr('Из кэша'), summary.cached, tr`${usageShare(summary.cached, summary.total)} от всего`],
    [tr('Ответы'), summary.output, tr('написано агентами')]
  ]) {
    const cell = node('div'), number = node('dd', '', (summary.estimated === summary.turns ? '≈ ' : '') + usageShort(value));
    number.title = usageFull(value);
    cell.append(node('dt', '', label), number, node('small', '', hint));
    facts.append(cell);
  }
  return facts;
}

function usageChart(summary, rows, first) {
  const days = [...summary.days], count = days.length, {top, ticks} = usageScale(Math.max(...days.map(([, day]) => day.total)));
  const date = options => new Intl.DateTimeFormat(uiLocale, options);
  const short = date({day:'numeric', month:'short'}), long = date({weekday:'long', day:'numeric', month:'long'});
  const chart = node('div', 'usage-chart'), plot = node('div', 'usage-plot'), columns = node('div', 'usage-days'), axis = node('div', 'usage-axis');
  const tip = node('div', 'usage-tip');
  tip.setAttribute('role', 'status');
  tip.hidden = true;
  for (const value of ticks) {
    const line = node('span', 'usage-line');
    line.style.bottom = `${100 * value / top}%`;
    line.append(node('span', '', value ? usageShort(value) : '0'));
    plot.append(line);
  }
  const stack = [...rows].sort((a, b) => (a.slot || 9) - (b.slot || 9));
  const parts = day => stack.map(row => [row, row.keys.reduce((sum, key) => sum + (day.groups.get(key) || 0), 0)]).filter(([, tokens]) => tokens);
  for (const [, day] of days) {
    const column = node('div', 'usage-day');
    const all = parts(day), visible = all.filter(([, tokens]) => tokens / top > .006);
    for (const [row, tokens] of visible.length ? visible : all.slice(0, 1)) {
      const slice = node('span');
      slice.dataset.slot = row.slot;
      slice.style.setProperty('--size', `${100 * tokens / top}%`);
      column.append(slice);
    }
    columns.append(column);
  }
  // Под каждым днём недели своя дата, на длинном отрезке — каждая пятая или пятнадцатая, считая от сегодня.
  const every = count <= 7 ? 1 : Math.round(count / 6);
  for (let i = count - 1; i >= 0; i -= every) {
    const mark = node('span', '', short.format(days[i][0]));
    // На длинном отрезке последняя дата прижата к краю: по центру узкого столбца она вышла бы за график.
    if (i === count - 1 && count > 7) mark.className = 'usage-last';
    else mark.style.left = `${100 * (i + .5) / count}%`;
    axis.append(mark);
  }
  const start = days.findIndex(([edge]) => edge === first);
  if (start / count > .35) {
    const empty = node('p', 'usage-before');
    empty.append(node('span', '', tr`До ${date({day:'numeric', month:'long'}).format(first)} записей нет`));
    empty.style.width = `${100 * start / count}%`;
    plot.append(empty);
  }
  let active = -1;
  function show(index) {
    if (index === active) return;
    columns.children[active]?.removeAttribute('data-active');
    active = index;
    tip.hidden = index < 0;
    if (index < 0) return;
    columns.children[index].dataset.active = '';
    const [edge, day] = days[index], list = node('dl');
    for (const [row, tokens] of parts(day).sort((a, b) => b[1] - a[1])) {
      const line = node('div');
      line.dataset.slot = row.slot;
      line.append(node('dt', '', row.name), node('dd', '', usageShort(tokens)));
      list.append(line);
    }
    tip.replaceChildren(node('span', '', long.format(edge)), node('strong', '', day.total ? tr`${usageShort(day.total)} токенов` : tr('Ответов не было')), list);
    const at = (index + .5) / count;
    tip.style.left = at < .5 ? `calc(${100 * at}% + 18px)` : 'auto';
    tip.style.right = at < .5 ? 'auto' : `calc(${100 * (1 - at)}% + 18px)`;
  }
  const under = event => {
    const box = columns.getBoundingClientRect();
    show(Math.max(0, Math.min(count - 1, Math.floor((event.clientX - box.left) / box.width * count))));
  };
  plot.tabIndex = 0;
  plot.setAttribute('role', 'group');
  plot.setAttribute('aria-label', tr('Токены по дням. Стрелки влево и вправо выбирают день'));
  columns.onpointermove = columns.onpointerdown = under;
  columns.onpointerleave = () => show(document.activeElement === plot && plot.matches(':focus-visible') ? active : -1);
  plot.onblur = () => show(-1);
  plot.onkeydown = event => {
    const from = active < 0 ? count : active;
    const next = {ArrowLeft:from - 1, ArrowRight:from + 1, Home:0, End:count - 1}[event.key];
    if (event.key === 'Escape' && active >= 0) { event.stopPropagation(); event.preventDefault(); return show(-1); }
    if (next === undefined) return;
    event.preventDefault();
    show(Math.max(0, Math.min(count - 1, next)));
  };
  plot.append(columns, tip);
  chart.append(plot, axis);
  return chart;
}

function usageTable(summary, rows) {
  const table = node('table', 'usage-models'), head = node('tr'), body = node('tbody');
  for (const label of [tr('Модель'), '', tr('Токены'), tr('Доля')]) {
    const cell = node(label ? 'th' : 'td', '', label);
    if (label) cell.scope = 'col';
    head.append(cell);
  }
  for (const row of rows) {
    const line = node('tr'), name = node('th'), bar = node('td', 'usage-bar'), track = node('span'), fill = node('span');
    const work = [row.turns && usageReplies(row.turns), row.helped && tr`помогала в ${usageFull(row.helped)} ${tr.count(row.helped, 'ответе|ответах|ответах')}`];
    line.dataset.slot = row.slot;
    name.scope = 'row';
    name.title = row.title || tr('Провайдер не сообщил ни модель, ни расход');
    name.append(node('strong', '', row.name), node('small', '', [row.provider, ...work].filter(Boolean).join(' · ')));
    fill.style.width = `${100 * row.total / Math.max(1, summary.total)}%`;
    track.append(fill);
    bar.append(track);
    const tokens = node('td', '', (row.estimated ? '≈ ' : '') + usageShort(row.total));
    tokens.title = usageFull(row.total);
    line.append(name, bar, tokens, node('td', '', usageShare(row.total, summary.total)));
    body.append(line);
  }
  const top = node('thead');
  top.append(head);
  table.append(top, body);
  return table;
}

function usageContent({slice, paint, first}, period) {
  const summary = slice(period);
  if (!summary.turns) return [node('p', 'usage-empty', first === null ? tr('Расход появится здесь после первого ответа агента.') : tr('За этот период ответов не было.'))];
  const rows = usageRows(summary, paint), notes = [];
  if (summary.cached) notes.push(tr('Кэш — это переписка, которую модель перечитывает на каждом шаге. Он стоит намного дешевле нового текста, поэтому большие числа здесь обычны.'));
  if (summary.estimated) notes.push(usageGuess(summary));
  const chart = usageChart(summary, rows, first), table = usageTable(summary, rows);
  // Модель под указателем видна на графике отдельно от остальных.
  const single = slot => { for (const slice of chart.querySelectorAll('.usage-day > span')) slice.toggleAttribute('data-off', slot !== null && slice.dataset.slot !== slot); };
  for (const line of table.tBodies[0].rows) {
    line.onpointerenter = () => single(line.dataset.slot);
    line.onpointerleave = () => single(null);
  }
  return [usageFacts(summary), chart, table, ...notes.map(text => node('p', 'usage-note', text))];
}

// tabsHost — место для выбора периода вне карточки, например строка заголовка в настройках.
async function renderTokenUsage(area, tabsHost = null) {
  const saved = Number(localStorage.getItem('mecode.usagePeriod'));
  let period = usagePeriods.includes(saved) ? saved : usagePeriods[0];
  const view = node('div', 'usage-view'), tabs = node('div', 'stats-tabs');
  tabs.setAttribute('role', 'group');
  tabs.setAttribute('aria-label', tr('Период расхода токенов'));
  const draw = () => view.replaceChildren(...usageContent(usageHistory, period));
  for (const days of usagePeriods) {
    const tab = node('button', 'stats-tab', `${days} ${tr.count(days, 'день|дня|дней')}`);
    tab.type = 'button';
    tab.setAttribute('aria-pressed', String(days === period));
    tab.onclick = () => {
      period = days;
      localStorage.setItem('mecode.usagePeriod', String(days));
      for (const other of tabs.children) other.setAttribute('aria-pressed', String(other === tab));
      if (usageHistory) draw();
    };
    tabs.append(tab);
  }
  if (tabsHost) tabsHost.replaceChildren(tabs);
  area.replaceChildren(...(tabsHost ? [view] : [tabs, view]));
  if (usageHistory) draw();
  else view.append(node('p', 'usage-empty', connected ? tr('Загружаем расход токенов…') : tr('Локальный сервер недоступен.')));
  if (!connected) return;
  try {
    await loadUsageHistory();
    if (view.isConnected) draw();
  } catch (error) {
    if (!view.isConnected || usageHistory) return;
    const retry = node('button', 'bb-button', tr('Повторить'));
    retry.type = 'button';
    retry.onclick = () => void renderTokenUsage(area, tabsHost);
    view.replaceChildren(node('p', 'usage-empty', tr`Не удалось загрузить расход токенов: ${errorText(error)}`), retry);
  }
}
