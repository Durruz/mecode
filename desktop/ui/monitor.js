"use strict";

const monitorRatePrefix = "mecode.rates.v1.";

function monitorRates() {
  const rates = Object.create(null);
  try {
    for (const key of Object.keys(localStorage)) {
      if (!key.startsWith(monitorRatePrefix)) continue;
      try {
        const values = JSON.parse(localStorage.getItem(key));
        if (Array.isArray(values) && values.length===4 && values.every(Number.isFinite)) {
          rates[key.slice(monitorRatePrefix.length)] = values;
        }
      } catch {}
    }
  } catch {}
  return rates;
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
  const refresh=btn(tr("Обновить"),()=>load());
  let period=7, expenses, rates, timer, sampling=false;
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

  async function load(change) {
    refresh.disabled=report.inert=true;
    error.textContent=tr("Загружаю статистику…");
    try {
      const next=monitorRates();
      if (change) {
        if (change.values) next[change.id]=change.values;
        else delete next[change.id];
      }
      const source=change ? {periods:expenses} : {edges:usageEdges(30)};
      const result=await request("/api/tokens/expenses","POST",{source,rates:next});
      if (change) {
        const key=monitorRatePrefix+change.id;
        if (change.values) localStorage.setItem(key,JSON.stringify(change.values));
        else localStorage.removeItem(key);
      }
      rates=next;
      expenses=result;
      draw();
      error.textContent="";
    } catch(e) {error.textContent=tr("Не удалось обновить статистику. ")+errorText(e);}
    finally {refresh.disabled=report.inert=false;}
  }

  function draw() {
    for(const tab of periods.children) tab.setAttribute("aria-pressed",String(+tab.dataset.period===period));
    if (!expenses) return;
    const {rows,total,priced,cost,estimates}=expenses[period];
    report.replaceChildren();
    if (!rows.length) {report.append(hint(tr("В этом периоде нет учтённых ходов.")));return;}
    const summary=node("div","monitor-flex monitor-total");
    report.append(summary);
    const count=n=>n.toLocaleString(uiLocale);
    const usd=n=>n.toLocaleString(uiLocale,{style:"currency",currency:"USD",minimumFractionDigits:2,maximumFractionDigits:6});
    for(const row of rows) {
      const {amount}=row;
      const item=node("details","monitor-row"), title=node("summary");
      const name=row.label || providerInfo.get(row.id)?.name || names[row.id] || row.id;
      const stats=node("div");
      stats.append(node("strong","",name),hint(tr("Вход ")+count(row.input_tokens)+tr("  ·  Выход ")+count(row.output_tokens)+tr("  ·  Ходов ")+count(row.turns)));
      title.append(stats,node("b","",(row.estimated_turns?"≈ ":"")+count(row.total)+tr(" ток.")),
        node("span","",amount===null?tr("Задать тариф"):"≈ "+usd(amount)));
      const form=node("form","monitor-rates"), fields=[];
      [tr("Вход"),tr("Выход"),tr("Чтение кэша"),tr("Запись кэша")].forEach((label,i)=>{
        const input=node("input");
        input.type="number"; input.step="any"; input.min="0"; input.max="1000000";
        input.required=i<2;
        if(amount!==null)input.value=rates[row.id][i];
        if(i>=2)input.placeholder=tr("Как вход");
        fields.push(input);
        form.append(settingsField(label,input));
      });
      const save=node("button","bb-button",tr("Сохранить тариф"));
      const reset=btn(tr("Сбросить"),()=>load({id:row.id}));
      form.onsubmit=e=>{
        e.preventDefault();
        const values=fields.map(f=>f.value===""?fields[0].valueAsNumber:f.valueAsNumber);
        void load({id:row.id,values});
      };
      form.append(save,reset);
      item.append(title,hint(tr("Включено во вход · чтение кэша ")+count(row.cache_read_tokens)+tr(" · запись ")+count(row.cache_write_tokens)+tr(" · оценочных ходов ")+row.estimated_turns),
        hint(tr("USD за 1 млн токенов. Тариф применяется ко всем моделям агента за весь период.")),form);
      report.append(item);
    }
    const coverage=priced<rows.length?tr(" · с тарифом ")+priced+tr(" из ")+rows.length:"";
    summary.append(node("strong","",(estimates?"≈ ":"")+count(total)+tr(" токенов")),
      node("strong","",priced?"≈ "+usd(cost)+coverage:tr("Тарифы не заданы")));
    report.append(hint(tr("Оценка по вашим тарифам. Выберите агента для настройки.")+ (estimates?tr(" Ходов с оценкой по тексту — ")+count(estimates)+".":"")));
  }
}

document.addEventListener("DOMContentLoaded",()=>{$("open-monitor").onclick=openMonitor;});
