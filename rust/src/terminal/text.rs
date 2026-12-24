//! What a terminal printed, kept so that a window opened later shows the same screen.
//!
//! History leaves out questions to the terminal (such as "what are you?") and their answers:
//! showing them again would make the terminal answer again, into whatever runs then.

use std::collections::VecDeque;

const ESC: u8 = 0x1b;
/// Clients keep this much, so a longer control sequence can never be shown whole.
pub const MAX_CLIENT_BYTES: usize = 512 * 1024;
const MAX_REPLAYED_SEQUENCE: usize = 4096;
const MAX_LINES: usize = 5_000;
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_DELTAS: usize = 4_096;

/// Where a terminal is in a control sequence. Outside plain text it reads single bytes, so the
/// later bytes of a character can end a sequence too.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum State {
    #[default]
    Text,
    Escape,
    Intermediate,
    Control,
    Device,
    Other,
    System,
}

impl State {
    fn after(self, byte: u8) -> State {
        use State::*;
        match (self, byte) {
            (_, ESC) => Escape,
            (Text, _) | (_, 0x18 | 0x1a) => Text,
            (System, 0x07) => Text,
            (System, _) => System,
            (_, 0x90) => Device,
            (_, 0x9b) => Control,
            (_, 0x9d) => System,
            (_, 0x98 | 0x9e | 0x9f) => Other,
            (_, 0x80..=0x9f) => Text,
            (_, 0xa0..) => self,
            (Escape, 0x00..=0x1f | 0x7f) => Escape,
            (Escape, 0x20..=0x2f) => Intermediate,
            (Escape, b'[') => Control,
            (Escape, b']') => System,
            (Escape, b'P') => Device,
            (Escape, b'X' | b'^' | b'_') => Other,
            (Escape, _) => Text,
            (Intermediate, 0x30..=0x7e) => Text,
            (Control, 0x40..=0x7e) => Text,
            _ => self,
        }
    }

    fn after_all<'a>(self, bytes: impl IntoIterator<Item = &'a u8>) -> State {
        bytes
            .into_iter()
            .fold(self, |state, byte| state.after(*byte))
    }
}

/// How far a cut through `bytes` must move to be outside a character and a control sequence.
fn clean_cut(state: State, bytes: &[u8]) -> usize {
    let mut state = state;
    for (index, byte) in bytes.iter().enumerate() {
        if state == State::Text && byte & 0xc0 != 0x80 {
            return index;
        }
        state = state.after(*byte);
    }
    bytes.len()
}

/// The last `max` bytes of a text, or less where that would cut through something.
pub fn tail(text: &str, max: usize) -> &str {
    let Some(cut) = text
        .len()
        .checked_sub(max)
        .filter(|cut| *cut > 0 && max > 0)
    else {
        return if max == 0 { "" } else { text };
    };
    let (before, after) = text.as_bytes().split_at(cut);
    // An escape starts afresh from every state, so only what follows the last one matters.
    let start = before.iter().rposition(|byte| *byte == ESC);
    let state = start.map_or(State::Text, |start| State::Text.after_all(&before[start..]));
    &text[cut + clean_cut(state, after)..]
}

/// Takes the questions and answers out of a program's output, as it arrives in pieces.
#[derive(Default)]
pub struct Sanitizer {
    /// A control sequence whose end has not arrived. Starts with an escape.
    held: Vec<u8>,
    /// The held sequence outgrew what a client keeps, so only its first two bytes are here.
    oversized: bool,
}

enum Scan {
    /// The sequence goes on past the end of the input.
    Unfinished,
    Keep(usize),
    Replace(usize, String),
}

impl Sanitizer {
    pub fn is_clean(&self) -> bool {
        self.held.is_empty()
    }

    /// What of `data` belongs in history.
    pub fn push(&mut self, data: &str) -> String {
        if self.held.is_empty() && !data.as_bytes().contains(&ESC) {
            return data.to_owned();
        }
        let joined;
        let input = if self.held.is_empty() {
            data
        } else {
            let mut bytes = std::mem::take(&mut self.held);
            bytes.extend_from_slice(data.as_bytes());
            joined = String::from_utf8_lossy(&bytes).into_owned();
            &joined
        };
        let oversized = std::mem::take(&mut self.oversized);
        let bytes = input.as_bytes();
        let mut visible = String::with_capacity(input.len());
        let (mut kept, mut at) = (0, 0);
        while let Some(found) = bytes[at..].iter().position(|byte| *byte == ESC) {
            let start = at + found;
            match scan(bytes, start) {
                Scan::Unfinished => {
                    visible.push_str(&input[kept..start]);
                    let rest = &bytes[start..];
                    let too_long = rest.len() > MAX_CLIENT_BYTES;
                    self.oversized = too_long || (oversized && start == 0);
                    self.held = if self.oversized {
                        let end = (rest.last() == Some(&ESC)).then_some(ESC);
                        rest[..2].iter().copied().chain(end).collect()
                    } else {
                        rest.to_vec()
                    };
                    return visible;
                }
                Scan::Keep(end) if oversized && start == 0 => {
                    let whole = (end..).find(|end| input.is_char_boundary(*end));
                    at = whole.unwrap_or(input.len());
                    kept = at;
                }
                Scan::Keep(end) => at = end,
                Scan::Replace(end, text) => {
                    visible.push_str(&input[kept..start]);
                    visible.push_str(&text);
                    (kept, at) = (end, end);
                }
            }
        }
        visible.push_str(&input[kept..]);
        visible
    }

    /// After a clear: the controls inside an unfinished sequence have already run.
    pub fn cleared(&mut self) {
        if self.held.get(1) == Some(&b'[') {
            self.held.retain(|byte| *byte >= 0x10);
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The unfinished sequence for a window that starts now, or it would show the rest as text.
    pub fn replay(&self) -> String {
        let kept = if self.held.len() > MAX_REPLAYED_SEQUENCE {
            &self.held[..2]
        } else {
            &self.held[..]
        };
        String::from_utf8_lossy(kept).into_owned()
    }
}

/// Reads the control sequence at `start`, which holds an escape.
fn scan(input: &[u8], start: usize) -> Scan {
    let Some(kind) = input.get(start + 1) else {
        return Scan::Unfinished;
    };
    let content = start + 2;
    match kind {
        b'[' => {
            for (offset, byte) in input[content..].iter().enumerate() {
                let end = content + offset;
                match byte {
                    0x18 | 0x1a => return Scan::Keep(end + 1),
                    // The next sequence begins here, and this one never ran.
                    &ESC => return Scan::Replace(end, executed(&input[content..end])),
                    0x40..=0x7e if is_question(&input[content..end], *byte) => {
                        return Scan::Replace(end + 1, executed(&input[content..end]));
                    }
                    0x40..=0x7e => return Scan::Keep(end + 1),
                    0x80..=0x9f => return Scan::Keep(end),
                    _ => {}
                }
            }
            Scan::Unfinished
        }
        b']' | b'P' | b'^' | b'_' => {
            let system = *kind == b']';
            for (offset, byte) in input[content..].iter().enumerate() {
                let end = content + offset;
                let after = match byte {
                    0x07 if system => end + 1,
                    0x18 | 0x1a => end + 1,
                    &ESC => match input.get(end + 1) {
                        None => return Scan::Unfinished,
                        Some(b'\\') => end + 2,
                        Some(_) => end,
                    },
                    0x80..=0x9f if !system => return Scan::Keep(end),
                    _ => continue,
                };
                let text = String::from_utf8_lossy(&input[content..end]);
                return match kind {
                    b']' if asks_for_palette(&text) => Scan::Replace(after, "\u{1b}\\".into()),
                    b']' if asks_for_color(&text) => Scan::Replace(after, String::new()),
                    b'P' if asks_for_setting(&text) => Scan::Replace(after, String::new()),
                    _ => Scan::Keep(after),
                };
            }
            Scan::Unfinished
        }
        _ => {
            let rest = &input[start + 1..];
            let Some(at) = rest.iter().position(|byte| !(0x20..=0x2f).contains(byte)) else {
                return Scan::Unfinished;
            };
            let end = start + 1 + at;
            match rest[at] {
                b'Z' => Scan::Replace(end + 1, String::new()),
                0x30..=0x7e => Scan::Keep(end + 1),
                // Not a sequence after all, or the start of the next one.
                _ => Scan::Keep(end.max(start + 1)),
            }
        }
    }
}

/// Bytes a terminal acts on even in the middle of a sequence, such as a new line.
fn executed(content: &[u8]) -> String {
    let run = content.iter().filter(|byte| **byte < 0x10);
    run.map(|byte| char::from(*byte)).collect()
}

fn is_question(content: &[u8], last: u8) -> bool {
    let body: Vec<u8> = content
        .iter()
        .copied()
        .filter(|byte| (0x20..0x7f).contains(byte))
        .collect();
    let only = |allowed: &[u8], body: &[u8]| {
        body.iter()
            .all(|byte| byte.is_ascii_digit() || allowed.contains(byte))
    };
    match last {
        b'n' => true,
        b'R' => only(b";?", &body),
        b'c' => only(b"<>=;?", &body) && !body.contains(&b'<'),
        b'p' | b'y' => body
            .split_last()
            .is_some_and(|(end, rest)| *end == b'$' && only(b";?", rest)),
        b'q' => body
            .split_first()
            .is_some_and(|(first, rest)| *first == b'>' && only(b";", rest)),
        b'u' => body.first() == Some(&b'?'),
        _ => false,
    }
}

fn asks_for_setting(content: &str) -> bool {
    let rest = content.strip_prefix(['0', '1']).unwrap_or(content);
    let mut rest = rest.chars();
    matches!(rest.next(), Some('$' | '+')) && matches!(rest.next(), Some('q' | 'r'))
}

/// A question about the text, background or cursor color, or the answer to one. A lone color with
/// fewer than four digits is how programs set one, so that stays.
fn asks_for_color(content: &str) -> bool {
    let Some((code, value)) = content.split_once(';') else {
        return false;
    };
    if !matches!(code, "10" | "11" | "12") {
        return false;
    }
    let Some(color) = value.strip_prefix("rgb:") else {
        return value.starts_with('?');
    };
    let parts: Vec<_> = color.split('/').collect();
    let is_color = parts.len() == 3
        && parts.iter().all(|part| {
            (1..=4).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
    !is_color || parts.iter().all(|part| part.len() == 4)
}

fn asks_for_palette(content: &str) -> bool {
    let plain: String = content
        .chars()
        .filter(|character| *character >= ' ')
        .collect();
    let fields: Vec<_> = plain.split(';').filter(|field| !field.is_empty()).collect();
    fields.len() > 2
        && fields[0] == "4"
        && fields[1..]
            .iter()
            .enumerate()
            .all(|(at, field)| at % 2 == 0 || *field == "?")
}

/// Output since one event, so a window that lost its connection for a moment gets only the rest.
struct Delta {
    sequence: u64,
    bytes: usize,
    clean: bool,
}

/// The last lines a terminal printed.
#[derive(Default)]
pub struct History {
    text: VecDeque<u8>,
    newlines: usize,
    deltas: VecDeque<Delta>,
    /// Deltas after this one are complete, and whether it ended outside a sequence.
    from: (u64, bool),
    /// Bytes added since the text was last saved, or everything when `rewrite` is set.
    unsaved: usize,
    rewrite: bool,
}

impl History {
    pub fn new(text: &str) -> Self {
        let mut history = History::default();
        history.append(text);
        (history.unsaved, history.rewrite) = (0, true);
        history
    }

    fn append(&mut self, text: &str) {
        self.text.extend(text.as_bytes());
        self.newlines += count(text.as_bytes());
        self.unsaved += text.len();
        let open_line = usize::from(self.text.back().is_some_and(|byte| *byte != b'\n'));
        let mut cut = 0;
        let extra = (self.newlines + open_line).saturating_sub(MAX_LINES);
        if extra > 0 {
            let mut left = extra;
            for byte in &self.text {
                cut += 1;
                left -= usize::from(*byte == b'\n');
                if left == 0 {
                    break;
                }
            }
        }
        cut = cut.max(self.text.len().saturating_sub(MAX_BYTES));
        if cut > 0 {
            let mut state = State::default();
            let mut dropped = 0;
            for byte in &self.text {
                if dropped >= cut && state == State::Text && byte & 0xc0 != 0x80 {
                    break;
                }
                state = state.after(*byte);
                self.newlines -= usize::from(*byte == b'\n');
                dropped += 1;
            }
            self.text.drain(..dropped);
        }
    }

    pub fn record(&mut self, sequence: u64, text: &str, clean: bool) {
        self.append(text);
        self.deltas.push_back(Delta {
            sequence,
            bytes: text.len(),
            clean,
        });
        if self.deltas.len() > MAX_DELTAS
            && let Some(old) = self.deltas.pop_front()
        {
            self.from = (old.sequence, old.clean);
        }
    }

    pub fn clear(&mut self, sequence: u64, clean: bool) {
        *self = History {
            from: (sequence, clean),
            rewrite: true,
            ..History::default()
        };
    }

    /// Cursors from before this moment no longer fit.
    pub fn restart(&mut self, sequence: u64) {
        self.deltas.clear();
        self.from = (sequence, true);
    }

    pub fn text(&self) -> String {
        self.last(self.text.len())
    }

    fn last(&self, bytes: usize) -> String {
        let start = self.text.len() - bytes;
        let (left, right) = self.text.as_slices();
        let mut out = Vec::with_capacity(bytes);
        out.extend_from_slice(&left[start.min(left.len())..]);
        out.extend_from_slice(&right[start.saturating_sub(left.len())..]);
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Only what came after `sequence`, or nothing when that cannot be told.
    pub fn since(&self, sequence: u64, newest: u64, max: usize) -> Option<String> {
        if sequence < self.from.0 || sequence > newest {
            return None;
        }
        let split = self
            .deltas
            .partition_point(|delta| delta.sequence <= sequence);
        let clean = split
            .checked_sub(1)
            .map_or(self.from.1, |before| self.deltas[before].clean);
        let bytes: usize = self.deltas.range(split..).map(|delta| delta.bytes).sum();
        (clean && bytes <= max.min(self.text.len())).then(|| self.last(bytes))
    }

    pub fn is_unsaved(&self) -> bool {
        self.rewrite || self.unsaved > 0
    }

    /// The text to save, and whether it goes after what the file has.
    pub fn take_unsaved(&mut self, file_bytes: usize) -> (String, bool) {
        let append = !self.rewrite
            && self.unsaved <= self.text.len()
            && file_bytes + self.unsaved <= 2 * MAX_BYTES;
        let bytes = if append {
            self.unsaved
        } else {
            self.text.len()
        };
        (self.unsaved, self.rewrite) = (0, false);
        (self.last(bytes), append)
    }

    pub fn save_again(&mut self) {
        self.rewrite = true;
    }
}

fn count(bytes: &[u8]) -> usize {
    bytes.iter().filter(|byte| **byte == b'\n').count()
}

/// Takes back the special keyboard, mouse and screen modes that the last program had set.
const RESET_MODES: &str = "\u{1b}[?1049h\u{1b}[<100u\u{1b}[=0;1u\u{1b}[?1049l\
    \u{1b}[?1;9;66;67;1000;1002;1003;1004;1005;1006;1015;2004l\
    \u{1b}[?25;1035;1036h\u{1b}[<100u\u{1b}[=0;1u\u{1b}[>4m";

/// History of a terminal that ran before this server started, for a new shell below it.
pub fn inherited(history: &str) -> String {
    if !history.as_bytes().contains(&ESC) {
        return tail(history, MAX_CLIENT_BYTES).to_owned();
    }
    let kept = tail(history, MAX_CLIENT_BYTES - RESET_MODES.len() - 16);
    let mut screen = None;
    for piece in kept.split('\u{1b}').skip(1) {
        if piece.starts_with('c') {
            screen = None;
        }
        let Some(modes) = piece.strip_prefix("[?") else {
            continue;
        };
        let end = modes
            .find(|character: char| !(character.is_ascii_digit() || character == ';'))
            .unwrap_or(modes.len());
        let on = match modes[end..].chars().next() {
            Some('h') => true,
            Some('l') => false,
            _ => continue,
        };
        for mode in modes[..end].split(';') {
            if matches!(mode, "47" | "1047" | "1049") {
                screen = on.then(|| screen.unwrap_or(mode));
            }
        }
    }
    let leave = screen.map_or(String::new(), |mode| format!("\u{1b}7\u{1b}[?{mode}l"));
    format!("{kept}{leave}{RESET_MODES}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history_of(pieces: &[&str]) -> (String, String) {
        let mut sanitizer = Sanitizer::default();
        let visible = pieces.iter().map(|piece| sanitizer.push(piece)).collect();
        (visible, sanitizer.replay())
    }

    #[test]
    fn leaves_out_questions_and_answers_however_they_are_cut() {
        let input = "a\u{1b}[6nb\u{1b}[1;5Rc\u{1b}[>0;1cd\u{1b}[?2026$pe\u{1b}[>qf\u{1b}[?ug\
            \u{1b}]11;?\u{7}h\u{1b}P+q544e\u{1b}\\i\u{1b}Zj\u{1b}[31mk\u{1b}]0;title\u{7}l\
            \u{1b}[2 qm\u{1b}[un\u{1b}]4;1;?\u{7}o\u{1b}(Bé";
        let expected =
            "abcdefghij\u{1b}[31mk\u{1b}]0;title\u{7}l\u{1b}[2 qm\u{1b}[un\u{1b}\\o\u{1b}(Bé";
        assert_eq!(history_of(&[input]), (expected.into(), String::new()));
        let single: Vec<String> = input.chars().map(String::from).collect();
        let single: Vec<&str> = single.iter().map(String::as_str).collect();
        assert_eq!(history_of(&single), (expected.into(), String::new()));
    }

    #[test]
    fn colors_that_are_set_stay() {
        for kept in [
            "\u{1b}]11;rgb:1/2/3\u{7}",
            "\u{1b}]4;1;#fff\u{7}",
            "\u{1b}]10;#fff\u{7}",
        ] {
            assert_eq!(history_of(&[kept]).0, kept);
        }
        assert_eq!(history_of(&["\u{1b}]11;rgb:1111/2222/3333\u{7}"]).0, "");
    }

    #[test]
    fn holds_an_unfinished_sequence_and_gives_up_on_a_huge_one() {
        assert_eq!(history_of(&["x\u{1b}[3"]), ("x".into(), "\u{1b}[3".into()));
        let huge = "z".repeat(MAX_CLIENT_BYTES);
        let mut sanitizer = Sanitizer::default();
        assert_eq!(sanitizer.push(&format!("x\u{1b}]52;{huge}")), "x");
        assert_eq!(sanitizer.replay(), "\u{1b}]");
        assert_eq!(sanitizer.push(&huge), "");
        assert_eq!(sanitizer.push("zz\u{7}after"), "after");
        assert!(sanitizer.is_clean());
    }

    #[test]
    fn keeps_whole_lines_and_whole_sequences() {
        let mut history = History::default();
        for line in 0..MAX_LINES + 10 {
            history.append(&format!("{line}\r\n"));
        }
        assert!(history.text().starts_with("10\r\n"));
        assert_eq!(count(history.text().as_bytes()), MAX_LINES);

        assert_eq!(tail("abc\u{1b}[31mred", 5), "red");
        assert_eq!(tail("éé", 3), "é");
        assert_eq!(tail("abc", 9), "abc");
        assert_eq!(tail("abc", 0), "");
    }

    #[test]
    fn gives_only_what_a_window_missed() {
        let mut history = History::default();
        history.record(1, "one", true);
        history.record(3, "two", false);
        history.record(4, "three", true);
        assert_eq!(history.since(1, 5, 100).as_deref(), Some("twothree"));
        assert_eq!(history.since(2, 5, 100).as_deref(), Some("twothree"));
        assert_eq!(history.since(4, 5, 100).as_deref(), Some(""));
        // From inside a sequence, too much, from the future, or from before a clear.
        assert_eq!(history.since(3, 5, 100), None);
        assert_eq!(history.since(1, 5, 4), None);
        assert_eq!(history.since(6, 5, 100), None);
        history.clear(5, true);
        assert_eq!(history.since(4, 5, 100), None);
        assert_eq!(history.since(5, 5, 100).as_deref(), Some(""));
    }

    #[test]
    fn saves_only_what_is_new() {
        let mut history = History::new("old");
        assert_eq!(history.take_unsaved(0), ("old".into(), false));
        history.record(1, "new", true);
        assert_eq!(history.take_unsaved(3), ("new".into(), true));
        assert!(!history.is_unsaved());
        history.record(2, "x", true);
        assert_eq!(
            history.take_unsaved(2 * MAX_BYTES),
            ("oldnewx".into(), false)
        );
    }

    #[test]
    fn a_new_shell_leaves_the_screen_of_the_old_program() {
        let old = "a\u{1b}[?1049hvim";
        assert_eq!(
            inherited(old),
            format!("{old}\u{1b}7\u{1b}[?1049l{RESET_MODES}")
        );
        assert_eq!(
            inherited("a\u{1b}[?1049h\u{1b}[?1049l"),
            format!("a\u{1b}[?1049h\u{1b}[?1049l{RESET_MODES}")
        );
        assert_eq!(inherited("plain"), "plain");
    }
}
