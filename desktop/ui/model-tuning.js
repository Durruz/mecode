"use strict";
// Настройка модели подключения: рассуждение, длина ответа, температура и остальное, что принимает сервис.
// Пустое поле не отправляется, тогда решает сервис. Запрос собирает ядро (agents/tuning.rs).
// Карточку показывают и настройки, и окно локальных серверов, поэтому помощники здесь свои.

const tuningLevels = [["", tr("По умолчанию")], ["none", tr("Выключено")], ["minimal", tr("Минимальное")], ["low", tr("Низкое")], ["medium", tr("Среднее")],
  ["high", tr("Высокое")], ["xhigh", tr("Очень высокое")], ["max", tr("Максимальное")]];
// Имя в настройках, имена в запросе (по ним же сервис говорит о поддержке), подпись, пределы. Дробные хранятся в сотых.
const tuningNumbers = [
  {key: "max_tokens", names: ["max_tokens", "max_completion_tokens"], label: tr("Лимит токенов ответа"), min: 1, max: 1048576, step: 1, range: tr("до 1 млн")},
  {key: "temperature", names: ["temperature"], label: tr("Температура"), min: 0, max: 2, step: .01, range: "0–2"},
  {key: "top_p", names: ["top_p"], label: "Top P", min: 0, max: 1, step: .01, range: "0–1"},
  {key: "frequency", names: ["frequency_penalty"], label: "Frequency penalty", min: -2, max: 2, step: .01, range: "−2…2"},
  {key: "presence", names: ["presence_penalty"], label: "Presence penalty", min: -2, max: 2, step: .01, range: "−2…2"},
  {key: "seed", names: ["seed"], label: "Seed", min: 0, max: 2147483647, step: 1, range: tr("целое число")}
];
const tuningNames = {reasoning: ["reasoning_effort", "reasoning", "include_reasoning"], stop: ["stop"], ...Object.fromEntries(tuningNumbers.map(({key, names}) => [key, names]))};
const tuningKey = name => Object.keys(tuningNames).find(key => tuningNames[key].includes(name)) || "";
// Настройка прежних версий: три параметра на все модели.
const oldTuning = old => old ? {temperature: old.temperature_percent, top_p: old.top_p_percent, max_tokens: old.max_tokens} : null;
// Сервис рассказал о модели и этого параметра не назвал. Молчит — считаем, что параметр есть.
function tuningKnown(ability, key) { return !ability?.supported?.length || tuningNames[key].some(name => ability.supported.includes(name)); }
// Перевод строки — самая частая стоп-последовательность, в поле её пишут как \n.
const stopLines = text => text.split("\n").filter(line => line.trim()).slice(0, 4).map(line => line.replaceAll("\\n", "\n"));
const stopText = list => (list || []).map(line => line.replaceAll("\n", "\\n")).join("\n");

// `models()` — известные модели, первая из них основная. `run` выполняет долгое действие и показывает ошибку, `check` спрашивает модель.
function modelTuning({saved, old, modelEfforts = [], models, run, check, report}) {
  const drafts = new Map(Object.entries(saved || {})), refused = new Map();
  if (!drafts.size && old) drafts.set("", oldTuning(old));
  let abilities = Object.fromEntries(modelEfforts.map(([id, efforts]) => [id, {efforts}]));
  const box = node("details", "cx-tuning"), fields = node("div", "cx-pair"), rows = {};
  const field = (key, label, range, input) => {
    const row = node("label", ""), title = node("span", "cx-range", label);
    if (range) title.append(node("small", "", range));
    input.setAttribute("aria-label", label);
    input.classList.add("bb-input");
    row.append(title, input);
    row.dataset.field = key;
    rows[key] = row;
    return row;
  };
  const select = options => {
    const input = node("select");
    for (const [value, label] of options) input.append(Object.assign(node("option", "", label), {value}));
    return input;
  };
  const target = select([]), reasoning = select(tuningLevels), stop = node("textarea"), system = node("textarea"), stream = node("input");
  const count = node("small", ""), about = node("p", "cx-note"), flow = node("label", "cx-forget");
  const numbers = tuningNumbers.map(({key, label, min, max, step, range}) => {
    const input = Object.assign(node("input"), {type: "number", min, max, step, placeholder: tr("По умолчанию"), autocomplete: "off"});
    return {key, input, part: step < 1 ? 100 : 1, row: field(key, label, range, input)};
  });
  stop.rows = 2;
  stop.placeholder = tr("По одной на строке, до четырёх. Перевод строки пишите как \\n");
  system.rows = 3;
  system.maxLength = 2000;
  system.placeholder = tr("Например: отвечай кратко и по делу");
  stream.type = "checkbox";
  flow.append(stream, document.createTextNode(tr("Показывать ответ, пока он печатается")));
  const head = field("target", tr("Для какой модели"), "", target), stops = field("stop", tr("Стоп-последовательности"), "", stop), rules = field("system", tr("Инструкция для модели"), "", system);
  rules.firstChild.append(count);
  fields.append(field("reasoning", tr("Рассуждение"), "", reasoning), ...numbers.map(({row}) => row));

  const read = () => {
    const value = {};
    for (const {key, input, part, row} of numbers) if (!row.hidden && input.value !== "") value[key] = Math.round(input.valueAsNumber * part);
    if (reasoning.value && !rows.reasoning.hidden) value.reasoning = reasoning.value;
    if (!rows.stop.hidden && stopLines(stop.value).length) value.stop = stopLines(stop.value);
    if (system.value.trim()) value.system = system.value.trim();
    if (!stream.checked) value.whole = true;
    return value;
  };
  const mark = () => {
    const own = target.value, bad = refused.get(own || models()[0]) || new Set();
    for (const [key, row] of Object.entries(rows)) row.classList.toggle("is-refused", bad.has(key));
    count.textContent = `${system.value.length} / 2000`;
    reset.textContent = own ? tr("Как у всех моделей") : tr("Сбросить");
    reset.disabled = !drafts.has(own);
  };
  const paint = () => {
    const own = target.value, value = drafts.get(own) || drafts.get("") || {}, ability = own ? abilities[own] : null;
    for (const {key, input, part} of numbers) input.value = value[key] == null ? "" : value[key] / part;
    const levels = ability?.efforts;
    for (const option of reasoning.options) option.hidden = Boolean(option.value && levels && !levels.includes(option.value));
    reasoning.value = levels && !levels.includes(value.reasoning) ? "" : value.reasoning || "";
    stop.value = stopText(value.stop);
    system.value = value.system || "";
    stream.checked = !value.whole;
    for (const key of Object.keys(tuningNames)) rows[key].hidden = !tuningKnown(ability, key);
    if (levels) rows.reasoning.hidden = !levels.length;
    numbers[0].input.max = ability?.max_tokens || tuningNumbers[0].max;
    about.textContent = ability?.supported?.length ? tr("Показано только то, что эта модель принимает: так сообщил сервис.")
      : tr("Пустое поле не отправляется, решает сервис. Что модель принимает, многие сервисы не сообщают: нажмите «Проверить настройку».");
    mark();
  };
  const list = () => {
    const known = [...new Set([...drafts.keys(), ...models()].filter(Boolean))].slice(0, 500), now = target.value;
    target.replaceChildren(...[["", tr("Для всех моделей")], ...known.map(id => [id, drafts.has(id) ? tr`${id} · своя настройка` : id])].map(([value, label]) => Object.assign(node("option", "", label), {value})));
    target.value = known.includes(now) ? now : "";
  };
  const reset = settingsButton("", () => { drafts.delete(target.value); refused.delete(target.value || models()[0]); list(); paint(); }, "bb-button");
  const changed = () => {
    const own = target.value, value = read(), fresh = !drafts.has(own);
    // Своя настройка модели остаётся своей, даже если пустая: общая ей не подошла.
    if (own || Object.keys(value).length) drafts.set(own, value); else drafts.delete(own);
    refused.delete(own || models()[0]);
    if (fresh) list();
    mark();
  };
  for (const input of [reasoning, stop, system, stream, ...numbers.map(({input}) => input)]) input.addEventListener("input", changed);
  target.addEventListener("change", paint);
  const labels = key => rows[key]?.querySelector(".cx-range")?.firstChild.textContent || key;
  const probe = settingsButton(tr("Проверить настройку"), () => run(async () => {
    const model = target.value || models()[0], value = read();
    if (!model) throw Error(tr("Выберите модель из каталога или введите ID вручную."));
    if (!numbers.every(({input}) => input.reportValidity())) return;
    if (!await confirmChatAction(tr("Проверить настройку?"), model + "\n" + tr("Модель получит короткий запрос с этой настройкой. Если откажет, Mecode проверит каждый параметр отдельно, до десяти запросов. Возможен расход токенов."), tr("Отправить"))) return;
    report(tr("Жду ответа модели…"));
    const found = await check(model, value), keys = found.map(([name]) => tuningKey(name)).filter(Boolean);
    refused.set(model, new Set(keys));
    mark();
    if (!found.length) return report(tr`${model}: настройка принята.`);
    const reason = trCore(found[0][1]);
    report(keys.length ? tr`${model} не принимает: ${keys.map(labels).join(", ")}. Уберите это, иначе она будет отвечать отказом. ${reason}` : tr`${model} не принимает эти параметры вместе. ${reason}`, true);
  }), "bb-button");
  const row = node("div", "cx-actions");
  row.append(probe, reset);
  const priority = node("p", "cx-note", tr("Выбранный в чате уровень рассуждения важнее этой настройки. «Авто» использует её и на доске, и в «Команде»."));
  box.append(node("summary", "", tr("Настройка модели")), head, about, priority, fields, stops, rules, flow, row);
  list();
  paint();
  return {node: box,
    /** Каталог загружен заново или сменилась основная модель. */
    refresh(next) { if (next) abilities = next; list(); paint(); },
    /** Открывает настройку конкретной модели: сюда приводит кнопка из чата. */
    show(model) { box.open = true; if ([...target.options].some(option => option.value === model)) target.value = model; paint(); box.scrollIntoView({block: "center"}); },
    valid: () => numbers.every(({input}) => { if (!input.checkValidity()) box.open = true; return input.reportValidity(); }),
    efforts: () => Object.entries(abilities).filter(([, a]) => Array.isArray(a.efforts)).map(([id, a]) => [id, a.efforts]),
    value: () => Object.fromEntries(drafts)};
}
