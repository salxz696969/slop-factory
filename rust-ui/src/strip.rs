//! A row of tabs that scrolls sideways when there are more than fit.

use eframe::egui::{Id, Rect, Ui, Vec2};

pub struct Strip {
    id: Id,
    room: Rect,
    before: Rect,
    offset: f32,
    active: Option<usize>,
    /// How wide the room was in the picture before.
    wide: f32,
    /// The tab in front was in view, and the person did not scroll since.
    seen: bool,
}

/// What stays between two pictures: how far it is scrolled, the tab in front, the width of the room, and whether that tab
/// was in view.
type Kept = (f32, Option<usize>, f32, bool);

impl Strip {
    /// Nothing is drawn outside of `room` until the row ends.
    pub fn begin(ui: &mut Ui, name: &str, room: Rect) -> Self {
        let id = ui.scope_id().with(name);
        let (mut offset, active, wide, mut seen) = ui.data(|data| data.get_temp::<Kept>(id)).unwrap_or_default();
        let before = ui.clip_rect();
        if ui.rect_contains_pointer(room) {
            let moved = ui.input(|input| input.smooth_scroll_delta());
            offset -= moved.x + moved.y;
            seen &= moved == Vec2::ZERO;
        }
        ui.set_clip_rect(before.intersect(room));
        Strip { id, room, before, offset: offset.max(0.0), active, wide, seen }
    }

    /// Scrolls the row in the next picture.
    pub fn pull(ui: &Ui, name: &str, by: f32) {
        let id = ui.scope_id().with(name);
        let (offset, active, wide, _) = ui.data(|data| data.get_temp::<Kept>(id)).unwrap_or_default();
        ui.data_mut(|data| data.insert_temp(id, (offset + by, active, wide, false)));
        ui.ctx().request_repaint();
    }

    /// Where the first tab begins.
    pub fn left(&self) -> f32 {
        self.room.left() - self.offset.round()
    }

    /// `right` is where the last tab ended, and `active` the number and the place of the tab in front.
    /// Gives where the visible tabs end.
    pub fn end(mut self, ui: &mut Ui, right: f32, active: Option<(usize, Rect)>) -> f32 {
        ui.set_clip_rect(self.before);
        let shown = self.left();
        let offset = self.offset;
        let front = active.map(|(place, _)| place);
        // A tab that comes to the front comes into view; after that the person can scroll away. With less room than
        // before it comes into view again, and also when the tabs before it get wider, as when their names come.
        let less = self.room.width() < self.wide;
        if let Some((_, tab)) = active.filter(|_| less || self.seen || front != self.active) {
            let (from, to) = (tab.left() - shown, tab.right() - shown);
            self.offset = self.offset.max(to - self.room.width()).min(from);
        }
        let most = (right - shown - self.room.width()).max(0.0);
        self.offset = self.offset.clamp(0.0, most);
        if most > 0.0 && ui.rect_contains_pointer(self.room) {
            // The wheel is used up here and moves nothing else.
            ui.input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
        }
        if self.offset != offset {
            ui.request_repaint();
        }
        let seen = active.is_some_and(|(_, tab)| {
            let (from, to) = (tab.left() - shown - self.offset, tab.right() - shown - self.offset);
            from >= -0.5 && (to <= self.room.width() + 0.5 || from <= 0.5)
        });
        ui.data_mut(|data| data.insert_temp(self.id, (self.offset, front, self.room.width(), seen)));
        right.min(self.room.right())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, Event, Modifiers, MouseWheelUnit, RawInput, TouchPhase, pos2, vec2};

    #[test]
    fn the_tab_in_front_stays_in_view_until_the_person_scrolls() {
        let ctx = Context::default();
        let room = Rect::from_min_size(pos2(0.0, 0.0), vec2(150.0, 40.0));
        // Three tabs of this width, and the last one is in front. Gives where it begins.
        let draw = |wide: f32, events: Vec<Event>| {
            let mut left = 0.0;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 200.0))),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                let strip = Strip::begin(ui, "tabs", room);
                left = strip.left() + 2.0 * wide;
                let tab = Rect::from_min_size(pos2(left, 0.0), vec2(wide, 40.0));
                strip.end(ui, left + wide, Some((2, tab)));
            })
            .textures_delta
            .clear();
            left
        };
        draw(40.0, vec![]);
        assert_eq!(draw(40.0, vec![]), 80.0);
        // The names came, and the tabs are wider.
        draw(100.0, vec![]);
        assert_eq!(draw(100.0, vec![]), 50.0);
        let (unit, phase, modifiers) = (MouseWheelUnit::Point, TouchPhase::Move, Modifiers::NONE);
        let source = eframe::egui::MouseWheelSource::Unknown;
        let wheel = Event::MouseWheel { unit, delta: vec2(0.0, 90.0), phase, modifiers, source };
        draw(100.0, vec![Event::PointerMoved(pos2(20.0, 20.0)), wheel]);
        (0..30).for_each(|_| drop(draw(100.0, vec![])));
        let scrolled = draw(100.0, vec![]);
        assert!(scrolled > 100.0, "{scrolled}");
        assert_eq!(draw(101.0, vec![]), scrolled + 2.0);
    }
}
