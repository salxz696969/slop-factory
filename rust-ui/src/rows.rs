//! How the rows of the thread list move when one comes, goes or changes its place: `Sidebar.motion.ts` of the web app.

use crate::model::Group;
use crate::motion::{FOLD, Glide};
use eframe::egui::{Painter, Shape, emath::TSTransform, epaint::ClippedShape, vec2};
use std::collections::HashMap;

/// With more changes than this at once nothing moves.
const MOST_FADES: usize = 40;

/// Where a heading or a row stands, from the top of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub key: String,
    pub top: f32,
    pub height: f32,
    pub group: Group,
}

/// A row that is gone, as it was painted last.
struct Leaving {
    shapes: Vec<ClippedShape>,
    /// How much of it shows, from 1 to 0, and how far it goes until then.
    shown: Glide,
    travel: f32,
}

/// A row that comes, from this far away.
struct Coming {
    shown: Glide,
    travel: f32,
}

#[derive(Default)]
pub struct Rows {
    places: Option<Vec<Place>>,
    /// How far each group is open. While one opens, the list moves the rows itself.
    shelves: String,
    moves: HashMap<String, Glide>,
    coming: HashMap<String, Coming>,
    leaving: Vec<Leaving>,
    painted: HashMap<String, Vec<ClippedShape>>,
    repaint: HashMap<String, Vec<ClippedShape>>,
}

fn travel(height: f32) -> f32 {
    height.min(40.0)
}

/// Starting or finishing can take a row across the whole list, so it fades out there and in here.
fn crosses(from: &Place, to: &Place) -> bool {
    from.group != to.group && (from.group == Group::Working || to.group == Group::Working)
}

impl Rows {
    /// How far the row is from its place, and how much of it shows.
    pub fn now(&self, key: &str, time: f64) -> (f32, f32) {
        let move_ = self.moves.get(key).map_or(0.0, |glide| glide.value(time));
        let coming = self.coming.get(key).map_or((0.0, 1.0), |it| {
            let shown = it.shown.value(time);
            (it.travel * (1.0 - shown), shown)
        });
        (move_ + coming.0, coming.1)
    }

    /// The tops of the heads of the groups.
    #[cfg(test)]
    pub fn heads(&self) -> Vec<f32> {
        let is_head = |place: &&Place| {
            let suffix = format!("\0{:?}", place.group);
            place.key == format!("{:?}", place.group) || place.key.ends_with(&suffix)
        };
        self.places.iter().flatten().filter(is_head).map(|place| place.top).collect()
    }

    /// The tops of the heads of the groups for one project.
    #[cfg(test)]
    pub fn heads_of(&self, project: &str) -> Vec<f32> {
        let is_head = |place: &&Place| place.key == format!("{project}\0{:?}", place.group);
        self.places.iter().flatten().filter(is_head).map(|place| place.top).collect()
    }

    pub fn moving(&self, time: f64) -> bool {
        self.moves.values().any(|it| it.moves(time))
            || self.coming.values().any(|it| it.shown.moves(time))
            || self.leaving.iter().any(|it| it.shown.moves(time))
    }

    /// The rows as they stand from now on.
    pub fn update(&mut self, places: Vec<Place>, shelves: String, still: bool, time: f64) {
        self.moves.retain(|_, it| it.moves(time));
        self.coming.retain(|_, it| it.shown.moves(time));
        self.leaving.retain(|it| it.shown.moves(time));
        self.painted = std::mem::take(&mut self.repaint);
        let same_shelves = std::mem::replace(&mut self.shelves, shelves) == self.shelves;
        let Some(old) = self.places.replace(places) else { return };
        let new = self.places.clone().unwrap_or_default();
        if old == new {
            return;
        }
        let before: HashMap<&str, &Place> = old.iter().map(|it| (it.key.as_str(), it)).collect();
        let after: HashMap<&str, &Place> = new.iter().map(|it| (it.key.as_str(), it)).collect();
        // Both ways a row that crosses is one that goes and one that comes.
        let stays = |key: &str| matches!((before.get(key), after.get(key)), (Some(a), Some(b)) if !crosses(a, b));
        let fades = old.iter().chain(&new).filter(|it| !stays(&it.key)).count();
        if still || !same_shelves || fades > MOST_FADES {
            (self.moves, self.coming, self.leaving) = Default::default();
            return;
        }
        let rest = |key: &str| self.now(key, time).0;
        let mut moved: HashMap<&str, f32> = HashMap::new();
        for place in new.iter().filter(|it| stays(&it.key)) {
            let delta = before[place.key.as_str()].top + rest(&place.key) - place.top;
            if before[place.key.as_str()].top != place.top {
                moved.insert(&place.key, delta);
            }
        }
        // A row that comes or goes rides along with the one above it.
        let riding = |list: &[Place], place: usize| {
            let above = list[..place].iter().rev().find(|it| stays(&it.key))?;
            Some(moved.get(above.key.as_str()).copied().unwrap_or_else(|| rest(&above.key)))
        };
        let mut leaving = Vec::new();
        for (number, place) in old.iter().enumerate().filter(|(_, it)| !stays(&it.key)) {
            let Some(shapes) = self.painted.get(&place.key).cloned() else { continue };
            let shown = Glide::from(self.now(&place.key, time).1, 0.0, FOLD, time);
            let travel = riding(&old, number).map_or(travel(place.height), |delta| -delta);
            leaving.push(Leaving { shapes, shown, travel });
        }
        let mut coming = Vec::new();
        for (number, place) in new.iter().enumerate().filter(|(_, it)| !stays(&it.key)) {
            let travel = riding(&new, number).unwrap_or(-travel(place.height));
            coming.push((place.key.clone(), Coming { shown: Glide::from(0.0, 1.0, FOLD, time), travel }));
        }
        let moved: Vec<_> = moved.into_iter().map(|(key, delta)| (key.to_owned(), delta)).collect();
        for (key, delta) in moved {
            if let Some(it) = self.coming.get_mut(&key) {
                it.travel = 0.0;
            }
            self.moves.insert(key, Glide::from(delta, 0.0, FOLD, time));
        }
        self.leaving.extend(leaving);
        for (key, it) in coming {
            self.moves.remove(&key);
            self.coming.insert(key, it);
        }
    }

    /// What was painted for this row, for when it is gone.
    pub fn keep(&mut self, key: String, shapes: Vec<ClippedShape>) {
        self.repaint.insert(key, shapes);
    }

    /// The rows that go, without anything to click in them.
    pub fn draw_leaving(&self, painter: &Painter, time: f64) {
        for row in &self.leaving {
            let shown = row.shown.value(time);
            let away = TSTransform::from_translation(vec2(0.0, row.travel * (1.0 - shown)));
            for it in &row.shapes {
                let mut shape = it.shape.clone();
                crate::motion::fade(&mut shape, shown);
                if matches!(shape, Shape::Noop) {
                    continue;
                }
                shape.transform(away);
                painter.add(shape);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, Rect, pos2};

    fn list(rows: &[(&str, Group)]) -> Vec<Place> {
        let place = |(number, (key, group)): (usize, &(&str, Group))| Place {
            key: (*key).into(),
            top: number as f32 * 50.0,
            height: 50.0,
            group: *group,
        };
        rows.iter().enumerate().map(place).collect()
    }

    #[test]
    fn rows_slide_and_fade_as_in_the_web_app() {
        use Group::{Done, Working};
        let mut rows = Rows::default();
        rows.update(list(&[("a", Done), ("b", Done), ("c", Done)]), String::new(), false, 1.0);
        assert!(!rows.moving(1.0), "the first list is just there");
        let shape = ClippedShape::new(Rect::EVERYTHING, Shape::circle_filled(pos2(0.0, 0.0), 4.0, Color32::RED));
        rows.keep("a".into(), vec![shape]);
        rows.update(list(&[("b", Done), ("c", Done)]), String::new(), false, 2.0);
        assert_eq!((rows.now("b", 2.0), rows.now("c", 2.0)), ((50.0, 1.0), (50.0, 1.0)));
        assert_eq!((rows.leaving.len(), rows.leaving[0].travel), (1, 40.0));
        let (half, _) = rows.now("b", 2.075);
        assert!(half > 0.0 && half < 25.0, "{half}");
        // Another change halfway goes on from where the rows are.
        rows.update(list(&[("n", Done), ("b", Done), ("c", Done)]), String::new(), false, 2.075);
        assert_eq!(rows.now("b", 2.075).0, half - 50.0);
        assert_eq!(rows.now("n", 2.075), (-40.0, 0.0));
        assert!(!rows.moving(3.0));
        // A thread that starts working fades instead of crossing the list.
        rows.update(list(&[("n", Working), ("b", Done), ("c", Done)]), String::new(), false, 4.0);
        assert_eq!(rows.now("n", 4.0).1, 0.0);
        rows.update(list(&[("b", Done)]), "closed".into(), false, 4.0);
        assert!(!rows.moving(4.0), "opening and closing a group moves nothing");
    }
}
