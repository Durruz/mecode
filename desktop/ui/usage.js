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
        const group = groups.get(key) || {key, provider:name, model, total:0, estimated:false};
        group.total += item.tokens;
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

function usageDetails(summary) {
  const details = node('details', 'usage-details');
  details.append(node('summary', '', tr`По моделям · ${summary.groups.size}`));
  const table = node('table');
  const line = (values, tag) => {
    const row = node('tr');
    values.forEach(text => row.append(node(tag, '', text)));
    table.append(row);
  };
  line([tr('Провайдер и модель'), tr('Токены'), tr('Доля')], 'th');
  for (const g of summary.groupList) {
    line([[g.provider,g.model].filter(Boolean).join(' · '), `${g.estimated?'≈ ':''}${g.total.toLocaleString(uiLocale)}`,
      `${(100*g.total/Math.max(1,summary.total)).toFixed(1)}%`], 'td');
  }
  details.append(table);
  return details;
}
