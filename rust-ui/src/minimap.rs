//! The small map at the left edge of a conversation: a mark for each message of the person, which
//! shows the turn when the pointer is near and goes there with a click.

use crate::app::App;
use crate::model::Conversation;
use crate::theme::{self, MUTED, TEXT, icons, sm, tint};
use crate::timeline::Row;
use eframe::egui::{self, Rect, Sense, Ui, pos2, vec2};
use pulldown_cmark::{Event, Options, Parser, TagEnd};

/// The room above a message that was gone to.
pub const ABOVE: f32 = 24.0;
const SPACING: f32 = 8.0;
/// Marks closer than this would run into one bar, so neighbours share one.
const CLOSEST: f32 = 5.0;
const PREVIEW: usize = 1_500;

/// One turn: the message of the person and where its row is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub item: usize,
    pub row: usize,
}

/// Where a row begins and how high it is, from the top of the conversation.
pub type Place = (f32, f32);

#[derive(Default)]
pub struct Minimap {
    /// The turn under the pointer with its texts, which are made once while it stays there.
    preview: Option<(String, String, String)>,
}

pub fn turns(rows: &[Row]) -> Vec<Turn> {
    let turn = |(row, it): (usize, &Row)| match it {
        Row::Person(item) => Some(Turn { item: *item, row }),
        _ => None,
    };
    rows.iter().enumerate().filter_map(turn).collect()
}

/// The first and the last row of which something is between `top` and `bottom`.
fn visible(places: &[Place], top: f32, bottom: f32) -> Option<(usize, usize)> {
    let seen = |(start, height): &Place| *start < bottom && start + height.max(1.0) > top;
    Some((places.iter().position(seen)?, places.iter().rposition(seen)?))
}

/// The turn the person is at: the first message in view, or the one whose reply is.
fn current(turns: &[Turn], seen: (usize, usize)) -> Option<usize> {
    let next = turns.partition_point(|turn| turn.row < seen.0);
    if turns.get(next).is_some_and(|turn| turn.row <= seen.1) { Some(next) } else { next.checked_sub(1) }
}

fn mark_count(turns: usize, height: f32) -> usize {
    turns.min(((height / CLOSEST) as usize + 1).max(2))
}

fn mark_of(turn: usize, turns: usize, marks: usize) -> usize {
    if marks >= turns {
        return turn;
    }
    (turn as f32 / (turns - 1) as f32 * (marks - 1) as f32).round() as usize
}

/// The words of a Markdown text in one line.
pub fn plain(markdown: &str) -> String {
    let start: String = markdown.chars().take(PREVIEW).collect();
    let mut text = String::new();
    for event in Parser::new_ext(&start, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH) {
        match event {
            Event::Text(words) | Event::Code(words) => text.push_str(&words),
            Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link) => {}
            Event::SoftBreak | Event::HardBreak | Event::End(_) => text.push(' '),
            _ => {}
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The last reply before the next message of the person.
fn reply<'a>(open: &'a Conversation, rows: &[Row], turn: usize, turns: &[Turn]) -> &'a str {
    let end = turns.get(turn + 1).map_or(rows.len(), |next| next.row);
    let last = rows[turns[turn].row..end].iter().rev().find_map(|row| match row {
        Row::Text(item) => Some(open.items[*item].text.as_str()),
        _ => None,
    });
    last.unwrap_or_default()
}

impl App {
    /// `chat` is the part of the window with the heading, the conversation and the message box, and
    /// `area` the part of it where the rows are seen.
    pub fn minimap(&mut self, ui: &mut Ui, chat: Rect, area: Rect, rows: &[Row], places: &[Place]) {
        let turns = turns(rows);
        let (column, _) = crate::timeline::column(area);
        let gutter = (column - area.left()).floor();
        if turns.len() < 2 || gutter < 8.0 {
            return;
        }
        // In a narrow chat there is no room beside the text: the marks show only while pointed at.
        let (left, width) = if gutter < 46.0 { (0.0, 8.0) } else { (32.0, (gutter - 32.0).min(40.0)) };
        let stays = gutter >= 48.0;
        let height = ((turns.len() - 1) as f32 * SPACING).min((chat.height() - 236.0).max(64.0));
        let top = chat.center().y - height / 2.0;
        let rail = Rect::from_min_size(pos2(area.left() + left, top), vec2(width, height));

        let offset = self.timeline.offset();
        let end = offset + area.height();
        let seen = visible(places, offset, end);
        // What ends within the room above a message that was gone to does not count as being there.
        let here = visible(places, offset + ABOVE + 1.0, end).and_then(|seen| current(&turns, seen));
        let at_end = places.last().is_none_or(|(start, height)| start + height <= end - 33.0);

        let id = ui.scope_id().with("minimap");
        let response = ui.interact(rail.expand2(vec2(0.0, 4.0)), id, Sense::click());
        let pointer = response.hover_pos().filter(|_| response.hovered());
        let last = turns.len() - 1;
        let active = pointer.map(|at| ((((at.y - top) / height).clamp(0.0, 1.0)) * last as f32).round() as usize);
        let mut go = active.filter(|_| response.clicked()).map(|turn| turns[turn].item);

        let mut shown = stays || active.is_some();
        for (icon, name, next, down) in [
            (icons::CHEVRON_UP, "Previous turn", here.and_then(|here| here.checked_sub(1)), -16.0),
            (icons::CHEVRON_DOWN, "Next turn", here.map(|here| here + 1).filter(|_| !at_end), height + 16.0),
        ] {
            if width < 14.0 {
                continue;
            }
            let center = pos2(rail.left() + 4.0, top + down);
            let hit = Rect::from_center_size(center, vec2(20.0, 20.0));
            let response = ui.interact(hit, id.with(name), Sense::click());
            if !response.hovered() {
                continue;
            }
            shown = true;
            let next = next.filter(|next| *next <= last);
            if next.is_some() {
                theme::fill(ui.painter(), hit, 4.0, theme::HOVER);
            }
            icon.draw(ui.painter(), center, 16.0, tint(TEXT, if next.is_some() { 0.9 } else { 0.45 }));
            if response.on_hover_text(name).clicked() {
                go = next.map(|next| turns[next].item).or(go);
            }
        }
        if go.is_some() {
            self.timeline.go = go.map(|item| self.conversation.items[item].id.clone());
            ui.ctx().request_repaint();
        }
        if !shown {
            return;
        }

        let marks = mark_count(turns.len(), height);
        let active_mark = active.map(|turn| mark_of(turn, turns.len(), marks));
        let mut lit = vec![false; marks];
        for (place, turn) in turns.iter().enumerate() {
            let next = turns.get(place + 1).map_or(usize::MAX, |next| next.row);
            lit[mark_of(place, turns.len(), marks)] |=
                seen.is_some_and(|(first, last)| turn.row <= last && next > first);
        }
        for (place, lit) in lit.into_iter().enumerate() {
            let far = active_mark.map(|active| active.abs_diff(place));
            let share = match far {
                Some(0) => 1.0,
                Some(1) => 0.667,
                Some(2) => 0.417,
                _ => 0.333,
            };
            let share = ui.ctx().animate_value_with_time(id.with(place), share, 0.15);
            let y = top + height * place as f32 / (marks - 1) as f32;
            let mark = Rect::from_min_size(pos2(rail.left(), y - 1.0), vec2(24.0 * share, 2.0));
            theme::fill(ui.painter(), mark, 1.0, tint(MUTED, if far == Some(0) { 0.6 } else { 0.25 }));
            if lit {
                theme::fill(ui.painter(), mark, 1.0, tint(TEXT, 0.55));
            }
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand);
        match active {
            Some(turn) => {
                let y = top + height * turn as f32 / last as f32;
                self.turn_preview(ui, pos2(rail.left() + 32.0, y), rows, turn, &turns);
            }
            None => self.timeline.minimap.preview = None,
        }
    }

    fn turn_preview(&mut self, ui: &Ui, at: egui::Pos2, rows: &[Row], turn: usize, turns: &[Turn]) {
        let entry = &self.conversation.items[turns[turn].item];
        let answer = reply(&self.conversation, rows, turn, turns);
        let key = format!("{} {}", entry.id, answer.len().min(PREVIEW));
        if self.timeline.minimap.preview.as_ref().is_none_or(|(known, ..)| *known != key) {
            self.timeline.minimap.preview = Some((key, plain(&entry.text), plain(answer)));
        }
        let Some((_, question, answer)) = &self.timeline.minimap.preview else { return };
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("turn preview"));
        let painter = ui.ctx().layer_painter(layer);
        let title = if question.is_empty() { "User message" } else { question };
        let title = sm(TEXT).weight(500.0).lay(&painter, title, 294.0);
        let mut job = egui::text::LayoutJob::single_section(answer.clone(), sm(MUTED).format());
        job.wrap.max_width = 294.0;
        job.wrap.max_rows = 3;
        let answer = (!answer.is_empty()).then(|| painter.layout_job(job));
        let height = 46.0 + answer.as_ref().map_or(0.0, |text| 4.0 + text.size().y);
        let card = Rect::from_min_size(pos2(at.x, at.y - height / 2.0), vec2(320.0, height));
        let shadow = egui::Shadow { offset: [0, 10], blur: 24, spread: 0, color: egui::Color32::from_black_alpha(64) };
        painter.add(shadow.as_shape(card, 12));
        theme::fill(&painter, card, 12.0, theme::rgb(0x0c0a0e));
        theme::outline(&painter, card, 12.0, tint(TEXT, 0.1));
        painter.galley(card.min + vec2(13.0, 13.0), title, TEXT);
        if let Some(answer) = answer {
            painter.galley(card.min + vec2(13.0, 37.0), answer, MUTED);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_reply_keeps_its_turn() {
        let turns = [Turn { item: 0, row: 0 }, Turn { item: 9, row: 3 }, Turn { item: 20, row: 6 }];
        let places: Vec<Place> = (0..8).map(|row| (row as f32 * 100.0, 90.0)).collect();
        assert_eq!(visible(&places, 0.0, 250.0), Some((0, 2)));
        assert_eq!(current(&turns, (0, 2)), Some(0));
        assert_eq!(current(&turns, (4, 5)), Some(1));
        assert_eq!(current(&turns, (4, 7)), Some(2));
        assert_eq!(visible(&places, 5_000.0, 5_100.0), None);
    }

    #[test]
    fn neighbours_share_a_mark_in_a_short_map() {
        assert_eq!(mark_count(3, 16.0), 3);
        assert_eq!(mark_count(400, 100.0), 21);
        assert_eq!(mark_of(399, 400, 21), 20);
        assert_eq!(mark_of(0, 400, 21), 0);
    }

    #[test]
    fn a_preview_has_no_markup() {
        let text = plain("# Title\n\nSome **bold** `code` and [a link](https://example.com).\n\n- one\n- two");
        assert_eq!(text, "Title Some bold code and a link. one two");
    }
}
