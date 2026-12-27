"use strict";

function agentTotals(days, period) {
  const groups = new Map();
  for (const {providers} of days.slice(-period)) {
    for (const [id, {label, usage}] of Object.entries(providers)) {
      const row = groups.get(id) || {id, input:0, output:0, read:0, write:0, turns:0, estimates:0};
      row.label = label || row.label;
      row.input += usage.input_tokens;
      row.output += usage.output_tokens;
      row.read += usage.cache_read_tokens || 0;
      row.write += usage.cache_write_tokens || 0;
      row.turns += usage.turns;
      row.estimates += usage.estimated_turns || 0;
      groups.set(id, row);
    }
  }
  return [...groups.values()].sort((a,b) => (b.input+b.output)-(a.input+a.output));
}

function agentCharge(row, rates) {
  if (!Array.isArray(rates) || rates.length !== 4 ||
      !rates.every(n => Number.isFinite(n) && n >= 0)) return null;
  const [input, output, read, write] = rates;
  const raw = Math.max(0, row.input - row.read - row.write);
  return (raw*input + row.output*output + row.read*read + row.write*write)/1e6;
}

function monitorMetric(label, percent, description) {
  const tile = node("div","monitor-tile");
  const meter = node("progress");
  meter.max = 100;
  meter.setAttribute("aria-label", label);
  const known = Number.isFinite(percent);
  meter.value = known ? percent : 0;
  meter.hidden = !known;
  tile.append(node("span","",label),node("strong","",known ? Math.round(percent)+" %" : tr("Нет данных")),meter,
    node("small","", description || ""));
  return tile;
}

function drawHardware(grid, sample) {
  const ram = (label, memory) => {
    const gib = n => (n/1024).toLocaleString(uiLocale,{maximumFractionDigits:1});
    return memory?.[1] ? monitorMetric(label,100*memory[0]/memory[1],gib(memory[0])+tr(" из ")+gib(memory[1])+tr(" ГиБ"))
      : monitorMetric(label,null);
  };
  grid.replaceChildren(monitorMetric(tr("Процессор"),sample.cpu,tr("Все ядра")),ram(tr("Память"),sample.ram));
  for (const gpu of sample.gpus.length ? sample.gpus : [{name:tr("NVIDIA недоступна")}]) {
    grid.append(monitorMetric(tr("Видеокарта"),gpu.load,gpu.name),ram(tr("Видеопамять"),gpu.memory));
  }
}

function openMonitor() {
  const dialog = node("dialog","brain monitor");
  dialog.id = "monitor";
  dialog.setAttribute("aria-label",tr("Ресурсы и расходы"));
  const btn = (label,fn) => settingsButton(label,fn,"bb-button");
  const hint = text => node("p","brain-scope",text);
  const head = node("div","brain-head"), body = node("div","brain-body");
  const grid = node("div","monitor-grid"), status = hint(tr("Измеряю загрузку компьютера…"));
  const queue = node("div","monitor-flex"), activity = node("strong","",tr("Загрузка…"));
  const limit = node("input");
  limit.type="number"; limit.min="1"; limit.max="64"; limit.step="1";
  limit.placeholder=tr("Без лимита"); limit.disabled=true;
  const feedback = hint(tr("Снижение лимита не прерывает активные ходы."));
  feedback.setAttribute("role","status");
  const apply = btn(tr("Сохранить"), async () => {
    if (!limit.reportValidity()) return;
    apply.disabled=true;
    try {
      await saveCoreSettings({max_concurrent_agents:limit.value==="" ? null : limit.valueAsNumber});
      feedback.textContent=tr("Лимит сохранён для всех чатов. Активные ходы продолжатся.");
    } catch (e) {feedback.textContent=errorText(e);}
    finally {apply.disabled=false;}
  });
  apply.disabled=true;
  queue.append(activity,settingsField(tr("Одновременно"),limit),apply);
  const toolbar=node("div","monitor-flex"), periods=node("div","monitor-periods");
  const report=node("section","monitor-report"), error=hint("");
  const refresh=btn(tr("Обновить"),load);
  let period=7, days=[], timer, sampling=false;
  for (const [n,name] of [[1,tr("Сегодня")],[7,tr("7 дней")],[30,tr("30 дней")]]) {
    const tab=btn(name,()=>{period=n;draw();});
    tab.dataset.period=n;
    periods.append(tab);
  }
  toolbar.append(node("h3","",tr("Расходы по агентам")),periods,refresh);
  head.append(node("h2","",tr("Ресурсы и расходы")),closeButton(()=>dialog.close()));
  body.append(grid,status,queue,feedback,toolbar,error,report);
  dialog.append(head,body);
  document.body.append(dialog);
  dialog.showModal();
  request("/api/settings").then(cfg=>{
    limit.value=cfg.max_concurrent_agents ?? "";
    limit.disabled=apply.disabled=false;
  }).catch(e=>{feedback.textContent=errorText(e);});

  async function sample() {
    clearTimeout(timer);
    if (!dialog.open || document.hidden || sampling) return;
    sampling=true;
    try {
      await Promise.all([
        request("/api/settings/concurrency").then(s=>{
          activity.textContent=tr("Работают ")+s.running+tr("   ·   В очереди ")+s.queued;
        }).catch(()=>{activity.textContent=tr("Очередь недоступна");}),
        settingInvoke("resource_snapshot").then(data=>{
          drawHardware(grid,data);
          status.textContent=tr("Весь компьютер · Обновлено в ")+new Date().toLocaleTimeString(uiLocale);
        }).catch(()=>{grid.replaceChildren();status.textContent=tr("Нет данных о загрузке компьютера.");})
      ]);
    } finally {
      sampling=false;
      if (dialog.open && !document.hidden) timer=setTimeout(sample,4000);
    }
  }
  document.addEventListener("visibilitychange",sample);
  dialog.onclose=()=>{
    clearTimeout(timer);
    document.removeEventListener("visibilitychange",sample);
    dialog.remove();
  };
  void sample();
  void load();

  async function load() {
    refresh.disabled=true;
    error.textContent=tr("Загружаю статистику…");
    try {
      days=await request("/api/tokens/daily","POST",usageEdges(30));
      draw();
      error.textContent="";
    } catch(e) {error.textContent=tr("Не удалось обновить статистику. ")+errorText(e);}
    finally {refresh.disabled=false;}
  }

  function draw() {
    for(const tab of periods.children) tab.setAttribute("aria-pressed",String(+tab.dataset.period===period));
    const rows=agentTotals(days,period);
    report.replaceChildren();
    if (!rows.length) {report.append(hint(tr("В этом периоде нет учтённых ходов.")));return;}
    const summary=node("div","monitor-flex monitor-total");
    report.append(summary);
    const count=n=>n.toLocaleString(uiLocale);
    const usd=n=>n.toLocaleString(uiLocale,{style:"currency",currency:"USD",minimumFractionDigits:2,maximumFractionDigits:6});
    let total=0, priced=0, cost=0, estimates=0;
    for(const row of rows) {
      const key="mecode.rates.v1."+row.id;
      let rates;
      try {rates=JSON.parse(localStorage.getItem(key));} catch {}
      const amount=agentCharge(row,rates);
      total+=row.input+row.output;
      estimates+=row.estimates;
      if (amount!==null) {cost+=amount; priced++;}
      const item=node("details","monitor-row"), title=node("summary");
      const name=row.label || providerInfo.get(row.id)?.name || names[row.id] || row.id;
      const stats=node("div");
      stats.append(node("strong","",name),hint(tr("Вход ")+count(row.input)+tr("  ·  Выход ")+count(row.output)+tr("  ·  Ходов ")+count(row.turns)));
      title.append(stats,node("b","",(row.estimates?"≈ ":"")+count(row.input+row.output)+tr(" ток.")),
        node("span","",amount===null?tr("Задать тариф"):"≈ "+usd(amount)));
      const form=node("form","monitor-rates"), fields=[];
      [tr("Вход"),tr("Выход"),tr("Чтение кэша"),tr("Запись кэша")].forEach((label,i)=>{
        const input=node("input");
        input.type="number"; input.step="any"; input.min="0"; input.max="1000000";
        input.required=i<2;
        if(amount!==null)input.value=rates[i];
        if(i>=2)input.placeholder=tr("Как вход");
        fields.push(input);
        form.append(settingsField(label,input));
      });
      const save=node("button","bb-button",tr("Сохранить тариф"));
      const msg=hint("");
      const reset=btn(tr("Сбросить"),()=>{
        try {localStorage.removeItem(key);draw();} catch(e) {msg.textContent=errorText(e);}
      });
      form.onsubmit=e=>{
        e.preventDefault();
        const values=fields.map(f=>f.value===""?fields[0].valueAsNumber:f.valueAsNumber);
        try {localStorage.setItem(key,JSON.stringify(values));draw();} catch(err) {msg.textContent=errorText(err);}
      };
      form.append(save,reset);
      item.append(title,hint(tr("Включено во вход · чтение кэша ")+count(row.read)+tr(" · запись ")+count(row.write)+tr(" · оценочных ходов ")+row.estimates),
        hint(tr("USD за 1 млн токенов. Тариф применяется ко всем моделям агента за весь период.")),form,msg);
      report.append(item);
    }
    const coverage=priced<rows.length?tr(" · с тарифом ")+priced+tr(" из ")+rows.length:"";
    summary.append(node("strong","",(estimates?"≈ ":"")+count(total)+tr(" токенов")),
      node("strong","",priced?"≈ "+usd(cost)+coverage:tr("Тарифы не заданы")));
    report.append(hint(tr("Оценка по вашим тарифам. Выберите агента для настройки.")+ (estimates?tr(" Ходов с оценкой по тексту — ")+count(estimates)+".":"")));
  }
}

document.addEventListener("DOMContentLoaded",()=>{$("open-monitor").onclick=openMonitor;});
