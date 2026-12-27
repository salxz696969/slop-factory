//! A reply that has just arrived is written out: how fast, and which part of a growing text can be shown.

use eframe::egui::remap_clamp;

/// Letters in a second for a short reply.
const PACE: f32 = 1800.0;
/// How long a usual reply that comes as a whole takes, and how much longer a very long one.
const USUAL: f32 = 0.16;
const LONGER: f32 = 0.06;
/// How long a word fades in.
const FADE: f32 = 0.045;
/// Pieces that come closer together than this are one.
const BURST: f64 = 0.1;

/// How long this many letters take.
fn takes(letters: f32) -> f32 {
    (letters / PACE).min(USUAL) + remap_clamp(letters, 4_000.0..=20_000.0, 0.0..=LONGER)
}

/// How far a reply is written. The numbers are letters as they are shown, without the signs of Markdown.
#[derive(Clone, Debug)]
pub struct Writing {
    from: f32,
    start: f64,
    speed: f32,
    total: f32,
    /// What is before this place was there already and does not fade in again.
    solid: f32,
    /// When the newest pieces came, and how long after those before them.
    came: f64,
    gap: f64,
    height: f32,
    measured: f64,
    settled: bool,
}

/// What of a text shows now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub at: f32,
    /// So many letters before `at` are on their way from invisible to full.
    pub edge: f32,
    pub solid: f32,
}

impl Cut {
    pub fn shown(&self, letter: f32) -> f32 {
        if letter < self.solid { 1.0 } else { ((self.at - letter) / self.edge).clamp(0.0, 1.0) }
    }
}

impl Writing {
    /// The first `solid` letters are on the screen already.
    pub fn new(solid: usize, now: f64) -> Self {
        let solid = solid as f32;
        let (gap, measured) = (f64::INFINITY, now);
        Writing {
            from: solid,
            start: now,
            speed: 0.0,
            total: solid,
            solid,
            came: now,
            gap,
            height: 0.0,
            measured,
            settled: false,
        }
    }

    fn edge(&self) -> f32 {
        (self.speed * FADE).clamp(0.5, 1_200.0)
    }

    fn at(&self, now: f64) -> f32 {
        (self.from + self.speed * (now - self.start) as f32).min(self.total + self.edge())
    }

    pub fn cut(&self, now: f64) -> Cut {
        Cut { at: self.at(now), edge: self.edge(), solid: self.solid }
    }

    pub fn is_done(&self, now: f64) -> bool {
        self.at(now) >= self.total + self.edge()
    }

    /// It is written, and as high as it gets.
    pub fn is_over(&self, now: f64) -> bool {
        self.is_done(now) && self.settled
    }

    /// The text has this many letters now. The pace follows what waits, so that the text is never far behind.
    pub fn grow(&mut self, letters: usize, now: f64) {
        let letters = letters as f32;
        let mut at = self.at(now);
        if self.is_done(now) {
            (at, self.solid) = (self.total, self.total);
        }
        if now - self.came > BURST {
            self.gap = now - self.came;
            self.came = now;
        }
        self.total = letters;
        self.solid = self.solid.min(letters);
        (self.from, self.start) = (at.min(letters), now);
        let waits = letters - self.from;
        if waits > 0.0 {
            let next = (self.gap * 1.3).max(0.2) as f32;
            self.speed = waits / takes(waits).min(next).max(0.05);
        }
    }

    /// The height follows the words. A new line makes room for itself within some pictures, not at once.
    pub fn height(&mut self, goal: f32, now: f64) -> f32 {
        let step = (now - self.measured) as f32;
        self.measured = now;
        if self.height == 0.0 || goal < self.height {
            self.height = goal;
        }
        self.height += (goal - self.height) * (1.0 - (-step / 0.04).exp());
        self.height = self.height.max(goal - 26.0);
        self.settled = goal - self.height < 0.2;
        if self.settled {
            self.height = goal;
        }
        self.height
    }
}

/// The part of a growing text that can be shown as what it is: no signs of Markdown whose other end is not there
/// yet, no line of code and no row of a table before its end.
pub fn settled(text: &str) -> &str {
    let mut fence: Option<(char, usize)> = None;
    // Where the paragraph begins that is not over yet.
    let mut open = 0;
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let whole = line.ends_with('\n');
        let bare = line.trim();
        let sign = bare.chars().next().filter(|sign| matches!(sign, '`' | '~'));
        let length = sign.map_or(0, |sign| bare.chars().take_while(|it| *it == sign).count());
        let end = start + line.len();
        match (fence, sign) {
            (Some(_), _) if !whole => return &text[..start],
            (Some((known, least)), Some(sign)) if sign == known && length >= least && bare.len() == length => {
                (fence, open) = (None, end);
            }
            (Some(_), _) => {}
            (None, Some(sign)) if length >= 3 && !bare[length..].contains('`') => {
                if !whole {
                    return &text[..start];
                }
                fence = Some((sign, length));
            }
            _ if bare.is_empty() => open = end,
            _ => {}
        }
        start = end;
    }
    if fence.is_some() {
        return text;
    }
    let part = &text[open..];
    let last = part.rfind('\n').map_or(0, |end| end + 1);
    &text[..open + table(part, last).or_else(|| marks(part, last)).or_else(|| spans(part)).unwrap_or(part.len())]
}

/// Where a table begins that has no second line yet, or its row that is not over.
fn table(part: &str, last: usize) -> Option<usize> {
    let lines: Vec<&str> = part.split_inclusive('\n').collect();
    let rows = lines.iter().rev().take_while(|line| line.trim_start().starts_with('|')).count();
    let begin: usize = lines[..lines.len() - rows].iter().map(|line| line.len()).sum();
    match rows {
        0 => None,
        1 => Some(begin),
        2 if last < part.len() => Some(begin),
        _ => (last < part.len()).then_some(last),
    }
}

/// The last line when it has nothing yet but the signs of a heading, a list or a quote.
fn marks(part: &str, last: usize) -> Option<usize> {
    let line = part[last..].trim();
    let number = line.trim_start_matches(|sign: char| sign.is_ascii_digit());
    let is_number = number.len() < line.len() && matches!(number, "" | "." | ")");
    (!line.is_empty() && (is_number || line.chars().all(|sign| "-*+>#=_~`".contains(sign)))).then_some(last)
}

/// Where bold words, code or a link begin that have no end yet.
fn spans(part: &str) -> Option<usize> {
    /// Signs that stay alone for longer than this are just signs.
    const MOST: usize = 400;
    let mut at = 0;
    let mut before = ' ';
    while let Some(sign) = part[at..].chars().next() {
        let rest = &part[at..];
        let run = rest.chars().take_while(|it| *it == sign).count();
        let after = &rest[run * sign.len_utf8()..];
        let waits = match sign {
            '\\' => {
                at += 1 + after.chars().next().map_or(0, char::len_utf8);
                before = 'a';
                continue;
            }
            '`' => match after.find(&rest[..run]) {
                Some(end) => {
                    at += run * 2 + end;
                    before = 'a';
                    continue;
                }
                None => true,
            },
            '*' | '_' | '~' if run <= 3 && (sign != '~' || run == 2) => {
                let opens = !before.is_alphanumeric() && !after.starts_with(char::is_whitespace);
                opens && !after.contains(&rest[..run])
            }
            '[' => match after.find(']') {
                None => true,
                Some(end) if end + 1 == after.len() => true,
                Some(end) => after[end + 1..].starts_with('(') && !after[end + 1..].contains(')'),
            },
            '!' if after.is_empty() => true,
            '<' => after.starts_with(|it: char| it.is_ascii_alphabetic() || "/!".contains(it)) && !after.contains('>'),
            _ => false,
        };
        if waits && rest.len() <= MOST {
            // A picture begins with the sign before it.
            return Some(if sign == '[' && before == '!' { at - 1 } else { at });
        }
        before = sign;
        at += run * sign.len_utf8();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_signs_wait_for_their_other_end() {
        for (text, shown) in [
            ("Some words", "Some words"),
            ("A **bold", "A "),
            ("A **bold** wo", "A **bold** wo"),
            ("A **bold*", "A "),
            ("Use `car", "Use "),
            ("Use `cargo` and [the", "Use `cargo` and "),
            ("See [the book](https://a", "See "),
            ("See [the book]", "See "),
            ("See [the book] or", "See [the book] or"),
            ("2 * 3 and a_b", "2 * 3 and a_b"),
            ("Words\n\n#", "Words\n\n"),
            ("Words\n\n## He", "Words\n\n## He"),
            ("- one\n-", "- one\n"),
            ("- one\n2", "- one\n"),
            ("Words\n\n```ru", "Words\n\n"),
            ("```rust\nlet a = 1;\nlet", "```rust\nlet a = 1;\n"),
            ("```rust\nlet a = 1;\n```\nThen", "```rust\nlet a = 1;\n```\nThen"),
            ("Words\n\n| a | b |\n", "Words\n\n"),
            ("| a | b |\n| - | -", ""),
            ("| a | b |\n| - | - |\n| 1 |", "| a | b |\n| - | - |\n"),
            ("Hi <b", "Hi "),
            ("a < b", "a < b"),
            ("Ends \\", "Ends \\"),
        ] {
            assert_eq!(settled(text), shown, "{text:?}");
        }
        let long = format!("A *lone sign {}", "word ".repeat(100));
        assert_eq!(settled(&long), long, "what never ends is shown after all");
    }

    /// When a text that grows like this is written, in seconds after its last piece.
    fn end(pieces: &[(f64, usize)]) -> f64 {
        let mut writing = Writing::new(0, pieces[0].0);
        for (time, letters) in pieces {
            writing.grow(*letters, *time);
        }
        let last = pieces.last().unwrap().0;
        (0..1_000).map(|step| f64::from(step) / 100.0).find(|time| writing.is_done(last + time)).unwrap()
    }

    #[test]
    fn the_pace_follows_what_waits() {
        assert!(end(&[(0.0, 1)]) < 0.11);
        assert!(end(&[(0.0, 40)]) < 0.4);
        let usual = end(&[(0.0, 1_600)]);
        assert!((0.15..0.23).contains(&usual), "{usual}");
        // The same in pieces within some milliseconds, as an agent sends it after a tool call.
        let lump: Vec<_> = (0u32..8).map(|piece| (f64::from(piece) / 1_000.0, (piece as usize + 1) * 200)).collect();
        assert!((0.15..0.23).contains(&end(&lump)), "{}", end(&lump));
        assert!(end(&[(0.0, 20_000)]) <= 0.28 && end(&[(0.0, 400_000)]) <= 0.28);
        let stream: Vec<_> = (0u32..100).map(|piece| (f64::from(piece) * 0.04, (piece as usize + 1) * 12)).collect();
        assert!(end(&stream) < 0.4, "{}", end(&stream));
        let paragraphs: Vec<_> = (0u32..8).map(|piece| (f64::from(piece) * 0.4, (piece as usize + 1) * 300)).collect();
        assert!(end(&paragraphs) < 0.8, "{}", end(&paragraphs));
    }

    #[test]
    fn it_only_goes_forward() {
        let mut writing = Writing::new(0, 0.0);
        writing.grow(300, 0.0);
        let half = writing.cut(0.08);
        assert!(half.at > 100.0 && half.at < 200.0 && half.shown(0.0) == 1.0 && half.shown(half.at) == 0.0);
        let before = writing.cut(0.08).at;
        writing.grow(600, 0.08);
        assert!((writing.cut(0.08).at - before).abs() < 0.01);
        assert!(writing.is_done(3.0));
        // What is there stays while the next part fades in.
        writing.grow(700, 3.0);
        let cut = writing.cut(3.0);
        assert_eq!((cut.shown(599.0), cut.shown(601.0)), (1.0, 0.0));
        let first = writing.height(100.0, 3.0);
        let next = writing.height(130.0, 3.016);
        assert!(first == 100.0 && next > 103.0 && next < 130.0, "{next}");
        assert_eq!(writing.height(130.0, 4.0), 130.0);
    }
}
