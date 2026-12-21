"use strict";

window.codexPrompt = (() => {
  const native = !!window.__TAURI__?.core?.invoke;
  const labels = {smart:"Умный", standard:"Стандартный", clean:"Чистый"};
  const hints = {
    smart:"Правила Mecode передаются в начале сеанса. Дальше Codex получает изменения инструкций и памяти проекта.",
    standard:"Прежний формат Mecode. Каждый запрос содержит подписи авторов, глобальные инструкции и правила для вопросов.",
    clean:"В личном чате остаются ваши сообщения, инструкции и файлы. Кнопки вопросов и генерация изображений могут не сработать. Для полностью чистого контекста начните новый чат."
  };
  const number = new Intl.NumberFormat("ru-RU");
  const count = n => number.format(n);
  const call = op => settingInvoke("codex_request", {op});

  function settings(page, options) {
    const select = settingsSelect(Object.entries(labels), options.codex_prompt_mode || "smart");
    select.className = "bb-select";
    select.id = "codex-prompt-mode";
    const row = bbRow("Режим запроса", hints[select.value], select);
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
    const card = bbCard("Оптимизация контекста",row);
    page.append(card);
    if (!native) return;
    const body = card.querySelector(".bb-card-body");
    const area = node("div","cp-stats");
    area.setAttribute("role","status");
    area.textContent = "Считаем символы…";
    body.append(area);
    const show = settingsButton("Посмотреть",preview,"bb-button");
    body.append(bbRow("Что получит Codex","Откройте черновик через «+» → «Что получит Codex». Просмотр не отправляет сообщение.",show));
    void call({action:"stats"}).then(values => {
      const title = node("strong","","Экономия символов");
      const list = node("dl","cp-periods");
      values.forEach(([turns,standard,actual],i) => {
        const cell = node("div");
        const label = ["Сегодня","За 7 дней","За 30 дней"][i];
        cell.append(node("dt","",label),node("dd","",turns ? count(standard-actual) : "—"));
        cell.title = label + " · запросов " + count(turns) + " · отправлено символов " + count(actual);
        list.append(cell);
      });
      const note = values[2][0] ? "Сравнение со стандартным режимом для успешных ответов. Расход подписки может отличаться." :
        "Здесь появится разница со стандартным режимом после первого ответа Codex.";
      area.replaceChildren(title,list,node("small","",note));
    }).catch(() => {area.textContent = "Не удалось прочитать статистику запросов.";});
  }

  async function preview() {
    const id = activeId;
    const files = (pendingFiles.get(id) || []).map(({id,file}) => ({
      id, name:file.name, local:file.local, path:file.local ? file.path : undefined
    }));
    const op = {action:"preview", id, text:draft.value, plan:plannedRooms.has(id), files,
      workspace:newChatWorkspace || defaultWorkspace, target:homeTarget};
    const dlg = node("dialog","cp-preview");
    const heading = node("h2","","Что получит Codex");
    heading.id = "cp-title";
    dlg.setAttribute("aria-labelledby","cp-title");
    const close = settingsButton("Закрыть",() => dlg.close(),"ca-button");
    const header = node("header");
    header.append(heading,close);
    const info = node("p","cp-meta","Готовим предпросмотр…");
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
      info.textContent = [labels[result.mode],result.newSession ? "Новый сеанс" : "Продолжение сеанса",
        count(total) + " симв.",difference === 0 ? "" : "На " + count(Math.abs(difference)) +
          (difference > 0 ? " меньше" : " больше") + " стандартного"].filter(Boolean).join(" · ");
      const parts = node("dl","cp-parts");
      const names = ["Сообщения","Глобальные инструкции","Проект и память","Пути вложений","Сводка и правила Mecode"];
      result.parts.forEach((value,i) => {
        const pair = node("div");
        pair.append(node("dt","",names[i]),node("dd","",count(value)));
        parts.append(pair);
      });
      dlg.append(parts);
      const notes = [];
      if (result.blocked) notes.push("Профиль достиг порога. Отправка приостановлена.");
      if (result.fallback) notes.push("Состояние сеанса не подтверждено. Mecode повторит правила.");
      if (result.approximate) notes.push("Точные пути и длина появятся после загрузки вложений.");
      if (notes.length) dlg.append(node("p","cp-note",notes.join(" ")));
      const text = node("pre","",result.text);
      text.tabIndex = 0;
      text.setAttribute("aria-label","Текст запроса");
      dlg.append(text,node("small","","Показан текст от Mecode. Внутренние инструкции Codex, содержимое файлов и история сеанса сюда не входят."));
    } catch (error) {info.textContent = String(error);}
  }

  if (native) window.addEventListener("DOMContentLoaded",() => {
    const button = $("preview-codex");
    button.hidden = false;
    button.onclick = () => {
      closeComposerPopover(true);
      void preview();
    };
  },{once:true});
  return {settings};
})();
