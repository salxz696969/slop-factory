//! Markdown as the web app shows it in a conversation. Links are only shown: nothing opens or loads
//! by itself, because the text comes from agents and files.

use crate::file_icons;
use crate::highlight;
use crate::safe;
use crate::theme::{self, Icon, Type, body, icons, sm, tint};
use crate::writing::Cut;
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Galley, Margin, Painter, Pos2, Rect, Stroke, Ui, Vec2, pos2,
    text::{LayoutJob, TextFormat},
    vec2,
};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd, TextMergeStream};
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The space between two blocks.
const GAP: f32 = 10.39;
fn rule() -> Color32 {
    theme::border()
}

/// In which pieces a text shows while its reply is written out.
#[derive(Clone, Copy, PartialEq)]
enum By {
    Words,
    Lines,
    /// With all cells of this row of a table.
    Row(usize),
}

/// The letters up to which a line of a block goes, and its lower edge.
struct Line {
    start: usize,
    end: usize,
    bottom: f32,
}

/// In which order a block is written out.
struct Order {
    lines: Vec<Line>,
    /// The letter with which each part comes.
    starts: Vec<usize>,
}

enum Part {
    Text {
        at: Vec2,
        galley: Arc<Galley>,
        links: Vec<(std::ops::Range<usize>, String)>,
        by: By,
    },
    Box {
        rect: Rect,
        radius: f32,
        fill: Color32,
        line: Color32,
    },
    Dot(Vec2),
    Icon {
        at: Vec2,
        icon: Icon,
        size: f32,
        color: Color32,
    },
    /// Code whose lines go on to the right.
    Wide {
        rect: Rect,
        galley: Arc<Galley>,
    },
    /// Wraps the long lines of this code or lets them go on.
    Wrap {
        at: Vec2,
        code: egui::Id,
        on: bool,
    },
    /// The icon of the file with this name.
    File {
        at: Vec2,
        name: String,
    },
    /// A picture, by its address.
    Picture {
        rect: Rect,
        address: String,
    },
    /// Copies this text to the clipboard.
    Copy {
        at: Vec2,
        text: String,
    },
    /// Runs this command in a terminal.
    Run {
        at: Vec2,
        command: String,
    },
}

/// Where a command waits that was clicked, until the window takes it.
pub fn clicked_command() -> egui::Id {
    egui::Id::unique("command to run")
}

struct Block {
    source: String,
    gap: f32,
    height: f32,
    parts: Vec<Part>,
    order: OnceCell<Order>,
}

impl Block {
    fn new(source: &str, gap: f32, height: f32, parts: Vec<Part>) -> Self {
        Block { source: source.to_owned(), gap, height, parts, order: OnceCell::new() }
    }

    /// The space above it when it is not the first one.
    fn gap(&self) -> f32 {
        self.gap
    }

    fn order(&self) -> &Order {
        self.order.get_or_init(|| Order::of(&self.parts, self.height))
    }

    fn letters(&self) -> usize {
        self.order().lines.last().map_or(0, |line| line.end)
    }
}

impl Order {
    fn of(parts: &[Part], height: f32) -> Self {
        let mut lines: Vec<Line> = Vec::new();
        let mut starts = vec![None; parts.len()];
        let mut last_row = None;
        for (place, part) in parts.iter().enumerate() {
            let (top, galley, by) = match part {
                Part::Text { at, galley, by, .. } => (at.y, galley, *by),
                Part::Wide { rect, galley } => (rect.top(), galley, By::Lines),
                _ => continue,
            };
            let start = lines.last().map_or(0, |line| line.end);
            let count = |row: &egui::epaint::text::PlacedRow| row.glyphs.len();
            if let By::Row(row) = by {
                let letters = galley.rows.iter().map(count).sum::<usize>().max(1);
                if last_row.replace(row) != Some(row) {
                    lines.push(Line { start, end: start, bottom: 0.0 });
                }
                if let Some(line) = lines.last_mut() {
                    starts[place] = Some(line.start);
                    line.end += letters;
                    line.bottom = line.bottom.max(top + galley.size().y);
                }
                continue;
            }
            starts[place] = Some(start);
            for row in &galley.rows {
                let start = lines.last().map_or(0, |line| line.end);
                lines.push(Line { start, end: start + count(row).max(1), bottom: top + row.rect().bottom() });
            }
        }
        if lines.is_empty() {
            lines.push(Line { start: 0, end: 1, bottom: height });
        }
        let mut lowest = 0.0f32;
        for line in &mut lines {
            lowest = lowest.max(line.bottom).min(height);
            line.bottom = lowest;
        }
        if let Some(line) = lines.last_mut() {
            line.bottom = height;
        }
        // What has no words comes with the line beside it.
        let beside = |y: f32| lines.iter().find(|line| line.bottom > y).or(lines.last()).map_or(0, |line| line.start);
        let start = |(part, start): (&Part, Option<usize>)| {
            start.unwrap_or_else(|| match part {
                // The line below a row of a table belongs to the row.
                Part::Box { rect, .. } if rect.height() <= 1.0 => beside(rect.top() - 12.0),
                Part::Box { rect, .. } | Part::Picture { rect, .. } | Part::Wide { rect, .. } => beside(rect.top()),
                Part::Text { at, .. } | Part::Dot(at) | Part::Icon { at, .. } | Part::File { at, .. } => beside(at.y),
                Part::Wrap { at, .. } | Part::Copy { at, .. } | Part::Run { at, .. } => beside(at.y),
            })
        };
        let starts = parts.iter().zip(starts).map(start).collect();
        Order { lines, starts }
    }

    /// How high the block is up to this letter. While a line is written it makes room for the next one, which is
    /// `below` when the block is over.
    fn height(&self, at: f32, below: f32) -> f32 {
        let place = self.lines.partition_point(|line| line.end as f32 <= at).min(self.lines.len() - 1);
        let line = &self.lines[place];
        let next = self.lines.get(place + 1).map_or(line.bottom + below, |next| next.bottom);
        let part = (at - line.start as f32) / (line.end - line.start) as f32;
        line.bottom + (next - line.bottom) * part.clamp(0.0, 1.0)
    }
}

/// The blocks of code whose long lines go on to the right, and how often that changed.
#[derive(Clone, Default)]
struct Unwrapped {
    codes: HashSet<egui::Id>,
    changes: u64,
}

fn unwrapped() -> egui::Id {
    egui::Id::unique("code with long lines")
}

/// Another number than before means that texts with code are to be laid out again.
pub fn wrap_changes(ctx: &egui::Context) -> u64 {
    ctx.data(|data| data.get_temp::<Unwrapped>(unwrapped())).map_or(0, |it| it.changes)
}

/// The pictures of a text by their address.
#[derive(Clone, Default, PartialEq)]
pub struct Known {
    /// How large those are that are here.
    pub sizes: HashMap<String, Vec2>,
    /// Those that are gone or cannot be read.
    pub gone: HashSet<String>,
}

/// A text that is laid out for one width.
#[derive(Default)]
pub struct Document {
    width: f32,
    page: bool,
    page_source: Option<String>,
    blocks: Vec<Block>,
    pub height: f32,
    /// Tags of HTML are shown as they were typed, as in a message of the person. In other texts only
    /// the words between them are shown.
    pub keep_tags: bool,
    /// Commands for a shell have a button that runs them.
    pub runs: bool,
    /// What is known about its pictures. Those that are not here are shown as links.
    known: Known,
    /// Pictures among words are shown too, below their line. Otherwise they stay links.
    pub all_pictures: bool,
    /// See `wrap_changes`.
    pub wraps: u64,
    /// How much of it shows while it is written out.
    pub cut: Option<Cut>,
}

impl Document {
    /// Whether it was laid out for a screen with so many pixels in a point.
    #[cfg(test)]
    pub fn is_for(&self, dots: f32) -> bool {
        self.blocks.iter().flat_map(|block| &block.parts).all(|part| match part {
            Part::Text { galley, .. } | Part::Wide { galley, .. } => galley.pixels_per_point == dots,
            _ => true,
        })
    }

    /// Says which pictures are here, for the next `update`. Gives whether others were here before.
    pub fn know_pictures(&mut self, known: Known) -> bool {
        let changed = self.known != known;
        if changed {
            self.blocks.clear();
            self.page_source = None;
            self.known = known;
        }
        changed
    }

    /// The addresses of the pictures in this text.
    pub fn pictures_in(text: &str) -> Vec<String> {
        let named = |source: &str| parsed(source).iter().filter_map(picture_of).map(str::to_owned).collect::<Vec<_>>();
        blocks(text).into_iter().filter(|source| source.contains("![")).flat_map(named).collect()
    }

    /// Where the pictures stand when the text begins at `at`.
    pub fn pictures(&self, at: Pos2) -> Vec<(Rect, &str)> {
        let mut top = at.y;
        let mut all = Vec::new();
        for (place, block) in self.blocks.iter().enumerate() {
            if place > 0 {
                top += block.gap();
            }
            for part in &block.parts {
                if let Part::Picture { rect, address } = part {
                    all.push((rect.translate(vec2(at.x, top)), address.as_str()));
                }
            }
            top += block.height;
        }
        all
    }

    /// Lays the text out again. Blocks that did not change are kept, so that a growing reply costs
    /// only its last block.
    pub fn update(&mut self, painter: &Painter, text: &str, width: f32) {
        self.lay_out(painter, text, width, false);
    }

    pub fn update_page(&mut self, painter: &Painter, text: &str, width: f32) {
        if self.page
            && self.width == width
            && self.wraps == wrap_changes(painter.ctx())
            && self.page_source.as_deref() == Some(text)
        {
            return;
        }
        self.lay_out(painter, text, width, true);
        self.page_source = Some(text.to_owned());
    }

    fn lay_out(&mut self, painter: &Painter, text: &str, width: f32, page: bool) {
        let mut old = std::mem::take(&mut self.blocks);
        let builder = || Builder {
            all_pictures: self.all_pictures,
            page,
            ..Builder::new(painter, width, self.keep_tags, &self.known)
        };
        if std::mem::replace(&mut self.wraps, wrap_changes(painter.ctx())) != self.wraps {
            old.clear();
        }
        if self.width != width || self.page != page {
            old.clear();
        }
        self.width = width;
        self.page = page;
        self.height = 0.0;
        for (place, source) in blocks(text).into_iter().enumerate() {
            let kept = old.get_mut(place).filter(|block| block.source == source);
            let block = match kept {
                Some(block) => std::mem::replace(block, Block::new("", 0.0, 0.0, Vec::new())),
                None => safe::tried(|| builder().block(source)).unwrap_or_else(|| builder().plain(source)),
            };
            if place > 0 {
                self.height += block.gap();
            }
            self.height += block.height;
            self.blocks.push(block);
        }
    }

    /// How wide the text is when its lines are short.
    pub fn natural_width(&self) -> f32 {
        let parts = self.blocks.iter().flat_map(|block| &block.parts);
        let ends = parts.map(|part| match part {
            Part::Text { at, galley, .. } => at.x + galley.size().x,
            Part::Box { rect, .. } => rect.right(),
            _ => 0.0,
        });
        ends.fold(0.0, f32::max).ceil()
    }

    pub fn show(&self, ui: &mut Ui, at: Pos2, id: egui::Id) {
        let mut top = at.y;
        let mut before = 0.0;
        for (place, block) in self.blocks.iter().enumerate() {
            if place > 0 {
                top += block.gap();
            }
            if let Some(cut) = self.cut {
                let letters = block.letters() as f32;
                let inside = Cut { at: cut.at - before, solid: cut.solid - before, ..cut };
                if inside.at <= 0.0 {
                    return;
                }
                before += letters;
                if inside.at < letters + inside.edge {
                    let below =
                        self.blocks.get(place + 1).map_or(0.0, |next| next.gap() + next.order().lines[0].bottom);
                    self.show_cut(ui, block, pos2(at.x, top), inside, below);
                    top += block.height;
                    continue;
                }
            }
            for (number, part) in block.parts.iter().enumerate() {
                if matches!(part, Part::Run { .. }) && !self.runs {
                    continue;
                }
                show_part(ui, part, pos2(at.x, top), id.with((place, number)));
            }
            top += block.height;
        }
    }

    pub fn read_from(&self, id: egui::Id, selection: &crate::copied::Passage) -> Option<String> {
        let mut words = String::new();
        let mut found = false;
        for (place, block) in self.blocks.iter().enumerate() {
            for (number, part) in block.parts.iter().enumerate() {
                let key = id.with((place, number));
                let (key, text) = match part {
                    Part::Text { galley, .. } => (key, galley.text()),
                    Part::Wide { galley, .. } => (key.with("words"), galley.text()),
                    _ => continue,
                };
                if !found {
                    let ends = [selection.from, selection.to];
                    let start = ends.into_iter().filter(|p| p.0 == key).map(|p| p.1).min();
                    let Some(start) = start else { continue };
                    let byte = text.char_indices().nth(start).map_or(text.len(), |(i, _)| i);
                    let first = selection.text.lines().next().unwrap_or("").trim();
                    let near = text.match_indices(first).min_by_key(|(i, _)| i.abs_diff(byte));
                    words.push_str(&text[near.map_or(byte, |(i, _)| i)..]);
                    found = true;
                } else {
                    words.push_str(text);
                }
                words.push('\n');
            }
        }
        found.then(|| crate::copied::without_signs(&words))
    }

    /// How many letters it shows, without the signs of Markdown.
    pub fn letters(&self) -> usize {
        self.blocks.iter().map(Block::letters).sum()
    }

    /// How high it is up to what shows.
    pub fn height_now(&self) -> f32 {
        let Some(cut) = self.cut else { return self.height };
        let (mut at, mut top) = (cut.at, 0.0);
        for (place, block) in self.blocks.iter().enumerate() {
            if place > 0 {
                top += block.gap();
            }
            let letters = block.letters() as f32;
            if at < letters {
                let below = self.blocks.get(place + 1).map_or(0.0, |next| next.gap() + next.order().lines[0].bottom);
                return top + block.order().height(at.max(0.0), below);
            }
            (at, top) = (at - letters, top + block.height);
        }
        self.height
    }

    /// A block of which only a part shows. Its words cannot be selected yet: whoever presses the mouse in a reply
    /// gets all of it first.
    fn show_cut(&self, ui: &mut Ui, block: &Block, corner: Pos2, cut: Cut, below: f32) {
        let order = block.order();
        let high = order.height(cut.at, below).min(block.height);
        let opacity = ui.opacity();
        for (part, start) in block.parts.iter().zip(&order.starts) {
            let start = *start as f32;
            let shown = cut.shown(start);
            if shown <= 0.0 || (matches!(part, Part::Run { .. }) && !self.runs) {
                continue;
            }
            match part {
                Part::Text { at, galley, by: By::Words, .. } => {
                    written(ui.painter(), corner + *at - LIFT, galley, start, cut, false);
                }
                Part::Text { at, galley, by: By::Lines, .. } => {
                    written(ui.painter(), corner + *at - LIFT, galley, start, cut, true);
                }
                Part::Wide { rect, galley } => {
                    let place = rect.translate(corner.to_vec2());
                    let inside = ui.painter().with_clip_rect(ui.clip_rect().intersect(place));
                    written(&inside, place.min - LIFT, galley, start, cut, true);
                }
                Part::Text { at, galley, by: By::Row(_), .. } => {
                    let words = egui::epaint::TextShape::new(corner + *at - LIFT, galley.clone(), theme::text());
                    ui.painter().add(words.with_opacity_factor(shown));
                }
                // It grows with the lines in it.
                Part::Box { rect, radius, fill, line } => {
                    let rect = rect.with_max_y(rect.bottom().min(high.max(rect.top() + 1.0)));
                    ui.multiply_opacity(shown);
                    let part = Part::Box { rect, radius: *radius, fill: *fill, line: *line };
                    show_part(ui, &part, corner, ui.scope_id());
                }
                // The buttons can be used once the block is there.
                Part::Copy { .. } | Part::Run { .. } | Part::Wrap { .. } => {}
                part => {
                    ui.multiply_opacity(shown);
                    show_part(ui, part, corner, ui.scope_id());
                }
            }
            ui.set_opacity(opacity);
        }
    }
}

/// Rows of 22.75 are drawn 23 high, which puts their letters lower than in the web app.
const LIFT: Vec2 = vec2(0.0, 0.6);

/// The words of a text that show, of which the last ones are still pale. The text is laid out once and cut off.
fn written(painter: &Painter, at: Pos2, galley: &Arc<Galley>, start: f32, cut: Cut, lines: bool) {
    let paint = |place: Rect, shown: f32| {
        let clip = painter.clip_rect().intersect(place.translate(at.to_vec2()));
        if shown > 0.0 && clip.is_positive() {
            let words = egui::epaint::TextShape::new(at, galley.clone(), theme::text()).with_opacity_factor(shown);
            painter.with_clip_rect(clip).add(words);
        }
    };
    let whole = |from: f32, to: f32| Rect::from_min_max(pos2(-20.0, from), pos2(galley.size().x + 20.0, to));
    let mut letter = start;
    // The lines that are all there are one shape.
    let mut done = -4.0;
    for row in &galley.rows {
        let end = letter + row.glyphs.len().max(1) as f32;
        let place = row.rect();
        if cut.shown(end - 1.0) >= 1.0 {
            (done, letter) = (place.bottom(), end);
            continue;
        }
        if letter >= cut.at && letter >= cut.solid {
            break;
        }
        if lines {
            paint(whole(done.max(place.top()), place.bottom()), cut.shown(letter));
        } else {
            let least = (cut.edge / 10.0).max(1.0);
            let mut from = 0;
            for (number, glyph) in row.glyphs.iter().enumerate() {
                let last = number + 1 == row.glyphs.len();
                if !last && (!glyph.chr.is_whitespace() || ((number - from) as f32) < least) {
                    continue;
                }
                let left = if from == 0 { -20.0 } else { row.pos.x + row.glyphs[from].pos.x };
                let right = if last { galley.size().x + 20.0 } else { row.pos.x + glyph.max_x() };
                let part = Rect::from_min_max(pos2(left, place.top()), pos2(right, place.bottom()));
                paint(part, cut.shown(letter + from as f32));
                from = number + 1;
            }
        }
        letter = end;
    }
    if done > 0.0 {
        paint(whole(-4.0, done), 1.0);
    }
}

fn show_part(ui: &mut Ui, part: &Part, corner: Pos2, id: egui::Id) {
    match part {
        Part::Text { at, galley, links, .. } => text(ui, corner + *at - LIFT, galley, links, id),
        Part::Box { rect, radius, fill, line } => {
            let rect = rect.translate(corner.to_vec2());
            theme::fill(ui.painter(), rect, *radius, *fill);
            if *line != Color32::TRANSPARENT {
                theme::outline(ui.painter(), rect, *radius, *line);
            } else if *radius >= 8.0 {
                crate::glass::edge(ui.painter(), rect, *radius);
            }
        }
        Part::Dot(at) => {
            ui.painter().circle_filled(corner + *at, 2.6, theme::text());
        }
        Part::Icon { at, icon, size, color } => icon.at(ui.painter(), corner + *at, *size, *color),
        // Whoever has the picture draws it.
        Part::Picture { .. } => {}
        Part::File { at, name } => file_icons::draw(ui.painter(), corner + *at, 14.0, name),
        Part::Run { at, command } => {
            let rect = Rect::from_min_size(corner + *at, Vec2::splat(24.0));
            let run = crate::bar::icon_button(ui, rect, "Run in terminal", icons::PLAY, 12.0, theme::muted());
            if run.clicked() {
                ui.data_mut(|data| data.insert_temp(clicked_command(), command.clone()));
            }
        }
        Part::Wide { rect, galley } => {
            let rect = rect.translate(corner.to_vec2());
            let mut inside = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect));
            egui::ScrollArea::horizontal().id_salt(id).auto_shrink(false).show(&mut inside, |ui| {
                let (space, _) = ui.allocate_exact_size(vec2(galley.size().x, rect.height()), egui::Sense::hover());
                text(ui, space.min, galley, &[], id.with("words"));
            });
        }
        Part::Wrap { at, code, on } => {
            let rect = Rect::from_min_size(corner + *at, Vec2::splat(24.0));
            if *on {
                theme::fill(ui.painter(), rect, 8.0, theme::active());
            }
            let name = if *on { "Do not wrap long lines" } else { "Wrap long lines" };
            let color = if *on { theme::text() } else { theme::muted() };
            let button = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect));
            let button = crate::bar::icon_button(&button, rect, name, icons::TEXT_WRAP, 12.0, color);
            if button.clicked() {
                ui.data_mut(|data| {
                    let all = data.get_temp_mut_or_default::<Unwrapped>(unwrapped());
                    if !all.codes.remove(code) {
                        all.codes.insert(*code);
                    }
                    all.changes += 1;
                });
                ui.ctx().request_repaint();
            }
        }
        Part::Copy { at, text } => {
            let rect = Rect::from_min_size(corner + *at, Vec2::splat(24.0));
            let response = ui.interact(rect, id, egui::Sense::click());
            let near = crate::motion::lit(ui, &response, response.hovered());
            theme::fill(ui.painter(), rect, 8.0, theme::hover().gamma_multiply(near));
            icons::COPY.draw(
                ui.painter(),
                rect.center(),
                12.0,
                crate::motion::blend(theme::muted(), theme::text(), near),
            );
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                ui.copy_text(text.clone());
            }
        }
    }
}

/// Text that can be selected together with the text around it.
pub fn text(ui: &mut Ui, at: Pos2, galley: &Arc<Galley>, links: &[(std::ops::Range<usize>, String)], id: egui::Id) {
    let rect = Rect::from_min_size(at, galley.size());
    if !ui.is_rect_visible(rect.expand(400.0)) {
        // The words that are looked for are counted here too.
        return crate::find::mark(ui, at, galley);
    }
    let response = ui.interact(rect, id, egui::Sense::click_and_drag());
    if response.hovered() {
        ui.set_cursor_icon(egui::CursorIcon::Text);
    }
    if let Some(pointer) = response.ctx.pointer_interact_pos().filter(|_| response.contains_pointer()) {
        crate::copied::on_letter(ui, id, galley.cursor_from_pos(pointer - at).index.into());
    }
    let mut on_link = false;
    if !links.is_empty()
        && let Some(pointer) = response.hover_pos()
        && let Some((range, address, row)) = link_at(galley, links, pointer - at)
    {
        on_link = true;
        // The address is shown first, because the words of a link can say anything.
        let color = color_at(galley, range.start);
        crate::copied::over_link(ui, (id, range.start), address, color, row.translate(at.to_vec2()));
        if response.clicked() {
            if is_web(address) || crate::shortcuts::thread_of(address).is_some() {
                // A plain click stays in the app, one with a key held goes to the browser of the computer.
                let outside = ui.input(|input| input.modifiers.any());
                ui.ctx().open_url(egui::OpenUrl { url: address.to_owned(), new_tab: outside });
            } else if crate::links::file_of(address).is_some() {
                // The window takes this out again and shows the file beside the chat.
                ui.ctx().open_url(egui::OpenUrl::new_tab(format!("{}{address}", crate::links::FILE)));
            }
        }
    }
    egui::text_selection::LabelSelectionState::label_text_selection(
        ui,
        &response,
        at,
        galley.clone(),
        theme::text(),
        Stroke::NONE,
    );
    // The selection of egui sets the cursor for text, so the hand comes after it.
    if on_link {
        ui.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    crate::find::mark(ui, at, galley);
}

/// The link at this place of a text, with the part of it that stands in the same row.
fn link_at<'a>(
    galley: &Galley,
    links: &'a [(std::ops::Range<usize>, String)],
    at: Vec2,
) -> Option<(&'a std::ops::Range<usize>, &'a str, Rect)> {
    let mut first = 0;
    for row in &galley.rows {
        let place = row.rect();
        let glyphs = &row.glyphs;
        let next = first + glyphs.len() + usize::from(row.ends_with_newline);
        if (place.top()..place.bottom()).contains(&at.y) {
            let edges = |glyph: &egui::epaint::text::Glyph| (row.pos.x + glyph.pos.x, row.pos.x + glyph.max_x());
            return links.iter().find_map(|(range, address)| {
                let part = |letter: usize| glyphs.get(letter.checked_sub(first)?).map(edges);
                let (from, to) = (range.start.max(first), range.end.min(first + glyphs.len()));
                let (left, right) = (part(from)?.0, part(to.checked_sub(1).filter(|to| *to >= from)?)?.1);
                let row = Rect::from_x_y_ranges(left..=right, place.y_range());
                row.x_range().contains(at.x).then_some((range, address.as_str(), row))
            });
        }
        first = next;
    }
    None
}

/// The color of this letter.
fn color_at(galley: &Galley, letter: usize) -> Color32 {
    let job = &galley.job;
    let at = job.text.char_indices().nth(letter).map_or(0, |(at, _)| at);
    let section =
        job.sections.iter().find(|section| (section.byte_range.start.0..section.byte_range.end.0).contains(&at));
    section.map_or(theme::text(), |section| section.format.color)
}

/// The words between the tags of a piece of HTML.
fn between_tags(html: &str) -> String {
    let mut words = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        words.push_str(&rest[..start]);
        let tag = &rest[start..];
        let end =
            if tag.starts_with("<!--") { tag.find("-->").map(|end| end + 3) } else { tag.find('>').map(|end| end + 1) };
        // A piece can end inside a comment that goes on in the next line.
        let Some(end) = end else { return words };
        if tag[1..].trim_start().get(..2).is_some_and(|name| name.eq_ignore_ascii_case("br")) {
            words.push('\n');
        }
        rest = &tag[end..];
    }
    words + rest
}

/// Only pages on the web open, and only after a click. A file or another program never does.
pub fn is_web(address: &str) -> bool {
    address.starts_with("https://") || address.starts_with("http://")
}

/// The addresses of web pages and mail that stand in a text, by the rules of GitHub, and where they lead.
fn addresses(text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut found = Vec::new();
    let mut from = 0;
    for word in text.split(char::is_whitespace) {
        let start = from;
        from += word.len() + text[start + word.len()..].chars().next().map_or(0, char::len_utf8);
        let lower = word.to_ascii_lowercase();
        let place = ["https://", "http://", "www."].iter().filter_map(|begin| lower.find(begin)).min();
        if let Some(place) = place {
            let before = word[..place].chars().next_back();
            let is_short = lower[place..].starts_with("www.");
            let fits = match before {
                None | Some('*' | '_' | '~' | '(') => true,
                Some(sign) => !is_short && !sign.is_ascii_alphanumeric(),
            };
            let address = web_address(&word[place..]);
            let host = address.split_once("://").map_or(address, |(_, rest)| rest);
            let host = host.split(['/', '?', '#', ':']).next().unwrap_or_default();
            if fits && host.starts_with(char::is_alphanumeric) && (!is_short || host.len() > "www.".len()) {
                let whole = if is_short { "http://" } else { "" };
                found.push((start + place..start + place + address.len(), format!("{whole}{address}")));
            }
        } else if let Some(at) = word.find('@') {
            let name = |sign: char| sign.is_ascii_alphanumeric() || "._+-".contains(sign);
            let first = word[..at].char_indices().rev().take_while(|(_, sign)| name(*sign)).last();
            let host = |sign: char| sign.is_ascii_alphanumeric() || "-_.".contains(sign);
            let end = word[at + 1..].find(|sign| !host(sign)).map_or(word.len(), |end| at + 1 + end);
            let mail = word[..end].trim_end_matches('.');
            let is_whole = mail.len() > at && mail[at + 1..].contains('.') && !mail.ends_with(['-', '_']);
            if let Some((first, _)) = first.filter(|_| is_whole) {
                found.push((start + first..start + mail.len(), format!("mailto:{}", &mail[first..])));
            }
        }
    }
    found
}

/// A web address without the signs of the sentence after it.
fn web_address(word: &str) -> &str {
    let mut address = word.split('<').next().unwrap_or_default();
    let mut unopened = address.matches(')').count().saturating_sub(address.matches('(').count());
    loop {
        address = address.trim_end_matches(['?', '!', '.', ',', ':', ';', '*', '_', '~', '"', '\'']);
        match address.strip_suffix(')') {
            Some(inner) if unopened > 0 => (address, unopened) = (inner, unopened - 1),
            _ => return address,
        }
    }
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

fn parsed(source: &str) -> Vec<Event<'_>> {
    let events = Parser::new_ext(source, options()).into_offset_iter().map(|(mut event, range)| {
        if let Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) = &mut event
            && let Some(path) = windows_path(&source[range], dest_url)
        {
            *dest_url = path.into();
        }
        event
    });
    TextMergeStream::new(events).collect()
}

/// The path of Windows in this link as it was written, when Markdown took signs out of it: it reads the `\.` in
/// `C:\Users\me\.t3` as a dot.
fn windows_path(link: &str, address: &str) -> Option<String> {
    let has_drive =
        |path: &str| path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && path[1..].starts_with(":\\");
    if !has_drive(address) {
        return None;
    }
    let starts = link.rmatch_indices("](").map(|(at, _)| link[at + 2..].trim_start().trim_start_matches('<'));
    let mut written = starts.into_iter().find(|rest| has_drive(rest))?.chars();
    let mut path = String::new();
    for sign in address.chars() {
        loop {
            let next = written.next()?;
            path.push(next);
            if next == sign {
                break;
            }
            if next != '\\' {
                return None;
            }
        }
    }
    // Somebody who knows Markdown writes each of them twice.
    Some(path.replace("\\\\", "\\"))
}

/// What a text names that could be a file: where its links lead, and its short pieces of code.
pub fn files_in(text: &str) -> Vec<String> {
    let named = |event: &Event| match event {
        Event::Start(Tag::Link { dest_url, .. }) => Some(dest_url.to_string()),
        Event::Code(words) if words.contains('.') && words.len() < 300 => Some(words.to_string()),
        _ => None,
    };
    Parser::new_ext(text, options()).filter_map(|event| named(&event)).collect()
}

fn picture_of<'e>(event: &'e Event) -> Option<&'e str> {
    match event {
        Event::Start(Tag::Image { dest_url, .. }) => Some(dest_url),
        _ => None,
    }
}

/// The source of each block at the top level.
fn blocks(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut depth = 0;
    for (event, range) in Parser::new_ext(text, options()).into_offset_iter() {
        match event {
            Event::Start(_) => {
                if depth == 0 {
                    found.push(&text[range]);
                }
                depth += 1;
            }
            Event::End(_) => depth -= 1,
            _ if depth == 0 => found.push(&text[range]),
            _ => {}
        }
    }
    found
}

/// The look of a stretch of text inside a paragraph.
#[derive(Clone, Copy, Default)]
struct Inline {
    bold: bool,
    slanted: bool,
    struck: bool,
    /// The color of the link it belongs to.
    link: Option<Color32>,
    /// The color of a thread or a comment that a message names.
    named: Option<Color32>,
}

/// The sign and the color of something a message names by its link in this app.
pub fn named(address: &str) -> Option<(Icon, Color32)> {
    match address.strip_prefix("t3-context://v1/")?.split('/').next()? {
        "thread" => Some((icons::MESSAGES_SQUARE, theme::link_thread())),
        "review-comment" => Some((icons::MESSAGE_CIRCLE, theme::link_mail())),
        "image" => Some((icons::IMAGE, theme::text())),
        "file" => Some((icons::FILE, theme::text())),
        _ => Some((icons::LINK, theme::text())),
    }
}

struct Builder<'a> {
    painter: &'a Painter,
    width: f32,
    keep_tags: bool,
    all_pictures: bool,
    page: bool,
    known: &'a Known,
    parts: Vec<Part>,
    top: f32,
    /// How many quotes and lists are around what is laid out now.
    depth: usize,
}

/// Quotes and lists that are deeper than this are laid out as one text, because each takes room on the stack.
const DEEPEST: usize = 24;

type Events<'e, 's> = &'e mut std::iter::Peekable<std::vec::IntoIter<Event<'s>>>;

struct Words {
    job: LayoutJob,
    base: Type,
    letters: usize,
    links: Vec<(std::ops::Range<usize>, String)>,
    /// The pictures to show below.
    pictures: Vec<String>,
    /// They stand on the blue of a message, where links need lighter colors.
    on_message: bool,
}

impl Words {
    fn new(base: Type, width: f32) -> Self {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        Words { job, base, letters: 0, links: Vec::new(), pictures: Vec::new(), on_message: false }
    }

    fn add(&mut self, text: &str, format: TextFormat) {
        self.job.append(text, 0.0, format);
        self.letters += text.chars().count();
    }

    /// This color of a link, as it can be read here.
    fn shade(&self, color: Color32) -> Color32 {
        if self.on_message { theme::on_message(color) } else { color }
    }

    fn push(&mut self, text: &str, look: Inline) {
        let mut base = self.base;
        if look.bold {
            base = base.weight(700.0);
        }
        if let Some(color) = look.link {
            base.color = color;
        }
        if let Some(color) = look.named {
            base = Type { color, ..base }.weight(500.0);
        }
        let mut format = base.format();
        if look.slanted {
            format.font_id.family = FontFamily::Name("italic".into());
        }
        if look.struck {
            format.strikethrough = Stroke::new(1.0, base.color);
        }
        self.add(text, format);
    }

    /// Text in which written addresses are links.
    fn push_linked(&mut self, text: &str, look: Inline) {
        let mut rest = 0;
        let found = if look.link.is_some() || look.named.is_some() { Vec::new() } else { addresses(text) };
        for (range, address) in found {
            self.push(&text[rest..range.start], look);
            rest = range.end;
            let start = self.letters;
            let (icon, color) = crate::links::look_of(&address);
            let color = self.shade(color);
            self.icon(icon, color);
            self.push(&text[range], Inline { link: Some(color), ..look });
            self.links.push((start..self.letters, address));
        }
        self.push(&text[rest..], look);
    }

    fn code(&mut self, text: &str, look: Inline, color: Color32) {
        let mut format = self.base.code(theme::CODE_IN_CHAT);
        format.color = look.link.unwrap_or(color);
        format.background = tint(theme::text(), 0.1);
        format.expand_bg = 0.0;
        format.background_margin = Margin { left: 5, right: 5, top: 0, bottom: 2 };
        format.background_corner_radius = CornerRadius::same(4);
        self.add(text, format);
    }

    fn icon(&mut self, icon: Icon, color: Color32) {
        let mut format = self.base.format();
        format.color = color;
        // A shorter line at the bottom brings the sign down to the middle of the letters.
        let size = self.base.size;
        format.valign = egui::Align::BOTTOM;
        format.line_height = Some(self.base.line - size / 7.0);
        // No line ends beside the icon, so that it stays with its words.
        let mut space = format.clone();
        space.font_id.size *= 0.55;
        self.add("\u{a0}", space.clone());
        self.add(
            &icon.0.to_string(),
            TextFormat { font_id: FontId::new(size, FontFamily::Name("icons".into())), ..format },
        );
        self.add("\u{a0}", space);
    }
}

impl<'a> Builder<'a> {
    fn new(painter: &'a Painter, width: f32, keep_tags: bool, known: &'a Known) -> Self {
        Builder {
            painter,
            width,
            keep_tags,
            all_pictures: false,
            page: false,
            known,
            parts: Vec::new(),
            top: 0.0,
            depth: 0,
        }
    }

    fn prose(&self) -> Type {
        if self.page {
            body(theme::mix(theme::text(), 0.92, theme::canvas())).size(15.5, 24.0)
        } else {
            body(theme::text())
        }
    }

    fn gap(&self, heading: bool) -> f32 {
        match (self.page, heading) {
            (true, true) => 28.0,
            (true, false) => 15.0,
            (false, true) => 20.0,
            (false, false) => GAP,
        }
    }

    /// The source as it is, for a text that cannot be laid out.
    fn plain(mut self, source: &str) -> Block {
        let mut words = Words::new(self.prose(), self.width);
        words.push(source.trim_end(), Inline::default());
        self.place(words, 0.0);
        Block::new(source, self.gap(false), self.top, self.parts)
    }

    fn block(mut self, source: &str) -> Block {
        #[cfg(test)]
        assert!(!source.contains(tests::FAILS));
        let events = parsed(source);
        let heading = matches!(events.first(), Some(Event::Start(Tag::Heading { .. })));
        let mut events = events.into_iter().peekable();
        self.flow(&mut events, 0.0, true);
        Block::new(source, self.gap(heading), self.top, self.parts)
    }

    fn place(&mut self, words: Words, left: f32) {
        let line = words.base.line;
        let galley = self.painter.layout_job(words.job);
        // Rows are drawn on whole pixels, but the next block follows at the exact height.
        let height = galley.rows.len().max(1) as f32 * line;
        self.parts.push(Part::Text { at: vec2(left, self.top), galley, links: words.links, by: By::Words });
        self.top += height;
        if !words.pictures.is_empty() {
            self.top += 6.0;
            self.pictures(&words.pictures, left);
        }
    }

    /// Words with the pictures among them. Those on lines of their own stand between the words.
    fn paragraph(&mut self, events: Vec<Event>, left: f32) {
        if self.only_pictures(&events) {
            let pictures: Vec<_> = events.iter().filter_map(picture_of).map(str::to_owned).collect();
            return self.pictures(&pictures, left);
        }
        let mut lines: Vec<Vec<Event>> = vec![Vec::new()];
        for event in events {
            if self.all_pictures && matches!(event, Event::SoftBreak | Event::HardBreak) {
                lines.push(Vec::new());
            }
            if let Some(line) = lines.last_mut() {
                line.push(event);
            }
        }
        let mut lines = lines.into_iter().peekable();
        let top = self.top;
        while let Some(mut part) = lines.next() {
            let shows = self.only_pictures(&part);
            while let Some(line) = lines.next_if(|line| self.only_pictures(line) == shows) {
                part.extend(line);
            }
            if shows {
                let pictures: Vec<_> = part.iter().filter_map(picture_of).map(str::to_owned).collect();
                self.top += if self.top > top { 6.0 } else { 0.0 };
                self.pictures(&pictures, left);
                continue;
            }
            if matches!(part.first(), Some(Event::SoftBreak | Event::HardBreak)) {
                part.remove(0);
            }
            let words = self.words(&mut part.into_iter().peekable(), self.prose(), self.room(left));
            self.place(words, left);
        }
    }

    /// Blocks below each other until the end of what holds them.
    fn flow(&mut self, events: Events, left: f32, spaced: bool) {
        if self.depth >= DEEPEST {
            return self.flat(events, left);
        }
        self.depth += 1;
        self.blocks_of(events, left, spaced);
        self.depth -= 1;
    }

    /// The words up to the end of what holds them, without the lists and quotes in them.
    fn flat(&mut self, events: Events, left: f32) {
        let mut words = Words::new(self.prose(), self.room(left));
        let mut open = 0;
        while let Some(event) = events.next_if(|event| open > 0 || !matches!(event, Event::End(_))) {
            match event {
                Event::Start(_) => open += 1,
                Event::End(_) => open -= 1,
                Event::Text(text) | Event::Code(text) => {
                    words.push(&text, Inline::default());
                    words.push(" ", Inline::default());
                }
                _ => {}
            }
        }
        self.place(words, left);
    }

    /// What is left of the width. Deep in lists there would be nothing.
    fn room(&self, left: f32) -> f32 {
        (self.width - left).max(60.0)
    }

    fn blocks_of(&mut self, events: Events, left: f32, spaced: bool) {
        let mut first = true;
        while let Some(event) = events.peek() {
            if matches!(event, Event::End(_)) {
                return;
            }
            if !first && spaced {
                self.top += self.gap(matches!(event, Event::Start(Tag::Heading { .. })));
            }
            first = false;
            match events.next() {
                Some(Event::Start(Tag::Heading { level, .. })) => {
                    let (size, line) = match (self.page, level) {
                        (true, HeadingLevel::H1) => (30.0, 37.0),
                        (true, HeadingLevel::H2) => (23.0, 30.0),
                        (true, HeadingLevel::H3) => (19.0, 26.0),
                        (true, _) => (16.0, 23.0),
                        (false, HeadingLevel::H1) => (20.0, 26.0),
                        (false, HeadingLevel::H2) => (18.0, 23.4),
                        (false, HeadingLevel::H3) => (16.0, 20.8),
                        _ => (14.0, 18.2),
                    };
                    let base = body(theme::text()).size(size, line).weight(600.0);
                    let words = self.words(events, base, self.room(left));
                    events.next();
                    self.place(words, left);
                    if self.page && matches!(level, HeadingLevel::H1 | HeadingLevel::H2) {
                        let rect = Rect::from_min_size(pos2(left, self.top + 6.0), vec2(self.room(left), 1.0));
                        self.parts.push(Part::Box {
                            rect,
                            radius: 0.0,
                            fill: theme::edge(),
                            line: Color32::TRANSPARENT,
                        });
                        self.top += 7.0;
                    }
                }
                Some(Event::Start(Tag::Paragraph)) => {
                    let inside = events.by_ref().take_while(|event| !matches!(event, Event::End(TagEnd::Paragraph)));
                    let inside = inside.collect();
                    self.paragraph(inside, left);
                }
                Some(Event::Start(Tag::BlockQuote(_))) => {
                    let start = self.top;
                    self.flow(events, left + 14.8, true);
                    events.next();
                    let bar = Rect::from_min_max(pos2(left, start), pos2(left + 2.0, self.top));
                    self.parts.push(Part::Box {
                        rect: bar,
                        radius: 0.0,
                        fill: tint(theme::text(), 0.35),
                        line: Color32::TRANSPARENT,
                    });
                }
                Some(Event::Start(Tag::CodeBlock(kind))) => {
                    let (name, title) = match &kind {
                        CodeBlockKind::Fenced(words) => {
                            let name = words.split([' ', ',', '{']).next().unwrap_or_default();
                            (name.to_owned(), title_of(&words[name.len()..]))
                        }
                        CodeBlockKind::Indented => Default::default(),
                    };
                    let mut code = String::new();
                    for event in events.by_ref() {
                        match event {
                            Event::Text(text) => code.push_str(&text),
                            Event::End(TagEnd::CodeBlock) => break,
                            _ => {}
                        }
                    }
                    self.code(&name, title, &code, left);
                }
                Some(Event::Start(Tag::List(start))) => {
                    self.list(events, start, left);
                    events.next();
                }
                Some(Event::Start(Tag::Table(columns))) => self.table(events, &columns, left),
                Some(Event::Rule) => {
                    let line = Rect::from_min_size(pos2(left, self.top), vec2(self.room(left), 1.0));
                    self.parts.push(Part::Box {
                        rect: line,
                        radius: 0.0,
                        fill: theme::text(),
                        line: Color32::TRANSPARENT,
                    });
                    self.top += 1.0;
                }
                // HTML is never run.
                Some(Event::Start(Tag::HtmlBlock)) => {
                    let words = self.words(events, self.prose(), self.room(left));
                    events.next();
                    self.place(words, left);
                }
                Some(event) if starts_block(&event) => {
                    self.flow(events, left, spaced);
                    events.next();
                }
                Some(other) => {
                    // The text of a list entry can stand without a paragraph around it. It can begin with
                    // bold words or a link.
                    let mut rest = vec![other];
                    while let Some(next) = events.next_if(|next| !starts_block(next) && !ends_block(next)) {
                        rest.push(next);
                    }
                    self.paragraph(rest, left);
                }
                None => return,
            }
        }
    }

    /// Whether there is nothing but pictures, and all of them are here.
    fn only_pictures(&self, events: &[Event]) -> bool {
        let (mut any, mut inside) = (false, false);
        for event in events {
            match event {
                Event::Start(Tag::Image { dest_url, .. }) if self.known.sizes.contains_key(&**dest_url) => {
                    (any, inside) = (true, true);
                }
                Event::End(TagEnd::Image) => inside = false,
                Event::SoftBreak | Event::HardBreak => {}
                Event::Text(text) if text.trim().is_empty() => {}
                _ if inside => {}
                _ => return false,
            }
        }
        any
    }

    /// Pictures beside each other as far as there is room.
    fn pictures(&mut self, addresses: &[String], left: f32) {
        let end = left + self.room(left);
        let (mut x, mut below) = (left, self.top);
        for address in addresses {
            let size = self.known.sizes.get(address).copied().unwrap_or(Vec2::ZERO);
            let most = 480f32.min(self.room(left));
            let size = size * (most / size.x.max(1.0)).min(480.0 / size.y.max(1.0)).min(1.0);
            if x > left && x + size.x > end {
                (x, self.top) = (left, below + 4.0);
            }
            let rect = Rect::from_min_size(pos2(x, self.top), size);
            self.parts.push(Part::Picture { rect, address: address.clone() });
            x = rect.right() + 4.0;
            below = below.max(rect.bottom());
        }
        self.top = below + 6.0;
    }

    fn words(&self, events: Events, base: Type, width: f32) -> Words {
        let mut words = Words { on_message: self.keep_tags, ..Words::new(base, width) };
        let mut looks = vec![Inline::default()];
        let mut open: Vec<(usize, String)> = Vec::new();
        while let Some(event) = events.next_if(|event| !ends_block(event)) {
            let look = looks.last().copied().unwrap_or_default();
            match event {
                // Around a tag that is not shown there can be a space on both sides.
                Event::Text(text) if !self.keep_tags && words.job.text.ends_with(' ') => {
                    words.push_linked(text.trim_start_matches(' '), look);
                }
                Event::Text(text) => words.push_linked(&text, look),
                Event::InlineHtml(text) | Event::Html(text) if self.keep_tags => words.push(&text, look),
                Event::InlineHtml(text) | Event::Html(text) => words.push(&between_tags(&text), look),
                Event::Code(text) => {
                    let start = words.letters;
                    let names_file = look.link.is_none() && crate::links::is_file(&text);
                    let link = if names_file { Some(words.shade(theme::link_file())) } else { look.link };
                    // On the blue of a message of the person it stays white.
                    let color = if self.keep_tags { words.base.color } else { crate::spark::code() };
                    words.code(&text, Inline { link, ..look }, color);
                    if names_file {
                        words.links.push((start..words.letters, text.to_string()));
                    }
                }
                Event::SoftBreak if !self.keep_tags && words.job.text.ends_with(' ') => {}
                Event::SoftBreak => words.push(" ", look),
                Event::HardBreak => words.push("\n", look),
                Event::Start(tag) => {
                    let mut look = look;
                    match tag {
                        Tag::Strong => look.bold = true,
                        Tag::Emphasis => look.slanted = true,
                        Tag::Strikethrough => look.struck = true,
                        Tag::Link { dest_url, .. } => {
                            if let Some((icon, color)) = named(&dest_url) {
                                look.named = Some(color);
                                // It opens nothing, so it is no link here.
                                open.push((usize::MAX, String::new()));
                                words.icon(icon, color);
                                looks.push(look);
                                continue;
                            }
                            let (icon, color) = crate::links::look_of(&dest_url);
                            let color = words.shade(color);
                            look.link = Some(color);
                            open.push((words.letters, dest_url.to_string()));
                            words.icon(icon, color);
                        }
                        // A picture from the web would tell its server that this was read.
                        Tag::Image { dest_url, .. } => {
                            let playable = (crate::links::audio(&dest_url) || crate::links::video(&dest_url))
                                && !is_web(&dest_url);
                            let color = words.shade(if playable { theme::primary() } else { theme::link_picture() });
                            look.link = Some(color);
                            open.push((words.letters, dest_url.to_string()));
                            words.icon(if playable { icons::PLAY } else { icons::IMAGE }, color);
                        }
                        _ => {}
                    }
                    looks.push(look);
                }
                Event::End(tag) => {
                    looks.pop();
                    if matches!(tag, TagEnd::Link | TagEnd::Image)
                        && let Some((start, address)) = open.pop()
                        && start != usize::MAX
                    {
                        let is_picture = tag == TagEnd::Image;
                        let gone = is_picture && self.known.gone.contains(&address);
                        if is_picture && self.all_pictures && self.known.sizes.contains_key(&address) {
                            words.pictures.push(address.clone());
                        }
                        words.links.push((start..words.letters, address));
                        if gone {
                            let quiet = Type { color: theme::muted(), ..words.base }.format();
                            words.add(" (picture not available)", quiet);
                        }
                    }
                }
                _ => {}
            }
        }
        words
    }

    fn code(&mut self, name: &str, title: Option<String>, whole: &str, left: f32) {
        let code = whole.trim_end_matches('\n');
        let width = self.room(left);
        let base = sm(theme::text()).size(13.0, 17.875).mono();
        let mut job = LayoutJob::default();
        let id = egui::Id::unique(code);
        let all = self.painter.ctx().data(|data| data.get_temp::<Unwrapped>(unwrapped()));
        let wraps = !all.is_some_and(|all| all.codes.contains(&id));
        job.wrap.max_width = if wraps { width - 30.78 } else { f32::INFINITY };
        for (range, color, slanted) in highlight::colors(code, name) {
            let mut format = Type { color, ..base }.format();
            format.italics = slanted;
            job.append(&code[range], 0.0, format);
        }
        let galley = self.painter.layout_job(job);
        let height = 43.36 + galley.rows.len().max(1) as f32 * base.line + 14.24;
        let rect = Rect::from_min_size(pos2(left, self.top), vec2(width, height));
        self.parts.push(Part::Box { rect, radius: 8.0, fill: theme::code(), line: Color32::TRANSPARENT });
        let words = if name.is_empty() { "text" } else { name };
        let of_language = file_icons::file_of_language(words);
        let mut label = title.as_deref().unwrap_or(words);
        let mut label_left = left + 14.0;
        if title.is_some() || file_icons::is_known(&of_language) {
            let name = title.clone().unwrap_or(of_language);
            self.parts.push(Part::File { at: vec2(left + 13.0, self.top + 12.0), name });
            label_left += 19.0;
            label = title.as_deref().unwrap_or_default();
        }
        if !label.is_empty() {
            let look = sm(theme::muted()).size(11.0, 14.0);
            let look = if title.is_some() { look.mono() } else { look };
            let galley = look.lay(self.painter, label, (width - 116.0).max(20.0));
            self.parts.push(Part::Text {
                at: vec2(label_left, self.top + 12.0),
                galley,
                links: Vec::new(),
                by: By::Words,
            });
        }
        let at = vec2(left + 15.39, self.top + 43.36);
        self.parts.push(if wraps {
            Part::Text { at, galley, links: Vec::new(), by: By::Lines }
        } else {
            // The scroll bar stands in the space below the last line.
            let size = vec2(width - 30.78, height - 43.36 - 4.0);
            Part::Wide { rect: Rect::from_min_size(at.to_pos2(), size), galley }
        });
        self.parts.push(Part::Wrap { at: vec2(left + width - 57.0, self.top + 7.0), code: id, on: wraps });
        self.parts.push(Part::Copy { at: vec2(left + width - 31.0, self.top + 7.0), text: code.to_owned() });
        if let Some(command) = command_of(name, whole) {
            self.parts.push(Part::Run { at: vec2(left + width - 83.0, self.top + 7.0), command: command.to_owned() });
        }
        self.top += height;
    }

    fn list(&mut self, events: Events, start: Option<u64>, left: f32) {
        let mut number = start;
        let mut first = true;
        let mut nested_before = false;
        while let Some(Event::Start(Tag::Item)) = events.peek() {
            events.next();
            if !first {
                self.top += if nested_before { GAP } else { 4.0 };
            }
            first = false;
            let top = self.top;
            let mut text = left + 20.0;
            if let Some(Event::TaskListMarker(done)) = events.peek() {
                let square = Rect::from_min_size(pos2(left, top + 5.0), Vec2::splat(13.0));
                let fill = if *done { theme::primary() } else { theme::control_rest() };
                self.parts.push(Part::Box {
                    rect: square,
                    radius: 2.0,
                    fill,
                    line: if *done { theme::primary() } else { theme::icon() },
                });
                if *done {
                    let at = vec2(left + 1.0, top + 6.0);
                    self.parts.push(Part::Icon { at, icon: icons::CHECK, size: 11.0, color: theme::on_primary() });
                }
                text = left + 21.6;
                events.next();
            } else if let Some(value) = &mut number {
                let label = self.prose().lay(self.painter, &format!("{value}."), 80.0);
                let at = vec2(left + 16.0 - label.size().x, top);
                self.parts.push(Part::Text { at, galley: label, links: Vec::new(), by: By::Words });
                *value += 1;
            } else {
                self.parts.push(Part::Dot(vec2(left + 6.5, top + 11.8)));
            }
            let parts = self.parts.len();
            self.flow(events, text, true);
            if self.top == top {
                self.top += 22.75;
            }
            nested_before = self.parts.len() > parts + 1;
            events.next();
        }
    }

    fn table(&mut self, events: Events, columns: &[Alignment], left: f32) {
        let mut rows: Vec<Vec<Words>> = Vec::new();
        let mut head = false;
        while let Some(event) = events.next() {
            match event {
                Event::Start(Tag::TableHead) => {
                    head = true;
                    rows.push(Vec::new());
                }
                Event::Start(Tag::TableRow) => rows.push(Vec::new()),
                Event::End(TagEnd::TableHead) => head = false,
                Event::Start(Tag::TableCell) => {
                    let base = if head { self.prose().weight(600.0) } else { self.prose() };
                    let words = self.words(events, base, f32::INFINITY);
                    events.next();
                    if let Some(row) = rows.last_mut() {
                        row.push(words);
                    }
                }
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
        // Each column gets its share of the width by the widest text in it.
        let last = columns.len().saturating_sub(1);
        let pads = |column: usize| (if column == 0 { 0.0 } else { 12.0 }, 12.0);
        let (mut wide, mut least) = (vec![0.0f32; columns.len()], vec![0.0f32; columns.len()]);
        for row in &rows {
            for (column, words) in row.iter().enumerate().take(columns.len()) {
                let text = self.painter.layout_job(words.job.clone());
                let (before, after) = pads(column);
                wide[column] = wide[column].max(text.size().x + before + after);
                least[column] = least[column].max(longest_word(&text) + before + after + 1.0);
            }
        }
        let whole = self.room(left);
        let wide = shares(whole, &wide, &least);
        let copied = rows.iter().map(|row| {
            let cells: Vec<_> = row.iter().map(|words| words.job.text.as_str()).collect();
            cells.join("\t")
        });
        let copied: Vec<String> = copied.collect();
        let pictures: Vec<String> = rows.iter().flatten().flat_map(|words| words.pictures.clone()).collect();
        for (number, row) in rows.into_iter().enumerate() {
            let (above, below) = if number == 0 { (8.4, 9.7) } else { (7.2, 8.2) };
            let mut height = 22.75f32;
            let mut x = left;
            for (column, mut words) in row.into_iter().enumerate().take(columns.len()) {
                let (before, after) = pads(column);
                let after = if column == last { 0.0 } else { after };
                let room = wide[column] - before - after;
                words.job.wrap.max_width = room;
                let galley = self.painter.layout_job(words.job);
                height = height.max(galley.rows.len() as f32 * 22.75);
                let shift = match columns[column] {
                    Alignment::Right => room - galley.size().x,
                    Alignment::Center => (room - galley.size().x) / 2.0,
                    _ => 0.0,
                };
                let at = vec2(x + before + shift.max(0.0), self.top + above);
                self.parts.push(Part::Text { at, galley, links: words.links, by: By::Row(number) });
                x += wide[column];
            }
            self.top += above + height + below;
            let line = Rect::from_min_size(pos2(left, self.top - 1.0), vec2(whole, 1.0));
            self.parts.push(Part::Box { rect: line, radius: 0.0, fill: tint(rule(), 0.6), line: Color32::TRANSPARENT });
        }
        self.parts.push(Part::Copy { at: vec2(self.width - 20.0, self.top + 2.5), text: copied.join("\n") });
        self.top += 26.5;
        if !pictures.is_empty() {
            self.pictures(&pictures, left);
        }
    }
}

/// The one line of a block that can be run as it is seen, and nothing that only looks like it.
fn command_of<'a>(language: &str, code: &'a str) -> Option<&'a str> {
    let shells = ["sh", "bash", "zsh", "fish", "shell", "powershell", "pwsh"];
    let command = code.strip_suffix('\n').filter(|_| shells.contains(&language))?;
    let unseen = |letter: char| {
        letter.is_control()
            || matches!(letter, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}')
            || matches!(letter, '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
            || matches!(letter, '\u{600}'..='\u{605}' | '\u{6dd}' | '\u{70f}' | '\u{890}' | '\u{891}' | '\u{8e2}')
    };
    let command = command.trim();
    (!command.is_empty() && !command.ends_with('\\') && !code[..code.len() - 1].contains(unseen)).then_some(command)
}

fn longest_word(galley: &Galley) -> f32 {
    let mut longest = 0.0f32;
    for row in &galley.rows {
        let mut start = None;
        for glyph in &row.glyphs {
            // A hard space holds the sign of a link to its first word.
            if glyph.chr.is_whitespace() && glyph.chr != '\u{a0}' {
                start = None;
                continue;
            }
            longest = longest.max(glyph.max_x() - *start.get_or_insert(glyph.pos.x));
        }
    }
    longest
}

/// The width of each column: its share by the widest text in it, but at least its longest word. Where
/// there is no room for that, the columns with the longest words give way.
fn shares(whole: f32, wide: &[f32], least: &[f32]) -> Vec<f32> {
    let mut widths = vec![0.0; wide.len()];
    let mut open: Vec<usize> = (0..wide.len()).collect();
    let mut room = whole;
    if least.iter().sum::<f32>() > whole {
        open.sort_by(|a, b| least[*a].total_cmp(&least[*b]));
        for (place, column) in open.iter().enumerate() {
            widths[*column] = least[*column].min(room / (open.len() - place) as f32);
            room -= widths[*column];
        }
        return widths;
    }
    loop {
        let total: f32 = open.iter().map(|column| wide[*column]).sum::<f32>().max(1.0);
        let part = room / total;
        let (narrow, others): (Vec<_>, Vec<_>) =
            open.iter().partition(|column| wide[**column] * part < least[**column]);
        if narrow.is_empty() {
            others.iter().for_each(|column: &usize| widths[*column] = wide[*column] * part);
            return widths;
        }
        for column in narrow {
            widths[column] = least[column];
            room -= least[column];
        }
        open = others;
    }
}

/// The file a block of code says it is from, as in "ts title=src/a.ts" or "ts src/a.ts".
fn title_of(words: &str) -> Option<String> {
    for name in ["title=", "file=", "filename="] {
        let Some(place) = words.find(name) else { continue };
        if !words[..place].is_empty() && !words[..place].ends_with(char::is_whitespace) {
            continue;
        }
        let value = &words[place + name.len()..];
        let value = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..].split(quote).next().unwrap_or_default().trim(),
            _ => value.split_whitespace().next().unwrap_or_default(),
        };
        if !value.is_empty() {
            return Some(value.to_owned());
        }
    }
    let is_file = |word: &&str| {
        let name = word.rsplit('/').next().unwrap_or(word);
        let Some((stem, end)) = name.rsplit_once('.') else { return false };
        !stem.is_empty()
            && !end.is_empty()
            && end.chars().all(|sign| sign.is_ascii_alphanumeric())
            && !stem.starts_with(|sign: char| sign == '.' || sign.is_ascii_digit())
            && word.chars().all(|sign| sign.is_alphanumeric() || "_@./+$-[]()".contains(sign))
    };
    words.split_whitespace().find(is_file).map(str::to_owned)
}

fn starts_block(event: &Event) -> bool {
    matches!(event, Event::Rule)
        || matches!(event, Event::Start(tag) if !matches!(
            tag,
            Tag::Strong | Tag::Emphasis | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. }
        ))
}

fn ends_block(event: &Event) -> bool {
    matches!(event, Event::End(tag) if !matches!(
        tag,
        TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image
    ))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A text that cannot be laid out, for the tests of what happens then.
    pub const FAILS: &str = "this block fails";

    #[test]
    fn pictures_that_are_here_get_their_place() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let mut document = Document::default();
            let text = "Words\n\n![a](a.png) ![b](b.png)\n\nIn ![a](a.png) words";
            assert_eq!(Document::pictures_in(text), ["a.png", "b.png", "a.png"]);
            document.update(ui.painter(), text, 500.0);
            assert!(document.pictures(Pos2::ZERO).is_empty());
            let before = document.height;
            let sizes = [("a.png".to_owned(), vec2(960.0, 100.0)), ("b.png".to_owned(), vec2(64.0, 64.0))];
            document.know_pictures(Known { sizes: sizes.into(), ..Known::default() });
            document.update(ui.painter(), text, 500.0);
            let all = document.pictures(Pos2::ZERO);
            let sizes: Vec<_> = all.iter().map(|(rect, _)| rect.size()).collect();
            assert_eq!(sizes, [vec2(480.0, 50.0), vec2(64.0, 64.0)]);
            // There is no room beside the first one.
            assert!(all[1].0.top() > all[0].0.bottom() && document.height > before + 60.0);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn pictures_among_words_are_shown_below_their_line_in_a_reply() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for (text, count) in [
                ("Here it is:\n![a](a.png)\nAnd after it:\n![b](a.png)", 2),
                ("Here it is: ![a](a.png) and more", 1),
                ("- One ![a](a.png)\n- Two\n  ![a](a.png)", 2),
                ("**![a](a.png)**", 1),
                ("| Before | After |\n|---|---|\n| ![a](a.png) | ![a](a.png) |", 2),
                ("Gone: ![b](b.png)", 0),
            ] {
                let mut document = Document { all_pictures: true, ..Document::default() };
                let sizes = [("a.png".to_owned(), vec2(100.0, 50.0))].into();
                document.know_pictures(Known { sizes, gone: ["b.png".to_owned()].into() });
                document.update(ui.painter(), text, 500.0);
                let all = document.pictures(Pos2::ZERO);
                assert_eq!(all.len(), count, "{text}");
                for block in &document.blocks {
                    let rows = block.parts.iter().filter_map(|part| match part {
                        Part::Text { at, galley, .. } => Some(Rect::from_min_size(at.to_pos2(), galley.size())),
                        _ => None,
                    });
                    for row in rows {
                        assert!(
                            all.iter().all(|(place, _)| !place.shrink(1.0).intersects(row)),
                            "{text}: {row:?} {all:?}"
                        );
                    }
                }
                assert!(all.iter().all(|(place, _)| place.bottom() <= document.height), "{text}");
            }
        });
        out.textures_delta.clear();
    }

    #[test]
    fn paths_of_windows_keep_their_backslashes() {
        for (text, path) in [
            (r"![a](C:\out\one.png)", r"C:\out\one.png"),
            (r"![a](C:\Users\me\.t3\_new\a%20b.png)", r"C:\Users\me\.t3\_new\a%20b.png"),
            (r#"![a](<C:\My files\-x\a (1).png> "A title")"#, r"C:\My files\-x\a (1).png"),
            (r"![a](C:\\out\\one.png)", r"C:\out\one.png"),
            (r"![a](C:/out/one.png)", "C:/out/one.png"),
        ] {
            assert_eq!(Document::pictures_in(text), [path], "{text}");
        }
    }

    #[test]
    fn written_addresses_are_links() {
        let found =
            |text: &str| addresses(text).into_iter().map(|(range, _)| text[range].to_owned()).collect::<Vec<_>>();
        for (text, links) in [
            (
                "see https://a.dev/x_y, or (www.a.org/b) and me@a.com.",
                vec!["https://a.dev/x_y", "www.a.org/b", "me@a.com"],
            ),
            (
                "http://localhost:5733 and https://a.dev/w_(b)) \u{1f600}https://b.dev",
                vec!["http://localhost:5733", "https://a.dev/w_(b)", "https://b.dev"],
            ),
            ("www. www https:// http://. a@b @x.y xwww.a.b ahttps://a.b me@a. www.\u{e9}", vec!["www.\u{e9}"]),
        ] {
            assert_eq!(found(text), links, "{text}");
        }
        assert_eq!(addresses("WWW.a.b")[0].1, "http://WWW.a.b");
        let words = |links: &str| match &laid_out(links).blocks[0].parts[0] {
            Part::Text { links, .. } => links.iter().map(|(_, address)| address.clone()).collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        assert_eq!(
            words("**https://a.dev/a_b&c=1.** `www.a.b` [www.x.y](https://b.dev)"),
            ["https://a.dev/a_b&c=1", "https://b.dev"]
        );
    }

    #[test]
    fn links_show_by_their_color_where_they_lead() {
        for (text, words, color) in [
            ("see [words](https://a.b) x", "words", theme::link_web()),
            ("see https://a.b x", "https://a.b", theme::link_web()),
            ("see [words](http://localhost:5733) x", "words", theme::link_here()),
            ("see [words](src/a.rs#L3) x", "words", theme::link_file()),
            ("see [`a.rs`](src/a.rs) x", "a.rs", theme::link_file()),
            ("see `src/a.rs:3` x", "src/a.rs:3", theme::link_file()),
            ("see `a.rs` x", "a.rs", crate::spark::code()),
            ("see ![words](a.png) x", "words", theme::link_picture()),
            ("see me@a.com x", "me@a.com", theme::link_mail()),
        ] {
            let document = laid_out(text);
            let Part::Text { galley, .. } = &document.blocks[0].parts[0] else { panic!("{text} is no text") };
            let job = &galley.job;
            let of = |words: &str| {
                let section = job.sections.iter().find(|section| {
                    let range = &section.byte_range;
                    job.text[range.start.0..range.end.0] == *words
                });
                section.unwrap_or_else(|| panic!("{words} in {text}")).format.color
            };
            assert_eq!((of(words), of("see "), of(" x")), (color, theme::text(), theme::text()), "{text}");
        }
    }

    #[test]
    fn links_in_a_message_are_lighter() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut document = Document { keep_tags: true, ..Document::default() };
        let source = "see [web](https://a.b), https://c.d, `src/a.rs:3` and ![shot](a.png)";
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| document.update(ui.painter(), source, 700.0));
        output.textures_delta.clear();
        let Part::Text { galley, links, .. } = &document.blocks[0].parts[0] else { panic!("no text") };
        let colors: Vec<_> = links.iter().map(|(range, _)| color_at(galley, range.start)).collect();
        let kinds = [theme::link_web(), theme::link_web(), theme::link_file(), theme::link_picture()];
        assert_eq!(colors, kinds.map(theme::on_message));
    }

    #[test]
    fn no_line_ends_with_the_sign_of_a_link() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let source = "Look at [the guide](https://a.b/c), [說明文字在這裡](https://a.b), [ការណែនាំនេះ](a.md), [`rows.rs`](src/rows.rs), \
            [-x](a.md), https://a.b/one/two/three?four=five and me@example.com, or ![plan](a.png) and [Donaudampfschifffahrt](#x).";
        for width in 60..420 {
            let mut document = Document::default();
            let draw = |ui: &mut Ui| document.update(ui.painter(), source, width as f32);
            ctx.run_ui(egui::RawInput::default(), draw).textures_delta.clear();
            for part in document.blocks.iter().flat_map(|block| &block.parts) {
                let Part::Text { galley, .. } = part else { continue };
                for row in &galley.rows {
                    let last = row.glyphs.iter().rev().map(|glyph| glyph.chr).find(|letter| !letter.is_whitespace());
                    let is_sign = last.is_some_and(|letter| ('\u{e000}'..='\u{f8ff}').contains(&letter));
                    assert!(!is_sign, "{width}: {:?}", row.text());
                }
            }
        }
    }

    #[test]
    fn only_a_command_that_is_seen_as_a_whole_can_be_run() {
        assert_eq!(command_of("sh", "npm test\n"), Some("npm test"));
        for (language, code) in [
            ("rust", "npm test\n"),
            ("sh", "npm test"),
            ("sh", "npm test\nrm -rf x\n"),
            ("sh", "npm test \\\n"),
            ("bash", "echo \u{202e}a\n"),
            ("bash", "echo a\u{200b}b\n"),
            ("bash", "echo\rrm\n"),
            ("sh", " \n"),
        ] {
            assert_eq!(command_of(language, code), None, "{code:?}");
        }
    }

    #[test]
    fn a_narrow_column_keeps_its_longest_word_whole() {
        let near = |given: Vec<f32>, wanted: &[f32]| {
            assert!(given.iter().zip(wanted).all(|(one, other)| (one - other).abs() < 0.01), "{given:?}");
        };
        near(shares(100.0, &[10.0, 30.0], &[5.0, 5.0]), &[25.0, 75.0]);
        near(shares(100.0, &[10.0, 990.0], &[20.0, 30.0]), &[20.0, 80.0]);
        near(shares(100.0, &[10.0, 10.0, 980.0], &[20.0, 20.0, 500.0]), &[20.0, 20.0, 60.0]);
        let long = "a long text about it ".repeat(20);
        let run = |text: &str| {
            let document = laid_out(text);
            document.blocks.iter().flat_map(|block| &block.parts).any(|part| matches!(part, Part::Run { .. }))
        };
        assert!(run("```sh\nnpm test\n```") && !run("```sh\nnpm test"));
        let document = laid_out(&format!("| Finding | About |\n| --- | --- |\n| 1 | {long} |"));
        let words = document.blocks.iter().flat_map(|block| &block.parts).filter_map(|part| match part {
            Part::Text { galley, .. } => Some(galley),
            _ => None,
        });
        let heading = words.into_iter().find(|galley| galley.text() == "Finding").expect("the heading");
        assert_eq!(heading.rows.len(), 1);
        let document = laid_out(&format!("| A | About |\n| --- | --- |\n| [Finding](https://a.b) | {long} |"));
        let is_whole = |part: &Part| matches!(part, Part::Text { galley, .. } if galley.text().ends_with("Finding") && galley.rows.len() == 1);
        assert!(document.blocks.iter().flat_map(|block| &block.parts).any(is_whole));
    }

    #[test]
    fn a_block_of_code_names_its_file() {
        for (words, title) in [
            (" title=\"My file\"", Some("My file")),
            (" title=' ' file=src/main.ts", Some("src/main.ts")),
            (" ./src/index.ts {1,3}", Some("./src/index.ts")),
            (" (auth)/[slug]/page.tsx", Some("(auth)/[slug]/page.tsx")),
            (" ... metadata 1.5", None),
            ("", None),
        ] {
            assert_eq!(title_of(words).as_deref(), title, "{words}");
        }
    }

    fn laid_out(text: &str) -> Document {
        let ctx = egui::Context::default();
        let mut document = Document::default();
        ctx.run_ui(egui::RawInput::default(), |ui| theme::install(ui.ctx())).textures_delta.clear();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| document.update(ui.painter(), text, 728.0));
        out.textures_delta.clear();
        document
    }

    #[test]
    fn a_markdown_page_reflows_with_reading_styles() {
        let ctx = egui::Context::default();
        let mut document = Document::default();
        let text = "# A heading\n\nParagraph text.";
        ctx.run_ui(egui::RawInput::default(), |ui| theme::install(ui.ctx())).textures_delta.clear();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            document.update(ui.painter(), text, 600.0);
            let chat_height = document.height;
            document.update_page(ui.painter(), text, 600.0);
            assert!(document.height > chat_height);
            assert!(document.blocks[0].parts.iter().any(|part| matches!(part, Part::Box { .. })));
            document.update(ui.painter(), text, 600.0);
            assert_eq!(document.height, chat_height);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn code_stands_on_the_line_of_the_words_beside_it() {
        for text in ["words `code` words", "words **bold `code`**", "# Words `code`", "## Words `code`"] {
            let document = laid_out(text);
            let Part::Text { galley, .. } = &document.blocks[0].parts[0] else { panic!("{text} is no text") };
            let lines: Vec<f32> = galley.rows[0].glyphs.iter().map(|glyph| glyph.pos.y).collect();
            assert!(lines.iter().all(|line| *line == lines[0]), "{text}: {lines:?}");
        }
    }

    #[test]
    fn a_text_is_cut_into_its_blocks() {
        assert_eq!(blocks("# A\n\ntext\n\n- a\n- b\n\n---\n").len(), 4);
        assert_eq!(blocks("```\nunfinished").len(), 1);
    }

    #[test]
    fn heights_are_those_of_the_web_app() {
        let close = |text: &str, height: f32| {
            let found = laid_out(text).height;
            assert!((found - height).abs() < 0.6, "{text}: {found} and not {height}");
        };
        close("one", 22.75);
        close("one\n\ntwo", 55.89);
        close("## head\n\ntext", 23.4 + 10.39 + 22.75);
        close("1. a\n2. b\n   - c\n   - d\n3. e", 142.53);
        close("```ts\na\nb\nc\nd\ne\n```", 146.97);
        close("| a | b |\n| - | - |\n| c | d |\n| e | f |", 143.6);
    }

    #[test]
    fn only_the_words_between_tags_are_shown() {
        assert_eq!(between_tags("<context id=\"a\">"), "");
        assert_eq!(between_tags("<b>one</b><br/>two <!-- > -->three"), "one\ntwo three");
        assert_eq!(between_tags("<!-- open"), "");
    }

    /// Lays out and draws texts without the net that catches what fails.
    fn strictly(texts: impl IntoIterator<Item = String>) {
        let texts: Vec<String> = texts.into_iter().collect();
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |ui| theme::install(ui.ctx())).textures_delta.clear();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for (number, text) in texts.iter().enumerate() {
                for keep_tags in [false, true] {
                    let laid = safe::tried(|| {
                        let mut document = Document { keep_tags, ..Document::default() };
                        for source in blocks(text) {
                            let block = Builder::new(ui.painter(), 400.0, keep_tags, &Known::default()).block(source);
                            assert!(block.height.is_finite());
                            document.blocks.push(block);
                        }
                        document.show(ui, pos2(0.0, 0.0), ui.scope_id().with((number, keep_tags)));
                    });
                    assert!(laid.is_some(), "this ends the program: {text:?}");
                }
            }
        });
        out.textures_delta.clear();
    }

    #[test]
    fn a_list_entry_can_begin_with_other_words_than_plain_ones() {
        let entries = ["**bold** and text", "*slanted*", "~~struck~~ x", "[words](https://a.b) x", "![a](b)", "`code`"];
        for sign in ["- ", "1. ", "- [ ] ", "- [x] ", "> - ", "- - "] {
            strictly(entries.iter().map(|entry| format!("{sign}{entry}\n{sign}{entry}\n  - {entry}\n")));
        }
        assert_eq!(laid_out("- **bold** and text").blocks[0].parts.len(), 2);
        let looks = |text: &str| {
            let document = laid_out(text);
            let Part::Text { galley, .. } = &document.blocks[0].parts[1] else { panic!("no text") };
            galley.job.sections.iter().map(|section| section.format.clone()).collect::<Vec<_>>()
        };
        let (bold, slanted, plain) = (looks("- **a** b"), looks("- *a* b"), looks("- a b"));
        assert!(bold[0] != plain[0] && slanted[0] != plain[0] && bold[1] == plain[0]);
        assert_eq!(laid_out("- **bold** and text").height, laid_out("- bold and text").height);
    }

    /// Like an answer of an agent, with everything in it that Markdown has.
    const ANSWER: &str = "# Done **now**\n\nI changed *two* files, see [the list](src/a.rs#L3) and https://a.b:\n\n\
        - **Tests:** all `42` pass\n- *Style* fine\n  1. [link](https://x.y) first\n     ```rust\n     fn a() {}\n\
        \u{20}    ```\n  2. ~~old~~ new\n\n     more **words\n     over** lines\n- [x] **done**\n- [ ] open\n\n\
        > **Note:** ខ្មែរ 👩‍👩‍👧 e\u{301}\n> - **a**\n>\n> > deeper\n\n| **A** | B |\n|:-:|--:|\n| `x \\| y` | **z** |\n\n\
        <details><summary>**More**</summary>\n\ntext<br>\n\n</details>\n\n***\n\n```ts title=\"a.ts\"\nconst a = `b`;\n```\n\n\
        ![picture](a.png \"t\") \\* &amp; [t](t3-context://v1/thread/1) <b>x</b>\n\nTitle\n===\n";

    #[test]
    fn an_answer_can_be_cut_off_at_every_place() {
        strictly(ANSWER.char_indices().map(|(place, _)| ANSWER[..place].to_owned()));
        strictly(ANSWER.char_indices().step_by(3).map(|(place, _)| ANSWER[place..].to_owned()));
    }

    #[test]
    fn no_mixture_of_signs_ends_the_program() {
        const PIECES: [&str; 64] = [
            "- ",
            "* ",
            "+ ",
            "1. ",
            "0) ",
            "999999999. ",
            "- [ ] ",
            "- [x]",
            "> ",
            ">",
            "#",
            "## ",
            "###### ",
            "**",
            "*",
            "_",
            "__",
            "~~",
            "~",
            "`",
            "``",
            "```",
            "```rs\n",
            "~~~\n",
            "[",
            "]",
            "](",
            "](x)",
            "[a]: b\n",
            "![",
            ")",
            "<",
            ">",
            "<b>",
            "</b>",
            "<!--",
            "-->",
            "<br>",
            "<div>\n",
            "</div>\n",
            "|",
            "|-|-|\n",
            "| a | b |\n",
            ":-:",
            "---\n",
            "===\n",
            "\n",
            "\n\n",
            "  ",
            "    ",
            "\t",
            "\r\n",
            "\\",
            "&amp;",
            "&#0;",
            "https://a.b",
            "word",
            "ខ្មែរ",
            "👩‍👩‍👧",
            "\u{202e}",
            "\0",
            "\u{feff}",
            "a@b.c",
            "\u{301}",
        ];
        // The same made-up texts each time, so that a failure can be seen again.
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move |most: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % most as u64) as usize
        };
        strictly((0..3_000).map(|_| (0..=next(14)).map(|_| PIECES[next(PIECES.len())]).collect()));
    }

    #[test]
    fn lists_and_quotes_can_be_as_deep_as_anybody_writes() {
        let steps = (0..400).map(|depth| format!("{}- **a**\n", "  ".repeat(depth))).collect();
        strictly([">".repeat(20_000) + " a", "- ".repeat(5_000) + "**a**", "1. > ".repeat(3_000) + "a", steps]);
        strictly(["*".repeat(20_000) + "a", "[".repeat(20_000), "**a ".repeat(5_000), "|".repeat(5_000) + "\n|-|"]);
    }

    #[test]
    fn a_block_that_fails_is_shown_as_it_was_written() {
        let document = laid_out(&format!("one\n\n**{FAILS}**\n\ntwo"));
        assert_eq!(document.blocks.len(), 3);
        let Part::Text { galley, .. } = &document.blocks[1].parts[0] else { panic!("no text") };
        assert_eq!(galley.text(), format!("**{FAILS}**"));
    }

    #[test]
    fn odd_text_does_not_stop_the_window() {
        for text in [
            "",
            "|a|\n|-|\n|",
            "> > - 1. x",
            "[a](",
            "- [ ]",
            "<script>alert(1)</script>",
            "![x](y)",
            "- a\n\n  b\n  ```\n  c",
            "***",
        ] {
            laid_out(text);
        }
    }

    #[test]
    fn only_web_pages_can_open() {
        assert!(is_web("https://example.com"));
        assert!(!is_web("file:///etc/passwd"));
        assert!(!is_web("C:\\Windows\\System32\\calc.exe"));
    }
}
