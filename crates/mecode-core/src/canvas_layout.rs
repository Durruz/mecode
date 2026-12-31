//! Раскладки доски: сетка, ряд по проводам и столбцы по группам. Окно присылает размеры окон и получает их новые места.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::ensure;
use serde::{Deserialize, Serialize};

/// Воздух между окнами. Он же стоит в `canvas-geometry.js`: новое окно встаёт на таком же расстоянии.
const GAP: f64 = 40.0;
const MAX_BOXES: usize = 200;

#[derive(Clone, Debug, Deserialize)]
pub struct Tile {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Группа для раскладки столбцами: её называет окно, оно знает названия проектов и состояния чатов.
    #[serde(default)]
    pub group: String,
    /// Заголовок группы. У двух папок с одним именем он одинаковый, а группы разные.
    #[serde(default)]
    pub title: String,
    /// Порядок группы среди остальных.
    #[serde(default)]
    pub rank: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Grid,
    Row,
    Groups,
}

#[derive(Debug, Deserialize)]
pub struct Request {
    pub kind: Kind,
    pub boxes: Vec<Tile>,
    #[serde(default)]
    pub wires: Vec<(String, String)>,
    /// Ширина окна, делённая на высоту: сетка заполняет его лучше всего.
    #[serde(default = "square")]
    pub aspect: f64,
}

fn square() -> f64 {
    1.6
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
}

/// Заголовок над столбцом.
#[derive(Debug, PartialEq, Serialize)]
pub struct Label {
    pub text: String,
    pub count: usize,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Serialize)]
pub struct Layout {
    pub spots: BTreeMap<String, Spot>,
    pub labels: Vec<Label>,
}

/// Порядок чтения: строки сверху вниз, внутри строки слева направо.
fn reading(boxes: &[Tile]) -> Vec<&Tile> {
    let mut sorted: Vec<&Tile> = boxes.iter().collect();
    sorted.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    let mut rows: Vec<(f64, f64, Vec<&Tile>)> = Vec::new();
    for tile in sorted {
        let middle = tile.y + tile.h / 2.0;
        match rows.iter_mut().find(|(y, h, _)| middle > *y && middle < y + h) {
            Some((_, _, items)) => items.push(tile),
            None => rows.push((tile.y, tile.h, vec![tile])),
        }
    }
    rows.into_iter().flat_map(|(_, _, mut items)| {
        items.sort_by(|a, b| a.x.total_cmp(&b.x));
        items
    }).collect()
}

/// Сначала источник, потом тот, кто его читает. Если провода замкнуты, решает место на доске.
fn flow<'a>(boxes: &'a [Tile], wires: &[(String, String)]) -> Vec<&'a Tile> {
    let mut left = reading(boxes);
    let mut order = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let ids: HashSet<&str> = left.iter().map(|tile| tile.id.as_str()).collect();
        let next = left.iter().position(|tile| !wires.iter().any(|(from, to)| *to == tile.id && *from != tile.id && ids.contains(from.as_str()))).unwrap_or(0);
        order.push(left.remove(next));
    }
    order
}

/// Столбцы слева направо, окна в столбце сверху вниз.
fn columns(columns: &[Vec<&Tile>], start: Spot) -> BTreeMap<String, Spot> {
    let (mut spots, mut x) = (BTreeMap::new(), start.x);
    for column in columns {
        let mut y = start.y;
        for tile in column {
            spots.insert(tile.id.clone(), Spot { x, y });
            y += tile.h + GAP;
        }
        x += column.iter().map(|tile| tile.w).fold(0.0, f64::max) + GAP;
    }
    spots
}

/// Число столбцов выбирается так, чтобы сетка лучше всего заполнила окно.
fn grid(order: &[&Tile], start: Spot, aspect: f64) -> BTreeMap<String, Spot> {
    let mut best: Option<(f64, BTreeMap<String, Spot>)> = None;
    for count in 1..=order.len() {
        let mut widths = vec![0.0_f64; count];
        for (i, tile) in order.iter().enumerate() { widths[i % count] = widths[i % count].max(tile.w); }
        let (mut spots, mut y, mut right, mut bottom) = (BTreeMap::new(), start.y, start.x, start.y);
        for row in order.chunks(count) {
            let mut x = start.x;
            for (tile, width) in row.iter().zip(&widths) {
                spots.insert(tile.id.clone(), Spot { x, y });
                right = right.max(x + tile.w);
                bottom = bottom.max(y + tile.h);
                x += width + GAP;
            }
            y += row.iter().map(|tile| tile.h).fold(0.0, f64::max) + GAP;
        }
        let zoom = (aspect / (right - start.x)).min(1.0 / (bottom - start.y));
        if best.as_ref().is_none_or(|(known, _)| zoom > known * 1.001) { best = Some((zoom, spots)); }
    }
    best.map(|(_, spots)| spots).unwrap_or_default()
}

/// Столбец на каждую группу и заголовок над ним.
fn groups(boxes: &[Tile], start: Spot) -> Layout {
    let (mut found, mut place): (Vec<Vec<&Tile>>, HashMap<&str, usize>) = (Vec::new(), HashMap::new());
    for tile in reading(boxes) {
        let at = *place.entry(tile.group.as_str()).or_insert_with(|| { found.push(Vec::new()); found.len() - 1 });
        found[at].push(tile);
    }
    found.sort_by(|a, b| a[0].rank.cmp(&b[0].rank).then_with(|| a[0].title.to_lowercase().cmp(&b[0].title.to_lowercase())));
    let spots = columns(&found, start);
    let labels = found.iter().map(|column| {
        let Spot { x, y } = spots[&column[0].id];
        Label { text: column[0].title.clone(), count: column.len(), x, y }
    }).collect();
    Layout { spots, labels }
}

pub fn arrange(request: &Request) -> anyhow::Result<Layout> {
    let boxes = &request.boxes;
    ensure!(boxes.len() <= MAX_BOXES && request.aspect.is_finite() && request.aspect > 0.0, "раскладка не подходит для этой доски");
    ensure!(boxes.iter().all(|tile| [tile.x, tile.y, tile.w, tile.h].iter().all(|v| v.is_finite()) && tile.w > 0.0 && tile.h > 0.0), "окно доски вне допустимых размеров");
    // Раскладка остаётся там, где лежали окна.
    let start = Spot { x: boxes.iter().map(|tile| tile.x).fold(f64::INFINITY, f64::min), y: boxes.iter().map(|tile| tile.y).fold(f64::INFINITY, f64::min) };
    if boxes.is_empty() { return Ok(Layout { spots: BTreeMap::new(), labels: Vec::new() }); }
    Ok(match request.kind {
        Kind::Groups => groups(boxes, start),
        Kind::Grid => Layout { spots: grid(&flow(boxes, &request.wires), start, request.aspect), labels: Vec::new() },
        Kind::Row => Layout { spots: columns(&flow(boxes, &request.wires).into_iter().map(|tile| vec![tile]).collect::<Vec<_>>(), start), labels: Vec::new() },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(id: &str, x: f64, y: f64) -> Tile {
        Tile { id: id.into(), x, y, w: 420.0, h: 560.0, group: String::new(), title: String::new(), rank: 0 }
    }
    fn wire(from: &str, to: &str) -> (String, String) {
        (from.into(), to.into())
    }
    fn ids(list: Vec<&Tile>) -> Vec<&str> {
        list.into_iter().map(|tile| tile.id.as_str()).collect()
    }
    fn ask(kind: Kind, boxes: Vec<Tile>, wires: Vec<(String, String)>, aspect: f64) -> Layout {
        arrange(&Request { kind, boxes, wires, aspect }).unwrap()
    }
    fn apart(boxes: &[Tile], layout: &Layout) {
        let at = |tile: &Tile| { let spot = layout.spots[&tile.id]; (spot.x, spot.y, spot.x + tile.w, spot.y + tile.h) };
        for (i, a) in boxes.iter().enumerate() {
            for b in &boxes[i + 1..] {
                let (a, b) = (at(a), at(b));
                assert!(a.2 <= b.0 || b.2 <= a.0 || a.3 <= b.1 || b.3 <= a.1, "окна легли друг на друга: {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn order_follows_rows_and_then_the_wires() {
        let boxes = [tile("c", 1000.0, 20.0), tile("a", 0.0, 0.0), tile("d", 0.0, 700.0), tile("b", 500.0, 30.0)];
        assert_eq!(ids(reading(&boxes)), ["a", "b", "c", "d"]);
        assert_eq!(ids(flow(&boxes, &[wire("d", "a"), wire("a", "c")])), ["b", "d", "a", "c"], "источник стоит раньше читателя");
        assert_eq!(ids(flow(&boxes, &[wire("a", "b"), wire("b", "a")])), ["c", "d", "a", "b"], "замкнутые провода решает место на доске");
    }

    #[test]
    fn no_layout_puts_one_window_on_another() {
        let mut boxes: Vec<Tile> = (0..13).map(|i| tile(&format!("n{i}"), f64::from(i % 5) * 100.0, f64::from(i) * 60.0)).collect();
        (boxes[3].w, boxes[3].h, boxes[7].w) = (760.0, 220.0, 280.0);
        for (i, one) in boxes.iter_mut().enumerate() { one.group = ["Ждут", "Готово", "В работе"][i % 3].into(); }
        for kind in [Kind::Grid, Kind::Row, Kind::Groups] {
            let layout = ask(kind, boxes.clone(), vec![wire("n1", "n2")], 1.6);
            assert_eq!(layout.spots.len(), 13);
            apart(&boxes, &layout);
            let least = |of: fn(&Spot) -> f64| layout.spots.values().map(of).fold(f64::INFINITY, f64::min);
            assert_eq!((least(|s| s.x), least(|s| s.y)), (0.0, 0.0), "раскладка остаётся на месте доски");
        }
    }

    #[test]
    fn grid_takes_the_shape_of_the_window() {
        let boxes: Vec<Tile> = (0..12).map(|i| tile(&format!("n{i:02}"), f64::from(i), 0.0)).collect();
        let across = |aspect| ask(Kind::Grid, boxes.clone(), Vec::new(), aspect).spots.values().filter(|spot| spot.y == 0.0).count();
        assert_eq!((across(12.0), across(2.0), across(0.5)), (12, 6, 3));
    }

    #[test]
    fn columns_are_named_and_stand_by_rank() {
        let named = |id: &str, x: f64, group: &str, rank| Tile { group: format!("{group}/{rank}"), title: group.into(), rank, ..tile(id, x, 0.0) };
        let layout = ask(Kind::Groups, vec![named("a", 0.0, "Готово", 1), named("b", 500.0, "Готово", 1), named("c", 1000.0, "Ждут", 0), named("d", 1500.0, "Готово", 2)], Vec::new(), 1.6);
        assert_eq!(layout.labels.iter().map(|label| (label.text.as_str(), label.count)).collect::<Vec<_>>(), [("Ждут", 1), ("Готово", 2), ("Готово", 1)], "одинаковые заголовки группы не сливают");
        assert_eq!((layout.spots["c"].x, layout.spots["a"].x, layout.spots["b"].y), (0.0, 420.0 + GAP, 560.0 + GAP));
    }

    #[test]
    fn nonsense_is_refused_and_an_empty_board_is_fine() {
        assert!(ask(Kind::Grid, Vec::new(), Vec::new(), 1.6).spots.is_empty());
        for bad in [Tile { w: 0.0, ..tile("a", 0.0, 0.0) }, Tile { x: f64::NAN, ..tile("a", 0.0, 0.0) }] {
            assert!(arrange(&Request { kind: Kind::Row, boxes: vec![bad], wires: Vec::new(), aspect: 1.0 }).is_err());
        }
        assert!(arrange(&Request { kind: Kind::Row, boxes: Vec::new(), wires: Vec::new(), aspect: 0.0 }).is_err());
    }
}
