//! Live inline Markdown editing for `.md` files: renders headings, formatting, links, lists, tasks,
//! quotes, rules, tables, code blocks and local project pictures in place while keeping the underlying
//! Markdown text exact so cursors, selection, undo and multi-edit work directly.

use crate::composer::take_shortcut;
use crate::file_icons;
use crate::highlight;
use crate::rich::language_name;
use crate::theme::{self, Type, body, icons, sm, tint};
use eframe::egui::{
    self, Color32, CornerRadius, Event, FontFamily, FontId, Galley, Key, Modifiers, Pos2, Rect, Shape, Stroke, Ui,
    Vec2, pos2,
    text::{CCursor, CCursorRange, LayoutJob, TextFormat},
    vec2,
};
use pulldown_cmark::{Event as Mark, LinkType, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// Files larger than this open as a read-only page or plain source so typing stays instant.
pub const MOST: usize = 128 * 1024;
fn prose_color() -> Color32 {
    theme::mix(theme::text(), 0.92, theme::canvas())
}
fn quote_text() -> Color32 {
    theme::mix(theme::text(), 0.78, theme::canvas())
}

#[derive(Clone, Debug, PartialEq)]
struct Frontmatter {
    open: Range<usize>,
    close: Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
struct Fence {
    open: Range<usize>,
    language: String,
    code: Range<usize>,
    close: Option<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Table {
    rows: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Plain,
    Heading(usize),
    Rule,
    Bullet,
    Number,
    Task { done: bool, mark: usize },
    Quote { depth: usize },
    Image { target: Range<usize> },
}

#[derive(Clone, Debug, PartialEq)]
struct Line {
    all: Range<usize>,
    sign: Range<usize>,
    kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
enum Block {
    Frontmatter(Frontmatter),
    Fence(Fence),
    Table(Table),
    Line(Line),
}

fn is_rule(line: &str) -> bool {
    let trimmed = line.trim();
    let Some(first) = trimmed.bytes().next().filter(|b| matches!(b, b'-' | b'*' | b'_')) else { return false };
    let mut count = 0;
    for byte in trimmed.bytes() {
        if byte == first {
            count += 1;
        } else if byte != b' ' && byte != b'\t' {
            return false;
        }
    }
    count >= 3
}

/// Leading fence opener: up to 3 spaces, then 3+ backticks or tildes, then optional language.
fn opens_fence(line: &str) -> Option<(u8, usize, &str)> {
    let space = line.bytes().take_while(|b| *b == b' ').count();
    if space > 3 {
        return None;
    }
    let rest = &line[space..];
    let ch = *rest.as_bytes().first()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let count = rest.bytes().take_while(|b| *b == ch).count();
    if count < 3 {
        return None;
    }
    let info = rest[count..].trim();
    if ch == b'`' && info.contains('`') {
        return None;
    }
    let language = info.split([' ', ',', '{']).next().unwrap_or_default();
    Some((ch, count, language))
}

fn closes_fence(line: &str, ch: u8, min_count: usize) -> bool {
    let space = line.bytes().take_while(|b| *b == b' ').count();
    if space > 3 {
        return false;
    }
    let rest = line[space..].trim_end_matches([' ', '\t']);
    rest.len() >= min_count && rest.bytes().all(|b| b == ch)
}

fn is_table_delimiter(line: &str) -> bool {
    let trimmed = line.trim();
    if !trimmed.contains('-') || !trimmed.contains('|') {
        return false;
    }
    trimmed.bytes().all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
}

fn standalone_image(line: &str, line_start: usize) -> Option<Range<usize>> {
    let leading = line.len() - line.trim_start_matches(' ').len();
    let trimmed = line[leading..].trim_end_matches(' ');
    if !trimmed.starts_with("![") || !trimmed.ends_with(')') {
        return None;
    }
    let mid = trimmed.find("](")?;
    if trimmed[2..mid].contains(['[', ']']) {
        return None;
    }
    let inner = &trimmed[mid + 2..trimmed.len() - 1];
    let target = inner.trim();
    let target = target.strip_prefix('<').and_then(|s| s.strip_suffix('>')).unwrap_or(target);
    let target = target.split_whitespace().next().unwrap_or_default();
    if target.is_empty() || target.contains(['(', ')']) {
        return None;
    }
    let offset = target.as_ptr() as usize - line.as_ptr() as usize;
    Some(line_start + offset..line_start + offset + target.len())
}

fn kind_of(line: &str, start: usize) -> (usize, Kind) {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        return (hashes + 1, Kind::Heading(hashes));
    }
    if is_rule(line) {
        return (0, Kind::Rule);
    }
    // Blockquote: one or more `>` markers with optional spaces between them.
    let mut pos = line.bytes().take_while(|b| *b == b' ').count();
    let mut depth = 0;
    while line.as_bytes().get(pos) == Some(&b'>') {
        depth += 1;
        pos += 1;
        if line.as_bytes().get(pos) == Some(&b' ') {
            pos += 1;
        }
        while line.as_bytes().get(pos) == Some(&b' ') && line.as_bytes().get(pos + 1) == Some(&b'>') {
            pos += 1;
        }
    }
    if depth > 0 {
        return (pos, Kind::Quote { depth });
    }
    let space = line.len() - line.trim_start_matches(' ').len();
    let rest = &line[space..];
    if ["- ", "* ", "+ "].iter().any(|sign| rest.starts_with(sign)) {
        for (sign, done) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
            if rest[2..].starts_with(sign) {
                return (space + 6, Kind::Task { done, mark: start + space + 3 });
            }
        }
        return (space + 2, Kind::Bullet);
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) && [". ", ") "].iter().any(|sign| rest[digits..].starts_with(sign)) {
        return (space + digits + 2, Kind::Number);
    }
    if let Some(target) = standalone_image(line, start) {
        return (0, Kind::Image { target });
    }
    (0, Kind::Plain)
}

fn blocks(text: &str) -> Vec<Block> {
    let lines: Vec<Range<usize>> = {
        let mut out = Vec::new();
        let mut start = 0;
        for line in text.split('\n') {
            let end = start + line.len();
            out.push(start..end);
            start = end + 1;
        }
        out
    };
    let mut all = Vec::new();
    let mut i = 0;
    // YAML frontmatter at the very top of a file.
    if lines.len() >= 3
        && text[lines[0].clone()].trim_end() == "---"
        && let Some(end_idx) = (2..lines.len()).find(|&j| matches!(text[lines[j].clone()].trim_end(), "---" | "..."))
        && (1..end_idx).any(|j| text[lines[j].clone()].contains(':'))
        && (1..end_idx).all(|j| {
            let s = text[lines[j].clone()].trim();
            s.is_empty() || s.contains(':') || s.starts_with('-') || s.starts_with('#')
        })
    {
        all.push(Block::Frontmatter(Frontmatter { open: lines[0].clone(), close: lines[end_idx].clone() }));
        i = end_idx + 1;
    }
    while i < lines.len() {
        let range = lines[i].clone();
        let line = &text[range.clone()];
        if let Some((ch, count, language)) = opens_fence(line).filter(|_| range.end < text.len()) {
            let open = range.clone();
            let code_start = range.end + 1;
            let mut code_end = code_start;
            let mut close = None;
            i += 1;
            while i < lines.len() {
                let r = lines[i].clone();
                if closes_fence(&text[r.clone()], ch, count) {
                    code_end = r.start.saturating_sub(1).max(code_start);
                    close = Some(r);
                    i += 1;
                    break;
                }
                code_end = r.end;
                i += 1;
            }
            all.push(Block::Fence(Fence { open, language: language.to_owned(), code: code_start..code_end, close }));
            continue;
        }
        if line.contains('|') && i + 1 < lines.len() && is_table_delimiter(&text[lines[i + 1].clone()]) {
            let mut rows = vec![lines[i].clone(), lines[i + 1].clone()];
            i += 2;
            while i < lines.len() {
                let r = lines[i].clone();
                let s = &text[r.clone()];
                if s.trim().is_empty() || !s.contains('|') {
                    break;
                }
                rows.push(r);
                i += 1;
            }
            all.push(Block::Table(Table { rows }));
            continue;
        }
        let (sign_len, kind) = kind_of(line, range.start);
        let sign = range.start..range.start + sign_len;
        all.push(Block::Line(Line { all: range, sign, kind }));
        i += 1;
    }
    all
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Look {
    bold: bool,
    slanted: bool,
    struck: bool,
    code: bool,
    link: Option<Color32>,
    /// Markdown syntax marker: `Some(false)` hidden, `Some(true)` shown dimly while cursor is inside.
    sign: Option<bool>,
}

struct InlineSpan {
    all: Range<usize>,
    kind: SpanKind,
}

enum SpanKind {
    Strong,
    Emphasis,
    Strikethrough,
    Code(usize),
    Link { prefix: Range<usize>, label: Range<usize>, suffix: Range<usize>, url: String, color: Color32 },
}

#[derive(Clone)]
struct InlineLink {
    label: Range<usize>,
    url: String,
    color: Color32,
}

fn pieces(words: &str, start: usize, caret: Option<usize>) -> (Vec<(Range<usize>, Look)>, Vec<InlineLink>) {
    if words.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut looks = vec![Look::default(); words.len()];
    let skipped = words.len() - words.trim_start().len();
    let options = Options::ENABLE_STRIKETHROUGH;

    struct OpenLink {
        range: Range<usize>,
        is_image: bool,
        link_type: LinkType,
        url: String,
        max_child_end: usize,
    }

    let mut spans: Vec<InlineSpan> = Vec::new();
    let mut link_stack: Vec<OpenLink> = Vec::new();

    for (event, raw) in Parser::new_ext(&words[skipped..], options).into_offset_iter() {
        let range = raw.start + skipped..raw.end + skipped;
        for open in &mut link_stack {
            if range.end < open.range.end && range.end > open.max_child_end {
                open.max_child_end = range.end;
            }
        }
        match event {
            Mark::Start(Tag::Strong) => {
                let s = words.as_bytes();
                if range.len() >= 4
                    && ((&s[range.start..range.start + 2] == b"**" && &s[range.end - 2..range.end] == b"**")
                        || (&s[range.start..range.start + 2] == b"__" && &s[range.end - 2..range.end] == b"__"))
                {
                    spans.push(InlineSpan { all: range, kind: SpanKind::Strong });
                }
            }
            Mark::Start(Tag::Emphasis) => {
                let s = words.as_bytes();
                if range.len() >= 2
                    && ((s[range.start] == b'*' && s[range.end - 1] == b'*')
                        || (s[range.start] == b'_' && s[range.end - 1] == b'_'))
                {
                    spans.push(InlineSpan { all: range, kind: SpanKind::Emphasis });
                }
            }
            Mark::Start(Tag::Strikethrough) => {
                let s = words.as_bytes();
                if range.len() >= 4
                    && &s[range.start..range.start + 2] == b"~~"
                    && &s[range.end - 2..range.end] == b"~~"
                {
                    spans.push(InlineSpan { all: range, kind: SpanKind::Strikethrough });
                }
            }
            Mark::Code(_) => {
                let s = words.as_bytes();
                let ticks = s[range.clone()].iter().take_while(|b| **b == b'`').count();
                if ticks > 0 && range.len() >= 2 * ticks && s[range.end - ticks..range.end].iter().all(|b| *b == b'`') {
                    spans.push(InlineSpan { all: range, kind: SpanKind::Code(ticks) });
                }
            }
            Mark::Start(Tag::Link { link_type, dest_url, .. }) => {
                let prefix_len = if link_type == LinkType::Inline { 1 } else { 0 };
                link_stack.push(OpenLink {
                    max_child_end: (range.start + prefix_len).min(range.end),
                    range,
                    is_image: false,
                    link_type,
                    url: dest_url.into_string(),
                });
            }
            Mark::Start(Tag::Image { link_type, dest_url, .. }) => {
                let prefix_len = if link_type == LinkType::Inline { 2 } else { 0 };
                link_stack.push(OpenLink {
                    max_child_end: (range.start + prefix_len).min(range.end),
                    range,
                    is_image: true,
                    link_type,
                    url: dest_url.into_string(),
                });
            }
            Mark::End(TagEnd::Link | TagEnd::Image) => {
                if let Some(open) = link_stack.pop() {
                    let slice = &words[open.range.clone()];
                    let color = if open.is_image {
                        theme::link_picture()
                    } else {
                        let (_, c) = crate::links::look_of(&open.url);
                        if c == theme::muted() { theme::link() } else { c }
                    };
                    match open.link_type {
                        LinkType::Inline => {
                            let prefix_len = if open.is_image { 2 } else { 1 };
                            let wants_open = if open.is_image { "![" } else { "[" };
                            if slice.starts_with(wants_open)
                                && slice.ends_with(')')
                                && open.max_child_end >= open.range.start + prefix_len
                                && open.max_child_end <= open.range.end
                                && words[open.max_child_end..open.range.end].starts_with("](")
                            {
                                let prefix = open.range.start..open.range.start + prefix_len;
                                let label = open.range.start + prefix_len..open.max_child_end;
                                let suffix = open.max_child_end..open.range.end;
                                spans.push(InlineSpan {
                                    all: open.range,
                                    kind: SpanKind::Link { prefix, label, suffix, url: open.url, color },
                                });
                            }
                        }
                        LinkType::Autolink | LinkType::Email
                            if slice.starts_with('<') && slice.ends_with('>') && slice.len() > 2 =>
                        {
                            let prefix = open.range.start..open.range.start + 1;
                            let label = open.range.start + 1..open.range.end - 1;
                            let suffix = open.range.end - 1..open.range.end;
                            let url = if open.link_type == LinkType::Email && !open.url.starts_with("mailto:") {
                                format!("mailto:{}", open.url)
                            } else {
                                open.url
                            };
                            spans.push(InlineSpan {
                                all: open.range,
                                kind: SpanKind::Link { prefix, label, suffix, url, color },
                            });
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    // Active if caret is inside this span or any overlapping span (so `***hi***` reveals cleanly together).
    let mut active: Vec<bool> = spans
        .iter()
        .map(|span| caret.is_some_and(|c| span.all.start + start <= c && c <= span.all.end + start))
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for i in 0..spans.len() {
            if !active[i] {
                continue;
            }
            for j in 0..spans.len() {
                if !active[j] && spans[i].all.start < spans[j].all.end && spans[j].all.start < spans[i].all.end {
                    active[j] = true;
                    changed = true;
                }
            }
        }
    }

    let mut links = Vec::new();
    for (span, shown) in spans.iter().zip(active) {
        let mark_sign = |looks: &mut [Look], range: Range<usize>, show: bool| {
            for look in &mut looks[range] {
                look.sign = Some(look.sign == Some(true) || show);
            }
        };
        match &span.kind {
            SpanKind::Strong => {
                for look in &mut looks[span.all.clone()] {
                    look.bold = true;
                }
                mark_sign(&mut looks, span.all.start..span.all.start + 2, shown);
                mark_sign(&mut looks, span.all.end - 2..span.all.end, shown);
            }
            SpanKind::Emphasis => {
                for look in &mut looks[span.all.clone()] {
                    look.slanted = true;
                }
                mark_sign(&mut looks, span.all.start..span.all.start + 1, shown);
                mark_sign(&mut looks, span.all.end - 1..span.all.end, shown);
            }
            SpanKind::Strikethrough => {
                for look in &mut looks[span.all.clone()] {
                    look.struck = true;
                }
                mark_sign(&mut looks, span.all.start..span.all.start + 2, shown);
                mark_sign(&mut looks, span.all.end - 2..span.all.end, shown);
            }
            SpanKind::Code(ticks) => {
                for look in &mut looks[span.all.clone()] {
                    look.code = true;
                }
                mark_sign(&mut looks, span.all.start..span.all.start + *ticks, shown);
                mark_sign(&mut looks, span.all.end - *ticks..span.all.end, shown);
            }
            SpanKind::Link { prefix, label, suffix, url, color } => {
                for look in &mut looks[label.clone()] {
                    look.link = Some(*color);
                }
                let keep_visible = shown || label.is_empty();
                mark_sign(&mut looks, prefix.clone(), keep_visible);
                mark_sign(&mut looks, suffix.clone(), keep_visible);
                if !label.is_empty() {
                    let label = label.start + start..label.end + start;
                    links.push(InlineLink { label, url: url.clone(), color: *color });
                }
            }
        }
    }

    let mut out: Vec<(Range<usize>, Look)> = Vec::new();
    for (at, ch) in words.char_indices() {
        let end = at + ch.len_utf8();
        match out.last_mut().filter(|(_, look)| *look == looks[at]) {
            Some((range, _)) => range.end = end + start,
            None => out.push((at + start..end + start, looks[at])),
        }
    }
    (out, links)
}

#[derive(Clone)]
enum Extra {
    Frontmatter { open: usize, close: usize },
    HeadingRule(usize),
    Rule(usize),
    Quote { range: Range<usize>, depth: usize },
    Dot { at: usize, level: usize },
    Task { at: usize, done: bool, mark: usize },
    Code { fence: Fence, named: bool },
    Table { rows: Vec<Range<usize>>, rule_row: Option<usize> },
    Picture { at: usize, address: String, size: Vec2 },
    Link(InlineLink),
}

pub struct Laid {
    text: String,
    width: f32,
    caret: Option<usize>,
    pic_sig: Vec<(String, [u32; 2])>,
    pub galley: Arc<Galley>,
    extras: Vec<Extra>,
}

fn hidden(line: f32) -> TextFormat {
    TextFormat { color: Color32::TRANSPARENT, ..body(theme::text()).size(0.1, line).format() }
}

fn prose() -> Type {
    body(prose_color()).size(15.5, 24.0)
}

struct Pen<'a> {
    text: &'a str,
    job: LayoutJob,
}

impl Pen<'_> {
    fn add(&mut self, range: Range<usize>, left: f32, format: TextFormat) {
        if !range.is_empty() {
            self.job.append(&self.text[range], left, format);
        }
    }

    fn words(&mut self, range: Range<usize>, base: Type, caret: Option<usize>, extras: &mut Vec<Extra>) {
        let (runs, links) = pieces(&self.text[range.clone()], range.start, caret);
        for (piece, look) in runs {
            self.styled(piece, 0.0, base, look);
        }
        extras.extend(links.into_iter().map(Extra::Link));
    }

    fn styled(&mut self, range: Range<usize>, left: f32, base: Type, look: Look) {
        if range.is_empty() {
            return;
        }
        let format = match look.sign {
            Some(false) => hidden(base.line),
            Some(true) => Type { color: tint(theme::muted(), 0.65), ..base }.format(),
            None => {
                let mut base = base;
                if look.bold {
                    base = base.weight(700.0);
                }
                if let Some(color) = look.link {
                    base.color = color;
                }
                let mut format = if look.code { base.code(theme::CODE_IN_CHAT) } else { base.format() };
                if look.slanted && !look.code {
                    format.font_id.family = FontFamily::Name("italic".into());
                }
                if look.struck {
                    format.strikethrough = Stroke::new(1.0, base.color);
                }
                if let Some(color) = look.link {
                    format.underline = Stroke::new(1.0, tint(color, 0.55));
                }
                if look.code {
                    format.background = tint(theme::text(), 0.09);
                    format.expand_bg = 0.0;
                    format.background_margin = egui::Margin { left: 4, right: 4, top: 0, bottom: 1 };
                    format.background_corner_radius = CornerRadius::same(4);
                }
                format
            }
        };
        self.add(range, left, format);
    }

    fn sign(&mut self, line: &Line, base: Type, extras: &mut Vec<Extra>) {
        let sign = line.sign.clone();
        let source = &self.text[sign.clone()];
        let space = source.len() - source.trim_start_matches(' ').len();
        let left = space as f32 * 10.0;
        match line.kind {
            Kind::Plain | Kind::Rule | Kind::Image { .. } => {}
            Kind::Heading(_) => self.add(sign, 0.0, hidden(base.line)),
            Kind::Quote { depth } => {
                self.add(sign, 14.8 * depth as f32, hidden(base.line));
                extras.push(Extra::Quote { range: line.all.clone(), depth });
            }
            Kind::Bullet => {
                extras.push(Extra::Dot { at: sign.end, level: space / 2 });
                self.add(sign, left + 20.0, hidden(base.line));
            }
            Kind::Number => {
                self.add(sign.start..sign.start + space, 0.0, hidden(base.line));
                let digits = sign.len().saturating_sub(space + 2);
                let pad = left + (20.0 - digits as f32 * 8.5).max(0.0);
                let num = Type { color: theme::muted(), ..base }.weight(500.0).format();
                self.add(sign.start + space..sign.end, pad, num);
            }
            Kind::Task { done, mark } => {
                extras.push(Extra::Task { at: sign.end, done, mark });
                self.add(sign, left + 24.0, hidden(base.line));
            }
        }
    }

    fn frontmatter(&mut self, fm: &Frontmatter, extras: &mut Vec<Extra>) {
        extras.push(Extra::Frontmatter { open: fm.open.start, close: fm.close.start });
        let dim = sm(tint(theme::muted(), 0.65)).size(12.5, 20.0).mono().format();
        let body_fmt = sm(theme::muted()).size(12.5, 20.0).mono().format();
        self.add(fm.open.clone(), 12.0, dim.clone());
        let middle = &self.text[fm.open.end..fm.close.start];
        let mut at = fm.open.end;
        for part in middle.split_inclusive('\n') {
            let end = at + part.len();
            let indent = if at > fm.open.end { 12.0 } else { 0.0 };
            self.add(at..end, indent, body_fmt.clone());
            at = end;
        }
        self.add(fm.close.clone(), 12.0, dim);
    }

    fn fence(&mut self, fence: &Fence, caret: Option<usize>, extras: &mut Vec<Extra>) {
        let named = !caret.is_some_and(|c| fence.open.start <= c && c <= fence.open.end);
        extras.push(Extra::Code { fence: fence.clone(), named });
        let color = if named { Color32::TRANSPARENT } else { theme::muted() };
        let head = Type { color, ..sm(theme::muted()).size(12.0, 36.0) }.mono().format();
        self.add(fence.open.start..fence.code.start.min(self.text.len()), 14.0, head);
        let base = sm(theme::text()).size(13.0, 19.0).mono();
        let code = &self.text[fence.code.clone()];
        let mut fresh = true;
        for (range, color, slanted) in highlight::colors(code, &fence.language) {
            for part in code[range.clone()].split_inclusive('\n') {
                let mut format = Type { color, ..base }.format();
                format.italics = slanted;
                self.job.append(part, if fresh { 14.0 } else { 0.0 }, format);
                fresh = part.ends_with('\n');
            }
        }
        if let Some(close) = &fence.close {
            if fence.code.end < close.start {
                self.add(fence.code.end..close.start, if fresh { 14.0 } else { 0.0 }, base.format());
            }
            let editing_close = caret.is_some_and(|c| close.start <= c && c <= close.end);
            let close_fmt =
                if editing_close { sm(theme::muted()).size(12.0, 19.0).mono().format() } else { hidden(18.0) };
            self.add(close.clone(), 14.0, close_fmt);
        }
    }

    fn table(&mut self, table: &Table, caret: Option<usize>, extras: &mut Vec<Extra>) {
        let mut rule_row = None;
        for (idx, row) in table.rows.iter().enumerate() {
            if idx > 0 {
                self.add(row.start - 1..row.start, 0.0, sm(prose_color()).size(13.0, 22.0).mono().format());
            }
            if idx == 1 {
                let editing = caret.is_some_and(|c| row.start <= c && c <= row.end);
                if editing {
                    self.add(row.clone(), 10.0, sm(tint(theme::muted(), 0.65)).size(13.0, 22.0).mono().format());
                } else {
                    self.add(row.clone(), 10.0, hidden(8.0));
                    rule_row = Some(row.start);
                }
                continue;
            }
            let base = if idx == 0 {
                sm(theme::text()).size(13.0, 24.0).weight(600.0).mono()
            } else {
                sm(prose_color()).size(13.0, 23.0).mono()
            };
            let pipe = Type { color: tint(theme::muted(), 0.35), ..base }.format();
            let line = &self.text[row.clone()];
            let mut in_code = false;
            let mut seg_start = 0;
            let mut first = true;
            for (at, ch) in line.char_indices() {
                if ch == '`' {
                    in_code = !in_code;
                } else if ch == '|' && !in_code {
                    if at > seg_start {
                        self.table_cell(row.start + seg_start..row.start + at, base, caret, first, extras);
                        first = false;
                    }
                    self.add(row.start + at..row.start + at + 1, if first { 10.0 } else { 0.0 }, pipe.clone());
                    first = false;
                    seg_start = at + 1;
                }
            }
            if seg_start < line.len() {
                self.table_cell(row.start + seg_start..row.end, base, caret, first, extras);
            }
        }
        extras.push(Extra::Table { rows: table.rows.clone(), rule_row });
    }

    fn table_cell(
        &mut self,
        range: Range<usize>,
        base: Type,
        caret: Option<usize>,
        leading: bool,
        extras: &mut Vec<Extra>,
    ) {
        if leading {
            let (runs, links) = pieces(&self.text[range.clone()], range.start, caret);
            for (i, (piece, look)) in runs.into_iter().enumerate() {
                self.styled(piece, if i == 0 { 10.0 } else { 0.0 }, base, look);
            }
            extras.extend(links.into_iter().map(Extra::Link));
        } else {
            self.words(range, base, caret, extras);
        }
    }
}

fn picture_sig(sizes: &HashMap<String, Vec2>) -> Vec<(String, [u32; 2])> {
    let mut sig: Vec<_> = sizes.iter().map(|(k, v)| (k.clone(), [v.x.to_bits(), v.y.to_bits()])).collect();
    sig.sort_by(|a, b| a.0.cmp(&b.0));
    sig
}

fn lay(ui: &Ui, text: &str, width: f32, caret: Option<usize>, pictures: &HashMap<String, Vec2>) -> Laid {
    let mut pen = Pen { text, job: LayoutJob::default() };
    let mut extras = Vec::new();
    let nl_fmt = prose().format();
    for (place, block) in blocks(text).iter().enumerate() {
        let start = match block {
            Block::Frontmatter(fm) => fm.open.start,
            Block::Fence(fence) => fence.open.start,
            Block::Table(table) => table.rows[0].start,
            Block::Line(line) => line.all.start,
        };
        if place > 0 {
            pen.add(start - 1..start, 0.0, nl_fmt.clone());
        }
        match block {
            Block::Frontmatter(fm) => pen.frontmatter(fm, &mut extras),
            Block::Fence(fence) => pen.fence(fence, caret, &mut extras),
            Block::Table(table) => pen.table(table, caret, &mut extras),
            Block::Line(line) => match &line.kind {
                Kind::Rule => {
                    let editing = caret.is_some_and(|c| line.all.start <= c && c <= line.all.end);
                    if editing {
                        pen.add(line.all.clone(), 0.0, sm(tint(theme::muted(), 0.65)).size(14.0, 24.0).mono().format());
                    } else {
                        pen.add(line.all.clone(), 0.0, hidden(24.0));
                        extras.push(Extra::Rule(line.all.start));
                    }
                }
                Kind::Image { target } => {
                    let address = &text[target.clone()];
                    let editing = caret.is_some_and(|c| line.all.start <= c && c <= line.all.end);
                    if !editing && let Some(&nat) = pictures.get(address) {
                        let scale = (width / nat.x.max(1.0)).min(420.0 / nat.y.max(1.0)).min(1.0);
                        let size = nat * scale;
                        pen.add(line.all.clone(), 0.0, hidden(size.y + 16.0));
                        extras.push(Extra::Picture { at: line.all.start, address: address.to_owned(), size });
                    } else {
                        pen.words(line.all.clone(), prose(), caret, &mut extras);
                    }
                }
                _ => {
                    let base = match line.kind {
                        Kind::Heading(1) => body(theme::text()).size(30.0, 42.0).weight(600.0),
                        Kind::Heading(2) => body(theme::text()).size(23.0, 34.0).weight(600.0),
                        Kind::Heading(3) => body(theme::text()).size(19.0, 28.0).weight(600.0),
                        Kind::Heading(4) => body(theme::text()).size(16.0, 24.0).weight(600.0),
                        Kind::Heading(5) => body(theme::muted()).size(15.0, 23.0).weight(600.0),
                        Kind::Heading(_) => body(theme::muted()).size(14.0, 22.0).weight(600.0),
                        Kind::Quote { .. } => body(quote_text()).size(15.5, 24.0),
                        Kind::Task { done: true, .. } => body(tint(prose_color(), 0.65)).size(15.5, 24.0),
                        _ => prose(),
                    };
                    if matches!(line.kind, Kind::Heading(1 | 2)) {
                        extras.push(Extra::HeadingRule(line.all.end));
                    }
                    pen.sign(line, base, &mut extras);
                    pen.words(line.sign.end..line.all.end, base, caret, &mut extras);
                }
            },
        }
    }
    let mut job = pen.job;
    job.wrap.max_width = width;
    let galley = ui.painter().layout_job(job);
    Laid { text: text.to_owned(), width, caret, pic_sig: picture_sig(pictures), galley, extras }
}

pub fn lay_out(
    ui: &Ui,
    cached: &mut Option<Arc<Laid>>,
    text: &str,
    width: f32,
    caret: Option<usize>,
    pictures: &HashMap<String, Vec2>,
) -> Arc<Laid> {
    let caret = caret.map(|letters| byte_of(text, letters));
    let scale = ui.pixels_per_point();
    let sig = picture_sig(pictures);
    let same = |laid: &Arc<Laid>| {
        laid.text == text
            && (laid.width - width).abs() < 0.5
            && laid.caret == caret
            && laid.pic_sig == sig
            && laid.galley.pixels_per_point == scale
    };
    if let Some(laid) = cached.as_ref().filter(|laid| same(laid)) {
        return laid.clone();
    }
    let laid = Arc::new(lay(ui, text, width, caret, pictures));
    *cached = Some(laid.clone());
    laid
}

fn byte_of(text: &str, letters: usize) -> usize {
    text.char_indices().nth(letters).map_or(text.len(), |(place, _)| place)
}

fn letters_of(text: &str, byte: usize) -> usize {
    let mut end = byte.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].chars().count()
}

impl Laid {
    fn row_at(&self, at: Pos2, byte: usize) -> Rect {
        let cursor = CCursor::new(letters_of(&self.text, byte.min(self.text.len())));
        self.galley.pos_from_cursor(cursor).translate(at.to_vec2())
    }

    fn task_rect(&self, at: Pos2, end: usize) -> Rect {
        let words = self.row_at(at, end);
        Rect::from_center_size(pos2(words.left() - 15.0, words.center().y), vec2(15.0, 15.0))
    }

    /// Clicks on task checkboxes toggle `[ ]` <-> `[x]` before the text box handles the click.
    pub fn click_tasks(&self, ui: &Ui, body: Rect, at: Pos2, text: &mut String) -> bool {
        let pos = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } => Some(*pos),
                _ => None,
            })
        });
        let Some(pos) = pos.filter(|pos| body.contains(*pos)) else { return false };
        for extra in &self.extras {
            if let Extra::Task { at: end, mark, .. } = extra {
                let rect = self.task_rect(at, *end).expand(3.0);
                if rect.contains(pos) && matches!(text.as_bytes().get(*mark), Some(b' ' | b'x' | b'X')) {
                    let next = if text.as_bytes()[*mark] == b' ' { "x" } else { " " };
                    text.replace_range(*mark..*mark + 1, next);
                    ui.input_mut(|input| {
                        input.events.retain(|event| {
                            !matches!(event, Event::PointerButton { button: egui::PointerButton::Primary, .. })
                        });
                    });
                    ui.ctx().request_repaint();
                    return true;
                }
            }
        }
        false
    }

    /// Shapes drawn behind the text: code cards, tables, quotes, rules, dots, checkboxes.
    pub fn extras(&self, ui: &Ui, at: Pos2) -> Shape {
        let mut shapes = Vec::new();
        for extra in &self.extras {
            match extra {
                Extra::Frontmatter { open, close } => {
                    let top = self.row_at(at, *open).top() - 2.0;
                    let bottom = self.row_at(at, *close).bottom() + 4.0;
                    let rect = Rect::from_min_max(pos2(at.x, top), pos2(at.x + self.width, bottom));
                    shapes.push(Shape::rect_filled(rect, 8.0, theme::code()));
                    shapes.push(Shape::rect_stroke(
                        rect,
                        8.0,
                        Stroke::new(1.0, theme::border()),
                        egui::StrokeKind::Inside,
                    ));
                }
                Extra::HeadingRule(end) => {
                    let y = self.row_at(at, *end).bottom() - 2.0;
                    let rect = Rect::from_min_size(pos2(at.x, y), vec2(self.width, 1.0));
                    shapes.push(Shape::rect_filled(rect, 0.0, theme::edge()));
                }
                Extra::Rule(start) => {
                    let y = self.row_at(at, *start).center().y;
                    let rect = Rect::from_min_size(pos2(at.x, y), vec2(self.width, 1.0));
                    shapes.push(Shape::rect_filled(rect, 0.0, tint(theme::text(), 0.22)));
                }
                Extra::Quote { range, depth } => {
                    let (first, last) = (self.row_at(at, range.start), self.row_at(at, range.end));
                    for level in 0..*depth {
                        let x = at.x + level as f32 * 14.8;
                        let bar = Rect::from_min_max(pos2(x, first.top() + 2.0), pos2(x + 2.5, last.bottom() - 2.0));
                        shapes.push(Shape::rect_filled(bar, 1.0, tint(theme::text(), 0.35)));
                    }
                }
                Extra::Dot { at: words, level } => {
                    let row = self.row_at(at, *words);
                    let center = pos2(row.left() - 12.5, row.center().y);
                    if *level == 0 {
                        shapes.push(Shape::circle_filled(center, 2.7, prose_color()));
                    } else {
                        shapes.push(Shape::circle_stroke(center, 2.7, Stroke::new(1.2, theme::muted())));
                    }
                }
                Extra::Task { at: end, done, .. } => {
                    let square = self.task_rect(at, *end);
                    let fill = if *done { theme::primary() } else { theme::control_rest() };
                    shapes.push(Shape::rect_filled(square, 3.5, fill));
                    let line = Stroke::new(1.0, if *done { fill } else { theme::muted() });
                    shapes.push(Shape::rect_stroke(square, 3.5, line, egui::StrokeKind::Inside));
                    if *done {
                        let look = FontId::new(12.0, FontFamily::Name("icons".into()));
                        let sign = ui.painter().layout_no_wrap(icons::CHECK.0.to_string(), look, theme::text());
                        shapes.push(Shape::galley(square.center() - sign.size() / 2.0, sign, theme::text()));
                    }
                }
                Extra::Code { fence, named } => {
                    let top = self.row_at(at, fence.open.start).top() + 4.0;
                    let bottom = match &fence.close {
                        Some(close) => self.row_at(at, close.start).top() + 10.0,
                        None => self.row_at(at, fence.code.end).bottom() + 8.0,
                    };
                    let place = Rect::from_min_max(pos2(at.x, top), pos2(at.x + self.width, bottom));
                    shapes.push(Shape::rect_filled(place, 8.0, theme::code()));
                    shapes.push(Shape::rect_stroke(
                        place,
                        8.0,
                        Stroke::new(1.0, theme::border()),
                        egui::StrokeKind::Inside,
                    ));
                    if *named {
                        let name = language_name(&fence.language);
                        let words = sm(theme::muted()).size(12.0, 16.0).lay(ui.painter(), name, self.width - 60.0);
                        shapes.push(Shape::galley(place.min + vec2(32.0, 9.0), words, theme::muted()));
                    }
                }
                Extra::Table { rows, rule_row } => {
                    if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
                        let top = self.row_at(at, first.start).top() - 2.0;
                        let bottom = self.row_at(at, last.end).bottom() + 4.0;
                        let card = Rect::from_min_max(pos2(at.x, top), pos2(at.x + self.width, bottom));
                        shapes.push(Shape::rect_filled(card, 8.0, theme::code()));
                        let head_bottom = self.row_at(at, first.end).bottom() + 2.0;
                        let head = Rect::from_min_max(card.min, pos2(card.right(), head_bottom));
                        let round = CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 };
                        shapes.push(Shape::rect_filled(head, round, tint(theme::text(), 0.04)));
                        if let Some(rule_at) = rule_row {
                            let y = self.row_at(at, *rule_at).center().y;
                            let rule = Rect::from_min_size(pos2(at.x + 1.0, y), vec2(self.width - 2.0, 1.0));
                            shapes.push(Shape::rect_filled(rule, 0.0, theme::edge()));
                        }
                        for (idx, row) in rows.iter().enumerate().skip(2) {
                            if idx % 2 == 1 {
                                let r_top = self.row_at(at, row.start).top();
                                let r_bot = self.row_at(at, row.end).bottom();
                                let stripe =
                                    Rect::from_min_max(pos2(at.x + 1.0, r_top), pos2(at.x + self.width - 1.0, r_bot));
                                shapes.push(Shape::rect_filled(stripe, 0.0, tint(theme::text(), 0.015)));
                            }
                        }
                        shapes.push(Shape::rect_stroke(
                            card,
                            8.0,
                            Stroke::new(1.0, theme::border()),
                            egui::StrokeKind::Inside,
                        ));
                    }
                }
                Extra::Picture { .. } | Extra::Link(_) => {}
            }
        }
        Shape::Vec(shapes)
    }

    /// Language icons, inline pictures, checkbox hover cursors and Ctrl+Click link navigation.
    pub fn overlay(&self, ui: &Ui, body: Rect, at: Pos2, id: egui::Id) -> Vec<(Rect, &str)> {
        let mut pictures = Vec::new();
        let hover = ui.input(|input| input.pointer.hover_pos()).filter(|p| body.contains(*p));
        let ctrl = ui.input(|input| input.modifiers.ctrl || input.modifiers.command);
        let clicked = ui.input(|input| input.pointer.primary_clicked());
        for extra in &self.extras {
            match extra {
                Extra::Code { fence, named: true } => {
                    let top = self.row_at(at, fence.open.start).top();
                    let name = if fence.language.is_empty() { "text" } else { &fence.language };
                    let file = file_icons::file_of_language(name);
                    file_icons::draw(ui.painter(), pos2(at.x + 13.0, top + 14.0), 14.0, &file);
                }
                Extra::Task { at: end, .. } => {
                    if hover.is_some_and(|p| self.task_rect(at, *end).expand(3.0).contains(p)) {
                        ui.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                }
                Extra::Picture { at: start, address, size } => {
                    let top = self.row_at(at, *start).top() + 8.0;
                    let rect = Rect::from_min_size(pos2(at.x, top), *size);
                    pictures.push((rect, address.as_str()));
                }
                Extra::Link(link) => {
                    if let Some(pos) = hover {
                        let a = self.row_at(at, link.label.start);
                        let b = self.row_at(at, link.label.end);
                        let hit = if (a.top() - b.top()).abs() < 2.0 {
                            Rect::from_min_max(pos2(a.left(), a.top()), pos2(b.left(), b.bottom()))
                        } else {
                            Rect::from_min_max(pos2(at.x, a.top()), pos2(at.x + self.width, b.bottom()))
                        };
                        if hit.contains(pos) {
                            crate::copied::over_link(ui, (id, link.label.start), &link.url, link.color, hit);
                            if ctrl {
                                ui.set_cursor_icon(egui::CursorIcon::PointingHand);
                                if clicked {
                                    if crate::markdown::is_web(&link.url)
                                        || crate::shortcuts::thread_of(&link.url).is_some()
                                    {
                                        ui.ctx().open_url(egui::OpenUrl { url: link.url.clone(), new_tab: false });
                                    } else if crate::links::file_of(&link.url).is_some() {
                                        let target = format!("{}{}", crate::links::FILE, link.url);
                                        ui.ctx().open_url(egui::OpenUrl::new_tab(target));
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        pictures
    }
}

/// Hidden block prefixes that the cursor steps over instead of landing inside.
pub fn signs(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for block in blocks(text) {
        if let Block::Line(line) = block
            && !line.sign.is_empty()
        {
            out.push(letters_of(text, line.sign.start)..letters_of(text, line.sign.end));
        }
    }
    out
}

fn new_line(text: &str, caret: usize) -> Option<(String, usize)> {
    let put =
        |from: usize, to: usize, words: &str| (format!("{}{words}{}", &text[..from], &text[to..]), from + words.len());
    let start = text[..caret].rfind('\n').map_or(0, |at| at + 1);
    let end = text[caret..].find('\n').map_or(text.len(), |at| caret + at);
    let block = blocks(text).into_iter().find(|block| match block {
        Block::Line(line) => line.all.start <= caret && caret <= line.all.end,
        Block::Fence(fence) => {
            fence.open.start <= caret && caret <= fence.close.as_ref().map_or(fence.code.end, |close| close.end)
        }
        _ => false,
    })?;
    match block {
        Block::Fence(fence) => {
            if caret <= fence.open.end {
                return Some(put(caret, caret, "\n"));
            }
            if let Some(close) = fence.close.as_ref().filter(|close| close.start <= caret) {
                let rest = &text[close.end..];
                let again = rest.strip_prefix("\n```").filter(|rest| rest.is_empty() || rest.starts_with('\n'));
                return Some(match again {
                    Some(_) => put(close.end, close.end + 4, "\n"),
                    None => put(close.end, close.end, "\n"),
                });
            }
            let line = &text[start..end];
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
            if caret == line.all.end && opens_fence(&text[line.all.clone()]).is_some() {
                let ch = if text[line.all.clone()].trim_start().starts_with('~') { "~~~" } else { "```" };
                let (out, at) = put(caret, caret, &format!("\n\n{ch}"));
                return Some((out, at - ch.len() - 1));
            }
            if matches!(line.kind, Kind::Plain | Kind::Heading(_) | Kind::Rule | Kind::Image { .. })
                || caret < line.sign.end
            {
                return None;
            }
            if line.sign.end == line.all.end {
                return Some(put(line.all.start, line.all.end, ""));
            }
            let sign = &text[line.sign.clone()];
            let next = match line.kind {
                Kind::Task { .. } => sign.replace(['x', 'X'], " "),
                Kind::Number => {
                    let digits: String = sign.trim().chars().take_while(char::is_ascii_digit).collect();
                    let next = digits.parse::<u64>().map_or(1, |number| number + 1);
                    sign.replacen(&digits, &next.to_string(), 1)
                }
                _ => sign.to_owned(),
            };
            Some(put(caret, caret, &format!("\n{next}")))
        }
        _ => None,
    }
}

fn backspace_sign(text: &str, caret: usize) -> Option<(String, usize)> {
    let Block::Line(line) = blocks(text)
        .into_iter()
        .find(|block| matches!(block, Block::Line(line) if line.sign.end == caret && !line.sign.is_empty()))?
    else {
        return None;
    };
    let mut out = text.to_owned();
    match line.kind {
        Kind::Heading(level) if level > 1 && line.sign.end < line.all.end => {
            // `### Title` -> `## Title`
            out.replace_range(line.sign.start..line.sign.start + 1, "");
            Some((out, caret - 1))
        }
        _ => {
            let removed = line.sign.len();
            out.replace_range(line.sign, "");
            Some((out, caret - removed))
        }
    }
}

fn indent_list(text: &str, caret: usize, shift: bool) -> Option<(String, usize)> {
    let Block::Line(line) = blocks(text)
        .into_iter()
        .find(|block| matches!(block, Block::Line(line) if line.all.start <= caret && caret <= line.all.end))?
    else {
        return None;
    };
    if !matches!(line.kind, Kind::Bullet | Kind::Number | Kind::Task { .. }) {
        return None;
    }
    let mut out = text.to_owned();
    if shift {
        let spaces = text[line.all.clone()].bytes().take_while(|b| *b == b' ').count().min(2);
        if spaces == 0 {
            return None;
        }
        out.replace_range(line.all.start..line.all.start + spaces, "");
        Some((out, caret.saturating_sub(spaces).max(line.all.start)))
    } else {
        out.insert_str(line.all.start, "  ");
        Some((out, caret + 2))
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

/// Keyboard shortcuts for lists, headings, indentation and code blocks. Called before `TextEdit`.
pub fn keys(ui: &Ui, box_id: egui::Id, text: &mut String) {
    let Some(cursor) = cursor_of(ui, box_id).filter(CCursorRange::is_empty) else { return };
    let caret = byte_of(text, cursor.primary.index.0);
    let plain_enter = ui.input(|input| {
        input.events.iter().any(|event| {
            matches!(event, Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none())
        })
    });
    if plain_enter && let Some((new, at)) = new_line(text, caret) {
        ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Enter));
        *text = new;
        return set_cursor(ui, box_id, letters_of(text, at));
    }
    let back = ui.input(|input| {
        input.events.iter().any(|event| {
            matches!(event, Event::Key { key: Key::Backspace, pressed: true, modifiers, .. } if modifiers.is_none())
        })
    });
    if back && let Some((new, at)) = backspace_sign(text, caret) {
        ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Backspace));
        *text = new;
        return set_cursor(ui, box_id, letters_of(text, at));
    }
    let tab = ui.input(|input| {
        input.events.iter().find_map(|event| match event {
            Event::Key { key: Key::Tab, pressed: true, modifiers, .. }
                if !modifiers.ctrl && !modifiers.alt && !modifiers.command =>
            {
                Some(modifiers.shift)
            }
            _ => None,
        })
    });
    if let Some(shift) = tab
        && let Some((new, at)) = indent_list(text, caret, shift)
    {
        let mods = if shift { Modifiers::SHIFT } else { Modifiers::NONE };
        ui.input_mut(|input| input.consume_key(mods, Key::Tab));
        *text = new;
        return set_cursor(ui, box_id, letters_of(text, at));
    }
    // Typing right after a closing code fence starts on the next line.
    let writes = ui.input(|input| input.events.iter().any(|event| matches!(event, Event::Text(_) | Event::Paste(_))));
    let closes = |block: &Block| matches!(block, Block::Fence(Fence { close: Some(close), .. }) if close.end == caret);
    let types_fence = ui.input(|input| {
        input.events.iter().any(|event| matches!(event, Event::Text(text) if text == "`" || text == "~"))
    });
    if writes && !types_fence && blocks(text).iter().any(closes) {
        text.insert(caret, '\n');
        set_cursor(ui, box_id, letters_of(text, caret + 1));
    }
}

/// Keeps an empty cursor out of hidden block prefixes (`# `, `- `, `> `, `- [ ] `).
pub fn step_over(ui: &Ui, box_id: egui::Id, text: &str, before: usize) {
    let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), box_id) else { return };
    let Some(mut range) = state.cursor.char_range().filter(CCursorRange::is_empty) else { return };
    if let Some(sign) = signs(text).iter().find(|sign| sign.contains(&range.primary.index.0)) {
        let up = before == sign.end && sign.start > 0;
        range = CCursorRange::one(CCursor::new(if up { sign.start - 1 } else { sign.end }));
        state.cursor.set_char_range(Some(range));
        state.store(ui.ctx(), box_id);
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_recognise_markdown_structure() {
        let text = "\
---
title: Notes
---
# Heading
---
> quote
- bullet
1. numbered
- [ ] todo
- [x] done
| A | B |
|---|---|
| 1 | 2 |
```rust
fn main() {}
```
![Pic](a.png)";
        let parsed = blocks(text);
        assert!(matches!(parsed[0], Block::Frontmatter(_)));
        assert!(matches!(parsed[1], Block::Line(Line { kind: Kind::Heading(1), .. })));
        assert!(matches!(parsed[2], Block::Line(Line { kind: Kind::Rule, .. })));
        assert!(matches!(parsed[3], Block::Line(Line { kind: Kind::Quote { depth: 1 }, .. })));
        assert!(matches!(parsed[4], Block::Line(Line { kind: Kind::Bullet, .. })));
        assert!(matches!(parsed[5], Block::Line(Line { kind: Kind::Number, .. })));
        assert!(matches!(parsed[6], Block::Line(Line { kind: Kind::Task { done: false, .. }, .. })));
        assert!(matches!(parsed[7], Block::Line(Line { kind: Kind::Task { done: true, .. }, .. })));
        assert!(matches!(parsed[8], Block::Table(Table { ref rows }) if rows.len() == 3));
        assert!(matches!(parsed[9], Block::Fence(Fence { ref language, .. }) if language == "rust"));
        assert!(matches!(parsed[10], Block::Line(Line { kind: Kind::Image { .. }, .. })));
    }

    #[test]
    fn inline_syntax_hides_until_caret_enters() {
        let hidden_parts = |text: &str, caret: Option<usize>| -> Vec<String> {
            pieces(text, 0, caret)
                .0
                .into_iter()
                .filter(|(_, look)| look.sign == Some(false))
                .map(|(range, _)| text[range].to_owned())
                .collect()
        };
        assert_eq!(hidden_parts("see [docs](https://a.b) and **bold**", None), ["[", "](https://a.b)", "**", "**"]);
        // Caret inside link reveals both `[` and `](url)`, while `**bold**` stays hidden.
        assert_eq!(hidden_parts("see [docs](https://a.b) and **bold**", Some(7)), ["**", "**"]);
        // Nested bold+italic reveals all `***` together when caret touches any part.
        assert_eq!(hidden_parts("***both***", None).concat(), "******");
        assert_eq!(hidden_parts("***both***", Some(0)), Vec::<String>::new());
        // Empty link label stays visible so nothing vanishes.
        assert_eq!(hidden_parts("[](https://a.b)", None), Vec::<String>::new());
    }

    #[test]
    fn enter_backspace_and_tab_work_for_lists_headings_and_code() {
        let press = |text: &str| {
            let caret = text.find('|').unwrap();
            let (mut out, at) = new_line(&text.replace('|', ""), caret)?;
            out.insert(at, '|');
            Some(out)
        };
        assert_eq!(press("- item|").as_deref(), Some("- item\n- |"));
        assert_eq!(press("- |").as_deref(), Some("|"));
        assert_eq!(press("- [x] done|").as_deref(), Some("- [x] done\n- [ ] |"));
        assert_eq!(press("2. two|").as_deref(), Some("2. two\n3. |"));
        assert_eq!(press("```rs|").as_deref(), Some("```rs\n|\n```"));
        assert_eq!(press("```\n  x|\n```").as_deref(), Some("```\n  x\n  |\n```"));

        let back = |text: &str| {
            let caret = text.find('|').unwrap();
            let (mut out, at) = backspace_sign(&text.replace('|', ""), caret)?;
            out.insert(at, '|');
            Some(out)
        };
        assert_eq!(back("### |Title").as_deref(), Some("## |Title"));
        assert_eq!(back("# |Title").as_deref(), Some("|Title"));
        assert_eq!(back("- |item").as_deref(), Some("|item"));

        let tab = |text: &str, shift: bool| {
            let caret = text.find('|').unwrap();
            let (mut out, at) = indent_list(&text.replace('|', ""), caret, shift)?;
            out.insert(at, '|');
            Some(out)
        };
        assert_eq!(tab("- item|", false).as_deref(), Some("  - item|"));
        assert_eq!(tab("  - item|", true).as_deref(), Some("- item|"));
    }

    #[test]
    fn every_letter_keeps_its_place() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut pics = HashMap::new();
        pics.insert("a.png".to_owned(), vec2(400.0, 200.0));
        let rich_doc = concat!(
            "---\ntitle: hi\n---\n# T\n\n## Sub\n---\n",
            "- **ខ្មែរ** [link](https://a.b) `x` ~~y~~ ***z***\n",
            "1. a\n- [ ] t\n- [x] d\n> > q\n",
            "| A | `B` |\n|---|---|\n| 1 | [x](y) |\n",
            "```rs\nfn a() {}\n\n```\n![Pic](a.png)\nend",
        );
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for text in [
                "",
                "\n\n",
                rich_doc,
                "```\n```",
                "```\n\n```",
                "~~~md\n```js\n```\n~~~",
                "![empty]() [](https://a.b) <https://a.b>",
            ] {
                for caret in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
                    let laid = lay(ui, text, 600.0, Some(caret), &pics);
                    assert_eq!(laid.galley.job.text, text);
                    let _ = laid.extras(ui, Pos2::ZERO);
                }
            }
        });
        out.textures_delta.clear();
    }
}
