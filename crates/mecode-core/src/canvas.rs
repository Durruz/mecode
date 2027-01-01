//! Доска чатов: где лежат окна и какие из них соединены проводами.
//!
//! Рисует доску окно, а хранит ядро: в `canvas.json` есть текст человека (заметки), и провода
//! решают, что агент получит вместе с запросом. Сама передача — в `hub/canvas.rs`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::ensure;
use serde::{Deserialize, Serialize};

use crate::model::AgentId;

/// Доска, которая есть всегда.
pub const MAIN: &str = "main";

const MAX_NODES: usize = 200;
const MAX_WIRES: usize = 400;
const MAX_NOTE_CHARS: usize = 20_000;
const MAX_TASK_CHARS: usize = 20_000;
const MAX_BENDS: usize = 24;
const MAX_URL_CHARS: usize = 2_048;
const SIDE: std::ops::RangeInclusive<f64> = 120.0..=2_400.0;
/// Дальше этого от начала координат окно не уносят: там его уже не найти.
const FAR: f64 = 1_000_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    Chat,
    Note,
    Site,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    Red,
    Amber,
    Green,
    Teal,
    Blue,
    Violet,
    Pink,
}

/// Окно на доске.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub kind: NodeKind,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Чат, который показывает окно.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    /// Текст заметки.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Адрес сайта.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

/// Провод: содержимое окна `from` уходит в чат `to` вместе со следующим запросом.
/// С `wait` чат `to` не начинает ход, пока чат `from` работает или стоит в очереди.
/// Если при этом есть `task`, чат `to` получает это задание сам, как только `from` ответил.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wire {
    pub from: String,
    pub to: String,
    /// Ждать окончания хода в начале провода, прежде чем начинать ход в конце.
    #[serde(default)]
    pub wait: bool,
    /// Задание человека для чата в конце провода.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub task: String,
    /// Откуда выходит и куда приходит линия. Пусто — сторону выбирает окно.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_side: Option<Edge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_side: Option<Edge>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bends: Vec<Bend>,
    /// «Повторять по кругу»: чат `from` делает, чат `to` проверяет, замечания сами возвращаются. Ждать ответа такому проводу не нужно.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<crate::cycle::CycleRules>,
    /// Провод провела команда: что по нему идёт. От этого зависит цвет линии. Пусто — провод человека.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// Что агент уже получил по этому проводу. Отметки ведёт ядро, окно их не присылает.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seen: BTreeMap<AgentId, String>,
}

/// Что несёт провод команды.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Задача и ответ.
    Task,
    /// Проверяющий читает чужую работу.
    Read,
    /// Исправление после проверки.
    Fix,
}

/// Место участника команды под чатом, из которого её запустили.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seat {
    /// Номер исполнителя с нуля и сколько их всего.
    Worker(usize, usize),
    Reviewer,
}

/// Окно участника и воздух вокруг него.
const MEMBER: (f64, f64) = (400.0, 460.0);
const SIDE_GAP: f64 = 48.0;
const DROP: f64 = 150.0;
const MARK: &str = "team-";

/// Сторона окна, к которой подведён провод.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Top,
    Right,
    Bottom,
    Left,
}

/// Изгиб линии, которую нарисовал человек: отступ от точки прямой между концами провода.
/// Поэтому форма сохраняется, когда окна двигают.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bend {
    /// Место на прямой: 0 — начало, 1 — конец.
    pub at: f64,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub id: String,
    /// Пустое имя у главной доски: её название зависит от языка окна.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub wires: Vec<Wire>,
}

/// Содержимое `canvas.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    pub version: u32,
    /// Растёт с каждым сохранением из окна. По ней ядро узнаёт, что окно правит устаревшую доску.
    #[serde(default)]
    pub revision: u64,
    pub boards: Vec<Board>,
}

impl Default for Canvas {
    fn default() -> Self {
        let main = Board { id: MAIN.into(), name: String::new(), nodes: Vec::new(), wires: Vec::new() };
        Self { version: 1, revision: 0, boards: vec![main] }
    }
}

impl Wire {
    /// Чат на конце ждёт ответа соседа. Круг сам решает, чей сейчас ход, и ожиданием не считается.
    pub fn waits(&self) -> bool { self.wait && self.cycle.is_none() }
}

impl Board {
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }

    /// Ставит окно участника команды под главный чат и проводит провода. Следующий круг садится в то же окно.
    /// `None`: главного чата на доске нет или места не осталось. Иначе ID окна.
    pub fn seat(&mut self, lead: &str, team: &str, seat: Seat, room: &str, title: &str, fix: bool) -> Option<String> {
        let top = self.nodes.iter().find(|node| node.room.as_deref() == Some(lead)).cloned()?;
        let team: String = team.chars().filter(char::is_ascii_alphanumeric).take(12).collect();
        let own = format!("{MARK}{team}-");
        // Окна прошлой команды этого же чата больше не нужны.
        let old: HashSet<String> = self.wires.iter().filter(|wire| wire.role.is_some() && wire.from == top.id && !wire.to.starts_with(&own)).map(|wire| wire.to.clone()).collect();
        let stale: HashSet<String> = old.iter().filter_map(|id| id.rsplit_once('-')).map(|(team, _)| format!("{team}-")).collect();
        self.nodes.retain(|node| !stale.iter().any(|prefix| node.id.starts_with(prefix.as_str())));
        self.wires.retain(|wire| !stale.iter().any(|prefix| wire.from.starts_with(prefix.as_str()) || wire.to.starts_with(prefix.as_str())));
        let id = own.clone() + &match seat { Seat::Worker(i, _) => format!("w{i}"), Seat::Reviewer => "check".into() };
        if let Some(known) = self.nodes.iter_mut().find(|node| node.id == id) {
            known.room = Some(room.into());
        } else {
            if self.nodes.len() >= MAX_NODES || self.wires.len() + 10 > MAX_WIRES { return None; }
            let (w, h) = MEMBER;
            let middle = top.x + top.w / 2.0;
            let count = match seat { Seat::Worker(_, count) => count, Seat::Reviewer => self.nodes.iter().filter(|node| node.id.starts_with(&own)).count() }.max(1) as f64;
            let wide = count * w + (count - 1.0) * SIDE_GAP;
            // Ряд исполнителей и проверяющий под ним занимают место вместе, поэтому чужие окна обходят целиком.
            let mut y = self.nodes.iter().filter(|node| node.id.starts_with(&own) && !node.id.ends_with("-check")).map(|node| node.y).fold(f64::NAN, f64::min);
            if y.is_nan() {
                y = top.y + top.h + DROP;
                while let Some(bottom) = self.nodes.iter().filter(|node| node.id != top.id && node.x < middle + wide / 2.0 && node.x + node.w > middle - wide / 2.0
                    && node.y < y + 2.0 * h + DROP && node.y + node.h > y).map(|node| node.y + node.h).reduce(f64::max) { y = bottom + DROP; }
            }
            let (x, y) = match seat {
                Seat::Worker(i, _) => (middle - wide / 2.0 + i as f64 * (w + SIDE_GAP), y),
                Seat::Reviewer => (middle - w / 2.0, self.nodes.iter().filter(|node| node.id.starts_with(&own)).map(|node| node.y + node.h).fold(y, f64::max) + DROP),
            };
            self.nodes.push(Node { id: id.clone(), kind: NodeKind::Chat, x: x.round(), y: y.round(), w, h, room: Some(room.into()), text: String::new(), url: String::new(), color: None });
        }
        let title: String = title.chars().take(MAX_TASK_CHARS).collect();
        match seat {
            Seat::Worker(..) => self.lead(&top.id, &id, if fix { Role::Fix } else { Role::Task }, title),
            Seat::Reviewer => {
                let workers: Vec<String> = self.nodes.iter().filter(|node| node.id.starts_with(&own) && node.id != id).map(|node| node.id.clone()).collect();
                for worker in workers { self.lead(&worker, &id, Role::Read, String::new()); }
                self.lead(&id, &top.id, Role::Task, String::new());
            }
        }
        Some(id)
    }

    /// Провод команды. Уже проведённый меняет только цвет и подпись.
    fn lead(&mut self, from: &str, to: &str, role: Role, task: String) {
        match self.wires.iter_mut().find(|wire| wire.from == from && wire.to == to) {
            Some(known) => (known.role, known.task) = (Some(role), task),
            None => self.wires.push(Wire { from: from.into(), to: to.into(), wait: false, task, from_side: None, to_side: None, bends: Vec::new(), cycle: None, role: Some(role), seen: BTreeMap::new() }),
        }
    }

    /// Ставит чат на свободное место справа от всего, что уже лежит на доске.
    pub fn place(&mut self, room: &str) -> bool {
        if self.nodes.iter().any(|node| node.room.as_deref() == Some(room)) { return true; }
        if self.nodes.len() >= MAX_NODES { return false; }
        let right = self.nodes.iter().map(|node| node.x + node.w).reduce(f64::max);
        let top = self.nodes.iter().map(|node| node.y).reduce(f64::min).unwrap_or(0.0);
        let id = uuid::Uuid::new_v4().to_string()[..13].to_owned();
        self.nodes.push(Node { id, kind: NodeKind::Chat, x: right.map_or(0.0, |x| x + 700.0), y: top, w: 480.0, h: 600.0, room: Some(room.into()), text: String::new(), url: String::new(), color: None });
        true
    }

    /// Убирает окна удалённых чатов и провода, у которых не осталось конца.
    pub fn prune(&mut self, alive: impl Fn(&str) -> bool) {
        self.nodes.retain(|node| node.kind != NodeKind::Chat || node.room.as_deref().is_some_and(&alive));
        let ids: HashSet<&str> = self.nodes.iter().map(|node| node.id.as_str()).collect();
        self.wires.retain(|wire| ids.contains(wire.from.as_str()) && ids.contains(wire.to.as_str()));
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        ensure!(self.nodes.len() <= MAX_NODES, "на доске помещается не больше {MAX_NODES} окон");
        ensure!(self.wires.len() <= MAX_WIRES, "на доске помещается не больше {MAX_WIRES} проводов");
        let mut ids = HashSet::new();
        let mut rooms = HashSet::new();
        for node in &self.nodes {
            let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
            ensure!((1..=40).contains(&node.id.len()) && node.id.chars().all(plain), "некорректный ID окна доски");
            ensure!(ids.insert(node.id.as_str()), "два окна доски с одним ID");
            ensure!(
                [node.x, node.y].iter().all(|v| v.is_finite() && v.abs() <= FAR)
                    && [node.w, node.h].iter().all(|v| SIDE.contains(v)),
                "окно доски вне допустимых размеров"
            );
            match node.kind {
                NodeKind::Chat => {
                    let room = node.room.as_deref().unwrap_or_default();
                    ensure!(!room.is_empty(), "у окна доски нет чата");
                    ensure!(rooms.insert(room), "этот чат уже есть на доске");
                }
                NodeKind::Note => ensure!(node.text.chars().count() <= MAX_NOTE_CHARS, "заметка длиннее {MAX_NOTE_CHARS} символов"),
                NodeKind::Site => ensure!(node.url.chars().count() <= MAX_URL_CHARS && allowed_site(&node.url), "такой адрес на доске не откроется"),
            }
        }
        let mut pairs = HashSet::new();
        let mut looped = HashSet::new();
        for wire in &self.wires {
            if let Some(rules) = &wire.cycle {
                ensure!(self.node(&wire.from).is_some_and(|node| node.kind == NodeKind::Chat), "по кругу работают только два чата");
                ensure!(looped.insert(wire.from.as_str()) && looped.insert(wire.to.as_str()), "чат может быть только в одном круге");
                rules.validate()?;
            }
            ensure!(wire.from != wire.to && ids.contains(wire.from.as_str()), "провод ни к чему не подключён");
            ensure!(self.node(&wire.to).is_some_and(|node| node.kind == NodeKind::Chat), "провод должен вести в чат");
            ensure!(pairs.insert((wire.from.as_str(), wire.to.as_str())), "такой провод уже есть");
            ensure!(wire.task.chars().count() <= MAX_TASK_CHARS, "задание на проводе длиннее {MAX_TASK_CHARS} символов");
            let near = |v: f64| v.is_finite() && v.abs() <= FAR;
            ensure!(
                wire.bends.len() <= MAX_BENDS && wire.bends.iter().all(|bend| (0.0..=1.0).contains(&bend.at) && near(bend.x) && near(bend.y)),
                "некорректная форма провода"
            );
        }
        // Провода с ожиданием не должны замыкаться в круг: иначе чаты будут ждать друг друга вечно.
        // Чаты одного круга заканчивают вместе. Ожидание между ними, даже через третий чат, остановило бы оба.
        let pair: HashMap<&str, &str> = self.wires.iter().filter(|wire| wire.cycle.is_some()).map(|wire| (wire.to.as_str(), wire.from.as_str())).collect();
        let mut edges: HashMap<&str, Vec<&str>> = HashMap::new();
        for wire in self.wires.iter().filter(|wire| wire.waits()) {
            let [from, to] = [wire.from.as_str(), wire.to.as_str()].map(|id| pair.get(id).copied().unwrap_or(id));
            edges.entry(from).or_default().push(to);
        }
        fn cyclic<'a>(node: &'a str, edges: &HashMap<&'a str, Vec<&'a str>>, active: &mut HashSet<&'a str>, done: &mut HashSet<&'a str>) -> bool {
            if done.contains(node) { return false; }
            if !active.insert(node) { return true; }
            let cycle = edges.get(node).is_some_and(|next| next.iter().any(|&to| cyclic(to, edges, active, done)));
            active.remove(node);
            if !cycle { done.insert(node); }
            cycle
        }
        let (mut active, mut done) = (HashSet::new(), HashSet::new());
        for &from in edges.keys() {
            ensure!(!cyclic(from, &edges, &mut active, &mut done), "провода с ожиданием не могут образовывать круг");
        }
        Ok(())
    }
}

/// Те же адреса, что открывает браузер проекта: HTTPS и страницы этого компьютера, без логина и пароля.
fn allowed_site(address: &str) -> bool {
    if address.is_empty() {
        return true; // адрес ещё не введён
    }
    let Ok(url) = url::Url::parse(address) else { return false };
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1"));
    url.username().is_empty() && url.password().is_none() && (url.scheme() == "https" || (url.scheme() == "http" && local))
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("canvas.json")
}

impl Canvas {
    /// Файл, который не прочитался или испорчен, откладываем в сторону, а не затираем: в нём заметки человека.
    pub fn load(data_dir: &Path) -> Self {
        let path = file(data_dir);
        let text = match std::fs::read_to_string(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            text => text,
        };
        match text.map_err(anyhow::Error::from).and_then(|text| Ok(serde_json::from_str::<Self>(&text)?)) {
            Ok(mut canvas) => {
                if !canvas.boards.iter().any(|board| board.id == MAIN) {
                    canvas.boards.splice(..0, Self::default().boards);
                }
                canvas
            }
            Err(error) => {
                tracing::warn!("доска не прочитана: {error}");
                let _ = std::fs::rename(&path, path.with_extension("broken.json"));
                Self::default()
            }
        }
    }

    pub fn save(&self, data_dir: &Path) -> anyhow::Result<()> {
        let path = file(data_dir);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn board_mut(&mut self, id: &str) -> Option<&mut Board> {
        self.boards.iter_mut().find(|board| board.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, kind: NodeKind) -> Node {
        let room = (kind == NodeKind::Chat).then(|| format!("room{id}"));
        Node { id: id.into(), kind, x: 0.0, y: 0.0, w: 420.0, h: 560.0, room, text: String::new(), url: String::new(), color: None }
    }

    fn wire(from: &str, to: &str) -> Wire {
        Wire { from: from.into(), to: to.into(), wait: false, task: String::new(), from_side: None, to_side: None, bends: Vec::new(), cycle: None, role: None, seen: BTreeMap::new() }
    }

    fn waiting(from: &str, to: &str) -> Wire {
        Wire { wait: true, ..wire(from, to) }
    }

    fn board(nodes: Vec<Node>, wires: Vec<Wire>) -> Board {
        Board { id: MAIN.into(), name: String::new(), nodes, wires }
    }

    #[test]
    fn wires_lead_only_into_chats() {
        let nodes = || vec![node("a", NodeKind::Chat), node("b", NodeKind::Chat), node("n", NodeKind::Note)];
        board(nodes(), vec![wire("a", "b"), wire("b", "a"), wire("n", "a")]).validate().unwrap();
        for bad in [wire("a", "a"), wire("a", "n"), wire("x", "a"), wire("a", "x")] {
            assert!(board(nodes(), vec![bad.clone()]).validate().is_err(), "{bad:?}");
        }
        assert!(board(nodes(), vec![wire("a", "b"), wire("a", "b")]).validate().is_err());
    }

    #[test]
    fn waiting_wires_cannot_form_a_cycle() {
        let nodes = || vec![node("a", NodeKind::Chat), node("b", NodeKind::Chat), node("c", NodeKind::Chat), node("n", NodeKind::Note)];
        // Без ожидания круг допустим: провод просто передаёт контекст.
        board(nodes(), vec![wire("a", "b"), wire("b", "a")]).validate().unwrap();
        // Ожидание только с одной стороны круга тоже не вешает чаты.
        board(nodes(), vec![waiting("a", "b"), wire("b", "a")]).validate().unwrap();
        board(nodes(), vec![waiting("a", "b"), waiting("b", "a")]).validate().unwrap_err();
        board(nodes(), vec![waiting("a", "b"), waiting("b", "c"), waiting("c", "a")]).validate().unwrap_err();
        board(nodes(), vec![waiting("n", "a"), waiting("a", "n")]).validate().unwrap_err();
        // Круг из двух чатов — другое дело: у него есть предел, и он сам решает, чей ход.
        let looped = |from: &str, to: &str| Wire { cycle: Some(Default::default()), ..waiting(from, to) };
        board(nodes(), vec![looped("a", "b"), wire("b", "a"), waiting("b", "c")]).validate().unwrap();
        for bad in [vec![looped("a", "b"), waiting("b", "a")], vec![looped("a", "b"), waiting("b", "c"), waiting("c", "a")]] {
            board(nodes(), bad).validate().unwrap_err();
        }
        for bad in [vec![looped("a", "b"), looped("b", "c")], vec![looped("n", "a")], vec![looped("a", "b"), looped("b", "a")],
            vec![Wire { cycle: Some(crate::cycle::CycleRules { rounds: 0, tokens: 0, ..Default::default() }), ..wire("a", "b") }]] {
            board(nodes(), bad).validate().unwrap_err();
        }
        let task = |length| Wire { task: "я".repeat(length), ..waiting("a", "b") };
        board(nodes(), vec![task(MAX_TASK_CHARS)]).validate().unwrap();
        board(nodes(), vec![task(MAX_TASK_CHARS + 1)]).validate().unwrap_err();
    }

    #[test]
    fn drawn_line_has_limits() {
        let nodes = || vec![node("a", NodeKind::Chat), node("b", NodeKind::Chat)];
        let drawn = |bends: Vec<Bend>| board(nodes(), vec![Wire { from_side: Some(Edge::Left), to_side: Some(Edge::Bottom), bends, ..wire("a", "b") }]);
        let bend = Bend { at: 0.4, x: -320.0, y: 18.0 };
        drawn(vec![bend; MAX_BENDS]).validate().unwrap();
        for bad in [vec![bend; MAX_BENDS + 1], vec![Bend { at: 1.2, ..bend }], vec![Bend { at: f64::NAN, ..bend }], vec![Bend { x: f64::INFINITY, ..bend }], vec![Bend { y: 2.0 * FAR, ..bend }]] {
            assert!(drawn(bad).validate().unwrap_err().to_string().contains("форма провода"));
        }
        assert!(serde_json::from_str::<Edge>("\"middle\"").is_err());
        // Обычный провод в файле выглядит как раньше: прежняя версия его прочтёт.
        assert_eq!(serde_json::to_value(wire("a", "b")).unwrap(), serde_json::json!({"from": "a", "to": "b", "wait": false}));
    }

    #[test]
    fn team_sits_under_the_lead_and_the_next_round_keeps_its_windows() {
        let mut busy = node("n", NodeKind::Note);
        (busy.x, busy.y) = (200.0, 900.0);
        let mut board = board(vec![node("a", NodeKind::Chat), busy], Vec::new());
        assert!(board.seat("нет на доске", "run1", Seat::Reviewer, "r", "", false).is_none());
        for i in 0..3 { assert_eq!(board.seat("rooma", "run-1", Seat::Worker(i, 3), &format!("w{i}"), &format!("Часть {i}"), false), Some(format!("team-run1-w{i}"))); }
        assert!(board.seat("rooma", "run-1", Seat::Reviewer, "check", "", false).is_some());
        board.validate().unwrap();
        let at = |board: &Board, id: &str| board.node(id).map(|n| (n.x, n.y)).unwrap();
        let row: Vec<_> = (0..3).map(|i| at(&board, &format!("team-run1-w{i}"))).collect();
        assert_eq!(row[0].1, row[2].1, "исполнители в одном ряду");
        assert_eq!(row[1].0 + MEMBER.0 / 2.0, 210.0, "ряд стоит по центру под главным");
        assert!(row[0].1 >= 900.0 + 560.0, "чужая заметка не закрыта");
        assert!(at(&board, "team-run1-check").1 >= row[0].1 + MEMBER.1, "проверка ниже исполнителей");
        let roles = |board: &Board| board.wires.iter().map(|w| (w.from.clone(), w.to.clone(), w.role.unwrap())).collect::<Vec<_>>();
        assert_eq!(roles(&board).iter().filter(|(_, to, role)| to == "team-run1-check" && *role == Role::Read).count(), 3);
        assert!(roles(&board).contains(&("team-run1-check".into(), "a".into(), Role::Task)), "итог возвращается главному");

        // Второй круг: та же ветка, новый чат, провод стал зелёным.
        board.nodes.iter_mut().find(|n| n.id == "team-run1-w1").unwrap().x = 5000.0;
        assert!(board.seat("rooma", "run-1", Seat::Worker(1, 3), "again", "Исправить вход", true).is_some());
        assert_eq!((board.nodes.len(), at(&board, "team-run1-w1").0), (6, 5000.0), "окно осталось там, куда его поставил человек");
        assert_eq!(board.node("team-run1-w1").unwrap().room.as_deref(), Some("again"));
        assert_eq!(board.wires.iter().find(|w| w.to == "team-run1-w1").map(|w| (w.role, w.task.as_str())), Some((Some(Role::Fix), "Исправить вход")));

        // Новая команда того же чата занимает место прежней.
        assert!(board.seat("rooma", "run-2", Seat::Worker(0, 1), "fresh", "", false).is_some());
        board.validate().unwrap();
        assert_eq!(board.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["a", "n", "team-run2-w0"]);
        assert!(board.place("rooma") && board.nodes.len() == 3, "этот чат уже на доске");
        assert!(board.place("other"));
        board.validate().unwrap();
    }

    #[test]
    fn old_canvas_without_wait_reads_as_no_wait() {
        let dir = std::env::temp_dir().join(format!("mecode-canvas-old-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let json = r#"{"version":1,"revision":3,"boards":[{"id":"main","nodes":[
            {"id":"a","kind":"chat","x":0,"y":0,"w":420,"h":560,"room":"rooma"},
            {"id":"b","kind":"chat","x":500,"y":0,"w":420,"h":560,"room":"roomb"}],
            "wires":[{"from":"a","to":"b"}]}]}"#;
        std::fs::write(dir.join("canvas.json"), json).unwrap();
        let canvas = Canvas::load(&dir);
        assert_eq!(canvas.revision, 3);
        assert_eq!(canvas.boards[0].wires.len(), 1);
        assert!(!canvas.boards[0].wires[0].wait, "старый файл читается без ожидания");
        assert!(canvas.boards[0].wires[0].task.is_empty(), "и без задания");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn broken_windows_are_rejected() {
        let changed = |change: fn(&mut Node)| {
            let mut one = node("a", NodeKind::Chat);
            change(&mut one);
            board(vec![one], Vec::new()).validate()
        };
        changed(|_| ()).unwrap();
        assert!(changed(|n| n.x = f64::NAN).is_err());
        assert!(changed(|n| n.w = 10.0).is_err());
        assert!(changed(|n| n.id = "../x".into()).is_err());
        assert!(changed(|n| n.room = None).is_err());
        let mut twin = node("b", NodeKind::Chat);
        twin.room = Some("rooma".into());
        assert!(board(vec![node("a", NodeKind::Chat), twin], Vec::new()).validate().is_err(), "один чат в двух окнах");
    }

    #[test]
    fn sites_follow_the_project_browser_rules() {
        for good in ["", "http://localhost:5173/", "http://127.0.0.1:8080/a?b=1", "https://example.com/"] {
            assert!(allowed_site(good), "{good}");
        }
        for bad in ["http://example.com/", "https://user:pass@example.com/", "file:///C:/secret.txt", "javascript:alert(1)", "localhost:3000"] {
            assert!(!allowed_site(bad), "{bad}");
        }
    }

    #[test]
    fn deleted_chat_takes_its_wires_along() {
        let mut board = board(
            vec![node("a", NodeKind::Chat), node("b", NodeKind::Chat), node("n", NodeKind::Note)],
            vec![wire("a", "b"), wire("n", "b"), wire("n", "a")],
        );
        board.prune(|room| room != "rooma");
        assert_eq!(board.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["b", "n"]);
        assert_eq!(board.wires, vec![wire("n", "b")]);
    }

    #[test]
    fn file_survives_a_restart_and_a_broken_one_is_kept_aside() {
        let dir = std::env::temp_dir().join(format!("mecode-canvas-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(Canvas::load(&dir), Canvas::default());
        let mut canvas = Canvas::default();
        let mut note = node("n", NodeKind::Note);
        note.text = "План полёта".into();
        note.color = Some(Color::Teal);
        canvas.boards[0].nodes.push(note);
        canvas.revision = 7;
        canvas.save(&dir).unwrap();
        assert_eq!(Canvas::load(&dir), canvas);

        // Не JSON и не UTF-8: и то и другое остаётся рядом, пустая доска его не затирает.
        for broken in ["{ не json".as_bytes(), b"{\"version\":1,\"boards\":[\xff\xfe"] {
            std::fs::write(dir.join("canvas.json"), broken).unwrap();
            assert_eq!(Canvas::load(&dir), Canvas::default());
            assert!(!dir.join("canvas.json").exists());
            assert_eq!(std::fs::read(dir.join("canvas.broken.json")).unwrap(), broken);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
