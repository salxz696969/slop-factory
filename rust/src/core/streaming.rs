//! Which part of a growing answer to show: whole paragraphs, list items and code blocks, at most
//! every 400 ms, and all of it when the agent pauses. The rules are those of
//! `assistantStreaming.ts`, so an answer builds up the same way on screen.

use crate::App;
use crate::time;
use std::time::{Duration, Instant};

const BETWEEN: Duration = Duration::from_millis(400);
const PAUSE: Duration = Duration::from_millis(800);

#[derive(Default)]
pub struct Paragraphs {
    all: String,
    shown: usize,
    shown_at: Option<Instant>,
    due: Option<Instant>,
    /// Where the unfinished last line starts. Every line before it was looked at.
    line_start: usize,
    fence: Option<Fence>,
    /// The end of the last complete block.
    boundary: Option<usize>,
    after_title: bool,
}

struct Fence {
    marker: char,
    length: usize,
    indent: usize,
    /// A fence inside a list item ends with the item.
    minimum: usize,
}

fn indent(line: &str) -> usize {
    let mut column = 0;
    for letter in line.chars() {
        match letter {
            ' ' => column += 1,
            '\t' => column += 4 - column % 4,
            _ => break,
        }
    }
    column
}

/// The marker at the start of a list item and what follows it.
fn list_item(line: &str) -> Option<(&str, &str)> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let length = match line.as_bytes().get(digits)? {
        b'-' | b'*' | b'+' if digits == 0 => 1,
        b'.' | b')' if (1..=9).contains(&digits) => digits + 1,
        _ => return None,
    };
    let (marker, rest) = line.split_at(length);
    rest.starts_with([' ', '\t']).then_some((marker, rest))
}

fn fence(line: &str) -> Option<(char, usize)> {
    let marker = line
        .chars()
        .next()
        .filter(|letter| matches!(letter, '`' | '~'))?;
    let length = line.chars().take_while(|letter| *letter == marker).count();
    let info = &line[length..];
    (length >= 3 && !(marker == '`' && info.contains('`'))).then_some((marker, length))
}

/// A heading, or a line that is only bold: what comes next belongs to it.
fn is_title(line: &str) -> bool {
    let text = line.trim_start_matches(' ');
    if line.len() - text.len() > 3 {
        return false;
    }
    if is_heading(text) {
        return true;
    }
    let text = text.strip_suffix(':').unwrap_or(text);
    text.strip_prefix("**")
        .and_then(|text| text.strip_suffix("**"))
        .is_some_and(|text| !text.is_empty() && !text.contains("**"))
}

fn is_heading(line: &str) -> bool {
    let marks = line.bytes().take_while(|byte| *byte == b'#').count();
    (1..=6).contains(&marks)
        && line[marks..]
            .chars()
            .next()
            .is_none_or(|next| matches!(next, ' ' | '\t'))
}

impl Paragraphs {
    fn look_at(&mut self, start: usize, end: usize, next: usize) {
        let text = self.all[start..end]
            .trim_end_matches([' ', '\t', '\r'])
            .to_owned();
        let line = text.as_str();
        let bare = line.trim_start_matches([' ', '\t']);
        if self
            .fence
            .as_ref()
            .is_some_and(|open| open.minimum > 0 && !line.is_empty() && indent(line) < open.minimum)
        {
            self.fence = None;
        }
        let item = self.fence.is_none().then(|| list_item(bare)).flatten();
        if item.is_some() && start > 0 && !self.after_title {
            self.boundary = Some(start);
        }
        if let Some((marker, length)) = fence(bare) {
            match &self.fence {
                None => {
                    self.fence = Some(Fence {
                        marker,
                        length,
                        indent: indent(line),
                        minimum: 0,
                    });
                    self.after_title = false;
                }
                Some(open) => {
                    let closes = marker == open.marker
                        && length >= open.length
                        && indent(line) <= open.indent + 3
                        && bare.chars().count() == length;
                    if closes {
                        self.fence = None;
                        self.boundary = Some(next);
                    }
                }
            }
            return;
        }
        if self.fence.is_some() {
            return;
        }
        let inside = item.and_then(|(marker, rest)| {
            let column = indent(line) + marker.len() + indent(rest);
            let (marker, length) = fence(rest.trim_start_matches([' ', '\t']))?;
            Some(Fence {
                marker,
                length,
                indent: column,
                minimum: column,
            })
        });
        if inside.is_some() {
            self.fence = inside;
            self.after_title = false;
        } else if line.is_empty() && start > 0 {
            if !self.after_title {
                self.boundary = Some(next);
            }
        } else {
            if start > 0 && !self.after_title && is_heading(line) {
                self.boundary = Some(start);
            }
            self.after_title = is_title(line);
        }
    }

    /// Takes the next piece and gives back what to show now, when that is more than before.
    pub fn add(&mut self, piece: &str, now: Instant) -> Option<&str> {
        self.all.push_str(piece);
        if self.shown == self.all.len() {
            self.due = None;
            return None;
        }
        self.due = Some(now + PAUSE);
        if self.shown_at.is_some_and(|at| now - at < BETWEEN) {
            return None;
        }
        while let Some(length) = self.all[self.line_start..].find('\n') {
            let (start, end) = (self.line_start, self.line_start + length);
            self.look_at(start, end, end + 1);
            self.line_start = end + 1;
        }
        // The start of a next list item completes the one before it.
        let last = self.all[self.line_start..].trim_start_matches([' ', '\t']);
        let starts_item = self.fence.is_none()
            && self.line_start > 0
            && !self.after_title
            && list_item(last).is_some_and(|(_, rest)| !rest.trim().is_empty());
        let ready = if starts_item {
            self.line_start
        } else {
            self.boundary.unwrap_or(0)
        };
        if ready <= self.shown {
            return None;
        }
        self.show(ready, now)
    }

    fn show(&mut self, until: usize, now: Instant) -> Option<&str> {
        self.shown = until;
        self.shown_at = Some(now);
        self.due = (until < self.all.len()).then(|| now + PAUSE);
        Some(&self.all[..until])
    }

    /// Everything, once the agent has been quiet for a while.
    pub fn flush(&mut self, now: Instant) -> Option<&str> {
        self.due.filter(|due| *due <= now)?;
        self.show(self.all.len(), now)
    }
}

/// Waits for that moment, or for ever.
pub async fn until(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due.into()).await,
        None => std::future::pending().await,
    }
}

/// How a reply shows while it is written (`responseStreamingMode`).
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Whole,
    Paragraphs,
}

impl Mode {
    pub fn of(app: &App) -> Self {
        match app.settings.get()["responseStreamingMode"].as_str() {
            Some("turn") => Mode::Whole,
            _ => Mode::Paragraphs,
        }
    }
}

/// Text that arrives in pieces.
pub struct Writing {
    pub native: String,
    pub started: String,
    mode: Mode,
    text: Paragraphs,
}

impl Writing {
    pub fn new(native: String, mode: Mode) -> Self {
        Writing {
            native,
            started: time::now(),
            mode,
            text: Paragraphs::default(),
        }
    }

    /// All of it so far.
    pub fn text(&self) -> &str {
        &self.text.all
    }

    /// Adds a piece. Gives back what can be shown when that is more than before.
    pub fn add(&mut self, piece: &str) -> Option<&str> {
        if self.mode == Mode::Whole {
            self.text.all.push_str(piece);
            return None;
        }
        self.text.add(piece, Instant::now())
    }

    pub fn flush(&mut self) -> Option<&str> {
        self.text.flush(Instant::now())
    }

    /// When the text that was held back should be shown.
    pub fn due(&self) -> Option<Instant> {
        self.text.due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds the text letter by letter, with time enough between letters, and lists what showed.
    fn steps(text: &str) -> Vec<String> {
        let mut paragraphs = Paragraphs::default();
        let mut now = Instant::now();
        let mut out = Vec::new();
        for letter in text.chars() {
            now += BETWEEN;
            out.extend(paragraphs.add(&letter.to_string(), now).map(str::to_owned));
        }
        out
    }

    #[test]
    fn shows_whole_blocks() {
        assert_eq!(steps("One.\n\nTwo"), ["One.\n\n"]);
        assert_eq!(steps("# Title\n\nText.\n\nMore"), ["# Title\n\nText.\n\n"]);
        assert_eq!(steps("Items:\n- a\n- b"), ["Items:\n", "Items:\n- a\n"]);
        let code = "Code:\n\n```js\na\n\nb\n```\nAfter";
        assert_eq!(steps(code), ["Code:\n\n", "Code:\n\n```js\na\n\nb\n```\n"]);
    }

    #[test]
    fn a_pause_shows_the_rest() {
        let mut paragraphs = Paragraphs::default();
        let now = Instant::now();
        assert_eq!(paragraphs.add("half a sen", now), None);
        assert_eq!(paragraphs.flush(now), None);
        assert_eq!(paragraphs.flush(now + PAUSE).unwrap(), "half a sen");
        assert_eq!(paragraphs.due, None);
        // And it never takes back what it showed.
        assert_eq!(
            paragraphs.add("tence.\n\nN", now + PAUSE * 2).unwrap(),
            "half a sentence.\n\n"
        );
    }

    #[test]
    fn waits_between_two_updates() {
        let mut paragraphs = Paragraphs::default();
        let now = Instant::now();
        assert!(paragraphs.add("a\n\nb", now).is_some());
        assert!(paragraphs.add("\n\nc", now + BETWEEN / 2).is_none());
        assert_eq!(paragraphs.add("d", now + BETWEEN).unwrap(), "a\n\nb\n\n");
    }
}
