"use strict";
// «Подобрать самому»: пункт в списке моделей, строка о выборе над ответом, предложение взять модель сильнее и таблица в настройках.
// Выбирает ядро (auto_model.rs и hub/auto_pick.rs), здесь только показ.
const AUTO_MODEL = "auto";
const autoModelName = tr("Подобрать самому");
const autoLoads = [["simple", tr("Простые задачи")], ["usual", tr("Обычные задачи")], ["hard", tr("Сложные задачи")]];

function parseAutoPick(text) {
  const lines = String(text || "").split("\n"), data = /^= (\S+) (\S+) (simple|usual|hard)$/.exec(lines.at(-1));
  if (!data || lines.length !== 4 || !lines[0].startsWith("Подобрано: ")) return null; // i18n: слова ядра
  const own = value => value === "-" ? "" : value;
  return {model: own(data[1]), effort: own(data[2]), load: data[3], title: lines[1], why: lines[2]};
}
function autoChoiceName(agent, choice) {
  const effort = effortLabels[choice.effort] || choice.effort;
  return modelLabel(agent, choice.model) + (effort ? ` · ${effort}` : "");
}
function autoGlyph() {
  const svg = inspectorGlyph("check");
  svg.firstElementChild.setAttribute("d", "M5 19 15.500 8.500M14 4.500v3M12.500 6h3M19 9v3M17.500 10.500h3M7 4v3M5.500 5.500h3M14.300 7.300l2.400 2.400");
  return svg;
}

// Строка над ответом: какая модель, почему и кнопка «Сменить».
function autoPickLine(message) {
  const pick = parseAutoPick(message.text), agent = message.author, line = node("div", "auto-pick"), text = node("p");
  line.dataset.seq = message.seq;
  text.append(node("strong", "", autoChoiceName(agent, pick)), node("span", "", ` ${trCore(pick.title)}: ${trCore(pick.why)}`));
  line.append(autoGlyph(), text, settingsButton(tr("Сменить"), () => openModelPicker(agent, message.room_id || activeId), "auto-change"));
  return line;
}
function openModelPicker(agent, roomId) {
  const place = modePlace(roomId);
  if (place === mainPlace) { composerAgent = agent; renderComposerControls(rooms.get(activeId)); }
  showComposerPopover("model-toggle", place);
}

// Первый пункт списка моделей.
function autoModelOption(edit, busy) {
  const item = node("button", "model-option auto-option"), text = node("span");
  item.type = "button";
  item.disabled = busy;
  item.dataset.model = AUTO_MODEL;
  item.setAttribute("aria-pressed", String(edit.model === AUTO_MODEL));
  text.append(node("strong", "", autoModelName), node("small", "", tr("Простой задаче быстрая модель, сложной сильная. Выбор делается один раз на чат.")));
  const check = node("span", "model-check", "✓");
  check.setAttribute("aria-hidden", "true");
  item.append(autoGlyph(), text, check);
  item.addEventListener("click", () => {
    if (edit.model !== AUTO_MODEL) void changeModelSettings({model: AUTO_MODEL, effort: "", fast: false}, item);
  });
  const row = node("div", "model-row");
  row.append(item);
  return row;
}

// Человек пишет, что не получилось: над полем ввода стоит предложение. Без согласия модель не меняется.
// Над полем ввода бывает несколько предложений сразу. У каждого своя полоса, ближе всех к полю — «модель сильнее».
function offerBar(place, kind = "") {
  return place.form.parentElement?.querySelector(":scope > .auto-offer" + (kind ? "." + kind : ":not(.return-offer, .pace-offer)")) || null;
}
function showOffer(place, next, kind = "") {
  const bar = offerBar(place, kind);
  if (bar) bar.replaceWith(next); else (kind && offerBar(place) || place.form).before(next);
}
function renderAutoOffer(place) {
  const room = rooms.get(place.id), [agent, pick] = Object.entries(room?.auto || {}).find(([, item]) => item.offer && item.next) || [];
  const bar = offerBar(place);
  if (!pick) return bar?.remove();
  const key = [room.id, agent, pick.next.model, pick.next.effort].join();
  if (bar?.dataset.key === key) return;
  const next = node("div", "auto-offer"), text = node("p");
  next.dataset.key = key;
  next.setAttribute("role", "status");
  text.append(node("strong", "", tr("Не получилось?")), " " + tr`Можно взять модель сильнее: ${autoChoiceName(agent, pick.next)}.`);
  const answer = accept => async () => {
    for (const button of next.querySelectorAll("button")) button.disabled = true;
    try { await request(roomPath(room.id, `/agents/${agent}/raise`), "POST", {accept}); }
    catch (error) {
      showChatError(room.id, error);
      for (const button of next.querySelectorAll("button")) button.disabled = false;
    }
  };
  next.append(autoGlyph(), text, settingsButton(tr("Взять и решить заново"), answer(true), "auto-take"), settingsButton(tr("Не надо"), answer(false), "auto-change"));
  showOffer(place, next);
}

// Настройки: какую модель брать для простых, обычных и сложных задач. Пустое место в таблице заполняет Mecode.
function autoModelsCard(config, catalog) {
  const table = structuredClone(config.auto_models || {});
  const rows = agents.map(agent => {
    const models = (catalog[agent] || []).filter(model => model.id), group = node("div", "auto-table");
    group.setAttribute("role", "group");
    group.setAttribute("aria-label", names[agent]);
    group.append(node("strong", "", names[agent]));
    for (const [load, title] of autoLoads) {
      const saved = table[agent]?.[load] || {model: "", effort: ""};
      const options = [["", tr("Выберет Mecode")], ...models.map(model => [model.id, model.name || model.id])];
      if (saved.model && !models.some(model => model.id === saved.model)) options.push([saved.model, saved.model]);
      const model = settingsSelect(options, saved.model), effort = node("select");
      model.className = effort.className = "bb-select";
      model.setAttribute("aria-label", `${names[agent]} · ${title} · ${tr("модель")}`);
      effort.setAttribute("aria-label", `${names[agent]} · ${title} · ${tr("рассуждение")}`);
      const levels = () => {
        const known = models.find(item => item.id === model.value)?.efforts || ["low", "medium", "high", "xhigh", "max"];
        effort.replaceChildren(new Option(tr("Уровень по задаче"), ""), ...known.filter(level => level !== "persistent").map(level => new Option(effortLabels[level] || level, level)));
        effort.value = known.includes(saved.effort) ? saved.effort : "";
      };
      levels();
      const save = async () => {
        const next = {model: model.value, effort: effort.value};
        model.disabled = effort.disabled = true;
        try {
          await saveCoreSettings({auto_models: {[agent]: {[load]: next}}});
          Object.assign(saved, next);
          showError("settings-error", null);
        } catch (error) {
          model.value = saved.model;
          showError("settings-error", error);
        } finally {
          model.disabled = effort.disabled = false;
          levels();
        }
      };
      model.addEventListener("change", save);
      effort.addEventListener("change", save);
      group.append(node("span", "", title), model, effort);
    }
    return group;
  });
  const card = bbCard(tr("Подбор модели"), ...rows);
  card.id = "auto-models";
  card.querySelector(".bb-card-body").prepend(node("p", "auto-note",
    tr("Работает, когда в списке моделей выбрано «Подобрать самому». Очевидные задачи Mecode оценивает сам, остальные одним словом оценивает быстрая модель того же агента. Когда лимит почти кончился, модель берётся экономнее.")));
  return card;
}
