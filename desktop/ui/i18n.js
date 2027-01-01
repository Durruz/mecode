"use strict";
// Язык окна. Русский текст стоит прямо в коде и служит ключом: tr("Закрыть"), tr`Открыть ${имя}`.
// Перевод лежит в lang/<код>.json. Чего там нет, показывается по-русски.
//
// Новый язык: строка в uiLanguages и файл lang/<код>.json. Что осталось перевести, покажет
// `node desktop/i18n/i18n.mjs todo <код>`. Файл подключён первым: остальным скриптам язык нужен сразу.
const uiLanguages = {
  ru: {name: "Русский", locale: "ru"}, // i18n: название языка на нём самом
  en: {name: "English", locale: "en"}
};
const languageKey = "mecode.language";

// Выбор человека, иначе язык Windows, иначе английский. Кто пользовался Mecode до выбора языка, остаётся с русским.
function pickLanguage(saved, used, wanted) {
  if (Object.hasOwn(uiLanguages, saved ?? "")) return saved;
  if (used) return "ru";
  for (const tag of wanted || []) {
    const code = String(tag).toLowerCase().split("-")[0];
    if (Object.hasOwn(uiLanguages, code)) return code;
  }
  return "en";
}
const uiLanguage = pickLanguage(localStorage.getItem(languageKey), localStorage.getItem("mecode.setup.completed"), navigator.languages);
// Для дат и чисел берём страну из настроек Windows, если язык совпал: в Британии день стоит перед месяцем.
const uiLocale = (navigator.languages || []).find(tag => tag.split("-")[0] === uiLanguage) || uiLanguages[uiLanguage].locale;
// Запоминаем сразу: после первого запуска язык не должен зависеть от того, закончил ли человек настройку.
localStorage.setItem(languageKey, uiLanguage);
document.documentElement.lang = uiLanguage;

function loadWords(code) {
  if (code === "ru") return null;
  try {
    // Остальные скрипты ждут словарь, поэтому запрос синхронный: файл лежит внутри программы.
    const request = new XMLHttpRequest();
    request.open("GET", `lang/${code}.json`, false);
    request.send();
    return JSON.parse(request.responseText);
  } catch (error) {
    console.error(tr("Словарь не загрузился"), code, error);
    return null;
  }
}
const {tr, trCore} = makeTranslator(uiLanguage, loadWords(uiLanguage));
// «Штаб» берёт перевод из window: const туда сам не попадает.
Object.assign(globalThis, {tr, trCore});

function makeTranslator(language, words) {
  const ui = new Map(Object.entries(words?.ui || {})), core = new Map(Object.entries(words?.core || {}));
  const fill = (text, values) => values.length ? text.replace(/\{(\d+)\}/g, (hole, i) => i < values.length ? values[i] : hole) : text;
  // Пробелы по краям и пометка после «¦» к переводу не относятся. Пометка различает одинаковые слова: tr("Открыт¦терминал").
  const find = (text, list) => {
    const bare = text.trim(), found = list.get(bare);
    if (found === undefined) return text.replace(/¦[^\s¦]*/, "");
    const at = text.indexOf(bare);
    return text.slice(0, at) + found + text.slice(at + bare.length);
  };
  function tr(text, ...values) {
    // Готовая строка из шаблона: tr`Открыть ${имя}` ищет «Открыть {0}».
    if (Array.isArray(text)) text = text.reduce((all, part, i) => `${all}{${i - 1}}${part}`);
    return fill(find(String(text), ui), values);
  }
  // Форма слова для числа. Формы идут в порядке CLDR: у русского «файл|файла|файлов», у английского «file|files».
  const rules = new Intl.PluralRules(language), order = ["zero", "one", "two", "few", "many", "other"];
  const kinds = order.filter(kind => rules.resolvedOptions().pluralCategories.includes(kind));
  tr.count = (count, forms) => {
    const list = find(forms, ui).split("|");
    // Без перевода остаются русские формы, и выбирать их нужно по-русски.
    const own = language === "ru" || ui.has(forms.trim());
    const kind = own ? kinds.indexOf(rules.select(count)) : ["one", "few", "many"].indexOf(new Intl.PluralRules("ru").select(count));
    return list[kind] ?? list[list.length - 1];
  };

  // Сообщения ядра приходят по-русски, часть из них уже в истории чатов. Известные узнаём по словарю целиком или по образцу.
  let patterns = null;
  const known = new Map();
  function whole(text) {
    const found = core.get(text) ?? ui.get(text);
    if (found !== undefined) return found;
    patterns ??= [...core].filter(([key]) => /\{\d+\}/.test(key)).map(([key, value]) => {
      const holes = [];
      const source = key.split(/\{(\d+)\}/).map((part, i) => i % 2 ? (holes.push(part), "([^]*?)") : part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("");
      return {start: key.split(/\{\d+\}/)[0], size: key.length, holes, value, test: new RegExp(`^${source}$`)};
    }).sort((a, b) => b.size - a.size);
    for (const {start, holes, value, test} of patterns) {
      const match = text.startsWith(start) && test.exec(text);
      if (match) return value.replace(/\{(\d+)\}/g, (hole, i) => holes.includes(i) ? trCore(match[holes.indexOf(i) + 1]) : hole);
    }
    return null;
  }
  function trCore(text) {
    if (language === "ru" || typeof text !== "string" || !/[а-яё]/i.test(text)) return text;
    if (known.has(text)) return known.get(text);
    const bare = text.trim();
    let result = whole(bare);
    if (result === null) {
      // Ошибки склеены из причин: «что не вышло: почему». Переводим самое длинное известное начало, затем остаток.
      const lines = bare.split("\n"), first = bare.indexOf(": ");
      if (lines.length > 1) result = lines.map(trCore).join("\n");
      else if (first < 1) result = bare;
      else {
        let cut = bare.lastIndexOf(": ");
        while (cut > first && whole(bare.slice(0, cut)) === null) cut = bare.lastIndexOf(": ", cut - 1);
        result = (whole(bare.slice(0, cut)) ?? trCore(bare.slice(0, cut))) + ": " + trCore(bare.slice(cut + 2));
      }
    }
    result = text.replace(bare, () => result);
    if (known.size > 2000) known.clear();
    known.set(text, result);
    return result;
  }
  return {tr, trCore};
}

// Текст ошибки для показа человеку. Сравнивать его с русскими словами ядра нельзя: берите error.message.
function errorText(error) { return trCore(String(error?.message || error || "")); }

// Готовая разметка страницы: подписи, подсказки и тексты полей.
function translatePage(root) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
  for (let item = walker.currentNode; item; item = walker.nextNode()) {
    if (item.nodeType === Node.TEXT_NODE) {
      if (/[а-яё]/i.test(item.data)) item.data = tr(item.data);
      continue;
    }
    for (const {name, value} of [...item.attributes]) {
      if (/[а-яё]/i.test(value) && /^(aria-label|title|placeholder|alt|value|data-short)$/.test(name)) item.setAttribute(name, tr(value));
    }
  }
}
if (uiLanguage !== "ru") translatePage(document.documentElement);

// Как язык называется на языке окна: «английский», «English».
function languageName(code) {
  return new Intl.DisplayNames(uiLocale, {type: "language"}).of(code);
}
// Тексты собираются при загрузке скриптов, поэтому новый язык включает перезагрузка окна. Черновики она сохраняет.
function setLanguage(code) {
  if (!Object.hasOwn(uiLanguages, code)) return;
  localStorage.setItem(languageKey, code);
  if (code !== uiLanguage) location.reload();
}
