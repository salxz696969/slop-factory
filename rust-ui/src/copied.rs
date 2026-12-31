//! Copying selected text and link addresses.
//! The card at a link shows the whole address, because the words of a link can say anything.

use crate::theme::{self, icons, sm, xs};
use eframe::egui::{
    self, Color32, Context, FullOutput, Id, LayerId, Order, OutputCommand, Plugin, Pos2, Rect, Sense, Ui, ViewportId,
    pos2, vec2,
};
use std::collections::HashMap;

pub const CARD: &str = "link card";
pub const NOTE: &str = "copied";
/// So long the mouse has to stay on a link, in seconds. Passing over it is much faster.
const RESTS: f64 = 0.25;
/// How far a resting hand moves.
const SHAKES: f32 = 4.0;
/// The card stays so long after the mouse left, which is enough for a way around a corner.
const STAYS: f64 = 0.25;
/// How long "Copied" stands beside a selection.
const SHOWN: f64 = 1.0;
const WIDEST: f32 = 420.0;
const MOST_ROWS: usize = 12;

/// A link under the mouse: which one, and the part of it in the row where the mouse is.
#[derive(Clone, Debug, PartialEq)]
struct Over {
    link: (Id, usize),
    address: String,
    /// The one of its sign and words.
    color: Color32,
    row: Rect,
}

/// The mouse on one link, from its coming to its going.
struct Visit {
    over: Over,
    /// Where the hand rests, and since when.
    rests: (Pos2, f64),
    /// The mouse came here by itself, and not the page to the mouse.
    came: bool,
    /// A button was pressed meanwhile: that was a click or a selection.
    pressed: bool,
}

struct Card {
    over: Over,
    copied: bool,
    place: Rect,
    /// When the mouse was on the link or on the card last.
    near: f64,
}

#[derive(Default)]
struct Window {
    /// What the texts of this picture found under the mouse.
    now: Option<Over>,
    visit: Option<Visit>,
    card: Option<Card>,
    /// Where the button went down last, and the letter there.
    pressed: (Pos2, Option<(Id, usize)>),
    /// The same where it was let go, with the time and whether that was a double click.
    released: Option<(Pos2, f64)>,
    released_on: Option<(Id, usize)>,
    doubled: bool,
    /// A selection was copied there and then.
    selected: Option<(Pos2, f64)>,
    passage: Option<Passage>,
    /// Where "Copied" stands, which is no part of the page.
    note: Option<Rect>,
}

#[derive(Default)]
pub struct Copied(HashMap<ViewportId, Window>);

impl Plugin for Copied {
    fn debug_name(&self) -> &'static str {
        "Copied"
    }

    fn output_hook(&mut self, ctx: &Context, output: &mut FullOutput) {
        let window = self.0.entry(ctx.viewport_id()).or_default();
        let commands = &mut output.platform_output.commands;
        // Fields say this too. What is marked there is mostly marked to be replaced by what was copied before.
        let of_text = ctx.plugin::<egui::text_selection::LabelSelectionState>().lock().has_selection();
        let time = ctx.input(|input| input.time);
        let Some((at, _)) = window.released.filter(|(_, when)| of_text && time - when < 0.5) else { return };
        let text = commands.iter().rev().find_map(|command| match command {
            OutputCommand::TextSelectionSettled(text) if !text.trim().is_empty() => Some(text.clone()),
            _ => None,
        });
        // egui says the whole paragraph when nothing in it is marked, as after a plain click.
        let marked = match (window.pressed.1, window.released_on) {
            (Some(from), Some(to)) => from != to,
            _ => window.pressed.0.distance(at) > 6.0,
        };
        if let Some(text) = text.filter(|_| marked || window.doubled) {
            commands.push(OutputCommand::CopyText(without_signs(&text)));
            window.selected = Some((at, time));
            if let Some((from, to)) = window.pressed.1.zip(window.released_on) {
                window.passage = Some(Passage { at, from, to, text: without_signs(&text) });
            }
            ctx.request_repaint();
        }
    }
}

pub struct Passage {
    pub at: Pos2,
    pub from: (Id, usize),
    pub to: (Id, usize),
    pub text: String,
}

pub fn passage(ctx: &Context, rect: Rect) -> Option<Passage> {
    of(ctx, |window| window.passage.take_if(|p| rect.contains(p.at)))
}

pub fn install(ctx: &Context) {
    if ctx.with_plugin(|_: &mut Copied| ()).is_none() {
        ctx.add_plugin(Copied::default());
    }
}

fn of<R>(ctx: &Context, look: impl FnOnce(&mut Window) -> R) -> R {
    install(ctx);
    let window = ctx.viewport_id();
    ctx.with_plugin(|all: &mut Copied| look(all.0.entry(window).or_default())).expect("it was just added")
}

/// The text without the pictures of its links, which are letters of a font of icons between two hard spaces.
pub fn without_signs(text: &str) -> String {
    let is_icon = |letter: char| ('\u{e000}'..='\u{f8ff}').contains(&letter);
    let mut words = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter == '\u{a0}' && letters.peek().is_some_and(|next| is_icon(*next)) {
            letters.next();
            letters.next_if_eq(&'\u{a0}');
        } else if !is_icon(letter) {
            words.push(letter);
        }
    }
    words
}

/// The card at a link and "Copied", which float over the page and are not a part of it.
pub fn floating(ctx: &Context) -> Vec<Rect> {
    of(ctx, |window| window.card.as_ref().map(|card| card.place).into_iter().chain(window.note).collect())
}

/// Shows "Copied" beside words that were marked elsewhere, as `select.rs` does.
pub fn shown(ctx: &Context, at: Pos2, time: f64) {
    of(ctx, |window| window.selected = Some((at, time)));
    ctx.request_repaint();
}

/// Says at which letter of a text the mouse is, when a button goes down or up there.
pub fn on_letter(ui: &Ui, text: Id, letter: usize) {
    let (pressed, released) = ui.input(|input| (input.pointer.any_pressed(), input.pointer.any_released()));
    if pressed || released {
        of(ui.ctx(), |window| {
            if pressed {
                window.pressed.1 = Some((text, letter));
            }
            if released {
                window.released_on = Some((text, letter));
            }
        });
    }
}

/// Said before the texts of a picture are drawn.
pub fn begin(ctx: &Context) {
    let (pressed, released, doubled, at) = ctx.input(|input| {
        let (pointer, main) = (&input.pointer, egui::PointerButton::Primary);
        let doubled = pointer.button_double_clicked(main) || pointer.button_triple_clicked(main);
        (pointer.any_pressed(), pointer.any_released(), doubled, pointer.interact_pos())
    });
    // egui says that a selection is done only when it began without another one, so the old one goes first.
    if ctx.input(|input| input.pointer.primary_pressed() && !input.modifiers.shift) {
        ctx.plugin::<egui::text_selection::LabelSelectionState>().lock().clear_selection();
    }
    if !pressed && !released {
        return;
    }
    of(ctx, |window| {
        if pressed {
            window.passage = None;
            window.pressed = (at.unwrap_or_default(), None);
        }
        if released {
            (window.released_on, window.doubled) = (None, doubled);
            window.released = at.map(|at| (at, ctx.input(|input| input.time)));
        }
    });
}

/// Says that the mouse is on this link. Called while the text of it is drawn.
pub fn over_link(ui: &Ui, link: (Id, usize), address: &str, color: Color32, row: Rect) {
    let over = Over { link, address: address.to_owned(), color, row: row.intersect(ui.clip_rect()) };
    of(ui.ctx(), |window| window.now = Some(over));
}

/// What of a link is copied: a path, a mail address, or the address as it is.
fn what(address: &str) -> String {
    if let Some(mail) = address.strip_prefix("mailto:") {
        return mail.to_owned();
    }
    let web = address.contains("://");
    crate::links::file_of(address).filter(|_| !web).map_or_else(|| address.to_owned(), |(path, _)| path)
}

/// Copies what the mouse rests on and draws the card and the note. Called once for each picture, after all texts.
pub fn show(ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let glides = crate::lens::glides(&ctx);
    let (time, pointer, moved, scrolls, pressed, down, released) = ctx.input(|input| {
        let moved = !glides && input.events.iter().any(|event| matches!(event, egui::Event::PointerMoved(_)));
        let scrolls = glides || input.smooth_scroll_delta() != egui::Vec2::ZERO || input.zoom_delta() != 1.0;
        let pointer = &input.pointer;
        (
            input.time,
            pointer.latest_pos(),
            moved,
            scrolls,
            pointer.any_pressed(),
            pointer.any_down(),
            pointer.any_released(),
        )
    });
    let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    of(&ctx, |window| {
        let now = window.now.take().zip(pointer);
        if escape || scrolls {
            window.card = None;
        }
        window.visit = match (window.visit.take(), now) {
            (_, None) => None,
            (Some(mut visit), Some((over, at))) if visit.over.link == over.link => {
                // The page moved below the mouse, so what is there now was not chosen by the hand.
                let slid = !moved && (visit.over.row.top() - over.row.top()).abs() > 0.5;
                if slid || scrolls {
                    visit.came = false;
                }
                if moved && visit.rests.0.distance(at) > SHAKES {
                    (visit.rests, visit.came) = ((at, time), true);
                }
                visit.pressed |= pressed || down || released;
                visit.over = over;
                Some(visit)
            }
            (_, Some((over, at))) => {
                Some(Visit { over, rests: (at, time), came: moved && !scrolls, pressed: pressed || down || released })
            }
        };
        let is_card =
            |window: &Window, over: &Over| window.card.as_ref().is_some_and(|card| card.over.link == over.link);
        if let Some(visit) = &window.visit
            && visit.came
            && !visit.pressed
            && !is_card(window, &visit.over)
        {
            let left = visit.rests.1 + RESTS - time;
            if left > 0.0 {
                ctx.request_repaint_after_secs(left as f32);
            } else {
                let over = visit.over.clone();
                window.card = Some(Card { over, copied: false, place: Rect::NOTHING, near: time });
            }
        }
        if let Some(card) = &mut window.card {
            // The way from the link into the card counts as both.
            let way = card.over.row.union(card.place).expand(2.0);
            let way = if card.place.is_positive() {
                let sides = card.over.row.x_range().intersection(card.place.x_range());
                Rect::from_x_y_ranges(sides, way.y_range()).expand(4.0)
            } else {
                card.over.row
            };
            let near = window.visit.as_ref().is_some_and(|visit| visit.over.link == card.over.link)
                || pointer.is_some_and(|at| card.place.expand(4.0).contains(at) || way.contains(at));
            if near {
                card.near = time;
            }
            let clicked_beside = pressed && !pointer.is_some_and(|at| card.place.contains(at));
            if time - card.near > STAYS || clicked_beside {
                window.card = None;
            } else if !near {
                ctx.request_repaint_after_secs((card.near + STAYS - time) as f32 + 0.01);
            }
        }
    });
    draw_card(ui);
    draw_note(ui, time);
}

fn draw_card(ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let Some((over, copied)) = of(&ctx, |window| window.card.as_ref().map(|card| (card.over.clone(), card.copied)))
    else {
        return;
    };
    let screen = ctx.content_rect().shrink(8.0);
    let mut ui = above(ui, CARD);
    let ui = &mut ui;
    let painter = ui.painter().clone();
    let copy = xs(theme::text()).weight(500.0).lay(&painter, "Copy", 60.0);
    let done = xs(theme::text()).weight(500.0).lay(&painter, "Copied", 60.0);
    let button_width = copy.size().x.max(done.size().x) + 34.0;
    let mut job = egui::text::LayoutJob::single_section(over.address.clone(), sm(over.color).size(13.0, 18.0).format());
    job.wrap = egui::text::TextWrapping {
        max_width: (WIDEST - 24.0).min(screen.width() - 24.0).max(60.0),
        max_rows: MOST_ROWS,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let text = painter.layout_job(job);
    let size = vec2(text.size().x.max(button_width) + 24.0, text.size().y + 50.0);
    let below = over.row.bottom() + 4.0;
    let top = if below + size.y <= screen.bottom() { below } else { over.row.top() - 4.0 - size.y };
    let left = over.row.left().min(screen.right() - size.x).max(screen.left());
    let place = Rect::from_min_size(pos2(left, top.max(screen.top())).round(), size);
    theme::float(&painter, place, 12.0);
    ui.interact(place, Id::unique(CARD), Sense::click_and_drag());
    painter.galley(place.min + vec2(12.0, 10.0), text, over.color);
    let line = place.bottom() - 34.0;
    let label_width = if copied { done.size().x } else { copy.size().x };
    let mut part = Rect::from_min_size(pos2(place.left() + 8.0, line), vec2(label_width + 34.0, 26.0));
    let response =
        ui.interact(part, Id::unique("copy link"), Sense::CLICK).on_hover_cursor(egui::CursorIcon::PointingHand);
    let clicked = response.clicked();
    let copied = copied || clicked;
    let label = if copied { done } else { copy };
    part.max.x = part.min.x + label.size().x + 34.0;
    theme::fill(
        &painter,
        part,
        7.0,
        crate::motion::near(ui, &response, theme::popup_control(), theme::popup_control_hover()),
    );
    let icon = if copied { icons::CHECK } else { icons::COPY };
    icon.at(&painter, part.min + vec2(8.0, 6.0), 14.0, theme::muted());
    painter.galley(part.min + vec2(26.0, 5.0), label, theme::text());
    crate::keyboard::named(ui, &response, if copied { "Copied" } else { "Copy the address" });
    of(&ctx, |window| {
        if let Some(card) = &mut window.card {
            card.place = place;
            card.copied = copied;
        }
    });
    if clicked {
        ctx.copy_text(what(&over.address));
    }
}

/// "Copied" beside a selection.
fn draw_note(ui: &mut Ui, time: f64) {
    let Some((at, since)) = of(ui.ctx(), |window| window.selected) else { return };
    let left = since + SHOWN - time;
    if left <= 0.0 {
        return of(ui.ctx(), |window| (window.selected, window.note) = (None, None));
    }
    let screen = ui.ctx().content_rect().shrink(4.0);
    let ui = above(ui, NOTE);
    let painter = ui.painter();
    let words = xs(theme::text()).weight(500.0).lay(painter, "Copied", 100.0);
    let size = words.size() + vec2(18.0, 10.0);
    let goal = at + vec2(12.0, 14.0);
    let place = Rect::from_min_size(goal.min(screen.max - size).max(screen.min).round(), size);
    theme::float(painter, place, 8.0);
    painter.galley(place.min + vec2(9.0, 5.0), words, theme::text());
    of(ui.ctx(), |window| window.note = Some(place));
    ui.ctx().request_repaint_after_secs(left as f32);
}

fn above(ui: &mut Ui, name: &str) -> Ui {
    let layer = LayerId::new(Order::Tooltip, Id::unique(name));
    let screen = ui.ctx().content_rect();
    let mut ui = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(screen));
    ui.set_clip_rect(screen);
    ui
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::Document;
    use eframe::egui::{Event, Modifiers, PointerButton, RawInput, Vec2};

    const TEXT: &str = "Some words before [the first link](https://example.com/a/long/path?with=words) and after it.\n\n\
        A [link of many words that goes on in the next line of the text](https://example.com/two) and `src/main.rs:12`.";

    struct Page {
        ctx: Context,
        document: Document,
        source: &'static str,
        down: f32,
        time: f64,
        copied: Vec<String>,
        shapes: Vec<egui::epaint::ClippedShape>,
        field: String,
        cursor: egui::CursorIcon,
    }

    impl Page {
        fn new(zoom: f32) -> Self {
            let ctx = Context::default();
            theme::install(&ctx);
            ctx.set_zoom_factor(zoom);
            let (document, field) = (Document::default(), "words in a field".to_owned());
            let cursor = egui::CursorIcon::Default;
            let mut page = Page {
                ctx,
                document,
                source: TEXT,
                down: 0.0,
                time: 1.0,
                copied: vec![],
                shapes: vec![],
                field,
                cursor,
            };
            page.draw(0.1, vec![]);
            page.draw(0.1, vec![]);
            page
        }

        fn draw(&mut self, after: f64, events: Vec<Event>) {
            self.time += after;
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(600.0)));
            let input = RawInput { screen_rect, time: Some(self.time), events, ..RawInput::default() };
            let Page { ctx, document, source, down, field, .. } = self;
            let mut output = ctx.run_ui(input, |ui| {
                begin(ui.ctx());
                document.update(ui.painter(), source, 300.0);
                document.show(ui, pos2(20.0, 100.0 + *down), Id::unique("text"));
                let place = Rect::from_min_size(pos2(20.0, 500.0), vec2(300.0, 30.0));
                ui.put(place, egui::TextEdit::singleline(field));
                show(ui);
            });
            output.textures_delta.clear();
            self.cursor = output.platform_output.cursor_icon;
            self.copied.extend(output.platform_output.commands.into_iter().filter_map(|command| match command {
                OutputCommand::CopyText(text) => Some(text),
                _ => None,
            }));
            self.shapes = output.shapes;
        }

        fn to(&mut self, after: f64, at: Pos2) {
            self.draw(after, vec![Event::PointerMoved(at)]);
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            let press =
                Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.draw(0.05, vec![Event::PointerMoved(pos), press]);
        }

        fn wait(&mut self, seconds: f64) {
            (0..(seconds / 0.05).round() as usize).for_each(|_| self.draw(0.05, vec![]));
        }

        /// The middle of these words, wherever they stand.
        fn place(&self, words: &str) -> Pos2 {
            let found = self.shapes.iter().find_map(|it| match &it.shape {
                egui::Shape::Text(text) => {
                    let start = text.galley.text().find(words)?;
                    let letter = text.galley.text()[..start].chars().count() + words.chars().count() / 2;
                    let cursor = egui::text::CCursor::new(letter);
                    Some(text.pos + text.galley.pos_from_cursor(cursor).center().to_vec2())
                }
                _ => None,
            });
            found.unwrap_or_else(|| panic!("{words} is not there"))
        }

        fn says(&self, words: &str) -> bool {
            self.shapes.iter().any(|it| matches!(&it.shape, egui::Shape::Text(text) if text.galley.text() == words))
        }
    }

    const FIRST: &str = "https://example.com/a/long/path?with=words";

    #[test]
    fn a_link_card_copies_only_when_clicked_and_updates_its_button() {
        let button = |page: &Page, label| {
            let at = page.place(label);
            page.shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.rect.height() == 26.0 && rect.rect.contains(at) => Some(rect.rect),
                    _ => None,
                })
                .expect("the button is behind its label")
        };
        for zoom in [1.0, 1.5] {
            let mut page = Page::new(zoom);
            let link = page.place("first link");
            page.to(0.05, pos2(link.x, link.y - 60.0));
            page.to(0.05, link);
            page.wait(0.15);
            assert!(page.copied.is_empty() && !page.says(FIRST));
            page.wait(1.15);
            assert!(page.copied.is_empty());
            assert!(page.says(FIRST) && page.says("Copy") && !page.says("Copied"));
            let before = button(&page, "Copy");
            // The way into the card keeps it open.
            let copy = page.place("Copy");
            for step in 1..=10 {
                page.to(0.05, link.lerp(copy, step as f32 / 10.0));
            }
            page.wait(0.5);
            assert!(page.says(FIRST));
            page.button(copy, true);
            page.button(copy, false);
            assert_eq!(page.copied, [FIRST]);
            assert!(page.says("Copied") && !page.says("Copy"));
            let after = button(&page, "Copied");
            assert_eq!(after.min, before.min);
            assert!(after.width() > before.width());
            page.to(0.05, pos2(500.0, 450.0));
            page.wait(0.5);
            assert!(!page.says(FIRST));
            // A new visit starts with the Copy button.
            page.to(0.05, link);
            page.wait(0.7);
            assert_eq!(page.copied, [FIRST]);
            assert!(page.says("Copy") && !page.says("Copied"));
        }
    }

    #[test]
    fn the_card_has_the_color_of_its_link() {
        for (source, words, address, color) in [
            ("see [words](https://a.b/c) x", "words", "https://a.b/c", theme::link_web()),
            ("see [words](src/a.rs) x", "words", "src/a.rs", theme::link_file()),
            ("see `src/a.rs:3` x", "src/a.rs:3", "src/a.rs:3", theme::link_file()),
            ("see ![words](a.png) x", "words", "a.png", theme::link_picture()),
            ("ä see ![words](https://a.b/c.png) x", "words", "https://a.b/c.png", theme::link_picture()),
        ] {
            let mut page = Page::new(1.0);
            page.source = source;
            page.draw(0.05, vec![]);
            page.draw(0.05, vec![]);
            page.to(0.05, page.place(words));
            page.wait(0.7);
            let card = page.shapes.iter().find_map(|it| match &it.shape {
                egui::Shape::Text(text) if text.galley.text() == address => Some(&text.galley.job.sections[0]),
                _ => None,
            });
            assert_eq!(card.map(|section| section.format.color), Some(color), "{source}");
        }
    }

    #[test]
    fn the_mouse_is_a_hand_on_a_link_and_a_text_cursor_beside_it() {
        let mut page = Page::new(1.0);
        for (words, cursor) in [
            ("first link", egui::CursorIcon::PointingHand),
            ("Some words", egui::CursorIcon::Text),
            ("main.rs", egui::CursorIcon::PointingHand),
        ] {
            page.to(0.05, page.place(words));
            page.draw(0.05, vec![]);
            assert_eq!(page.cursor, cursor, "{words}");
        }
    }

    #[test]
    fn passing_over_scrolling_and_clicking_copy_nothing() {
        let mut page = Page::new(1.0);
        let link = page.place("first link");
        for step in 0..20 {
            page.to(0.04, pos2(link.x - 100.0 + step as f32 * 10.0, link.y));
        }
        page.wait(1.0);
        assert!(page.copied.is_empty());
        // The page brings the link to a mouse that does not move.
        page.down = 80.0;
        page.to(0.05, link);
        page.wait(0.3);
        page.down = 0.0;
        page.wait(2.0);
        assert!(page.copied.is_empty() && !page.says(FIRST));
        // A hand that moves again means it.
        page.to(0.05, link + vec2(8.0, 0.0));
        page.wait(0.7);
        assert!(page.copied.is_empty() && page.says(FIRST));
        page.to(0.05, pos2(500.0, 450.0));
        page.wait(0.5);
        page.to(0.05, link);
        page.button(link, true);
        page.button(link, false);
        page.wait(1.0);
        assert!(page.copied.is_empty());
    }

    #[test]
    fn a_link_over_two_lines_is_one_and_a_file_gives_its_path() {
        let mut page = Page::new(1.0);
        let (start, end) = (page.place("link of many"), page.place("line of the text"));
        assert!(end.y > start.y + 10.0);
        page.to(0.05, end);
        page.wait(0.7);
        let copy = page.place("Copy");
        page.to(0.05, copy);
        page.button(copy, true);
        page.button(copy, false);
        assert_eq!(page.copied, ["https://example.com/two"]);
        // Right of the last word is no link.
        page.to(0.05, pos2(500.0, 450.0));
        page.wait(0.5);
        page.to(0.05, pos2(319.0, start.y));
        page.wait(0.7);
        assert_eq!(page.copied.len(), 1);
        page.to(0.05, page.place("main.rs"));
        page.wait(0.7);
        let copy = page.place("Copy");
        page.to(0.05, copy);
        page.button(copy, true);
        page.button(copy, false);
        assert_eq!(page.copied.last().unwrap(), "src/main.rs");
    }

    #[test]
    fn selecting_with_the_mouse_copies_also_from_a_link() {
        let mut page = Page::new(1.0);
        let (from, to) = (page.place("first link"), page.place("after it"));
        page.to(0.05, from);
        page.button(from, true);
        for step in 1..=5 {
            page.to(0.05, from.lerp(to, step as f32 / 5.0));
        }
        assert!(page.copied.is_empty());
        page.button(to, false);
        page.wait(0.2);
        assert_eq!(page.copied.len(), 1);
        assert_eq!(page.copied, [" link and afte"]);
        let whole = "before \u{a0}\u{e0e8}\u{a0}the first";
        assert_eq!(without_signs(whole), "before the first");
        assert!(page.says("Copied"));
        page.wait(1.5);
        assert!(!page.says("Copied") && page.copied.len() == 1);
        // A plain click copies nothing, and neither does marking words in a field.
        page.button(from + vec2(0.0, 45.0), true);
        page.button(from + vec2(0.0, 45.0), false);
        page.wait(0.3);
        page.button(pos2(30.0, 515.0), true);
        page.to(0.05, pos2(100.0, 515.0));
        page.button(pos2(100.0, 515.0), false);
        page.wait(0.5);
        assert_eq!(page.copied.len(), 1);
    }

    #[test]
    fn one_selection_after_another_is_copied() {
        let mut page = Page::new(1.0);
        for round in 1..5 {
            let (from, to) = (page.place("Some words"), page.place("after it"));
            page.to(0.05, from);
            page.button(from, true);
            for step in 1..=5 {
                page.to(0.05, from.lerp(to, step as f32 / 5.0));
            }
            page.button(to, false);
            page.wait(1.0);
            assert_eq!(page.copied.len(), round, "{:?}", page.copied);
        }
    }

    #[test]
    fn a_double_click_copies_its_word() {
        let mut page = Page::new(1.0);
        let word = page.place("words");
        page.to(0.05, word);
        for _ in 0..2 {
            page.button(word, true);
            page.button(word, false);
        }
        page.wait(0.5);
        assert_eq!(page.copied, ["words"]);
    }
}
