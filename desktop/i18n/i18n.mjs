// Перевод окна. Запуск из корня проекта:
//   node desktop/i18n/i18n.mjs check               — что забыли обернуть в tr() и сколько переведено
//   node desktop/i18n/i18n.mjs wrap                — обернуть новые тексты автоматически
//   node desktop/i18n/i18n.mjs todo en [файл…]     — что перевести: номер и текст; список запоминается
//   node desktop/i18n/i18n.mjs merge en ответы.txt — добавить переводы: строки «номер<Tab>перевод»
//   node desktop/i18n/i18n.mjs prune en            — убрать переводы текстов, которых больше нет
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import {keys, scriptTexts, ui, uiFiles, words, wordsFile} from "./texts.mjs";

const [command = "check", code, ...rest] = process.argv.slice(2);
const listFile = path.join(os.tmpdir(), `mecode-i18n-${code}.json`);
const save = (language, value) => {
  const sorted = part => Object.fromEntries(Object.entries(part).sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0));
  fs.writeFileSync(wordsFile(language), JSON.stringify({ui: sorted(value.ui), core: sorted(value.core)}, null, 1) + "\n");
};
const escape = text => text.replaceAll("\\", "\\\\").replaceAll("\n", "\\n").replaceAll("\t", "\\t");
const unescape = text => text.replace(/\\([\\nt])/g, (_, c) => ({n: "\n", t: "\t"})[c] ?? c);
const holes = text => [...text.matchAll(/\{\d+\}/g)].map(String).sort().join();

if (command === "wrap") {
  let count = 0;
  for (const name of uiFiles()) {
    const file = path.join(ui, name), original = fs.readFileSync(file, "utf8"), windows = original.includes("\r\n");
    const source = original.replaceAll("\r\n", "\n"), marks = [];
    for (const item of scriptTexts(name, source).filter(item => item.state === "bare")) {
      const isKey = item.kind === "string" && source.slice(item.end).trimStart()[0] === ":" && "{,".includes(source.slice(0, item.start).trimEnd().at(-1));
      marks.push([item.start, item.kind === "template" ? "tr" : isKey ? "[tr(" : "tr("]);
      if (item.kind === "string") marks.push([item.end, isKey ? ")]" : ")"]);
      count++;
    }
    if (!marks.length) continue;
    let result = "", at = 0;
    for (const [place, text] of marks.sort((a, b) => a[0] - b[0])) { result += source.slice(at, place) + text; at = place; }
    result += source.slice(at);
    fs.writeFileSync(file, windows ? result.replaceAll("\n", "\r\n") : result);
  }
  console.log(`Обёрнуто: ${count}`);
} else if (command === "check") {
  const bare = uiFiles().flatMap(name => scriptTexts(name).filter(item => item.state === "bare"));
  for (const item of bare) console.log(`не обёрнуто ${item.file}:${item.line} ${item.text.slice(0, 80)}`);
  const all = keys();
  for (const file of fs.readdirSync(path.join(ui, "lang")).filter(name => name.endsWith(".json"))) {
    const language = file.slice(0, -5), known = words(language);
    for (const part of ["ui", "core"]) {
      const ready = [...all[part].keys()].filter(key => known[part][key] !== undefined).length;
      console.log(`${language} · ${part === "ui" ? "окно" : "ядро"}: ${ready} из ${all[part].size}`);
    }
  }
  process.exitCode = bare.length ? 1 : 0;
} else if (command === "todo") {
  const known = words(code), list = [];
  for (const [part, found] of Object.entries(keys())) for (const [key, places] of found) {
    if (known[part][key] === undefined && (!rest.length || places.some(place => rest.some(name => place.includes(name))))) list.push([part, key]);
  }
  fs.writeFileSync(listFile, JSON.stringify(list));
  console.log(list.map(([, key], i) => `${i}\t${escape(key)}`).join("\n"));
} else if (command === "merge") {
  const list = JSON.parse(fs.readFileSync(listFile, "utf8")), known = words(code), wrong = [];
  let count = 0;
  for (const line of fs.readFileSync(rest[0], "utf8").split(/\r?\n/)) {
    const match = /^(\d+)\t(.+)$/.exec(line);
    if (!match) { if (line.trim()) wrong.push(`не понял: ${line.slice(0, 80)}`); continue; }
    const [part, key] = list[match[1]] || [], value = unescape(match[2]).trim();
    if (!key) wrong.push(`нет номера ${match[1]}`);
    else if (holes(key) !== holes(value)) wrong.push(`${match[1]}: подстановки не совпали: ${key} → ${value}`);
    else { known[part][key] = value; count++; }
  }
  save(code, known);
  console.log(`Добавлено: ${count}`);
  for (const text of wrong) console.log(text);
} else if (command === "prune") {
  const known = words(code), all = keys();
  for (const part of ["ui", "core"]) for (const key of Object.keys(known[part])) if (!all[part].has(key)) { delete known[part][key]; console.log("убрано:", key.slice(0, 80)); }
  save(code, known);
}
