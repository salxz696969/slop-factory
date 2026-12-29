//! The strip along the top with a tab for each project, the heading above a thread, and the
//! strip along the bottom.

use crate::app::{App, HEADER};
use crate::model::Project;
use crate::stored::ProjectTab;
use crate::strip::Strip;
use crate::tab_drag::{ActiveCrossDrag, PendingDrop, WindowMetrics, to_screen_phys};
use crate::theme::{self, CANVAS, Icon, MUTED, TEXT, icons, mix, rgb, sm, tint, xs};
use eframe::egui::{self, Color32, Rect, Response, Sense, Ui, Vec2, ViewportId, pos2, vec2};
use std::collections::HashSet;
use std::sync::PoisonError;

/// The room beside the lights of the bottom bar. Above and below them it is the same, as `FOOTER` is higher than they are.
const BESIDE: f32 = 5.5;

/// The tab for work that belongs to no project.
pub const HOME: &str = "Home";

/// A project tab that is being moved with the mouse.
pub struct TabDrag {
    tab_id: String,
    /// How far the mouse is from the left end of the tab.
    grab: f32,
    /// The order before, for Escape.
    before: Vec<ProjectTab>,
    /// True once the pointer has pulled the tab off the strip to detach or merge it.
    detached: bool,
    /// True while Ctrl is held to copy instead of move.
    copy: bool,
}

/// How wide plain shortcut keys are, as the menus show them.
pub fn keys_width(p: &egui::Painter, keys: &str) -> f32 {
    if keys.is_empty() { 0.0 } else { xs(theme::KEYS).lay(p, keys, f32::INFINITY).size().x }
}

/// Keys at the right end of what they do. Gives the room they took with the gap before them, or 0.
pub fn keys(p: &egui::Painter, right: f32, y: f32, room: f32, keys: &str, lit: bool) -> f32 {
    let width = keys_width(p, keys);
    if width == 0.0 || width > room {
        return 0.0;
    }
    let color = if theme::pops(p) {
        theme::row_small(lit)
    } else if lit {
        theme::KEYS_LIT
    } else {
        theme::KEYS
    };
    let words = xs(color).lay(p, keys, width);
    p.galley(pos2(right - width, y - words.size().y / 2.0), words, color);
    width + 12.0
}

/// A quiet floating shortcut tag shown while holding Ctrl to peek at keys.
pub fn key_tag(ui: &Ui, anchor: egui::Pos2, align_x: f32, label: &str) {
    shortcut_tag(ui, anchor, align_x, label, &[]);
}

fn shortcut_tag(ui: &Ui, anchor: egui::Pos2, align_x: f32, label: &str, icons: &[Icon]) {
    if label.is_empty() {
        return;
    }
    let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("ctrl peek")));
    let words = xs(theme::KEYS_LIT).weight(500.0).lay(&p, label, 160.0);
    let size = vec2((words.size().x + 12.0 + icons.len() as f32 * 16.0).max(24.0), 20.0);
    let screen = ui.ctx().content_rect();
    let x = (anchor.x - size.x * align_x).clamp(screen.left() + 6.0, screen.right() - size.x - 6.0);
    let y = anchor.y.clamp(screen.top() + 4.0, screen.bottom() - size.y - 4.0);
    let rect = Rect::from_min_size(pos2(x, y), size);
    theme::float_in(&p, rect, 5.0, theme::POPUP, theme::POPUP_LINE);
    let start = rect.center() - words.size() / 2.0 - vec2(icons.len() as f32 * 8.0, 0.0);
    for (i, icon) in icons.iter().enumerate() {
        let x = start.x + words.size().x + 8.0 + i as f32 * 16.0;
        icon.draw(&p, pos2(x, rect.center().y), 14.0, theme::KEYS_LIT);
    }
    p.galley(start, words, theme::KEYS_LIT);
}

/// A compact floating strip of icon + shortcut pairs shown below a dense toolbar while holding Ctrl.
pub fn key_strip(ui: &Ui, right: f32, top: f32, items: &[(Icon, String)]) {
    let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("ctrl peek strip")));
    let screen = ui.ctx().content_rect();
    let parts: Vec<_> = items
        .iter()
        .filter(|(_, label)| !label.is_empty())
        .map(|(icon, label)| (*icon, xs(theme::KEYS_LIT).weight(500.0).lay(&p, label, 140.0)))
        .collect();
    if parts.is_empty() {
        return;
    }
    let pad = 8.0;
    let total: f32 = parts.iter().map(|(_, g)| 18.0 + g.size().x + 14.0).sum::<f32>() + pad * 2.0 - 14.0;
    let left = (right - total).max(screen.left() + 6.0);
    let width = total.min(screen.right() - left - 6.0);
    let rect = Rect::from_min_size(pos2(left, top), vec2(width, 26.0));
    theme::float_in(&p, rect, 7.0, theme::POPUP, theme::POPUP_LINE);
    let mut x = rect.left() + pad;
    for (i, (icon, galley)) in parts.into_iter().enumerate() {
        let cell = 18.0 + galley.size().x;
        if x + cell > rect.right() - 4.0 {
            break;
        }
        if i > 0 {
            theme::fill(&p, Rect::from_min_size(pos2(x - 7.0, rect.top() + 6.0), vec2(1.0, 14.0)), 0.0, theme::BORDER);
        }
        icon.draw(&p, pos2(x + 7.0, rect.center().y), 13.0, MUTED);
        p.galley(pos2(x + 18.0, rect.center().y - galley.size().y / 2.0), galley, theme::KEYS_LIT);
        x += cell + 14.0;
    }
}

impl App {
    /// One clickable row with an icon, a name and optional per-key caps on the right.
    pub fn action_row(&mut self, ui: &Ui, rect: Rect, icon: Icon, name: &str, command: &str, with_caps: bool) {
        let response = ui.interact(rect, ui.scope_id().with(("shortcut", command)), Sense::click());
        let p = ui.painter();
        let near = response.hovered();
        if near {
            theme::fill(p, rect, 6.0, theme::HOVER);
        }
        let icon_color = if near { TEXT } else { theme::ICON };
        let text_color = if near { TEXT } else { tint(TEXT, 0.85) };
        icon.draw(p, pos2(rect.left() + 18.0, rect.center().y), 16.0, icon_color);
        let label_left = rect.left() + 36.0;
        let label = sm(text_color).weight(500.0).lay(p, name, (rect.width() - 46.0).max(20.0));
        let peek = !with_caps && self.reveals_keys();
        let label_keys =
            if (with_caps && rect.width() >= 220.0) || peek { self.shortcuts.label(command) } else { String::new() };
        let mut cap_widths = Vec::new();
        let caps_total = if with_caps && !label_keys.is_empty() {
            let parts = crate::keys::caps(&label_keys);
            if parts.is_empty() {
                0.0
            } else {
                let mut total = 0.0;
                for (i, part) in parts.into_iter().enumerate() {
                    let w = (xs(MUTED).weight(500.0).lay(p, part, 80.0).size().x + 8.0).max(20.0);
                    if i > 0 {
                        total += 4.0;
                    }
                    total += w;
                    cap_widths.push((part, w));
                }
                if label.size().x + 12.0 + total + 46.0 <= rect.width() { total } else { 0.0 }
            }
        } else {
            0.0
        };
        let peek_total = if peek && !label_keys.is_empty() {
            let w = keys_width(p, &label_keys);
            if label.size().x + 12.0 + w + 46.0 <= rect.width() { w } else { 0.0 }
        } else {
            0.0
        };
        let right_taken = caps_total.max(peek_total);
        let label_room = if right_taken > 0.0 {
            (rect.width() - 46.0 - right_taken - 12.0).max(20.0)
        } else {
            (rect.width() - 46.0).max(20.0)
        };
        let label = sm(text_color).weight(500.0).lay(p, name, label_room);
        p.galley(pos2(label_left, rect.center().y - label.size().y / 2.0), label, text_color);
        if caps_total > 0.0 {
            let mut right = rect.right() - 10.0;
            for (part, w) in cap_widths.into_iter().rev() {
                crate::palette::key_cap(ui, pos2(right - w, rect.center().y - 10.0), part, MUTED);
                right -= w + 4.0;
            }
        } else if peek_total > 0.0 {
            keys(p, rect.right() - 10.0, rect.center().y, peek_total, &label_keys, true);
        }
        crate::keyboard::ring(p, &response, 6.0);
        let hint = self.with_keys(name, command);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).clicked()
            && self.run_command(ui, command)
        {
            self.log_command(command, None);
        }
    }
}

/// A square button without a frame, as `ghost` in the web app.
pub fn icon_button(ui: &Ui, rect: Rect, name: &str, icon: Icon, size: f32, color: Color32) -> Response {
    icon_control(ui, rect, name, icon, size, color).on_hover_text(name)
}

/// An icon control whose caller supplies a tooltip.
pub fn icon_control(ui: &Ui, rect: Rect, name: &str, icon: Icon, size: f32, color: Color32) -> Response {
    let since = crate::motion::mark(ui);
    let response = ui.interact(rect, ui.scope_id().with(("icon", name)), Sense::click());
    let near = crate::motion::lit(ui, &response, response.hovered());
    if near > 0.0 {
        theme::fill(ui.painter(), rect, 8.0, theme::HOVER.gamma_multiply(near));
    }
    icon.draw(ui.painter(), rect.center(), size, crate::motion::blend(color, TEXT, near));
    crate::motion::press(ui, &response, since);
    let (enabled, name) = (ui.is_enabled(), name.to_owned());
    response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The cross at the right end of a tab, dimmer than its words until the mouse is on it. A click on it is
/// none on the tab, because it is laid over the tab.
pub fn tab_cross(ui: &Ui, tab: Rect, id: impl egui::AsIdSalt, name: &str, color: Color32) -> Response {
    let rect = square(tab.right() - 20.0, tab.center().y - 8.0, 16.0);
    let response = ui.interact(rect, ui.scope_id().with(("cross", id)), Sense::click());
    let near = response.hovered() || response.has_focus();
    if response.hovered() {
        theme::fill(ui.painter(), rect, 4.0, theme::HOVER);
    }
    icons::X.draw(ui.painter(), rect.center(), 12.0, if near { color } else { tint(color, 0.6) });
    let (enabled, name) = (ui.is_enabled(), name.to_owned());
    response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn square(left: f32, top: f32, size: f32) -> Rect {
    Rect::from_min_size(pos2(left, top), Vec2::splat(size))
}

/// The tab in front, and a button of the bar that is on: the color of the bar, only lighter.
pub fn front_fill(color: Color32) -> Color32 {
    mix(color, 0.45, CANVAS)
}

/// The grounds of the bars, which all have the color of the project. `App::shades` gives them, so that they always agree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shades {
    /// The strip with the project tabs, the line below it, and its open tab.
    pub strip: Color32,
    pub strip_line: Color32,
    pub strip_front: Color32,
    /// The second bar and its line.
    pub band: Color32,
    pub band_line: Color32,
    /// The open tab of the second bar, and a button there that is on.
    pub front: Color32,
    pub on: Color32,
}

impl Shades {
    /// Home and a new tab have no color. There the strip is black and the others are gray.
    pub const GRAY: Self = Shades {
        strip: theme::SIDEBAR,
        strip_line: theme::BORDER,
        strip_front: theme::CONTROL,
        band: rgb(0x222226),
        band_line: rgb(0x38383d),
        front: rgb(0x45454b),
        on: rgb(0x3a3a3f),
    };

    pub fn of(color: Color32) -> Self {
        Shades {
            strip: mix(color, 0.24, CANVAS),
            strip_line: front_fill(color),
            strip_front: front_fill(color),
            band: mix(color, 0.16, CANVAS),
            band_line: mix(color, 0.35, CANVAS),
            front: front_fill(color),
            on: mix(color, 0.32, CANVAS),
        }
    }

    /// The second bar, at the top of `area`.
    pub fn paint_band(&self, painter: &egui::Painter, area: Rect) {
        let band = area.with_max_y(area.top() + HEADER);
        theme::fill(painter, band, 0.0, self.band);
        theme::rule(painter, band.left(), band.right(), band.bottom() - 1.0, self.band_line);
    }
}

/// The color and the two letters a project without an icon gets from its name.
pub fn identity(project: &Project) -> (Color32, String) {
    let seed = project.title.trim().to_lowercase();
    let seed = if seed.is_empty() { "project" } else { &seed };
    let colors = theme::PROJECT_COLORS;
    let place = seed.chars().fold(0usize, |sum, letter| (sum * 31 + letter as usize) % colors.len());
    let chosen = project.project_icon.as_ref().and_then(|icon| icon["color"].as_str());
    let color = chosen.and_then(|name| colors.iter().find(|(known, ..)| *known == name)).unwrap_or(&colors[place]);
    (color.1, monogram(&project.title))
}

pub fn monogram(name: &str) -> String {
    let words: Vec<Vec<char>> = name
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| word.chars().collect())
        .collect();
    let Some(first) = words.first() else { return "PR".into() };
    let digit = first[1..].iter().find(|letter| letter.is_numeric());
    let last = if words.len() > 1 { &words[words.len() - 1][0] } else { &first[first.len() - 1] };
    [first[0], *digit.unwrap_or(last)].iter().flat_map(|letter| letter.to_uppercase().take(1)).collect()
}

impl App {
    pub fn is_laptop(&self, project: &str) -> bool {
        self.laptop.as_deref() == Some(project)
    }

    pub fn project_name(&self, project: &str) -> String {
        if self.is_laptop(project) {
            return HOME.into();
        }
        self.shell.project(project).map(|project| project.title.clone()).unwrap_or_default()
    }

    /// Display label for a project tab, numbering duplicates of the same project: `Foo`, `Foo (2)`, `Foo (3)`.
    pub fn tab_label(&self, tab_id: &str) -> String {
        let Some(index) = self.stored.tabs.iter().position(|tab| tab.id == tab_id) else {
            return String::new();
        };
        let project = &self.stored.tabs[index].project;
        let base = self.project_name(project);
        let earlier = self.stored.tabs[..index].iter().filter(|tab| &tab.project == project).count();
        if earlier == 0 { base } else { format!("{base} ({})", earlier + 1) }
    }

    /// Hover tooltip for a project tab, including its active thread title when available.
    fn tab_tooltip(&self, tab: &ProjectTab, label: &str) -> String {
        let thread_id = if self.stored.active.as_deref() == Some(tab.id.as_str()) {
            self.open.as_deref()
        } else {
            tab.thread.as_deref().or_else(|| {
                (!tab.is_distinct()).then(|| self.stored.open.get(&tab.project).map(String::as_str)).flatten()
            })
        };
        if let Some(title) =
            thread_id.and_then(|id| self.shell.threads.get(id)).map(|t| t.title.trim()).filter(|t| !t.is_empty())
        {
            format!("{label} — {title}")
        } else {
            label.to_owned()
        }
    }

    /// The grounds of all bars, by the project in front. A new tab covers it until it has a project of its own.
    pub fn shades(&self) -> Shades {
        let shown = self.stored.active_project().filter(|_| !self.choosing);
        let project = shown.and_then(|id| self.shell.project(id));
        project.map_or(Shades::GRAY, |project| Shades::of(self.project_color(project)))
    }

    pub fn project_bar(&mut self, ui: &mut Ui, area: Rect) {
        let choosing = self.choosing;
        let Shades { strip: fill, strip_line: line, strip_front: front_color, .. } = self.shades();
        theme::fill(ui.painter(), area, 0.0, fill);
        theme::rule(ui.painter(), area.left(), area.right(), area.bottom() - 1.0, line);

        let hidden = !self.sees_list();
        let (icon, name) = if hidden {
            (icons::PANEL_LEFT_OPEN, "Show the thread list")
        } else {
            (icons::PANEL_LEFT_CLOSE, "Hide the thread list")
        };
        if icon_control(ui, square(10.0, 9.0, 28.0), name, icon, 16.0, MUTED)
            .on_hover_text(self.with_keys(name, "sidebar.toggle"))
            .clicked()
        {
            self.log_command("sidebar.toggle", None);
            self.toggle_list();
        }
        // A new tab covers the thread, and has nothing to open beside it.
        let end = if choosing { area.right() } else { self.surface_buttons(ui, area, front_color) };
        let room = Rect::from_min_max(pos2(46.0, area.top()), pos2(end - 36.0, area.bottom() - 1.0));
        let strip = Strip::begin(ui, "projects", room);
        let mut left = strip.left();
        let laptop = self.laptop.clone().unwrap_or_default();
        let waiting = self.shell.waiting(&laptop);
        let active = self.stored.active.is_none() && !choosing;
        let (response, width) =
            self.tab(ui, left, false, "home", &laptop, HOME, HOME, waiting, active.then_some(front_color));
        if response.clicked() {
            self.show_tab(None);
        }
        let place = |left: f32, width: f32| Rect::from_min_size(pos2(left, 8.5), vec2(width, 28.0));
        let mut front = active.then(|| (0, place(left, width)));
        left += width + 4.0;
        let tabs = self.stored.tabs.clone();
        let labels: Vec<(String, String, usize)> = tabs
            .iter()
            .map(|tab| {
                let label = self.tab_label(&tab.id);
                let tooltip = self.tab_tooltip(tab, &label);
                (label, tooltip, self.shell.waiting(&tab.project))
            })
            .collect();
        let widths: Vec<f32> =
            labels.iter().map(|(label, _, waiting)| tab_width(ui.painter(), label, *waiting)).collect();
        let shown: Vec<bool> =
            tabs.iter().map(|tab| self.stored.active.as_deref() == Some(tab.id.as_str()) && !choosing).collect();
        let moved = self.dragged_tab(ui, &tabs, &labels, &widths, left, room, area);
        // The tab under the mouse is drawn last, so it lies over the others.
        let mut order: Vec<usize> = (0..tabs.len()).collect();
        order.sort_by_key(|number| moved.is_some_and(|(it, _)| it == *number));
        let base_starts: Vec<f32> =
            widths.iter().scan(left, |at, width| Some(std::mem::replace(at, *at + width + 4.0))).collect();
        // Publish this window's unshifted tab-bar geometry in physical screen pixels for stable hit testing.
        let my_viewport = ui.ctx().viewport_id();
        let ppp = ui.ctx().pixels_per_point();
        let (inner_rect, minimized) = ui.input(|input| {
            let vp = input.viewport();
            (vp.inner_rect, vp.minimized.unwrap_or(false))
        });
        if let Some(inner) = inner_rect {
            let tab_centers_phys = base_starts
                .iter()
                .zip(&widths)
                .map(|(start, width)| (inner.min.x + start + width / 2.0) * ppp)
                .collect();
            let metrics = WindowMetrics {
                inner_phys: Rect::from_min_max(
                    pos2(inner.min.x * ppp, inner.min.y * ppp),
                    pos2(inner.max.x * ppp, inner.max.y * ppp),
                ),
                bar_phys_bottom: (inner.min.y + area.bottom()) * ppp,
                ppp,
                tab_centers_phys,
                minimized,
            };
            self.cross_drag.lock().unwrap_or_else(PoisonError::into_inner).windows.insert(my_viewport, metrics);
        }
        let incoming = self
            .cross_drag
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .active
            .as_ref()
            .filter(|drag| drag.target.is_some_and(|(target, _, _)| target == my_viewport))
            .cloned();
        let detached_index = self
            .tab_drag
            .as_ref()
            .filter(|drag| drag.detached && !drag.copy)
            .and_then(|drag| tabs.iter().position(|tab| tab.id == drag.tab_id));
        // Compute animated visual positions: collapse a detached tab in the source window, and open a
        // full tab-width gap in a target window so existing tabs smoothly glide apart like Chrome.
        let mut visual_starts = Vec::with_capacity(tabs.len());
        let mut cursor_x = left;
        let incoming_slot = incoming.as_ref().and_then(|d| d.target.map(|(_, idx, _)| idx));
        let incoming_gap = incoming.as_ref().map_or(0.0, |d| d.tab_width + 4.0);
        for (i, &w) in widths.iter().enumerate() {
            if incoming_slot == Some(i) {
                cursor_x += incoming_gap;
            }
            visual_starts.push(cursor_x);
            if detached_index != Some(i) {
                cursor_x += w + 4.0;
            }
        }
        if incoming_slot == Some(tabs.len()) {
            cursor_x += incoming_gap;
        }
        for number in order {
            if detached_index == Some(number) {
                continue;
            }
            let (tab, (name, tooltip, waiting), width) = (&tabs[number], &labels[number], widths[number]);
            if shown[number] {
                front = Some((number + 1, place(visual_starts[number], width)));
            }
            // Tabs move aside smoothly, and scrolling the row is no such movement.
            let id = egui::Id::unique(("place of a tab", &tab.id)).with(my_viewport);
            let from = strip.left();
            let at = match moved.filter(|(it, _)| *it == number) {
                Some((_, at)) => from + crate::motion::hold(ui.ctx(), id, at - from),
                None => from + crate::motion::toward(ui.ctx(), id, visual_starts[number] - from, crate::motion::TABS),
            };
            let held = moved.is_some_and(|(it, _)| it == number);
            if held && !shown[number] {
                theme::fill(ui.painter(), place(at, width), 8.0, fill.blend(theme::HOVER));
            }
            let (response, _) = self.tab(
                ui,
                at,
                true,
                &tab.id,
                &tab.project,
                name,
                tooltip,
                *waiting,
                shown[number].then_some(front_color),
            );
            let close = format!("Close {name}");
            let hint = if shown[number] { self.with_keys(&close, "project.close") } else { close.clone() };
            let cross = tab_cross(ui, place(at, width), &tab.id, &close, TEXT).on_hover_text(hint);
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(from) = ui.input(|input| input.pointer.press_origin())
            {
                let copy = ui.input(|input| input.modifiers.ctrl || input.modifiers.command);
                self.tab_drag = Some(TabDrag {
                    tab_id: tab.id.clone(),
                    grab: from.x - at,
                    before: tabs.clone(),
                    detached: false,
                    copy,
                });
            }
            // The cross lies over the tab and would keep these clicks from it.
            if cross.clicked() || cross.middle_clicked() || response.middle_clicked() {
                self.close_tab_by_id(&tab.id);
                self.log_command("project.close", None);
            } else if response.clicked() {
                self.show_tab(Some(tab.id.clone()));
            }
            let menu = egui::Popup::context_menu(&response.union(cross));
            menu.frame(crate::title_menu::frame()).show(|ui| self.tab_menu(ui, &tab.id));
        }
        // Draw the live incoming ghost tab directly inside the opened gap in this tab strip, tracking the cursor smoothly.
        if let Some(drag) = incoming
            && let Some((_, _, local_x)) = drag.target
        {
            let max_x = (cursor_x - drag.tab_width - 4.0).max(left);
            let ghost_x = (local_x - drag.grab_x).clamp(left, max_x);
            let ghost = place(ghost_x, drag.tab_width);
            let shade = Shades::of(drag.color).strip_front;
            theme::fill(ui.painter(), ghost, 8.0, shade);
            theme::outline(ui.painter(), ghost, 8.0, tint(TEXT, 0.28));
            self.project_icon(ui, square(ghost_x + 10.0, 22.5 - 10.0, 20.0), &drag.project);
            let text = sm(TEXT).weight(600.0).lay(ui.painter(), &drag.label, 240.0);
            ui.painter().galley(pos2(ghost_x + 36.0, 12.5), text, TEXT);
            if drag.copy {
                icons::PLUS.draw(ui.painter(), pos2(ghost.right() - 12.0, ghost.center().y), 12.0, theme::INFO_TEXT);
            }
        }
        left = cursor_x;
        if choosing {
            let words = sm(TEXT).weight(600.0).lay(ui.painter(), "New tab", 100.0);
            let tab = place(left, words.size().x + 44.0);
            theme::fill(ui.painter(), tab, 8.0, theme::CONTROL);
            ui.painter().galley(tab.min + vec2(10.0, 4.0), words, TEXT);
            let cross = square(tab.right() - 24.0, 10.5, 24.0);
            if icon_control(ui, cross, "Close new tab", icons::X, 14.0, tint(TEXT, 0.6))
                .on_hover_text("Close new tab (Esc)")
                .clicked()
            {
                self.choosing = false;
            }
            front = Some((self.stored.tabs.len() + 1, tab));
            left = tab.right() + 4.0;
        }
        let left = strip.end(ui, left, front);
        let plus = icon_control(ui, square(left + 4.0, 8.5, 28.0), "New tab", icons::PLUS, 16.0, MUTED)
            .on_hover_text(self.with_keys("New tab", "tab.new"));
        if self.reveals_keys() {
            if !choosing {
                let keys = self.shortcuts.label("tab.new");
                key_tag(ui, pos2(plus.rect.center().x, plus.rect.bottom() + 4.0), 0.5, &keys);
            }
            if !self.stored.tabs.is_empty()
                && let Some((_, active_rect)) = front
            {
                let at = pos2(active_rect.center().x, active_rect.bottom() + 4.0);
                let labels = self.tab_keys();
                if labels == "Ctrl+Left / Ctrl+Right" {
                    shortcut_tag(ui, at, 0.5, "Ctrl", &[icons::ARROW_LEFT, icons::ARROW_RIGHT]);
                } else {
                    key_tag(ui, at, 0.5, &labels);
                }
            }
        }
        if plus.clicked() {
            self.log_command("tab.new", None);
            self.new_tab();
        }
        let menu = egui::Popup::context_menu(&plus).frame(crate::title_menu::frame());
        menu.show(|ui| self.project_menu(ui));
    }

    /// The tab that is moved with the mouse: its number and where it begins. The others change their order as
    /// it passes the middle of one. Pulling the tab off the strip detaches it into a new window or merges it
    /// into another open window.
    #[allow(clippy::too_many_arguments)]
    fn dragged_tab(
        &mut self,
        ui: &mut Ui,
        tabs: &[ProjectTab],
        labels: &[(String, String, usize)],
        widths: &[f32],
        first: f32,
        room: Rect,
        area: Rect,
    ) -> Option<(usize, f32)> {
        let drag = self.tab_drag.as_ref()?;
        let number = tabs.iter().position(|tab| tab.id == drag.tab_id);
        let (down, mouse, copy, inner_rect) = ui.input(|input| {
            (
                input.pointer.primary_down(),
                input.pointer.latest_pos(),
                input.modifiers.ctrl || input.modifiers.command,
                input.viewport().inner_rect,
            )
        });
        let Some(number) = number else {
            self.clear_cross_drag(ui.ctx());
            self.tab_drag = None;
            return None;
        };
        let my_viewport = ui.ctx().viewport_id();
        let ppp = ui.ctx().pixels_per_point();
        if !down {
            let drag = self.tab_drag.take()?;
            if drag.detached {
                let mut cross = self.cross_drag.lock().unwrap_or_else(PoisonError::into_inner);
                let active = cross.active.take().filter(|a| a.source == my_viewport);
                if let Some(active) = active {
                    if let Some((target, insert_at, _)) = active.target {
                        cross.pending = Some(PendingDrop::Merge {
                            source: my_viewport,
                            target,
                            tab_id: drag.tab_id,
                            insert_at,
                            copy: active.copy,
                        });
                        ui.ctx().request_repaint_of(target);
                    } else {
                        let pos_points = pos2(
                            (active.screen_points.x - drag.grab).max(0.0),
                            (active.screen_points.y - 22.0).max(0.0),
                        );
                        cross.pending = Some(PendingDrop::Detach {
                            source: my_viewport,
                            tab_id: drag.tab_id,
                            copy: active.copy,
                            pos_points,
                        });
                    }
                    ui.ctx().request_repaint_of(ViewportId::ROOT);
                }
            } else {
                self.clear_cross_drag(ui.ctx());
            }
            return None;
        }
        let mouse = mouse?;
        let detached = mouse.y < area.top() - 18.0
            || mouse.y > area.bottom() + 26.0
            || mouse.x < area.left() - 16.0
            || mouse.x > area.right() + 16.0;
        if let Some(drag) = self.tab_drag.as_mut() {
            drag.detached = detached;
            drag.copy = copy;
        }
        let drag = self.tab_drag.as_ref()?;
        ui.ctx().set_cursor_icon(if copy { egui::CursorIcon::Copy } else { egui::CursorIcon::Grabbing });
        if detached {
            let screen_phys =
                inner_rect.map_or(pos2(mouse.x * ppp, mouse.y * ppp), |inner| to_screen_phys(inner, mouse, ppp));
            let screen_points = inner_rect.map_or(mouse, |inner| inner.min + mouse.to_vec2());
            let color =
                self.shell.project(&tabs[number].project).map_or(theme::PRIMARY, |project| self.project_color(project));
            let (target, prev_target) = {
                let mut cross = self.cross_drag.lock().unwrap_or_else(PoisonError::into_inner);
                let prev = cross.active.as_ref().and_then(|a| a.target.map(|(v, _, _)| v));
                let target = cross.find_target(my_viewport, screen_phys);
                cross.active = Some(ActiveCrossDrag {
                    source: my_viewport,
                    project: tabs[number].project.clone(),
                    label: labels[number].0.clone(),
                    color,
                    tab_width: widths[number],
                    grab_x: drag.grab,
                    copy,
                    screen_points,
                    target,
                });
                (target, prev)
            };
            if let Some(prev) = prev_target
                && target.map(|(v, _, _)| v) != Some(prev)
            {
                ui.ctx().request_repaint_of(prev);
            }
            if let Some((target_vp, _, _)) = target {
                ui.ctx().request_repaint_of(target_vp);
            }
            ui.ctx().request_repaint_of(ViewportId::ROOT);
            return None;
        }
        self.clear_cross_drag(ui.ctx());
        let end = first + widths.iter().map(|width| width + 4.0).sum::<f32>() - 4.0;
        let at = (mouse.x - drag.grab).clamp(first, (end - widths[number]).max(first));
        let mut others: Vec<usize> = (0..tabs.len()).collect();
        others.remove(number);
        let mut start = first;
        let mut next = 0;
        for other in others {
            if at <= start + widths[other] / 2.0 {
                break;
            }
            start += widths[other] + 4.0;
            next += 1;
        }
        // At an end of the row more tabs come into view.
        let pull = (mouse.x - room.right() + 24.0).max(0.0) - (room.left() + 24.0 - mouse.x).max(0.0);
        if pull != 0.0 {
            Strip::pull(ui, "projects", pull.clamp(-12.0, 12.0));
        }
        if next != number {
            let tab = self.stored.tabs.remove(number);
            self.stored.tabs.insert(next, tab);
            self.sync_sidebar_from_tabs();
            ui.ctx().request_repaint();
        }
        Some((number, at))
    }

    fn clear_cross_drag(&self, ctx: &egui::Context) {
        let my_viewport = ctx.viewport_id();
        let prev_target = {
            let mut cross = self.cross_drag.lock().unwrap_or_else(PoisonError::into_inner);
            if cross.active.as_ref().is_some_and(|a| a.source == my_viewport) {
                cross.active.take().and_then(|a| a.target.map(|(v, _, _)| v))
            } else {
                None
            }
        };
        if let Some(prev) = prev_target {
            ctx.request_repaint_of(prev);
        }
        ctx.request_repaint_of(ViewportId::ROOT);
    }

    /// Escape puts a tab back that is being moved. Gives whether there was one.
    pub fn cancel_tab_drag(&mut self) -> bool {
        let Some(drag) = self.tab_drag.take() else { return false };
        self.clear_cross_drag(&self.ctx);
        let now = std::mem::take(&mut self.stored.tabs);
        // Tabs can have come or gone meanwhile.
        self.stored.tabs =
            drag.before.into_iter().filter_map(|tab| now.iter().find(|cur| cur.id == tab.id).cloned()).collect();
        let new =
            now.into_iter().filter(|tab| !self.stored.tabs.iter().any(|kept| kept.id == tab.id)).collect::<Vec<_>>();
        self.stored.tabs.extend(new);
        self.sync_sidebar_from_tabs();
        true
    }

    /// `front` is the color of the tab that is in front.
    #[allow(clippy::too_many_arguments)]
    fn tab(
        &self,
        ui: &mut Ui,
        left: f32,
        closes: bool,
        tab_id: &str,
        project: &str,
        name: &str,
        tooltip: &str,
        waiting: usize,
        front: Option<Color32>,
    ) -> (Response, f32) {
        let active = front.is_some();
        let painter = &ui.painter().clone();
        let text = sm(TEXT).weight(600.0).lay(painter, name, 240.0);
        let (icon, before, after) = if closes { (20.0, 10.0, 6.0) } else { (16.0, 8.0, 4.0) };
        let count = sm(theme::WARNING_TEXT).size(10.0, 10.0).weight(500.0).lay(painter, &waiting.to_string(), 40.0);
        let badge = if waiting > 0 { (count.size().x + 8.0).max(16.0) + 6.0 } else { 0.0 };
        let end = if closes { 26.0 } else { 10.0 };
        let width = before + icon + after + text.size().x + badge + end;
        let rect = Rect::from_min_size(pos2(left, 8.5), vec2(width, 28.0));
        let sense = if closes { Sense::click_and_drag() } else { Sense::click() };
        let response = ui.interact(rect, ui.scope_id().with(("tab", tab_id)), sense);
        let near = response.hovered() || ui.rect_contains_pointer(rect);
        if let Some(color) = front {
            theme::fill(painter, rect, 8.0, color);
        } else if near {
            theme::fill(painter, rect, 8.0, theme::HOVER);
        }
        let mut faded = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        if !active && !near {
            faded.set_opacity(0.75);
        }
        let painter = faded.painter();
        self.project_icon(&faded, square(left + before, 22.5 - icon / 2.0, icon), project);
        let mut x = left + before + icon + after;
        painter.galley(pos2(x, 12.5), text.clone(), TEXT);
        x += text.size().x + 6.0;
        if waiting > 0 {
            let badge = Rect::from_min_size(pos2(x, 14.5), vec2(badge - 6.0, 16.0));
            theme::fill(painter, badge, 4.0, tint(theme::WARNING, 0.16));
            painter.galley(badge.center() - count.size() / 2.0, count, theme::WARNING_TEXT);
        }
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, enabled, active, name));
        let mut tip = tooltip.to_owned();
        if response.hovered() && !self.stored.tabs.is_empty() {
            let keys = self.tab_keys();
            if !keys.is_empty() {
                tip.push_str(&format!("\n{keys} switch tabs"));
            }
        }
        (response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip), width)
    }

    fn tab_keys(&self) -> String {
        let back = self.shortcuts.label("project.previous");
        let next = self.shortcuts.label("project.next");
        [back, next].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" / ")
    }

    /// Closes a specific project tab by its tab id and remembers it for Ctrl+Shift+T.
    pub fn close_tab_by_id(&mut self, tab_id: &str) {
        let Some(place) = self.stored.tabs.iter().position(|tab| tab.id == tab_id) else { return };
        let mut removed = self.stored.tabs.remove(place);
        if self.stored.active.as_deref() == Some(tab_id) {
            removed.thread.clone_from(&self.open);
            let next =
                self.stored.tabs.get(place.min(self.stored.tabs.len().saturating_sub(1))).map(|tab| tab.id.clone());
            // The page of a new tab stays in front.
            let choosing = self.choosing;
            self.show_tab(next);
            self.choosing = choosing;
        }
        self.closed_tabs.push((place, removed));
        if self.closed_tabs.len() > 20 {
            self.closed_tabs.remove(0);
        }
    }

    /// Closes a tab matching `project_or_id` (by tab id first, then by project id).
    #[cfg(test)]
    pub fn close_tab(&mut self, project_or_id: &str) {
        if let Some(id) = self
            .stored
            .tabs
            .iter()
            .find(|tab| tab.id == project_or_id)
            .or_else(|| self.stored.tabs.iter().find(|tab| tab.project == project_or_id))
            .map(|tab| tab.id.clone())
        {
            self.close_tab_by_id(&id);
        }
    }

    /// Closes all tabs belonging to `project` (used when a project is removed).
    pub fn close_all_tabs_of_project(&mut self, project: &str) {
        let ids: Vec<String> =
            self.stored.tabs.iter().filter(|tab| tab.project == project).map(|tab| tab.id.clone()).collect();
        for id in ids {
            self.close_tab_by_id(&id);
        }
        self.closed_tabs.retain(|(_, tab)| tab.project != project);
    }

    /// Reopens the most recently closed project tab in this window.
    pub fn reopen_closed_tab(&mut self) -> bool {
        while let Some((place, mut tab)) = self.closed_tabs.pop() {
            if self.shell.project(&tab.project).is_none() {
                continue;
            }
            if self.stored.tab(&tab.id).is_some() {
                tab.id = crate::app::new_id();
            }
            let id = tab.id.clone();
            let at = place.min(self.stored.tabs.len());
            self.stored.tabs.insert(at, tab);
            self.show_tab(Some(id));
            return true;
        }
        false
    }

    pub fn close_other_tabs(&mut self, tab_id: &str) {
        let keep = self
            .stored
            .tabs
            .iter()
            .find(|tab| tab.id == tab_id)
            .or_else(|| self.stored.tabs.iter().find(|tab| tab.project == tab_id))
            .map(|tab| tab.id.clone());
        let Some(keep) = keep else { return };
        self.stored.tabs.retain(|tab| tab.id == keep);
        self.show_tab(Some(keep));
    }

    /// A new tab, which asks which project it is for.
    pub fn new_tab(&mut self) {
        if self.shell.projects.iter().any(|it| it.archived_at.is_none() && !self.is_laptop(&it.id)) {
            self.choosing = true;
        } else {
            self.open_add_project();
        }
    }

    /// How many threads of the tabs in this window need the person (deduplicated across duplicate project tabs).
    pub fn waiting_threads(&self) -> usize {
        let mut seen = HashSet::new();
        let laptop = self.laptop.iter().map(String::as_str);
        let projects = self.stored.tabs.iter().map(|tab| tab.project.as_str());
        laptop.chain(projects).filter(|project| seen.insert(*project)).map(|project| self.shell.waiting(project)).sum()
    }

    /// The two ways to a project.
    fn project_menu(&mut self, ui: &mut Ui) {
        ui.set_width(228.0);
        let ways = [
            (icons::FOLDER_OPEN, "Existing project\u{2026}", "project.existing"),
            (icons::FOLDER_PLUS, "Open folder\u{2026}", "project.folder"),
        ];
        for (icon, name, command) in ways {
            if crate::title_menu::line(ui, icon, name, &self.shortcuts.label(command), false)
                && self.run_command(ui, command)
            {
                self.log_command(command, None);
            }
        }
    }

    pub fn header(&mut self, ui: &mut Ui, area: Rect) {
        let Some(project) = self.project_id() else { return };
        // Without room beside the chat this brings the views back.
        let views = !self.viewers.shown() && !self.viewers.tabs.is_empty();
        if self.is_narrow() && (views || self.has_hidden_column()) && !self.is_side {
            let place = square(area.right() - 41.0, area.top() + 12.0, 28.0);
            if icon_control(ui, place, "Show the views", icons::PANEL_RIGHT, 16.0, MUTED)
                .on_hover_text(self.with_keys("Show the views", "rightPanel.toggle"))
                .clicked()
            {
                self.log_command("rightPanel.toggle", None);
                self.viewers.chat_first = false;
                if views {
                    self.viewers.show_empty_or_again();
                }
            }
        }
        let left = area.left();
        self.project_icon(ui, square(left + 20.0, area.top() + 19.0, 14.0), &project);
        let line = area.top() + 16.0;
        let mut x = left + 40.0;
        let name = self.project_name(&project);
        x += sm(MUTED).weight(500.0).within(ui.painter(), pos2(x, line), &name, (area.width() * 0.3).min(240.0)) + 12.0;
        x += sm(MUTED).at(ui.painter(), pos2(x, line), "/") + 12.0;
        // A copy names the thread it came from, and a click goes there.
        let source = self.open_thread().filter(|it| it.lineage.relationship_to_parent.as_deref() == Some("fork"));
        let source = source.filter(|it| !it.lineage.side_chat).and_then(|it| it.lineage.parent_thread_id.as_ref());
        if let Some((id, title)) = source.and_then(|id| Some((id.clone(), self.shell.threads.get(id)?.title.clone()))) {
            let room = area.right() - x - 60.0;
            // The own title is more important where there is little room.
            let shown = if room < 340.0 { "..." } else { &title };
            let words = sm(MUTED).weight(500.0).lay(ui.painter(), shown, (room * 0.4).min(240.0));
            let place = Rect::from_min_size(pos2(x, line), words.size());
            let response = ui.interact(place, ui.scope_id().with("source"), Sense::click());
            let color = if response.hovered() { TEXT } else { MUTED };
            ui.painter().galley_with_override_text_color(place.min, words, color);
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.on_hover_text(format!("Forked from {title}")).clicked() {
                self.go_to_thread(&id);
            }
            x = place.right() + 12.0;
            x += sm(MUTED).at(ui.painter(), pos2(x, line), "/") + 12.0;
        }
        self.thread_title(ui, pos2(x, line), area.right() - x - 60.0);
    }

    /// The bottom bar, right of the thread list and black in every project. The light of each button has as much room beside it as
    /// above and below.
    pub fn footer(&mut self, ui: &mut Ui, area: Rect) {
        let painter = &ui.painter().clone();
        theme::fill(painter, area, 0.0, theme::SURFACE);
        theme::rule(painter, area.left(), area.right(), area.top(), theme::BORDER);
        let line = area.top() + 11.5;
        let (left, right) = (area.left() + BESIDE, area.right() - BESIDE - 8.0);
        let limits = self.plan_left(painter, right, line);
        let end = self.meters(ui, left, line, limits - 16.0);
        self.plan_button(ui, right, line, end + 16.0);
    }
}

/// How wide the tab of a project is with its cross.
fn tab_width(painter: &egui::Painter, name: &str, waiting: usize) -> f32 {
    let text = sm(TEXT).weight(600.0).lay(painter, name, 240.0).size().x;
    let count = sm(TEXT).size(10.0, 10.0).weight(500.0).lay(painter, &waiting.to_string(), 40.0).size().x;
    let badge = if waiting > 0 { (count + 8.0).max(16.0) + 6.0 } else { 0.0 };
    36.0 + text + badge + 26.0
}

pub fn menu_label(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    xs(MUTED).weight(500.0).within(ui.painter(), rect.min + vec2(8.0, 6.0), text, rect.width() - 16.0);
}

/// One line of a menu. Without an icon its place stays empty for a picture.
pub fn menu_item(ui: &mut Ui, icon: Option<Icon>, text: &str) -> Response {
    menu_choice(ui, icon, text, false)
}

/// The same for one of several of which one is chosen.
pub fn menu_choice(ui: &mut Ui, icon: Option<Icon>, text: &str, chosen: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let response = crate::keyboard::line(ui, response);
    crate::keyboard::named(ui, &response, text);
    let lit = chosen || response.hovered();
    menu_words(ui, rect, icon, text, lit);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(text)
}

/// What stands in a line of a menu.
pub fn menu_words(ui: &Ui, rect: Rect, icon: Option<Icon>, text: &str, lit: bool) {
    theme::row(ui.painter(), rect, 8.0, lit);
    if let Some(icon) = icon {
        icon.at(ui.painter(), rect.min + vec2(8.0, 7.0), 16.0, theme::row_icon(lit));
    }
    sm(TEXT).within(ui.painter(), rect.min + vec2(32.0, 5.0), text, rect.width() - 40.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Key, Modifiers};

    fn named(title: &str) -> Project {
        Project { title: title.into(), ..Project::default() }
    }

    #[test]
    fn a_new_tab_covers_the_active_one_until_it_has_a_project() {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let ctx = app.ctx.clone();
        let draw = |app: &mut App, key: Option<(Key, Modifiers)>| {
            let event = |(key, modifiers)| egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers,
            };
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0)));
            let input =
                egui::RawInput { screen_rect, events: key.map(event).into_iter().collect(), ..Default::default() };
            ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        app.close_tab("q");
        draw(&mut app, None);
        draw(&mut app, Some((Key::T, Modifiers::CTRL)));
        assert!(app.choosing && app.new_project.is_none());
        draw(&mut app, None);
        draw(&mut app, Some((Key::Escape, Modifiers::NONE)));
        assert_eq!((app.choosing, app.open.as_deref()), (false, Some("a")), "Escape goes back to the thread");
        draw(&mut app, Some((Key::T, Modifiers::CTRL)));
        draw(&mut app, None);
        draw(&mut app, None);
        // The first project has the keyboard.
        draw(&mut app, Some((Key::Enter, Modifiers::NONE)));
        assert_eq!((app.choosing, app.stored.active_project()), (false, Some("p")));
        assert_eq!(app.stored.tab_projects(), ["p", "p"]);
        let first_id = app.stored.tabs[0].id.clone();
        app.close_other_tabs(&first_id);
        assert_eq!(
            (app.stored.tab_projects().as_slice(), app.stored.active_project()),
            (["p".to_owned()].as_slice(), Some("p"))
        );
    }

    /// Draws the window with these events, and gives the places of the project tabs.
    fn drawn(app: &mut App, time: &mut f64, events: Vec<egui::Event>) -> Vec<Rect> {
        *time += 0.3;
        let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0)));
        let input = egui::RawInput { screen_rect, events, time: Some(*time), ..Default::default() };
        let ctx = app.ctx.clone();
        let mut places = Vec::new();
        ctx.run_ui(input, |ui| {
            app.window(ui);
            let mut left = 46.0 + 38.0 + sm(TEXT).weight(600.0).lay(ui.painter(), HOME, 240.0).size().x + 4.0;
            for tab in &app.stored.tabs {
                let width = tab_width(ui.painter(), &app.tab_label(&tab.id), 0);
                places.push(Rect::from_min_size(pos2(left, 8.5), vec2(width, 28.0)));
                left += width + 4.0;
            }
        })
        .textures_delta
        .clear();
        places
    }

    fn press(pos: egui::Pos2, button: egui::PointerButton, pressed: bool) -> Vec<egui::Event> {
        let modifiers = Modifiers::NONE;
        vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton { pos, button, pressed, modifiers }]
    }

    fn tabs_app() -> App {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let first = app.shell.projects[0].clone();
        for id in ["r", "s"] {
            let title = format!("project {id}");
            app.shell.projects.push(Project { id: id.into(), title, ..first.clone() });
        }
        app.stored.tabs = ["p", "q", "r", "s"].map(ProjectTab::of).to_vec();
        app.stored.set_draft("a", "not sent".into());
        app
    }

    #[test]
    fn a_tab_closes_with_its_cross_and_with_a_middle_click_anywhere_on_it() {
        use egui::PointerButton::{Middle, Primary};
        // From the left end of the tab, or from its right end.
        for (button, from_right, x) in [
            (Primary, true, 12.0),
            (Middle, true, 12.0),
            (Middle, true, 2.0),
            (Middle, false, 4.0),
            (Middle, false, 40.0),
        ] {
            let (mut app, mut time) = (tabs_app(), 0.0);
            let threads = app.shell.threads.len();
            let first = drawn(&mut app, &mut time, Vec::new())[0];
            let x = if from_right { first.right() - x } else { first.left() + x };
            let at = pos2(x, 22.0);
            drawn(&mut app, &mut time, vec![egui::Event::PointerMoved(at)]);
            drawn(&mut app, &mut time, press(at, button, true));
            drawn(&mut app, &mut time, press(at, button, false));
            assert_eq!((app.stored.tabs.len(), app.stored.active_project()), (3, Some("q")), "{button:?} at {x}");
            assert!(!app.stored.has_project("p"));
            assert_eq!((app.shell.threads.len(), app.stored.draft("a")), (threads, "not sent"));
        }
    }

    #[test]
    fn the_last_tab_closes_and_home_stays() {
        let (mut app, mut time) = (tabs_app(), 0.0);
        ["p", "q", "r", "s"].iter().for_each(|tab| app.close_tab(tab));
        app.shell.loaded = true;
        drawn(&mut app, &mut time, Vec::new());
        assert_eq!((app.stored.tabs.len(), app.stored.active.as_deref()), (0, None));
        let at = pos2(70.0, 22.0);
        drawn(&mut app, &mut time, press(at, egui::PointerButton::Middle, true));
        drawn(&mut app, &mut time, press(at, egui::PointerButton::Middle, false));
        assert_eq!(app.stored.active, None);
    }

    #[test]
    fn a_tab_is_moved_with_the_mouse_and_escape_puts_it_back() {
        let primary = egui::PointerButton::Primary;
        for escapes in [false, true] {
            let (mut app, mut time) = (tabs_app(), 0.0);
            let places = drawn(&mut app, &mut time, Vec::new());
            let from = places[0].left_center() + vec2(20.0, 0.0);
            drawn(&mut app, &mut time, press(from, primary, true));
            // A small movement is still a click.
            let mut to = |app: &mut App, x: f32| drawn(app, &mut time, vec![egui::Event::PointerMoved(pos2(x, 26.0))]);
            to(&mut app, from.x + 12.0);
            to(&mut app, from.x + 13.0);
            assert_eq!(app.stored.tab_projects(), ["p", "q", "r", "s"]);
            to(&mut app, places[1].center().x + 24.0);
            to(&mut app, places[1].center().x + 25.0);
            assert_eq!(app.stored.tab_projects(), ["q", "p", "r", "s"]);
            to(&mut app, 1180.0);
            to(&mut app, 1180.0);
            assert_eq!(app.stored.tab_projects(), ["q", "r", "s", "p"]);
            // It never gets before Home.
            to(&mut app, 0.0);
            to(&mut app, 0.0);
            assert_eq!(app.stored.tab_projects(), ["p", "q", "r", "s"]);
            to(&mut app, places[2].center().x + 40.0);
            to(&mut app, places[2].center().x + 40.0);
            assert_eq!(app.stored.tab_projects(), ["q", "r", "p", "s"]);
            if escapes {
                let (key, modifiers) = (Key::Escape, Modifiers::NONE);
                let key = egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
                drawn(&mut app, &mut time, vec![key]);
            }
            drawn(&mut app, &mut time, press(pos2(500.0, 26.0), primary, false));
            drawn(&mut app, &mut time, Vec::new());
            let wanted = if escapes { ["p", "q", "r", "s"] } else { ["q", "r", "p", "s"] };
            assert_eq!(
                (app.stored.tab_projects().as_slice(), app.tab_drag.is_none()),
                (&wanted.map(str::to_owned)[..], true)
            );
        }
    }

    #[test]
    fn duplicate_project_tabs_are_numbered_and_keep_independent_drafts() {
        let (mut app, _wire) = crate::app::fake::window();
        app.stored.set_draft(&app.draft_key(), "draft in tab 1".into());
        let dup_id = app.duplicate_tab("p").unwrap();
        assert_eq!(app.tab_label("p"), "p");
        assert_eq!(app.tab_label(&dup_id), "p (2)");
        assert_eq!(app.stored.draft(&app.draft_key()), "");
        app.stored.set_draft(&app.draft_key(), "draft in tab 2".into());
        app.show_tab(Some("p".into()));
        assert_eq!(app.stored.draft(&app.draft_key()), "draft in tab 1");
        app.show_tab(Some(dup_id.clone()));
        assert_eq!(app.stored.draft(&app.draft_key()), "draft in tab 2");
        // Closing tab 1 promotes tab 2 to the unnumbered label and Ctrl+Shift+T reopens tab 1.
        app.close_tab_by_id("p");
        assert_eq!(app.tab_label(&dup_id), "p");
        assert!(app.reopen_closed_tab());
        assert_eq!(app.tab_label("p"), "p");
        assert_eq!(app.tab_label(&dup_id), "p (2)");
    }

    #[test]
    fn words_and_icons_can_be_read_on_every_bar_and_each_bar_stands_apart() {
        use theme::{FOR_ICONS, FOR_WORDS, contrast, readable};
        let colors = theme::PROJECT_COLORS.map(|(name, color, _)| (name, Shades::of(color)));
        for (name, shades) in colors.into_iter().chain([("no project", Shades::GRAY)]) {
            let near = |ground: Color32| ground.blend(theme::HOVER);
            let mut pairs = vec![(TEXT, shades.front), (TEXT, near(shades.front)), (TEXT, shades.on)];
            pairs.push((readable(MUTED, shades.on, FOR_WORDS), shades.on));
            for ground in [shades.band, near(shades.band)] {
                pairs.extend([TEXT, MUTED, theme::ERROR_TEXT].map(|color| (color, ground)));
            }
            for (color, ground) in pairs {
                let found = contrast(color, ground);
                assert!(found >= FOR_WORDS, "{name}: words {color:?} on {ground:?}: {found}");
            }
            let dim = |ground: Color32| ground.blend(tint(TEXT, 0.6));
            let mut signs = vec![(dim(shades.front), shades.front), (dim(shades.band), shades.band)];
            signs.push((shades.on.blend(tint(TEXT, 0.8)), shades.on));
            signs.push((readable(theme::ICON, shades.on, FOR_ICONS), shades.on));
            for ground in [shades.band, near(shades.band)] {
                signs.extend([theme::ICON, theme::SUCCESS, theme::WARNING_TEXT].map(|color| (color, ground)));
                signs.extend([0.0, 50.0, 100.0].map(|used| (crate::limits::color(used), ground)));
                signs.push((readable(theme::ERROR, near(shades.band), FOR_ICONS), ground));
            }
            for (color, ground) in signs {
                let found = contrast(color, ground);
                assert!(found >= FOR_ICONS, "{name}: a sign {color:?} on {ground:?}: {found}");
            }
            for (one, other) in [(shades.strip, shades.band), (shades.band, CANVAS), (shades.band_line, shades.band)] {
                assert!(contrast(one, other) > 1.14, "{name}: {one:?} beside {other:?}");
            }
        }
    }

    /// The filled places of a picture of the window, without the round corners.
    fn fills(app: &mut App, size: Vec2) -> Vec<(Rect, Color32)> {
        let ctx = app.ctx.clone();
        let mut found = Vec::new();
        for step in 0..6 {
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, size));
            let time = Some(ctx.input(|input| input.time) + if step == 0 { 1.0 } else { 0.3 });
            let mut output =
                ctx.run_ui(egui::RawInput { screen_rect, time, ..Default::default() }, |ui| app.window(ui));
            output.textures_delta.clear();
            let shapes = output.shapes.into_iter().filter_map(|it| match it.shape {
                egui::Shape::Rect(shape) => Some((shape.rect, shape.fill)),
                _ => None,
            });
            found = shapes.collect();
        }
        found
    }

    #[test]
    fn the_open_view_has_the_color_of_the_open_project_and_the_band_is_as_wide_as_the_window() {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let size = vec2(1200.0, 800.0);
        app.open_view(crate::viewers::View::File("a.rs".into()));
        for project in [Some("p"), Some("q"), None] {
            if project == Some("q") {
                app.show_project(Some("q".into()));
                app.open_view(crate::viewers::View::File("a.rs".into()));
            } else if project.is_none() {
                app.show_project(None);
            }
            let shades = app.shades();
            let fills = fills(&mut app, size);
            let band = Rect::from_min_size(pos2(0.0, crate::app::BAR), vec2(1200.0, HEADER));
            assert!(fills.contains(&(band, shades.band)), "{project:?}");
            let line = Rect::from_min_max(pos2(0.0, band.bottom() - 1.0), band.max);
            assert!(fills.contains(&(line, shades.band_line)));
            let foot = Rect::from_min_max(pos2(crate::app::SIDEBAR, 800.0 - crate::app::FOOTER), size.to_pos2());
            assert!(fills.contains(&(foot, theme::SURFACE)), "the bottom bar has no color: {project:?}");
            assert!(fills.contains(&(foot.with_max_y(foot.top() + 1.0), theme::BORDER)));
            let Some(project) = project else {
                assert_eq!(shades, Shades::GRAY);
                continue;
            };
            let color = front_fill(app.project_color(app.shell.project(project).unwrap()));
            let within = |place: Rect| {
                fills
                    .iter()
                    .filter(|(it, fill)| place.contains_rect(*it) && *fill == color && it.height() > 20.0)
                    .count()
            };
            let strip = band.translate(vec2(0.0, -crate::app::BAR)).with_max_y(crate::app::BAR);
            assert!(within(strip) >= 1, "the open project");
            assert_eq!(within(band), 1, "the open file");
        }
    }

    #[test]
    fn a_project_gets_the_letters_and_color_of_the_web_app() {
        assert_eq!(identity(&named("demo-app")), (theme::rgb(0xa684ff), "DA".into()));
        assert_eq!(identity(&named("notes")), (theme::rgb(0xff6467), "NS".into()));
        assert_eq!(monogram("web2 app"), "W2");
        assert_eq!(monogram("--"), "PR");
    }
}
