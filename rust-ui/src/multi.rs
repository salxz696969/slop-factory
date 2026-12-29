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

/// Computed VS Code / Windows Snap-style docking target while dragging a thread over the main chat.
#[derive(Clone, Copy, Debug, PartialEq)]
struct DropTarget {
    preview: Rect,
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

    /// Inserts, reorders, or replaces a thread at `index` in the multi-thread grid and focuses it.
    pub fn insert_thread_pane(&mut self, id: &str, index: usize, replace: bool) {
        self.choosing = false;
        self.leave_list();
        let current = self.main_threads();
        let (mut list, _) = simulate_drop(&current, id, index, replace);
        let first = list.remove(0);
        if self.open.as_deref() != Some(first.as_str()) {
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
                self.show_thread(&next);
                if self.focused_pane.as_deref() == Some(id) {
                    self.focused_pane = Some(next);
                }
                self.sync_extra_threads_to_stored();
            }
            return;
        }
        self.extra_threads.retain(|it| it != id);
        if self.focused_pane.as_deref() == Some(id) {
            self.focused_pane = self.open.clone();
        }
        self.sync_extra_threads_to_stored();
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
                    self.focused_pane = Some(id.to_owned());
                    self.scroll_to_pane = Some(id.to_owned());
                    self.sync_extra_threads_to_stored();
                    if let Some(pane) = self.pane_apps.get_mut(id) {
                        pane.composer.focus = true;
                    }
                    return;
                }
                self.show_thread(id);
                self.focused_pane = Some(id.to_owned());
            }
            _ => {
                self.show_thread(id);
                self.focused_pane = Some(id.to_owned());
                self.sync_extra_threads_to_stored();
            }
        }
    }

    /// Moves focus to `id`'s pane and scrolls it into view in the grid.
    pub fn focus_thread_pane(&mut self, id: &str) {
        self.focused_pane = Some(id.to_owned());
        self.scroll_to_pane = Some(id.to_owned());
        self.area = Area::Chat;
        if self.open.as_deref() == Some(id) {
            self.composer.focus = true;
        } else if let Some(pane) = self.pane_apps.get_mut(id) {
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
    pub fn draw_multi_chat(&mut self, ui: &mut Ui, chat: Rect) {
        let threads = self.main_threads();
        let multi_project = self.has_multi_project_chat();
        let base_layout = GridLayout::compute(threads.len(), chat);
        let (strip_rect, grid_area) = if base_layout.scrollable {
            let (s, g) = chat.split_top_bottom_at_y(chat.top() + MULTI_STRIP);
            (Some(s), g)
        } else {
            (None, chat)
        };
        let layout = GridLayout::compute(threads.len(), grid_area);
        let max_scroll = (layout.total_height - grid_area.height()).max(0.0);
        let scroll_data_id = self.multi_scroll_id();
        let mut scroll_offset =
            ui.data(|data| data.get_temp::<f32>(scroll_data_id)).unwrap_or(0.0).clamp(0.0, max_scroll);
        let mut scroll_override = false;

        let primary_id = self.message_box();
        let primary_has_keys = ui.memory(|memory| memory.has_focus(primary_id)) || self.side_has_keyboard(ui.ctx());
        let mut keyboard_pane = if primary_has_keys { self.open.clone() } else { None };
        let mut known_boxes = HashSet::new();
        known_boxes.insert(primary_id);
        for id in &threads {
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
        let pending_focus = self.composer.focus
            || self.scroll_to_pane.is_some()
            || self.pane_apps.values().any(|pane| pane.composer.focus);
        let clicked_outside = ui.input(|input| {
            input.events.iter().any(
                |event| matches!(event, egui::Event::PointerButton { pos, pressed: true, .. } if !chat.contains(*pos)),
            )
        });
        if clicked_outside && !pending_focus {
            self.focused_pane = None;
        }
        let press_pos = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::PointerButton { pos, pressed: true, .. } if grid_area.contains(*pos) => Some(*pos),
                _ => None,
            })
        });

        let mut close_request: Option<String> = None;

        // Draw top navigator strip when the grid overflows (many threads or narrow chat beside browser/files).
        if let Some(strip) = strip_rect {
            let preview_active = if self.area == Area::Chat
                && !self.browser.has_keyboard()
                && !self.is_covered(ui.ctx())
                && ui.input(|input| input.focused)
                && !other_widget_focused
            {
                keyboard_pane.clone().or_else(|| self.focused_pane.clone().filter(|id| self.is_thread_in_main(id)))
            } else {
                None
            };
            let (jump_to, strip_close, strip_wheel) =
                self.draw_multi_strip(ui, strip, &threads, preview_active.as_deref());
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
                let over_header = (0..threads.len()).any(|index| {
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
            && let Some(index) = threads.iter().position(|id| id == &target)
        {
            let target_y = layout.pane_rect(Pos2::ZERO, index).top();
            scroll_offset = target_y.clamp(0.0, max_scroll);
            scroll_override = true;
        }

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
            let (canvas, _) = ui.allocate_exact_size(vec2(layout.width, layout.total_height), Sense::hover());
            if let Some(pos) = press_pos {
                for (index, thread_id) in threads.iter().enumerate() {
                    if layout.pane_rect(canvas.min, index).contains(pos) {
                        self.focused_pane = Some(thread_id.clone());
                        self.area = Area::Chat;
                        break;
                    }
                }
            }
            let has_active_focus = self.area == Area::Chat
                && !self.browser.has_keyboard()
                && !self.is_covered(ui.ctx())
                && ui.input(|input| input.focused)
                && !other_widget_focused;
            let active_pane = if has_active_focus {
                keyboard_pane.clone().or_else(|| self.focused_pane.clone().filter(|id| self.is_thread_in_main(id)))
            } else {
                None
            };

            for (index, thread_id) in threads.iter().enumerate() {
                let pane_rect = layout.pane_rect(canvas.min, index);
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
                let closed_pane = self.draw_grid_pane(ui, pane_rect, thread_id, is_primary, is_active, multi_project);
                if closed_pane {
                    close_request = Some(thread_id.clone());
                }
            }
        });
        ui.data_mut(|data| data.insert_temp(scroll_data_id, output.state.clamped_offset().y.clamp(0.0, max_scroll)));

        if let Some(id) = close_request {
            self.close_thread_pane(&id);
        }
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
        if head_resp.dragged() && self.thread_drag.is_none() {
            let moved = ui.input(|input| {
                input
                    .pointer
                    .press_origin()
                    .zip(input.pointer.interact_pos())
                    .is_some_and(|(from, to)| from.distance(to) > 6.0)
            });
            if moved {
                self.thread_drag = Some(ThreadDrag {
                    thread_id: thread_id.to_owned(),
                    title: title.clone(),
                    project_id: project_id.clone(),
                });
            }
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
            self.turn_map(&mut inside, body);
            self.broken_bar(&mut inside, body);
            self.agent_note(&mut inside, body);
            if toggle_side {
                self.toggle_side();
            }
            self.floating_chat(&mut inside, body, body);
            self.composer_ring = None;
        } else {
            let mut pane = self.take_pane(ui, thread_id);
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
        self.turn_map(ui, area);
        self.broken_bar(ui, area);
        self.floating_chat(ui, area, area);
        self.show_notice(ui, area);
        self.enlarged_picture(ui);
        self.ask_question(ui);
        self.rewind_window(ui);
        let kept: Vec<String> = self.sides.keys().filter(|id| self.keeps_side(id)).cloned().collect();
        self.put_sides_away(|id| kept.iter().any(|kept| kept == id));
    }

    /// Computes the VS Code / Windows Snap-style docking zone under `mouse` inside `chat`.
    /// The returned `preview` is always the exact rectangle where `drag_id` will land on drop.
    fn compute_drop_target(&self, drag_id: &str, chat: Rect, mouse: Pos2, scroll_offset: f32) -> DropTarget {
        let threads = self.main_threads();
        let (index, replace, label) = if threads.is_empty() {
            (0, false, "Open in main chat")
        } else if threads.len() == 1 {
            if threads[0] == drag_id {
                (0, true, "Keep here")
            } else if chat.width() >= MIN_PANE_WIDTH * 2.0 {
                if mouse.x < chat.center().x { (0, false, "Split left") } else { (1, false, "Split right") }
            } else if mouse.y < chat.center().y {
                (0, false, "Add above")
            } else {
                (1, false, "Add below")
            }
        } else {
            let base_layout = GridLayout::compute(threads.len(), chat);
            let grid_area = if base_layout.scrollable { chat.with_min_y(chat.top() + MULTI_STRIP) } else { chat };
            let layout = GridLayout::compute(threads.len(), grid_area);
            let origin = pos2(grid_area.left(), grid_area.top() - scroll_offset);

            let mut hovered = None;
            for index in 0..threads.len() {
                let rect = layout.pane_rect(origin, index).intersect(grid_area);
                if rect.width() > 0.0 && rect.height() > 0.0 && rect.contains(mouse) {
                    hovered = Some((index, rect));
                    break;
                }
            }
            let (index, rect) = hovered.unwrap_or_else(|| {
                let last = threads.len() - 1;
                let r = layout.pane_rect(origin, last).intersect(grid_area);
                (last, if r.width() > 0.0 && r.height() > 0.0 { r } else { grid_area })
            });

            if threads.iter().any(|it| it == drag_id) {
                let label = if threads[index] == drag_id { "Keep here" } else { "Move here" };
                (index, true, label)
            } else if layout.cols == 1 {
                let rel_y = ((mouse.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
                if rel_y < 0.35 {
                    (index, false, "Add above")
                } else if rel_y > 0.65 {
                    (index + 1, false, "Add below")
                } else {
                    (index, true, "Replace pane")
                }
            } else {
                let rel_x = ((mouse.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
                if rel_x < 0.35 {
                    (index, false, "Split left")
                } else if rel_x > 0.65 {
                    (index + 1, false, "Split right")
                } else {
                    (index, true, "Replace pane")
                }
            }
        };

        let (next_threads, landed) = simulate_drop(&threads, drag_id, index, replace);
        let next_base = GridLayout::compute(next_threads.len(), chat);
        let next_grid = if next_base.scrollable { chat.with_min_y(chat.top() + MULTI_STRIP) } else { chat };
        let next_layout = GridLayout::compute(next_threads.len(), next_grid);
        let next_max_scroll = (next_layout.total_height - next_grid.height()).max(0.0);
        let next_scroll = scroll_offset.clamp(0.0, next_max_scroll);
        let origin = pos2(next_grid.left(), next_grid.top() - next_scroll);
        let mut preview = next_layout.pane_rect(origin, landed).intersect(next_grid);
        if preview.width() <= 0.0 || preview.height() <= 0.0 {
            let next_scroll = next_layout.pane_rect(Pos2::ZERO, landed).top().clamp(0.0, next_max_scroll);
            let origin = pos2(next_grid.left(), next_grid.top() - next_scroll);
            preview = next_layout.pane_rect(origin, landed).intersect(next_grid);
        }
        DropTarget { preview, index, replace, label }
    }

    /// Handles an active thread drag from the left sidebar: paints a VS Code / Windows Snap-style
    /// animated docking block over `chat` and inserts/reorders/replaces on release.
    pub fn draw_thread_drag(&mut self, ui: &mut Ui, chat: Rect) {
        let Some(drag) = self.thread_drag.clone() else { return };
        let scroll_offset = ui.data(|data| data.get_temp::<f32>(self.multi_scroll_id())).unwrap_or(0.0);
        let (down, mouse) = ui.input(|input| (input.pointer.primary_down(), input.pointer.latest_pos()));
        if !down {
            self.thread_drag = None;
            if let Some(pos) = mouse
                && chat.width() > 0.0
                && chat.contains(pos)
            {
                let target = self.compute_drop_target(&drag.thread_id, chat, pos, scroll_offset);
                self.insert_thread_pane(&drag.thread_id, target.index, target.replace);
            }
            return;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let Some(mouse) = mouse else { return };

        // VS Code / Windows Snap-style docking block preview when dragging over main chat.
        let over_chat = chat.width() > 0.0 && chat.contains(mouse);
        if over_chat {
            let target = self.compute_drop_target(&drag.thread_id, chat, mouse, scroll_offset);
            let ctx = ui.ctx();
            let anim_id = Id::unique("thread_drag_dock_rect");
            let left = crate::motion::ahead(ctx, anim_id.with("l"), target.preview.left(), crate::motion::FOLD, false);
            let top = crate::motion::ahead(ctx, anim_id.with("t"), target.preview.top(), crate::motion::FOLD, false);
            let right =
                crate::motion::ahead(ctx, anim_id.with("r"), target.preview.right(), crate::motion::FOLD, false);
            let bottom =
                crate::motion::ahead(ctx, anim_id.with("b"), target.preview.bottom(), crate::motion::FOLD, false);
            let block = Rect::from_min_max(pos2(left, top), pos2(right, bottom)).shrink(4.0);

            let layer = LayerId::new(Order::Foreground, Id::unique("thread drag drop zone"));
            let painter = ctx.layer_painter(layer);
            let accent = self.project_accent_color(&drag.project_id);
            theme::fill(&painter, block, 6.0, tint(accent, 0.18));
            painter.rect_stroke(block, 6.0, egui::Stroke::new(2.0, tint(accent, 0.88)), egui::StrokeKind::Inside);
            painter.rect_stroke(
                block.shrink(2.0),
                4.0,
                egui::Stroke::new(1.0, tint(TEXT, 0.14)),
                egui::StrokeKind::Inside,
            );

            let text = sm(TEXT).weight(600.0).lay(&painter, target.label, 220.0);
            let pill = Rect::from_center_size(block.center(), vec2(text.size().x + 42.0, text.size().y + 16.0));
            theme::float(&painter, pill, 10.0);
            let child = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(pill));
            self.project_icon(&child, square(pill.left() + 12.0, pill.center().y - 7.0, 14.0), &drag.project_id);
            painter.galley(pos2(pill.left() + 32.0, pill.center().y - text.size().y / 2.0), text, TEXT);
        }

        // Floating drag ghost chip following the cursor.
        let layer = LayerId::new(Order::Tooltip, Id::unique("thread drag ghost"));
        let painter = ui.ctx().layer_painter(layer);
        let title = sm(TEXT).weight(500.0).lay(&painter, &drag.title, 220.0);
        let chip = Rect::from_min_size(mouse + vec2(14.0, 10.0), vec2(title.size().x + 42.0, 32.0));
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
    fn drop_preview_matches_actual_landing_rect() {
        let (mut app, _wire) = fake::window();
        for id in ["t1", "t2", "t3", "t4"] {
            let thread = json!({ "id": id, "projectId": "p1", "title": id, "createdAt": "2026-12-29T00:00:00Z" });
            app.shell.threads.insert(id.into(), serde_json::from_value(thread).unwrap());
        }
        app.shell.loaded = true;
        app.show_thread("t1");
        let chat = Rect::from_min_size(pos2(260.0, 46.0), vec2(1200.0, 800.0));

        // 1 -> 2 panes: dragging t2 to left half highlights exact left half and lands there.
        let target = app.compute_drop_target("t2", chat, pos2(400.0, 400.0), 0.0);
        app.insert_thread_pane("t2", target.index, target.replace);
        let threads = app.main_threads();
        let landed = threads.iter().position(|id| id == "t2").unwrap();
        let actual = GridLayout::compute(threads.len(), chat).pane_rect(chat.min, landed);
        assert_eq!(target.preview, actual);

        // 2 -> 3 panes: dragging t3 to left of pane 0 highlights exact column 0 of 3-column grid.
        let target = app.compute_drop_target("t3", chat, pos2(300.0, 400.0), 0.0);
        app.insert_thread_pane("t3", target.index, target.replace);
        let threads = app.main_threads();
        let landed = threads.iter().position(|id| id == "t3").unwrap();
        let actual = GridLayout::compute(threads.len(), chat).pane_rect(chat.min, landed);
        assert_eq!(target.preview, actual);

        // 3 -> 4 panes: dragging t4 to right of pane 2 highlights exact bottom-right quadrant of 2x2 grid.
        let target = app.compute_drop_target("t4", chat, pos2(1400.0, 400.0), 0.0);
        app.insert_thread_pane("t4", target.index, target.replace);
        let threads = app.main_threads();
        let landed = threads.iter().position(|id| id == "t4").unwrap();
        let actual = GridLayout::compute(threads.len(), chat).pane_rect(chat.min, landed);
        assert_eq!(target.preview, actual);

        // Rearranging existing pane t3 onto pane 3 highlights exact pane 3 and moves t3 there.
        let target = app.compute_drop_target("t3", chat, pos2(1300.0, 700.0), 0.0);
        app.insert_thread_pane("t3", target.index, target.replace);
        let threads = app.main_threads();
        let landed = threads.iter().position(|id| id == "t3").unwrap();
        let actual = GridLayout::compute(threads.len(), chat).pane_rect(chat.min, landed);
        assert_eq!(target.preview, actual);
    }
}
