// Русские тексты в исходниках: строки, шаблоны и регулярные выражения с их местом в файле.
// Разбор нарочно простой: комментарии пропускаются, остальное не толкуется.
export const russian = /[А-Яа-яЁё]/;

/** @returns {{kind:"string"|"template"|"regex", text:string, start:number, end:number, holes:number}[]} */
export function lex(source, {rust = false} = {}) {
  const out = [];
  scan(0, source.length);
  return out;

  function string(from, quote) {
    let i = from + 1;
    while (i < source.length && source[i] !== quote) i += source[i] === "\\" ? 2 : 1;
    return i + 1;
  }
  function template(from) {
    let i = from + 1, text = "", holes = 0;
    while (i < source.length && source[i] !== "`") {
      if (source[i] === "\\") { text += source.slice(i, i + 2); i += 2; continue; }
      if (source[i] !== "$" || source[i + 1] !== "{") { text += source[i++]; continue; }
      const open = i + 2;
      let depth = 1;
      i = open;
      while (i < source.length && depth) {
        const c = source[i];
        if (c === "`") { i = template(i).end; continue; }
        if (c === '"' || c === "'") { i = string(i, c); continue; }
        if (c === "{") depth++;
        if (c === "}") depth--;
        i++;
      }
      text += `{${holes++}}`;
      nested.push([open, i - 1]);
    }
    return {text, holes, end: i + 1};
  }
  var nested;
  function scan(from, to) {
    let i = from, before = "";
    while (i < to) {
      const c = source[i], next = source[i + 1];
      if (c === "/" && next === "/") { i = source.indexOf("\n", i); if (i < 0) i = to; continue; }
      if (c === "/" && next === "*") { i = source.indexOf("*/", i + 2) + 2 || to; continue; }
      if (rust && c === "r" && !/\w/.test(source[i - 1] || "") && /^r#*"/.test(source.slice(i, i + 8))) {
        const hashes = /^#*/.exec(source.slice(i + 1))[0], start = i + 2 + hashes.length, end = source.indexOf(`"${hashes}`, start);
        out.push({kind: "string", text: source.slice(start, end), start: i, end: end + 1 + hashes.length, holes: 0, raw: true});
        i = end + 1 + hashes.length; before = '"';
        continue;
      }
      if (rust && c === "'") {
        const char = /^'(\\[^']+|[^'\\])'/u.exec(source.slice(i, i + 14));
        i += char ? char[0].length : 1; before = "'";
        continue;
      }
      if (c === '"' || (c === "'" && !rust)) {
        const end = string(i, c);
        out.push({kind: "string", text: source.slice(i + 1, end - 1), start: i, end, holes: 0});
        i = end; before = '"';
        continue;
      }
      if (c === "`" && !rust) {
        nested = [];
        const found = template(i), inner = nested;
        out.push({kind: "template", text: found.text, start: i, end: found.end, holes: found.holes});
        for (const [a, b] of inner) if (!out.some(item => item.start >= a && item.end <= b)) scan(a, b);
        i = found.end; before = '"';
        continue;
      }
      if (c === "/" && !rust && (/[=(,:;!&|?{}[\n+>~]/.test(before) || !before || /\b(return|typeof|case|in|of)\s*$/.test(source.slice(Math.max(0, i - 9), i)))) {
        let end = i + 1, set = false;
        while (end < to && source[end] !== "\n" && (source[end] !== "/" || set)) {
          if (source[end] === "\\") end++;
          else if (source[end] === "[") set = true;
          else if (source[end] === "]") set = false;
          end++;
        }
        if (source[end] === "/") {
          out.push({kind: "regex", text: source.slice(i + 1, end), start: i, end: end + 1, holes: 0});
          i = end + 1; before = '"';
          continue;
        }
      }
      if (!/\s/.test(c)) before = c;
      i++;
    }
  }
}
export const lineOf = (source, at) => source.slice(0, at).split("\n").length;
