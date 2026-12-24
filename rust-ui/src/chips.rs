//! Files and threads named in the message box. The text holds a whole link, as it is sent. On the
//! screen only its words show, as one piece that the cursor steps over.

use crate::theme::{self, TEXT, body, tint};
use eframe::egui::{
    self, Color32, Key, Modifiers, Ui,
    text::{CCursor, CCursorRange, LayoutJob, TextFormat},
};
use std::ops::Range;

/// The place of a link in the text and the part of it that shows, in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub all: Range<usize>,
    pub label: Range<usize>,
}

/// The links this window writes itself: to files of the project and to threads. Others are text.
pub fn chips(text: &str) -> Vec<Chip> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find('[').map(|at| from + at) {
        from = start + 1;
        let Some(middle) = text[from..].find("](").map(|at| from + at) else { break };
        let label = from..middle;
        let Some(end) = text[middle..].find(')').map(|at| middle + at) else { break };
        let target = &text[middle + 2..end];
        let ours = target.starts_with("t3-context://") || !target.contains("://");
        let plain = |part: &str| !part.is_empty() && !part.contains(['\n', '[', ']']);
        if ours && plain(&text[label.clone()]) && plain(target) && !target.contains([' ', '#']) {
            from = end + 1;
            found.push(Chip { all: start..end + 1, label });
        }
    }
    found
}

/// The text of the box with its chips.
pub fn lay_out(ui: &Ui, text: &str, width: f32) -> std::sync::Arc<egui::Galley> {
    let look = body(TEXT);
    let hidden = TextFormat { color: Color32::TRANSPARENT, ..look.size(0.1, look.line).format() };
    let chip = TextFormat { background: tint(theme::PRIMARY, 0.3), expand_bg: 3.0, ..look.format() };
    let mut job = LayoutJob::default();
    let mut end = 0;
    for one in chips(text) {
        job.append(&text[end..one.all.start], 0.0, look.format());
        job.append(&text[one.all.start..one.label.start], 0.0, hidden.clone());
        job.append(&text[one.label.clone()], 0.0, chip.clone());
        job.append(&text[one.label.end..one.all.end], 0.0, hidden.clone());
        end = one.all.end;
    }
    job.append(&text[end..], 0.0, look.format());
    job.wrap.max_width = width;
    ui.painter().layout_job(job)
}

/// The chips in letters instead of bytes, as cursors count.
fn in_letters(text: &str) -> Vec<Range<usize>> {
    let count = |to: usize| text[..to].chars().count();
    chips(text).into_iter().map(|one| count(one.all.start)..count(one.all.end)).collect()
}

fn cut(text: &mut String, letters: &Range<usize>) {
    let place = |letter: usize| text.char_indices().nth(letter).map_or(text.len(), |(place, _)| place);
    let range = place(letters.start)..place(letters.end);
    text.replace_range(range, "");
}

/// Backspace and Delete take a whole chip. Called before the box gets its keys.
pub fn delete_key(ui: &Ui, box_id: egui::Id, text: &mut String) {
    let back = ui.input(|input| input.key_pressed(Key::Backspace));
    if !back && !ui.input(|input| input.key_pressed(Key::Delete)) {
        return;
    }
    let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), box_id) else { return };
    let Some(cursor) = state.cursor.char_range().filter(CCursorRange::is_empty) else { return };
    let at = cursor.primary.index.0;
    let hit = in_letters(text).into_iter().find(|chip| if back { chip.end == at } else { chip.start == at });
    if let Some(chip) = hit {
        let key = if back { Key::Backspace } else { Key::Delete };
        ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        cut(text, &chip);
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(chip.start))));
        state.store(ui.ctx(), box_id);
    }
}

/// Where a cursor inside a chip goes: to the side it was moving to, or to the nearer one.
fn outside(chip: &Range<usize>, at: usize, before: usize) -> usize {
    match () {
        () if before >= chip.end => chip.start,
        () if before <= chip.start => chip.end,
        () if at - chip.start < chip.end - at => chip.start,
        () => chip.end,
    }
}

/// Keeps both ends of the selection out of the chips. `before` is where the cursor was.
pub fn step_over(ui: &Ui, box_id: egui::Id, text: &str, before: usize) {
    let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), box_id) else { return };
    let Some(mut range) = state.cursor.char_range() else { return };
    let chips = in_letters(text);
    let mut moved = false;
    for end in [&mut range.primary, &mut range.secondary] {
        if let Some(chip) = chips.iter().find(|chip| chip.start < end.index.0 && end.index.0 < chip.end) {
            *end = CCursor::new(outside(chip, end.index.0, before));
            moved = true;
        }
    }
    if moved {
        state.cursor.set_char_range(Some(range));
        state.store(ui.ctx(), box_id);
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_links_to_files_and_threads_are_chips() {
        let text = "see [a b.rs](src/a%20b.rs) and [Side chat](t3-context://v1/thread/x) or [web](https://a.b) [x] (y)";
        let shown: Vec<_> = chips(text).into_iter().map(|chip| &text[chip.label]).collect();
        assert_eq!(shown, ["a b.rs", "Side chat"]);
        for text in ["[", "[a](", "[](x)", "[a]()", "a[1](b c)", "[a\nb](c)"] {
            assert_eq!(chips(text), [], "{text}");
        }
    }

    #[test]
    fn a_chip_goes_as_a_whole() {
        let mut text = "ខ [a](b) c".to_owned();
        let chip = in_letters(&text)[0].clone();
        assert_eq!(chip, 2..8);
        assert_eq!([(3, 2), (7, 8), (4, 5), (6, 5)].map(|(at, before)| outside(&chip, at, before)), [8, 2, 2, 8]);
        cut(&mut text, &chip);
        assert_eq!(text, "ខ  c");
    }
}
