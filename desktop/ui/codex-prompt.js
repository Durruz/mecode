"use strict";

window.codexPrompt = (() => {
  const native = !!window.__TAURI__?.core?.invoke;
  const labels = {smart:tr("Умный"), standard:tr("Стандартный"), clean:tr("Чистый")};
  const hints = {
    smart:tr("Правила Mecode передаются в начале сеанса. Дальше Codex получает изменения инструкций и памяти проекта."),
    standard:tr("Прежний формат Mecode. Каждый запрос содержит подписи авторов, глобальные инструкции и правила для вопросов."),
    clean:tr("В личном чате остаются ваши сообщения, инструкции и файлы. Кнопки вопросов и генерация изображений могут не сработать. Для полностью чистого контекста начните новый чат.")
  };
  const number = new Intl.NumberFormat(uiLocale);
  const count = n => number.format(n);
  const call = op => settingInvoke("codex_request", {op});

  function settings(page, options, policy={}) {
    const select = settingsSelect(Object.entries(labels), options.codex_prompt_mode || "smart");
    select.className = "bb-select";
    select.id = "codex-prompt-mode";
    const row = bbRow(tr("Режим запроса"), hints[select.value], select);
    const description = row.querySelector("small");
    description.setAttribute("aria-live","polite");
    let last = select.value;
    select.onchange = async () => {
      select.disabled = true;
      try {
        await saveCoreSettings({provider_options:{codex_prompt_mode:select.value}});
        last = select.value;
        description.textContent = hints[last];
        showError("settings-error", null);
      } catch (error) {
        select.value = last;
        showError("settings-error", error);
      } finally {select.disabled = false;}
    };
    const card = bbCard(tr("Оптимизация контекста"),row);
    const handoff = settingsSelect([...new Set([0,1000,2000,4000,8000,16000,32000,options.handoff_chars ?? 4000])].sort((a,b)=>a-b)
      .map(n=>[String(n),n ? count(n)+tr(" симв.") : tr("Полный текст")]),String(options.handoff_chars ?? 4000));
    handoff.id="handoff-budget";
    let lastBudget=handoff.value;
    handoff.onchange=async()=>{
      handoff.disabled=true;
      try {
        await saveCoreSettings({provider_options:{handoff_chars:Number(handoff.value)}});
        lastBudget=handoff.value;
        showError("settings-error",null);
      } catch(error) {handoff.value=lastBudget;showError("settings-error",error);}
      finally {handoff.disabled=false;}
    };
    card.querySelector(".bb-card-body").append(bbRow(tr("Ответы других агентов"),
      tr("Лимит цитат на ход для всех агентов. Длинные ответы для Codex и Claude сохраняются во вложениях чата. Ваши сообщения не сокращаются."),handoff));
    const thresholds=[...new Set([50,65,75,80,85,90,95,policy.auto_percent].filter(Boolean))].sort((a,b)=>a-b);
    const auto=settingsSelect([["off",tr("Выключено")],...thresholds.map(v=>[String(v),tr`${v}% окна`])],policy.safety_gate&&policy.auto_percent?String(policy.auto_percent):"off");
    auto.id="cp-threshold";
    auto.className="bb-select";
    let saved=auto.value;
    auto.onchange=async()=>{
      auto.disabled=true;
      try{
        await saveCoreSettings({context_compaction:{...policy,safety_gate:auto.value!=="off",auto_percent:auto.value==="off"?null:Number(auto.value)}});
        saved=auto.value;
      }catch(e){auto.value=saved;showError("settings-error",e);}
      finally{auto.disabled=false;}
    };
    card.querySelector(".bb-card-body").append(bbRow(tr("Автосжатие во всех чатах"),tr("При заполнении окна Mecode сохранит сводку. Значок булавки у сообщения сохранит его текст после сжатия. Очистка контекста снимает закрепления."),auto));
    page.append(card);
    if (!native) return;
    const body = card.querySelector(".bb-card-body");
    const area = node("div","cp-stats");
    area.setAttribute("role","status");
    area.textContent = tr("Считаем символы…");
    body.append(area);
    const show = settingsButton(tr("Посмотреть"),preview,"bb-button");
    body.append(bbRow(tr("Что получит Codex"),tr("Откройте черновик через «+» → «Что получит Codex». Просмотр не отправляет сообщение."),show));
    void call({action:"stats"}).then(values => {
      const title = node("strong","",tr("Экономия символов"));
      const list = node("dl","cp-periods");
      values.forEach(([turns,standard,actual],i) => {
        const cell = node("div");
        const label = [tr("Сегодня"),tr("За 7 дней"),tr("За 30 дней")][i];
        cell.append(node("dt","",label),node("dd","",turns ? count(standard-actual) : "—"));
        cell.title = label + tr(" · запросов ") + count(turns) + tr(" · отправлено символов ") + count(actual);
        list.append(cell);
      });
      const note = values[2][0] ? tr("Сравнение со стандартным режимом для успешных ответов. Расход подписки может отличаться.") :
        tr("Здесь появится разница со стандартным режимом после первого ответа Codex.");
      area.replaceChildren(title,list,node("small","",note));
    }).catch(() => {area.textContent = tr("Не удалось прочитать статистику запросов.");});
  }

  async function preview() {
    const id = activeId;
    const files = (pendingFiles.get(id) || []).map(({id,file}) => ({
      id, name:file.name, local:file.local, path:file.local ? file.path : undefined
    }));
    const op = {action:"preview", id, text:draft.value, plan:plannedRooms.has(id), files,
      workspace:newChatWorkspace || defaultWorkspace, target:homeTarget};
    const dlg = node("dialog","cp-preview");
    const heading = node("h2","",tr("Что получит Codex"));
    heading.id = "cp-title";
    dlg.setAttribute("aria-labelledby","cp-title");
    const close = closeButton(() => dlg.close());
    const header = node("header");
    header.append(heading,close);
    const info = node("p","cp-meta",tr("Готовим предпросмотр…"));
    info.setAttribute("role","status");
    dlg.append(header,info);
    document.body.append(dlg);
    dlg.onclose = () => dlg.remove();
    dlg.showModal();
    try {
      const result = await call(op);
      if (!dlg.open) return;
      const [baseline,total] = result.counts;
      const difference = baseline-total;
      info.textContent = [labels[result.mode],result.newSession ? tr("Новый сеанс") : tr("Продолжение сеанса"),
        count(total) + tr(" симв."),difference === 0 ? "" :
          difference > 0 ? tr`На ${count(difference)} меньше стандартного` : tr`На ${count(-difference)} больше стандартного`].filter(Boolean).join(" · ");
      const parts = node("dl","cp-parts");
      const names = [tr("Ваше сообщение"),tr("Инструкции"),tr("Проект и память"),tr("Пути файлов"),tr("Правила Mecode"),tr("История"),tr("Сводка")];
      const values=[...result.parts];
      for(const [idx,n] of [[0,result.historyChars],[4,result.summaryChars]]){
        const part=Math.min(n||0,values[idx]);values[idx]-=part;values.push(part);
      }
      values.forEach((value,i) => {
        const pair = node("div");
        pair.append(node("dt","",names[i]),node("dd","","≈"+count(Math.ceil(value/3))+tr(" ток.")));
        parts.append(pair);
      });
      dlg.append(parts);
      const notes = [tr`Оценка текста ≈${count(Math.ceil(total/3))} токенов. Каждый раздел округлён отдельно.`];
      const groups=result.text.split(/\n+/).map(line=>line.trim().replace(/\s+/gu," ")).filter(line=>line.length>=40);
      const repeated=groups.length-new Set(groups).size;
      if(repeated)notes.push(tr`Повторяющихся строк в запросе — ${repeated}. Проверьте инструкции и цитаты.`);
      if (result.shortenedChars) notes.push(tr("Сокращены цитаты других агентов. Убрано символов") + " " + count(result.shortenedChars));
      if (result.blocked) notes.push(tr("Профиль достиг порога. Отправка приостановлена."));
      if (result.fallback) notes.push(tr("Состояние сеанса не подтверждено. Mecode повторит правила."));
      if (result.approximate) notes.push(tr("Точные пути и длина появятся после загрузки вложений."));
      if(result.developerChars) notes.push(tr("Начальные правила передаются через developerInstructions при работе с Codex App Server."));
      if (notes.length) dlg.append(node("p","cp-note",notes.join(" ")));
      const text = node("pre","",result.text);
      text.tabIndex = 0;
      text.setAttribute("aria-label",tr("Текст запроса"));
      dlg.append(text,node("small","",tr("Показан текст от Mecode. Внутренние инструкции Codex, содержимое файлов и история сеанса сюда не входят.")));
    } catch (error) {info.textContent = errorText(error);}
  }

  if (native) window.addEventListener("DOMContentLoaded",() => {
    const button = $("preview-codex");
    const estimate=node("button","cp-estimate");
    estimate.type="button";estimate.hidden=true;
    estimate.title=tr("Оценка текста черновика. Открыть полный запрос Codex");
    estimate.onclick=()=>void preview();
    $("model-toggle").after(estimate);
    function paint(){
      const text=draft.value.trim();
      estimate.hidden=!text||composerAgent!=="codex";
      if(!estimate.hidden)estimate.textContent="≈"+count(Math.ceil(Array.from(text).length/3))+tr(" ток.");
    }
    window.codexPrompt.paintEstimate=paint;
    draft.addEventListener("input",paint);
    new MutationObserver(paint).observe($("model-current"),{childList:true,characterData:true,subtree:true});
    paint();
    button.hidden = false;
    button.onclick = () => {
      closeComposerPopover(true);
      void preview();
    };
  },{once:true});
  return {settings};
})();
