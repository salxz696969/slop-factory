//! Replying to one response of the agent: the message carries where that response is and how it
//! begins, in the form the servers and the other apps know.

use crate::app::App;
use crate::bar::{icon_button, square};
use crate::theme::{self, MUTED, TEXT, icons, rgb, sm, tint, xs};
use eframe::egui::{Galley, Rect, Ui, pos2, vec2};
use pulldown_cmark::{Event, Options, Parser, TagEnd};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::sync::Arc;

const LINK: &str = "](t3-context://v1/";
/// How much of a response goes along: enough to know it again.
const OPENING: usize = 300;
const LABEL: usize = 64;
const AROUND: usize = 32;
/// The room under a quote.
const BELOW: f32 = 10.4;

/// As much of a text as fits in `most` letters, counted as JavaScript counts them.
fn cut(text: &str, most: usize) -> &str {
    let mut units = 0;
    let end = text.char_indices().find(|(_, letter)| {
        units += letter.len_utf16();
        units > most
    });
    &text[..end.map_or(text.len(), |(at, _)| at)]
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Each run of spaces and new lines as one space.
fn single_spaced(text: &str) -> String {
    let mut out = String::new();
    for letter in text.chars() {
        match letter.is_whitespace() {
            true if out.ends_with(' ') => {}
            true => out.push(' '),
            false => out.push(letter),
        }
    }
    out
}

/// The text of a response as it is read, without its markup.
fn as_read(markdown: &str) -> String {
    let mut text = String::new();
    for event in Parser::new_ext(markdown, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH) {
        match event {
            Event::Text(words) | Event::Code(words) => text.push_str(&words),
            Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link) => {}
            Event::SoftBreak | Event::HardBreak | Event::End(_) => text.push('\n'),
            _ => {}
        }
    }
    if text.trim().is_empty() { markdown.to_owned() } else { text }
}

/// The short id that the other apps make from a long one.
fn context_id(id: &str) -> String {
    let id = format!("response_{id}");
    let plain = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '-');
    if id.chars().all(plain) && id.len() <= 128 {
        return id;
    }
    let (mut forward, mut back) = (0x811c_9dc5_u32, 0x9dc5_811c_u32);
    let letters: Vec<u16> = id.encode_utf16().collect();
    for (first, last) in letters.iter().zip(letters.iter().rev()) {
        forward = (forward ^ u32::from(*first)).wrapping_mul(0x0100_0193);
        back = (back ^ u32::from(*last)).wrapping_mul(0x0100_0193);
    }
    let words: Vec<&str> = id.split(|letter| !plain(letter)).filter(|word| !word.is_empty()).collect();
    let slug: String = words.join("-").trim_matches('-').chars().take(48).collect();
    format!("{slug}-{forward:08x}{back:08x}")
}

/// What goes along with a message that replies to a response.
fn record(environment: &str, thread: &str, message: &str, item: &str, response: &str) -> Option<Value> {
    let text = as_read(response);
    let text = text.trim();
    let quote = cut(text, OPENING);
    if quote.trim().is_empty() || environment.is_empty() {
        return None;
    }
    let end = units(&single_spaced(quote));
    let label = cut(quote, LABEL).replace(['[', ']', '\\'], " ");
    let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    let rest = single_spaced(text);
    let after = rest.get(single_spaced(quote).len()..).unwrap_or_default();
    Some(json!({
        "version": 1, "kind": "response", "contextId": context_id(message),
        "label": if label.is_empty() { "response" } else { &label },
        "citation": {
            "version": 1, "environmentId": environment, "threadId": thread, "messageId": message,
            "text": quote, "start": 0, "end": end, "prefix": "", "suffix": cut(after, AROUND),
        },
        "itemId": item,
    }))
}

/// The message with the reference before it, and what the reference is about.
pub fn with_reply(text: &str, record: &Value) -> (String, Value) {
    let part = |name: &str| record[name].as_str().unwrap_or_default();
    let text = format!("[{}{LINK}response/{}) {text}", part("label"), part("contextId"));
    (text, json!({ "version": 1, "records": [record] }))
}

/// Takes the references out of a message: the first response it replies to, and the text to show.
pub fn split(text: &str) -> (Option<String>, Cow<'_, str>) {
    if !text.contains(LINK) {
        return (None, Cow::Borrowed(text));
    }
    let (mut quote, mut out, mut rest) = (None, String::new(), text);
    while let Some(at) = rest.find(LINK) {
        let (Some(start), Some(end)) = (rest[..at].rfind('['), rest[at..].find(')')) else { break };
        let label = &rest[start + 1..at];
        out.push_str(&rest[..start]);
        let after = &rest[at + end + 1..];
        if rest[at + LINK.len()..].starts_with("response/") && quote.is_none() {
            quote = Some(label.to_owned());
            rest = after.strip_prefix(' ').unwrap_or(after);
        } else {
            out.push_str(label);
            rest = after;
        }
    }
    out.push_str(rest);
    (quote, Cow::Owned(out))
}

/// The quote at the top of a message, at most two lines, and the room it takes.
pub fn quote(ui: &Ui, label: &str, width: f32) -> (Arc<Galley>, f32) {
    let mut job = eframe::egui::text::LayoutJob::single_section(label.to_owned(), sm(MUTED).format());
    job.wrap.max_width = width - 20.0;
    job.wrap.max_rows = 2;
    let words = ui.painter().layout_job(job);
    let room = words.size().y + 12.0 + BELOW;
    (words, room)
}

pub fn draw_quote(ui: &Ui, at: eframe::egui::Pos2, width: f32, words: Arc<Galley>) {
    let place = Rect::from_min_size(at, vec2(width, words.size().y + 12.0));
    theme::fill(ui.painter(), place, 8.0, rgb(0x003363));
    ui.painter().galley(at + vec2(10.0, 6.0), words, MUTED);
}

impl App {
    pub fn reply_to(&mut self, item: usize) {
        let Some(entry) = self.conversation.items.get(item) else { return };
        let (Some(thread), Some(message)) = (&self.open, &entry.message_id) else { return };
        match record(&self.config.environment, thread, message, &entry.id, &entry.text) {
            Some(record) => {
                self.composer.replies.insert(self.draft_key(), record);
                self.composer.focus = true;
            }
            None => self.say("This response has no text to reply to."),
        }
    }

    /// The strip over the message box that says what the message replies to.
    pub fn reply_strip(&mut self, ui: &Ui, frame: Rect) -> f32 {
        let key = self.draft_key();
        let Some(record) = self.composer.replies.get(&key) else { return 0.0 };
        let label = record["label"].as_str().unwrap_or_default().to_owned();
        let strip = Rect::from_min_max(
            pos2(frame.left() + 23.0, frame.top() - 35.0),
            pos2(frame.right() - 23.0, frame.top() + 20.0),
        );
        let painter = ui.painter();
        theme::fill(painter, strip, 16.0, theme::COMPOSER);
        theme::outline(painter, strip, 16.0, tint(TEXT, 0.06));
        icons::REPLY.at(painter, strip.min + vec2(10.0, 11.0), 12.0, MUTED);
        let line = strip.min + vec2(31.0, 9.0);
        let end = xs(TEXT).weight(500.0).at(painter, line, "Replying to") + 4.0;
        xs(MUTED).within(painter, line + vec2(end, 0.0), &label, strip.width() - end - 70.0);
        let cross = square(strip.right() - 28.0, strip.top() + 5.0, 24.0);
        if icon_button(ui, cross, "Do not reply to this response", icons::X, 14.0, MUTED).clicked() {
            self.composer.replies.remove(&key);
            self.composer.focus = true;
        }
        35.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_is_the_same_as_that_of_the_web_app() {
        let message = "message:provider:claudeAgent:native-item:msg_753cff7c6ac3453198223611%3Atext%3A0";
        let response = "Done. I listed the folder and wrote **standin.txt**.\n\n- one\n- two";
        let record = record("e", "t", message, "i", response).unwrap();
        assert_eq!(record["contextId"], "response_message-provider-claudeAgent-native-ite-6eb49f085e03bc6b");
        assert_eq!(record["label"], "Done. I listed the folder and wrote standin.txt. one two");
        assert_eq!(record["citation"]["end"], 56);
        let (text, context) = with_reply("Why so?", &record);
        assert!(
            text.starts_with("[Done. I listed the folder and wrote standin.txt. one two](t3-context://v1/response/")
        );
        assert_eq!(context["records"][0]["itemId"], "i");
        let (quote, rest) = split(&text);
        assert_eq!((quote.as_deref(), &*rest), (record["label"].as_str(), "Why so?"));
    }

    #[test]
    fn a_long_response_is_cut_and_says_what_follows() {
        let record = record("e", "t", "m", "i", &"word ".repeat(200)).unwrap();
        assert_eq!(record["contextId"], "response_m");
        assert_eq!(record["citation"]["end"], 300);
        assert_eq!(record["citation"]["suffix"].as_str().unwrap().len(), AROUND);
        assert!(super::record("e", "t", "m", "i", "  ").is_none());
    }

    #[test]
    fn other_references_show_their_name() {
        let (quote, rest) = split("Look at [a.txt](t3-context://v1/file/x1) now");
        assert_eq!((quote, &*rest), (None, "Look at a.txt now"));
        assert_eq!(split("no [link](https://x.y)").1, "no [link](https://x.y)");
        assert_eq!(split("](t3-context://v1/").1, "](t3-context://v1/");
    }
}
