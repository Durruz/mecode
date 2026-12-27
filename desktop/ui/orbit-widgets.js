"use strict";

const orbitLabels = {agents:tr("Агенты"), servers:tr("Серверы"), usage:tr("За сегодня")};
const orbitWidgetKey = "mecode.orbit.widgets.v1";
function readOrbitWidgets() {
  let prefs;
  try { prefs = JSON.parse(localStorage.getItem(orbitWidgetKey)); } catch {}
  const keys = Object.keys(orbitLabels);
  const known = list => Array.isArray(list) ? list.filter(k => keys.includes(k)) : [];
  return {order:[...new Set([...known(prefs?.order), ...keys])], hidden:known(prefs?.hidden),
    rates:[0,1,2].map(i => typeof prefs?.rates?.[i] === "number" && Number.isFinite(prefs.rates[i]) && prefs.rates[i]>=0 ? prefs.rates[i] : null)};
}
function orbitSpend(summary, rates) {
  const [input, output, cache] = rates;
  if (![input,output].every(rate => Number.isFinite(rate) && rate >= 0)) return tr("Тариф не задан");
  // The aggregate input already contains cached reads and writes. Charge reads
  // at the separate rate, and the remaining input (including cache writes) once.
  const cached = Math.min(summary.input, Math.max(0, Number(summary.cached) || 0));
  const cacheRate = Number.isFinite(cache) && cache >= 0 ? cache : input;
  const amount = ((summary.input-cached)*input + cached*cacheRate + summary.output*output)/1e6;
  return "≈ " + amount.toLocaleString(uiLocale, {style:"currency",currency:"USD",maximumFractionDigits:4});
}
const orbitWidgets = readOrbitWidgets();
let orbitMetrics, orbitHealth, lastOrbitFetch = 0, orbitFetching = false;
function configureOrbitWidgets() {
  const panel = $("orbit-options");
  panel.replaceChildren();
  const save = () => {
    localStorage.setItem(orbitWidgetKey, JSON.stringify(orbitWidgets));
    lastOrbitFetch=0;
    renderOrbitWidgets();
  };
  orbitWidgets.order.forEach((key,i) => {
    const row = node("div","widget-row"), label = node("label"), input = node("input");
    input.type = "checkbox"; input.checked = !orbitWidgets.hidden.includes(key);
    input.onchange = () => {
      orbitWidgets.hidden = orbitWidgets.hidden.filter(k => k !== key);
      if (!input.checked) orbitWidgets.hidden.push(key);
      save();
    };
    label.append(input, " " + orbitLabels[key]); row.append(label);
    for (const delta of [-1,1]) {
      const button = orbitButton(delta < 0 ? "↑" : "↓","", () => {
        const order = orbitWidgets.order;
        [order[i],order[i+delta]] = [order[i+delta],order[i]];
        save(); configureOrbitWidgets();
        panel.querySelectorAll("input")[i+delta].focus();
      });
      button.disabled = !orbitWidgets.order[i+delta];
      button.setAttribute("aria-label", orbitLabels[key] + (delta<0 ? tr(" выше") : tr(" ниже")));
      row.append(button);
    }
    panel.append(row);
  });
  panel.append(node("small","",tr("Оценка для всех моделей, USD за 1 млн токенов")));
  [tr("Вход"),tr("Выход"),tr("Кэш (чтение)")].forEach((text,i) => {
    const label = node("label","widget-row",text), input = node("input");
    input.type="number"; input.min="0"; input.step="any"; input.placeholder=tr("Цена");
    input.value=orbitWidgets.rates[i] ?? "";
    if (i===2) input.title=tr("Если цена не задана, применяется тариф входа. Запись в кэш учитывается как обычный вход.");
    input.onchange=() => {
      if (!input.reportValidity()) return;
      orbitWidgets.rates[i] = input.value === "" ? null : input.valueAsNumber;
      save();
    };
    label.append(input); panel.append(label);
  });
}
function renderOrbitWidgets() {
  if (savedDesign() !== "orbit" || activeId || !$("orbit-widgets")) return;
  const strip = $("orbit-widgets");
  const visible = orbitWidgets.order.filter(k => !orbitWidgets.hidden.includes(k));
  const select = $("orbit-profile");
  const providers = [...providerInfo.values()].filter(p => p.enabled);
  const signature = JSON.stringify(providers.map(p => [p.id,p.name,p.local]));
  if (signature !== select.dataset.options) {
    select.dataset.options = signature;
    select.replaceChildren(new Option(tr("Все агенты"), "all"));
    for (const p of providers) select.add(new Option((p.local ? tr("Локально · ") : p.chat_api || p.claude_api ? "API · " : "") + p.name,p.id));
  }
  select.value = homeTarget;
  select.disabled = !connected || creatingRoom;
  select.onchange = () => changeComposerTarget(select.value, null);
  const busy = new Set([...rooms.values()].flatMap(r => r.busy || []));
  $("orbit-agents").textContent = connected ? providers.length + tr(" вкл. · ") + busy.size + tr(" работают") : tr("Нет связи");
  $("orbit-dashboard").classList.toggle("is-idle", connected && !busy.size &&
    (!visible.includes("servers") || orbitHealth?.length === 0) &&
    (!visible.includes("usage") || orbitMetrics?.total === 0));
  const server = $("orbit-servers");
  server.textContent = !connected ? tr("Нет связи") : orbitHealth === undefined ? tr("Проверка…") : orbitHealth === null ? tr("Нет данных") :
    orbitHealth.length ? orbitHealth.join(" · ") : tr("Нет активных портов");
  server.title = server.textContent + tr(" — открыть локальные сервисы");
  const summary = $("orbit-usage");
  summary.textContent = !connected ? tr("Нет связи") : orbitMetrics === undefined ? tr("Загрузка…") : !orbitMetrics ? tr("Нет данных") :
    (orbitMetrics.estimated ? "≈ " : "") + orbitMetrics.total.toLocaleString(uiLocale) + tr(" ток. · ") + orbitSpend(orbitMetrics,orbitWidgets.rates);
  for (const [i,key] of orbitWidgets.order.entries()) {
    const item = $("widget-"+key);
    item.hidden = !visible.includes(key);
    if (strip.children[i] !== item) strip.insertBefore(item,strip.children[i]);
  }
  if (!connected || orbitFetching || Date.now()-lastOrbitFetch<30000) return;
  lastOrbitFetch=Date.now(); orbitFetching=true;
  const jobs = [];
  if (visible.includes("usage")) jobs.push(loadTokenSummary(1).then(x => orbitMetrics=x, () => orbitMetrics=null));
  if (visible.includes("servers")) {
    let specs;
    try { specs=JSON.parse(localStorage.getItem("mecode.runtime.config.v1")); } catch {}
    const defaults={llama:8080,ollama:11434,lmstudio:1234,vllm:8000,comfy:8188,whisper:8085};
    const labels={llama:"llama.cpp",ollama:"Ollama",lmstudio:"LM Studio",vllm:"vLLM",comfy:"ComfyUI",whisper:"Whisper"};
    const ports=Object.fromEntries(Object.entries(defaults).map(([k,v])=>[k, Number.isInteger(specs?.[k]?.port) ? specs[k].port : v]));
    jobs.push(Promise.resolve().then(() => settingInvoke("runtime_overview",{ports}))
      .then(keys=>orbitHealth=keys.map(k=>labels[k]),()=>orbitHealth=null));
  }
  Promise.allSettled(jobs).then(()=>{orbitFetching=false;renderOrbitWidgets();});
}

document.addEventListener("DOMContentLoaded", () => {
  // The navigation for resuming work comes before diagnostics at every width.
  // Keep the DOM, visual and keyboard orders identical.
  $("orbit-actions").after($("orbit-dashboard"));
  const bar = document.querySelector(".topbar");
  const more = $("orbit-more-menu");
  const extra = new Set(["open-inbox", "open-project-files"]);
  const entries = [];
  for (const action of bar.querySelectorAll(".top-actions > button:is(#open-cloud,#open-services,#open-monitor,#open-tasks,#open-preview,#open-run-review,#open-changes,#open-inbox,#open-project-files)")) {
    action.classList.add(extra.has(action.id) ? "orbit-extra" : "orbit-secondary");
    const entry = document.createElement("button");
    entry.type = "button";
    const icon = action.querySelector("svg")?.cloneNode(true);
    if (icon) entry.append(icon);
    entry.append(action.getAttribute("aria-label"));
    entry.onclick = () => { more.hidePopover(); action.click(); };
    more.append(entry);
    entries.push([action, entry]);
  }
  // Кнопки, которые спокойная панель убирает целиком: выбор дизайна и шестерёнка из строки состояния.
  const gear = $("sidebar-settings-toggle").querySelector("svg");
  for (const [action, label] of [[bar.querySelector(".design-switch"), tr("Дизайн")], [$("settings-toggle"), tr("Настройки")]]) {
    if (!action) continue;
    const entry = document.createElement("button");
    entry.type = "button";
    entry.dataset.calm = "";
    const icon = label === tr("Настройки") ? gear?.cloneNode(true) : inspectorGlyph("palette");
    if (icon) entry.append(icon);
    entry.append(label);
    entry.onclick = () => { more.hidePopover(); action.click(); };
    more.append(entry);
    entries.push([action, entry]);
  }
  function refreshMore() {
    for (const [action,entry] of entries) {
      entry.hidden = action.checkVisibility() || ("calm" in entry.dataset && !bar.hasAttribute("data-calm"));
      entry.disabled = action.disabled;
    }
  }
  more.addEventListener("beforetoggle", event => { if (event.newState === "open") refreshMore(); });
  const moreTrigger = bar.querySelector('[popovertarget="orbit-more-menu"]');
  more.addEventListener("toggle", event => {
    if (event.newState === "open" && document.activeElement === moreTrigger && moreTrigger.matches(":focus-visible")) {
      entries.find(([,item])=>!item.hidden && !item.disabled)?.[1].focus();
    }
  });
  more.addEventListener("keydown", event => {
    if (!["ArrowDown","ArrowUp","Home","End"].includes(event.key)) return;
    const items = entries.map(pair=>pair[1]).filter(item=>!item.hidden && !item.disabled);
    if (!items.length) return;
    event.preventDefault();
    const i=items.indexOf(document.activeElement);
    const next = event.key === "Home" ? 0 : event.key === "End" ? items.length-1 :
      (i < 0 ? (event.key === "ArrowDown" ? 0 : items.length-1) : (i+(event.key === "ArrowDown" ? 1 : -1)+items.length)%items.length);
    items[next].focus();
  });
  // Media queries use the unzoomed viewport; available layout pixels do not.
  function fitToolbar(width) {
    const root = document.documentElement;
    const compact = width < 800 || root.hasAttribute("data-minimal");
    // В Clay редкие инструменты всегда лежат в меню с подписями, если их не вернули в настройках.
    const calm = root.dataset.design === "clay" && root.dataset.toolbar !== "all";
    bar.toggleAttribute("data-compact", compact);
    bar.toggleAttribute("data-calm", calm);
    bar.toggleAttribute("data-mini", width < 400);
    moreTrigger.textContent = calm && !compact ? tr("Инструменты") : tr("Ещё");
    if (more.matches(":popover-open")) {
      if (!compact && !calm) more.hidePopover();
      else refreshMore();
    }
  }
  fitToolbar(bar.clientWidth);
  new ResizeObserver(([entry])=>fitToolbar(entry.contentRect.width)).observe(bar);
  new MutationObserver(() => fitToolbar(bar.clientWidth)).observe(document.documentElement,
    {attributes:true, attributeFilter:["data-minimal","data-design","data-toolbar"]});
  $("orbit-idle-toggle").onclick = event => {
    const button = event.currentTarget;
    button.setAttribute("aria-expanded", String(button.getAttribute("aria-expanded") !== "true"));
  };
  configureOrbitWidgets();
  $("orbit-servers").onclick = openServiceWindow;
  $("orbit-usage").onclick = () => toggleStartStats(true);
  setInterval(() => {
    if (!document.hidden && document.querySelector("main .home-idle")) renderOrbitWidgets();
  }, 30000);
});
