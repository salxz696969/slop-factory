//! The search field over the list of threads: it finds threads of the open tab by their title and by
//! their messages.

use crate::app::App;
use crate::bar::{icon_button, square};
use crate::clock;
use crate::palette::rank;
use crate::search::Hit;
use crate::theme::{self, ICON, MUTED, TEXT, icons, sm, tint, xs};
use eframe::egui::{self, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

const MOST: usize = 50;

#[derive(Default)]
pub struct SideSearch {
    pub open: bool,
    text: String,
    place: usize,
    fresh: bool,
}

/// A thread that was found, with the message if its title does not say it.
struct Found {
    thread: String,
    hit: Option<Hit>,
}

impl App {
    /// The field, or the word "Search" that opens it.
    pub fn search_field(&mut self, ui: &mut Ui, top: f32) {
        let place = Rect::from_min_size(pos2(8.0, top + 8.0), vec2(179.0, 32.0));
        if !self.side_search.open {
            let search = ui.interact(place, ui.scope_id().with("search"), Sense::click());
            let color = if search.hovered() { TEXT } else { MUTED };
            icons::SEARCH.at(ui.painter(), pos2(16.0, top + 16.0), 16.0, ICON);
            sm(color).weight(500.0).at(ui.painter(), pos2(40.0, top + 14.5), "Search");
            if search.on_hover_cursor(egui::CursorIcon::Text).clicked() {
                self.side_search = SideSearch { open: true, fresh: true, ..SideSearch::default() };
            }
            return;
        }
        theme::fill(ui.painter(), place, 8.0, theme::CONTROL);
        theme::outline(ui.painter(), place, 8.0, theme::FOCUS);
        icons::SEARCH.at(ui.painter(), pos2(16.0, top + 16.0), 16.0, ICON);
        let field = Rect::from_min_size(pos2(40.0, top + 14.5), vec2(111.0, 21.0));
        let edit = egui::TextEdit::singleline(&mut self.side_search.text)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .font(sm(TEXT).weight(500.0).format().font_id);
        let edit = ui.put(field, edit);
        if edit.changed() {
            self.side_search.place = 0;
        }
        if self.side_search.text.is_empty() {
            sm(MUTED).weight(500.0).at(ui.painter(), field.min, "Search");
        }
        let fresh = std::mem::take(&mut self.side_search.fresh);
        if fresh {
            edit.request_focus();
        }
        let filled = !self.side_search.text.is_empty();
        let cross = square(157.0, top + 12.0, 24.0);
        let closes = filled && icon_button(ui, cross, "Clear search", icons::X, 14.0, MUTED).clicked();
        // A click elsewhere leaves an empty field, and a field with words keeps what it found.
        if closes || (!fresh && !edit.has_focus() && !filled) {
            self.side_search = SideSearch::default();
        }
    }

    pub fn is_side_searching(&self) -> bool {
        self.side_search.open && !self.side_search.text.trim().is_empty()
    }

    fn found_threads(&mut self, project: &str) -> Vec<Found> {
        let typed = self.side_search.text.clone();
        let words = typed.trim().to_lowercase();
        let threads = self.shell.threads.values().filter(|it| it.project_id == project);
        let threads = threads.filter(|it| it.deleted_at.is_none() && it.archived_at.is_none());
        let mut titles: Vec<_> =
            threads.filter_map(|it| Some((rank(&it.title, &words)?, -it.active_at(), it.id.clone()))).collect();
        titles.sort();
        titles.truncate(MOST);
        let hits = self.message_hits(&typed);
        let hits = hits
            .into_iter()
            .filter(|hit| self.shell.threads.get(&hit.thread).is_some_and(|thread| thread.project_id == project));
        let (phrases, others) = self.shown_hits(hits.collect(), |id| titles.iter().any(|(_, _, known)| known == id));
        let titles = titles.into_iter().map(|(_, _, thread)| Found { thread, hit: None });
        let mut found: Vec<Found> = titles.collect();
        for hit in phrases.into_iter().chain(others) {
            if !found.iter().any(|known| known.thread == hit.thread) {
                found.push(Found { thread: hit.thread.clone(), hit: Some(hit) });
            }
        }
        found
    }

    /// The threads that were found, in place of the four groups.
    pub fn search_results(&mut self, ui: &mut Ui, project: &str) {
        let found = self.found_threads(project);
        if found.is_empty() {
            let words = if self.searching() { "Searching…" } else { "No threads found" };
            let words = xs(MUTED).lay(ui.painter(), words, 220.0);
            let at = ui.next_widget_position() + vec2(127.5 - words.size().x / 2.0, 24.0);
            ui.painter().galley(at, words, MUTED);
        }
        let key = |ui: &mut Ui, key: Key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let (down, up) = (key(ui, Key::ArrowDown), key(ui, Key::ArrowUp));
        let (enter, escape) = (key(ui, Key::Enter), key(ui, Key::Escape));
        let count = found.len().max(1);
        let search = &mut self.side_search;
        search.place = (search.place + usize::from(down) + usize::from(up) * (count - 1)) % count;
        let mut go = None;
        for (place, it) in found.into_iter().enumerate() {
            let height = if it.hit.is_some() { 44.0 } else { 36.0 };
            let (space, response) = ui.allocate_exact_size(vec2(255.0, height + 1.0), Sense::click());
            let row = Rect::from_min_size(space.min + vec2(8.0, 0.0), vec2(239.0, height));
            if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                self.side_search.place = place;
            }
            let chosen = self.side_search.place == place;
            if chosen && (down || up) {
                ui.scroll_to_rect(row, None);
            }
            let open = self.open.as_ref() == Some(&it.thread);
            if ui.is_rect_visible(row) {
                self.found_row(ui, row, &it, project, chosen, open);
            }
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || (chosen && enter) {
                go = Some(it);
            }
        }
        match go {
            Some(Found { hit: Some(hit), .. }) => self.open_hit(&hit),
            Some(Found { thread, .. }) => self.show_thread(&thread),
            None if escape => {
                self.side_search = SideSearch::default();
                self.composer.focus = true;
            }
            None => {}
        }
    }

    fn found_row(&self, ui: &Ui, row: Rect, found: &Found, project: &str, chosen: bool, open: bool) {
        let Some(thread) = self.shell.threads.get(&found.thread) else { return };
        let painter = ui.painter();
        if chosen || open {
            theme::fill(painter, row, 6.0, theme::HOVER);
        }
        self.project_icon(ui, square(row.left() + 10.0, row.center().y - 8.0, 16.0), project);
        let at = found.hit.as_ref().and_then(|hit| hit.at).unwrap_or_else(|| thread.active_at());
        let ago = xs(tint(MUTED, 0.6)).lay(painter, &clock::ago(at, self.now), 60.0);
        let top = if found.hit.is_some() { 4.0 } else { 8.0 };
        painter.galley(pos2(row.right() - 10.0 - ago.size().x, row.top() + top + 2.0), ago.clone(), MUTED);
        let left = row.min + vec2(36.0, top);
        sm(TEXT).weight(500.0).within(painter, left, &thread.title, 185.0 - ago.size().x);
        if let Some(hit) = &found.hit {
            self.hit_words(ui, left + vec2(0.0, 20.0), hit, 193.0);
        }
    }
}
