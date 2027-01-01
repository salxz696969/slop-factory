//! Several threads beside and below each other in the main chat area, as the editor groups of VS Code.
//!
//! A thread that is dragged there from the list, or by the bar of its pane, goes to the side of the pane it is let go
//! at, or into its place in the middle (`split`). The edges between the panes can be dragged. Each pane has its own
//! timeline, message box and side chat.

use crate::app::{App, Page};
use crate::bar::{Shades, icon_control, square};
use crate::log::Area;
use crate::model::Group;
use crate::reader::Hint;
use crate::split::{Edge, Side, Split, side_at};
use crate::theme::{self, icons, sm, tint, xs};
use eframe::egui::{self, Color32, CursorIcon, Id, LayerId, Order, Pos2, Rect, Sense, Ui, pos2, vec2};
use std::collections::HashSet;

/// With less than this for each column the panes stand below each other, and the area scrolls.
const LEAST_WIDTH: f32 = 300.0;
/// No row gets less than this. The area scrolls before that.
const LEAST_HEIGHT: f32 = 230.0;
/// Panes that stand below each other for want of width have at least this.
const STACKED_HEIGHT: f32 = 380.0;
/// So near to the edge of the whole area a thread goes beside all panes.
const OUTER: f32 = 26.0;
/// How far from an edge between two panes it can be taken.
const GRIP: f32 = 4.0;
/// The pane of a new agent, which has no thread yet.
pub const DRAFT: &str = "draft";
/// Height of each pane's own header bar in multi-thread mode.
const PANE_HEADER: f32 = 40.0;

/// Where a thread goes that is dragged over the main chat: at this pane, or beside all of them.
#[derive(Clone, Debug, PartialEq)]
struct DropTarget {
    at: Option<String>,
    side: Side,
    label: &'static str,
    /// The part of the window that shows it.
    place: Rect,
}

/// A thread row being dragged from the left sidebar into the main chat area.
#[derive(Clone, Debug)]
pub struct ThreadDrag {
    pub thread_id: String,
    pub title: String,
    pub project_id: String,
}

/// Where the panes are, from the top left of what scrolls.
struct Layout {
    chats: Vec<String>,
    rects: Vec<Rect>,
    /// The edges that can be dragged.
    edges: Vec<Edge>,
    width: f32,
    height: f32,
    scrollable: bool,
}

/// A grid that scrolls leaves this much at its right for the scroll bar, which floats and would else lie over the
/// buttons of the right column.
const BAR_GUTTER: f32 = 14.0;

impl Layout {
    fn of(split: &Split, chat: Rect) -> Self {
        let chats = split.chats();
        let stacked = chat.width() < LEAST_WIDTH * split.columns() as f32 && split.columns() > 1;
        let (split, height) = if stacked {
            let count = chats.len() as f32;
            let share = chat.height() / count;
            let each = if share >= STACKED_HEIGHT { share } else { chat.height().max(STACKED_HEIGHT) };
            (Split::stacked(&chats), each * count)
        } else {
            (split.clone(), chat.height().max(LEAST_HEIGHT * split.rows() as f32))
        };
        let scrollable = height > chat.height() + 0.5;
        let width = (chat.width() - if scrollable { BAR_GUTTER } else { 0.0 }).max(1.0);
        let (rects, edges) = split.places(Rect::from_min_size(Pos2::ZERO, vec2(width, height)));
        Layout { chats, rects, edges: if stacked { Vec::new() } else { edges }, width, height, scrollable }
    }
}

/// Text scrolls on behind the message box, and a pane ends a little below the box: the pane's ground covers that
/// strip so no line of text shows under the box, above the next pane.
fn cover_below_box(ui: &Ui, body: Rect, frame: Option<Rect>) {
    let Some(frame) = frame.filter(|it| body.contains(it.center()) && it.bottom() < body.bottom()) else { return };
    let strip = Rect::from_min_max(pos2(body.left(), frame.bottom()), body.max);
    crate::scene::page(ui.painter(), strip);
}

/// Where a pane that is just coming in starts: folded flat against the outer edge of its slot.
fn entering(goal: Rect, width: f32, height: f32) -> Rect {
    if goal.width() < width - 0.5 {
        if goal.center().x > width / 2.0 { goal.with_min_x(goal.right()) } else { goal.with_max_x(goal.left()) }
    } else if goal.center().y > height / 2.0 {
        goal.with_min_y(goal.bottom())
    } else {
        goal.with_max_y(goal.top())
    }
}

impl App {
    /// Key under which the current tab's extra panes are remembered in `Stored`.
    pub fn active_tab_key(&self) -> String {
        self.stored.active.clone().unwrap_or_else(|| "home".to_owned())
    }

    /// The main pane: the open thread, or the box of a new agent beside other panes.
    pub fn main_id(&self) -> Option<&str> {
        self.open.as_deref().or(self.draft_pane.then_some(DRAFT))
    }

    /// Ordered, deduplicated list of threads currently shown in the main chat area.
    pub fn main_threads(&self) -> Vec<String> {
        let mut list = Vec::new();
        list.extend(self.main_id().map(str::to_owned));
        for id in &self.extra_threads {
            if !list.contains(id) {
                list.push(id.clone());
            }
        }
        list
    }

    /// True when two or more threads are displayed simultaneously in the main chat area.
    pub fn is_multi_chat(&self) -> bool {
        self.main_threads().len() > 1
    }

    /// True when `id` is one of the threads currently shown in the main chat area.
    pub fn is_thread_in_main(&self, id: &str) -> bool {
        self.main_id() == Some(id) || self.extra_threads.iter().any(|it| it == id)
    }

    /// The thread whose pane currently has focus in the main chat area.
    pub fn focused_thread(&self) -> Option<&str> {
        self.focused_pane.as_deref().filter(|id| self.is_thread_in_main(id)).or(self.main_id())
    }

    /// True when `id` is the message box of this window, any open grid pane, or any side chat.
    pub fn is_any_message_box(&self, ctx: &egui::Context, id: egui::Id) -> bool {
        if id == self.message_box() || self.side_has_keyboard(ctx) {
            return true;
        }
        self.pane_apps.values().any(|pane| id == pane.message_box() || pane.side_has_keyboard(ctx))
    }

    /// The message box that should receive stray typing (the focused pane's box in multi-chat).
    pub fn active_message_box(&self) -> egui::Id {
        if self.is_multi_chat()
            && let Some(id) = self.focused_thread()
            && self.main_id() != Some(id)
            && let Some(pane) = self.pane_apps.get(id)
        {
            return pane.message_box();
        }
        self.message_box()
    }

    /// Distinct project IDs represented among all threads currently open in the main chat area.
    pub fn main_chat_projects(&self) -> HashSet<String> {
        let mut projects = HashSet::new();
        for id in self.main_threads() {
            if let Some(thread) = self.shell.threads.get(&id) {
                projects.insert(thread.project_id.clone());
            } else if self.main_id() == Some(id.as_str())
                && let Some(project) = self.project_id()
            {
                projects.insert(project);
            }
        }
        projects
    }

    /// True when threads from two or more different projects are open together in the main chat.
    pub fn has_multi_project_chat(&self) -> bool {
        self.main_chat_projects().len() > 1
    }

    /// Accent color for a project (gray for Home, otherwise the project's chosen or derived color).
    pub fn project_accent_color(&self, project_id: &str) -> Color32 {
        if self.is_laptop(project_id) {
            return theme::gray();
        }
        self.shell.project(project_id).map_or(theme::gray(), |project| self.project_color(project))
    }

    /// True when `project` has a running/working thread open in the main chat or as `tab_thread`.
    pub fn tab_has_running_thread(&self, project: &str, tab_thread: Option<&str>) -> bool {
        let is_running = |id: &str| {
            self.shell
                .threads
                .get(id)
                .is_some_and(|thread| thread.project_id == project && thread.group() == Group::Working)
        };
        if let Some(id) = tab_thread
            && is_running(id)
        {
            return true;
        }
        self.main_threads().iter().any(|id| is_running(id))
    }

    /// Persists the current tab's extra panes into `Stored`.
    pub fn sync_extra_threads_to_stored(&mut self) {
        let key = self.active_tab_key();
        if self.extra_threads.is_empty() {
            self.stored.extra_threads.remove(&key);
        } else {
            self.stored.extra_threads.insert(key, self.extra_threads.clone());
        }
    }

    /// Restores the active tab's extra panes from `Stored`, dropping deleted or duplicate entries.
    pub fn restore_extra_threads_from_stored(&mut self) {
        let key = self.active_tab_key();
        let open = self.open.clone();
        let saved = self.stored.extra_threads.get(&key).cloned().unwrap_or_default();
        self.extra_threads.clear();
        for id in saved {
            if Some(&id) != open.as_ref()
                && !self.extra_threads.contains(&id)
                && (!self.shell.loaded || self.shell.may_have(&id))
            {
                self.extra_threads.push(id);
            }
        }
        self.focused_pane = self.main_id().map(str::to_owned);
    }

    /// Drops deleted or duplicate extra panes and promotes an extra pane if `self.open` became empty.
    pub fn settle_panes(&mut self) {
        if self.shell.loaded {
            let known = &self.shell;
            self.extra_threads.retain(|id| known.may_have(id));
        }
        if let Some(open) = self.open.as_deref() {
            self.extra_threads.retain(|id| id != open);
        } else if !self.extra_threads.is_empty() && !self.draft_pane {
            let next = self.extra_threads.remove(0);
            self.show_thread(&next);
            self.sync_extra_threads_to_stored();
        }
        // Alone it is the usual page of a new thread.
        self.draft_pane &= self.open.is_none() && !self.extra_threads.is_empty();
        if let Some(focused) = &self.focused_pane
            && !self.is_thread_in_main(focused)
        {
            self.focused_pane = self.main_id().map(str::to_owned);
        }
        if !self.is_nested() {
            let (key, split) = (self.active_tab_key(), self.split().filter(|_| self.is_multi_chat()));
            match split {
                Some(split) if self.stored.splits.get(&key) != Some(&split) => {
                    self.stored.splits.insert(key, split);
                }
                Some(_) => {}
                None => {
                    self.stored.splits.remove(&key);
                }
            }
        }
    }

    /// How the threads on the screen share the main chat area.
    pub fn split(&self) -> Option<Split> {
        Split::settled(self.stored.splits.get(&self.active_tab_key()).cloned(), &self.main_threads())
    }

    /// Adds a thread as a new pane in the main chat area, or focuses it there.
    #[cfg(test)]
    pub fn add_thread_pane(&mut self, id: &str) {
        self.split_thread(id, None, Side::Right);
    }

    fn copy_pane_draft_to_main(&mut self, id: &str) {
        if let Some(pane) = self.pane_apps.get_mut(id) {
            pane.note_unsent();
            self.stored.copy_unsent(&pane.stored, id);
        }
    }

    /// Puts a thread at this side of the pane `at`, or of all panes, and gives it the keyboard. One that is there
    /// already moves. Without room for one more it takes the place of the pane.
    pub fn split_thread(&mut self, id: &str, at: Option<&str>, side: Side) {
        self.choosing = false;
        self.leave_list();
        let split = match self.split() {
            None => Split::chat(id),
            Some(split) => {
                let here = at.or(self.focused_thread()).map(str::to_owned);
                let found = split.with(id, at, side).or_else(|| split.with(id, here.as_deref(), Side::Here));
                found.unwrap_or(split)
            }
        };
        let chats = split.chats();
        if !self.main_id().is_some_and(|open| chats.iter().any(|it| it == open)) {
            let first = if chats.iter().any(|it| it == id) { id.to_owned() } else { chats[0].clone() };
            self.copy_pane_draft_to_main(&first);
            self.show_thread(&first);
        }
        let open = self.main_id().map(str::to_owned);
        self.extra_threads = chats.into_iter().filter(|it| Some(it) != open.as_ref()).collect();
        self.sync_extra_threads_to_stored();
        self.stored.splits.insert(self.active_tab_key(), split);
        self.focus_thread_pane(id);
    }

    /// Makes a thread on the screen the one that the side panel belongs to. The panes stay where they are.
    pub fn lead_with(&mut self, id: &str) -> bool {
        let Some(slot) = self.extra_threads.iter().position(|it| it == id) else { return false };
        let Some(before) = self.open.clone() else { return false };
        self.copy_pane_draft_to_main(id);
        self.show_thread(id);
        self.extra_threads[slot] = before;
        self.sync_extra_threads_to_stored();
        self.focus_thread_pane(id);
        true
    }

    /// Closes one pane from the main chat area. If the primary pane is closed while extras remain,
    /// the first extra pane is promoted to primary.
    pub fn close_thread_pane(&mut self, id: &str) {
        if self.main_id() == Some(id) {
            if !self.extra_threads.is_empty() {
                let next = self.extra_threads.remove(0);
                self.draft_pane = false;
                self.copy_pane_draft_to_main(&next);
                self.show_thread(&next);
                self.sync_extra_threads_to_stored();
                if self.focused_pane.as_deref() == Some(id) {
                    self.focus_thread_pane(&next);
                }
            }
            return self.forget_projects_without_panes();
        }
        self.extra_threads.retain(|it| it != id);
        self.sync_extra_threads_to_stored();
        if self.focused_pane.as_deref() == Some(id)
            && let Some(open) = self.main_id().map(str::to_owned)
        {
            self.focus_thread_pane(&open);
        }
        self.forget_projects_without_panes();
    }

    /// Sidebar click handler while multiple threads are open: focuses the pane if already open,
    /// otherwise replaces the currently focused pane's thread with `id`.
    pub fn select_thread_in_multi(&mut self, id: &str) {
        if self.go_to_thread_together(id) {
            return;
        }
        if self.is_thread_in_main(id) {
            self.focus_thread_pane(id);
            return;
        }
        let focused = self.focused_thread().unwrap_or_default().to_owned();
        self.put_in_pane(&focused, id);
    }

    /// Shows a thread in the place of another pane, or of the main one.
    pub fn put_in_pane(&mut self, pane: &str, id: &str) {
        match self.extra_threads.iter_mut().find(|it| *it == pane) {
            Some(slot) => id.clone_into(slot),
            None => self.show_thread(id),
        }
        self.sync_extra_threads_to_stored();
        self.focus_thread_pane(id);
    }

    /// Moves focus to `id`'s pane and scrolls it into view in the grid.
    pub fn focus_thread_pane(&mut self, id: &str) {
        self.focused_pane = Some(id.to_owned());
        self.scroll_to_pane = Some(id.to_owned());
        self.focus_pane_box = Some(id.to_owned());
        self.area = Area::Chat;
        let is_primary = self.main_id() == Some(id);
        self.composer.focus = is_primary;
        if !is_primary && let Some(pane) = self.pane_apps.get_mut(id) {
            pane.composer.focus = true;
        }
        self.ctx.request_repaint();
    }

    /// Takes or creates the nested `App` state for an extra pane in the main chat grid.
    pub fn take_pane(&mut self, ui: &Ui, id: &str) -> Box<App> {
        let pane = self.pane_apps.remove(id).unwrap_or_else(|| {
            let mut pane = App::with(&self.ctx, self.stored.for_another(None), self.address.clone());
            pane.is_pane = true;
            pane.open = Some(id.to_owned());
            pane.stored.copy_unsent(&self.stored, id);
            pane.take_files_over(id, self.attachments.take(id));
            Box::new(pane)
        });
        pane.draws_in(ui.ctx().viewport_id());
        pane
    }

    /// Cleans up extra pane `App` instances that are no longer open in the grid, keeping unsent drafts.
    pub fn put_panes_away(&mut self) {
        let extra = &self.extra_threads;
        let hidden: Vec<String> =
            self.pane_apps.keys().filter(|id| !extra.iter().any(|kept| kept == *id)).cloned().collect();
        for id in hidden {
            let Some(mut pane) = self.pane_apps.remove(&id) else { continue };
            pane.listen();
            pane.take_commands();
            if pane.waits() || !pane.runs.is_empty() {
                self.pane_apps.insert(id, pane);
                continue;
            }
            pane.put_sides_away(|_| false);
            pane.note_unsent();
            self.stored.copy_unsent(&pane.stored, &id);
            for (key, files) in pane.attachments.take_all() {
                self.take_files_over(&key, files);
            }
            self.fetch_restoring();
        }
    }

    /// Flushes and drops all extra panes when the window is closing.
    pub fn put_all_panes_away(&mut self) {
        let ids: Vec<String> = self.pane_apps.keys().cloned().collect();
        for id in ids {
            let Some(mut pane) = self.pane_apps.remove(&id) else { continue };
            pane.put_sides_away(|_| false);
            pane.sides.values_mut().for_each(|side| side.settle());
            pane.put_sides_away(|_| false);
            pane.settle();
            pane.note_unsent();
            self.stored.copy_unsent(&pane.stored, &id);
            for (key, files) in pane.attachments.take_all() {
                self.take_files_over(&key, files);
            }
        }
    }

    /// Persistent temp-data key for the current tab's multi-chat vertical scroll offset.
    fn multi_scroll_id(&self) -> Id {
        Id::unique(("multi_chat_scroll_offset", self.active_tab_key()))
    }

    /// What is dragged and can go to a side of the chat: a thread, or a project that is not there yet.
    fn dragged_over_chat(&self) -> Option<String> {
        let project = || {
            let tab = self.stored.tab(self.tab_drag.as_deref()?)?;
            let shown = self.project_id().as_deref() == Some(tab.project.as_str()) || self.is_together(&tab.project);
            (!shown).then(|| format!("project:{}", tab.project))
        };
        self.thread_drag.as_ref().map(|drag| drag.thread_id.clone()).or_else(project)
    }

    /// Puts the dragged project beside those on the screen when it was let go over the chat.
    pub fn drop_project_over_chat(&mut self, ctx: &egui::Context) -> bool {
        let Some(mouse) = ctx.input(|input| input.pointer.latest_pos()) else { return false };
        let Some(drag) = self.dragged_over_chat().filter(|_| self.chat_place.contains(mouse)) else { return false };
        let Some(project) = drag.strip_prefix("project:") else { return false };
        let scrolled = ctx.data(|data| data.get_temp::<f32>(self.multi_scroll_id())).unwrap_or(0.0);
        let target = self.compute_drop_target(&drag, self.chat_place, mouse, scrolled);
        if target.side == Side::Here && !self.is_multi_chat() {
            self.show_project(Some(project.to_owned()));
            self.show_all_projects(false);
        } else {
            self.add_project_beside(project, target.at.as_deref(), target.side);
        }
        true
    }

    /// Commits or cancels a finished thread drag before the chat area is laid out for this frame.
    pub fn finish_thread_drag(&mut self, ui: &Ui, chat: Rect) {
        self.chat_place = if self.choosing { Rect::NOTHING } else { chat };
        let Some(drag) = self.thread_drag.clone() else { return };
        if ui.input(|input| input.focused && input.pointer.primary_down()) {
            return;
        }
        self.thread_drag = None;
        if !self.choosing
            && ui.input(|input| input.focused && input.pointer.button_released(egui::PointerButton::Primary))
            && let Some(pos) = ui.input(|input| input.pointer.interact_pos())
            && chat.width() > 0.0
            && chat.contains(pos)
        {
            let scroll_offset = ui.data(|data| data.get_temp::<f32>(self.multi_scroll_id())).unwrap_or(0.0);
            let target = self.compute_drop_target(&drag.thread_id, chat, pos, scroll_offset);
            self.split_thread(&drag.thread_id, target.at.as_deref(), target.side);
        }
    }

    /// Shows where the dragged thread goes when it is let go now. The panes stay where they are until then.
    pub fn show_drop(&self, ui: &Ui, chat: Rect) {
        let id = Id::unique("place for a dragged thread");
        let ctx = ui.ctx();
        let (down, mouse) = ui.input(|input| (input.pointer.primary_down(), input.pointer.latest_pos()));
        let mouse = mouse.filter(|mouse| down && !self.choosing && chat.width() > 0.0 && chat.contains(*mouse));
        let Some((drag, mouse)) = self.dragged_over_chat().zip(mouse) else {
            ctx.data_mut(|data| data.remove::<Rect>(id));
            crate::motion::ahead(ctx, id, 0.0, crate::motion::PANES, true);
            return;
        };
        let scrolled = ui.data(|data| data.get_temp::<f32>(self.multi_scroll_id())).unwrap_or(0.0);
        let target = self.compute_drop_target(&drag, chat, mouse, scrolled);
        // It glides from the place before, and comes up where the mouse came in.
        let first = ctx.data(|data| data.get_temp::<Rect>(id)).is_none();
        ctx.data_mut(|data| data.insert_temp(id, target.place));
        let goal = target.place.shrink(6.0);
        let side = |part: usize, goal: f32| {
            crate::motion::ahead_from(ctx, id.with(part), goal, goal, crate::motion::PANES, first)
        };
        let min = pos2(side(0, goal.left()), side(1, goal.top()));
        let rect = Rect::from_min_max(min, pos2(side(2, goal.right()), side(3, goal.bottom())).max(min));
        let shown = crate::motion::ahead(ctx, id, 1.0, crate::motion::PANES, false);
        let painter = ctx.layer_painter(LayerId::new(Order::Foreground, id)).with_clip_rect(chat);
        let accent = theme::primary();
        theme::fill(&painter, rect, 14.0, tint(accent, 0.2 * shown));
        theme::outline_of(&painter, rect, 14.0, 2.0, tint(accent, 0.85 * shown));
        let words = sm(theme::text()).weight(600.0).lay(&painter, target.label, (rect.width() - 40.0).max(20.0));
        let card = Rect::from_center_size(rect.center(), words.size() + vec2(28.0, 16.0));
        if rect.contains_rect(card) {
            theme::float(&painter, card, card.height() / 2.0);
            painter.galley(card.center() - words.size() / 2.0, words, theme::text());
        }
    }

    /// Draws the panes inside `chat`, which scroll when there is too little room for them.
    pub fn draw_multi_chat(&mut self, ui: &mut Ui, chat: Rect) {
        let real_threads = self.main_threads();
        let Some(split) = self.split() else { return };
        let layout = Layout::of(&split, chat);
        let display_threads = layout.chats.clone();
        let dragging = self.thread_drag.is_some();
        let multi_project = self.has_multi_project_chat();
        let grid_area = chat;
        let max_scroll = (layout.height - grid_area.height()).max(0.0);
        let scroll_data_id = self.multi_scroll_id();
        let mut scroll_offset =
            ui.data(|data| data.get_temp::<f32>(scroll_data_id)).unwrap_or(0.0).clamp(0.0, max_scroll);
        let mut scroll_override = false;

        let primary_id = self.message_box();
        let primary_has_keys = ui.memory(|memory| memory.has_focus(primary_id)) || self.side_has_keyboard(ui.ctx());
        let mut keyboard_pane = if primary_has_keys { self.main_id().map(str::to_owned) } else { None };
        let mut known_boxes = HashSet::new();
        known_boxes.insert(primary_id);
        for id in &real_threads {
            if self.main_id() == Some(id.as_str()) {
                continue;
            }
            if let Some(pane) = self.pane_apps.get(id) {
                let box_id = pane.message_box();
                known_boxes.insert(box_id);
                if keyboard_pane.is_none()
                    && (ui.memory(|memory| memory.has_focus(box_id)) || pane.side_has_keyboard(ui.ctx()))
                {
                    keyboard_pane = Some(id.clone());
                }
            }
        }
        if let Some(id) = &keyboard_pane {
            self.focused_pane = Some(id.clone());
        }
        let focused_widget = ui.memory(|memory| memory.focused());
        let other_widget_focused = focused_widget.is_some_and(|id| {
            !known_boxes.contains(&id)
                && !self.side_has_keyboard(ui.ctx())
                && !self.pane_apps.values().any(|pane| pane.side_has_keyboard(ui.ctx()))
        });
        let clicked_outside = ui.input(|input| {
            input.events.iter().any(
                |event| matches!(event, egui::Event::PointerButton { pos, pressed: true, .. } if !chat.contains(*pos)),
            )
        });
        let mut request_box_for: Option<String> = None;
        if let Some(wanted) = self.focus_pane_box.take()
            && self.is_thread_in_main(&wanted)
        {
            for box_id in &known_boxes {
                ui.memory_mut(|memory| memory.surrender_focus(*box_id));
            }
            self.focused_pane = Some(wanted.clone());
            keyboard_pane = Some(wanted.clone());
            self.area = Area::Chat;
            if self.main_id() == Some(wanted.as_str()) {
                self.composer.focus = true;
            } else {
                self.composer.focus = false;
                request_box_for = Some(wanted);
            }
        } else if clicked_outside && !dragging {
            for box_id in &known_boxes {
                ui.memory_mut(|memory| memory.surrender_focus(*box_id));
            }
            keyboard_pane = None;
        }
        // Text edits lose focus on an outside click. Route the completed click after that,
        // leaving text selection and header drags alone.
        let click_pos = ui.input(|input| {
            input
                .pointer
                .interact_pos()
                .filter(|pos| !dragging && input.pointer.primary_clicked() && grid_area.contains(*pos))
        });

        let mut close_request: Option<String> = None;

        // Allow wheel scrolling over any pane header bar (or Alt+wheel anywhere in the grid) so inner
        // timelines never trap the user from scrolling through threads.
        if layout.scrollable && max_scroll > 0.0 {
            let (mouse, wheel_y, alt_held) =
                ui.input(|input| (input.pointer.latest_pos(), input.smooth_scroll_delta().y, input.modifiers.alt));
            if wheel_y.abs() > 0.0
                && let Some(pos) = mouse
                && grid_area.contains(pos)
            {
                let origin = pos2(grid_area.left(), grid_area.top() - scroll_offset);
                let over_header = layout.rects.iter().any(|rect| {
                    let rect = rect.translate(origin.to_vec2());
                    rect.with_max_y(rect.top() + PANE_HEADER).contains(pos)
                });
                if over_header || alt_held {
                    scroll_offset = (scroll_offset - wheel_y).clamp(0.0, max_scroll);
                    scroll_override = true;
                }
            }
        }

        if let Some(target) = self.scroll_to_pane.take()
            && let Some(index) = display_threads.iter().position(|id| id == &target)
        {
            let target_y = layout.rects[index].top();
            scroll_offset = target_y.clamp(0.0, max_scroll);
            scroll_override = true;
        }

        let rects = self.gliding_panes(ui, &display_threads, &layout, grid_area);

        let mut grid_ui = ui.new_child(egui::UiBuilder::new().max_rect(grid_area).id_salt("multi_chat_grid"));
        let bar_vis = if layout.scrollable {
            egui::scroll_area::ScrollBarVisibility::AlwaysVisible
        } else {
            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
        };
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("multi_chat_scroll", self.active_tab_key()))
            .auto_shrink(false)
            .scroll_bar_visibility(bar_vis);
        if scroll_override {
            scroll = scroll.vertical_scroll_offset(scroll_offset);
        }
        let output = scroll.show(&mut grid_ui, |ui| {
            let (canvas, _) = ui.allocate_exact_size(vec2(layout.width, layout.height), Sense::hover());
            if let Some(pos) = click_pos {
                for (index, thread_id) in display_threads.iter().enumerate() {
                    if rects[index].translate(canvas.min.to_vec2()).contains(pos) {
                        self.focused_pane = Some(thread_id.clone());
                        self.area = Area::Chat;
                        if keyboard_pane.as_deref() != Some(thread_id.as_str()) {
                            for box_id in &known_boxes {
                                ui.memory_mut(|memory| memory.surrender_focus(*box_id));
                            }
                            keyboard_pane = Some(thread_id.clone());
                            if self.main_id() == Some(thread_id.as_str()) {
                                self.composer.focus = true;
                            } else {
                                self.composer.focus = false;
                                request_box_for = Some(thread_id.clone());
                            }
                        }
                        break;
                    }
                }
            }
            let has_active_focus = !dragging
                && self.area == Area::Chat
                && !self.browser.has_keyboard()
                && !self.is_covered(ui.ctx())
                && ui.input(|input| input.focused)
                && !other_widget_focused;
            let active_pane = if has_active_focus { keyboard_pane.clone() } else { None };

            for (index, thread_id) in display_threads.iter().enumerate() {
                let pane_rect = rects[index].translate(canvas.min.to_vec2());
                if !ui.is_rect_visible(pane_rect) {
                    // Still keep nested panes alive for live updates when scrolled offscreen.
                    if self.main_id() != Some(thread_id.as_str())
                        && let Some(pane) = self.pane_apps.get_mut(thread_id)
                    {
                        pane.listen();
                        pane.take_commands();
                    }
                    continue;
                }
                let is_primary = self.main_id() == Some(thread_id.as_str());
                let is_active = active_pane.as_deref() == Some(thread_id.as_str());
                let focus_box = request_box_for.as_deref() == Some(thread_id.as_str());
                let closed_pane =
                    self.draw_grid_pane(ui, pane_rect, thread_id, is_primary, is_active, multi_project, focus_box);
                if closed_pane {
                    close_request = Some(thread_id.clone());
                }
            }
            self.pane_edges(ui, &layout.edges, canvas.min);
        });
        let offset = output.state.clamped_offset().y.clamp(0.0, max_scroll);
        ui.data_mut(|data| data.insert_temp(scroll_data_id, offset));

        if let Some(id) = close_request {
            self.close_thread_pane(&id);
        }
    }

    /// The edges between the panes: they are dragged, and a double click makes the panes at them the same size again.
    fn pane_edges(&mut self, ui: &Ui, edges: &[Edge], origin: Pos2) {
        let held = Id::unique("edge of a pane is held");
        let mut is_held = false;
        for edge in edges {
            let line = edge.line.translate(origin.to_vec2());
            let grip = if edge.upright {
                // The bar of a pane below another one is dragged itself.
                line.expand2(vec2(GRIP, 0.0))
            } else {
                line.expand2(vec2(0.0, GRIP))
            };
            let id = ui.scope_id().with(("edge of a pane", &edge.path, edge.at));
            let response = ui.interact(grip, id, Sense::click_and_drag());
            let near = crate::motion::lit(ui, &response, response.hovered() || response.dragged());
            if near > 0.0 {
                theme::fill(ui.painter(), line.expand(1.0), 1.0, tint(theme::primary(), near));
            }
            let (by, key) = (response.drag_delta(), self.active_tab_key());
            if response.double_clicked() || response.dragged() {
                if let Some(split) = self.stored.splits.get_mut(&key) {
                    if response.dragged() {
                        split.drag(edge, if edge.upright { by.x } else { by.y });
                    } else {
                        split.level(edge);
                    }
                }
                ui.ctx().request_repaint();
            }
            is_held |= response.dragged();
            let icon = if edge.upright { CursorIcon::ResizeHorizontal } else { CursorIcon::ResizeVertical };
            response.on_hover_and_drag_cursor(icon);
        }
        ui.data_mut(|data| data.insert_temp(held, is_held));
    }

    /// Where each shown pane is drawn this frame, relative to the top-left of the grid canvas. Panes glide from
    /// where they were to their slot, as VS Code and macOS move windows, instead of jumping there. A pane that
    /// comes in unfolds from the outer edge of its slot, and a thread that filled the single view a picture ago
    /// starts over the whole chat, whether a drag or a click in the list split it. A grid that only shows up,
    /// such as on another tab, does not move.
    fn gliding_panes(&self, ui: &Ui, shown: &[String], layout: &Layout, grid_area: Rect) -> Vec<Rect> {
        let ctx = ui.ctx();
        let tab = self.active_tab_key();
        let pass = ctx.cumulative_pass_nr();
        let settle_id = Id::unique(("multi panes settle", &tab));
        let last_grid = ui
            .data(|data| data.get_temp::<(u64, Vec<String>, bool)>(settle_id))
            .filter(|(drawn, _, _)| drawn + 1 >= pass)
            .map(|(_, ids, _)| ids);
        let single = ui
            .data(|data| data.get_temp::<(u64, Option<String>)>(Id::unique(("multi single view", &tab))))
            .filter(|(drawn, _)| drawn + 1 >= pass)
            .and_then(|(_, id)| id);
        let whole = Rect::from_min_size(Pos2::ZERO, grid_area.size());
        // An edge stays under the mouse that drags it.
        let held = ui.data(|data| data.get_temp::<bool>(Id::unique("edge of a pane is held"))).unwrap_or(false);
        let mut moving = false;
        let rects = shown
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let goal = layout.rects[index];
                let first = match (&last_grid, &single) {
                    (Some(ids), _) if ids.contains(id) => goal,
                    (Some(_), _) => entering(goal, layout.width, layout.height),
                    (None, Some(open)) if open == id => whole,
                    (None, Some(_)) => entering(goal, layout.width, layout.height),
                    (None, None) => goal,
                };
                let mut side = |part: usize, first: f32, goal: f32| {
                    let key = Id::unique(("multi pane glides", &tab, id.as_str(), part));
                    let value = crate::motion::ahead_from(ctx, key, first, goal, crate::motion::PANES, held);
                    moving |= (value - goal).abs() > 0.5;
                    value.round()
                };
                let min = pos2(side(0, first.left(), goal.left()), side(1, first.top(), goal.top()));
                let max = pos2(side(2, first.right(), goal.right()), side(3, first.bottom(), goal.bottom()));
                Rect::from_min_max(min, max.max(min))
            })
            .collect();
        ui.data_mut(|data| data.insert_temp(settle_id, (pass, shown.to_vec(), moving)));
        rects
    }

    /// Remembers that the single thread view showed `open` in this picture, so a split that comes next glides
    /// out of it.
    pub fn note_single_view(&self, ui: &Ui) {
        let id = Id::unique(("multi single view", self.active_tab_key()));
        let pass = ui.ctx().cumulative_pass_nr();
        ui.data_mut(|data| data.insert_temp(id, (pass, self.open.clone())));
    }

    /// True while the grid still moves, and in the picture after it lost a pane, so its last pane can glide back
    /// over the whole chat before the single thread view takes over.
    pub fn panes_settling(&self, ui: &Ui) -> bool {
        let id = Id::unique(("multi panes settle", self.active_tab_key()));
        let count = self.main_threads().len();
        let pass = ui.ctx().cumulative_pass_nr();
        count > 0
            && ui
                .data(|data| data.get_temp::<(u64, Vec<String>, bool)>(id))
                .is_some_and(|(drawn, shown, moving)| drawn + 1 >= pass && (moving || shown.len() > count))
    }

    /// Draws one pane inside the multi-thread grid. Returns whether the close button was clicked.
    #[allow(clippy::too_many_arguments)]
    fn draw_grid_pane(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        thread_id: &str,
        is_primary: bool,
        is_active: bool,
        multi_project: bool,
        focus_box: bool,
    ) -> bool {
        let painter = ui.painter().clone();
        let thread = self.shell.threads.get(thread_id).cloned();
        let project_id =
            thread.as_ref().map(|t| t.project_id.clone()).or_else(|| self.project_id()).unwrap_or_default();
        let title = thread
            .as_ref()
            .map(|t| t.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "New agent".to_owned());
        let is_running = thread.as_ref().is_some_and(|t| t.group() == Group::Working);
        let accent = self.project_accent_color(&project_id);

        crate::scene::page(&painter, rect);

        let (head, body) = rect.split_top_bottom_at_y(rect.top() + PANE_HEADER);
        let shades = if self.is_laptop(&project_id) { Shades::gray() } else { Shades::of(accent) };
        theme::fill(&painter, head, 0.0, shades.band);
        theme::rule(&painter, head.left(), head.right(), head.bottom() - 1.0, shades.band_line);

        // Header contents: project icon, running dot, title, side-chat toggle button, close button.
        let top_y = head.center().y;
        let mut x = head.left() + 10.0;
        self.project_icon(ui, square(x, top_y - 7.0, 14.0), &project_id);
        x += 20.0;
        if is_running {
            painter.circle_filled(pos2(x + 3.0, top_y), 3.5, theme::info());
            x += 12.0;
        }
        let close_rect = square(head.right() - 28.0, top_y - 11.0, 22.0);
        let side_rect = square(head.right() - 54.0, top_y - 11.0, 22.0);
        let title_width = (side_rect.left() - x - 8.0).max(20.0);
        if multi_project {
            let proj_name = self.project_name(&project_id);
            let proj_w = xs(theme::muted()).weight(500.0).within(
                &painter,
                pos2(x, top_y - 7.0),
                &proj_name,
                (title_width * 0.35).min(110.0),
            );
            x += proj_w + 6.0;
            x += xs(theme::muted()).at(&painter, pos2(x, top_y - 7.0), "/") + 6.0;
        }
        let rem = (side_rect.left() - x - 6.0).max(20.0);
        sm(theme::text()).weight(500.0).within(&painter, pos2(x, top_y - 8.0), &title, rem);

        let toggle_side = icon_control(
            ui,
            side_rect,
            &format!("Toggle side chat for {title}"),
            icons::MESSAGES_SQUARE,
            13.0,
            theme::muted(),
        )
        .hint("Side chat")
        .clicked();

        let closed = icon_control(ui, close_rect, &format!("Close pane {title}"), icons::X, 13.0, theme::muted())
            .hint("Remove from main chat")
            .clicked();

        // Dragging a pane's header rearranges or swaps it anywhere in the grid.
        let drag_rect = head.with_max_x((side_rect.left() - 4.0).max(head.left()));
        let head_resp =
            ui.interact(drag_rect, ui.scope_id().with(("pane_head_drag", thread_id)), Sense::click_and_drag());
        if head_resp.hovered() && self.thread_drag.is_none() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        if head_resp.drag_started_by(egui::PointerButton::Primary) && self.thread_drag.is_none() {
            self.thread_drag = Some(ThreadDrag {
                thread_id: thread_id.to_owned(),
                title: title.clone(),
                project_id: project_id.clone(),
            });
        }

        // Body: draw either the primary chat or a nested pane App, plus its confined side chat popup.
        let body = body.shrink2(vec2(1.0, 1.0));
        if is_primary {
            self.composer_ring = is_active.then_some(accent);
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt(("pane_primary", thread_id)));
            inside.set_clip_rect(body.intersect(ui.clip_rect()));
            let box_top = body.bottom() - self.room;
            if self.open.is_none() && !self.is_launching() {
                self.timeline.paint_old(&inside, body, true);
            } else {
                self.timeline(&mut inside, body.with_max_y(box_top), self.room);
                self.run_clicked();
            }
            self.room = self.composer(&mut inside, body);
            cover_below_box(&inside, body, self.composer.place);
            self.broken_bar(&mut inside, body);
            self.agent_note(&mut inside, body);
            if toggle_side && self.open.is_some() {
                self.toggle_side();
            }
            self.floating_chat(&mut inside, body, body);
            self.composer_ring = None;
        } else {
            let mut pane = self.take_pane(ui, thread_id);
            if focus_box {
                pane.composer.focus = true;
            }
            pane.composer_ring = is_active.then_some(accent);
            if toggle_side {
                pane.toggle_side();
            }
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt(("pane", thread_id)));
            inside.set_clip_rect(body.intersect(ui.clip_rect()));
            pane.pane_chat(&mut inside, body);
            pane.composer_ring = None;
            self.pane_apps.insert(thread_id.to_owned(), pane);
        }

        theme::outline(&painter, rect, 0.0, theme::border());
        closed
    }

    /// Draws one nested main-chat pane (timeline, composer, turn map, and its own confined side chat popup).
    pub fn pane_chat(&mut self, ui: &mut Ui, area: Rect) {
        self.listen();
        self.keep_time();
        if ui.input(|input| input.focused) || self.browser.active {
            self.visit();
        }
        self.pictures.take_loaded(ui.ctx());
        self.take_files(ui);
        self.take_commands();
        self.drawn_side = None;
        self.settle_sides();
        ui.set_clip_rect(area);
        if !matches!(self.page, Page::Main) {
            return;
        }
        self.timeline(ui, area.with_max_y(area.bottom() - self.room), self.room);
        self.run_clicked();
        self.room = self.composer(ui, area);
        cover_below_box(ui, area, self.composer.place);
        self.broken_bar(ui, area);
        self.floating_chat(ui, area, area);
        self.show_notice(ui, area);
        self.enlarged_picture(ui);
        self.ask_question(ui);
        self.rewind_window(ui);
        let kept: Vec<String> = self.sides.keys().filter(|id| self.keeps_side(id)).cloned().collect();
        self.put_sides_away(|id| kept.iter().any(|kept| kept == id));
    }

    /// Where a dragged thread goes when it is let go at `mouse` inside `chat`, which scrolled so far.
    fn compute_drop_target(&self, drag_id: &str, chat: Rect, mouse: Pos2, scrolled: f32) -> DropTarget {
        let whole = |label| DropTarget { at: None, side: Side::Here, label, place: chat };
        let Some(split) = self.split() else { return whole("Open here") };
        let layout = Layout::of(&split, chat);
        let half = |rect: Rect, side: Side| match side {
            Side::Left => rect.with_max_x(rect.center().x),
            Side::Right => rect.with_min_x(rect.center().x),
            Side::Above => rect.with_max_y(rect.center().y),
            Side::Below => rect.with_min_y(rect.center().y),
            Side::Here => rect,
        };
        let moves = split.holds(drag_id);
        let words = |side: Side| match side {
            _ if !moves => side.words(),
            Side::Left => "Move to the left",
            Side::Right => "Move to the right",
            Side::Above => "Move above",
            Side::Below => "Move below",
            Side::Here => "Swap places",
        };
        if layout.chats.len() > 1 {
            let near = [
                (mouse.x - chat.left(), Side::Left),
                (chat.right() - mouse.x, Side::Right),
                (mouse.y - chat.top(), Side::Above),
                (chat.bottom() - mouse.y, Side::Below),
            ];
            let near = near.into_iter().filter(|(far, _)| *far < OUTER).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, side)) = near
                && split.with(drag_id, None, side).is_some()
            {
                return DropTarget { at: None, side, label: words(side), place: half(chat, side) };
            }
        }
        let origin = chat.min.to_vec2() - vec2(0.0, scrolled);
        let over = |rect: &Rect| rect.translate(origin).contains(mouse);
        let Some(index) = layout.rects.iter().position(over) else { return whole("Open here") };
        let (at, rect) = (layout.chats[index].clone(), layout.rects[index].translate(origin).intersect(chat));
        if at == drag_id {
            return DropTarget { at: Some(at), side: Side::Here, label: "Keep here", place: rect };
        }
        let side = side_at(rect, mouse);
        let side = if split.with(drag_id, Some(&at), side).is_some() { side } else { Side::Here };
        DropTarget { at: Some(at), side, label: words(side), place: half(rect, side) }
    }

    /// Paints the floating drag ghost chip following the cursor while a thread drag is active.
    pub fn draw_thread_drag(&mut self, ui: &mut Ui) {
        let Some(drag) = self.thread_drag.clone() else { return };
        let (down, mouse) = ui.input(|input| (input.pointer.primary_down(), input.pointer.latest_pos()));
        if !down {
            self.thread_drag = None;
            return;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let Some(mouse) = mouse else { return };

        let layer = LayerId::new(Order::Tooltip, Id::unique("thread drag ghost"));
        let painter = ui.ctx().layer_painter(layer);
        let title = sm(theme::text()).weight(500.0).lay(&painter, &drag.title, 220.0);
        let size = vec2(title.size().x + 42.0, 32.0);
        let screen = ui.ctx().content_rect();
        // Near the right or bottom edge the chip goes to the other side of the mouse, so it is never cut off.
        let x = if mouse.x + 14.0 + size.x > screen.right() - 4.0 { mouse.x - 14.0 - size.x } else { mouse.x + 14.0 };
        let y = if mouse.y + 10.0 + size.y > screen.bottom() - 4.0 { mouse.y - 10.0 - size.y } else { mouse.y + 10.0 };
        let chip = Rect::from_min_size(pos2(x, y), size);
        theme::float(&painter, chip, 8.0);
        let child = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(chip));
        self.project_icon(&child, square(chip.left() + 10.0, chip.center().y - 7.0, 14.0), &drag.project_id);
        painter.galley(pos2(chip.left() + 30.0, chip.center().y - title.size().y / 2.0), title, theme::text());
    }

    /// Cancels an active thread drag on Escape.
    pub fn cancel_thread_drag(&mut self) -> bool {
        self.thread_drag.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use serde_json::json;

    /// A window with threads of these names, the first of them open.
    fn with_threads(names: &[&str]) -> (App, crate::app::fake::Wire) {
        let (mut app, wire) = fake::window();
        theme::install(&app.ctx);
        for id in names {
            let thread = json!({ "id": id, "projectId": "p1", "title": id, "createdAt": "2026-12-29T00:00:00Z" });
            app.shell.threads.insert((*id).into(), serde_json::from_value(thread).unwrap());
        }
        app.shell.loaded = true;
        app.show_thread(names[0]);
        (app, wire)
    }

    #[test]
    fn panes_that_do_not_fit_stand_below_each_other_and_scroll() {
        let ids = ["a", "b", "c"].map(str::to_owned);
        let split = Split::of(&ids).unwrap();
        let wide = Layout::of(&split, Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0)));
        assert!(!wide.scrollable && wide.edges.len() == 2);
        assert_eq!(wide.rects[1].size(), vec2(400.0, 800.0));
        let narrow = Layout::of(&split, Rect::from_min_size(Pos2::ZERO, vec2(700.0, 800.0)));
        assert!(narrow.scrollable && narrow.edges.is_empty());
        assert_eq!((narrow.rects[2].left(), narrow.rects[2].top()), (0.0, 1600.0));
        assert_eq!(narrow.rects[0].width(), 700.0 - BAR_GUTTER, "the scroll bar lies over no button");
        let low = Layout::of(&Split::stacked(&ids), Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 500.0)));
        assert!(low.scrollable && low.rects.iter().all(|rect| rect.height() >= LEAST_HEIGHT));
    }

    #[test]
    fn add_focus_select_and_close_panes_across_projects() {
        let (mut app, _wire) = fake::window();
        app.shell.projects = vec![
            serde_json::from_value(json!({ "id": "p1", "title": "Alpha", "workspaceRoot": "/a" })).unwrap(),
            serde_json::from_value(json!({ "id": "p2", "title": "Beta", "workspaceRoot": "/b" })).unwrap(),
        ];
        for (id, project, status) in
            [("t1", "p1", "idle"), ("t2", "p1", "running"), ("t3", "p2", "idle"), ("t4", "p2", "running")]
        {
            let run = if status == "running" { Some("r") } else { None };
            let thread = json!({
                "id": id, "projectId": project, "title": id, "createdAt": "2026-12-29T00:00:00Z",
                "status": status, "latestRunId": run, "activeRunId": run,
            });
            app.shell.threads.insert(id.into(), serde_json::from_value(thread).unwrap());
        }
        app.shell.loaded = true;
        app.show_thread("t1");
        assert!(!app.is_multi_chat());
        assert!(!app.has_multi_project_chat());

        // Add another thread from same project: multi-chat, still single project.
        app.add_thread_pane("t2");
        assert!(app.is_multi_chat());
        assert!(!app.has_multi_project_chat());
        assert_eq!(app.main_threads(), vec!["t1", "t2"]);
        assert_eq!(app.focused_thread(), Some("t2"));
        assert!(app.tab_has_running_thread("p1", None));
        assert!(!app.tab_has_running_thread("p2", None));

        // Add a thread from another project: now multi-project!
        app.add_thread_pane("t3");
        assert!(app.has_multi_project_chat());
        assert_eq!(app.main_threads(), vec!["t1", "t2", "t3"]);
        assert_eq!(app.focused_thread(), Some("t3"));

        // Clicking an already-open thread focuses it without duplicating.
        app.select_thread_in_multi("t1");
        assert_eq!(app.main_threads(), vec!["t1", "t2", "t3"]);
        assert_eq!(app.focused_thread(), Some("t1"));

        // Clicking an unopened thread replaces the currently focused pane (t1 -> t4).
        app.select_thread_in_multi("t4");
        assert_eq!(app.main_threads(), vec!["t4", "t2", "t3"]);
        assert_eq!(app.focused_thread(), Some("t4"));
        assert!(app.tab_has_running_thread("p2", None));

        // Closing the primary pane (t4) promotes t2 to primary.
        app.close_thread_pane("t4");
        assert_eq!(app.open.as_deref(), Some("t2"));
        assert_eq!(app.main_threads(), vec!["t2", "t3"]);

        // Closing t3 leaves only t2 (single project, single chat).
        app.close_thread_pane("t3");
        assert!(!app.is_multi_chat());
        assert!(!app.has_multi_project_chat());
        assert_eq!(app.main_threads(), vec!["t2"]);
    }

    #[test]
    fn a_thread_goes_where_the_window_showed_it() {
        let (mut app, _wire) = with_threads(&["t1", "t2", "t3", "t4"]);
        let chat = Rect::from_min_size(pos2(260.0, 46.0), vec2(1200.0, 800.0));
        let drop = |app: &mut App, id: &str, x: f32, y: f32| {
            let mouse = pos2(x, y);
            let target = app.compute_drop_target(id, chat, mouse, 0.0);
            assert!(target.place.contains(mouse), "{target:?}");
            app.split_thread(id, target.at.as_deref(), target.side);
            app.settle_panes();
            target.label
        };
        assert_eq!(drop(&mut app, "t2", 1300.0, 440.0), "Open on the right");
        assert_eq!(app.split().unwrap().chats(), ["t1", "t2"]);
        assert_eq!(app.open.as_deref(), Some("t1"), "the first one stays what it is");
        // Below the right one, so that the left one keeps its height.
        assert_eq!(drop(&mut app, "t3", 1160.0, 780.0), "Open below");
        let split = app.split().unwrap();
        assert_eq!((split.chats(), split.columns(), split.rows()), (vec!["t1".into(), "t2".into(), "t3".into()], 2, 2));
        // At the lower edge of the window it goes below all of them.
        assert_eq!(drop(&mut app, "t4", 600.0, 840.0), "Open below");
        assert_eq!(app.split().unwrap().places(chat).0[3].width(), chat.width());
        // One of them on another one: they swap.
        assert_eq!(drop(&mut app, "t4", 560.0, 300.0), "Swap places");
        assert_eq!(app.split().unwrap().chats(), ["t4", "t2", "t3", "t1"]);
        app.close_thread_pane("t1");
        app.settle_panes();
        assert_eq!(app.split().unwrap().chats(), ["t4", "t2", "t3"]);
        // The places are kept with the tab.
        let kept = app.stored.splits.get(&app.active_tab_key()).cloned();
        assert_eq!(kept, app.split());
    }

    #[test]
    fn without_room_for_one_more_it_opens_in_place() {
        let (mut app, _wire) = with_threads(&["t1", "t2", "t3", "t4"]);
        app.add_thread_pane("t2");
        app.add_thread_pane("t3");
        let chat = Rect::from_min_size(pos2(260.0, 46.0), vec2(1200.0, 800.0));
        let target = app.compute_drop_target("t4", chat, pos2(700.0, 440.0), 0.0);
        assert_eq!((target.at.as_deref(), target.side, target.label), (Some("t2"), Side::Here, "Open here"));
        app.split_thread("t4", Some("t2"), Side::Left);
        assert_eq!(app.split().unwrap().chats(), ["t1", "t4", "t3"]);
    }

    #[test]
    fn multi_pane_focus_and_sidebar_click_work_across_all_panes() {
        let (mut app, _wire) = fake::window();
        theme::install(&app.ctx);
        for id in ["t1", "t2", "t3"] {
            let thread = json!({ "id": id, "projectId": "p1", "title": id, "createdAt": "2026-12-29T00:00:00Z" });
            app.shell.threads.insert(id.into(), serde_json::from_value(thread).unwrap());
        }
        app.shell.loaded = true;
        app.show_thread("t1");
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));
        let draw = |app: &mut App, time: f64, events: Vec<egui::Event>| {
            let mut input = egui::RawInput::default();
            (input.screen_rect, input.time, input.focused, input.events) = (Some(area), Some(time), true, events);
            app.ctx.clone().run_ui(input, |ui| app.window(ui)).textures_delta.clear();
            // Nested panes have no server in a test.
            app.pane_apps.values_mut().for_each(|pane| pane.page = Page::Main);
        };
        let press = |pos: Pos2, pressed: bool| {
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            egui::Event::PointerButton { pos, button, pressed, modifiers }
        };

        // Adding t2 gives keyboard focus to t2's composer box, not t1.
        draw(&mut app, 0.0, vec![]);
        app.add_thread_pane("t2");
        draw(&mut app, 0.1, vec![]);
        draw(&mut app, 0.2, vec![]);
        draw(&mut app, 0.25, vec![]);
        let t2_box = app.pane_apps.get("t2").unwrap().message_box();
        assert!(app.ctx.memory(|m| m.has_focus(t2_box)));
        assert!(app.is_any_message_box(&app.ctx, t2_box));
        assert_eq!(app.focused_thread(), Some("t2"));

        // Clicking outside chat surrenders box focus (no ring) while keeping focused_thread as t2
        // so selecting t3 from the sidebar replaces t2 instead of t1.
        let sidebar_pos = pos2(200.0, 700.0);
        draw(&mut app, 0.3, vec![egui::Event::PointerMoved(sidebar_pos), press(sidebar_pos, true)]);
        draw(&mut app, 0.4, vec![press(sidebar_pos, false)]);
        assert!(!app.ctx.memory(|m| m.has_focus(t2_box)));
        assert!(!app.ctx.memory(|m| m.has_focus(app.message_box())));
        assert_eq!(app.focused_thread(), Some("t2"));

        app.select_thread_in_multi("t3");
        assert_eq!(app.main_threads(), vec!["t1", "t3"]);
        draw(&mut app, 0.5, vec![]);
        draw(&mut app, 0.6, vec![]);
        draw(&mut app, 0.65, vec![]);
        let t3_box = app.pane_apps.get("t3").unwrap().message_box();
        assert!(app.ctx.memory(|m| m.has_focus(t3_box)));

        // Clicking inside pane t1 moves keyboard focus back to t1's composer box.
        let t1_pos = pos2(480.0, 200.0);
        draw(&mut app, 0.7, vec![egui::Event::PointerMoved(t1_pos), press(t1_pos, true)]);
        draw(&mut app, 0.8, vec![press(t1_pos, false)]);
        assert!(app.ctx.memory(|m| m.has_focus(app.message_box())));
        assert!(!app.ctx.memory(|m| m.has_focus(t3_box)));
    }

    #[test]
    fn a_drag_splits_when_it_is_let_go_and_keeps_drafts() {
        let (mut app, _wire) = fake::window();
        theme::install(&app.ctx);
        for id in ["t1", "t2"] {
            let thread = json!({ "id": id, "projectId": "p1", "title": id, "createdAt": "2026-12-29T00:00:00Z" });
            app.shell.threads.insert(id.into(), serde_json::from_value(thread).unwrap());
        }
        app.shell.loaded = true;
        app.show_thread("t1");
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));
        let draw = |app: &mut App, time: f64, events: Vec<egui::Event>| {
            let mut input = egui::RawInput::default();
            (input.screen_rect, input.time, input.focused, input.events) = (Some(area), Some(time), true, events);
            app.ctx.clone().run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        let pointer = |pos: Pos2, pressed: bool| {
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            egui::Event::PointerButton { pos, button, pressed, modifiers }
        };

        draw(&mut app, 0.0, vec![]);
        let bounds = |app: &App| app.composer.place.unwrap();
        let full = bounds(&app);
        let right_half = pos2(full.right() + 10.0, 400.0);
        let drag = ThreadDrag { thread_id: "t2".into(), title: "t2".into(), project_id: "p1".into() };
        app.thread_drag = Some(drag.clone());
        draw(&mut app, 0.01, vec![egui::Event::PointerMoved(right_half), pointer(right_half, true)]);
        draw(&mut app, 0.6, vec![]);
        assert_eq!(bounds(&app), full, "nothing moves before it is let go");
        assert!(app.cancel_thread_drag());
        draw(&mut app, 1.4, vec![pointer(right_half, false)]);
        assert_eq!(app.main_threads(), vec!["t1"]);

        app.thread_drag = Some(drag.clone());
        draw(&mut app, 2.04, vec![pointer(right_half, true)]);
        let outside = pos2(10.0, 400.0);
        draw(&mut app, 2.05, vec![egui::Event::PointerMoved(outside), pointer(outside, false)]);
        assert!(app.thread_drag.is_none());
        assert_eq!(app.main_threads(), vec!["t1"]);

        app.thread_drag = Some(drag);
        draw(&mut app, 2.1, vec![egui::Event::PointerMoved(right_half), pointer(right_half, true)]);
        assert_eq!(app.main_threads(), vec!["t1"]);
        assert!(app.thread_drag.is_some());

        // Releasing commits the split immediately and focuses t2.
        draw(&mut app, 2.2, vec![pointer(right_half, false)]);
        assert!(app.thread_drag.is_none());
        assert_eq!(app.main_threads(), vec!["t1", "t2"]);
        assert_eq!(app.focused_thread(), Some("t2"));

        // Closing t1 promotes t2 to primary without losing t2's unsent draft.
        app.pane_apps.get_mut("t2").unwrap().stored.set_draft("t2", "unsent reply".into());
        app.close_thread_pane("t1");
        assert_eq!(app.main_threads(), vec!["t2"]);
        assert_eq!(app.stored.draft("t2"), "unsent reply");
    }

    #[test]
    fn an_edge_between_two_panes_is_dragged() {
        let (mut app, _wire) = with_threads(&["t1", "t2"]);
        app.add_thread_pane("t2");
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 800.0));
        let draw = |app: &mut App, time: f64, events: Vec<egui::Event>| {
            let mut input = egui::RawInput::default();
            (input.screen_rect, input.time, input.focused, input.events) = (Some(area), Some(time), true, events);
            app.ctx.clone().run_ui(input, |ui| app.window(ui)).textures_delta.clear();
            app.pane_apps.values_mut().for_each(|pane| pane.page = Page::Main);
        };
        let button = |pos: Pos2, pressed: bool| {
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            egui::Event::PointerButton { pos, button, pressed, modifiers }
        };
        for step in 0..12 {
            draw(&mut app, f64::from(step) * 0.1, vec![]);
        }
        let first = app.composer.place.unwrap();
        let pane = app.pane_apps["t2"].composer.place.unwrap();
        let edge = pos2((first.right() + pane.left()) / 2.0, 300.0);
        draw(&mut app, 2.0, vec![egui::Event::PointerMoved(edge)]);
        draw(&mut app, 2.1, vec![button(edge, true)]);
        for step in 1..=5 {
            let mouse = edge + vec2(step as f32 * 20.0, 0.0);
            draw(&mut app, 2.1 + f64::from(step) * 0.05, vec![egui::Event::PointerMoved(mouse)]);
        }
        draw(&mut app, 2.5, vec![button(edge + vec2(100.0, 0.0), false)]);
        for step in 0..8 {
            draw(&mut app, 2.6 + f64::from(step) * 0.1, vec![]);
        }
        let wider = app.composer.place.unwrap().width() - first.width();
        assert!((90.0..=101.0).contains(&wider), "{wider}");
    }

    #[test]
    fn panes_glide_into_place_instead_of_jumping() {
        let (mut app, _wire) = fake::window();
        theme::install(&app.ctx);
        for id in ["t1", "t2"] {
            let thread = json!({ "id": id, "projectId": "p1", "title": id, "createdAt": "2026-12-29T00:00:00Z" });
            app.shell.threads.insert(id.into(), serde_json::from_value(thread).unwrap());
        }
        app.shell.loaded = true;
        app.show_thread("t1");
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));
        let draw = |app: &mut App, time: f64, events: Vec<egui::Event>| {
            let mut input = egui::RawInput::default();
            (input.screen_rect, input.time, input.focused, input.events) = (Some(area), Some(time), true, events);
            app.ctx.clone().run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        let pointer = |pos: Pos2, pressed: bool| {
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            egui::Event::PointerButton { pos, button, pressed, modifiers }
        };
        draw(&mut app, 0.0, vec![]);
        let width = |app: &App| app.composer.place.unwrap().width();
        let middle_of = |app: &App| app.composer.place.unwrap().center().x;
        let full = width(&app);
        let whole = middle_of(&app);
        let right = pos2(app.composer.place.unwrap().right() + 10.0, 400.0);
        app.thread_drag = Some(ThreadDrag { thread_id: "t2".into(), title: "t2".into(), project_id: "p1".into() });
        draw(&mut app, 1.0, vec![egui::Event::PointerMoved(right), pointer(right, true)]);
        assert_eq!(middle_of(&app), whole);
        draw(&mut app, 1.1, vec![pointer(right, false)]);
        assert_eq!(app.main_threads(), vec!["t1", "t2"]);
        let first = middle_of(&app);
        draw(&mut app, 1.2, vec![]);
        let middle = middle_of(&app);
        draw(&mut app, 1.7, vec![]);
        let (settled, left) = (width(&app), middle_of(&app));
        draw(&mut app, 1.8, vec![]);
        assert_eq!(width(&app), settled);
        assert!(settled < full * 0.8, "{full} -> {settled}");
        assert!(first > left && first < whole, "first frame {first} between {whole} and {left}");
        assert!(middle < first && middle > left, "{first} -> {middle} -> {left}");

        // Closing it lets t1 glide back over the whole chat before the single view takes over.
        app.close_thread_pane("t2");
        draw(&mut app, 2.0, vec![]);
        let growing = middle_of(&app);
        assert!(growing > left && growing < whole, "{left} -> {growing} -> {whole}");
        for step in 1..=20 {
            draw(&mut app, 2.0 + f64::from(step) * 0.05, vec![]);
        }
        assert_eq!(width(&app), full);
    }

    #[test]
    fn a_pane_added_from_the_list_glides_out_of_the_single_view() {
        let (mut app, _wire) = fake::window();
        theme::install(&app.ctx);
        for id in ["t1", "t2", "t3"] {
            let thread = json!({ "id": id, "projectId": "p1", "title": id, "createdAt": "2026-12-29T00:00:00Z" });
            app.shell.threads.insert(id.into(), serde_json::from_value(thread).unwrap());
        }
        app.shell.loaded = true;
        app.show_thread("t1");
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));
        let draw = |app: &mut App, time: f64| {
            let mut input = egui::RawInput::default();
            (input.screen_rect, input.time, input.focused) = (Some(area), Some(time), true);
            app.ctx.clone().run_ui(input, |ui| app.window(ui)).textures_delta.clear();
            app.pane_apps.values_mut().for_each(|pane| pane.page = Page::Main);
        };
        let width = |app: &App| app.composer.place.unwrap().width();
        let middle_of = |app: &App| app.composer.place.unwrap().center().x;
        draw(&mut app, 0.0);
        draw(&mut app, 0.1);
        let (full, whole) = (width(&app), middle_of(&app));
        app.add_thread_pane("t2");
        draw(&mut app, 1.0);
        let first = middle_of(&app);
        for step in 1..=12 {
            draw(&mut app, 1.0 + f64::from(step) * 0.05);
        }
        let (settled, left) = (width(&app), middle_of(&app));
        assert!(settled < full * 0.6, "{full} -> {settled}");
        assert!(first < whole && first > left, "first picture {first} between {whole} and {left}");

        // A third pane below the first one glides in too.
        let bottom = |app: &App| app.composer.place.unwrap().bottom();
        let tall = bottom(&app);
        app.split_thread("t3", Some("t1"), Side::Below);
        draw(&mut app, 2.0);
        let moving = bottom(&app);
        for step in 1..=12 {
            draw(&mut app, 2.0 + f64::from(step) * 0.05);
        }
        let short = bottom(&app);
        assert!(moving < tall && moving > short, "{tall} -> {moving} -> {short}");
    }

    /// Pictures of the split view, wide and narrow, and with a thread that is dragged over it:
    /// `SHOTS=folder cargo test split_shots -- --ignored`.
    #[test]
    #[ignore = "makes pictures to look at"]
    fn split_shots() {
        let (mut app, _wire) = fake::window();
        theme::install(&app.ctx);
        for place in 1..=4 {
            let id = format!("t{place}");
            let title = format!("Thread number {place} with a longer title");
            let thread = json!({ "id": id, "projectId": "p1", "title": title, "createdAt": "2026-12-29T00:00:00Z" });
            app.shell.threads.insert(id, serde_json::from_value(thread).unwrap());
        }
        app.shell.loaded = true;
        app.show_thread("t1");
        app.split_thread("t2", Some("t1"), Side::Right);
        app.split_thread("t3", Some("t2"), Side::Below);
        let words = "A reply with enough words in it to wrap over several lines of a narrow pane, so that the \
            pane has text to scroll through and the button that goes to the end shows up above the box.";
        let items: Vec<_> = (0..24)
            .map(|place| {
                let kind = if place % 2 == 0 { "user_message" } else { "assistant_message" };
                json!({ "id": format!("i{place}"), "runId": format!("r{}", place / 2), "ordinal": place, "type": kind,
                    "status": "completed", "text": format!("{place}. {words}") })
            })
            .collect();
        let runs: Vec<_> = (0..12)
            .map(|place| {
                json!({ "id": format!("r{place}"), "ordinal": place + 1, "status": "completed",
                    "startedAt": "2026-01-01T00:00:00.000Z", "completedAt": "2026-01-01T00:00:01.500Z" })
            })
            .collect();
        let projection =
            json!({ "thread": { "id": "t1", "projectId": "p1", "lineage": {} }, "runs": runs, "turnItems": items });
        let _ = app.conversation.apply(json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection }));
        app.conversation.loaded = true;
        let ctx = app.ctx.clone();
        let mut camera = crate::shots::Camera::default();
        for (size, name) in
            [(vec2(1800.0, 1100.0), "tall"), (vec2(1600.0, 900.0), "wide"), (vec2(900.0, 800.0), "narrow")]
        {
            let _ = camera.take(&ctx, size, 1.0, 8, |ui| app.window(ui));
            let over = app.composer.place.map_or(pos2(400.0, 200.0), |it| it.center() - vec2(0.0, 120.0));
            camera.events = vec![
                egui::Event::PointerMoved(over),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, 300.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                    source: egui::MouseWheelSource::Wheel,
                },
            ];
            let picture = camera.take(&ctx, size, 1.0, 10, |ui| app.window(ui));
            crate::shots::save(&picture, &format!("split-{name}"));
            let mouse = pos2(size.x * 0.42, size.y * 0.8);
            app.thread_drag =
                Some(ThreadDrag { thread_id: "t4".into(), title: "Thread number 4".into(), project_id: "p1".into() });
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            camera.events = vec![
                egui::Event::PointerMoved(mouse),
                egui::Event::PointerButton { pos: mouse, button, pressed: true, modifiers },
            ];
            let picture = camera.take(&ctx, size, 1.0, 10, |ui| app.window(ui));
            crate::shots::save(&picture, &format!("split-{name}-drag"));
            app.thread_drag = None;
            camera.events = vec![egui::Event::PointerButton { pos: mouse, button, pressed: false, modifiers }];
        }
    }
}
