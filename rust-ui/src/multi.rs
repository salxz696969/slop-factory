//! Multiple threads shown together in the main chat area as a responsive auto-grid.
//!
//! Up to three threads stand side by side per row (or 2×2 for four threads), wrapping into rows
//! below with vertical scrolling when many threads are open at once (such as nine). Threads can
//! be dragged from any project group in the sidebar into the main chat; each pane keeps its own
//! timeline, composer, and confined side-chat popup.

use crate::app::{App, Page};
use crate::bar::{Shades, icon_control, square};
use crate::log::Area;
use crate::model::Group;
use crate::theme::{self, MUTED, TEXT, icons, sm, tint, xs};
use eframe::egui::{self, Color32, CursorIcon, Id, LayerId, Order, Pos2, Rect, Sense, Ui, pos2, vec2};
use std::collections::HashSet;

/// Maximum number of chat panes placed side-by-side in one row.
pub const MAX_COLS: usize = 3;
/// Minimum width of a chat pane before reducing the number of columns.
pub const MIN_PANE_WIDTH: f32 = 340.0;
/// Minimum height of a chat pane when multiple rows are stacked (enabling vertical scroll).
pub const MIN_PANE_HEIGHT: f32 = 380.0;
/// Height of each pane's own header bar in multi-thread mode.
const PANE_HEADER: f32 = 40.0;
/// Height of the compact thread navigator strip shown when the multi-thread grid scrolls.
const MULTI_STRIP: f32 = 34.0;

/// Computed VS Code-style docking target while dragging a thread over the main chat.
#[derive(Clone, Copy, Debug, PartialEq)]
struct DropTarget {
    index: usize,
    replace: bool,
    label: &'static str,
}

/// A thread row being dragged from the left sidebar into the main chat area.
#[derive(Clone, Debug)]
pub struct ThreadDrag {
    pub thread_id: String,
    pub title: String,
    pub project_id: String,
}

/// Computed grid geometry for `count` panes inside `area`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridLayout {
    pub count: usize,
    pub cols: usize,
    pub rows: usize,
    pub width: f32,
    pub pane_height: f32,
    pub total_height: f32,
    pub scrollable: bool,
}

impl GridLayout {
    pub fn compute(count: usize, area: Rect) -> Self {
        let count = count.max(1);
        let width = area.width().max(1.0);
        let height = area.height().max(1.0);
        let max_fit_cols = (width / MIN_PANE_WIDTH).floor().max(1.0) as usize;
        let cols = if count == 4 && max_fit_cols >= 2 { 2 } else { count.min(MAX_COLS).min(max_fit_cols).max(1) };
        let rows = count.div_ceil(cols);
        let pane_height = if rows == 1 {
            height
        } else if cols == 1 {
            height.max(MIN_PANE_HEIGHT)
        } else {
            (height / rows as f32).max(MIN_PANE_HEIGHT)
        };
        let total_height = rows as f32 * pane_height;
        let scrollable = total_height > height + 0.5;
        GridLayout { count, cols, rows, width, pane_height, total_height, scrollable }
    }

    /// Rectangle of pane `index` relative to `origin` (the top-left of the grid canvas).
    pub fn pane_rect(&self, origin: Pos2, index: usize) -> Rect {
        let row = index / self.cols;
        let col = index % self.cols;
        let row_start = row * self.cols;
        let items_in_row = (self.count - row_start).min(self.cols).max(1);
        let pane_width = self.width / items_in_row as f32;
        let x = |column: usize| origin.x + column as f32 * pane_width;
        let y = |line: usize| origin.y + line as f32 * self.pane_height;
        Rect::from_min_max(pos2(x(col), y(row)), pos2(x(col + 1), y(row + 1)))
    }
}

/// Simulates inserting, reordering, or replacing `id` in `threads` and returns `(next_threads, landed_index)`.
fn simulate_drop(threads: &[String], id: &str, index: usize, replace: bool) -> (Vec<String>, usize) {
    let mut list = threads.to_vec();
    if list.is_empty() {
        return (vec![id.to_owned()], 0);
    }
    if replace && index < list.len() {
        if list[index] == id {
            return (list, index);
        }
        if let Some(existing) = list.iter().position(|it| it == id) {
            list.swap(existing, index);
        } else {
            list[index] = id.to_owned();
        }
        return (list, index);
    }
    let mut slot = index;
    if let Some(existing) = list.iter().position(|it| it == id) {
        list.remove(existing);
        if existing < slot {
            slot = slot.saturating_sub(1);
        }
    }
    let slot = slot.min(list.len());
    list.insert(slot, id.to_owned());
    (list, slot)
}

/// The grid for `count` panes inside `chat`, and the area it fills below the navigator strip when it scrolls.
///
/// A grid that scrolls leaves this much at its right for the scroll bar, which floats and would else lie over the
/// buttons of the right column.
const BAR_GUTTER: f32 = 8.0;

fn grid_in(count: usize, chat: Rect) -> (GridLayout, Rect) {
    let base = GridLayout::compute(count, chat);
    if !base.scrollable {
        return (base, chat);
    }
    let area = chat.with_min_y(chat.top() + MULTI_STRIP);
    let layout = GridLayout::compute(count, area.with_max_x(area.right() - BAR_GUTTER));
    (layout, area)
}

/// Words for slot `index` of `layout`, as the person sees it: "Open top right", "Open on the left".
fn slot_words(layout: &GridLayout, index: usize) -> &'static str {
    #[derive(Clone, Copy)]
    enum Place {
        None,
        Start,
        Middle,
        End,
    }
    let place = |at: usize, of: usize| match (of, at) {
        (0 | 1, _) => Place::None,
        (_, 0) => Place::Start,
        (of, at) if at + 1 >= of => Place::End,
        _ => Place::Middle,
    };
    let (row, col) = (index / layout.cols.max(1), index % layout.cols.max(1));
    let in_row = layout.count.saturating_sub(row * layout.cols).min(layout.cols);
    match (place(row, layout.rows), place(col, in_row)) {
        (Place::None, Place::None) => "Open in main chat",
        (Place::None, Place::Start) => "Open on the left",
        (Place::None, Place::End) => "Open on the right",
        (Place::Start, Place::None) => "Open at the top",
        (Place::End, Place::None) => "Open at the bottom",
        (Place::Start, Place::Start) => "Open top left",
        (Place::Start, Place::Middle) => "Open top middle",
        (Place::Start, Place::End) => "Open top right",
        (Place::End, Place::Start) => "Open bottom left",
        (Place::End, Place::Middle) => "Open bottom middle",
        (Place::End, Place::End) => "Open bottom right",
        (Place::Middle, Place::Start) => "Open middle left",
        (Place::Middle, Place::End) => "Open middle right",
        (Place::None | Place::Middle, Place::Middle) | (Place::Middle, Place::None) => "Open in the middle",
    }
}

/// Text scrolls on behind the message box, and a pane ends a little below the box: the pane's ground covers that
/// strip so no line of text shows under the box, above the next pane.
fn cover_below_box(ui: &Ui, body: Rect, frame: Option<Rect>) {
    let Some(frame) = frame.filter(|it| body.contains(it.center()) && it.bottom() < body.bottom()) else { return };
    let strip = Rect::from_min_max(pos2(body.left(), frame.bottom()), body.max);
    theme::fill(ui.painter(), strip, 0.0, theme::CANVAS);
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

    /// Ordered, deduplicated list of threads currently shown in the main chat area.
    pub fn main_threads(&self) -> Vec<String> {
        let mut list = Vec::new();
        if let Some(open) = &self.open {
            list.push(open.clone());
        }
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
        self.open.as_deref() == Some(id) || self.extra_threads.iter().any(|it| it == id)
    }

    /// The thread whose pane currently has focus in the main chat area.
    pub fn focused_thread(&self) -> Option<&str> {
        self.focused_pane.as_deref().filter(|id| self.is_thread_in_main(id)).or(self.open.as_deref())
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
            && self.open.as_deref() != Some(id)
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
            } else if self.open.as_deref() == Some(id.as_str())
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
            return theme::GRAY;
        }
        self.shell.project(project_id).map_or(theme::GRAY, |project| self.project_color(project))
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
                && (!self.shell.loaded || self.shell.threads.contains_key(&id))
            {
                self.extra_threads.push(id);
            }
        }
        self.focused_pane = self.open.clone();
    }

    /// Drops deleted or duplicate extra panes and promotes an extra pane if `self.open` became empty.
    pub fn settle_panes(&mut self) {
        if self.shell.loaded {
            let known = &self.shell.threads;
            self.extra_threads.retain(|id| known.contains_key(id));
        }
        if let Some(open) = self.open.as_deref() {
            self.extra_threads.retain(|id| id != open);
        } else if !self.extra_threads.is_empty() {
            let next = self.extra_threads.remove(0);
            self.show_thread(&next);
            self.sync_extra_threads_to_stored();
        }
        if let Some(focused) = &self.focused_pane
            && !self.is_thread_in_main(focused)
        {
            self.focused_pane = self.open.clone();
        }
    }

    /// Adds a thread as a new pane in the main chat area (or focuses it if already open).
    pub fn add_thread_pane(&mut self, id: &str) {
        let len = self.main_threads().len();
        self.insert_thread_pane(id, len, false);
    }

    fn copy_pane_draft_to_main(&mut self, id: &str) {
        if let Some(pane) = self.pane_apps.get_mut(id) {
            pane.note_unsent();
            self.stored.copy_unsent(&pane.stored, id);
        }
    }

    /// Inserts, reorders, or replaces a thread at `index` in the multi-thread grid and focuses it.
    pub fn insert_thread_pane(&mut self, id: &str, index: usize, replace: bool) {
        self.choosing = false;
        self.leave_list();
        let current = self.main_threads();
        let (mut list, _) = simulate_drop(&current, id, index, replace);
        let first = list.remove(0);
        if self.open.as_deref() != Some(first.as_str()) {
            self.copy_pane_draft_to_main(&first);
            self.show_thread(&first);
        }
        self.extra_threads = list;
        self.sync_extra_threads_to_stored();
        self.focus_thread_pane(id);
    }

    /// Closes one pane from the main chat area. If the primary pane is closed while extras remain,
    /// the first extra pane is promoted to primary.
    pub fn close_thread_pane(&mut self, id: &str) {
        if self.open.as_deref() == Some(id) {
            if !self.extra_threads.is_empty() {
                let next = self.extra_threads.remove(0);
                self.copy_pane_draft_to_main(&next);
                self.show_thread(&next);
                self.sync_extra_threads_to_stored();
                if self.focused_pane.as_deref() == Some(id) {
                    self.focus_thread_pane(&next);
                }
            }
            return;
        }
        self.extra_threads.retain(|it| it != id);
        self.sync_extra_threads_to_stored();
        if self.focused_pane.as_deref() == Some(id)
            && let Some(open) = self.open.clone()
        {
            self.focus_thread_pane(&open);
        }
    }

    /// Sidebar click handler while multiple threads are open: focuses the pane if already open,
    /// otherwise replaces the currently focused pane's thread with `id`.
    pub fn select_thread_in_multi(&mut self, id: &str) {
        if self.is_thread_in_main(id) {
            self.focus_thread_pane(id);
            return;
        }
        let target = self.focused_thread().map(str::to_owned);
        match target {
            Some(old) if self.open.as_deref() != Some(old.as_str()) => {
                if let Some(slot) = self.extra_threads.iter_mut().find(|it| **it == old) {
                    *slot = id.to_owned();
                    self.sync_extra_threads_to_stored();
                    self.focus_thread_pane(id);
                    return;
                }
                self.show_thread(id);
                self.sync_extra_threads_to_stored();
                self.focus_thread_pane(id);
            }
            _ => {
                self.show_thread(id);
                self.sync_extra_threads_to_stored();
                self.focus_thread_pane(id);
            }
        }
    }

    /// Moves focus to `id`'s pane and scrolls it into view in the grid.
    pub fn focus_thread_pane(&mut self, id: &str) {
        self.focused_pane = Some(id.to_owned());
        self.scroll_to_pane = Some(id.to_owned());
        self.focus_pane_box = Some(id.to_owned());
        self.area = Area::Chat;
        let is_primary = self.open.as_deref() == Some(id);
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

    /// Compact top strip shown when the multi-thread grid scrolls (e.g. many panes or narrow chat
    /// beside the browser/files viewer). Clicking a pill or arrow jumps directly to that thread.
    fn draw_multi_strip(
        &mut self,
        ui: &mut Ui,
        strip: Rect,
        threads: &[String],
        active_pane: Option<&str>,
    ) -> (Option<String>, Option<String>, f32) {
        let painter = ui.painter().clone();
        theme::fill(&painter, strip, 0.0, theme::SURFACE);
        theme::rule(&painter, strip.left(), strip.right(), strip.bottom() - 1.0, theme::BORDER);

        let mut jump_to: Option<String> = None;
        let mut close_req: Option<String> = None;
        let mut wheel_delta = 0.0;

        let current_idx = active_pane
            .and_then(|id| threads.iter().position(|t| t == id))
            .or_else(|| self.focused_pane.as_deref().and_then(|id| threads.iter().position(|t| t == id)))
            .unwrap_or(0);

        // Right-side controls: prev arrow, "i / n" counter, next arrow.
        let cy = strip.center().y;
        let next_rect = square(strip.right() - 28.0, cy - 11.0, 22.0);
        let counter_text = format!("{} / {}", current_idx + 1, threads.len());
        let counter_galley = xs(MUTED).weight(500.0).lay(&painter, &counter_text, 60.0);
        let counter_x = next_rect.left() - counter_galley.size().x - 8.0;
        painter.galley(pos2(counter_x, cy - counter_galley.size().y / 2.0), counter_galley, MUTED);
        let prev_rect = square(counter_x - 28.0, cy - 11.0, 22.0);

        if icon_control(ui, prev_rect, "Previous thread pane", icons::ARROW_LEFT, 13.0, MUTED)
            .on_hover_text("Previous thread")
            .clicked()
        {
            let prev = if current_idx == 0 { threads.len() - 1 } else { current_idx - 1 };
            jump_to = Some(threads[prev].clone());
        }
        if icon_control(ui, next_rect, "Next thread pane", icons::ARROW_RIGHT, 13.0, MUTED)
            .on_hover_text("Next thread")
            .clicked()
        {
            let next = (current_idx + 1) % threads.len();
            jump_to = Some(threads[next].clone());
        }

        // Scrollable pill row for every open thread in the grid.
        let pills_right = (prev_rect.left() - 6.0).max(strip.left() + 6.0);
        let pills_area =
            Rect::from_min_max(pos2(strip.left() + 6.0, strip.top() + 3.0), pos2(pills_right, strip.bottom() - 4.0));
        if ui.rect_contains_pointer(strip) {
            wheel_delta = ui.input(|input| input.smooth_scroll_delta().y);
        }
        let mut pills_ui = ui.new_child(egui::UiBuilder::new().max_rect(pills_area).id_salt("multi_strip_pills"));
        egui::ScrollArea::horizontal()
            .id_salt(("multi_strip_scroll", self.active_tab_key()))
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut pills_ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for thread_id in threads {
                        let thread = self.shell.threads.get(thread_id);
                        let project_id =
                            thread.map(|t| t.project_id.clone()).or_else(|| self.project_id()).unwrap_or_default();
                        let title = thread
                            .map(|t| t.title.clone())
                            .filter(|t| !t.is_empty())
                            .unwrap_or_else(|| "Thread".to_owned());
                        let accent = self.project_accent_color(&project_id);
                        let is_sel = active_pane == Some(thread_id.as_str())
                            || (active_pane.is_none() && self.focused_pane.as_deref() == Some(thread_id.as_str()));

                        let label_w = xs(TEXT).lay(ui.painter(), &title, 120.0).size().x.min(120.0);
                        let pill_w = label_w + 42.0;
                        let (pill, resp) = ui.allocate_exact_size(vec2(pill_w, pills_area.height()), Sense::click());
                        let hovered = resp.hovered();
                        let bg = if is_sel {
                            tint(accent, 0.22)
                        } else if hovered {
                            theme::HOVER
                        } else {
                            Color32::TRANSPARENT
                        };
                        if bg != Color32::TRANSPARENT {
                            theme::fill(ui.painter(), pill, 6.0, bg);
                        }
                        if is_sel {
                            theme::outline(ui.painter(), pill, 6.0, tint(accent, 0.70));
                        }
                        ui.painter().circle_filled(pos2(pill.left() + 10.0, pill.center().y), 3.5, accent);
                        let text_color = if is_sel { TEXT } else { tint(TEXT, 0.80) };
                        xs(text_color).weight(if is_sel { 600.0 } else { 500.0 }).within(
                            ui.painter(),
                            pos2(pill.left() + 18.0, pill.center().y - 6.5),
                            &title,
                            label_w + 2.0,
                        );
                        let x_rect = square(pill.right() - 18.0, pill.center().y - 8.0, 16.0);
                        let x_resp = ui.interact(x_rect, ui.scope_id().with(("strip_x", thread_id)), Sense::click());
                        if is_sel || hovered || x_resp.hovered() {
                            let x_col = if x_resp.hovered() { TEXT } else { MUTED };
                            icons::X.draw(ui.painter(), x_rect.center(), 10.0, x_col);
                        }
                        if x_resp.clicked() {
                            close_req = Some(thread_id.clone());
                        } else if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            jump_to = Some(thread_id.clone());
                        }
                    }
                });
            });

        (jump_to, close_req, wheel_delta)
    }

    /// Draws the multi-thread main chat grid inside `chat`, with vertical scrolling when rows overflow.
    /// Commits or cancels a finished thread drag before the chat area is laid out for this frame.
    pub fn finish_thread_drag(&mut self, ui: &Ui, chat: Rect) {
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
            self.insert_thread_pane(&drag.thread_id, target.index, target.replace);
        }
    }

    /// Returns the live drag target when actively dragging a thread over `chat`.
    fn live_drag_target(&self, ui: &Ui, chat: Rect) -> Option<(ThreadDrag, DropTarget)> {
        let drag = self.thread_drag.clone()?;
        if self.choosing || chat.width() <= 0.0 {
            return None;
        }
        let (down, mouse) = ui.input(|input| (input.pointer.primary_down(), input.pointer.latest_pos()));
        let mouse = mouse.filter(|pos| down && chat.contains(*pos))?;
        let scroll_offset = ui.data(|data| data.get_temp::<f32>(self.multi_scroll_id())).unwrap_or(0.0);
        let target = self.compute_drop_target(&drag.thread_id, chat, mouse, scroll_offset);
        Some((drag, target))
    }

    /// True when dragging a thread over `chat` should live-split the chat area into grid panes.
    pub fn has_live_split(&self, ui: &Ui, chat: Rect) -> bool {
        let Some((drag, target)) = self.live_drag_target(ui, chat) else { return false };
        let threads = self.main_threads();
        let (next_threads, _) = simulate_drop(&threads, &drag.thread_id, target.index, target.replace);
        next_threads.len() > 1 || threads.is_empty()
    }

    /// Draws the multi-thread main chat grid inside `chat`, with vertical scrolling when rows overflow
    /// and live split-pane reflow while dragging a thread over `chat`.
    pub fn draw_multi_chat(&mut self, ui: &mut Ui, chat: Rect) {
        let real_threads = self.main_threads();
        let live_drag = self.live_drag_target(ui, chat);
        let (display_threads, drop_slot) = if let Some((ref drag, target)) = live_drag {
            let (next, landed) = simulate_drop(&real_threads, &drag.thread_id, target.index, target.replace);
            let new_thread = !real_threads.contains(&drag.thread_id);
            (next, new_thread.then_some((landed, drag, target.label)))
        } else {
            (real_threads.clone(), None)
        };
        let multi_project = self.has_multi_project_chat();
        let (layout, grid_area) = grid_in(display_threads.len(), chat);
        let strip_rect = layout.scrollable.then(|| chat.with_max_y(grid_area.top()));
        let max_scroll = (layout.total_height - grid_area.height()).max(0.0);
        let scroll_data_id = self.multi_scroll_id();
        let mut scroll_offset =
            ui.data(|data| data.get_temp::<f32>(scroll_data_id)).unwrap_or(0.0).clamp(0.0, max_scroll);
        let mut scroll_override = live_drag.is_some();

        if let Some((landed, _, _)) = &drop_slot {
            let origin = pos2(grid_area.left(), grid_area.top() - scroll_offset);
            let slot_rect = layout.pane_rect(origin, *landed).intersect(grid_area);
            if slot_rect.width() <= 0.0 || slot_rect.height() <= 0.0 {
                scroll_offset = layout.pane_rect(Pos2::ZERO, *landed).top().clamp(0.0, max_scroll);
                scroll_override = true;
            }
        }

        let primary_id = self.message_box();
        let primary_has_keys = ui.memory(|memory| memory.has_focus(primary_id)) || self.side_has_keyboard(ui.ctx());
        let mut keyboard_pane = if primary_has_keys { self.open.clone() } else { None };
        let mut known_boxes = HashSet::new();
        known_boxes.insert(primary_id);
        for id in &real_threads {
            if self.open.as_deref() == Some(id.as_str()) {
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
            if self.open.as_deref() == Some(wanted.as_str()) {
                self.composer.focus = true;
            } else {
                self.composer.focus = false;
                request_box_for = Some(wanted);
            }
        } else if clicked_outside && live_drag.is_none() {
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
                .filter(|pos| live_drag.is_none() && input.pointer.primary_clicked() && grid_area.contains(*pos))
        });

        let mut close_request: Option<String> = None;

        // Draw top navigator strip when the grid overflows (many threads or narrow chat beside browser/files).
        if let Some(strip) = strip_rect {
            let preview_active = if live_drag.is_none()
                && self.area == Area::Chat
                && !self.browser.has_keyboard()
                && !self.is_covered(ui.ctx())
                && ui.input(|input| input.focused)
                && !other_widget_focused
            {
                keyboard_pane.clone()
            } else {
                None
            };
            let (jump_to, strip_close, strip_wheel) =
                self.draw_multi_strip(ui, strip, &real_threads, preview_active.as_deref());
            if let Some(id) = jump_to {
                self.focus_thread_pane(&id);
            }
            if let Some(id) = strip_close {
                close_request = Some(id);
            }
            if strip_wheel.abs() > 0.0 && max_scroll > 0.0 {
                scroll_offset = (scroll_offset - strip_wheel).clamp(0.0, max_scroll);
                scroll_override = true;
            }
        }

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
                let over_header = (0..display_threads.len()).any(|index| {
                    let r = layout.pane_rect(origin, index);
                    r.with_max_y(r.top() + PANE_HEADER).contains(pos)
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
            let target_y = layout.pane_rect(Pos2::ZERO, index).top();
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
            .id_salt(("multi_chat_scroll", self.active_tab_key(), live_drag.is_some()))
            .auto_shrink(false)
            .scroll_bar_visibility(bar_vis);
        if scroll_override {
            scroll = scroll.vertical_scroll_offset(scroll_offset);
        }
        let output = scroll.show(&mut grid_ui, |ui| {
            let (canvas, _) = ui.allocate_exact_size(vec2(layout.width, layout.total_height), Sense::hover());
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
                            if self.open.as_deref() == Some(thread_id.as_str()) {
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
            let has_active_focus = live_drag.is_none()
                && self.area == Area::Chat
                && !self.browser.has_keyboard()
                && !self.is_covered(ui.ctx())
                && ui.input(|input| input.focused)
                && !other_widget_focused;
            let active_pane = if has_active_focus { keyboard_pane.clone() } else { None };

            for (index, thread_id) in display_threads.iter().enumerate() {
                let pane_rect = rects[index].translate(canvas.min.to_vec2());
                if let Some((slot_idx, drag, label)) = drop_slot
                    && slot_idx == index
                {
                    if ui.is_rect_visible(pane_rect) {
                        self.draw_drop_slot(ui, pane_rect, drag, label);
                    }
                    continue;
                }
                if !ui.is_rect_visible(pane_rect) {
                    // Still keep nested panes alive for live updates when scrolled offscreen.
                    if self.open.as_deref() != Some(thread_id.as_str())
                        && let Some(pane) = self.pane_apps.get_mut(thread_id)
                    {
                        pane.listen();
                        pane.take_commands();
                    }
                    continue;
                }
                let is_primary = self.open.as_deref() == Some(thread_id.as_str());
                let is_active = active_pane.as_deref() == Some(thread_id.as_str());
                let focus_box = request_box_for.as_deref() == Some(thread_id.as_str());
                let closed_pane =
                    self.draw_grid_pane(ui, pane_rect, thread_id, is_primary, is_active, multi_project, focus_box);
                if closed_pane {
                    close_request = Some(thread_id.clone());
                }
            }
        });
        if live_drag.is_none() {
            let offset = output.state.clamped_offset().y.clamp(0.0, max_scroll);
            ui.data_mut(|data| data.insert_temp(scroll_data_id, offset));
        }

        if let Some(id) = close_request {
            self.close_thread_pane(&id);
        }
    }

    /// Where each shown pane is drawn this frame, relative to the top-left of the grid canvas. Panes glide from
    /// where they were to their slot, as VS Code and macOS move windows, instead of jumping there. A pane that
    /// comes in unfolds from the outer edge of its slot, and a thread that filled the single view a picture ago
    /// starts over the whole chat, whether a drag or a click in the list split it. A grid that only shows up,
    /// such as on another tab, does not move.
    fn gliding_panes(&self, ui: &Ui, shown: &[String], layout: &GridLayout, grid_area: Rect) -> Vec<Rect> {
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
        let whole = GridLayout::compute(1, grid_area).pane_rect(Pos2::ZERO, 0);
        let mut moving = false;
        let rects = shown
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let goal = layout.pane_rect(Pos2::ZERO, index);
                let first = match (&last_grid, &single) {
                    (Some(ids), _) if ids.contains(id) => goal,
                    (Some(_), _) => entering(goal, layout.width, layout.total_height),
                    (None, Some(open)) if open == id => whole,
                    (None, Some(_)) => entering(goal, layout.width, layout.total_height),
                    (None, None) => goal,
                };
                let mut side = |part: usize, first: f32, goal: f32| {
                    let key = Id::unique(("multi pane glides", &tab, id.as_str(), part));
                    let value = crate::motion::ahead_from(ctx, key, first, goal, crate::motion::PANES, false);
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

    fn draw_drop_slot(&mut self, ui: &Ui, rect: Rect, drag: &ThreadDrag, label: &str) {
        let painter = ui.painter().clone();
        theme::fill(&painter, rect, 0.0, theme::CANVAS);
        let inset = rect.shrink(6.0);
        theme::outline(&painter, rect, 0.0, theme::BORDER);
        let accent = self.project_accent_color(&drag.project_id);
        if inset.width() > 12.0 && inset.height() > 12.0 {
            theme::fill(&painter, inset, 8.0, tint(accent, 0.08));
            theme::outline(&painter, inset, 8.0, tint(accent, 0.45));
        }
        if inset.width() < 120.0 {
            return;
        }

        let max_text = (inset.width() - 56.0).max(40.0);
        let action = sm(TEXT).weight(600.0).lay(&painter, label, max_text);
        let title = xs(MUTED).weight(500.0).lay(&painter, &drag.title, max_text);
        let action_h = action.size().y;
        let card_w = (action.size().x.max(title.size().x) + 46.0).min((inset.width() - 16.0).max(80.0));
        let card_h = action_h + title.size().y + 22.0;
        let card = Rect::from_center_size(inset.center(), vec2(card_w, card_h));
        theme::float(&painter, card, 10.0);
        self.project_icon(ui, square(card.left() + 12.0, card.center().y - 8.0, 16.0), &drag.project_id);
        let text_x = card.left() + 36.0;
        painter.galley(pos2(text_x, card.top() + 9.0), action, TEXT);
        painter.galley(pos2(text_x, card.top() + 13.0 + action_h), title, MUTED);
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
        let title =
            thread.as_ref().map(|t| t.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Thread".to_owned());
        let is_running = thread.as_ref().is_some_and(|t| t.group() == Group::Working);
        let accent = self.project_accent_color(&project_id);

        theme::fill(&painter, rect, 0.0, theme::CANVAS);

        let (head, body) = rect.split_top_bottom_at_y(rect.top() + PANE_HEADER);
        let shades = if self.is_laptop(&project_id) { Shades::GRAY } else { Shades::of(accent) };
        theme::fill(&painter, head, 0.0, shades.band);
        theme::rule(&painter, head.left(), head.right(), head.bottom() - 1.0, shades.band_line);

        // Header contents: project icon, running dot, title, side-chat toggle button, close button.
        let top_y = head.center().y;
        let mut x = head.left() + 10.0;
        self.project_icon(ui, square(x, top_y - 7.0, 14.0), &project_id);
        x += 20.0;
        if is_running {
            painter.circle_filled(pos2(x + 3.0, top_y), 3.5, theme::INFO);
            x += 12.0;
        }
        let close_rect = square(head.right() - 28.0, top_y - 11.0, 22.0);
        let side_rect = square(head.right() - 54.0, top_y - 11.0, 22.0);
        let title_width = (side_rect.left() - x - 8.0).max(20.0);
        if multi_project {
            let proj_name = self.project_name(&project_id);
            let proj_w = xs(MUTED).weight(500.0).within(
                &painter,
                pos2(x, top_y - 7.0),
                &proj_name,
                (title_width * 0.35).min(110.0),
            );
            x += proj_w + 6.0;
            x += xs(MUTED).at(&painter, pos2(x, top_y - 7.0), "/") + 6.0;
        }
        let rem = (side_rect.left() - x - 6.0).max(20.0);
        sm(TEXT).weight(500.0).within(&painter, pos2(x, top_y - 8.0), &title, rem);

        let toggle_side =
            icon_control(ui, side_rect, &format!("Toggle side chat for {title}"), icons::MESSAGES_SQUARE, 13.0, MUTED)
                .on_hover_text("Side chat")
                .clicked();

        let closed = icon_control(ui, close_rect, &format!("Close pane {title}"), icons::X, 13.0, MUTED)
            .on_hover_text("Remove from main chat")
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
            self.timeline(&mut inside, body.with_max_y(box_top), self.room);
            self.run_clicked();
            self.room = self.composer(&mut inside, body);
            cover_below_box(&inside, body, self.composer.place);
            if crate::minimap::fits(body) {
                self.turn_map(&mut inside, body);
            }
            self.broken_bar(&mut inside, body);
            self.agent_note(&mut inside, body);
            if toggle_side {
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

        theme::outline(&painter, rect, 0.0, theme::BORDER);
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
        if crate::minimap::fits(area) {
            self.turn_map(ui, area);
        }
        self.broken_bar(ui, area);
        self.floating_chat(ui, area, area);
        self.show_notice(ui, area);
        self.enlarged_picture(ui);
        self.ask_question(ui);
        self.rewind_window(ui);
        let kept: Vec<String> = self.sides.keys().filter(|id| self.keeps_side(id)).cloned().collect();
        self.put_sides_away(|id| kept.iter().any(|kept| kept == id));
    }

    /// Computes where a dragged thread goes when let go at `mouse` inside `chat`, always from the stable
    /// pre-drag layout so live-splitting never oscillates.
    ///
    /// A pane that is already shown swaps with the pane under the mouse. The middle of a pane replaces it.
    /// Anywhere else a new pane lands in the slot under the mouse of the grid it makes, so it lands where it
    /// was aimed: top right stays top right however the panes reflow around it.
    fn compute_drop_target(&self, drag_id: &str, chat: Rect, mouse: Pos2, scroll_offset: f32) -> DropTarget {
        let threads = self.main_threads();
        if threads.is_empty() {
            return DropTarget { index: 0, replace: false, label: "Open in main chat" };
        }
        let count = threads.len();
        let (old, old_area) = grid_in(count, chat);
        let old_origin = pos2(old_area.left(), old_area.top() - scroll_offset);
        let hovered = (0..count).find(|index| old.pane_rect(old_origin, *index).intersect(old_area).contains(mouse));

        if let Some(from) = threads.iter().position(|it| it == drag_id) {
            let index = hovered.unwrap_or(from);
            let label = if index == from { "Keep here" } else { "Move here" };
            return DropTarget { index, replace: true, label };
        }
        if count >= 2
            && let Some(index) = hovered
        {
            let rect = old.pane_rect(old_origin, index);
            let rel_x = (mouse.x - rect.left()) / rect.width().max(1.0);
            let rel_y = (mouse.y - rect.top()) / rect.height().max(1.0);
            if (0.3..=0.7).contains(&rel_x) && (0.3..=0.7).contains(&rel_y) {
                return DropTarget { index, replace: true, label: "Replace pane" };
            }
        }

        // The same point as a part of the canvas, so the new grid's own height and scrolling don't matter.
        let part = vec2(
            ((mouse.x - old_area.left()) / old_area.width().max(1.0)).clamp(0.0, 0.999),
            ((mouse.y - old_origin.y) / old.total_height.max(1.0)).clamp(0.0, 0.999),
        );
        let (new, _) = grid_in(count + 1, chat);
        let unit = |layout: &GridLayout, index: usize| {
            let rect = layout.pane_rect(Pos2::ZERO, index);
            let (width, height) = (layout.width.max(1.0), layout.total_height.max(1.0));
            Rect::from_min_max(
                pos2(rect.left() / width, rect.top() / height),
                pos2(rect.right() / width, rect.bottom() / height),
            )
        };
        let index = (0..=count).find(|index| unit(&new, *index).contains(part.to_pos2())).unwrap_or_else(|| {
            (0..=count)
                .min_by(|a, b| {
                    let far = |index: usize| unit(&new, index).center().distance_sq(part.to_pos2());
                    far(*a).total_cmp(&far(*b))
                })
                .unwrap_or(count)
        });

        let label = slot_words(&new, index);
        DropTarget { index, replace: false, label }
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
        let title = sm(TEXT).weight(500.0).lay(&painter, &drag.title, 220.0);
        let size = vec2(title.size().x + 42.0, 32.0);
        let screen = ui.ctx().content_rect();
        // Near the right or bottom edge the chip goes to the other side of the mouse, so it is never cut off.
        let x = if mouse.x + 14.0 + size.x > screen.right() - 4.0 { mouse.x - 14.0 - size.x } else { mouse.x + 14.0 };
        let y = if mouse.y + 10.0 + size.y > screen.bottom() - 4.0 { mouse.y - 10.0 - size.y } else { mouse.y + 10.0 };
        let chip = Rect::from_min_size(pos2(x, y), size);
        theme::float(&painter, chip, 8.0);
        let child = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(chip));
        self.project_icon(&child, square(chip.left() + 10.0, chip.center().y - 7.0, 14.0), &drag.project_id);
        painter.galley(pos2(chip.left() + 30.0, chip.center().y - title.size().y / 2.0), title, TEXT);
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

    #[test]
    fn grid_layout_places_side_by_side_then_wraps_and_scrolls_for_nine() {
        let wide = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));

        // 1 pane: full size, no scroll.
        let one = GridLayout::compute(1, wide);
        assert_eq!((one.cols, one.rows, one.scrollable), (1, 1, false));
        assert_eq!(one.pane_rect(Pos2::ZERO, 0).size(), wide.size());

        // 2 panes: 2 columns side-by-side, full height.
        let two = GridLayout::compute(2, wide);
        assert_eq!((two.cols, two.rows, two.scrollable), (2, 1, false));
        let r0 = two.pane_rect(Pos2::ZERO, 0);
        let r1 = two.pane_rect(Pos2::ZERO, 1);
        assert_eq!(r1.left(), r0.right());
        assert_eq!(r0.height(), wide.height());

        // 3 panes: 3 columns side-by-side.
        let three = GridLayout::compute(3, wide);
        assert_eq!((three.cols, three.rows, three.scrollable), (3, 1, false));

        // 4 panes: clean 2x2 grid.
        let four = GridLayout::compute(4, wide);
        assert_eq!((four.cols, four.rows, four.scrollable), (2, 2, false));
        assert_eq!(four.pane_rect(wide.min, 0).max, four.pane_rect(wide.min, 3).min);
        assert_eq!(four.pane_rect(wide.min, 3).max, wide.max);

        // 9 panes need vertical scrolling at this height.
        let nine = GridLayout::compute(9, wide);
        assert_eq!((nine.cols, nine.rows, nine.scrollable), (3, 3, true));
        assert!(nine.total_height > wide.height());
        assert!(nine.pane_height >= MIN_PANE_HEIGHT);

        // Narrow area reduces columns so panes stay readable.
        let narrow = Rect::from_min_size(Pos2::ZERO, vec2(500.0, 800.0));
        let narrow_three = GridLayout::compute(3, narrow);
        assert_eq!((narrow_three.cols, narrow_three.rows, narrow_three.scrollable), (1, 3, true));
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
    fn live_split_and_drop_match_exact_grid_slots() {
        let (mut app, _wire) = fake::window();
        for id in ["t1", "t2", "t3", "t4"] {
            let thread = json!({ "id": id, "projectId": "p1", "title": id, "createdAt": "2026-12-29T00:00:00Z" });
            app.shell.threads.insert(id.into(), serde_json::from_value(thread).unwrap());
        }
        app.shell.loaded = true;
        app.show_thread("t1");
        let chat = Rect::from_min_size(pos2(260.0, 46.0), vec2(1200.0, 800.0));

        // 1 -> 2 panes: dragging t2 to left half splits live into [t2, t1].
        let target = app.compute_drop_target("t2", chat, pos2(400.0, 400.0), 0.0);
        let (preview, landed) = simulate_drop(&app.main_threads(), "t2", target.index, target.replace);
        app.insert_thread_pane("t2", target.index, target.replace);
        assert_eq!(app.main_threads(), preview);
        assert_eq!(app.main_threads()[landed], "t2");

        // 2 -> 3 panes: dragging t3 to left edge of pane 0 splits live into [t3, t2, t1].
        let target = app.compute_drop_target("t3", chat, pos2(300.0, 400.0), 0.0);
        let (preview, landed) = simulate_drop(&app.main_threads(), "t3", target.index, target.replace);
        app.insert_thread_pane("t3", target.index, target.replace);
        assert_eq!(app.main_threads(), preview);
        assert_eq!(app.main_threads()[landed], "t3");

        for (x, y, slot) in [(450.0, 60.0, 0), (1250.0, 60.0, 1), (450.0, 810.0, 2), (1250.0, 810.0, 3)] {
            let target = app.compute_drop_target("t4", chat, pos2(x, y), 0.0);
            assert_eq!((target.index, target.replace), (slot, false));
        }

        // 3 -> 4 panes: dragging t4 to bottom-left splits into 2x2 with t4 in bottom-left (slot 2).
        let target = app.compute_drop_target("t4", chat, pos2(450.0, 810.0), 0.0);
        assert_eq!((target.index, target.replace, target.label), (2, false, "Open bottom left"));
        let (preview, landed) = simulate_drop(&app.main_threads(), "t4", target.index, target.replace);
        app.insert_thread_pane("t4", target.index, target.replace);
        assert_eq!(app.main_threads(), preview);
        assert_eq!(landed, 2);

        // Rearranging existing pane t3 onto pane 3 moves t3 directly into slot 3.
        let target = app.compute_drop_target("t3", chat, pos2(1300.0, 700.0), 0.0);
        assert_eq!((target.index, target.replace, target.label), (3, true, "Move here"));
        let (preview, landed) = simulate_drop(&app.main_threads(), "t3", target.index, target.replace);
        app.insert_thread_pane("t3", target.index, target.replace);
        assert_eq!(app.main_threads(), preview);
        assert_eq!(landed, 3);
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
        let sidebar_pos = pos2(40.0, 700.0);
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
        let t1_pos = pos2(400.0, 200.0);
        draw(&mut app, 0.7, vec![egui::Event::PointerMoved(t1_pos), press(t1_pos, true)]);
        draw(&mut app, 0.8, vec![press(t1_pos, false)]);
        assert!(app.ctx.memory(|m| m.has_focus(app.message_box())));
        assert!(!app.ctx.memory(|m| m.has_focus(t3_box)));
    }

    #[test]
    fn live_split_renders_and_commits_on_release_and_keeps_drafts() {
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

        // Measure the actual text field as the split moves and then goes away.
        draw(&mut app, 0.0, vec![]);
        let bounds = |app: &App| app.composer.place.unwrap();
        let full = bounds(&app);
        let right_half = pos2(full.center().x + 120.0, 400.0);
        let left_half = pos2(full.center().x - 120.0, 400.0);
        let drag = ThreadDrag { thread_id: "t2".into(), title: "t2".into(), project_id: "p1".into() };
        app.thread_drag = Some(drag.clone());
        draw(&mut app, 0.01, vec![egui::Event::PointerMoved(left_half), pointer(left_half, true)]);
        draw(&mut app, 0.6, vec![]);
        let split = bounds(&app);
        assert!(split.width() < full.width(), "{full:?} -> {split:?} at {left_half:?}");
        assert!(bounds(&app).center().x > full.center().x);
        draw(&mut app, 0.7, vec![egui::Event::PointerMoved(right_half)]);
        draw(&mut app, 1.3, vec![]);
        assert!(bounds(&app).center().x < full.center().x);
        assert!(app.cancel_thread_drag());
        draw(&mut app, 1.4, vec![pointer(right_half, false)]);
        assert_eq!(app.main_threads(), vec!["t1"]);
        for step in 1..=12 {
            draw(&mut app, 1.4 + f64::from(step) * 0.05, vec![]);
        }
        assert_eq!(bounds(&app).width(), full.width());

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
    fn a_new_pane_lands_in_the_slot_under_the_mouse() {
        let (mut app, _wire) = fake::window();
        for id in ["t1", "t2", "t3", "t4", "t5", "t6", "new"] {
            let thread = json!({ "id": id, "projectId": "p1", "title": id, "createdAt": "2026-12-29T00:00:00Z" });
            app.shell.threads.insert(id.into(), serde_json::from_value(thread).unwrap());
        }
        app.shell.loaded = true;
        app.show_thread("t1");
        for chat in [
            Rect::from_min_size(pos2(260.0, 46.0), vec2(1200.0, 800.0)),
            Rect::from_min_size(pos2(260.0, 46.0), vec2(600.0, 800.0)),
        ] {
            for count in 1..=5 {
                while app.main_threads().len() < count {
                    let next = format!("t{}", app.main_threads().len() + 1);
                    let at = app.main_threads().len();
                    app.insert_thread_pane(&next, at, false);
                }
                let (layout, area) = grid_in(count + 1, chat);
                for step_x in 0..24 {
                    for step_y in 0..16 {
                        let mouse = pos2(
                            chat.left() + (step_x as f32 + 0.5) * chat.width() / 24.0,
                            chat.top() + (step_y as f32 + 0.5) * chat.height() / 16.0,
                        );
                        let target = app.compute_drop_target("new", chat, mouse, 0.0);
                        if target.replace {
                            assert_eq!(target.label, "Replace pane");
                            continue;
                        }
                        if layout.scrollable {
                            continue;
                        }
                        let landed = layout.pane_rect(area.min, target.index);
                        assert!(
                            landed.expand(1.0).contains(mouse),
                            "{count} panes in {chat:?}: {mouse:?} went to slot {} {landed:?} ({})",
                            target.index,
                            target.label
                        );
                    }
                }
            }
            for id in ["t2", "t3", "t4", "t5"] {
                app.close_thread_pane(id);
            }
        }

        // Three panes side by side, aiming at the top right corner: the new pane goes top right of the 2x2 grid.
        let chat = Rect::from_min_size(pos2(260.0, 46.0), vec2(1200.0, 800.0));
        for id in ["t2", "t3"] {
            let at = app.main_threads().len();
            app.insert_thread_pane(id, at, false);
        }
        assert_eq!(app.main_threads().len(), 3);
        let corner = app.compute_drop_target("new", chat, pos2(280.0, 830.0), 0.0);
        assert_eq!((corner.index, corner.label), (2, "Open bottom left"));
        let target = app.compute_drop_target("new", chat, pos2(1440.0, 70.0), 0.0);
        assert_eq!((target.index, target.replace, target.label), (1, false, "Open top right"));
        let (next, landed) = simulate_drop(&app.main_threads(), "new", target.index, target.replace);
        let layout = GridLayout::compute(next.len(), chat);
        assert!(layout.pane_rect(chat.min, landed).contains(pos2(1440.0, 70.0)));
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
        let right = pos2(app.composer.place.unwrap().center().x + 200.0, 400.0);
        app.thread_drag = Some(ThreadDrag { thread_id: "t2".into(), title: "t2".into(), project_id: "p1".into() });
        draw(&mut app, 1.0, vec![egui::Event::PointerMoved(right), pointer(right, true)]);
        let first = middle_of(&app);
        draw(&mut app, 1.1, vec![]);
        let middle = middle_of(&app);
        draw(&mut app, 1.6, vec![]);
        let (settled, left) = (width(&app), middle_of(&app));
        draw(&mut app, 1.7, vec![]);
        assert_eq!(width(&app), settled);
        assert!(settled < full * 0.6, "{full} -> {settled}");
        assert!(first > left && first < whole, "first frame {first} between {whole} and {left}");
        assert!(middle < first && middle > left, "{first} -> {middle} -> {left}");

        // Let go: the new pane stays where its slot was, nothing jumps.
        draw(&mut app, 1.8, vec![pointer(right, false)]);
        assert_eq!(app.main_threads(), vec!["t1", "t2"]);
        assert_eq!(width(&app), settled);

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

        // A third pane clicked in while the grid shows glides in too: t1 gets shorter as a second row comes.
        let bottom = |app: &App| app.composer.place.unwrap().bottom();
        let tall = bottom(&app);
        app.add_thread_pane("t3");
        draw(&mut app, 2.0);
        let moving = bottom(&app);
        for step in 1..=12 {
            draw(&mut app, 2.0 + f64::from(step) * 0.05);
        }
        let short = bottom(&app);
        assert!(moving < tall && moving > short, "{tall} -> {moving} -> {short}");
    }

    #[test]
    fn every_pane_keeps_its_buttons_clear_of_the_scroll_bar() {
        for size in [vec2(1340.0, 820.0), vec2(640.0, 820.0)] {
            let chat = Rect::from_min_size(pos2(260.0, 46.0), size);
            for count in 1..=9 {
                let (layout, area) = grid_in(count, chat);
                for index in 0..count {
                    let pane = layout.pane_rect(area.min, index);
                    let room = if layout.scrollable { BAR_GUTTER } else { 0.0 };
                    assert!(pane.right() <= area.right() - room + 0.01, "{count} panes in {size:?}: {pane:?}");
                    assert!(pane.left() >= area.left() - 0.01);
                }
            }
        }
    }

    /// Pictures of the split view with seven panes, wide and narrow:
    /// `SHOTS=folder cargo test split_shots -- --ignored`.
    #[test]
    #[ignore = "makes pictures to look at"]
    fn split_shots() {
        let (mut app, _wire) = fake::window();
        theme::install(&app.ctx);
        for place in 1..=7 {
            let id = format!("t{place}");
            let title = format!("Thread number {place} with a longer title");
            let thread = json!({ "id": id, "projectId": "p1", "title": title, "createdAt": "2026-12-29T00:00:00Z" });
            app.shell.threads.insert(id, serde_json::from_value(thread).unwrap());
        }
        app.shell.loaded = true;
        app.show_thread("t1");
        for place in 2..=7 {
            let at = app.main_threads().len();
            app.insert_thread_pane(&format!("t{place}"), at, false);
        }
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
        for (size, name) in [(vec2(1600.0, 900.0), "wide"), (vec2(900.0, 800.0), "narrow")] {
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
        }
    }
}
