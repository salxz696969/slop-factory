//! Looking for words in the messages of all threads, for the command list.

use crate::app::{App, Topic};
use crate::theme::{self, MUTED, TEXT, sm, tint, xs};
use crate::{clock, theme::icons};
use eframe::egui::{self, Rect, Ui, vec2};
use serde_json::{Value, json};
use std::ops::Range;
use std::time::Duration;

/// The server is asked once the person has stopped typing for this long.
const PAUSE: i64 = 120;
const LONGEST: usize = 200;
const MOST: usize = 10;
/// From here on the words stand together in the message as they were typed.
const TOGETHER: f64 = 1.25;

/// A thread with the message that fits best.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub thread: String,
    pub message: Option<String>,
    person: bool,
    snippet: String,
    pub at: Option<i64>,
    quality: f64,
}

impl Hit {
    pub fn is_phrase(&self) -> bool {
        self.quality >= TOGETHER
    }
}

#[derive(Default)]
pub struct MessageSearch {
    typed: String,
    typed_at: i64,
    asked: String,
    answered: String,
    hits: Vec<Hit>,
}

/// The words that are long enough to look for in messages, in small letters.
fn long_words(text: &str) -> Vec<String> {
    let asian = |letter: char| matches!(letter as u32, 0x3040..=0x30ff | 0x3400..=0x9fff | 0xac00..=0xd7af);
    let long = |word: &&str| {
        let count = word.chars().count();
        count >= 3 || (count == 2 && word.chars().any(asian))
    };
    text.trim_matches(['"', '“', '”']).split_whitespace().filter(long).map(str::to_lowercase).collect()
}

/// Where the words stand in a text, in order and without overlaps.
fn places(text: &str, words: &[String]) -> Vec<Range<usize>> {
    // Small letters can take more or fewer bytes, so each remembers the letter it came from.
    let small: Vec<(char, Range<usize>)> = text
        .char_indices()
        .flat_map(|(at, letter)| letter.to_lowercase().map(move |small| (small, at..at + letter.len_utf8())))
        .collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < small.len() {
        let fits = |word: &&String| {
            let mut rest = small[at..].iter();
            word.chars().all(|letter| rest.next().is_some_and(|(known, _)| *known == letter))
        };
        match words.iter().filter(fits).map(|word| word.chars().count()).max() {
            Some(length) if length > 0 => {
                found.push(small[at].1.start..small[at + length - 1].1.end);
                at += length;
            }
            _ => at += 1,
        }
    }
    found
}

/// What Find looks for in the thread of a hit: the whole text if it stands there, or its longest word.
pub fn find_text(hit: &Hit, typed: &str) -> String {
    let whole = typed.trim().trim_matches(['"', '“', '”']).to_owned();
    if hit.is_phrase() && !places(&hit.snippet, &[whole.to_lowercase()]).is_empty() {
        return whole;
    }
    let mut words = long_words(typed);
    words.sort_by_key(|word| std::cmp::Reverse(word.chars().count()));
    let there = words.iter().find(|word| !places(&hit.snippet, std::slice::from_ref(*word)).is_empty()).cloned();
    there.or_else(|| words.into_iter().next()).unwrap_or(whole)
}

impl App {
    /// Asks the server for messages with the words in the command list, and gives what is known.
    pub fn message_hits(&mut self, typed: &str) -> Vec<Hit> {
        let typed: String = typed.trim().chars().take(LONGEST).collect();
        let search = &mut self.messages;
        if search.typed != typed {
            search.typed.clone_from(&typed);
            search.typed_at = self.now;
        }
        if long_words(&typed).is_empty() {
            search.hits.clear();
            search.answered.clear();
            search.asked.clear();
            return Vec::new();
        }
        if search.asked != typed {
            let wait = PAUSE - (self.now - search.typed_at);
            if wait > 0 {
                self.ctx.request_repaint_after(Duration::from_millis(wait.unsigned_abs()));
            } else {
                search.asked.clone_from(&typed);
                self.ask("orchestration.searchThreads", json!({ "query": typed, "limit": 50 }), Topic::Search(typed));
            }
        }
        // The last answer stays while the next one is on its way, so that the list does not jump.
        self.messages.hits.clone()
    }

    pub fn searching(&self) -> bool {
        self.messages.answered != self.messages.typed && !long_words(&self.messages.typed).is_empty()
    }

    pub fn hear_messages(&mut self, query: &str, outcome: Result<Value, String>) {
        if self.messages.asked != query {
            return;
        }
        query.clone_into(&mut self.messages.answered);
        let matches = outcome.ok().and_then(|answer| answer["matches"].as_array().cloned()).unwrap_or_default();
        let hits = matches.iter().map(|it| Hit {
            thread: it["threadId"].as_str().unwrap_or_default().to_owned(),
            message: it["messageId"].as_str().map(str::to_owned),
            person: it["source"] == "user",
            snippet: it["snippet"].as_str().unwrap_or_default().to_owned(),
            at: it["messageCreatedAt"].as_str().and_then(clock::parse),
            quality: it["quality"].as_f64().unwrap_or(1.0),
        });
        self.messages.hits = hits.collect();
    }

    /// The hits to show: only threads of the list, and not those that `listed` says stand there by
    /// their title, except when the message has the very words.
    pub fn shown_hits(&self, hits: Vec<Hit>, listed: impl Fn(&str) -> bool) -> (Vec<Hit>, Vec<Hit>) {
        let known = |hit: &Hit| {
            let thread = self.shell.threads.get(&hit.thread);
            thread.is_some_and(|it| it.deleted_at.is_none() && it.archived_at.is_none())
        };
        let current = self.messages.answered == self.messages.typed;
        let fits = |hit: &Hit| known(hit) && (hit.is_phrase() || !listed(&hit.thread));
        hits.into_iter().filter(fits).take(MOST).partition(|hit| hit.is_phrase() && current)
    }

    /// Opens the thread of a hit and shows the words in its message.
    pub fn open_hit(&mut self, hit: &Hit) {
        let words = find_text(hit, &self.messages.typed);
        self.go_to_thread(&hit.thread);
        self.find_message(words, hit.message.clone());
    }

    /// A hit as a line of the command list: the thread, and below it the part of the message.
    pub fn hit_line(&self, ui: &Ui, row: Rect, hit: &Hit) {
        let Some(thread) = self.shell.threads.get(&hit.thread) else { return };
        let painter = ui.painter();
        icons::MESSAGE_SQUARE.at(painter, row.min + vec2(8.0, row.height() / 2.0 - 8.0), 16.0, MUTED);
        let ago = hit.at.map(|at| clock::ago(at, self.now)).unwrap_or_default();
        let ago = xs(tint(MUTED, 0.7)).lay(painter, &ago, 60.0);
        let room = row.width() - 48.0 - ago.size().x;
        painter.galley(egui::pos2(row.right() - 8.0 - ago.size().x, row.center().y - 8.0), ago, MUTED);
        let project = xs(tint(MUTED, 0.7)).lay(painter, &self.project_name(&thread.project_id), room * 0.45);
        let left = row.min + vec2(32.0, 6.0);
        let end = sm(TEXT).within(painter, left, &thread.title, room - project.size().x - 6.0);
        painter.galley(left + vec2(end + 6.0, 2.5), project, MUTED);
        self.hit_words(ui, left + vec2(0.0, 20.0), hit, room);
    }

    /// Who wrote the message, and the part of it with the words.
    pub fn hit_words(&self, ui: &Ui, line: egui::Pos2, hit: &Hit, room: f32) {
        let painter = ui.painter();
        let (who, color) = if hit.person { ("You:", theme::INFO_TEXT) } else { ("Agent:", theme::SUCCESS) };
        let end = xs(color).at(painter, line, who) + 4.0;
        painter.galley(line + vec2(end, 0.0), self.excerpt(ui, hit, room - end), MUTED);
    }

    fn excerpt(&self, ui: &Ui, hit: &Hit, width: f32) -> std::sync::Arc<egui::Galley> {
        let mut job = egui::text::LayoutJob::default();
        let text = hit.snippet.replace('\n', " ");
        let mut at = 0;
        for place in places(&text, &long_words(&self.messages.typed)) {
            job.append(&text[at..place.start], 0.0, xs(tint(MUTED, 0.85)).format());
            job.append(&text[place.clone()], 0.0, xs(TEXT).weight(600.0).format());
            at = place.end;
        }
        job.append(&text[at..], 0.0, xs(tint(MUTED, 0.85)).format());
        job.wrap = egui::text::TextWrapping {
            max_width: width,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        ui.painter().layout_job(job)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(snippet: &str, quality: f64) -> Hit {
        Hit { thread: "t".into(), message: None, person: true, snippet: snippet.into(), at: None, quality }
    }

    #[test]
    fn words_are_found_in_any_case_and_script() {
        assert_eq!(places("The Cart, the cart", &["cart".into()]), [4..8, 14..18]);
        assert_eq!(places("İstanbul cart", &["cart".into()]), [10..14]);
        assert_eq!(places("សួស្តី ពិភពលោក", &["ពិភពលោក".into()]).len(), 1);
        assert!(places("abc", &[]).is_empty());
    }

    #[test]
    fn short_words_do_not_start_a_search() {
        assert!(long_words("a to").is_empty());
        assert_eq!(long_words("\"Fix the cart\""), ["fix", "the", "cart"]);
        assert_eq!(long_words("日本"), ["日本"]);
    }

    #[test]
    fn find_gets_the_words_that_stand_in_the_message() {
        assert_eq!(find_text(&hit("we fix the cart now", 1.25), "fix the cart"), "fix the cart");
        assert_eq!(find_text(&hit("the cart needs a fix", 1.0), "fix the cart"), "cart");
        assert_eq!(find_text(&hit("nothing", 1.0), "checkout cart"), "checkout");
    }
}
