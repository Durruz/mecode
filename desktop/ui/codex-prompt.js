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
  // Измерено настоящими запросами: 3,7 символа на токен в русском тексте и 4,1 в коде.
  const tokens = chars => Math.ceil(chars / 3.9);
  const count = n => number.format(n);
  const call = op => settingInvoke("codex_request", {op});

  function modeRow(options) {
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
    return row;
  }
  const previewRow = () => bbRow(tr("Что получит Codex"), tr("Откройте черновик через «+» → «Что получит Codex». Просмотр не отправляет сообщение."),
    settingsButton(tr("Посмотреть"), () => void preview(mainPlace), "bb-button"));

  async function preview(place) {
    const id = place.id;
    const files = (pendingFiles.get(id) || []).map(({id,file}) => ({
      id, name:file.name, local:file.local, path:file.local ? file.path : undefined
    }));
    const op = {action:"preview", id, text:place.input.value, plan:plannedRooms.has(id), files,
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
        pair.append(node("dt","",names[i]),node("dd","","≈"+count(tokens(value))+tr(" ток.")));
        parts.append(pair);
      });
      dlg.append(parts);
      const notes = [tr`Оценка текста ≈${count(tokens(total))} токенов. Каждый раздел округлён отдельно.`];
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
    estimate.onclick=()=>void preview(mainPlace);
    $("model-toggle").after(estimate);
    function paint(){
      const text=draft.value.trim();
      estimate.hidden=!text||composerAgent!=="codex";
      if(!estimate.hidden)estimate.textContent="≈"+count(tokens(Array.from(text).length))+tr(" ток.");
    }
    window.codexPrompt.paintEstimate=paint;
    draft.addEventListener("input",paint);
    new MutationObserver(paint).observe($("model-current"),{childList:true,characterData:true,subtree:true});
    paint();
    button.hidden = false;
    button.onclick = () => {
      const place = toolsPlace();
      if (!place) return;
      closeComposerPopover(true);
      void preview(place);
    };
  },{once:true});
  return {modeRow, previewRow};
})();
