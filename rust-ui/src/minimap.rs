//! The small map at the left edge of a conversation: a strip for each message of the person, with
//! its words beside the pointer. A click goes there.

use crate::app::App;
use crate::bar::square;
use crate::motion::COLORS;
use crate::theme::{self, MUTED, TEXT, icons, sm, tint};
use eframe::egui::{self, Rect, Sense, Ui, pos2, vec2};

/// The space between two strips, and the least that keeps them apart.
const STEP: f32 = 8.0;
const LEAST_STEP: f32 = 5.0;
/// Where the strips are beside the column, and how much of the edge takes the pointer.
const LEFT: f32 = 32.0;
const REACH: f32 = 14.0;
/// More of a text is never shown.
const PREVIEW: usize = 400;

/// A message of the person: its entry and how far down it starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub item: usize,
    pub top: f32,
}

/// How high the map is for this many messages beside a conversation of this height.
fn height(turns: usize, room: f32) -> f32 {
    ((turns - 1) as f32 * STEP).min((room - 236.0).max(64.0))
}

/// Many messages share strips, because strips closer than this run together.
fn strips(turns: usize, height: f32) -> usize {
    turns.min(((height / LEAST_STEP) as usize + 1).max(2))
}

fn strip_of(turn: usize, turns: usize, strips: usize) -> usize {
    if strips >= turns {
        return turn;
    }
    (turn as f32 / (turns - 1) as f32 * (strips - 1) as f32).round() as usize
}

/// The words of a message in one line, without the signs of Markdown. Reads only its beginning.
pub fn plain(text: &str, letters: usize) -> String {
    let short: String = text.chars().take(letters).collect();
    let mut words = String::new();
    for event in pulldown_cmark::Parser::new(&short) {
        use pulldown_cmark::Event::{Code, End, HardBreak, SoftBreak, Text};
        match event {
            Text(piece) | Code(piece) => words.push_str(&piece),
            End(pulldown_cmark::TagEnd::Link | pulldown_cmark::TagEnd::Strong | pulldown_cmark::TagEnd::Emphasis) => {}
            SoftBreak | HardBreak | End(_) => words.push(' '),
            _ => {}
        }
    }
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether the turn map has room left of the text in `chat` for its rail and arrows. A pane of the split view
/// that is too narrow shows none, because a few dashes squeezed beside the text only look like a mistake there.
pub fn fits(chat: Rect) -> bool {
    crate::timeline::column(chat).0 - chat.left() >= LEFT + REACH
}

impl App {
    /// The map beside the whole chat, from its heading to its lower end.
    pub fn turn_map(&mut self, ui: &mut Ui, chat: Rect) {
        let turns = &self.timeline.turns;
        let count = turns.len();
        if count < 2 {
            return;
        }
        let gutter = crate::timeline::column(chat).0 - chat.left();
        let wide = gutter >= LEFT + REACH;
        let (left, width) = if wide { (LEFT, (gutter - LEFT).min(40.0)) } else { (0.0, gutter.min(8.0)) };
        let (first, last) = self.timeline.seen;
        let in_view = |place: usize| {
            let end = turns.get(place + 1).map_or(f32::INFINITY, |next| next.top);
            turns[place].top < last && end > first
        };
        let height = height(count, chat.height());
        let rail = Rect::from_min_size(pos2(chat.left() + left, chat.center().y - height / 2.0), vec2(width, height));
        let response = ui.interact(rail.expand2(vec2(0.0, 4.0)), ui.scope_id().with("turn map"), Sense::click());
        let pointer = response.hover_pos();
        let at = pointer.map(|at| {
            let share = ((at.y - rail.top()) / height).clamp(0.0, 1.0);
            (share * (count - 1) as f32).round() as usize
        });

        let current = (0..count).find(|place| turns[*place].top >= first - 30.0).unwrap_or(count - 1);
        let before = current.checked_sub(1);
        let after = Some(current + 1).filter(|next| *next < count && last < self.timeline.whole() - 2.0);
        let mut wanted = at.filter(|_| response.clicked());
        let mut arrows = false;
        if wide {
            for (target, top, icon) in
                [(before, rail.top() - 26.0, icons::CHEVRON_UP), (after, rail.bottom() + 6.0, icons::CHEVRON_DOWN)]
            {
                let place = square(chat.left() + 26.0, top, 20.0);
                let name = if icon == icons::CHEVRON_UP { "Previous turn" } else { "Next turn" };
                let button = ui.interact(place, ui.scope_id().with(name), Sense::click());
                let near = button.hovered() && target.is_some();
                arrows |= near;
                let shown = crate::motion::lit(ui, &button, near);
                if shown > 0.0 {
                    theme::fill(ui.painter(), place, 4.0, tint(theme::HOVER, shown));
                    icon.draw(ui.painter(), place.center(), 14.0, tint(TEXT, shown));
                }
                if button.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    wanted = target.or(wanted);
                }
            }
        }
        // Beside a narrow chat the map would cover text, so it shows only under the pointer.
        let id = response.id;
        let shown = crate::motion::shows(ui.ctx(), id.with("map"), wide || pointer.is_some() || arrows, COLORS);
        if shown > 0.0 {
            let strips = strips(count, height);
            let active = at.map(|at| strip_of(at, count, strips));
            let mut lit = vec![false; strips];
            (0..count).for_each(|place| lit[strip_of(place, count, strips)] |= in_view(place));
            for (strip, lit) in lit.into_iter().enumerate() {
                let away = active.map(|active| active.abs_diff(strip));
                let long = match away {
                    Some(0) => 24.0,
                    Some(1) => 16.0,
                    Some(2) => 10.0,
                    _ => 8.0,
                };
                let id = id.with(("strip", strip));
                let long = crate::motion::toward(ui.ctx(), id, long, COLORS);
                let lit = crate::motion::toward(ui.ctx(), id.with("lit"), f32::from(u8::from(lit)), COLORS);
                let y = rail.top() + strip as f32 / (strips - 1) as f32 * height - 1.0;
                let shape = Rect::from_min_size(pos2(rail.left(), y), vec2(long, 2.0));
                let share = if away == Some(0) { 0.6 } else { 0.25 };
                ui.painter().rect_filled(shape, 1.0, tint(MUTED, share * shown));
                if lit > 0.0 {
                    ui.painter().rect_filled(shape, 1.0, tint(TEXT, 0.55 * lit * shown));
                }
            }
        }
        if let Some(at) = at {
            self.turn_preview(ui, pos2(rail.left() + 32.0, rail.top() + at as f32 / (count - 1) as f32 * height), at);
        }
        if let Some(wanted) = wanted {
            let item = self.timeline.turns[wanted].item;
            self.timeline.goto = Some(self.conversation.items[item].id.clone());
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    /// What was asked there and how the answer begins.
    fn turn_preview(&self, ui: &Ui, at: egui::Pos2, turn: usize) {
        let items = &self.conversation.items;
        let from = self.timeline.turns[turn].item;
        let to = self.timeline.turns.get(turn + 1).map_or(items.len(), |next| next.item);
        let asked = plain(&crate::replies::without_reference(&items[from].text), PREVIEW);
        let asked = if asked.is_empty() { "User message".to_owned() } else { asked };
        let answer =
            items.get(from + 1..to).unwrap_or_default().iter().rev().find(|item| item.kind == "assistant_message");
        let answer = answer.map(|item| plain(&item.text, PREVIEW)).filter(|text| !text.is_empty());
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("turn preview"));
        let painter = ui.ctx().layer_painter(layer);
        let asked = sm(TEXT).weight(500.0).lay(&painter, &asked, 294.0);
        let answer = answer.map(|text| {
            let mut job = egui::text::LayoutJob::single_section(text, sm(MUTED).format());
            job.wrap = egui::text::TextWrapping { max_width: 294.0, max_rows: 3, ..Default::default() };
            painter.layout_job(job)
        });
        let height = 46.0 + answer.as_ref().map_or(0.0, |text| 4.0 + text.size().y);
        let card = Rect::from_min_size(at - vec2(0.0, height / 2.0), vec2(320.0, height));
        theme::float(&painter, card, 12.0);
        painter.galley(card.min + vec2(13.0, 13.0), asked, TEXT);
        if let Some(answer) = answer {
            painter.galley(card.min + vec2(13.0, 37.0), answer, MUTED);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_messages_share_strips() {
        assert_eq!((height(6, 800.0), strips(6, 40.0)), (40.0, 6));
        let high = height(500, 800.0);
        assert_eq!((high, strips(500, high)), (564.0, 113));
        assert_eq!([0, 250, 499].map(|turn| strip_of(turn, 500, 113)), [0, 56, 112]);
        assert_eq!(height(500, 100.0), 64.0);
    }

    #[test]
    fn a_preview_has_no_markdown() {
        assert_eq!(
            plain("# Title\n\nA **bold** [link](https://x.y) and `code`\n- one\n- two", 99),
            "Title A bold link and code one two"
        );
    }
}
