//! How the rows of a conversation move together when one comes, goes, opens or changes its height.
//!
//! Everything has its last place at once, so sizes, scrolling and clicks know nothing of this. A row that stood
//! elsewhere in the picture before is drawn from there on its way to its place. What is gone is drawn from its last
//! shapes while it fades.

use crate::motion::{COLORS, FOLD, Glide, Motion, TRAVEL, fade};
use eframe::egui::{Rect, Ui, epaint::ClippedShape, vec2};
use std::collections::HashMap;

/// A row near the screen. Places are counted from the upper edge of the conversation on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub key: u64,
    pub top: f32,
    pub height: f32,
    /// A reply that is written out makes its own motion.
    pub grows: bool,
}

/// A row that is gone, or was higher, as it was painted last.
struct Leaving {
    shapes: Vec<ClippedShape>,
    top: f32,
    /// The rows it stood between that are still here. It moves with the one above, and the one below cuts it off.
    above: Option<(u64, f32)>,
    below: Option<u64>,
    shown: Glide,
}

/// How a row is drawn now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Now {
    pub down: f32,
    pub shown: f32,
    /// Where the row below cuts it off that is still on its way.
    pub until: f32,
}

#[derive(Default)]
pub struct Flow {
    rows: Vec<Spot>,
    /// The last row of the conversation was among them.
    to_last: bool,
    high: f32,
    shapes: HashMap<u64, Vec<ClippedShape>>,
    moves: HashMap<u64, Glide>,
    coming: HashMap<u64, Glide>,
    leaving: Vec<Leaving>,
}

impl Flow {
    /// The next rows just stand there.
    pub fn forget(&mut self) {
        *self = Flow::default();
    }

    /// Takes all that was painted last.
    pub fn take_shapes(&mut self) -> Vec<ClippedShape> {
        let rows = std::mem::take(&mut self.rows);
        rows.iter().filter_map(|row| self.shapes.remove(&row.key)).flatten().collect()
    }

    pub fn moving(&self, now: f64) -> bool {
        let all = self.moves.values().chain(self.coming.values()).chain(self.leaving.iter().map(|it| &it.shown));
        all.into_iter().any(|glide| glide.moves(now))
    }

    fn down(&self, key: u64, now: f64) -> f32 {
        self.moves.get(&key).map_or(0.0, |glide| glide.value(now))
    }

    /// The person scrolled by this much since `update`.
    pub fn scrolled(&mut self, by: f32) {
        for row in &mut self.rows {
            row.top -= by;
        }
    }

    /// Stops all rows where they are. The caller scrolls there, by as much as this gives.
    pub fn stop(&mut self, now: f64) -> f32 {
        let down = self.rows.first().map_or(0.0, |row| self.down(row.key, now));
        for row in &mut self.rows {
            row.top += down;
        }
        self.moves.clear();
        down
    }

    /// The rows as they stand from now on. `travels` says that the person went to another place.
    pub fn update(&mut self, rows: Vec<Spot>, to_last: bool, high: f32, travels: bool, now: f64) {
        if rows == self.rows && !self.moving(now) {
            (self.to_last, self.high) = (to_last, high);
            (self.moves, self.coming, self.leaving) = Default::default();
            return;
        }
        let old: HashMap<u64, usize> = self.rows.iter().enumerate().map(|(place, row)| (row.key, place)).collect();
        let stays: Vec<Option<usize>> = rows.iter().map(|row| old.get(&row.key).copied()).collect();
        let motion = if travels { TRAVEL } else { FOLD };
        if let (Some(first), Some(last)) = (stays.iter().flatten().next(), stays.iter().flatten().last()) {
            let (first, last) = (*first, *last);
            let shifts = self.shifts(&rows, &stays, high);
            let moved = shifts.iter().flatten().any(|shift| shift.abs() > 0.5);
            self.go(&rows, &stays, &shifts, motion, now);
            for (place, row) in rows.iter().enumerate().filter(|(place, _)| stays[*place].is_none()) {
                let above = stays[..place].iter().flatten().last();
                let below = stays[place..].iter().flatten().next();
                let is_new = moved
                    || match (above, below) {
                        (Some(_), Some(_)) => true,
                        (Some(above), None) => *above == last && self.to_last,
                        (None, Some(below)) => *below == first && first > 0,
                        (None, None) => false,
                    };
                if is_new && !row.grows {
                    self.coming.insert(row.key, Glide::from(0.0, 1.0, COLORS, now));
                }
            }
            self.leave(&rows, &stays, now);
        } else {
            (self.moves, self.coming, self.leaving) = Default::default();
        }
        let here: std::collections::HashSet<u64> = rows.iter().map(|row| row.key).collect();
        self.moves.retain(|key, glide| here.contains(key) && glide.moves(now));
        self.coming.retain(|key, glide| here.contains(key) && glide.moves(now));
        self.leaving.retain(|it| it.shown.moves(now));
        self.shapes.clear();
        (self.rows, self.to_last, self.high) = (rows, to_last, high);
    }

    /// How far each row that stays is from its old place, without what a growing reply and a growing message box
    /// do by themselves: they are smooth already.
    fn shifts(&self, rows: &[Spot], stays: &[Option<usize>], high: f32) -> Vec<Option<f32>> {
        let shift = |place: usize| stays[place].map(|old| self.rows[old].top - rows[place].top);
        let grown = rows.iter().zip(stays).enumerate().find_map(|(place, (row, old))| {
            old.filter(|_| row.grows).map(|old| (place, row.height - self.rows[old].height))
        });
        let (at, grown) = grown.unwrap_or((rows.len(), 0.0));
        let own = self.high - high + grown;
        let known = if at < rows.len() { shift(at) } else { (0..rows.len()).find_map(shift) };
        let up = known.unwrap_or(0.0).clamp(own.min(0.0), own.max(0.0));
        (0..rows.len()).map(|place| Some(shift(place)? - if place <= at { up } else { up - grown })).collect()
    }

    fn go(&mut self, rows: &[Spot], stays: &[Option<usize>], shifts: &[Option<f32>], motion: Motion, now: f64) {
        for (row, shift) in rows.iter().zip(shifts) {
            if let Some(shift) = shift.filter(|shift| shift.abs() > 0.5) {
                let from = self.down(row.key, now) + shift;
                self.moves.insert(row.key, Glide::from(from, 0.0, motion, now));
            }
        }
        // A new row moves with the one above it.
        let mut last = None;
        for (row, old) in rows.iter().zip(stays) {
            match old {
                Some(_) => last = Some(self.moves.get(&row.key).copied()),
                None => {
                    if let Some(Some(glide)) = last {
                        self.moves.insert(row.key, glide);
                    }
                }
            }
        }
        let first = rows.iter().zip(stays).find(|(_, old)| old.is_some()).and_then(|(row, _)| self.moves.get(&row.key));
        if let Some(glide) = first.copied() {
            for (row, _) in rows.iter().zip(stays).take_while(|(_, old)| old.is_none()) {
                self.moves.insert(row.key, glide);
            }
        }
    }

    /// Keeps the pictures of the rows that are not here any more or are lower now.
    fn leave(&mut self, rows: &[Spot], stays: &[Option<usize>], now: f64) {
        let new: HashMap<usize, &Spot> =
            rows.iter().zip(stays).filter_map(|(row, old)| old.map(|old| (old, row))).collect();
        for (place, old) in self.rows.iter().enumerate() {
            let lower = new.get(&place).is_some_and(|row| !row.grows && row.height < old.height - 1.0);
            if new.contains_key(&place) && !lower {
                continue;
            }
            let Some(shapes) = self.shapes.remove(&old.key).filter(|shapes| !shapes.is_empty()) else { continue };
            // Where it stood in the last picture. What stays has its new way already, which begins there.
            let above =
                (0..=place).rev().find_map(|place| Some((new.get(&place)?.key, old.top - self.rows[place].top)));
            let below = (place + 1..self.rows.len()).find_map(|place| Some(new.get(&place)?.key));
            let top = above.map_or(old.top + self.down(old.key, now), |_| old.top);
            let shown = Glide::from(1.0, 0.0, COLORS, now);
            self.leaving.push(Leaving { shapes, top, above, below, shown });
        }
    }

    /// Where the rows are drawn now, in their order.
    pub fn now(&self, now: f64) -> Vec<Now> {
        let downs: Vec<f32> = self.rows.iter().map(|row| self.down(row.key, now)).collect();
        let mut until = f32::INFINITY;
        let mut all: Vec<Now> = Vec::with_capacity(downs.len());
        for (place, row) in self.rows.iter().enumerate().rev() {
            let down = downs[place];
            if downs.get(place + 1).is_some_and(|below| *below < down - 0.5) {
                until = self.rows[place + 1].top + downs[place + 1];
            } else if until.is_finite() && row.top + row.height + down <= until {
                until = f32::INFINITY;
            }
            let shown = self.coming.get(&row.key).map_or(1.0, |glide| glide.value(now));
            all.push(Now { down, shown, until });
        }
        all.reverse();
        all
    }

    /// Where a row is drawn at this time, and how much of it shows.
    #[cfg(test)]
    pub fn place_of(&self, key: u64, now: f64) -> Option<(f32, f32)> {
        let row = self.rows.iter().find(|row| row.key == key)?;
        Some((row.top + self.down(key, now), self.coming.get(&key).map_or(1.0, |glide| glide.value(now))))
    }

    /// Keeps what a row painted, in case it is gone in the next picture.
    pub fn keep(&mut self, key: u64, shapes: Vec<ClippedShape>) {
        self.shapes.insert(key, shapes);
    }

    /// Paints what is gone. `top` is the upper edge of the conversation on the screen.
    pub fn paint_leaving(&self, ui: &Ui, top: f32, now: f64) {
        let place = |key: u64| self.rows.iter().find(|row| row.key == key).map(|row| row.top + self.down(key, now));
        for it in &self.leaving {
            let goal = it.above.and_then(|(key, below)| Some(place(key)? + below)).unwrap_or(it.top);
            let until = it.below.and_then(place).map_or(f32::INFINITY, |until| top + until);
            let clip = ui.clip_rect();
            let clip = clip.with_max_y(clip.bottom().min(until));
            paint(ui, &it.shapes, goal - it.top, it.shown.value(now), clip);
        }
    }
}

/// Paints shapes of an earlier picture again.
pub fn paint(ui: &Ui, shapes: &[ClippedShape], down: f32, shown: f32, clip: Rect) {
    if shown <= 0.0 || !clip.is_positive() {
        return;
    }
    for it in shapes {
        let clip = it.clip_rect.translate(vec2(0.0, down)).intersect(clip);
        if clip.is_positive() {
            let mut shape = it.shape.clone();
            shape.translate(vec2(0.0, down));
            fade(&mut shape, shown);
            ui.painter().with_clip_rect(clip).add(shape);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, Shape, pos2};

    /// Rows of these heights from `top` on.
    fn rows(top: f32, heights: &[(u64, f32)]) -> Vec<Spot> {
        let mut y = top;
        let spot = |(key, height): &(u64, f32)| {
            let spot = Spot { key: *key, top: y, height: *height, grows: false };
            y += height;
            spot
        };
        heights.iter().map(spot).collect()
    }

    fn painted(flow: &mut Flow) {
        let shape = ClippedShape::new(Rect::EVERYTHING, Shape::circle_filled(pos2(0.0, 0.0), 4.0, Color32::RED));
        flow.rows.clone().iter().for_each(|row| flow.keep(row.key, vec![shape.clone()]));
    }

    fn downs(flow: &Flow, now: f64) -> Vec<f32> {
        flow.now(now).iter().map(|it| it.down).collect()
    }

    #[test]
    fn what_opens_pushes_the_rows_below_and_turns_around_halfway() {
        let mut flow = Flow::default();
        flow.update(rows(0.0, &[(1, 30.0), (2, 100.0)]), true, 500.0, false, 1.0);
        assert!(!flow.moving(1.0), "what is there first just stands there");
        painted(&mut flow);
        flow.update(rows(0.0, &[(1, 30.0), (8, 40.0), (9, 60.0), (2, 100.0)]), true, 500.0, false, 2.0);
        let now = flow.now(2.0);
        assert_eq!(downs(&flow, 2.0), [0.0, 0.0, 0.0, -100.0]);
        // They come into view behind the lower edge, which is the row that moves.
        assert_eq!((now[1].shown, now[1].until, now[2].until), (0.0, 30.0, 30.0));
        let half = downs(&flow, 2.05)[3];
        assert!(half > -70.0 && half < -20.0, "{half}");
        assert_eq!((now[3].until, flow.now(2.05)[0].until), (f32::INFINITY, f32::INFINITY));
        painted(&mut flow);
        // Closed again on its way: the row below goes back from where it is.
        flow.update(rows(0.0, &[(1, 30.0), (2, 100.0)]), true, 500.0, false, 2.05);
        assert!((downs(&flow, 2.05)[1] - (100.0 + half)).abs() < 0.01);
        assert_eq!(flow.leaving.len(), 2);
        assert_eq!((flow.leaving[1].above, flow.leaving[1].below), (Some((1, 70.0)), Some(2)));
        assert!(!flow.moving(2.3));
        flow.update(rows(0.0, &[(1, 30.0), (2, 100.0)]), true, 500.0, false, 2.3);
        assert!(flow.leaving.is_empty() && flow.moves.is_empty());
    }

    #[test]
    fn at_the_end_the_page_glides_and_a_growing_reply_is_not_held_back() {
        let mut flow = Flow::default();
        flow.update(rows(300.0, &[(1, 100.0), (2, 100.0)]), true, 500.0, false, 1.0);
        // A new row at the end: all go up by its height, and it comes with them.
        flow.update(rows(272.0, &[(1, 100.0), (2, 100.0), (3, 28.0)]), true, 500.0, false, 2.0);
        assert_eq!(downs(&flow, 2.0), [28.0; 3]);
        assert_eq!(flow.now(2.0)[2].shown, 0.0);
        // The reply grows by 20 at the end, and the message box by 10.
        let mut flow = Flow::default();
        let mut now = rows(300.0, &[(1, 100.0), (2, 100.0)]);
        now[1].grows = true;
        flow.update(now, true, 500.0, false, 1.0);
        let mut now = rows(270.0, &[(1, 100.0), (2, 120.0)]);
        now[1].grows = true;
        flow.update(now, true, 490.0, false, 2.0);
        assert_eq!(downs(&flow, 2.0), [0.0; 2]);
        // In a short conversation it pushes what is below, at once as well.
        let mut now = rows(270.0, &[(1, 100.0), (2, 150.0), (3, 20.0)]);
        now[1].grows = true;
        flow.update(now.clone(), true, 490.0, false, 2.1);
        (now[1].height, now[2].top) = (170.0, now[2].top + 20.0);
        flow.update(now, true, 490.0, false, 2.12);
        assert_eq!(downs(&flow, 2.12), [0.0; 3]);
    }

    #[test]
    fn scrolling_moves_nothing_and_stops_a_travel_where_it_is() {
        let mut flow = Flow::default();
        flow.update(rows(0.0, &[(1, 100.0), (2, 100.0)]), false, 500.0, false, 1.0);
        flow.update(rows(-200.0, &[(1, 100.0), (2, 100.0), (3, 100.0)]), false, 500.0, true, 2.0);
        assert_eq!(downs(&flow, 2.0), [200.0; 3]);
        let down = flow.stop(2.05);
        assert!(down > 20.0 && down < 180.0);
        flow.update(rows(-200.0 + down, &[(1, 100.0), (2, 100.0), (3, 100.0)]), false, 500.0, false, 2.06);
        assert!(downs(&flow, 2.06).iter().all(|down| *down == 0.0));
        // Rows that come near while the person scrolls do not fade in.
        flow.update(rows(-200.0 + down, &[(1, 100.0), (2, 100.0), (3, 100.0), (4, 9.0)]), false, 500.0, false, 2.4);
        assert_eq!(flow.now(2.4)[3].shown, 1.0);
        // Another place far away has none of the rows of before.
        flow.update(rows(0.0, &[(7, 100.0)]), false, 500.0, true, 3.0);
        assert!(!flow.moving(3.0));
    }

    #[test]
    fn what_takes_the_place_of_another_row_stands_in_its_place() {
        let mut flow = Flow::default();
        flow.update(rows(0.0, &[(1, 50.0), (2, 37.0), (3, 28.0), (4, 90.0)]), true, 500.0, false, 1.0);
        painted(&mut flow);
        flow.update(rows(0.0, &[(1, 50.0), (9, 36.0), (4, 90.0)]), true, 500.0, false, 2.0);
        let now = flow.now(2.0);
        assert_eq!((now[1].down, now[1].shown, now[2].down), (0.0, 0.0, 29.0));
        assert_eq!(flow.leaving.len(), 2);
        assert!(flow.leaving.iter().all(|it| it.below == Some(4)));
    }
}
