//! What is around a web page: the address field with its buttons, the menu, the start page, what is said
//! when a page cannot load, and the field for finding words in it.

use crate::addresses;
use crate::app::{App, HEADER};
use crate::bar::{icon_button, icon_control, square, tab_cross};
use crate::browser::{DEFAULT, INCOGNITO, Tab};
use crate::composer::{button, take_shortcut};
use crate::covers;
use crate::keyboard::{field_id, pressed_in};
use crate::log::Area;
use crate::motion;
use crate::peek::Keyed;
use crate::reader::Hint;
use crate::strip::Strip;
#[cfg(not(windows))]
use crate::theme::rgb;
use crate::theme::{self, Icon, icons, sm, tint, xs};
use crate::title_menu;
use crate::viewers::View;
use crate::webview::Action;
use eframe::egui::{
    self, Color32, Key, Modifiers, Painter, Rect, Response, Sense, Stroke, StrokeKind, TextureHandle, Ui, pos2, vec2,
};

fn select_all(ui: &Ui, edit: &Response, text: &str) {
    let mut state = egui::TextEdit::load_state(ui.ctx(), edit.id).unwrap_or_default();
    let start = egui::text::CCursor::new(0);
    let end = egui::text::CCursor::new(text.chars().count());
    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(start, end)));
    state.store(ui.ctx(), edit.id);
}

/// How long the zoom is shown after it changed.
const ZOOM_SHOWN: f64 = 1.5;

/// What a person reads for the names that Chromium has.
fn said(reason: &str) -> &str {
    match reason {
        "ERR_NAME_NOT_RESOLVED" => "DNS address could not be found",
        "ERR_CONNECTION_REFUSED" => "Connection refused",
        "ERR_CONNECTION_RESET" => "Connection was reset",
        "ERR_CONNECTION_TIMED_OUT" => "Connection timed out",
        "ERR_INTERNET_DISCONNECTED" => "No internet connection",
        "ERR_CERT_COMMON_NAME_INVALID" => "Certificate hostname mismatch",
        "ERR_CERT_DATE_INVALID" => "Certificate is expired or not yet valid",
        "ERR_TOO_MANY_REDIRECTS" => "Too many redirects",
        reason => reason,
    }
}

/// How much of the line is there after this time: fast at first, and never whole while the page loads.
fn progress(seconds: f64) -> f32 {
    (0.9 - 0.86 * (-seconds / 0.9).exp()) as f32
}

/// The icon of a page, or a globe.
pub fn draw_icon(painter: &Painter, rect: Rect, icon: Option<&TextureHandle>, color: Color32) {
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    match icon {
        Some(icon) => drop(painter.image(icon.id(), rect, whole, Color32::WHITE)),
        None => icons::GLOBE.draw(painter, rect.center(), rect.width(), color),
    }
}

/// A button that does nothing and is dim while there is nothing to do.
fn small_button(ui: &Ui, rect: Rect, name: &str, icon: Icon, on: bool, hint: &str) -> bool {
    if !on {
        icon.draw(ui.painter(), rect.center(), 14.0, tint(theme::text(), 0.4));
        ui.interact(rect, ui.scope_id().with(("disabled browser button", name)), Sense::hover()).hint(hint);
        return false;
    }
    icon_control(ui, rect, name, icon, 14.0, theme::text()).hint(hint).clicked()
}

fn line(ui: &mut Ui, text: &str, keys: &str, on: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    let response = crate::keyboard::line(ui, response);
    crate::keyboard::named(ui, &response, text);
    let lit = on && response.hovered();
    theme::row(ui.painter(), rect, 8.0, lit);
    let color = if on { theme::text() } else { tint(theme::text(), 0.64) };
    sm(color).within(ui.painter(), rect.min + vec2(8.0, 4.0), text, rect.width() - 16.0);
    let hint = crate::shortcuts::key_hint(text, keys);
    let keys = xs(theme::row_small(lit)).lay(ui.painter(), keys, 100.0);
    ui.painter().galley(pos2(rect.right() - 8.0 - keys.size().x, rect.top() + 6.0), keys, theme::muted());
    let clicked = response.clicked();
    let response = response.hint(hint);
    if on {
        response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    on && clicked
}

fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    theme::rule(ui.painter(), rect.left() + 8.0, rect.right() - 8.0, rect.top() + 4.0, theme::border());
}

impl App {
    pub fn page_name(&self, id: &str) -> String {
        self.browser.tabs.get(id).map_or("Browser".into(), Tab::name)
    }

    /// Whether the browser header should glow because focus is currently inside the browser.
    pub fn browser_header_lit(&self, ctx: &egui::Context) -> bool {
        self.is_in_browser() && !self.is_covered(ctx)
    }

    /// The dedicated browser panel in `area`, with its own tabs on top, persistent across threads and projects.
    pub fn browser_panel(&mut self, ui: &mut Ui, area: Rect) {
        if crate::look::current().old_chrome {
            self.old_browser_panel(ui, area);
            return;
        }
        let painter = ui.painter().clone();
        crate::scene::page(&painter, area.with_min_y(area.top() + HEADER));
        let Some(mut head) = self.panel_head(ui, area, true) else { return };
        if self.browser.order.len() > 1 {
            if !self.page_tabs(ui, area.with_min_y(head)) {
                return;
            }
            head += crate::viewers::TABS;
        }
        if let Some(id) = self.browser.order.get(self.browser.active_tab).cloned() {
            self.page_view(ui, area.with_min_y(head), &id);
        }
        // A box with the keyboard, such as the address, has its own ring.
        let focused = self.browser_header_lit(ui.ctx()) && ui.memory(|memory| memory.focused().is_none());
        let lit = motion::shows(ui.ctx(), ui.scope_id().with("browser glow"), focused, motion::COLORS);
        if lit > 0.0 {
            let stroke = Stroke::new(2.0, tint(theme::focus_line(), lit));
            ui.painter().rect_stroke(area, 0.0, stroke, StrokeKind::Inside);
        }
    }

    pub fn new_page_button(&mut self, ui: &mut Ui, place: Rect) {
        let plus = icon_control(ui, place, "New browser tab", icons::PLUS, 16.0, theme::muted()).keys(
            self,
            "New browser tab",
            "preview.newTab",
        );
        if plus.clicked() {
            self.open_page_tab("", DEFAULT);
        }
        let profiles = egui::Popup::context_menu(&plus).frame(title_menu::frame());
        profiles.show(|ui| {
            ui.set_width(200.0);
            self.profile_lines(ui);
        });
    }

    /// Browser pages sit in the heading bar, with the panel buttons at the right, as they used to.
    fn old_browser_panel(&mut self, ui: &mut Ui, area: Rect) {
        let painter = ui.painter().clone();
        theme::fill(&painter, area.with_min_y(area.top() + HEADER), 0.0, theme::canvas());
        let shades = self.shades();
        // A little taller than the old 24, so the name and the cross are not against the edge.
        let top = area.top() + 12.0;
        let room = Rect::from_min_max(pos2(area.left() + 8.0, top), pos2(area.right() - 141.0, top + 28.0));
        let strip = Strip::begin(ui, "browser tabs", room);
        let mut left = strip.left();
        let (mut front, mut closes, mut opens) = (None, None, None);
        for (place, id) in self.browser.order.clone().into_iter().enumerate() {
            let name = self.page_name(&id);
            let sounds = self.browser.tabs.get(&id).is_some_and(|tab| tab.audible);
            let start = if sounds { 40.0 } else { 24.0 };
            let most = 144.0 - start - 30.0;
            let words = xs(theme::text()).lay(&painter, &name, most);
            let on = place == self.browser.active_tab;
            let tab = Rect::from_min_size(pos2(left, top), vec2(start + words.size().x + 30.0, 28.0));
            let response = ui.interact(tab, ui.scope_id().with(("browser tab", place)), Sense::click());
            let near = ui.rect_contains_pointer(tab);
            if on || near {
                theme::fill(&painter, tab, 8.0, if on { shades.front } else { theme::hover() });
            }
            if on {
                front = Some((place, tab));
            }
            let color = if on || near { theme::text() } else { theme::muted() };
            self.page_tab_icon(&painter, square(tab.left() + 8.0, tab.top() + 8.0, 12.0), &id, color);
            painter.galley_with_override_text_color(tab.min + vec2(start, 6.0), words, color);
            let close = format!("Close {name}");
            let cross = tab_cross(ui, tab, ("browser tab", place), &close, color);
            let cross = if on { cross.keys(self, &close, "rightPanel.close") } else { cross.hint(close) };
            let response = response.hint(&name);
            if response.middle_clicked() || cross.middle_clicked() || cross.clicked() {
                closes = Some(place);
            } else if response.clicked() {
                opens = Some(place);
            }
            left = tab.right() + 4.0;
            if sounds {
                self.sound_button(ui, square(tab.left() + 22.0, top + 6.0, 16.0), &id);
            }
            let menu = egui::Popup::context_menu(&response).frame(title_menu::frame());
            menu.show(|ui| self.page_tab_menu(ui, place, &id));
        }
        let left = strip.end(ui, left, front);
        if let Some(place) = opens {
            self.select_browser_tab(place);
        }
        if let Some(place) = closes {
            if place == self.browser.active_tab {
                self.log_command("rightPanel.close", None);
            }
            self.close_browser_tab(place);
            return;
        }
        if !self.browser_shown() {
            return;
        }
        let painter = ui.painter().clone();
        let plus =
            icon_control(ui, square(left, top + 2.0, 24.0), "New browser tab", icons::PLUS, 14.0, theme::muted()).keys(
                self,
                "New browser tab",
                "preview.newTab",
            );
        if plus.clicked() {
            self.open_page_tab("", DEFAULT);
        }
        let profiles = egui::Popup::context_menu(&plus).frame(title_menu::frame());
        profiles.show(|ui| {
            ui.set_width(200.0);
            self.profile_lines(ui);
        });
        let right = area.right();
        let full = self.browser.full || self.is_narrow();
        let narrow = self.is_narrow();
        for (from_right, name, icon, on, command) in [
            (105.0, "Show or hide the chat", icons::MESSAGE_SQUARE, !full, "layout.chat"),
            (73.0, "Full width", icons::MAXIMIZE_2, full, "rightPanel.toggleMaximized"),
            (41.0, "Hide the browser", icons::PANEL_LEFT_CLOSE, true, "preview.toggle"),
        ] {
            if narrow && icon == icons::MAXIMIZE_2 {
                continue;
            }
            let place = square(
                right - from_right + if narrow && from_right > 100.0 { 32.0 } else { 0.0 },
                area.top() + 12.0,
                28.0,
            );
            if on {
                theme::fill(&painter, place, 8.0, shades.on);
            }
            if icon_control(ui, place, name, icon, 16.0, tint(theme::text(), 0.8)).keys(self, name, command).clicked() {
                if icon == icons::PANEL_LEFT_CLOSE {
                    self.log_command("preview.toggle", None);
                    self.hide_browser();
                    return;
                }
                self.log_command("rightPanel.toggleMaximized", None);
                if self.browser.full || narrow {
                    self.uncover_chat();
                } else {
                    self.browser.full = true;
                    self.viewers.full = false;
                }
            }
        }
        let below = area.with_min_y(area.top() + HEADER);
        if let Some(id) = self.browser.order.get(self.browser.active_tab).cloned() {
            self.page_view(ui, below, &id);
        }
        let focused = self.browser_header_lit(ui.ctx()) && ui.memory(|memory| memory.focused().is_none());
        let lit = motion::shows(ui.ctx(), ui.scope_id().with("browser glow"), focused, motion::COLORS);
        if lit > 0.0 {
            let stroke = Stroke::new(2.0, tint(theme::focus_line(), lit));
            ui.painter().rect_stroke(area, 0.0, stroke, StrokeKind::Inside);
        }
    }

    /// The pages of the browser, once there are several. Gives whether they are all still there.
    fn page_tabs(&mut self, ui: &mut Ui, area: Rect) -> bool {
        let shades = self.shades();
        let top = area.top() + 5.0;
        let room = Rect::from_min_max(pos2(area.left() + 12.0, top), pos2(area.right() - 12.0, top + 24.0));
        let strip = Strip::begin(ui, "browser tabs", room);
        let painter = ui.painter().clone();
        let start = pos2(strip.left(), top);
        let mut left = start.x;
        let under = painter.add(egui::Shape::Noop);
        let (mut front, mut closes, mut opens) = (None, None, None);
        for (place, id) in self.browser.order.clone().into_iter().enumerate() {
            let name = self.page_name(&id);
            let sounds = self.browser.tabs.get(&id).is_some_and(|tab| tab.audible);
            // The icon, perhaps the loudspeaker, the name and the cross share 144 points.
            let start = if sounds { 40.0 } else { 22.0 };
            let most = 144.0 - start - 22.0;
            let words = xs(theme::text()).lay(&painter, &name, most);
            let on = place == self.browser.active_tab;
            let tab = Rect::from_min_size(pos2(left, top), vec2(start + words.size().x + 22.0, 24.0));
            let response = ui.interact(tab, ui.scope_id().with(("browser tab", place)), Sense::click());
            let near = ui.rect_contains_pointer(tab);
            if near && !on {
                theme::fill(&painter, tab, 8.0, theme::hover());
            }
            if on {
                front = Some((place, tab));
            }
            let color = if on || near { theme::text() } else { theme::muted() };
            self.page_tab_icon(&painter, square(tab.left() + 6.0, tab.top() + 6.0, 12.0), &id, color);
            painter.galley_with_override_text_color(tab.min + vec2(start, 4.0), words, color);
            let close = format!("Close {name}");
            let cross = tab_cross(ui, tab, ("browser tab", place), &close, color);
            let cross = if on { cross.keys(self, &close, "rightPanel.close") } else { cross.hint(close) };
            let response = response.hint(&name);
            if response.middle_clicked() || cross.middle_clicked() || cross.clicked() {
                closes = Some(place);
            } else if response.clicked() {
                opens = Some(place);
            }
            left = tab.right() + 4.0;
            if sounds {
                self.sound_button(ui, square(tab.left() + 22.0, top + 4.0, 16.0), &id);
            }
            let menu = egui::Popup::context_menu(&response).frame(title_menu::frame());
            menu.show(|ui| self.page_tab_menu(ui, place, &id));
        }
        if let Some((_, tab)) = front {
            let mark = motion::glide(ui, ui.scope_id().with("page in front"), start, tab);
            motion::lay_under(ui, under, |painter| theme::fill(painter, mark, 8.0, shades.front));
        }
        strip.end(ui, left, front);
        if let Some(place) = opens {
            self.select_browser_tab(place);
        }
        if let Some(place) = closes {
            if place == self.browser.active_tab {
                self.log_command("rightPanel.close", None);
            }
            self.close_browser_tab(place);
            return false;
        }
        true
    }

    /// The browser in `area`, below its tabs.
    pub fn page_view(&mut self, ui: &mut Ui, area: Rect, id: &str) {
        let Some(tab) = self.browser.tabs.get(id) else { return };
        let (toolbar, mut body) = area.split_top_bottom_at_y(area.top() + 44.0);
        let row = Rect::from_min_size(toolbar.min + vec2(0.0, 8.0), vec2(toolbar.width(), 28.0));
        let (loading, since, url) = (tab.loading, tab.since, tab.url.clone());
        let (is_empty, failed, gone) = (url.is_empty(), tab.failed.clone(), tab.gone.clone());
        theme::rule(ui.painter(), toolbar.left(), toolbar.right(), toolbar.bottom() - 1.0, theme::border());
        self.address_row(ui, row, id);
        if loading {
            let time = ui.input(|input| input.time) - since;
            let bar = Rect::from_min_size(
                pos2(toolbar.left(), toolbar.bottom() - 2.0),
                vec2(toolbar.width() * progress(time), 2.0),
            );
            theme::fill(ui.painter(), bar, 1.0, theme::primary());
            // It stands still after some seconds, so that a slow page does not keep the window drawing.
            if time < 5.3 {
                ui.request_repaint_after(std::time::Duration::from_millis(50));
            }
        }
        if self.browser.tabs.get(id).is_some_and(|tab| !tab.wanted.is_empty()) {
            let (question, rest) = body.split_top_bottom_at_y(body.top() + 44.0);
            self.download_row(ui, question, id);
            body = rest;
        }
        if is_empty {
            self.start_page(ui, body, id);
        } else if let Some(reason) = gone {
            let words = format!("The page is not there. {reason}");
            self.no_page(ui, body, id, "This page can\u{2019}t be shown", &words, None);
        } else if let Some(reason) = failed {
            let host = addresses::host(&url).unwrap_or(url);
            let words = format!("{host}: {}.", said(&reason));
            self.no_page(ui, body, id, "This site can\u{2019}t be reached", &words, Some(&reason));
        } else {
            self.page_place(ui, body, id);
        }
    }

    fn page_place(&mut self, ui: &mut Ui, area: Rect, id: &str) {
        let area = if area.width() > 8.0 && area.height() > 8.0 {
            Rect::from_min_max(pos2(area.left() + 2.0, area.top()), pos2(area.right() - 2.0, area.bottom() - 2.0))
        } else {
            area
        };
        self.browser.shown = Some((id.to_owned(), area));
        self.browser.draw_still(ui.painter(), id, area);
        let Some(tab) = self.browser.tabs.get(id) else { return };
        if let Some(picture) = &tab.picture {
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(picture.id(), area, whole, Color32::WHITE);
        }
        #[cfg(not(windows))]
        if let Some(page) = tab.page {
            stand_in(ui, area, page, &tab.name());
        }
        let left = tab.zoomed + ZOOM_SHOWN - ui.input(|input| input.time);
        if left > 0.0 {
            let painter = ui.ctx().layer_painter(covers::layer()).with_clip_rect(area);
            let words = xs(theme::text()).weight(500.0).lay(&painter, &format!("{:.0}%", tab.zoom * 100.0), 80.0);
            let size = words.size() + vec2(20.0, 8.0);
            let place = Rect::from_min_size(area.right_top() + vec2(-12.0 - size.x, 12.0), size);
            theme::float(&painter, place, 12.0);
            painter.galley(place.min + vec2(10.0, 4.0), words, theme::text());
            ui.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
        self.page_find_bar(ui, area, id);
    }

    fn address_row(&mut self, ui: &mut Ui, row: Rect, id: &str) {
        let Some(tab) = self.browser.tabs.get(id) else { return };
        let (back, forward, loading, live) = (tab.can_go_back, tab.can_go_forward, tab.loading, !tab.url.is_empty());
        let (url, profile) = (tab.url.clone(), tab.profile.clone());
        let top = row.top() + 2.0;
        let at = |place: f32| square(row.left() + 8.0 + place * 26.0, top, 24.0);
        self.peek.record(at(0.0), "preview.back");
        if small_button(ui, at(0.0), "Back", icons::ARROW_LEFT, back, &self.with_keys("Back", "preview.back")) {
            self.act_on_page(id, Action::Back);
        }
        self.peek.record(at(1.0), "preview.forward");
        if small_button(
            ui,
            at(1.0),
            "Forward",
            icons::ARROW_RIGHT,
            forward,
            &self.with_keys("Forward", "preview.forward"),
        ) {
            self.act_on_page(id, Action::Forward);
        }
        let (name, icon) = if loading { ("Stop", icons::X) } else { ("Refresh", icons::REFRESH_CW) };
        let hint = if loading { name.to_owned() } else { self.with_keys(name, "preview.refresh") };
        if !loading {
            self.peek.record(at(2.0), "preview.refresh");
        }
        if small_button(ui, at(2.0), name, icon, live, &hint) {
            if !loading {
                self.log_command("preview.refresh", None);
            }
            self.act_on_page(id, if loading { Action::Stop } else { Action::Reload });
        }
        let mut left = at(2.0).right() + 4.0;
        if profile != DEFAULT {
            let names = self.browser_profiles();
            let name = names.iter().find(|(id, _)| *id == profile).map_or("Removed profile", |(_, name)| name);
            let words = xs(theme::text()).weight(500.0).lay(ui.painter(), name, 96.0);
            let badge = Rect::from_min_size(pos2(left, row.top() + 4.0), vec2(words.size().x + 12.0, 20.0));
            theme::fill(ui.painter(), badge, 6.0, theme::composer());
            ui.painter().galley(badge.min + vec2(6.0, 2.0), words, theme::text());
            left = badge.right() + 4.0;
        }
        let menu = square(row.right() - 32.0, top, 24.0);
        let room = menu.left() - 4.0 - left;
        let end = match self.agent_using(id) {
            Some(name) => self.agent_pill(ui, pos2(menu.left() - 4.0, top), room, id, &name),
            None => menu.left() - 4.0,
        };
        self.address_field(ui, Rect::from_min_max(pos2(left, row.top()), pos2(end, row.bottom())), id, &url);
        let more = icon_button(ui, menu, "Preview menu", icons::ELLIPSIS_VERTICAL, 14.0, theme::text());
        egui::Popup::menu(&more)
            .align(egui::RectAlign::BOTTOM_END)
            .gap(6.0)
            .frame(title_menu::frame())
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.page_menu(ui, id));
    }

    fn address_field(&mut self, ui: &mut Ui, field: Rect, id: &str, url: &str) {
        let name = ui.scope_id().with(("address", id));
        let had_focus = ui.memory(|memory| memory.has_focus(name));
        let over = ui.rect_contains_pointer(field);
        let fill = if had_focus || over { theme::composer() } else { theme::code_in_box() };
        theme::fill(ui.painter(), field, 8.0, fill);
        if had_focus {
            theme::outline(ui.painter(), field, 8.0, theme::focus_line());
        }
        let mut text = self.browser.typed.clone().filter(|_| had_focus).unwrap_or_else(|| url.to_owned());
        let bookmarked = !url.is_empty() && self.is_bookmarked(url);
        let shows_link = over && !had_focus && !url.is_empty();
        let shows_star = !had_focus && !url.is_empty() && (bookmarked || over);
        let end = match (shows_link, shows_star) {
            (true, true) => 60.0,
            (true, false) | (false, true) => 34.0,
            (false, false) => 10.0,
        };
        let inside = Rect::from_min_max(field.min + vec2(10.0, 4.0), field.max - vec2(end, 4.0));
        let edit = egui::TextEdit::singleline(&mut text)
            .id(name)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .font(sm(theme::text()).format().font_id);
        let edit = ui.put(inside, edit);
        if text.is_empty() {
            sm(theme::muted()).within(ui.painter(), inside.min, "Search or enter URL", inside.width());
        }
        if !edit.has_focus() && !had_focus && !self.browser.to_address {
            let shown = if text.is_empty() { "Search or enter URL" } else { text.as_str() };
            let used = sm(theme::text()).lay(ui.painter(), shown, inside.width()).size().x;
            crate::bar::keys(
                ui.painter(),
                inside.right(),
                field.center().y,
                inside.width() - used - 12.0,
                &self.shortcuts.label("preview.focusUrl"),
                false,
            );
        }
        let edit = edit.keys(self, "Search or enter URL", "preview.focusUrl");
        let to_address = std::mem::take(&mut self.browser.to_address);
        if to_address {
            edit.request_focus();
            self.area = Area::Browser;
        }
        let (enter, escape) = ui.input(|input| (input.key_pressed(Key::Enter), input.key_pressed(Key::Escape)));
        if to_address || edit.gained_focus() {
            select_all(ui, &edit, &text);
        }
        if edit.has_focus() {
            self.browser.typed = Some(text);
        } else if edit.lost_focus() {
            self.browser.typed = None;
            if enter && !escape && !text.trim().is_empty() {
                self.open_typed(id, &text);
            }
        }
        if shows_star {
            let x = if shows_link { field.right() - 54.0 } else { field.right() - 28.0 };
            let place = square(x, field.top() + 2.0, 24.0);
            let name = if bookmarked { "Remove bookmark" } else { "Bookmark this tab" };
            let color = if bookmarked { theme::primary() } else { theme::muted() };
            if icon_button(ui, place, name, icons::STAR, 14.0, color).hint(name).clicked() {
                let title = self.browser.tabs.get(id).map(|tab| tab.title.clone()).unwrap_or_default();
                self.toggle_bookmark(url, &title);
            }
        }
        if shows_link {
            let place = square(field.right() - 28.0, field.top() + 2.0, 24.0);
            if small_button(ui, place, "Open in system browser", icons::EXTERNAL_LINK, true, "Open in system browser") {
                ui.open_url(egui::OpenUrl::new_tab(url));
            }
        }
    }

    /// Who drives the page, beside the address: a live dot in the color of its project, the agent and its thread,
    /// and a menu with the ways to take the page over. It gets narrower with the panel, and never takes more than
    /// a third of the row. Gives where the address field ends.
    fn agent_pill(&mut self, ui: &mut Ui, right_top: egui::Pos2, room: f32, id: &str, name: &str) -> f32 {
        let thread = self.browser.tabs.get(id).and_then(|tab| tab.thread.clone());
        let color = self.agent_color(thread.as_deref());
        let title = thread.as_deref().and_then(|thread| self.shell.threads.get(thread)).map(|it| it.title.clone());
        let words = match title.as_deref().filter(|title| !title.is_empty()) {
            Some(title) => format!("{name} \u{b7} {title}"),
            None => name.to_owned(),
        };
        let most = (room / 3.0).clamp(36.0, 280.0);
        let shows_words = most >= 96.0;
        let galley = xs(theme::text()).weight(500.0).lay(ui.painter(), &words, most - 44.0);
        let wide = if shows_words { (galley.size().x + 44.0).min(most) } else { 36.0 };
        let pill = Rect::from_min_size(pos2(right_top.x - wide, right_top.y), vec2(wide, 24.0));
        let response = ui.interact(pill, ui.scope_id().with(("agent pill", id)), Sense::click());
        let hint = format!(
            "{name} is using this tab{}",
            title.map(|it| format!(" for \u{201c}{it}\u{201d}")).unwrap_or_default()
        );
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(hint);
        let fill = if response.hovered() { theme::popup_active() } else { theme::composer() };
        theme::fill(ui.painter(), pill, 8.0, fill);
        ui.painter().rect_stroke(pill, 8.0, Stroke::new(1.0, color.gamma_multiply(0.55)), StrokeKind::Inside);
        // A slow pulse says that it is live, without drawing all the time.
        let time = ui.input(|input| input.time);
        let pulse = 0.55 + 0.45 * ((time * 2.4).sin() as f32 * 0.5 + 0.5);
        let dot = pos2(pill.left() + 12.0, pill.center().y);
        ui.painter().circle_filled(dot, 6.0, color.gamma_multiply(0.25 * pulse));
        ui.painter().circle_filled(dot, 3.5, color);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
        if shows_words {
            let inside = pill.width() - 44.0;
            xs(theme::text()).weight(500.0).within(
                ui.painter(),
                pos2(pill.left() + 22.0, pill.top() + 5.0),
                &words,
                inside,
            );
        }
        icons::CHEVRON_DOWN.at(ui.painter(), pos2(pill.right() - 18.0, pill.top() + 6.0), 12.0, theme::muted());
        egui::Popup::menu(&response)
            .align(egui::RectAlign::BOTTOM_END)
            .gap(6.0)
            .frame(title_menu::frame())
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.agent_menu(ui, id, name, thread.as_deref()));
        pill.left() - 4.0
    }

    fn agent_menu(&mut self, ui: &mut Ui, id: &str, name: &str, thread: Option<&str>) {
        ui.set_width(236.0);
        crate::bar::menu_label(ui, &format!("{name} is using this tab"));
        let mut done = false;
        if line(ui, "Take control", "", true) {
            self.take_page_from_agent(id);
            done = true;
        }
        if line(ui, "Open in your own browser", "", true) {
            let ctx = ui.ctx().clone();
            self.open_page_outside(&ctx, id);
            done = true;
        }
        if let Some(thread) = thread {
            divider(ui);
            let outside = self.thread_browses_outside(thread);
            let text = if outside { "Browse in this app for this thread" } else { "Use my browser for this thread" };
            if line(ui, text, "", true) {
                self.set_thread_browser_place(thread, !outside);
                done = true;
            }
        }
        if done {
            ui.close();
        }
    }

    pub fn open_typed(&mut self, id: &str, text: &str) {
        match addresses::typed(text) {
            Some(url) if self.is_own_server(&url) => {
                self.say("This is the address of Slop Factory itself, which the browser does not open.");
            }
            Some(url) => self.go_to_page(id, url),
            None => self.say(format!("Could not open this address. {}", addresses::ONLY_WEB)),
        }
    }

    fn page_menu(&mut self, ui: &mut Ui, id: &str) {
        ui.set_width(232.0);
        let Some(tab) = self.browser.tabs.get(id) else { return };
        let (live, zoom, profile) = (tab.is_live(), tab.zoom, tab.profile.clone());
        let mut done = false;
        if line(ui, "Find on page", &self.shortcuts.label("preview.find"), live) {
            self.log_command("preview.find", None);
            done = self.page_command("preview.find");
        }
        if line(ui, "Hard reload", &self.shortcuts.label("preview.hardReload"), live) {
            done = self.page_command("preview.hardReload");
        }
        for (text, command, page_keys) in [
            ("New tab", "preview.newTab", ""),
            ("Print\u{2026}", "preview.print", "Ctrl+P"),
            ("Developer tools", "preview.devTools", "F12"),
            ("Open in your own browser", "preview.openOutside", ""),
        ] {
            let on = live || command == "preview.newTab";
            let keys = if page_keys.is_empty() { self.shortcuts.label(command) } else { crate::keys::here(page_keys) };
            if line(ui, text, &keys, on) {
                self.log_command(command, None);
                done = self.page_command(command);
            }
        }
        divider(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let on = if live { theme::text() } else { tint(theme::text(), 0.64) };
        sm(on).at(ui.painter(), rect.min + vec2(8.0, 6.0), "Zoom");
        let top = rect.top() + 4.0;
        for (from_right, name, icon, command) in [
            (132.0, "Zoom out", icons::MINUS, "preview.zoomOut"),
            (56.0, "Zoom in", icons::PLUS, "preview.zoomIn"),
            (28.0, "Reset zoom", icons::ROTATE_CCW, "preview.resetZoom"),
        ] {
            let place = square(rect.right() - from_right, top, 24.0);
            if name != "Reset zoom" {
                theme::fill(ui.painter(), place, 8.0, theme::control_rest());
            }
            if small_button(ui, place, name, icon, live, &self.with_keys(name, command)) {
                self.log_command(command, None);
                self.page_command(command);
            }
        }
        let words = xs(theme::muted()).lay(ui.painter(), &format!("{:.0}%", zoom * 100.0), 48.0);
        let middle = pos2(rect.right() - 82.0, rect.center().y);
        ui.painter().galley(middle - words.size() / 2.0, words, theme::muted());
        divider(ui);
        let names = self.browser_profiles();
        let own = !matches!(&*profile, DEFAULT | INCOGNITO);
        let name = names.into_iter().find(|(id, _)| *id == profile).map_or("Removed profile".into(), |(_, name)| name);
        crate::bar::menu_label(ui, &format!("Profile: {name}"));
        ui.menu_button("New tab in profile", |ui| self.profile_lines(ui));
        for (text, action) in [("Clear cookies", Action::ClearCookies), ("Clear cache", Action::ClearCache)] {
            if line(ui, text, "", live) {
                self.act_on_page(id, action);
                done = true;
            }
        }
        if own && line(ui, "Remove profile", "", live) {
            self.remove_profile(id, &profile);
            done = true;
        }
        if done {
            ui.close();
        }
    }

    /// A page that is not there, in the middle of its place, with its buttons right below the words.
    fn no_page(&mut self, ui: &mut Ui, area: Rect, id: &str, title: &str, words: &str, reason: Option<&str>) {
        const TRY: [&str; 3] =
            ["Check your connection", "See whether the dev server is running", "Check the proxy and the firewall"];
        const HIGH: f32 = 32.0;
        let details = reason.is_some() && self.browser.tabs.get(id).is_some_and(|tab| tab.details);
        let more = if details { 40.0 + TRY.len() as f32 * 22.0 } else { 0.0 };
        let clip = ui.clip_rect();
        ui.shrink_clip_rect(area);
        // The whole of it stands in the middle, not only the words.
        let words_room = area.with_max_y(area.bottom() - HIGH - 20.0 - more);
        let mut top = crate::mascot::state(ui, words_room, crate::mascot::Scene::Offline, title, words) + 20.0;
        let middle = area.center().x.round();
        let wide = if reason.is_some() { 104.0 + 8.0 + 104.0 } else { 104.0 };
        let place = Rect::from_min_size(pos2(middle - wide / 2.0, top), vec2(104.0, HIGH));
        let response = button(ui, place, "", "Reload", true);
        let label = sm(theme::on_primary()).weight(600.0).lay(ui.painter(), "Reload", 80.0);
        let left = place.center().x - (label.size().x + 21.0) / 2.0;
        icons::REFRESH_CW.draw(ui.painter(), pos2(left + 7.0, place.center().y), 14.0, theme::on_primary());
        ui.painter().galley(pos2(left + 21.0, place.center().y - label.size().y / 2.0), label, theme::on_primary());
        if response.clicked() {
            self.act_on_page(id, Action::Reload);
        }
        if let Some(reason) = reason {
            let place = place.translate(vec2(112.0, 0.0));
            let name = if details { "Hide details" } else { "Details" };
            if button(ui, place, name, "details", false).clicked()
                && let Some(tab) = self.browser.tabs.get_mut(id)
            {
                tab.details = !details;
            }
            if details {
                top += HIGH + 16.0;
                let line = |text: &str, look: theme::Type, top: f32| {
                    let words = look.lay(ui.painter(), text, area.width() - 32.0);
                    let at = pos2((middle - words.size().x / 2.0).round(), top);
                    theme::selectable(ui, at, words, look.color, ui.scope_id().with(("browser error", id, text)));
                };
                line(reason, xs(tint(theme::muted(), 0.8)), top);
                for (place, text) in TRY.into_iter().enumerate() {
                    line(text, sm(theme::muted()), top + 24.0 + place as f32 * 22.0);
                }
            }
        }
        ui.set_clip_rect(clip);
    }

    /// Bookmarks and recently visited pages, or a few words when both are empty.
    fn start_page(&mut self, ui: &mut Ui, area: Rect, id: &str) {
        let bookmarks = self.bookmarks();
        let visits = self.visits();
        if bookmarks.is_empty() && visits.is_empty() {
            let words = "Type an address above, or words to search for.";
            crate::mascot::state(ui, area, crate::mascot::Scene::Search, "Where to?", words);
            return;
        }
        let width = (area.width() - 40.0).clamp(120.0, 576.0);
        let left = area.center().x - width / 2.0;
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let (mut opens, mut forgets, mut forgets_bookmark) = (None, None, None);
        egui::ScrollArea::vertical().id_salt("start page").auto_shrink(false).show(&mut inside, |ui| {
            let section = |count: usize| if count == 0 { 0.0 } else { 32.0 + count as f32 * 61.0 + 24.0 };
            let high = 32.0 + section(bookmarks.len()) + section(visits.len()) + 8.0;
            let (space, _) = ui.allocate_exact_size(vec2(area.width(), high), Sense::hover());
            let painter = ui.painter().clone();
            let mut top = space.top() + 32.0;
            if !bookmarks.is_empty() {
                icons::STAR.at(&painter, pos2(left, top + 2.0), 16.0, theme::muted());
                sm(theme::muted()).weight(500.0).at(&painter, pos2(left + 24.0, top), "Bookmarks");
                let list = Rect::from_min_size(pos2(left, top + 32.0), vec2(width, bookmarks.len() as f32 * 61.0));
                theme::fill(&painter, list, 12.0, theme::panel());
                for (place, bookmark) in bookmarks.iter().enumerate() {
                    let row = Rect::from_min_size(list.min + vec2(0.0, place as f32 * 61.0), vec2(width, 60.0));
                    let response = ui.interact(row, ui.scope_id().with(("bookmark", place)), Sense::click());
                    if response.hovered() || ui.rect_contains_pointer(row) {
                        theme::fill(
                            &painter,
                            row.shrink(1.0),
                            if place == 0 { 11.0 } else { 0.0 },
                            tint(theme::hover(), 0.6),
                        );
                        let cross = square(row.right() - 34.0, row.center().y - 11.0, 22.0);
                        let label = format!("Remove {} from bookmarks", bookmark.url);
                        if icon_button(ui, cross, &label, icons::X, 14.0, theme::muted()).clicked() {
                            forgets_bookmark = Some(bookmark.url.clone());
                        }
                    }
                    if place > 0 {
                        theme::rule(&painter, row.left(), row.right(), row.top() - 1.0, tint(theme::border(), 0.8));
                    }
                    let known = self.browser.tabs.values().find(|tab| same_site(&tab.url, &bookmark.url));
                    let icon = known.and_then(|tab| tab.icon.as_ref());
                    draw_icon(&painter, square(row.left() + 12.0, row.center().y - 8.0, 16.0), icon, theme::muted());
                    let short = addresses::short(&bookmark.url);
                    let title = if bookmark.title.is_empty() { &short } else { &bookmark.title };
                    let text = pos2(row.left() + 40.0, row.top() + 12.0);
                    let room = width - 80.0;
                    sm(theme::text()).weight(500.0).within(&painter, text, title, room);
                    xs(theme::muted()).within(&painter, text + vec2(0.0, 20.0), &short, room);
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        opens = Some(bookmark.url.clone());
                    }
                }
                top = list.bottom() + 24.0;
            }
            if !visits.is_empty() {
                icons::HISTORY.at(&painter, pos2(left, top + 2.0), 16.0, theme::muted());
                sm(theme::muted()).weight(500.0).at(&painter, pos2(left + 24.0, top), "Recently used");
                let list = Rect::from_min_size(pos2(left, top + 32.0), vec2(width, visits.len() as f32 * 61.0));
                theme::fill(&painter, list, 12.0, theme::panel());
                for (place, visit) in visits.iter().enumerate() {
                    let row = Rect::from_min_size(list.min + vec2(0.0, place as f32 * 61.0), vec2(width, 60.0));
                    let response = ui.interact(row, ui.scope_id().with(("visit", place)), Sense::click());
                    if response.hovered() || ui.rect_contains_pointer(row) {
                        theme::fill(
                            &painter,
                            row.shrink(1.0),
                            if place == 0 { 11.0 } else { 0.0 },
                            tint(theme::hover(), 0.6),
                        );
                        let cross = square(row.right() - 34.0, row.center().y - 11.0, 22.0);
                        let label = format!("Remove {} from history", visit.url);
                        if icon_button(ui, cross, &label, icons::X, 14.0, theme::muted()).clicked() {
                            forgets = Some(visit.url.clone());
                        }
                    }
                    if place > 0 {
                        theme::rule(&painter, row.left(), row.right(), row.top() - 1.0, tint(theme::border(), 0.8));
                    }
                    let known = self.browser.tabs.values().find(|tab| same_site(&tab.url, &visit.url));
                    let icon = known.and_then(|tab| tab.icon.as_ref());
                    draw_icon(&painter, square(row.left() + 12.0, row.center().y - 8.0, 16.0), icon, theme::muted());
                    let short = addresses::short(&visit.url);
                    let title = if visit.title.is_empty() { &short } else { &visit.title };
                    let text = pos2(row.left() + 40.0, row.top() + 12.0);
                    let room = width - 80.0;
                    sm(theme::text()).weight(500.0).within(&painter, text, title, room);
                    let ago = crate::clock::ago(self.now, visit.at);
                    let below = if visit.title.is_empty() { ago } else { format!("{short} · {ago}") };
                    xs(theme::muted()).within(&painter, text + vec2(0.0, 20.0), &below, room);
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        opens = Some(visit.url.clone());
                    }
                }
            }
        });
        if let Some(url) = forgets_bookmark {
            self.forget_bookmark(&url);
        } else if let Some(url) = forgets {
            self.forget_visit(&url);
        } else if let Some(url) = opens {
            self.go_to_page(id, url);
        }
    }

    /// Asks before a page may save a file. Until then it has written nothing.
    fn download_row(&mut self, ui: &mut Ui, area: Rect, id: &str) {
        let Some(wanted) = self.browser.tabs.get(id).and_then(|tab| tab.wanted.front().cloned()) else { return };
        let painter = ui.painter().clone();
        let bar = Rect::from_min_max(area.min + vec2(8.0, 0.0), area.max - vec2(8.0, 8.0));
        theme::fill(&painter, bar, 8.0, theme::panel());
        icons::DOWNLOAD.at(&painter, bar.min + vec2(10.0, 10.0), 16.0, theme::muted());
        let host = addresses::host(&wanted.from).filter(|host| !host.is_empty()).unwrap_or_else(|| "This page".into());
        let words = match wanted.permission.as_deref() {
            Some("clipboard") => format!("{host} wants to see what you copied"),
            Some("location") => format!("{host} wants to know your location"),
            Some("notifications") => format!("{host} wants to show notifications"),
            Some(kind) => format!("{host} wants to use your {kind}"),
            None => format!("{host} wants to save \u{201c}{}\u{201d}", wanted.name),
        };
        sm(theme::text()).within(&painter, bar.min + vec2(34.0, 8.0), &words, bar.width() - 210.0);
        let at = |from_right: f32, wide: f32| {
            Rect::from_min_size(pos2(bar.right() - from_right, bar.top() + 4.0), vec2(wide, 28.0))
        };
        let (no, yes) = if wanted.permission.is_some() { ("Block", "Allow") } else { ("Not now", "Download") };
        if button(ui, at(170.0, 70.0), no, "refuse", false).clicked() {
            self.answer_download(id, false);
        } else if button(ui, at(94.0, 90.0), yes, "download", true).clicked() {
            self.answer_download(id, true);
        }
    }

    fn page_find_bar(&mut self, ui: &mut Ui, area: Rect, id: &str) {
        if self.browser.find.as_ref().is_none_or(|find| find.tab != id) {
            return;
        }
        let covered = self.is_covered(ui.ctx());
        let close = !covered && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        let width = (area.width() - 24.0).min(352.0);
        let bar = Rect::from_min_size(pos2(area.right() - 12.0 - width, area.top() + 12.0), vec2(width, 36.0));
        let mut ui = ui.new_child(egui::UiBuilder::new().layer_id(covers::layer()).max_rect(bar));
        let painter = ui.painter().clone();
        theme::float(&painter, bar, 16.0);
        let Some(find) = &mut self.browser.find else { return };
        let field = Rect::from_min_max(bar.min + vec2(15.0, 8.0), bar.max - vec2(134.0, 8.0));
        let edit = egui::TextEdit::singleline(&mut find.text).frame(egui::Frame::NONE).margin(egui::Margin::ZERO);
        let edit = ui.put(
            field,
            edit.id(field_id(&ui, "find in page")).char_limit(200).font(sm(theme::text()).format().font_id),
        );
        if find.text.is_empty() {
            sm(theme::muted()).within(&painter, field.min, "Find in page", field.width());
        }
        let (words, found) = (find.text.clone(), find.found.filter(|_| !find.text.is_empty()));
        let mut action = edit.changed().then(|| Action::Find(words.clone()));
        if edit.changed() && words.is_empty() {
            find.found = None;
        }
        // A click beside the field, but still in the bar, does not end the writing.
        if pressed_in(&ui, bar) {
            edit.request_focus();
        }
        if edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
            action = Some(Action::FindNext { back: ui.input(|input| input.modifiers.shift) });
            edit.request_focus();
        }
        if std::mem::take(&mut find.fresh) {
            edit.request_focus();
            select_all(&ui, &edit, &find.text);
        }
        if let Some((place, count)) = found {
            let color = if count == 0 { theme::error_text() } else { theme::muted() };
            let text = xs(color).lay(&painter, &format!("{}/{count}", if count == 0 { 0 } else { place }), 60.0);
            painter.galley(pos2(bar.right() - 106.0 - text.size().x / 2.0, bar.top() + 10.0), text, color);
        }
        let steps = found.is_some_and(|(_, count)| count > 0);
        let mut shut = close;
        for (from_right, name, icon, does, hint) in [
            (84.0, "Previous match", icons::CHEVRON_UP, Some(true), "Previous match (Shift+Enter)"),
            (57.0, "Next match", icons::CHEVRON_DOWN, Some(false), "Next match (Enter)"),
            (30.0, "Close find", icons::X, None, "Close find (Esc)"),
        ] {
            if small_button(
                &ui,
                square(bar.right() - from_right, bar.top() + 6.0, 24.0),
                name,
                icon,
                steps || does.is_none(),
                hint,
            ) {
                match does {
                    Some(back) => {
                        action = Some(Action::FindNext { back });
                        edit.request_focus();
                    }
                    None => shut = true,
                }
            }
        }
        if let Some(action) = action {
            self.act_on_page(id, action);
        }
        if shut {
            self.close_page_find();
        }
    }

    /// The lines of a menu that begin with the browser: one for each profile.
    pub fn profile_lines(&mut self, ui: &mut Ui) {
        for (id, name) in self.browser_profiles() {
            if line(ui, &name, "", true) {
                self.open_page_tab("", &id);
            }
        }
        divider(ui);
        if line(ui, "New profile", "", true) {
            self.open_in_new_profile();
        }
    }

    /// The menu of a tab of the browser, with the right mouse button.
    pub fn page_tab_menu(&mut self, ui: &mut Ui, place: usize, id: &str) {
        ui.set_width(180.0);
        let Some(tab) = self.browser.tabs.get(id) else { return };
        let (url, profile, muted, live) = (tab.url.clone(), tab.profile.clone(), tab.muted, tab.page.is_some());
        let count = self.browser.order.len();
        if line(ui, "Duplicate", "", true) {
            self.open_page_tab(&url, &profile);
        }
        if line(ui, if muted { "Unmute tab" } else { "Mute tab" }, "", live) {
            self.act_on_page(id, Action::Mute(!muted));
        }
        let mut closes = None;
        if line(ui, "Close", "", true) {
            closes = Some(place..place + 1);
        }
        if line(ui, "Close others", "", count > 1) {
            self.close_browser_range(place + 1..count);
            closes = Some(0..place);
        }
        if line(ui, "Close to the right", "", place + 1 < count) {
            closes = Some(place + 1..count);
        }
        if line(ui, "Close all", "", true) {
            closes = Some(0..count);
        }
        if let Some(range) = closes {
            self.close_browser_range(range);
        }
    }

    fn close_browser_range(&mut self, range: std::ops::Range<usize>) {
        range.rev().for_each(|place| self.close_browser_tab(place));
    }

    /// The icon and perhaps the loudspeaker of a tab. Gives how much room the loudspeaker takes.
    pub fn page_tab_icon(&self, painter: &Painter, rect: Rect, id: &str, color: Color32) {
        let icon = self.browser.tabs.get(id).and_then(|tab| tab.icon.as_ref());
        draw_icon(painter, rect, icon, color);
    }

    /// A tab that makes a sound has a button that stops it.
    pub fn sound_button(&mut self, ui: &Ui, rect: Rect, id: &str) -> Option<Response> {
        let tab = self.browser.tabs.get(id).filter(|tab| tab.audible)?;
        let (icon, name) = match tab.muted {
            true => (icons::VOLUME_X, "Unmute tab"),
            false => (icons::VOLUME_2, "Mute tab"),
        };
        let muted = tab.muted;
        let response = icon_control(ui, rect, &format!("{name} {id}"), icon, 12.0, theme::text()).hint(name);
        if response.clicked() {
            self.act_on_page(id, Action::Mute(!muted));
        }
        Some(response)
    }

    pub fn view_name(&self, view: &View) -> Option<String> {
        match view {
            View::Page(id) => Some(self.page_name(id)),
            View::Side(id) => {
                let title = self.sides.get(id).map(|side| side.conversation.thread.title.clone());
                title.filter(|title| !title.is_empty())
            }
            _ => None,
        }
    }
}

fn same_site(one: &str, other: &str) -> bool {
    !one.is_empty() && addresses::host(one) == addresses::host(other)
}

/// Where there is no WebView2, a gray sheet shows where the page would be, and lines show its holes.
#[cfg(not(windows))]
fn stand_in(ui: &Ui, area: Rect, page: crate::webview::PageId, name: &str) {
    let Some(page) = crate::webview::page(page) else { return };
    let sight = crate::lens::sight(ui.ctx());
    if !page.place.covered {
        theme::fill(ui.painter(), area, 0.0, rgb(0xe8e8ee));
        sm(rgb(0x333344)).at(ui.painter(), area.min + vec2(16.0, 16.0), &format!("{name} — {}", page.state.url));
    }
    let painter = ui.ctx().debug_painter();
    for hole in &page.place.holes {
        let corner = pos2(hole.area.x as f32, hole.area.y as f32) / sight.dots + sight.corner;
        let size = vec2(hole.area.width as f32, hole.area.height as f32) / sight.dots;
        let place = Rect::from_min_size(corner, size);
        let radius = hole.radius as f32 / sight.dots;
        painter.rect_stroke(place, radius, Stroke::new(1.0, Color32::RED), StrokeKind::Outside);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_grows_and_never_ends_by_itself() {
        assert!((progress(0.0) - 0.04).abs() < 0.001);
        assert!(progress(1.0) > 0.5 && progress(100.0) <= 0.9);
    }

    #[test]
    fn browser_header_glows_only_while_focused_in_browser() {
        let (mut app, _wire) = crate::app::fake::window();
        assert!(!app.browser_header_lit(&app.ctx));
        app.open_page_tab("https://example.com", DEFAULT);
        assert!(app.browser_header_lit(&app.ctx));
        // Switching to chat or opening a modal turns the glow back off.
        app.area = Area::Chat;
        assert!(!app.browser_header_lit(&app.ctx));
        app.area = Area::Browser;
        assert!(app.browser_header_lit(&app.ctx));
        app.palette.open = true;
        assert!(!app.browser_header_lit(&app.ctx));
    }
}
