// Все русские тексты Mecode: где стоят, обёрнуты ли в tr() и какой у них ключ в словаре.
import fs from "node:fs";
import path from "node:path";
import {fileURLToPath} from "node:url";
import {lex, lineOf, russian} from "./lexer.mjs";

export const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
export const ui = path.join(root, "desktop/ui");
const read = file => fs.readFileSync(path.join(root, file), "utf8").replaceAll("\r\n", "\n");

// Русское слово, которое не показывается, а сравнивается с текстом ядра, набранной командой или записью в истории,
// отмечает комментарий «// i18n: …» в конце строки. У команд чата так же не переводятся русские имена.
const kept = (line, before) => /\/\/ i18n: /.test(line) || /\balias: $/.test(before);
const letter = /^[ёе]$/; // поиск не различает «ё» и «е»

export function uiFiles() {
  return fs.readdirSync(ui).filter(name => name.endsWith(".js")).sort();
}
/** Тексты одного скрипта окна. `state`: wrapped — в tr(), bare — забыли обернуть, kept — нарочно по-русски. */
export function scriptTexts(name, source = read(`desktop/ui/${name}`)) {
  const lines = source.split("\n");
  return lex(source).filter(item => item.kind !== "regex" && russian.test(item.text)).map(item => {
    const before = source.slice(Math.max(0, item.start - 200), item.start), quoted = source.slice(item.start, item.end);
    const text = item.kind === "string" ? new Function(`return ${quoted}`)() : new Function(`return ${JSON.stringify(item.text).replaceAll("\\\\", "\\")}`)();
    const wrapped = item.kind === "string" ? /\btr\(\s*$/.test(before) || /\btr\.count\([^\n]*,\s*$/.test(before) : /\btr$/.test(before);
    const state = wrapped ? "wrapped" : letter.test(text) || kept(lines[lineOf(source, item.start) - 1], before) ? "kept" : "bare";
    return {...item, text, key: text.trim(), state, file: name, line: lineOf(source, item.start)};
  });
}
export function pageTexts(name) {
  const source = read(`desktop/ui/${name}`).replace(/<!--[^]*?-->|<(script|style)[^]*?<\/\1>/g, all => all.replace(/[^\n]/g, " "));
  const plain = text => text.replaceAll("&nbsp;", "\u00a0").replaceAll("&quot;", '"').replaceAll("&lt;", "<").replaceAll("&gt;", ">").replaceAll("&amp;", "&");
  return [...source.matchAll(/>([^<]+)<|\s(?:aria-label|title|placeholder|alt|value|data-short)="([^"]*)"/g)]
    .map(match => ({key: plain(match[1] ?? match[2]).trim(), file: name, line: lineOf(source, match.index)})).filter(item => russian.test(item.key));
}

// Сообщения, которые ядро собирает из кусков: перевести их можно только целиком.
const joined = [
  "{0}: контекст сжат, {1} → {2} токенов", "{0}: контекст сжат, {1} → {2} токенов. Пожелания к сжатию Codex не принимает",
  "{0}: контекст сжат, было {1} токенов", "{0}: контекст сжат, было {1} токенов. Пожелания к сжатию Codex не принимает",
  "{0}: контекст сжат. Пожелания к сжатию Codex не принимает"
];
/** Сообщения Rust. Журнал, тесты и тексты с парой в `words::say` сюда не входят: у них английский рядом. */
export function coreTexts() {
  const out = joined.map(key => ({key, file: "desktop/i18n/texts.mjs", line: 1}));
  const walk = dir => fs.readdirSync(path.join(root, dir), {withFileTypes: true}).flatMap(entry =>
    entry.isDirectory() ? walk(`${dir}/${entry.name}`) : /\.rs$/.test(entry.name) && !/tests\.rs$/.test(entry.name) ? [`${dir}/${entry.name}`] : []);
  for (const file of ["crates/mecode-core/src", "crates/mecode-server/src", "desktop/src"].flatMap(walk)) {
    let source = read(file);
    const tests = source.search(/#\[cfg\((all\()?test/);
    if (tests >= 0) source = source.slice(0, tests);
    for (const item of lex(source, {rust: true})) {
      if (item.kind !== "string" || !russian.test(item.text)) continue;
      if (/\b(say(_format!)?|expect)\(\s*$/.test(source.slice(Math.max(0, item.start - 200), item.start))) continue;
      if (/\/\/ i18n: /.test(source.split("\n")[lineOf(source, item.start) - 1])) continue;
      if (/(tracing::\w+!|\b(warn|info|error|debug)!)\([^;]*$/.test(source.slice(Math.max(0, item.start - 160), item.start))) continue;
      let hole = 0;
      const text = (item.raw ? item.text : item.text.replace(/\\\n\s*/g, "").replace(/\\u\{([\da-f]+)\}/gi, (_, code) => String.fromCodePoint(parseInt(code, 16)))
        .replace(/\\(.)/g, (_, c) => ({n: "\n", t: "\t", r: "\r", "0": "\0"})[c] ?? c));
      const key = text.replace(/\{\{|\}\}|\{[^{}\n]{0,60}\}/g, part => part === "{{" ? "{" : part === "}}" ? "}" : `{${hole++}}`).trim();
      out.push({key, file, line: lineOf(source, item.start)});
    }
  }
  return out;
}

export const wordsFile = code => path.join(ui, "lang", `${code}.json`);
export function words(code) {
  return fs.existsSync(wordsFile(code)) ? JSON.parse(fs.readFileSync(wordsFile(code), "utf8")) : {ui: {}, core: {}};
}
/** Ключи словаря и места, где они встречаются. */
export function keys() {
  const group = list => {
    const found = new Map();
    for (const {key, file, line} of list) found.set(key, [...(found.get(key) || []), `${file}:${line}`]);
    return found;
  };
  const inWindow = group([...["index.html", "services.html"].flatMap(pageTexts), ...uiFiles().flatMap(name => scriptTexts(name).filter(item => item.state === "wrapped"))]);
  const core = group(coreTexts().filter(item => !inWindow.has(item.key)));
  return {ui: inWindow, core};
}
