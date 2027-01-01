//! Selecting any words of the window, as in a browser.
//!
//! Most texts of the window are only painted, so egui knows nothing of them and cannot select them. This looks at all
//! texts of the finished picture instead: a drag that begins on words marks every word between there and the mouse,
//! in the column where it began. A double click marks a word and a triple click its line, where the click does
//! nothing else. Ctrl+C copies the marked words, and letting go of the mouse copies them too, as `copied.rs` does.
//!
//! Texts that egui selects itself (the chat, `theme::selectable`) keep their own selection when a drag begins on them.
//! A drag that begins on other words marks them as well.

use eframe::egui::{
    self, Context, CursorIcon, Event, FullOutput, Galley, OutputCommand, Plugin, Pos2, Rect, Shape, ViewportId,
    emath::TSTransform,
    epaint::ClippedShape,
    text::CCursor,
    text_selection::{CCursorRange, LabelSelectionState, visuals::paint_text_selection},
};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

/// How far the mouse moves before a press is a drag, the same as egui counts.
const DRAGS: f32 = 6.0;
/// Things painted over words that are at least so big and so opaque hide them, like a dialog or a menu.
const COVERS: f32 = 24.0;
const OPAQUE: u8 = 200;

/// A place before a letter of a text on the screen. The text is found again in the next picture by its words.
#[derive(Clone, Debug, PartialEq)]
struct End {
    text: String,
    at: Pos2,
    letter: usize,
}

#[derive(Default)]
struct Window {
    /// The button went down on words here, and the mouse has not gone far enough to be a drag.
    pressed: Option<(Pos2, End)>,
    /// Where the selection began, and where it goes to. While the mouse drags, the second end is the mouse.
    ends: Option<(End, Option<End>)>,
    dragging: bool,
    /// What is marked, as it is copied.
    text: String,
}

#[derive(Default)]
pub struct Select(HashMap<ViewportId, Window>);

pub fn install(ctx: &Context) {
    if ctx.with_plugin(|_: &mut Select| ()).is_none() {
        ctx.add_plugin(Select::default());
    }
}

/// A text of the finished picture, where it stands on the screen.
pub struct Words {
    index: usize,
    at: Pos2,
    galley: Arc<Galley>,
    clip: Rect,
    /// Where it is moved to while it glides or appears (`lens.rs`, `motion.rs`).
    to_screen: TSTransform,
}

impl Words {
    /// What it says, without the signs that are icons.
    pub fn said(&self) -> Option<String> {
        Some(crate::reader::plain(self.galley.text())).filter(|said| !said.is_empty())
    }

    pub fn rect(&self) -> Rect {
        self.to_screen.mul_rect(self.galley.rect.translate(self.at.to_vec2()).intersect(self.clip))
    }

    /// A place of the galley on the screen.
    fn screen(&self, place: Rect) -> Rect {
        self.to_screen.mul_rect(place.translate(self.at.to_vec2()))
    }

    /// The place before this letter.
    fn caret(&self, letter: usize) -> Caret {
        let place = self.screen(self.galley.pos_from_cursor(CCursor::new(letter)));
        Caret { top: place.top(), bottom: place.bottom(), x: place.left() }
    }

    fn local(&self, at: Pos2) -> Pos2 {
        self.to_screen.inverse() * at
    }

    fn letter_at(&self, at: Pos2) -> usize {
        self.galley.cursor_from_pos(self.local(at) - self.at).index.0
    }

    fn end(&self, letter: usize) -> End {
        End { text: self.galley.text().to_owned(), at: self.at, letter }
    }

    /// The row under this place, which can be a little beside the letters.
    fn has(&self, at: Pos2) -> bool {
        let at = self.local(at);
        self.clip.contains(at)
            && self.galley.rows.iter().any(|row| {
                let place = row.rect().translate(self.at.to_vec2());
                !row.row.glyphs.is_empty() && place.expand2(egui::vec2(2.0, 0.0)).contains(at)
            })
    }
}

/// A place between letters, with the height of its row, in the order in which a page is read.
#[derive(Clone, Copy, Debug)]
struct Caret {
    top: f32,
    bottom: f32,
    x: f32,
}

impl Caret {
    fn point(at: Pos2) -> Self {
        Caret { top: at.y, bottom: at.y, x: at.x }
    }

    fn middle(&self) -> f32 {
        (self.top + self.bottom) / 2.0
    }
}

/// Two places are on one line when the middle of one is within the other, and then the left one comes first.
fn order(a: Caret, b: Caret) -> Ordering {
    let within = |inner: Caret, outer: Caret| (outer.top..=outer.bottom).contains(&inner.middle());
    if within(a, b) || within(b, a) { a.x.total_cmp(&b.x) } else { a.middle().total_cmp(&b.middle()) }
}

/// All texts of the picture that can be read, in the order they were painted, and what covers parts of the screen.
fn texts(shapes: &[ClippedShape], floating: &[Rect]) -> (Vec<Words>, Vec<(usize, Rect)>) {
    let floats = |place: Rect| floating.iter().any(|float| float.expand(1.0).contains_rect(place));
    let (mut words, mut covers) = (Vec::new(), Vec::new());
    for (index, ClippedShape { clip_rect, shape, transform_after_tessellation: to_screen }) in shapes.iter().enumerate()
    {
        match shape {
            Shape::Text(text) => {
                let readable = text.angle == 0.0 && text.opacity_factor > 0.5 && !text.galley.is_empty();
                let (galley, clip, to_screen) = (text.galley.clone(), *clip_rect, *to_screen);
                let words_here = Words { index, at: text.pos, galley, clip, to_screen };
                if readable && words_here.rect().is_positive() && !floats(words_here.rect()) {
                    words.push(words_here);
                }
            }
            Shape::Rect(rect) => {
                let size = to_screen.mul_rect(rect.rect.intersect(*clip_rect));
                if rect.fill.a() >= OPAQUE && size.width() >= COVERS && size.height() >= COVERS && !floats(size) {
                    covers.push((index, size));
                }
            }
            // Glass and other panes of a few layers. Light on an edge hides nothing.
            Shape::Vec(parts) => {
                let size = to_screen.mul_rect(opaque(parts).intersect(*clip_rect));
                if size.width() >= COVERS && size.height() >= COVERS && !floats(size) {
                    covers.push((index, size));
                }
            }
            Shape::Mesh(mesh) => {
                let size = to_screen.mul_rect(mesh.calc_bounds().intersect(*clip_rect));
                if size.width() >= COVERS && size.height() >= COVERS {
                    covers.push((index, size));
                }
            }
            _ => {}
        }
    }
    (words, covers)
}

/// The texts of a finished picture that a person can see.
pub fn readable(shapes: &[ClippedShape]) -> Vec<Words> {
    let (mut all, covers) = texts(shapes, &[]);
    all.retain(|words| !hidden(words, words.rect().center(), &covers));
    all
}

/// The place of all grounds in it that hide what is below them.
fn opaque(parts: &[Shape]) -> Rect {
    let places = parts.iter().map(|part| match part {
        Shape::Rect(rect) if rect.blur_width == 0.0 && rect.fill.a() >= OPAQUE => rect.rect,
        Shape::Vec(parts) => opaque(parts),
        _ => Rect::NOTHING,
    });
    places.fold(Rect::NOTHING, Rect::union)
}

/// Something painted later hides this place of these words.
fn hidden(words: &Words, at: Pos2, covers: &[(usize, Rect)]) -> bool {
    covers.iter().any(|(index, place)| *index > words.index && place.contains(at))
}

/// The words at this place that are on top.
fn words_at<'a>(all: &'a [Words], at: Pos2, covers: &[(usize, Rect)]) -> Option<&'a Words> {
    all.iter().rev().find(|words| words.has(at)).filter(|words| !hidden(words, at, covers))
}

/// The same words as before, nearest to where they were.
fn find<'a>(all: &'a [Words], end: &End) -> Option<&'a Words> {
    all.iter()
        .filter(|words| words.galley.text() == end.text)
        .min_by(|a, b| a.at.distance_sq(end.at).total_cmp(&b.at.distance_sq(end.at)))
}

/// What is marked of each text, from one place to the other in reading order.
struct Marked {
    /// The index of the text, and its letters from and to.
    parts: Vec<(usize, usize, usize)>,
    text: String,
    /// The end of the marked words in reading order, which the mouse is at.
    last: Option<End>,
}

fn mark(all: &[Words], covers: &[(usize, Rect)], from: &End, to: Caret, to_words: Option<&Words>) -> Marked {
    let Some(start) = find(all, from) else { return Marked { parts: vec![], text: String::new(), last: None } };
    let start_caret = start.caret(from.letter);
    let forward = order(start_caret, to) != Ordering::Greater;
    let (low, high) = if forward { (start_caret, to) } else { (to, start_caret) };
    // The column where the selection is: at least the words at both ends, and the tall panel that the words where it
    // began stand on, like the list of threads or a dialog, when it is not the whole window.
    let start_rect = start.rect();
    let end_x = to_words.map_or(to.x..=to.x, |words| words.rect().x_range().min..=words.rect().x_range().max);
    let (mut left, mut right) = (start_rect.left().min(*end_x.start()), start_rect.right().max(*end_x.end()));
    let start_point = Pos2::new(start_caret.x, start_caret.middle());
    let window = all.iter().fold(Rect::NOTHING, |window, words| window.union(words.to_screen.mul_rect(words.clip)));
    let panel = covers
        .iter()
        .filter(|(index, place)| {
            *index < start.index && place.contains(start_point) && place.height() >= window.height() * 0.3
        })
        .map(|(_, place)| *place)
        .min_by(|a, b| a.area().total_cmp(&b.area()));
    if let Some(panel) = panel.filter(|panel| panel.width() < window.width() * 0.8) {
        (left, right) = (left.min(panel.left()), right.max(panel.right()));
    }
    let mut parts: Vec<(usize, usize, usize, Caret)> = Vec::new();
    for (place, words) in all.iter().enumerate() {
        let rect = words.rect();
        if rect.right() < left || rect.left() > right {
            continue;
        }
        let is_start = std::ptr::eq(words, start);
        // Words under a dialog or menu that the selection is not in.
        if !is_start && hidden(words, rect.center(), covers) && !hidden(start, start_point, covers) {
            continue;
        }
        let mut letter = 0;
        let mut range: Option<(usize, usize, Caret)> = None;
        for row in &words.galley.rows {
            let visible = row.rect().translate(words.at.to_vec2()).intersects(words.clip);
            let row_place = words.screen(row.rect());
            let line = |x: f32| Caret { top: row_place.top(), bottom: row_place.bottom(), x };
            for (column, glyph) in row.row.glyphs.iter().enumerate() {
                let x = words.screen(glyph.logical_rect().translate(row.pos.to_vec2())).center().x;
                let middle = line(x);
                let inside = order(low, middle) != Ordering::Greater && order(middle, high) == Ordering::Less;
                if inside && visible {
                    let here = letter + column;
                    let caret = line(middle.x);
                    range = Some(range.map_or((here, here + 1, caret), |(a, _, c)| (a, here + 1, c)));
                }
            }
            letter += row.row.glyphs.len();
            if row.ends_with_newline {
                let after = line(row_place.right() + 1.0);
                if visible && order(low, after) != Ordering::Greater && order(after, high) == Ordering::Less {
                    range = Some(range.map_or((letter, letter + 1, after), |(a, _, c)| (a, letter + 1, c)));
                }
                letter += 1;
            }
        }
        if let Some((a, b, caret)) = range {
            parts.push((place, a, b, caret));
        }
    }
    parts.sort_by(|a, b| order(a.3, b.3));
    let mut text = String::new();
    let mut before: Option<Rect> = None;
    for &(place, a, b, _) in &parts {
        let words = &all[place];
        let piece = piece(&words.galley, a, b);
        // Icons are letters of a font too, but no words.
        if piece.chars().all(|letter| letter.is_whitespace() || ('\u{e000}'..='\u{f8ff}').contains(&letter)) {
            continue;
        }
        let rect = words.rect();
        if let Some(before) = before {
            if before.bottom() <= rect.top() + 1.0 {
                text.push('\n');
            } else if !text.ends_with(char::is_whitespace) && !piece.starts_with(char::is_whitespace) {
                text.push(' ');
            }
        }
        text.push_str(piece.trim_end_matches('\n'));
        before = Some(
            before.map_or(rect, |before: Rect| if rect.top() >= before.bottom() { rect } else { before.union(rect) }),
        );
    }
    let last = if forward { parts.last() } else { parts.first() };
    let last = last.map(|&(place, a, b, _)| all[place].end(if forward { b } else { a }));
    Marked { parts: parts.into_iter().map(|(place, a, b, _)| (all[place].index, a, b)).collect(), text, last }
}

/// These letters of a text as they are seen. A text that is cut off with dots gives all its words when all are marked.
fn piece(galley: &Galley, from: usize, to: usize) -> String {
    let count: usize = galley.rows.iter().map(|row| row.char_count_including_newline().0).sum();
    if from == 0 && to >= count.saturating_sub(1) {
        return galley.text().to_owned();
    }
    let mut letters = String::new();
    let mut letter = 0;
    for row in &galley.rows {
        for glyph in &row.row.glyphs {
            if (from..to).contains(&letter) {
                letters.push(glyph.chr);
            }
            letter += 1;
        }
        if row.ends_with_newline {
            if (from..to).contains(&letter) {
                letters.push('\n');
            }
            letter += 1;
        }
    }
    letters
}

/// The word or line around this letter.
fn around(galley: &Galley, letter: usize, line: bool) -> (usize, usize) {
    let letters: Vec<char> = galley
        .rows
        .iter()
        .flat_map(|row| row.row.glyphs.iter().map(|glyph| glyph.chr).chain(row.ends_with_newline.then_some('\n')))
        .collect();
    let letter = letter.min(letters.len().saturating_sub(1));
    let same: Box<dyn Fn(char) -> bool> = if line {
        Box::new(|c| c != '\n')
    } else {
        let kind = |c: char| {
            if c.is_alphanumeric() || c == '_' {
                0
            } else if c.is_whitespace() {
                1
            } else {
                2
            }
        };
        let first = letters.get(letter).copied().unwrap_or(' ');
        Box::new(move |c| kind(c) == kind(first) && (kind(first) != 2 || c == first))
    };
    let mut from = letter;
    while from > 0 && same(letters[from - 1]) {
        from -= 1;
    }
    let mut to = letter;
    while to < letters.len() && same(letters[to]) {
        to += 1;
    }
    (from, to.max(from))
}

impl Plugin for Select {
    fn debug_name(&self) -> &'static str {
        "Select"
    }

    fn output_hook(&mut self, ctx: &Context, output: &mut FullOutput) {
        let window = self.0.entry(ctx.viewport_id()).or_default();
        let (pressed, down, released, pointer, shift, escape, copy, time) = ctx.input(|input| {
            let pointer = &input.pointer;
            let copy = input.events.iter().any(|event| matches!(event, Event::Copy));
            (
                pointer.primary_pressed(),
                pointer.primary_down(),
                pointer.primary_released(),
                pointer.interact_pos().or(pointer.latest_pos()),
                input.modifiers.shift,
                input.key_pressed(egui::Key::Escape),
                copy,
                input.time,
            )
        });
        let busy = || ctx.dragged_id().is_some() || ctx.plugin::<LabelSelectionState>().lock().has_selection();
        if window.ends.is_none() && window.pressed.is_none() && !pressed && !released {
            hover_cursor(ctx, output, pointer);
            return;
        }
        let (all, covers) = texts(&output.shapes, &crate::copied::floating(ctx));
        if escape {
            *window = Window::default();
        }
        if pressed && let Some(at) = pointer {
            let here = words_at(&all, at, &covers);
            if shift && window.ends.is_some() && here.is_some() {
                window.dragging = true;
            } else {
                *window = Window::default();
                window.pressed = here.map(|words| (at, words.end(words.letter_at(at))));
            }
        }
        if down
            && let Some((from, end)) = &window.pressed
            && pointer.is_some_and(|at| at.distance(*from) > DRAGS)
        {
            if busy() {
                window.pressed = None;
            } else {
                window.ends = Some((end.clone(), None));
                window.dragging = true;
                window.pressed = None;
                ctx.plugin::<LabelSelectionState>().lock().clear_selection();
            }
        }
        // A double click marks a word, a triple click its line, where clicking does nothing else.
        let (doubled, tripled) = ctx.input(|input| {
            let main = egui::PointerButton::Primary;
            (input.pointer.button_double_clicked(main), input.pointer.button_triple_clicked(main))
        });
        if (doubled || tripled)
            && let Some(at) = pointer
            && !over_something_clickable(ctx)
            && !busy()
            && let Some(words) = words_at(&all, at, &covers)
        {
            let (from, to) = around(&words.galley, words.letter_at(at), tripled);
            window.ends = Some((words.end(from), Some(words.end(to))));
            window.dragging = false;
        }
        let Some((from, to)) = window.ends.clone() else {
            window.text.clear();
            return;
        };
        let (to_caret, to_words, follows) = match (&to, pointer) {
            (_, Some(at)) if window.dragging => match words_at(&all, at, &covers) {
                Some(words) => (words.caret(words.letter_at(at)), Some(words), true),
                None => (Caret::point(at), None, true),
            },
            (Some(end), _) => match find(&all, end) {
                Some(words) => (words.caret(end.letter), Some(words), false),
                None => {
                    window.ends = None;
                    window.text.clear();
                    return;
                }
            },
            _ => return,
        };
        let marked = mark(&all, &covers, &from, to_caret, to_words);
        if marked.parts.is_empty() && find(&all, &from).is_none() {
            // The words where it began are gone, scrolled away or closed.
            if !window.dragging {
                *window = Window::default();
            }
            return;
        }
        let visuals = ctx.global_style().visuals.clone();
        for (index, a, b) in &marked.parts {
            if let Shape::Text(text) = &mut output.shapes[*index].shape {
                let range = CCursorRange::two(CCursor::new(*a), CCursor::new(*b));
                paint_text_selection(&mut text.galley, &visuals, &range, None);
            }
        }
        window.text = marked.text;
        if follows {
            output.platform_output.cursor_icon = CursorIcon::Text;
            if let Some(last) = marked.last.clone() {
                window.ends = Some((from.clone(), Some(last)));
            }
            ctx.request_repaint();
        }
        let let_go = window.dragging && (released || !down);
        let words = crate::copied::without_signs(&window.text);
        if (let_go || doubled || tripled) && !words.trim().is_empty() {
            output.platform_output.commands.push(OutputCommand::CopyText(words.clone()));
            if let Some(at) = pointer {
                crate::copied::shown(ctx, at, time);
            }
        } else if copy && !words.trim().is_empty() {
            output.platform_output.commands.push(OutputCommand::CopyText(words));
        }
        if let_go {
            window.dragging = false;
            if marked.last.is_none() {
                window.ends = None;
            }
        }
        // Keep the end where the words are, so the selection moves with them.
        if let Some((start, _)) = &mut window.ends
            && let Some(words) = find(&all, start)
        {
            start.at = words.at;
        }
    }
}

/// The mouse is on something that a click does something with, like a button or a row.
fn over_something_clickable(ctx: &Context) -> bool {
    let hovered = ctx.interaction_snapshot(|snapshot| snapshot.hovered.clone());
    hovered.iter().any(|id| ctx.read_response(*id).is_some_and(|response| response.sense.senses_click()))
}

/// The mouse is a text cursor over words that it can mark, as in a browser.
fn hover_cursor(ctx: &Context, output: &mut FullOutput, pointer: Option<Pos2>) {
    let Some(at) = pointer else { return };
    if output.platform_output.cursor_icon != CursorIcon::Default || ctx.dragged_id().is_some() {
        return;
    }
    let (all, covers) = texts(&output.shapes, &crate::copied::floating(ctx));
    if words_at(&all, at, &covers).is_some() && !over_something_clickable(ctx) {
        output.platform_output.cursor_icon = CursorIcon::Text;
    }
}

#[cfg(test)]
mod tests {
    use crate::theme::{self, sm};
    use eframe::egui::{
        self, Context, Event, Id, Modifiers, OutputCommand, PointerButton, Pos2, RawInput, Rect, Sense, pos2, vec2,
    };

    /// A small page: painted words in two columns, a row that is clicked, a field and a dialog that can be opened.
    struct Page {
        ctx: Context,
        time: f64,
        copied: Vec<String>,
        clicks: usize,
        field: String,
        dialog: bool,
        shapes: Vec<egui::epaint::ClippedShape>,
        document: crate::markdown::Document,
    }

    const LEFT: [&str; 3] = ["Recently done", "Fix the sidebar", "Write the notes"];
    const RIGHT: [&str; 3] = ["The first line of words", "a second line that goes on", "and the last one here"];

    impl Page {
        fn new() -> Self {
            let ctx = Context::default();
            theme::install(&ctx);
            let document = crate::markdown::Document::default();
            let mut page = Page {
                ctx,
                time: 1.0,
                copied: vec![],
                clicks: 0,
                field: "words in a field".into(),
                dialog: false,
                shapes: vec![],
                document,
            };
            page.draw(0.1, vec![]);
            page.draw(0.1, vec![]);
            page
        }

        fn draw(&mut self, after: f64, events: Vec<Event>) {
            self.time += after;
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)));
            let input = RawInput { screen_rect, time: Some(self.time), events, ..RawInput::default() };
            let Page { ctx, clicks, field, dialog, document, .. } = self;
            let mut output = ctx.run_ui(input, |ui| {
                crate::copied::begin(ui.ctx());
                let painter = ui.painter().clone();
                for (row, words) in LEFT.iter().enumerate() {
                    let y = 20.0 + row as f32 * 30.0;
                    let place = Rect::from_min_size(pos2(10.0, y - 4.0), vec2(180.0, 26.0));
                    if row == 1 && ui.interact(place, Id::unique("row"), Sense::click()).clicked() {
                        *clicks += 1;
                    }
                    sm(theme::muted()).at(&painter, pos2(16.0, y), words);
                }
                for (row, words) in RIGHT.iter().enumerate() {
                    sm(theme::text()).at(&painter, pos2(250.0, 20.0 + row as f32 * 24.0), words);
                }
                document.update(&painter, "Words of a reply that egui selects itself.", 400.0);
                document.show(ui, pos2(250.0, 120.0), Id::unique("reply"));
                ui.put(Rect::from_min_size(pos2(250.0, 300.0), vec2(300.0, 30.0)), egui::TextEdit::singleline(field));
                if *dialog {
                    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("d")));
                    painter.rect_filled(Rect::from_min_size(pos2(200.0, 0.0), vec2(500.0, 200.0)), 0.0, theme::popup());
                    sm(theme::text()).at(&painter, pos2(220.0, 150.0), "Words in a dialog");
                }
                crate::copied::show(ui);
            });
            output.textures_delta.clear();
            self.copied.extend(output.platform_output.commands.iter().filter_map(|command| match command {
                OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            }));
            self.shapes = output.shapes;
        }

        fn place(&self, words: &str) -> Pos2 {
            self.shapes
                .iter()
                .find_map(|it| match &it.shape {
                    egui::Shape::Text(text) => {
                        let start = text.galley.text().find(words)?;
                        let letter = text.galley.text()[..start].chars().count() + words.chars().count() / 2;
                        let cursor = egui::text::CCursor::new(letter);
                        Some(text.pos + text.galley.pos_from_cursor(cursor).center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{words} is not there"))
        }

        fn button(&mut self, pos: Pos2, pressed: bool, modifiers: Modifiers) {
            let press = Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers };
            self.draw(0.05, vec![Event::PointerMoved(pos), press]);
        }

        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.draw(0.05, vec![Event::PointerMoved(from)]);
            self.button(from, true, Modifiers::NONE);
            for step in 1..=8 {
                self.draw(0.03, vec![Event::PointerMoved(from.lerp(to, step as f32 / 8.0))]);
            }
            self.button(to, false, Modifiers::NONE);
            self.draw(0.05, vec![]);
        }

        fn click(&mut self, at: Pos2) {
            self.draw(0.05, vec![Event::PointerMoved(at)]);
            self.button(at, true, Modifiers::NONE);
            self.button(at, false, Modifiers::NONE);
        }

        /// The texts that show a selection behind some of their letters.
        fn marked(&self) -> Vec<String> {
            let color = self.ctx.global_style().visuals.selection.bg_fill;
            self.shapes
                .iter()
                .filter_map(|it| match &it.shape {
                    egui::Shape::Text(text)
                        if text
                            .galley
                            .rows
                            .iter()
                            .any(|row| row.row.visuals.mesh.vertices.iter().any(|vertex| vertex.color == color)) =>
                    {
                        Some(text.galley.text().to_owned())
                    }
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn dragging_over_painted_words_marks_and_copies_them_line_by_line() {
        let mut page = Page::new();
        let (from, to) = (page.place("first line"), page.place("last one"));
        page.drag(from, to);
        assert_eq!(page.copied, [" line of words\na second line that goes on\nand the last"]);
        assert_eq!(page.marked(), RIGHT);
        assert!(page.shapes.iter().any(|it| matches!(&it.shape, egui::Shape::Text(t) if t.galley.text() == "Copied")));
        // Backwards gives the same, and the selection stays while nothing is pressed.
        page.drag(to, from);
        assert_eq!(page.copied[1], page.copied[0]);
        page.draw(0.5, vec![]);
        assert_eq!(page.marked(), RIGHT);
        // Ctrl+C copies it again, and Escape or a click takes it away.
        page.draw(0.05, vec![Event::Copy]);
        assert_eq!(page.copied.len(), 3);
        page.draw(
            0.05,
            vec![Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(page.marked().is_empty());
    }

    #[test]
    fn a_selection_stays_in_its_column() {
        let mut page = Page::new();
        let (from, to) = (page.place("The first"), page.place("second line"));
        page.drag(from, to);
        assert_eq!(page.marked(), &RIGHT[..2]);
        assert_eq!(page.copied, ["first line of words\na secon"]);
        // From the left column into the right one takes what is between.
        page.click(pos2(600.0, 500.0));
        page.drag(page.place("Recently"), page.place("Write the"));
        assert_eq!(page.copied[1], "ntly done\nFix the sidebar\nWrit");
    }

    #[test]
    fn a_click_on_a_row_still_clicks_and_a_drag_on_it_selects_instead() {
        let mut page = Page::new();
        let row = page.place("the sidebar");
        page.click(row);
        assert_eq!(page.clicks, 1);
        assert!(page.copied.is_empty() && page.marked().is_empty());
        page.drag(row, page.place("Write"));
        assert_eq!(page.clicks, 1);
        assert_eq!(page.copied, ["idebar\nWr"]);
        // A double click on the row is for the row, but on words that do nothing it marks a word.
        page.click(row);
        page.click(row);
        assert_eq!(page.copied.len(), 1);
        let words = page.place("notes");
        page.draw(1.0, vec![]);
        page.click(words);
        page.click(words);
        assert_eq!(page.copied[1], "notes");
        assert_eq!(page.marked(), ["Write the notes"]);
    }

    #[test]
    fn egui_keeps_its_own_selection_and_fields() {
        let mut page = Page::new();
        page.drag(page.place("Words of"), page.place("selects"));
        assert_eq!(page.copied, ["s of a reply that egui sel"]);
        // Marking words in a field copies nothing, as before.
        page.drag(pos2(260.0, 315.0), pos2(400.0, 315.0));
        assert_eq!(page.copied.len(), 1);
        // A drag from painted words goes on over the reply.
        page.click(pos2(600.0, 500.0));
        page.drag(page.place("last one"), page.place("reply that"));
        assert_eq!(page.copied[1], " one here\nWords of a reply");
    }

    #[test]
    fn words_under_a_dialog_are_not_marked_and_those_in_it_are() {
        let mut page = Page::new();
        page.dialog = true;
        page.draw(0.05, vec![]);
        page.drag(page.place("in a dialog"), page.place("Words in"));
        assert_eq!(page.copied, ["s in a "]);
        page.click(pos2(600.0, 500.0));
        page.drag(page.place("Words in a dialog") + vec2(-40.0, 0.0), page.place("dialog"));
        assert_eq!(page.copied.len(), 2);
        assert!(!page.copied[1].contains("first"), "{:?}", page.copied);
    }
}

#[cfg(test)]
mod window_tests {
    use crate::theme;
    use eframe::egui::{self, Event, Modifiers, OutputCommand, PointerButton, Pos2, RawInput, Rect, vec2};

    struct Window {
        app: crate::app::App,
        time: f64,
        copied: Vec<String>,
        shapes: Vec<egui::epaint::ClippedShape>,
    }

    impl Window {
        fn new() -> Self {
            let (app, wire) = crate::app::fake::window();
            std::mem::forget(wire);
            let mut window = Window { app, time: 1.0, copied: vec![], shapes: vec![] };
            (0..6).for_each(|_| window.draw(0.1, vec![]));
            window
        }

        fn draw(&mut self, after: f64, events: Vec<Event>) {
            self.time += after;
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0)));
            let input = RawInput { screen_rect, time: Some(self.time), events, ..RawInput::default() };
            let ctx = self.app.ctx.clone();
            let app = &mut self.app;
            let mut output = ctx.run_ui(input, |ui| {
                theme::install(ui.ctx());
                app.window(ui);
            });
            output.textures_delta.clear();
            self.copied.extend(output.platform_output.commands.iter().filter_map(|c| match c {
                OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            }));
            self.shapes = output.shapes;
        }

        fn texts(&self) -> Vec<(String, Rect)> {
            self.shapes
                .iter()
                .filter_map(|it| match &it.shape {
                    egui::Shape::Text(t) if !t.galley.is_empty() => {
                        Some((t.galley.text().to_owned(), t.galley.rect.translate(t.pos.to_vec2())))
                    }
                    _ => None,
                })
                .collect()
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            let press =
                Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.draw(0.05, vec![Event::PointerMoved(pos), press]);
        }

        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.draw(0.05, vec![Event::PointerMoved(from)]);
            self.button(from, true);
            for step in 1..=8 {
                self.draw(0.03, vec![Event::PointerMoved(from.lerp(to, step as f32 / 8.0))]);
            }
            self.button(to, false);
            self.draw(0.05, vec![]);
        }

        fn place(&self, words: &str) -> Pos2 {
            self.shapes
                .iter()
                .find_map(|it| match &it.shape {
                    egui::Shape::Text(text) => {
                        let start = text.galley.text().find(words)?;
                        let letter = text.galley.text()[..start].chars().count() + words.chars().count() / 2;
                        let cursor = egui::text::CCursor::new(letter);
                        Some(text.pos + text.galley.pos_from_cursor(cursor).center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{words} is not there"))
        }

        fn click(&mut self, at: Pos2) {
            self.draw(0.05, vec![Event::PointerMoved(at)]);
            self.button(at, true);
            self.button(at, false);
            (0..4).for_each(|_| self.draw(0.1, vec![]));
        }
    }

    #[test]
    fn in_the_window_the_list_of_threads_is_selected_and_its_buttons_still_work() {
        let mut window = Window::new();
        window.drag(window.place("No agents"), window.place("message to"));
        assert!(window.copied[0].contains("yet\nWrite a"), "{:?}", window.copied);
        let texts = |window: &Window| window.texts().into_iter().map(|(text, _)| text).collect::<Vec<_>>();
        assert!(!texts(&window).iter().any(|text| text == "What should we build in p?"));
        window.click(egui::pos2(crate::rail::RAIL + 298.0, 27.0));
        assert!(texts(&window).iter().any(|text| text == "What should we build in p?"));
        window.click(egui::pos2(40.0, 772.0));
        assert!(texts(&window).iter().any(|text| text == "Providers"));
        assert_eq!(window.copied.len(), 1, "clicks copy nothing");
    }
}
