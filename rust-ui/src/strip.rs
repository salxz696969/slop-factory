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
}

/// What stays between two pictures: how far it is scrolled, the tab in front, and the width of the room.
type Kept = (f32, Option<usize>, f32);

impl Strip {
    /// Nothing is drawn outside of `room` until the row ends.
    pub fn begin(ui: &mut Ui, name: &str, room: Rect) -> Self {
        let id = ui.scope_id().with(name);
        let (mut offset, active, wide) = ui.data(|data| data.get_temp::<Kept>(id)).unwrap_or_default();
        let before = ui.clip_rect();
        if ui.rect_contains_pointer(room) {
            let moved = ui.input(|input| input.smooth_scroll_delta());
            offset -= moved.x + moved.y;
        }
        ui.set_clip_rect(before.intersect(room));
        Strip { id, room, before, offset: offset.max(0.0), active, wide }
    }

    /// Scrolls the row in the next picture.
    pub fn pull(ui: &Ui, name: &str, by: f32) {
        let id = ui.scope_id().with(name);
        let (offset, active, wide) = ui.data(|data| data.get_temp::<Kept>(id)).unwrap_or_default();
        ui.data_mut(|data| data.insert_temp(id, (offset + by, active, wide)));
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
        // before it comes into view again.
        let less = self.room.width() < self.wide;
        if let Some((_, tab)) = active.filter(|_| less || front != self.active) {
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
        ui.data_mut(|data| data.insert_temp(self.id, (self.offset, front, self.room.width())));
        right.min(self.room.right())
    }
}
