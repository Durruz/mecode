//! Окно программы текстом: короткий список элементов с постоянными номерами и разница между двумя взглядами.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::guard;

/// Элемент окна, как его увидел драйвер.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Node {
    pub(crate) depth: usize,
    /// Ссылка драйвера. Пусто — нажать нельзя, это надпись или рамка.
    pub(crate) link: String,
    pub(crate) role: String,
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) note: String,
    pub(crate) native: String,
    pub(crate) states: Vec<String>,
    /// Вложенные элементы прочитаны не все.
    pub(crate) cut: bool,
}

/// То, на что можно нажать: номер для агента ведёт сюда.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Element {
    pub(crate) window: String,
    pub(crate) link: String,
    pub(crate) role: String,
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) secret: bool,
}

impl Element {
    /// Как назвать элемент человеку.
    pub(crate) fn title(&self) -> &str {
        if self.name.is_empty() { &self.role } else { &self.name }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Line {
    pub(crate) number: Option<u32>,
    pub(crate) depth: usize,
    pub(crate) text: String,
}

impl Line {
    fn show(&self) -> String {
        match self.number {
            Some(number) => format!("[{number}] {}", self.text),
            None => self.text.clone(),
        }
    }
}

const NAME_CHARS: usize = 120;
const VALUE_CHARS: usize = 300;
/// Дерево глубже этого — ошибка драйвера, а не окно.
const DEPTH: usize = 200;

pub(crate) fn flatten(tree: &Value) -> Vec<Node> {
    let mut nodes = Vec::new();
    walk(tree, 0, &mut nodes);
    nodes
}

fn walk(value: &Value, depth: usize, nodes: &mut Vec<Node>) {
    if !value.is_object() || depth > DEPTH {
        return;
    }
    let text = |key: &str| value[key].as_str().map(tidy).unwrap_or_default();
    nodes.push(Node {
        depth,
        link: text("ref_id"),
        role: text("role").to_lowercase(),
        name: text("name"),
        // Значение поля может быть многострочным: абзацы нужны, лишние пробелы нет.
        value: value["value"].as_str().map(|v| v.trim().to_owned()).unwrap_or_default(),
        note: text("description"),
        native: value["native_id"]["value"].as_str().unwrap_or_default().to_owned(),
        states: value["states"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_lowercase).collect(),
        cut: value["subtree_truncated"] == true || (value["children_count"].as_u64().is_some_and(|n| n > 0) && value["children"].is_null()),
    });
    for child in value["children"].as_array().into_iter().flatten() {
        walk(child, depth + 1, nodes);
    }
}

fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Номера элементов не меняются, пока элемент на месте: агент может ссылаться на то, что видел раньше.
#[derive(Default)]
pub(crate) struct Numbers {
    last: u32,
    known: HashMap<String, HashMap<String, Vec<u32>>>,
}

impl Numbers {
    /// Строки окна для агента. В `elements` остаются только элементы, которые есть сейчас.
    pub(crate) fn read(&mut self, window: &str, nodes: &[Node], elements: &mut HashMap<u32, Element>) -> Vec<Line> {
        elements.retain(|_, element| element.window != window);
        let keys = keys(nodes);
        let mut count: HashMap<&str, usize> = HashMap::new();
        for key in keys.iter().flatten() { *count.entry(key).or_default() += 1; }
        let before = self.known.remove(window).unwrap_or_default();
        let mut now: HashMap<String, Vec<u32>> = HashMap::new();
        let mut lines: Vec<Line> = Vec::new();
        // Напечатанные предки: отступ считается от них, а не от пустых рамок.
        let mut above: Vec<(usize, String)> = Vec::new();
        for (node, key) in nodes.iter().zip(&keys) {
            while above.last().is_some_and(|(depth, _)| *depth >= node.depth) { above.pop(); }
            let secret = guard::secret(node);
            let Some(text) = describe(node, secret) else { continue };
            // Надпись внутри кнопки повторяет имя кнопки.
            if node.link.is_empty() && above.last().is_some_and(|(_, name)| *name == node.name || *name == node.value) { continue; }
            let number = key.as_ref().map(|key| {
                let list = now.entry(key.clone()).or_default();
                // Одинаковые кнопки различимы только по порядку. Их стало больше или меньше — старым номерам верить нельзя.
                let number = before.get(key).filter(|old| old.len() == count[key.as_str()]).and_then(|old| old.get(list.len()).copied())
                    .unwrap_or_else(|| { self.last += 1; self.last });
                list.push(number);
                elements.insert(number, Element {
                    window: window.into(), link: node.link.clone(), role: node.role.clone(), name: node.name.clone(),
                    value: if secret { String::new() } else { node.value.clone() }, secret,
                });
                number
            });
            lines.push(Line { number, depth: above.len(), text });
            above.push((node.depth, node.name.clone()));
        }
        self.known.insert(window.into(), now);
        lines
    }
}

/// По чему элемент узнаётся в следующий раз: роль, имя, номер в программе и названия того, внутри чего он лежит.
/// Содержимое поля и место на экране не считаются.
fn keys(nodes: &[Node]) -> Vec<Option<String>> {
    let mut above: Vec<(usize, &str)> = Vec::new();
    nodes.iter().map(|node| {
        while above.last().is_some_and(|(depth, _)| *depth >= node.depth) { above.pop(); }
        let key = (!node.link.is_empty()).then(|| {
            let path: Vec<&str> = above.iter().map(|(_, name)| *name).collect();
            format!("{}\u{1}{}\u{1}{}\u{1}{}", node.role, node.name, node.native, path.join("\u{2}"))
        });
        if !node.name.is_empty() { above.push((node.depth, &node.name)); }
        key
    }).collect()
}

const STATES: &[&str] = &["disabled", "checked", "mixed", "selected", "expanded", "collapsed", "focused", "readonly", "offscreen", "busy"];

fn describe(node: &Node, secret: bool) -> Option<String> {
    let cut = |text: &str, limit: usize| if text.chars().count() > limit { format!("{}…", text.chars().take(limit).collect::<String>()) } else { text.to_owned() };
    let name = cut(&node.name, NAME_CHARS);
    if node.link.is_empty() {
        // Без ссылки остаются надписи и названия разделов.
        let words = if name.is_empty() { cut(&tidy(&node.value), VALUE_CHARS) } else { name };
        if words.is_empty() { return None; }
        return Some(match node.role.as_str() {
            "statictext" | "text" | "label" | "" => format!("\"{words}\""),
            role => format!("{role} \"{words}\""),
        });
    }
    let mut text = node.role.clone();
    if !name.is_empty() {
        text.push_str(&format!(" \"{name}\""));
    } else if !node.note.is_empty() {
        text.push_str(&format!(" \"{}\"", cut(&node.note, NAME_CHARS)));
    } else if !node.native.is_empty() {
        text.push_str(&format!(" (id {})", cut(&node.native, 40)));
    }
    if secret {
        text.push_str(" = hidden, only the person may fill it in");
    } else if !node.value.is_empty() && node.value != node.name {
        text.push_str(&format!(" = \"{}\"", cut(&node.value.replace('\n', "⏎"), VALUE_CHARS)));
    }
    let states: Vec<&str> = node.states.iter().map(String::as_str).filter(|state| STATES.contains(state)).collect();
    if !states.is_empty() { text.push_str(&format!(" ({})", states.join(", "))); }
    if node.cut { text.push_str(" …"); }
    Some(text)
}

/// Список для агента. `find` оставляет только строки с этим текстом.
pub(crate) fn render(lines: &[Line], find: Option<&str>, limit: usize) -> String {
    let find = find.map(str::to_lowercase).filter(|text| !text.trim().is_empty());
    let fits = |line: &&Line| find.as_ref().is_none_or(|text| line.text.to_lowercase().contains(text.trim()));
    let total = lines.iter().filter(fits).count();
    let mut out: Vec<String> = lines.iter().filter(fits).take(limit)
        .map(|line| format!("{}{}", " ".repeat(if find.is_some() { 0 } else { line.depth.min(8) }), line.show())).collect();
    if out.is_empty() {
        out.push(if find.is_some() { "Nothing matches. Look without `find` to see everything.".into() } else { "The window shows no readable elements.".into() });
    }
    if total > limit {
        out.push(format!("… {} more lines. Use `find` to narrow the list.", total - limit));
    }
    out.join("\n")
}

/// Что изменилось с прошлого взгляда. `None` — изменилось почти всё, проще показать окно целиком.
pub(crate) fn changes(old: &[Line], new: &[Line]) -> Option<String> {
    let shown = |lines: &[Line]| lines.iter().map(Line::show).collect::<Vec<_>>();
    let (old, new) = (shown(old), shown(new));
    let added: Vec<&String> = { let old: HashSet<&String> = old.iter().collect(); new.iter().filter(|line| !old.contains(line)).collect() };
    let gone: Vec<&String> = { let new: HashSet<&String> = new.iter().collect(); old.iter().filter(|line| !new.contains(line)).collect() };
    if added.is_empty() && gone.is_empty() { return Some("Nothing changed in the window.".into()); }
    if added.len() > 80 || (added.len() > 12 && added.len() * 2 > new.len()) { return None; }
    let mut out: Vec<String> = added.iter().map(|line| format!("+ {line}")).collect();
    out.extend(gone.iter().take(15).map(|line| format!("- {line}")));
    if gone.len() > 15 { out.push(format!("- and {} more", gone.len() - 15)); }
    Some(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn button(link: &str, name: &str) -> Value {
        json!({ "role": "button", "name": name, "ref_id": link })
    }

    fn read(numbers: &mut Numbers, elements: &mut HashMap<u32, Element>, tree: &Value) -> Vec<Line> {
        numbers.read("w-1", &flatten(tree), elements)
    }

    #[test]
    fn window_becomes_a_short_list_without_empty_frames() {
        let tree = json!({ "role": "window", "name": "Блокнот", "children": [
            { "role": "group", "children": [{ "role": "group", "children": [
                { "role": "button", "name": "Сохранить", "ref_id": "@s:e1", "states": ["disabled", "weird"], "children": [{ "role": "statictext", "name": "Сохранить" }] },
            ]}]},
            { "role": "textfield", "name": "Текст", "ref_id": "@s:e2", "value": "привет\nмир" },
            { "role": "textfield", "name": "Пароль", "ref_id": "@s:e3", "value": "12345", "states": ["secure"] },
            { "role": "statictext", "value": "Строка 1,   столбец 1" },
        ]});
        let (mut numbers, mut elements) = (Numbers::default(), HashMap::new());
        let lines = read(&mut numbers, &mut elements, &tree);
        assert_eq!(render(&lines, None, 100), "window \"Блокнот\"\n [1] button \"Сохранить\" (disabled)\n [2] textfield \"Текст\" = \"привет⏎мир\"\n \
            [3] textfield \"Пароль\" = hidden, only the person may fill it in\n \"Строка 1, столбец 1\"");
        assert!(elements[&3].secret && elements[&3].value.is_empty());
        assert_eq!(render(&lines, Some("СОХР"), 100), "[1] button \"Сохранить\" (disabled)");
        assert!(render(&lines, None, 2).ends_with("… 3 more lines. Use `find` to narrow the list."));
    }

    #[test]
    fn numbers_stay_while_the_element_is_there() {
        let (mut numbers, mut elements) = (Numbers::default(), HashMap::new());
        let first = read(&mut numbers, &mut elements, &json!({ "role": "window", "children": [button("@a:e1", "Да"), button("@a:e2", "Нет")] }));
        // Окно прочитали заново: ссылки драйвера новые, между кнопками появилась ещё одна.
        let second = read(&mut numbers, &mut elements, &json!({ "role": "window", "children": [button("@b:e1", "Да"), button("@b:e2", "Потом"), button("@b:e3", "Нет")] }));
        assert_eq!(elements[&2].link, "@b:e3");
        assert_eq!(changes(&first, &second).unwrap(), "+ [3] button \"Потом\"");
        let third = read(&mut numbers, &mut elements, &json!({ "role": "window", "children": [button("@c:e1", "Нет")] }));
        assert_eq!(changes(&second, &third).unwrap(), "- [1] button \"Да\"\n- [3] button \"Потом\"");
        assert!(!elements.contains_key(&1), "исчезнувшую кнопку нажать нельзя");
        assert_eq!(changes(&third, &third).unwrap(), "Nothing changed in the window.");
    }

    #[test]
    fn twins_get_new_numbers_when_one_of_them_goes() {
        let (mut numbers, mut elements) = (Numbers::default(), HashMap::new());
        let row = |link: &str| button(link, "Удалить");
        read(&mut numbers, &mut elements, &json!({ "role": "window", "children": [row("@a:e1"), row("@a:e2")] }));
        read(&mut numbers, &mut elements, &json!({ "role": "window", "children": [row("@b:e1")] }));
        // Осталась вторая строка, а не первая: номер 1 больше ни на что не указывает.
        assert!(!elements.contains_key(&1) && !elements.contains_key(&2) && elements.contains_key(&3));
        // Одинаковые кнопки в разных строках различаются названием строки.
        let named = |link: &str, row: &str| json!({ "role": "cell", "name": row, "children": [button(link, "Удалить")] });
        read(&mut numbers, &mut elements, &json!({ "role": "window", "children": [named("@c:e1", "Аня"), named("@c:e2", "Борис")] }));
        let boris = *elements.iter().find(|(_, e)| e.link == "@c:e2").unwrap().0;
        read(&mut numbers, &mut elements, &json!({ "role": "window", "children": [named("@d:e1", "Борис")] }));
        assert_eq!(elements[&boris].link, "@d:e1");
    }

    #[test]
    fn new_content_is_shown_in_full_instead_of_a_long_difference() {
        let (mut numbers, mut elements) = (Numbers::default(), HashMap::new());
        let page = |from: usize| json!({ "role": "window", "children": (from..from + 30).map(|i| button(&format!("@s:e{i}"), &format!("Кнопка {i}"))).collect::<Vec<_>>() });
        let first = read(&mut numbers, &mut elements, &page(0));
        let second = read(&mut numbers, &mut elements, &page(100));
        assert!(changes(&first, &second).is_none());
        let third = read(&mut numbers, &mut elements, &page(102));
        assert_eq!(changes(&second, &third).unwrap().lines().filter(|line| line.starts_with('+')).count(), 2);
    }
}
