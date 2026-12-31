//! How the chats in the main area share it: parts beside each other or below each other, each of them a chat or parts
//! again, as the editor groups of VS Code. There are at most three columns and three rows.

use eframe::egui::{Pos2, Rect, pos2, vec2};
use serde::{Deserialize, Serialize};

/// This many columns, and this many rows.
pub const MOST: usize = 3;
/// No part gets smaller than this share of what it is in when its edge is dragged.
const LEAST: f32 = 0.15;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Split {
    Chat(String),
    /// From left to right, each with its share of the width.
    Across(Vec<(Split, f32)>),
    /// From top to bottom, each with its share of the height.
    Down(Vec<(Split, f32)>),
}

/// Where a chat goes at the chat that is there already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Above,
    Below,
    /// In its place.
    Here,
}

impl Side {
    fn is_across(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }

    fn is_first(self) -> bool {
        matches!(self, Side::Left | Side::Above)
    }

    pub fn words(self) -> &'static str {
        match self {
            Side::Left => "Open on the left",
            Side::Right => "Open on the right",
            Side::Above => "Open above",
            Side::Below => "Open below",
            Side::Here => "Open here",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "left" => Side::Left,
            "right" => Side::Right,
            "above" | "up" => Side::Above,
            "below" | "down" => Side::Below,
            "here" => Side::Here,
            _ => return None,
        })
    }
}

/// The edge between two parts.
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    /// The parts it is in, from the outside, and the part before it.
    pub path: Vec<usize>,
    pub at: usize,
    /// A line from top to bottom, which is dragged to the sides.
    pub upright: bool,
    pub line: Rect,
    /// How long all parts are together in the direction in which it is dragged.
    pub long: f32,
}

fn even(parts: Vec<Split>) -> Vec<(Split, f32)> {
    let share = 1.0 / parts.len().max(1) as f32;
    parts.into_iter().map(|part| (part, share)).collect()
}

impl Split {
    pub fn chat(id: &str) -> Self {
        Split::Chat(id.to_owned())
    }

    /// All chats beside each other, and from the fourth on in rows of three.
    pub fn of(ids: &[String]) -> Option<Self> {
        let mut rows: Vec<Split> = ids
            .chunks(if ids.len() == 4 { 2 } else { MOST })
            .map(|row| match row {
                [one] => Split::chat(one),
                row => Split::Across(even(row.iter().map(|id| Split::chat(id)).collect())),
            })
            .collect();
        match rows.len() {
            0 | 1 => rows.pop(),
            _ => Some(Split::Down(even(rows))),
        }
    }

    /// All chats below each other, however many there are.
    pub fn stacked(ids: &[String]) -> Self {
        Split::Down(even(ids.iter().map(|id| Split::chat(id)).collect()))
    }

    fn parts(&self) -> &[(Split, f32)] {
        match self {
            Split::Chat(_) => &[],
            Split::Across(parts) | Split::Down(parts) => parts,
        }
    }

    fn parts_mut(&mut self) -> Option<&mut Vec<(Split, f32)>> {
        match self {
            Split::Chat(_) => None,
            Split::Across(parts) | Split::Down(parts) => Some(parts),
        }
    }

    /// The chats in it, from the top left on.
    pub fn chats(&self) -> Vec<String> {
        match self {
            Split::Chat(id) => vec![id.clone()],
            _ => self.parts().iter().flat_map(|(part, _)| part.chats()).collect(),
        }
    }

    pub fn holds(&self, id: &str) -> bool {
        match self {
            Split::Chat(known) => known == id,
            _ => self.parts().iter().any(|(part, _)| part.holds(id)),
        }
    }

    pub fn columns(&self) -> usize {
        let of = self.parts().iter().map(|(part, _)| part.columns());
        match self {
            Split::Chat(_) => 1,
            Split::Across(_) => of.sum(),
            Split::Down(_) => of.max().unwrap_or(1),
        }
    }

    pub fn rows(&self) -> usize {
        let of = self.parts().iter().map(|(part, _)| part.rows());
        match self {
            Split::Chat(_) => 1,
            Split::Across(_) => of.max().unwrap_or(1),
            Split::Down(_) => of.sum(),
        }
    }

    fn fits(&self) -> bool {
        self.columns() <= MOST && self.rows() <= MOST
    }

    /// Without this chat. The others in its part take its room.
    pub fn without(self, id: &str) -> Option<Self> {
        let across = matches!(self, Split::Across(_));
        let parts = match self {
            Split::Chat(known) => return (known != id).then_some(Split::Chat(known)),
            Split::Across(parts) | Split::Down(parts) => parts,
        };
        let mut left: Vec<(Split, f32)> =
            parts.into_iter().filter_map(|(part, share)| Some((part.without(id)?, share))).collect();
        if left.len() < 2 {
            return left.pop().map(|(part, _)| part);
        }
        // A part in the same direction is no part of its own any more.
        let mut flat = Vec::new();
        for (part, share) in left {
            match part {
                Split::Across(inner) if across => flat.extend(inner.into_iter().map(|(it, own)| (it, own * share))),
                Split::Down(inner) if !across => flat.extend(inner.into_iter().map(|(it, own)| (it, own * share))),
                part => flat.push((part, share)),
            }
        }
        let all: f32 = flat.iter().map(|(_, share)| share).sum();
        flat.iter_mut().for_each(|(_, share)| *share /= all.max(f32::EPSILON));
        Some(if across { Split::Across(flat) } else { Split::Down(flat) })
    }

    pub fn replace(&mut self, old: &str, new: &str) {
        match self {
            Split::Chat(id) if id == old => new.clone_into(id),
            Split::Chat(_) => {}
            _ => self.parts_mut().into_iter().flatten().for_each(|(part, _)| part.replace(old, new)),
        }
    }

    fn swap(&mut self, one: &str, other: &str) {
        const HELD: &str = "\0held";
        self.replace(one, HELD);
        self.replace(other, one);
        self.replace(HELD, other);
    }

    /// A new part beside `self`, which is all of it.
    fn beside(self, new: Split, side: Side) -> Self {
        let across = side.is_across();
        let mut parts = match self {
            Split::Across(parts) if across => parts.into_iter().map(|(part, _)| part).collect(),
            Split::Down(parts) if !across => parts.into_iter().map(|(part, _)| part).collect(),
            one => vec![one],
        };
        parts.insert(if side.is_first() { 0 } else { parts.len() }, new);
        if across { Split::Across(even(parts)) } else { Split::Down(even(parts)) }
    }

    fn insert(&mut self, id: &str, at: &str, side: Side) {
        let across = side.is_across();
        if matches!(self, Split::Chat(known) if known == at) {
            *self = std::mem::replace(self, Split::chat("")).beside(Split::chat(id), side);
            return;
        }
        let same = matches!(self, Split::Across(_)) == across;
        let Some(parts) = self.parts_mut() else { return };
        let place = parts.iter().position(|(part, _)| matches!(part, Split::Chat(known) if known == at));
        if let Some(place) = place.filter(|_| same) {
            let new = if side.is_first() { place } else { place + 1 };
            let mut all: Vec<Split> = std::mem::take(parts).into_iter().map(|(part, _)| part).collect();
            all.insert(new, Split::chat(id));
            *parts = even(all);
        } else {
            parts.iter_mut().for_each(|(part, _)| part.insert(id, at, side));
        }
    }

    /// With `id` at this side of `at`, or of all chats without one. None when there is no room for one more.
    pub fn with(&self, id: &str, at: Option<&str>, side: Side) -> Option<Self> {
        if at == Some(id) {
            return Some(self.clone());
        }
        if let (Some(at), Side::Here) = (at, side) {
            let mut new = self.clone();
            if new.holds(id) {
                new.swap(id, at)
            } else {
                new.replace(at, id)
            }
            return Some(new);
        }
        let mut new = self.clone().without(id)?;
        match at {
            Some(at) => new.insert(id, at, side),
            None => new = new.beside(Split::chat(id), side),
        }
        new.fits().then_some(new)
    }

    /// The same places for the chats that are there now: one that came takes the place of one that left.
    pub fn settled(split: Option<Self>, ids: &[String]) -> Option<Self> {
        let mut split = match split {
            Some(split) => split,
            None => return Self::of(ids),
        };
        let mut came: Vec<&String> = ids.iter().filter(|id| !split.holds(id)).collect();
        for gone in split.chats().into_iter().filter(|id| !ids.contains(id)) {
            if came.is_empty() {
                split = split.without(&gone)?;
            } else {
                split.replace(&gone, came.remove(0));
            }
        }
        for id in came {
            let last = split.chats().pop();
            let sides = [(None, Side::Right), (last.as_deref(), Side::Below), (last.as_deref(), Side::Right)];
            let found = sides.into_iter().find_map(|(at, side)| split.with(id, at, side));
            match found {
                Some(new) => split = new,
                None => return Self::of(ids),
            }
        }
        Some(split)
    }

    /// Where each chat is in an area of this size, in the order of `chats`, and the edges between them.
    pub fn places(&self, area: Rect) -> (Vec<Rect>, Vec<Edge>) {
        let (mut rects, mut edges) = (Vec::new(), Vec::new());
        self.place(area, &mut Vec::new(), &mut rects, &mut edges);
        (rects, edges)
    }

    fn place(&self, area: Rect, path: &mut Vec<usize>, rects: &mut Vec<Rect>, edges: &mut Vec<Edge>) {
        let upright = matches!(self, Split::Across(_));
        let long = if upright { area.width() } else { area.height() };
        let start = if upright { area.left() } else { area.top() };
        if let Split::Chat(_) = self {
            rects.push(area);
            return;
        }
        let parts = self.parts();
        let mut before = 0.0;
        for (at, (part, share)) in parts.iter().enumerate() {
            let from = (start + before * long).round();
            before += share;
            let last = at + 1 == parts.len();
            let to = if last { start + long } else { (start + before * long).round() };
            let own = if upright {
                Rect::from_min_max(pos2(from, area.top()), pos2(to, area.bottom()))
            } else {
                Rect::from_min_max(pos2(area.left(), from), pos2(area.right(), to))
            };
            path.push(at);
            part.place(own, path, rects, edges);
            path.pop();
            if !last {
                let line = if upright {
                    Rect::from_min_size(pos2(to, area.top()), vec2(0.0, area.height()))
                } else {
                    Rect::from_min_size(pos2(area.left(), to), vec2(area.width(), 0.0))
                };
                edges.push(Edge { path: path.clone(), at, upright, line, long });
            }
        }
    }

    fn at(&mut self, path: &[usize]) -> Option<&mut Vec<(Split, f32)>> {
        let mut found = self;
        for place in path {
            found = &mut found.parts_mut()?.get_mut(*place)?.0;
        }
        found.parts_mut()
    }

    /// Moves an edge by so many points. Only the two parts at it change.
    pub fn drag(&mut self, edge: &Edge, by: f32) {
        let Some(parts) = self.at(&edge.path).filter(|parts| edge.at + 1 < parts.len()) else { return };
        let both = parts[edge.at].1 + parts[edge.at + 1].1;
        let least = LEAST.min(both / 2.0);
        let first = (parts[edge.at].1 + by / edge.long.max(1.0)).clamp(least, both - least);
        (parts[edge.at].1, parts[edge.at + 1].1) = (first, both - first);
    }

    /// All parts at this edge the same size again.
    pub fn level(&mut self, edge: &Edge) {
        let Some(parts) = self.at(&edge.path) else { return };
        let share = 1.0 / parts.len() as f32;
        parts.iter_mut().for_each(|(_, own)| *own = share);
    }
}

/// Which side of `area` the mouse means: the nearest edge, or the middle.
pub fn side_at(area: Rect, mouse: Pos2) -> Side {
    let x = (mouse.x - area.left()) / area.width().max(1.0);
    let y = (mouse.y - area.top()) / area.height().max(1.0);
    let far = [(x, Side::Left), (1.0 - x, Side::Right), (y, Side::Above), (1.0 - y, Side::Below)];
    let (near, side) = far.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).expect("four sides");
    if near > 0.3 { Side::Here } else { side }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    const AREA: Rect = Rect { min: Pos2::ZERO, max: pos2(1200.0, 900.0) };

    #[test]
    fn a_chat_goes_to_the_side_it_is_dropped_at() {
        let one = Split::chat("a");
        let two = one.with("b", Some("a"), Side::Right).unwrap();
        assert_eq!(two.places(AREA).0, [AREA.with_max_x(600.0), AREA.with_min_x(600.0)]);
        // Below the right one only: the left one keeps its height.
        let three = two.with("c", Some("b"), Side::Below).unwrap();
        assert_eq!(three.chats(), ids("a b c"));
        let rects = three.places(AREA).0;
        assert_eq!(rects[0], AREA.with_max_x(600.0));
        assert_eq!(rects[2], Rect::from_min_max(pos2(600.0, 450.0), AREA.max));
        // At the edge of all of them it is as high as all of them.
        let whole = Split::Down(even(vec![Split::chat("a"), Split::chat("b")]));
        let wide = whole.with("c", None, Side::Left).unwrap();
        assert_eq!(wide.chats(), ids("c a b"));
        assert_eq!(wide.places(AREA).0[0].height(), AREA.height());
    }

    #[test]
    fn there_are_at_most_three_columns_and_three_rows() {
        let across = Split::of(&ids("a b c")).unwrap();
        assert_eq!((across.columns(), across.rows()), (3, 1));
        assert_eq!(across.with("d", Some("b"), Side::Left), None);
        let below = across.with("d", Some("b"), Side::Below).unwrap();
        assert_eq!((below.columns(), below.rows()), (3, 2));
        let down = below.with("e", Some("d"), Side::Below).unwrap();
        assert_eq!(down.with("f", Some("b"), Side::Above), None);
        // One that is there already may go to the other end.
        let moved = across.with("a", Some("c"), Side::Right).unwrap();
        assert_eq!(moved.chats(), ids("b c a"));
        assert_eq!(across.with("a", Some("c"), Side::Here).unwrap().chats(), ids("c b a"));
        assert_eq!(across.with("d", Some("c"), Side::Here).unwrap().chats(), ids("a b d"));
    }

    #[test]
    fn the_others_take_the_room_of_one_that_left() {
        let split = Split::of(&ids("a b")).unwrap().with("c", Some("b"), Side::Below).unwrap();
        assert_eq!(split.clone().without("a"), Some(Split::Down(even(vec![Split::chat("b"), Split::chat("c")]))));
        assert_eq!(split.clone().without("c").unwrap().chats(), ids("a b"));
        assert_eq!(Split::chat("a").without("a"), None);
        // A click in the list puts another chat into the same place, and nothing else moves.
        let settled = Split::settled(Some(split.clone()), &ids("a x c")).unwrap();
        assert_eq!(settled.chats(), ids("a x c"));
        assert_eq!(settled.places(AREA).0, split.places(AREA).0);
        assert_eq!(Split::settled(None, &ids("a b c d")).unwrap().rows(), 2);
        assert_eq!(Split::settled(Some(split), &ids("a")), Some(Split::chat("a")));
    }

    #[test]
    fn an_edge_moves_only_the_two_parts_at_it() {
        let mut split = Split::of(&ids("a b c")).unwrap();
        let edge = split.places(AREA).1[0].clone();
        assert!(edge.upright && edge.line.left() == 400.0);
        split.drag(&edge, 120.0);
        let rects = split.places(AREA).0;
        assert_eq!((rects[0].width(), rects[1].width(), rects[2].width()), (520.0, 280.0, 400.0));
        split.drag(&edge, 5_000.0);
        assert!(split.places(AREA).0[1].width() >= AREA.width() * LEAST - 1.0);
        split.level(&edge);
        assert_eq!(split.places(AREA).0[1].width(), 400.0);
        // Kept as it was drawn.
        let kept = serde_json::to_string(&split).unwrap();
        assert_eq!(serde_json::from_str::<Split>(&kept).unwrap(), split);
    }

    #[test]
    fn the_nearest_edge_counts_and_the_middle_is_the_chat_itself() {
        let at = |x: f32, y: f32| side_at(AREA, pos2(x, y));
        assert_eq!([at(100.0, 450.0), at(1100.0, 450.0)], [Side::Left, Side::Right]);
        assert_eq!([at(600.0, 80.0), at(600.0, 850.0), at(600.0, 450.0)], [Side::Above, Side::Below, Side::Here]);
    }
}
