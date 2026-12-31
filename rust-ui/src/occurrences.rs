use eframe::egui::{
    self, Event, Key, Ui,
    text::{CCursor, CCursorRange},
};
use std::ops::Range;

#[derive(Default)]
pub struct Matches {
    ranges: Vec<Range<usize>>,
    primary: usize,
    reveal: bool,
}

impl Matches {
    pub fn is_active(&self) -> bool {
        self.ranges.len() >= 2
    }

    fn cursor(&self, ctx: &egui::Context, id: egui::Id) {
        if let Some(mut state) = egui::TextEdit::load_state(ctx, id) {
            let r = &self.ranges[self.primary];
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(r.start), CCursor::new(r.end))));
            state.store(ctx, id);
        }
    }

    pub fn select(&mut self, ctx: &egui::Context, id: egui::Id, text: &str, all: bool) -> bool {
        let Some(range) = egui::TextEdit::load_state(ctx, id).and_then(|s| s.cursor.char_range()) else { return false };
        let chars: Vec<_> = text.chars().collect();
        let selected = range.as_sorted_char_range();
        let mut r = selected.start.0..selected.end.0;
        if r.end > chars.len() {
            return false;
        }
        let empty = r.is_empty();
        if empty {
            let word = |c: char| c.is_alphanumeric() || c == '_';
            while r.start > 0 && word(chars[r.start - 1]) {
                r.start -= 1;
            }
            while r.end < chars.len() && word(chars[r.end]) {
                r.end += 1;
            }
            if r.is_empty() {
                return false;
            }
        }
        if empty || self.ranges.get(self.primary) != Some(&r) {
            self.ranges = vec![r.clone()];
            self.primary = 0;
        }
        if all || !empty {
            let needle: String = chars[r.clone()].iter().collect();
            let pivot = chars[..r.start].iter().map(|c| c.len_utf8()).sum::<usize>();
            let end = pivot + needle.len();
            let mut found = Vec::new();
            for (part, offset) in [(&text[end..], r.end), (&text[..pivot], 0)] {
                let (mut byte, mut at) = (0, offset);
                for (pos, _) in part.match_indices(&needle) {
                    at += part[byte..pos].chars().count();
                    byte = pos;
                    let next = at..at + r.len();
                    if all || !self.ranges.contains(&next) {
                        found.push(next);
                        if !all {
                            break;
                        }
                    }
                }
                if !all && !found.is_empty() {
                    break;
                }
            }
            if all {
                self.ranges = vec![r];
            }
            self.ranges.extend(found);
            self.primary = if all { 0 } else { self.ranges.len() - 1 };
            self.reveal = true;
        }
        self.cursor(ctx, id);
        true
    }

    fn replace(&mut self, text: &mut String, insert: &str, delete: Option<Key>) {
        let mut spans: Vec<_> = self.ranges.iter().cloned().enumerate().collect();
        spans.sort_unstable_by_key(|(_, r)| r.start);
        let mut out = String::with_capacity(text.len());
        let mut chars = text.chars();
        let (mut read, mut written) = (0, 0);
        let added = insert.chars().count();
        let len = text.chars().count();
        for (i, mut r) in spans {
            if r.is_empty() {
                match delete {
                    Some(Key::Backspace) => r.start = r.start.saturating_sub(1),
                    Some(Key::Delete) => r.end = (r.end + 1).min(len),
                    _ => {}
                }
            }
            if r.start < read || r.end > len {
                self.ranges.clear();
                return;
            }
            out.extend(chars.by_ref().take(r.start - read));
            written += r.start - read + added;
            if !r.is_empty() {
                chars.nth(r.len() - 1);
            }
            read = r.end;
            out.push_str(insert);
            self.ranges[i] = written..written;
        }
        out.extend(chars);
        *text = out;
    }

    pub fn input(&mut self, ui: &Ui, id: egui::Id, text: &mut String) {
        if self.ranges.len() < 2 {
            return;
        }
        if !ui.memory(|m| m.has_focus(id)) {
            self.ranges.clear();
            return;
        }
        ui.input_mut(|input| {
            input.events.retain(|event| {
                if self.ranges.is_empty() {
                    return true;
                }
                match event {
                    Event::Text(s) | Event::Paste(s) => self.replace(text, &s.replace("\r\n", "\n"), None),
                    Event::Key { key, pressed: true, modifiers, .. }
                        if modifiers.is_none() && matches!(key, Key::Backspace | Key::Delete) =>
                    {
                        self.replace(text, "", Some(*key))
                    }
                    Event::Key { key: Key::Enter, pressed: true, .. } => self.replace(text, "\n", None),
                    Event::Key { key: Key::Escape, pressed: true, .. } => self.ranges.clear(),
                    Event::Key { key, pressed: true, .. } if crate::shortcuts::is_held(*key) => return true,
                    Event::Key {
                        key:
                            Key::ArrowUp
                            | Key::ArrowDown
                            | Key::ArrowLeft
                            | Key::ArrowRight
                            | Key::Home
                            | Key::End
                            | Key::Tab
                            | Key::PageUp
                            | Key::PageDown,
                        pressed: true,
                        ..
                    }
                    | Event::PointerButton { pressed: true, .. }
                    | Event::Cut
                    | Event::Ime(_) => {
                        self.ranges.clear();
                        return true;
                    }
                    Event::Key { modifiers, pressed: true, .. } if modifiers.ctrl || modifiers.alt => {
                        self.ranges.clear();
                        return true;
                    }
                    _ => return true,
                }
                false
            })
        });
        if !self.ranges.is_empty() {
            self.cursor(ui.ctx(), id);
        }
    }

    pub fn paint(&mut self, ui: &Ui, out: &egui::text_edit::TextEditOutput) {
        if self.ranges.len() < 2 {
            return;
        }
        let edge = |i| out.galley.pos_from_cursor(CCursor::new(i)).translate(out.galley_pos.to_vec2());
        if std::mem::take(&mut self.reveal) {
            ui.scroll_to_rect(edge(self.ranges[self.primary].end), None);
        }
        let painter = ui.painter().with_clip_rect(out.text_clip_rect);
        let clip = painter.clip_rect();
        let first = out.galley.cursor_from_pos(clip.left_top() - out.galley_pos).index.0;
        let last = out.galley.cursor_from_pos(clip.right_bottom() - out.galley_pos).index.0;
        for (i, r) in self.ranges.iter().enumerate() {
            if i == self.primary || r.end < first || r.start > last {
                continue;
            }
            let start = edge(r.start);
            let end = edge(r.end);
            if end.bottom() < out.text_clip_rect.top() || start.top() > out.text_clip_rect.bottom() {
                continue;
            }
            if r.is_empty() {
                painter.rect_filled(start.expand2(egui::vec2(0.8, 0.0)), 0.0, crate::theme::text());
            } else {
                let color = egui::Color32::from_rgba_unmultiplied(50, 145, 255, 90);
                for n in r.start.max(first)..r.end.min(last) {
                    let (a, b) = (edge(n), edge(n + 1));
                    if a.top() == b.top() {
                        painter.rect_filled(a.union(b), 0.0, color);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiple_edits_keep_unicode_offsets_and_wrap_order() {
        let mut m = Matches { ranges: vec![4..7, 0..3], primary: 1, reveal: false };
        let mut text = "cat cat".to_owned();
        m.replace(&mut text, "猫", None);
        m.replace(&mut text, "!", None);
        assert_eq!(text, "猫! 猫!");
        m.replace(&mut text, "", Some(Key::Backspace));
        assert_eq!(text, "猫 猫");
    }
}
