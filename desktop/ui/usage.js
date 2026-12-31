"use strict";
// A local day can be 23 or 25 hours. Use the calendar, not a 24h subtraction.
function usageEdges(period, today = new Date()) {
  return Array.from({length: period + 1}, (_, i) =>
    new Date(today.getFullYear(), today.getMonth(), today.getDate() - period + 1 + i).getTime());
}

// Границы считаем в календаре окна. Ядро возвращает готовые итоги,
// а для настроек — одни и те же дни на все три периода.
const usagePending = new Map();
function tokenReport(period, chart, rates) {
  const edges = usageEdges(period);
  const key = JSON.stringify([chart, edges, rates]);
  if (!usagePending.has(key)) {
    const labels = {...names};
    for (const [id, info] of providerInfo) if (info.name) labels[id] = info.name;
    const query = request('/api/tokens/summary', 'POST', {edges, labels, chart, rates})
      .finally(() => usagePending.delete(key));
    usagePending.set(key, query);
  }
  return usagePending.get(key);
}

async function loadTokenSummary(period, rates) {
  return (await tokenReport(period, false, rates)).periods[period];
}

const usagePeriods = [7, 30, 90];
let usageHistory = null;
async function loadUsageHistory() {
  usageHistory = await tokenReport(90, true);
  return usageHistory;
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

function usageChart(days, rows, first, {top, ticks}) {
  const count = days.length;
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
  const parts = day => stack.map(row => [row, day.parts[row.id]]).filter(([, tokens]) => tokens);
  for (const day of days) {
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
    const mark = node('span', '', short.format(days[i].edge));
    // На длинном отрезке последняя дата прижата к краю: по центру узкого столбца она вышла бы за график.
    if (i === count - 1 && count > 7) mark.className = 'usage-last';
    else mark.style.left = `${100 * (i + .5) / count}%`;
    axis.append(mark);
  }
  const start = days.findIndex(day => day.edge === first);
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
    const day = days[index], list = node('dl');
    for (const [row, tokens] of parts(day).sort((a, b) => b[1] - a[1])) {
      const line = node('div');
      line.dataset.slot = row.slot;
      line.append(node('dt', '', row.name), node('dd', '', usageShort(tokens)));
      list.append(line);
    }
    tip.replaceChildren(node('span', '', long.format(day.edge)), node('strong', '', day.total ? tr`${usageShort(day.total)} токенов` : tr('Ответов не было')), list);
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

function usageContent({days, periods, first}, period) {
  const summary = periods[period];
  if (!summary.turns) return [node('p', 'usage-empty', first === null ? tr('Расход появится здесь после первого ответа агента.') : tr('За этот период ответов не было.'))];
  const rows = summary.rows.map(row => ({
    ...row, title:row.model, name:row.model ? usageModelName(row.agent, row.model) : tr('Модель не указана')
  })), notes = [];
  if (summary.cached) notes.push(tr('Кэш — это переписка, которую модель перечитывает на каждом шаге. Он стоит намного дешевле нового текста, поэтому большие числа здесь обычны.'));
  if (summary.estimated) notes.push(usageGuess(summary));
  const chart = usageChart(days.slice(-period), rows, first, summary.scale), table = usageTable(summary, rows);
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
