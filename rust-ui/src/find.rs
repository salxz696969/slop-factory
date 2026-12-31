//! Finding words in the open thread: the bar, which place comes to the screen, and the marks behind the words.

use crate::app::App;
use crate::bar::{icon_control, square};
use crate::composer::take_shortcut;
use crate::keyboard::{field_id, pressed_in};
use crate::reader::Hint;
use crate::theme::{self, icons, rgb, sm, xs};
use eframe::egui::{self, Color32, Galley, Key, Modifiers, Pos2, Rect, Ui, pos2, vec2};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;

fn mark_ground() -> Color32 {
    theme::mix(rgb(0xfdc700), if crate::look::is_dark() { 0.4 } else { 0.55 }, theme::canvas())
}
fn mark_in_front() -> Color32 {
    rgb(0xffb020)
}
fn words_in_front() -> Color32 {
    rgb(0x21180a)
}

/// A place with the words: the entry, and how many come before it there.
pub type Spot = (String, usize);

#[derive(Default)]
pub struct Find {
    pub text: String,
    place: usize,
    fresh: bool,
    /// The place to bring into view in the next picture, by the id of its entry: older ones may come before it.
    pub wanted: Option<Spot>,
    /// How far below the top of its entry that place is, once it was drawn.
    pub within: Option<f32>,
    /// The place that was shown last.
    pub shown: Option<Spot>,
    /// Nothing with these words was shown yet.
    seeks: bool,
    /// The message to show first, which may still have to be loaded.
    message: Option<String>,
    /// How often the words are in each entry, with the version of it that was counted.
    counted: HashMap<String, (u64, usize)>,
    /// The words that were counted.
    words: String,
}

impl Find {
    fn show(&mut self, place: usize, spot: Spot) {
        self.place = place;
        (self.shown, self.wanted, self.within, self.seeks) = (Some(spot.clone()), Some(spot), None, false);
    }

    pub fn finds(&self) -> bool {
        !self.text.trim().is_empty()
    }
}

/// The marks behind the words while an entry is drawn, which its texts find in the memory of egui.
#[derive(Clone, Default)]
pub struct Marks {
    words: String,
    /// Which of them is the one in front.
    front: Option<usize>,
    seen: usize,
    /// Where that one was drawn.
    pub found: Option<Rect>,
}

fn marks_id() -> egui::Id {
    egui::Id::unique("marks of found words")
}

/// Small letters with as many signs as the text has, so that places in both are the same.
fn small(text: &str) -> Vec<char> {
    text.chars().map(|sign| sign.to_lowercase().next().unwrap_or(sign)).collect()
}

/// Where the words begin, counted in signs.
fn places(text: &[char], words: &[char]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut from = 0;
    while !words.is_empty() && from + words.len() <= text.len() {
        if text[from..].starts_with(words) {
            found.push(from);
            from += words.len();
        } else {
            from += 1;
        }
    }
    found
}

/// How often the words are in a text as it is shown, without its signs for headings, bold words and links.
fn count(markdown: &str, words: &[char]) -> usize {
    let mut part = String::new();
    let mut sum = 0;
    let mut end = |part: &mut String| sum += places(&small(&std::mem::take(part)), words).len();
    for event in Parser::new_ext(markdown, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH) {
        match event {
            Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text) => part.push_str(&text),
            Event::SoftBreak | Event::HardBreak => part.push('\n'),
            Event::Start(Tag::Item | Tag::Paragraph | Tag::CodeBlock(_) | Tag::TableCell)
            | Event::End(
                TagEnd::Item | TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::TableCell,
            ) => end(&mut part),
            _ => {}
        }
    }
    end(&mut part);
    sum
}

/// Marks the words in a text that was just drawn.
pub fn mark(ui: &Ui, at: Pos2, galley: &std::sync::Arc<Galley>) {
    let Some(mut marks) = ui.data(|data| data.get_temp::<Marks>(marks_id())) else { return };
    let words: Vec<char> = marks.words.chars().collect();
    for start in places(&small(galley.text()), &words) {
        let front = marks.front == Some(marks.seen);
        marks.seen += 1;
        // One rectangle for each row that the words are in.
        let mut rows: Vec<Rect> = Vec::new();
        for sign in start..start + words.len() {
            let edge = |sign: usize| galley.pos_from_cursor(egui::text::CCursor::new(sign));
            let (left, right) = (edge(sign), edge(sign + 1));
            if right.top() > left.top() + 1.0 {
                continue;
            }
            let sign = Rect::from_min_max(left.min, right.max);
            match rows.last_mut().filter(|row| (row.top() - sign.top()).abs() < 1.0) {
                Some(row) => *row = row.union(sign),
                None => rows.push(sign),
            }
        }
        for row in rows {
            let row = row.translate(at.to_vec2());
            if front {
                marks.found = Some(marks.found.map_or(row, |found| found.union(row)));
            }
            let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(row));
            painter.rect_filled(row, 0.0, if front { mark_in_front() } else { mark_ground() });
            let color = if front { words_in_front() } else { theme::text() };
            painter.galley_with_override_text_color(at, galley.clone(), color);
        }
    }
    ui.data_mut(|data| data.insert_temp(marks_id(), marks));
}

impl App {
    pub fn open_find(&mut self) {
        if self.open.is_some() {
            let find = self.find.get_or_insert_default();
            find.fresh = true;
        }
    }

    /// Looks for words in the open thread, beginning at one message.
    pub fn find_message(&mut self, text: String, message: Option<String>) {
        self.find = Some(Find { text, message, fresh: true, ..Find::default() });
    }

    /// Before an entry of the conversation is drawn.
    pub fn begin_marks(&self, ui: &Ui, item: usize) {
        let Some(find) = self.find.as_ref().filter(|find| find.finds()) else { return };
        let id = &self.conversation.items[item].id;
        let front = find.shown.as_ref().filter(|(shown, _)| shown == id).map(|(_, number)| *number);
        let words = small(find.text.trim()).into_iter().collect();
        ui.data_mut(|data| data.insert_temp(marks_id(), Marks { words, front, ..Marks::default() }));
    }

    /// And after it. The place in front is brought to the middle when it is somewhere else in a long entry.
    pub fn end_marks(&mut self, ui: &Ui, top: f32) {
        let marks = ui.data_mut(|data| data.remove_temp::<Marks>(marks_id()));
        let Some(find) = &mut self.find else { return };
        if let Some(found) = marks.and_then(|marks| marks.found)
            && find.within.is_none()
        {
            find.within = Some(found.center().y - top);
            if !ui.clip_rect().shrink(24.0).contains_rect(found) {
                find.wanted.clone_from(&find.shown);
                ui.ctx().request_repaint();
            }
        }
    }

    /// Goes to the place that was asked for as soon as it is here.
    fn show_found(&mut self, matches: &[(usize, usize)]) {
        let items = &self.conversation.items;
        let Some(find) = &mut self.find else { return };
        let known =
            |shown: &Spot| matches.iter().position(|(item, number)| items[*item].id == shown.0 && *number == shown.1);
        if let Some(place) = find.shown.as_ref().and_then(known) {
            find.place = place;
        }
        let spot = |place: usize| (items[matches[place].0].id.clone(), matches[place].1);
        let whole = self.conversation.loaded && self.conversation.history.is_none();
        let Some(message) = &find.message else {
            if find.seeks && !matches.is_empty() {
                find.show(0, spot(0));
            }
            return;
        };
        let is_it = |(item, _): &(usize, usize)| items[*item].message_id.as_ref() == Some(message);
        if let Some(place) = matches.iter().position(is_it) {
            find.message = None;
            find.show(place, spot(place));
        } else if whole {
            // The message is not part of the conversation any more, so the newest one is shown.
            find.message = None;
            if let Some(last) = matches.len().checked_sub(1) {
                find.show(last, spot(last));
            }
        }
    }

    /// Counts the words in entries that are new or were changed.
    fn count_words(&mut self) {
        let Some(find) = &mut self.find else { return };
        let words = small(find.text.trim());
        if find.words != find.text.trim() {
            find.words = find.text.trim().to_owned();
            find.counted.clear();
        }
        for item in self.conversation.items.iter().filter(|item| is_said(&item.kind)) {
            let known = find.counted.get(&item.id);
            if known.is_none_or(|(version, _)| *version != item.version) {
                find.counted.insert(item.id.clone(), (item.version, count(&item.text, &words)));
            }
        }
    }

    /// The places with the words: the entry, and which one it is in there.
    fn matches(&self) -> Vec<(usize, usize)> {
        let Some(find) = &self.find else { return Vec::new() };
        let items = self.conversation.items.iter().enumerate().filter(|(_, item)| is_said(&item.kind));
        let count = |id: &String| find.counted.get(id).map_or(0, |(_, count)| *count);
        items.flat_map(|(place, item)| (0..count(&item.id)).map(move |number| (place, number))).collect()
    }

    pub fn find_bar(&mut self, ui: &mut Ui, area: Rect) {
        if self.find.is_none() {
            return;
        }
        self.count_words();
        let mut matches = self.matches();
        self.show_found(&matches);
        let searching = self.conversation.history.is_some() && self.timeline.older_failed.is_none();
        let covered = self.is_covered(ui.ctx());
        let close = !covered && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        let bar = {
            let wide = 320f32.min(area.width() - 24.0);
            Rect::from_min_size(
                pos2((area.right() - 16.0 - wide).max(area.left() + 12.0), area.top() + 8.0),
                vec2(wide, 38.0),
            )
        };
        let layer = egui::UiBuilder::new().layer_id(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("find")));
        let mut ui = ui.new_child(layer.max_rect(bar));
        let painter = ui.painter().clone();
        theme::float(&painter, bar, 12.0);
        let Some(find) = &mut self.find else { return };
        let field = Rect::from_min_size(bar.min + vec2(12.0, 9.0), vec2(bar.width() - 150.0, 20.0));
        let edit = egui::TextEdit::singleline(&mut find.text).frame(egui::Frame::NONE).margin(egui::Margin::ZERO);
        let edit = ui.put(field, edit.id(field_id(&ui, "find in thread")).font(sm(theme::text()).format().font_id));
        if find.text.is_empty() {
            sm(theme::muted()).at(&painter, field.min, "Find in thread");
        }
        let mut step = 0;
        if edit.changed() {
            // The first place with the new words comes to the screen, also when it is still to be loaded.
            (find.message, find.shown, find.wanted, find.seeks) = (None, None, None, true);
            self.count_words();
            matches = self.matches();
            self.show_found(&matches);
        }
        let Some(find) = &mut self.find else { return };
        if edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
            step = if ui.input(|input| input.modifiers.shift) { -1 } else { 1 };
            edit.request_focus();
        }
        // A click beside the field, but still in the bar, does not end the writing.
        if std::mem::take(&mut find.fresh) || pressed_in(&ui, bar) {
            edit.request_focus();
        }
        let count = match (find.text.trim().is_empty(), matches.is_empty()) {
            (true, _) => String::new(),
            (_, true) if searching => "Searching…".into(),
            (_, true) => "0/0".into(),
            _ => format!("{}/{}", find.place.min(matches.len() - 1) + 1, matches.len()),
        };
        let words = xs(theme::muted()).lay(&painter, &count, 80.0);
        painter.galley(pos2(bar.right() - 92.0 - words.size().x, bar.top() + 11.0), words, theme::muted());
        let mut shut = close;
        for (left, name, icon, by, hint) in [
            (84.0, "Previous match", icons::CHEVRON_UP, -1, "Previous match (Shift+Enter)"),
            (58.0, "Next match", icons::CHEVRON_DOWN, 1, "Next match (Enter)"),
            (32.0, "Close find", icons::X, 0, "Close find (Esc)"),
        ] {
            if icon_control(&ui, square(bar.right() - left, bar.top() + 7.0, 24.0), name, icon, 14.0, theme::muted())
                .hint(hint)
                .clicked()
            {
                step = by;
                shut |= by == 0;
            }
        }
        if step != 0 && !matches.is_empty() {
            let count = matches.len() as isize;
            let place = (find.place.min(matches.len() - 1) as isize + step).rem_euclid(count) as usize;
            let (item, number) = matches[place];
            find.show(place, (self.conversation.items[item].id.clone(), number));
        }
        if shut {
            self.find = None;
            self.composer.focus = true;
        }
    }
}

fn is_said(kind: &str) -> bool {
    matches!(kind, "user_message" | "assistant_message")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn words_are_counted_as_they_are_shown() {
        let count = |text: &str, words: &str| count(text, &small(words));
        assert_eq!(count("# Step **9** and `step 9`\n\n- STEP 9", "step 9"), 3);
        assert_eq!(count("[here](https://step.example)", "step"), 0);
        assert_eq!(count("one\n\ntwo", "one two"), 0);
        assert_eq!(count("aaaa", "aa"), 2);
        assert_eq!(count("x", ""), 0);
        assert_eq!(places(&small("İstep ß"), &small("step")), [1]);
    }

    #[test]
    fn typing_goes_to_the_first_place_with_all_the_words() {
        let (mut app, _wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        let mut items = Vec::new();
        for turn in 1..=45 {
            let answer = "Some words for this step.\n\n".repeat(turn % 7 * 20 + 1);
            let answer = if turn == 30 { format!("{answer}The needle\n\n{answer}") } else { answer };
            for (kind, text) in [("user_message", format!("Step {turn} of it")), ("assistant_message", answer)] {
                let id = format!("{kind}-{turn}");
                let run = format!("r{turn}");
                items.push(json!({ "id": id, "runId": run, "ordinal": items.len(), "type": kind, "status": "completed", "text": text }));
            }
        }
        let thread = json!({ "id": "a", "projectId": "p", "lineage": {} });
        let projection = json!({ "thread": thread, "turnItems": items });
        let _ = app.conversation.apply(json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection }));
        app.conversation.loaded = true;
        let ctx = app.ctx.clone();
        let draw = |app: &mut App, events: Vec<egui::Event>| {
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)));
            let input = egui::RawInput { screen_rect, events, ..Default::default() };
            ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        let is_seen = |app: &App, y: f32| app.timeline.seen.0 <= y && y <= app.timeline.seen.1;
        draw(&mut app, Vec::new());
        app.open_find();
        draw(&mut app, Vec::new());
        for sign in ["S", "t", "e", "p", " ", "9"] {
            draw(&mut app, vec![egui::Event::Text(sign.into())]);
        }
        (0..3).for_each(|_| draw(&mut app, Vec::new()));
        assert_eq!(app.find.as_ref().unwrap().shown, Some(("user_message-9".into(), 0)));
        let turn = app.timeline.turns.iter().find(|turn| app.conversation.items[turn.item].id == "user_message-9");
        assert!(is_seen(&app, turn.unwrap().top), "{:?}", app.timeline.seen);
        // A place far down in a long answer comes to the middle as well.
        app.find.as_mut().unwrap().text.clear();
        draw(&mut app, vec![egui::Event::Text("needle".into())]);
        (0..4).for_each(|_| draw(&mut app, Vec::new()));
        let find = app.find.as_ref().unwrap();
        assert_eq!(find.shown, Some(("assistant_message-30".into(), 0)));
        let turn = app.timeline.turns.iter().find(|turn| app.conversation.items[turn.item].id == "user_message-30");
        let about = turn.unwrap().top + find.within.unwrap();
        assert!(find.within.unwrap() > 900.0 && is_seen(&app, about + 60.0), "{about} {:?}", app.timeline.seen);
    }
}
