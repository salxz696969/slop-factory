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
/// Slightly grayer-than-black background for inactive panes while another pane has focus.
const INACTIVE_PANE: Color32 = theme::rgb(0x18181e);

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
        let pane_height = if rows == 1 { height } else { (height / rows as f32).max(MIN_PANE_HEIGHT) };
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
        self.choosing = false;
        self.leave_list();
        if self.open.is_none() {
            self.show_thread(id);
            self.focused_pane = Some(id.to_owned());
            self.sync_extra_threads_to_stored();
            return;
        }
        if !self.is_thread_in_main(id) {
            self.extra_threads.push(id.to_owned());
            self.sync_extra_threads_to_stored();
        }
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

    /// Draws the multi-thread main chat grid inside `chat`, with vertical scrolling when rows overflow.
    pub fn draw_multi_chat(&mut self, ui: &mut Ui, chat: Rect) {
        let threads = self.main_threads();
        let multi_project = self.has_multi_project_chat();
        let layout = GridLayout::compute(threads.len(), chat);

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
                egui::Event::PointerButton { pos, pressed: true, .. } if chat.contains(*pos) => Some(*pos),
                _ => None,
            })
        });

        let mut close_request: Option<String> = None;

        let mut grid_ui = ui.new_child(egui::UiBuilder::new().max_rect(chat).id_salt("multi_chat_grid"));
        egui::ScrollArea::vertical().id_salt(("multi_chat_scroll", self.active_tab_key())).auto_shrink(false).show(
            &mut grid_ui,
            |ui| {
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

                let scroll_target = self.scroll_to_pane.take();
                for (index, thread_id) in threads.iter().enumerate() {
                    let pane_rect = layout.pane_rect(canvas.min, index);
                    if scroll_target.as_deref() == Some(thread_id.as_str()) {
                        ui.scroll_to_rect(pane_rect, None);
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
                    let is_dimmed = active_pane.is_some() && !is_active;
                    let closed_pane =
                        self.draw_grid_pane(ui, pane_rect, thread_id, is_primary, is_active, is_dimmed, multi_project);
                    if closed_pane {
                        close_request = Some(thread_id.clone());
                    }
                }
            },
        );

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
        is_dimmed: bool,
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
        let pane_bg = if is_dimmed { INACTIVE_PANE } else { theme::CANVAS };

        theme::fill(&painter, rect, 0.0, pane_bg);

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
        sm(if is_active { TEXT } else { tint(TEXT, 0.85) }).weight(if is_active { 600.0 } else { 500.0 }).within(
            &painter,
            pos2(x, top_y - 8.0),
            &title,
            rem,
        );

        let toggle_side =
            icon_control(ui, side_rect, &format!("Toggle side chat for {title}"), icons::MESSAGES_SQUARE, 13.0, MUTED)
                .on_hover_text("Side chat")
                .clicked();

        let closed = icon_control(ui, close_rect, &format!("Close pane {title}"), icons::X, 13.0, MUTED)
            .on_hover_text("Remove from main chat")
            .clicked();

        // Body: draw either the primary chat or a nested pane App, plus its confined side chat popup.
        let body = body.shrink2(vec2(1.0, 1.0));
        if is_primary {
            let prev_ground = self.ground;
            self.ground = pane_bg;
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
            self.ground = prev_ground;
            self.composer_ring = None;
        } else {
            let mut pane = self.take_pane(ui, thread_id);
            pane.ground = pane_bg;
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

        if is_active {
            theme::outline_of(&painter, rect, 0.0, 2.0, accent);
        } else {
            theme::outline(&painter, rect, 0.0, theme::BORDER);
        }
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

    /// Handles an active thread drag from the left sidebar: paints the floating preview chip and
    /// drop overlay over `chat`, and adds the thread to the main chat when released inside `chat`.
    pub fn draw_thread_drag(&mut self, ui: &mut Ui, chat: Rect) {
        let Some(drag) = self.thread_drag.clone() else { return };
        let (down, mouse) = ui.input(|input| (input.pointer.primary_down(), input.pointer.latest_pos()));
        if !down {
            self.thread_drag = None;
            if let Some(pos) = mouse
                && chat.width() > 0.0
                && chat.contains(pos)
            {
                self.add_thread_pane(&drag.thread_id);
            }
            return;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let Some(mouse) = mouse else { return };

        // Drop target overlay when dragging over the main chat area.
        let over_chat = chat.width() > 0.0 && chat.contains(mouse);
        if over_chat {
            let layer = LayerId::new(Order::Foreground, Id::unique("thread drag drop zone"));
            let painter = ui.ctx().layer_painter(layer);
            let accent = self.project_accent_color(&drag.project_id);
            let target = chat.shrink(6.0);
            theme::fill(&painter, target, 10.0, tint(accent, 0.10));
            painter.rect_stroke(target, 10.0, egui::Stroke::new(2.0, tint(accent, 0.75)), egui::StrokeKind::Inside);

            let already = self.is_thread_in_main(&drag.thread_id);
            let msg = if already { "Already open in main chat" } else { "Drop to add to main chat" };
            let text = sm(TEXT).weight(600.0).lay(&painter, msg, 260.0);
            let pill = Rect::from_center_size(target.center(), text.size() + vec2(28.0, 16.0));
            theme::float(&painter, pill, 10.0);
            painter.galley(pill.center() - text.size() / 2.0, text, TEXT);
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
}
