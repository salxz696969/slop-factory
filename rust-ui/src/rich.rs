//! Markdown in the message box looks like what it means while it is written. The text itself stays as it
//! was typed, because that is what is sent: only its signs are hidden or drawn as something else. Each
//! letter keeps its place in the laid out text, so the cursor needs no second way of counting.

use crate::chips::{self, Chip};
use crate::composer::take_shortcut;
use crate::file_icons;
use crate::highlight;
use crate::theme::{self, Type, body, icons, sm, tint};
use eframe::egui::{
    self, Color32, Event, FontFamily, FontId, Galley, Key, Modifiers, Rect, Shape, Ui, pos2,
    text::{CCursor, CCursorRange, LayoutJob, TextFormat},
    vec2,
};
use pulldown_cmark::{Event as Mark, Options, Parser, Tag};
use std::ops::Range;
use std::sync::Arc;

/// Longer texts are shown as they are, because they are laid out again with each letter.
const MOST: usize = 30_000;
/// The room for the icon of a chip.
const ICON: f32 = 20.0;

/// A block of code between its two fences, in bytes. Without an end it goes on to the end of the text.
#[derive(Clone, Debug, PartialEq)]
struct Fence {
    open: Range<usize>,
    language: String,
    code: Range<usize>,
    close: Option<Range<usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Plain,
    Heading(usize),
    Bullet,
    Number,
    Task(bool),
    Quote,
}

/// A line outside of code. `sign` is what stands before its words, such as `- `.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    all: Range<usize>,
    sign: Range<usize>,
    kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
enum Block {
    Line(Line),
    Fence(Fence),
}

fn kind_of(line: &str) -> (usize, Kind) {
    let hashes = line.bytes().take_while(|sign| *sign == b'#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        return (hashes + 1, Kind::Heading(hashes));
    }
    if line.starts_with("> ") {
        return (2, Kind::Quote);
    }
    let space = line.len() - line.trim_start_matches(' ').len();
    let rest = &line[space..];
    if ["- ", "* ", "+ "].iter().any(|sign| rest.starts_with(sign)) {
        for (sign, done) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
            if rest[2..].starts_with(sign) {
                return (space + 6, Kind::Task(done));
            }
        }
        // While a box for a task is being typed it is not a list yet.
        return (space + 2, Kind::Bullet);
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) && [". ", ") "].iter().any(|sign| rest[digits..].starts_with(sign)) {
        return (space + digits + 2, Kind::Number);
    }
    (0, Kind::Plain)
}

/// The language of a line that opens a block of code.
fn opens(line: &str) -> Option<&str> {
    let language = line.strip_prefix("```")?.trim();
    (!language.contains(['`', ' '])).then_some(language)
}

/// The name of a language as a person reads it.
pub(crate) fn language_name(id: &str) -> &str {
    match id.to_ascii_lowercase().as_str() {
        "" | "text" | "txt" | "plaintext" => "Plain text",
        "asm" | "assembly" | "s" => "Assembly",
        "bash" | "sh" | "shell" => "Bash",
        "cpp" | "c++" => "C++",
        "csharp" | "cs" | "c#" => "C#",
        "css" => "CSS",
        "graphql" => "GraphQL",
        "html" => "HTML",
        "javascript" | "js" => "JavaScript",
        "json" => "JSON",
        "jsx" => "JSX",
        "markdown" | "md" => "Markdown",
        "php" => "PHP",
        "powershell" => "PowerShell",
        "python" | "py" => "Python",
        "ruby" | "rb" => "Ruby",
        "rust" | "rs" => "Rust",
        "scss" => "SCSS",
        "sql" => "SQL",
        "toml" => "TOML",
        "tsx" => "TSX",
        "typescript" | "ts" => "TypeScript",
        "xml" => "XML",
        "yaml" | "yml" => "YAML",
        _ => id,
    }
}

/// Whether nothing in the text has a look of its own: commands for the shell, and long ones.
fn is_plain(text: &str) -> bool {
    text.starts_with('!') || text.len() > MOST
}

fn blocks(text: &str) -> Vec<Block> {
    let mut all: Vec<Block> = Vec::new();
    let mut open: Option<Fence> = None;
    let mut start = 0;
    for line in text.split('\n') {
        let range = start..start + line.len();
        start = range.end + 1;
        match &mut open {
            Some(fence) if line.trim_end() == "```" => {
                // The end of the line before the fence is no part of the code.
                fence.code.end = range.start.saturating_sub(1).max(fence.code.start);
                fence.close = Some(range);
                all.extend(open.take().map(Block::Fence));
            }
            Some(fence) => fence.code.end = range.end,
            None => match opens(line).filter(|_| range.end < text.len()) {
                Some(language) => {
                    let code = range.end + 1..range.end + 1;
                    open = Some(Fence { open: range, language: language.to_owned(), code, close: None });
                }
                None => {
                    let (sign, kind) = kind_of(line);
                    let sign = range.start..range.start + sign;
                    all.push(Block::Line(Line { all: range, sign, kind }));
                }
            },
        }
    }
    all.extend(open.map(Block::Fence));
    all
}

/// How a letter looks, by the words it stands in.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Look {
    bold: bool,
    slanted: bool,
    struck: bool,
    code: bool,
    /// A sign of Markdown: hidden, or dim while the cursor is in its words.
    sign: Option<bool>,
}

/// The pieces of the words of a line. `caret` is where the cursor stands.
fn pieces(words: &str, start: usize, chips: &[Chip], caret: Option<usize>) -> Vec<(Range<usize>, Look)> {
    let mut looks = vec![Look::default(); words.len()];
    // Words that would be something else at the start of a line are only words here.
    let options = Options::ENABLE_STRIKETHROUGH;
    let skipped = words.len() - words.trim_start().len();
    for (event, range) in Parser::new_ext(&words[skipped..], options).into_offset_iter() {
        let range = range.start + skipped..range.end + skipped;
        let sign = match &event {
            Mark::Start(Tag::Strong) | Mark::Start(Tag::Strikethrough) => 2,
            Mark::Start(Tag::Emphasis) => 1,
            Mark::Code(_) => words[range.clone()].bytes().take_while(|sign| *sign == b'`').count(),
            _ => continue,
        };
        // A single `~` strikes nothing in the web app.
        if range.len() < 2 * sign
            || (event == Mark::Start(Tag::Strikethrough) && !words[range.clone()].starts_with("~~"))
        {
            continue;
        }
        let whole = range.start + start..range.end + start;
        if chips.iter().any(|chip| chip.all.start < whole.start + sign && whole.start < chip.all.end) {
            continue;
        }
        let shown = caret.is_some_and(|caret| whole.start <= caret && caret <= whole.end);
        for (place, look) in looks[range.clone()].iter_mut().enumerate() {
            match event {
                Mark::Start(Tag::Strong) => look.bold = true,
                Mark::Start(Tag::Emphasis) => look.slanted = true,
                Mark::Start(Tag::Strikethrough) => look.struck = true,
                _ => look.code = true,
            }
            if place < sign || place >= range.len() - sign {
                look.sign = Some(shown);
            }
        }
    }
    let mut all: Vec<(Range<usize>, Look)> = Vec::new();
    for (at, _) in words.char_indices() {
        let end = at + words[at..].chars().next().map_or(1, char::len_utf8);
        match all.last_mut().filter(|(_, look)| *look == looks[at]) {
            Some((range, _)) => range.end = end + start,
            None => all.push((at + start..end + start, looks[at])),
        }
    }
    all
}

/// What is drawn behind or beside the text.
#[derive(Clone)]
enum Extra {
    /// The icon before the words of a chip.
    Chip(Chip),
    Code {
        fence: Fence,
        named: bool,
    },
    Quote(Range<usize>),
    /// The dot of a list, before the words that begin here.
    Dot(usize),
    Task {
        at: usize,
        done: bool,
    },
}

pub struct Laid {
    text: String,
    width: f32,
    caret: Option<usize>,
    pub galley: Arc<Galley>,
    extras: Vec<Extra>,
}

fn hidden(line: f32) -> TextFormat {
    TextFormat { color: Color32::TRANSPARENT, ..body(theme::text()).size(0.1, line).format() }
}

struct Pen<'a> {
    text: &'a str,
    job: LayoutJob,
    chips: Vec<Chip>,
    /// The chips with their icon, in the order of the text.
    icons: Vec<Chip>,
}

impl Pen<'_> {
    fn add(&mut self, range: Range<usize>, left: f32, format: TextFormat) {
        self.job.append(&self.text[range], left, format);
    }

    /// Words with their looks, and the files and threads in them.
    fn words(&mut self, range: Range<usize>, base: Type, caret: Option<usize>) {
        for (piece, look) in pieces(&self.text[range.clone()], range.start, &self.chips, caret) {
            let chips: Vec<Chip> = self.chips.clone();
            let mut at = piece.start;
            for chip in chips.iter().filter(|chip| chip.all.start < piece.end && piece.start < chip.all.end) {
                self.styled(at..chip.all.start.max(at), base, look);
                self.chip(chip, piece.start.max(chip.all.start)..piece.end.min(chip.all.end), base);
                at = piece.end.min(chip.all.end);
            }
            self.styled(at..piece.end, base, look);
        }
    }

    /// The part of a chip in this range, which is all of it where its words have one look.
    fn chip(&mut self, chip: &Chip, range: Range<usize>, base: Type) {
        let shown = TextFormat { background: tint(theme::primary(), 0.3), expand_bg: 3.0, ..base.format() };
        let parts = [
            (chip.all.start..chip.label.start, hidden(base.line)),
            (chip.label.clone(), shown),
            (chip.label.end..chip.all.end, hidden(base.line)),
        ];
        for (place, (part, format)) in parts.into_iter().enumerate() {
            // The icon stands before the words.
            let before = if place == 1 && part.start >= range.start { ICON } else { 0.0 };
            let part = part.start.max(range.start)..part.end.min(range.end);
            if part.start < part.end {
                self.add(part, before, format);
            }
        }
        if range.contains(&chip.label.start) {
            self.icons.push(chip.clone());
        }
    }

    fn styled(&mut self, range: Range<usize>, base: Type, look: Look) {
        if range.is_empty() {
            return;
        }
        let format = match look.sign {
            Some(false) => hidden(base.line),
            Some(true) => Type { color: tint(theme::muted(), 0.75), ..base }.format(),
            None => {
                let mut base = base;
                if look.bold {
                    base = base.weight(700.0);
                }
                let mut format = if look.code { base.code(theme::CODE_IN_DRAFT) } else { base.format() };
                if look.slanted && !look.code {
                    format.font_id.family = FontFamily::Name("italic".into());
                }
                if look.struck {
                    format.strikethrough = egui::Stroke::new(1.0, base.color);
                }
                if look.code {
                    format.background = tint(theme::muted(), 0.12);
                    format.expand_bg = 2.0;
                    // The background is as high as the words around it, and code is smaller.
                    format.background_margin = egui::Margin { top: -3, bottom: -2, ..egui::Margin::ZERO };
                }
                format
            }
        };
        self.add(range, 0.0, format);
    }

    /// A line in which the letters of its sign are drawn as something else.
    fn sign(&mut self, line: &Line, extras: &mut Vec<Extra>) {
        let look = body(theme::text());
        let sign = line.sign.clone();
        let source = &self.text[sign.clone()];
        let space = source.len() - source.trim_start_matches(' ').len();
        let left = space as f32 * 10.0;
        match line.kind {
            Kind::Plain => {}
            Kind::Heading(_) => self.add(sign, 0.0, hidden(24.0)),
            Kind::Quote => {
                self.add(sign, 14.8, hidden(look.line));
                extras.push(Extra::Quote(line.all.clone()));
            }
            Kind::Bullet => {
                extras.push(Extra::Dot(sign.end));
                self.add(sign, left + 20.0, hidden(look.line));
            }
            Kind::Number => {
                self.add(sign.start..sign.start + space, 0.0, hidden(look.line));
                let digits = sign.len() - space - 2;
                let left = left + (19.0 - digits as f32 * 8.5).max(0.0);
                self.add(sign.start + space..sign.end, left, look.format());
            }
            Kind::Task(done) => {
                extras.push(Extra::Task { at: sign.end, done });
                self.add(sign, left + 23.0, hidden(look.line));
            }
        }
    }

    fn fence(&mut self, fence: &Fence, caret: Option<usize>, extras: &mut Vec<Extra>) {
        let named = !caret.is_some_and(|caret| fence.open.start <= caret && caret <= fence.open.end);
        extras.push(Extra::Code { fence: fence.clone(), named });
        // Its name is drawn over it, unless it is just being changed.
        let color = if named { Color32::TRANSPARENT } else { theme::muted() };
        let head = Type { color, ..sm(theme::muted()).size(12.0, 38.0) }.mono().format();
        self.add(fence.open.start..fence.code.start.min(self.text.len()), 13.0, head);
        let base = sm(theme::text()).size(13.0, 17.875).mono();
        let code = &self.text[fence.code.clone()];
        let mut fresh = true;
        for (range, color, slanted) in highlight::colors(code, &fence.language) {
            for part in code[range.clone()].split_inclusive('\n') {
                let mut format = Type { color, ..base }.format();
                format.italics = slanted;
                self.job.append(part, if fresh { 13.0 } else { 0.0 }, format);
                fresh = part.ends_with('\n');
            }
        }
        if let Some(close) = &fence.close {
            // Without any code there is only one end of a line between the fences.
            if fence.code.end < close.start {
                self.add(fence.code.end..close.start, if fresh { 13.0 } else { 0.0 }, base.format());
            }
            self.add(close.clone(), 13.0, hidden(18.0));
        }
    }
}

fn lay(ui: &Ui, text: &str, width: f32, caret: Option<usize>) -> Laid {
    let mut pen = Pen { text, job: LayoutJob::default(), chips: chips::chips(text), icons: Vec::new() };
    let mut extras = Vec::new();
    if is_plain(text) {
        pen.job.append(text, 0.0, body(theme::text()).format());
    } else {
        for (place, block) in blocks(text).iter().enumerate() {
            let start = match block {
                Block::Line(line) => line.all.start,
                Block::Fence(fence) => fence.open.start,
            };
            if place > 0 {
                pen.add(start - 1..start, 0.0, body(theme::text()).format());
            }
            match block {
                Block::Line(line) => {
                    pen.sign(line, &mut extras);
                    let base = match line.kind {
                        Kind::Heading(1) => body(theme::text()).size(20.0, 32.0).weight(600.0),
                        Kind::Heading(2) => body(theme::text()).size(18.0, 29.0).weight(600.0),
                        Kind::Heading(3) => body(theme::text()).size(16.0, 26.0).weight(600.0),
                        Kind::Heading(_) => body(theme::text()).weight(600.0),
                        _ => body(theme::text()),
                    };
                    pen.words(line.sign.end..line.all.end, base, caret);
                }
                Block::Fence(fence) => pen.fence(fence, caret, &mut extras),
            }
        }
    }
    extras.extend(pen.icons.into_iter().map(Extra::Chip));
    let mut job = pen.job;
    job.wrap.max_width = width;
    let galley = ui.painter().layout_job(job);
    Laid { text: text.to_owned(), width, caret, galley, extras }
}

/// The text of the box as it is drawn. It is laid out again only when something about it changed.
pub fn lay_out(ui: &Ui, box_id: egui::Id, text: &str, width: f32, caret: Option<usize>) -> Arc<Laid> {
    let id = box_id.with("rich text");
    let caret = caret.map(|letters| byte_of(text, letters));
    let known: Option<Arc<Laid>> = ui.data(|data| data.get_temp(id));
    let scale = ui.pixels_per_point();
    let same = |laid: &Arc<Laid>| {
        laid.text == text && laid.width == width && laid.caret == caret && laid.galley.pixels_per_point == scale
    };
    known.filter(same).unwrap_or_else(|| {
        let laid = Arc::new(lay(ui, text, width, caret));
        ui.data_mut(|data| data.insert_temp(id, laid.clone()));
        laid
    })
}

/// What `lay_out` gave last for this box.
pub fn laid(ui: &Ui, box_id: egui::Id) -> Option<Arc<Laid>> {
    ui.data(|data| data.get_temp(box_id.with("rich text")))
}

fn byte_of(text: &str, letters: usize) -> usize {
    text.char_indices().nth(letters).map_or(text.len(), |(place, _)| place)
}

fn letters_of(text: &str, byte: usize) -> usize {
    text[..byte].chars().count()
}

impl Laid {
    /// The boxes and signs that belong to the text whose corner is at `at`, to lie behind it.
    pub fn extras(&self, ui: &Ui, at: egui::Pos2) -> Shape {
        let row = |byte: usize| {
            let cursor = CCursor::new(letters_of(&self.text, byte.min(self.text.len())));
            self.galley.pos_from_cursor(cursor).translate(at.to_vec2())
        };
        let mut shapes = Vec::new();
        for extra in &self.extras {
            match extra {
                Extra::Chip(chip) => {
                    let words = row(chip.label.start);
                    let place = Rect::from_min_max(pos2(words.left() - ICON, words.top()), words.left_bottom());
                    // The words have their own color behind them, which begins 3 points before them.
                    let place = place.with_max_x(words.left() - 3.0);
                    let round = egui::CornerRadius { nw: 3, sw: 3, ..egui::CornerRadius::ZERO };
                    shapes.push(Shape::rect_filled(place, round, tint(theme::primary(), 0.3)));
                }
                Extra::Quote(line) => {
                    let (first, last) = (row(line.start), row(line.end));
                    let bar = Rect::from_min_max(pos2(at.x, first.top()), pos2(at.x + 2.0, last.bottom()));
                    shapes.push(Shape::rect_filled(bar, 0.0, tint(theme::text(), 0.35)));
                }
                Extra::Dot(words) => {
                    let words = row(*words);
                    shapes.push(Shape::circle_filled(pos2(words.left() - 13.5, words.center().y), 2.6, theme::text()));
                }
                Extra::Task { at: end, done } => {
                    let words = row(*end);
                    let square = Rect::from_center_size(pos2(words.left() - 15.0, words.center().y), vec2(15.0, 15.0));
                    let fill = if *done { theme::primary() } else { theme::control_rest() };
                    shapes.push(Shape::rect_filled(square, 3.0, fill));
                    let line = egui::Stroke::new(1.0, if *done { fill } else { theme::icon() });
                    shapes.push(Shape::rect_stroke(square, 3.0, line, egui::StrokeKind::Inside));
                    if *done {
                        let look = FontId::new(12.0, FontFamily::Name("icons".into()));
                        let sign = ui.painter().layout_no_wrap(icons::CHECK.0.to_string(), look, theme::text());
                        shapes.push(Shape::galley(square.center() - sign.size() / 2.0, sign, theme::text()));
                    }
                }
                Extra::Code { fence, named } => {
                    let top = row(fence.open.start).top() + 6.0;
                    let bottom = match &fence.close {
                        Some(close) => row(close.start).top() + 9.0,
                        None => row(fence.code.end).bottom() + 8.0,
                    };
                    let place = Rect::from_min_max(pos2(at.x, top), pos2(at.x + self.width, bottom));
                    shapes.push(Shape::rect_filled(place, 8.0, theme::code_in_box()));
                    if *named {
                        let name = language_name(&fence.language);
                        let words = sm(theme::muted()).size(12.0, 16.0).lay(ui.painter(), name, self.width - 60.0);
                        shapes.push(Shape::galley(place.min + vec2(32.0, 10.0), words, theme::muted()));
                    }
                }
            }
        }
        Shape::Vec(shapes)
    }

    /// The icons of the languages, which can only be drawn over the boxes.
    pub fn icons(&self, ui: &Ui, at: egui::Pos2) {
        for extra in &self.extras {
            if let Extra::Chip(chip) = extra {
                let cursor = CCursor::new(letters_of(&self.text, chip.label.start));
                let words = self.galley.pos_from_cursor(cursor).translate(at.to_vec2());
                let place = pos2(words.left() - 17.0, words.center().y - 7.0);
                let target = &self.text[chip.label.end + 2..chip.all.end - 1];
                match crate::markdown::named(target) {
                    Some((icon, color)) => icon.at(ui.painter(), place, 14.0, color),
                    None => file_icons::draw(ui.painter(), place, 14.0, &self.text[chip.label.clone()]),
                }
            }
            if let Extra::Code { fence, named: true } = extra {
                let cursor = CCursor::new(letters_of(&self.text, fence.open.start));
                let top = at.y + self.galley.pos_from_cursor(cursor).top();
                let name = if fence.language.is_empty() { "text" } else { &fence.language };
                let place = at + vec2(13.0, top - at.y + 17.0);
                file_icons::draw(ui.painter(), place, 14.0, &file_icons::file_of_language(name));
            }
        }
    }
}

/// Signs before the words of a line that the cursor never stands in front of, in letters.
pub fn signs(text: &str) -> Vec<Range<usize>> {
    if is_plain(text) {
        return Vec::new();
    }
    let sign = |block: Block| match block {
        Block::Line(line) if !line.sign.is_empty() => Some(line.sign),
        _ => None,
    };
    let signs = blocks(text).into_iter().filter_map(sign);
    signs.map(|sign| letters_of(text, sign.start)..letters_of(text, sign.end)).collect()
}

/// What a key for a new line does to the text: the new text and where the cursor goes, in bytes.
/// `sends` says that the key would send the message where it has no other meaning. Nothing is a plain key.
fn new_line(text: &str, caret: usize, sends: bool) -> Option<(String, usize)> {
    if is_plain(text) {
        return None;
    }
    let put =
        |from: usize, to: usize, words: &str| (format!("{}{words}{}", &text[..from], &text[to..]), from + words.len());
    let start = text[..caret].rfind('\n').map_or(0, |at| at + 1);
    let end = text[caret..].find('\n').map_or(text.len(), |at| caret + at);
    let block = blocks(text).into_iter().find(|block| match block {
        Block::Line(line) => line.all.start <= caret && caret <= line.all.end,
        Block::Fence(fence) => {
            fence.open.start <= caret && caret <= fence.close.as_ref().map_or(fence.code.end, |close| close.end)
        }
    })?;
    match block {
        Block::Fence(fence) => {
            if caret <= fence.open.end {
                return sends.then(|| put(caret, caret, "\n"));
            }
            if let Some(close) = fence.close.as_ref().filter(|close| close.start <= caret) {
                // Whoever closes a block by hand gets rid of the end that was put there for them.
                let rest = &text[close.end..];
                let again = rest.strip_prefix("\n```").filter(|rest| rest.is_empty() || rest.starts_with('\n'));
                return Some(match again {
                    Some(_) => put(close.end, close.end + 4, "\n"),
                    None if sends => return None,
                    None => put(close.end, close.end, "\n"),
                });
            }
            let line = &text[start..end];
            // Two empty lines at the end of the code lead out of it.
            let last = end == fence.code.end && line.trim().is_empty();
            if let Some(close) = fence.close.as_ref().filter(|_| last && text[..start].ends_with("\n\n")) {
                let (out, _) = put(start - 2, end, "");
                let after = close.end - (end - (start - 2));
                let next = if out[after..].starts_with('\n') { "" } else { "\n" };
                return Some((format!("{}{next}{}", &out[..after], &out[after..]), after + 1));
            }
            let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
            let indent = &line[..indent.min(caret - start)];
            Some(put(caret, caret, &format!("\n{indent}")))
        }
        Block::Line(line) => {
            if caret == line.all.end && opens(&text[line.all.clone()]).is_some() {
                let (out, at) = put(caret, caret, "\n\n```");
                return Some((out, at - 4));
            }
            if sends || matches!(line.kind, Kind::Plain | Kind::Heading(_)) || caret < line.sign.end {
                return None;
            }
            // An empty entry ends the list. Without an empty line the next words would belong to the last entry.
            if line.sign.end == line.all.end {
                return Some(put(line.all.start, line.all.end, if line.all.start > 0 { "\n" } else { "" }));
            }
            let sign = &text[line.sign.clone()];
            let next = match line.kind {
                Kind::Task(_) => sign.replace(['x', 'X'], " "),
                Kind::Number => {
                    let digits: String = sign.trim().chars().take_while(char::is_ascii_digit).collect();
                    let next = digits.parse::<u64>().map_or(1, |number| number + 1);
                    sign.replacen(&digits, &next.to_string(), 1)
                }
                _ => sign.to_owned(),
            };
            Some(put(caret, caret, &format!("\n{next}")))
        }
    }
}

fn cursor_of(ui: &Ui, box_id: egui::Id) -> Option<CCursorRange> {
    egui::TextEdit::load_state(ui.ctx(), box_id)?.cursor.char_range()
}

fn set_cursor(ui: &Ui, box_id: egui::Id, letters: usize) {
    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), box_id) {
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(letters))));
        state.store(ui.ctx(), box_id);
    }
}

/// Keys that mean something else in lists and code. Called before the box gets them.
pub fn keys(ui: &Ui, box_id: egui::Id, text: &mut String) {
    let Some(cursor) = cursor_of(ui, box_id).filter(CCursorRange::is_empty) else { return };
    let caret = byte_of(text, cursor.primary.index.0);
    let pressed = |shift: bool| {
        ui.input(|input| {
            input.events.iter().any(|event| {
                matches!(event, Event::Key { key: Key::Enter, pressed: true, modifiers, .. }
                    if modifiers.shift == shift && !modifiers.ctrl && !modifiers.alt && !modifiers.command)
            })
        })
    };
    let held = if pressed(true) { Modifiers::SHIFT } else { Modifiers::NONE };
    if (held.shift || pressed(false))
        && let Some((new, at)) = new_line(text, caret, !held.shift)
    {
        ui.input_mut(|input| take_shortcut(input, held, Key::Enter));
        *text = new;
        return set_cursor(ui, box_id, letters_of(text, at));
    }
    // Words after the end of a block of code begin a line of their own.
    let writes = ui.input(|input| input.events.iter().any(|event| matches!(event, Event::Text(_) | Event::Paste(_))));
    let closes = |block: &Block| matches!(block, Block::Fence(Fence { close: Some(close), .. }) if close.end == caret);
    let types_fence =
        ui.input(|input| input.events.iter().any(|event| matches!(event, Event::Text(text) if text == "`")));
    if writes && !types_fence && !is_plain(text) && blocks(text).iter().any(closes) {
        text.insert(caret, '\n');
        set_cursor(ui, box_id, letters_of(text, caret + 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_have_the_look_that_their_signs_say() {
        let kinds = |text: &str| -> Vec<Kind> {
            let kind = |block| match block {
                Block::Line(line) => line.kind,
                Block::Fence(_) => panic!("no code"),
            };
            blocks(text).into_iter().map(kind).collect()
        };
        let text = "# Title\n- one\n1. first\n- [x] done\n> said\n#1 is\n-x\n1986.\n  * two";
        let wanted = [
            Kind::Heading(1),
            Kind::Bullet,
            Kind::Number,
            Kind::Task(true),
            Kind::Quote,
            Kind::Plain,
            Kind::Plain,
            Kind::Plain,
            Kind::Bullet,
        ];
        assert_eq!(kinds(text), wanted);
    }

    #[test]
    fn code_goes_from_fence_to_fence() {
        let fences = |text: &str| -> Vec<(String, String)> {
            let fence = |block| match block {
                Block::Fence(fence) => Some((fence.language, text[fence.code].to_owned())),
                Block::Line(_) => None,
            };
            blocks(text).into_iter().filter_map(fence).collect()
        };
        let one = |name: &str, code: &str| vec![(name.to_owned(), code.to_owned())];
        assert_eq!(fences("a\n```ts\nlet a\nb\n```\nc"), one("ts", "let a\nb"));
        assert_eq!(fences("```\n```"), one("", ""));
        assert_eq!(fences("```\na\n"), one("", "a\n"));
        // Until the line ends, it can still become something else.
        assert_eq!(fences("```ts"), []);
        assert_eq!(fences("```a b```\nc"), []);
    }

    #[test]
    fn words_lose_their_signs_unless_the_cursor_is_there() {
        let shown = |text: &str, caret| -> Vec<String> {
            let all = pieces(text, 0, &chips::chips(text), caret).into_iter();
            all.filter(|(_, look)| look.sign == Some(false)).map(|(range, _)| text[range].to_owned()).collect()
        };
        assert_eq!(shown("a **b** `c` ~~d~~ *e*", None), ["**", "**", "`", "`", "~~", "~~", "*", "*"]);
        assert_eq!(shown("a **b** `c`", Some(4)), ["`", "`"]);
        assert_eq!(shown("snake_case_name 2 * 3 * 4 ~e~", None), Vec::<String>::new());
        // The name of a file keeps its signs.
        assert_eq!(shown("see [a_b_.rs](src/_a_b_.rs) _x_", None), ["_", "_"]);
    }

    #[test]
    fn a_new_line_goes_on_with_lists_and_code() {
        // `|` is the cursor.
        let press = |text: &str, sends: bool| {
            let caret = text.find('|').unwrap();
            let (mut out, at) = new_line(&text.replace('|', ""), caret, sends)?;
            out.insert(at, '|');
            Some(out)
        };
        let is = |text: &str| Some(text.to_owned());
        assert_eq!(press("- one|", false), is("- one\n- |"));
        assert_eq!(press("- one\n- |", false), is("- one\n\n|"));
        assert_eq!(press("> |", false), is("|"));
        assert_eq!(press("9. nine|", false), is("9. nine\n10. |"));
        assert_eq!(press("- [x] a|b", false), is("- [x] a\n- [ ] |b"));
        assert_eq!(press("words|", false), None);
        for text in ["- one|", "words|", "```ts\na\n```|", "!ls\n```|"] {
            assert_eq!(press(text, true), None, "{text} is sent");
        }
        for sends in [true, false] {
            assert_eq!(press("```ts|", sends), is("```ts\n|\n```"));
            assert_eq!(press("```\n  a|\n```", sends), is("```\n  a\n  |\n```"));
            assert_eq!(press("```\na\n\n|\n```", sends), is("```\na\n```\n|"));
            assert_eq!(press("```\na\n```|\n```", sends), is("```\na\n```\n|"));
        }
    }

    #[test]
    fn every_letter_keeps_its_place() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for text in [
                "",
                "\n\n",
                "# T\n\n- **ខ្មែរ** [a_b.rs](src/a_b.rs) `x`\n1. a\n- [ ] t\n> q\n```ts\nconst a = 1;\n\n```\nend",
                "**[a.rs](a.rs) b** *c",
                "```\n```",
                "```\n\n```",
                "```rs\nfn a() {}",
                "```rs\n",
                "!ls **x**",
            ] {
                for caret in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
                    let laid = lay(ui, text, 300.0, Some(caret));
                    assert_eq!(laid.galley.job.text, text);
                    let _ = laid.extras(ui, egui::Pos2::ZERO);
                }
            }
        });
        out.textures_delta.clear();
    }
}
