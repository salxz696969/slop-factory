//! Looking for threads by their titles and by what was said in them: in the list for the project on
//! screen, and in the command palette for all of them. The server looks through the messages.

use crate::app::{App, Topic};
use crate::bar::{icon_button, square};
use crate::clock;
use crate::keyboard::field_id;
use crate::model::Thread;
use crate::peek::Keyed;
use crate::theme::{self, icons, sm, tint, xs};
use eframe::egui::{self, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::time::Duration;

/// So long the typing must rest before the server is asked.
const REST: i64 = 150;
const MOST: usize = 50;

/// A thread in which the words were said.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub thread: String,
    /// The message with the words, to go there.
    pub message: Option<String>,
    pub snippet: String,
    pub by_person: bool,
    /// When it was written.
    pub at: Option<i64>,
}

/// The messages that fit a query. A new query keeps the old ones until its answer is there.
#[derive(Default)]
pub struct Messages {
    /// What was typed last, with the projects to look in, and since when.
    typed: (String, Option<Vec<String>>),
    since: i64,
    asked: bool,
    pub hits: Vec<Hit>,
    /// The query the hits are from.
    pub query: String,
}

#[derive(Default)]
pub struct Search {
    pub open: bool,
    pub text: String,
    fresh: bool,
    place: usize,
    messages: Messages,
}

fn hits(answer: &Value) -> Vec<Hit> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let matches = answer["matches"].as_array().into_iter().flatten();
    let hit = |one: &Value| Hit {
        thread: text(&one["threadId"]),
        message: one["messageId"].as_str().map(str::to_owned),
        snippet: text(&one["snippet"]).split_whitespace().collect::<Vec<_>>().join(" "),
        by_person: one["source"] == "user",
        at: one["messageCreatedAt"].as_str().and_then(clock::parse),
    };
    matches.map(hit).take(MOST).collect()
}

/// The title holds every word of the query.
pub fn in_title(title: &str, query: &str) -> bool {
    let title = title.to_lowercase();
    query.split_whitespace().all(|word| title.contains(word))
}

/// The pieces of a text, and which of them are words that were looked for.
pub fn marked<'a>(text: &'a str, query: &str) -> Vec<(&'a str, bool)> {
    let lower = text.to_lowercase();
    // Where lower case has another length the places would not fit, so nothing is marked.
    let mut places: Vec<(usize, usize)> = Vec::new();
    if lower.len() == text.len() {
        for word in query.to_lowercase().split_whitespace() {
            places.extend(lower.match_indices(word).map(|(at, word)| (at, at + word.len())));
        }
    }
    places.sort();
    let mut pieces = Vec::new();
    let mut end = 0;
    for (from, to) in places {
        if to <= end || !text.is_char_boundary(from) || !text.is_char_boundary(to) {
            continue;
        }
        let from = from.max(end);
        pieces.push((&text[end..from], false));
        pieces.push((&text[from..to], true));
        end = to;
    }
    pieces.push((&text[end..], false));
    pieces.retain(|(piece, _)| !piece.is_empty());
    pieces
}

/// What Find looks for in the thread of a hit: the whole query if it stands there, or else its longest
/// word that does.
fn find_text(snippet: &str, query: &str) -> String {
    let whole = query.trim().trim_matches(['"', '“', '”']);
    let there = |words: &str| snippet.to_lowercase().contains(&words.to_lowercase());
    if there(whole) {
        return whole.to_owned();
    }
    let longest = |words: Vec<&str>| words.into_iter().max_by_key(|word| word.chars().count()).map(str::to_owned);
    let (known, other): (Vec<_>, Vec<_>) = whole.split_whitespace().partition(|word| there(word));
    longest(known).or_else(|| longest(other)).unwrap_or_default()
}

impl App {
    /// Asks the server for messages with these words once the typing rests. `everywhere` is the command palette.
    pub fn look_for(&mut self, text: &str, projects: Option<Vec<String>>) {
        let everywhere = projects.is_none();
        let now = self.now;
        let state = if everywhere { &mut self.palette.messages } else { &mut self.search.messages };
        let typed = (text.trim().to_owned(), projects);
        if state.typed != typed {
            state.typed = typed;
            state.since = now;
            state.asked = false;
            if state.typed.0.is_empty() {
                *state = Messages::default();
                return;
            }
        }
        if state.asked {
            return;
        }
        let rest = REST - (now - state.since);
        if rest > 0 {
            self.ctx.request_repaint_after(Duration::from_millis(rest.unsigned_abs()));
            return;
        }
        state.asked = true;
        let (query, projects) = state.typed.clone();
        let mut payload = json!({ "query": query });
        if let Some(projects) = &projects {
            payload["projectIds"] = json!(projects);
        }
        self.ask("orchestration.searchThreads", payload, Topic::Search { query, projects });
    }

    pub fn hear_search(&mut self, query: String, projects: Option<Vec<String>>, outcome: Result<Value, String>) {
        let state = if projects.is_none() { &mut self.palette.messages } else { &mut self.search.messages };
        // The same words can be looked for in other projects by now.
        if (&state.typed.0, &state.typed.1) != (&query, &projects) {
            return;
        }
        match outcome {
            Ok(answer) => (state.hits, state.query) = (hits(&answer), query),
            // Titles still work, so the list says nothing about it.
            Err(_) => state.hits.clear(),
        }
    }

    /// Opens the thread of a hit, with Find on the words at the message where they were said.
    pub fn go_to_hit(&mut self, hit: &Hit, query: &str) {
        self.go_to_thread(&hit.thread);
        self.find_message(find_text(&hit.snippet, query), hit.message.clone());
    }

    pub fn open_search(&mut self) {
        self.show_list();
        if !self.search.open {
            self.search = Search { open: true, ..Search::default() };
        }
        self.search.fresh = true;
    }

    /// The field over the list, or its name while it is not used.
    pub fn search_field(&mut self, ui: &mut Ui, area: Rect, projects: &[String]) {
        let top = area.top() + 10.0;
        let field = Rect::from_min_size(pos2(area.left() + 14.0, top), vec2(area.width() - 28.0, 32.0));
        let icon = pos2(field.left() + 9.0, top + 8.0);
        if !self.search.open {
            let response = ui.interact(field, ui.scope_id().with("search"), Sense::click());
            let fill = tint(theme::text(), if response.hovered() { 0.13 } else { 0.08 });
            theme::fill(ui.painter(), field, 10.0, fill);
            theme::outline(ui.painter(), field, 10.0, theme::border());
            let color = if response.hovered() { theme::text() } else { theme::muted() };
            icons::SEARCH.at(ui.painter(), icon, 16.0, theme::icon());
            let label_w = sm(color).weight(500.0).at(ui.painter(), pos2(field.left() + 32.0, top + 6.5), "Search");
            // Its keys are shown on the way in, and not all the time.
            if response.hovered() {
                crate::bar::keys(
                    ui.painter(),
                    field.right() - 10.0,
                    field.center().y,
                    field.width() - 40.0 - label_w - 22.0,
                    &self.shortcuts.label("threadSearch.focus"),
                    true,
                );
            }
            if response
                .on_hover_cursor(egui::CursorIcon::Text)
                .keys(self, "Search threads", "threadSearch.focus")
                .clicked()
            {
                self.log_command("threadSearch.focus", None);
                self.open_search();
            }
            return;
        }
        let ground = theme::typing();
        theme::fill(ui.painter(), field, 10.0, tint(theme::text(), 0.08));
        theme::outline(ui.painter(), field, 10.0, theme::border());
        icons::SEARCH.at(ui.painter(), icon, 16.0, theme::readable(theme::icon(), ground, theme::FOR_ICONS));
        let place = Rect::from_min_size(pos2(field.left() + 32.0, top + 6.0), vec2(field.width() - 64.0, 20.0));
        let edit = egui::TextEdit::singleline(&mut self.search.text).frame(egui::Frame::NONE);
        let edit = edit.id(field_id(ui, "search"));
        let edit =
            ui.put(place, edit.margin(egui::Margin::ZERO).font(sm(theme::text()).weight(500.0).format().font_id));
        if self.search.text.is_empty() {
            let color = theme::readable(theme::muted(), ground, theme::FOR_WORDS);
            sm(color).weight(500.0).at(ui.painter(), place.min, "Search");
        }
        if std::mem::take(&mut self.search.fresh) {
            edit.request_focus();
        }
        let border = if edit.has_focus() { theme::focus_line() } else { theme::mix(theme::focus_line(), 0.36, ground) };
        theme::outline_of(ui.painter(), field, 10.0, 1.5, border);
        if edit.changed() {
            self.search.place = 0;
        }
        let shut = square(field.right() - 28.0, top + 6.0, 20.0);
        let cleared = !self.search.text.is_empty()
            && icon_button(ui, shut, "Clear the search", icons::X, 12.0, theme::muted()).clicked();
        let enter = edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        // Only the focused field takes Escape.
        let escape = edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Escape));
        let left = edit.lost_focus() && self.search.text.is_empty();
        if cleared || escape || left {
            self.search = Search::default();
            self.composer.focus = escape || cleared;
            return;
        }
        let text = self.search.text.clone();
        self.look_for(&text, Some(projects.to_vec()));
        if edit.has_focus() {
            let steps = ui.input_mut(|input| {
                input.count_and_consume_key(Modifiers::NONE, Key::ArrowDown) as isize
                    - input.count_and_consume_key(Modifiers::NONE, Key::ArrowUp) as isize
            });
            let count = self.search_results(projects).len().max(1) as isize;
            self.search.place = (self.search.place as isize + steps).rem_euclid(count) as usize;
        }
        if enter && let Some((thread, hit)) = self.search_results(projects).into_iter().nth(self.search.place) {
            self.open_found(&thread, hit);
        }
    }

    /// What was found stays in the list, so that the next one can be opened too.
    fn open_found(&mut self, thread: &str, hit: Option<Hit>) {
        match hit {
            Some(hit) => {
                let query = self.search.text.clone();
                self.go_to_hit(&hit, &query);
            }
            None => self.go_to_thread(thread),
        }
    }

    /// The threads that fit, those with the words in their title first.
    fn search_results(&self, projects: &[String]) -> Vec<(String, Option<Hit>)> {
        let query = self.search.text.trim().to_lowercase();
        let hits = &self.search.messages.hits;
        let own = |it: &Thread| projects.contains(&it.project_id) && it.is_listed();
        let there = self.shell.threads.values().filter(|it| own(it) || it.outside.is_some());
        let mut titled: Vec<_> = there.filter(|it| in_title(&it.title, &query)).collect();
        titled.sort_by_key(|it| (-it.active_at(), it.id.clone()));
        let mut found: Vec<_> = titled.into_iter().map(|it| (it.id.clone(), None)).collect();
        for hit in hits {
            let known = found.iter().any(|(thread, _)| *thread == hit.thread);
            if !known && self.shell.threads.contains_key(&hit.thread) {
                found.push((hit.thread.clone(), Some(hit.clone())));
            }
        }
        found.truncate(MOST);
        found
    }

    /// The second line of a hit in the command palette, and when it was written.
    pub fn hit_line(&self, ui: &Ui, at: egui::Pos2, width: f32, hit: &Hit) {
        said(ui.painter(), at, hit, &self.palette.messages.query, width);
    }

    /// The threads that fit, instead of the groups. Gives whether something is looked for.
    pub fn search_list(&mut self, ui: &mut Ui, projects: &[String]) -> bool {
        if !self.search.open || self.search.text.trim().is_empty() {
            return false;
        }
        let results = self.search_results(projects);
        if results.is_empty() {
            crate::mascot::state_band(ui, 190.0, crate::mascot::Scene::Search, "No threads found", "");
        }
        let query = self.search.messages.query.clone();
        for (place, (id, hit)) in results.into_iter().enumerate() {
            let Some(thread) = self.shell.threads.get(&id).cloned() else { continue };
            let height = if hit.is_some() { 44.0 } else { 36.0 };
            let (space, response) = ui.allocate_exact_size(vec2(ui.available_width(), height + 1.0), Sense::click());
            let row = Rect::from_min_size(space.min + vec2(8.0, 0.0), vec2(space.width() - 15.0, height));
            let painter = ui.painter().clone();
            if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                self.search.place = place;
            }
            if place == self.search.place {
                theme::fill(&painter, row, 6.0, theme::hover());
                ui.scroll_to_rect(row, None);
            }
            self.project_icon(ui, square(row.left() + 10.0, row.center().y - 8.0, 16.0), &thread.project_id);
            let when = hit.as_ref().and_then(|hit| hit.at).unwrap_or_else(|| thread.active_at());
            let line = if hit.is_some() { row.top() + 4.0 } else { row.top() + 8.0 };
            let ago = xs(tint(theme::muted(), 0.55)).lay(&painter, &clock::ago(when, self.now), 40.0);
            sm(theme::text()).weight(500.0).within(
                &painter,
                pos2(row.left() + 36.0, line),
                &thread.title,
                row.width() - 88.0,
            );
            painter.galley(pos2(row.right() - 10.0 - ago.size().x, line + 2.0), ago, theme::muted());
            if let Some(hit) = &hit {
                said(&painter, pos2(row.left() + 36.0, line + 20.0), hit, &query, row.width() - 46.0);
            }
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.open_found(&id, hit);
            }
        }
        true
    }
}

/// Who wrote a message, and the part of it with the words that were looked for.
fn said(painter: &egui::Painter, at: egui::Pos2, hit: &Hit, query: &str, width: f32) {
    let (who, color) = if hit.by_person { ("You:", theme::info_text()) } else { ("Agent:", theme::popup_row_small()) };
    let end = xs(color).at(painter, at, who) + 4.0;
    snippet(painter, at + vec2(end, 0.0), &hit.snippet, query, width - end);
}

/// A line of a message with the words that were looked for in bold.
fn snippet(painter: &egui::Painter, at: egui::Pos2, text: &str, query: &str, width: f32) {
    let mut job = egui::text::LayoutJob::default();
    for (piece, found) in marked(text, query) {
        let look = if found { xs(theme::text()).weight(600.0) } else { xs(tint(theme::muted(), 0.85)) };
        job.append(piece, 0.0, look.format());
    }
    job.wrap =
        egui::text::TextWrapping {
            max_width: width, max_rows: 1, break_anywhere: true, overflow_character: Some('…')
        };
    let words = painter.layout_job(job);
    painter.galley(at, words, theme::muted());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_are_marked_where_they_stand() {
        let pieces = marked("The Total of totals", "total the");
        assert_eq!(
            pieces,
            [("The", true), (" ", false), ("Total", true), (" of ", false), ("total", true), ("s", false)]
        );
        assert_eq!(marked("ខ្មែរ word", "word"), [("ខ្មែរ ", false), ("word", true)]);
        assert_eq!(marked("abc", ""), [("abc", false)]);
    }

    #[test]
    fn a_title_fits_with_all_words() {
        assert!(in_title("Look at the cart", "cart look"));
        assert!(!in_title("Look at the cart", "cart page"));
    }

    #[test]
    fn find_gets_words_that_stand_in_the_message() {
        assert_eq!(find_text("we Fix the cart now", "fix the cart"), "fix the cart");
        assert_eq!(find_text("the cart needs a fix", "fix the cart"), "cart");
        assert_eq!(find_text("nothing", "a checkout"), "checkout");
    }

    #[test]
    fn hits_say_who_wrote_and_where() {
        let answer =
            json!({ "matches": [{ "threadId": "t", "messageId": "m", "source": "user", "snippet": "a\n  b" }] });
        let wanted =
            Hit { thread: "t".into(), message: Some("m".into()), snippet: "a b".into(), by_person: true, at: None };
        assert_eq!(hits(&answer), [wanted]);
    }
}
