//! Hold Right Ctrl to see the shortcut of every control on screen, grouped into compact strips, and click any item to
//! change its keys in place.

use crate::app::App;
use crate::commands::{FOCUS_PAGE, find};
use crate::keys::{Chord, as_typed, names, read};
use crate::shortcuts::{Clash, is_held, usual_chords};
use crate::theme::{self, Icon, icons, sm, xs};
use eframe::egui::{self, Color32, Event, Id, Key, Order, PointerButton, Rect, Response, Sense, Ui, pos2, vec2};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

const EDITOR_WIDTH: f32 = 280.0;
const STRIP_HEIGHT: f32 = 26.0;
const STRIP_PAD: f32 = 6.0;
const CELL_PAD: f32 = 4.0;
const DIVIDER_GAP: f32 = 9.0;
const GROUP_DY: f32 = 18.0;
const GROUP_GAP_X: f32 = 80.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Badge {
    Icon(Icon),
    Word(&'static str),
}

struct Entry {
    rect: Rect,
    command: &'static str,
    label: String,
    badge: Badge,
}

struct Group {
    bounds: Rect,
    items: Vec<Entry>,
}

#[derive(Clone, Copy)]
struct Spot {
    rect: Rect,
    command: &'static str,
}

#[derive(Clone, Copy)]
struct Tag {
    rect: Rect,
    command: &'static str,
}

struct Editor {
    command: &'static str,
    anchor: Rect,
    text: String,
    problem: Option<String>,
    rect: Option<Rect>,
}

#[derive(Default)]
pub struct Peek {
    /// Controls drawn in this picture that have a shortcut command.
    spots: RefCell<Vec<Spot>>,
    /// Strip items drawn in the last picture, hit-tested on a primary press.
    shown: Vec<Tag>,
    /// Small in-place editor opened by clicking a strip item.
    editor: Option<Editor>,
    /// Cached `webview::held_elsewhere` results by `chord.text()`.
    held: RefCell<HashMap<String, bool>>,
}

/// Records a control for the hold-Right-Ctrl overlay and attaches its tooltip with keys.
pub trait Keyed {
    fn keys(self, app: &App, words: &str, command: &'static str) -> Self;
}

impl Keyed for Response {
    fn keys(self, app: &App, words: &str, command: &'static str) -> Self {
        if !app.is_side {
            app.peek.record(self.rect, command);
        }
        self.on_hover_text(app.with_keys(words, command))
    }
}

impl Peek {
    /// Records a control rect for `command` without changing its tooltip.
    pub fn record(&self, rect: Rect, command: &'static str) {
        self.spots.borrow_mut().push(Spot { rect, command });
    }

    pub fn is_editing(&self) -> bool {
        self.editor.is_some()
    }

    pub fn clear_held_cache(&self) {
        self.held.borrow_mut().clear();
    }

    /// Whether Windows or another program holds this chord system-wide, cached per session.
    pub fn is_held_elsewhere(&self, chord: &Chord) -> bool {
        let key = chord.text();
        if let Some(&cached) = self.held.borrow().get(&key) {
            return cached;
        }
        let usual = chord.usual();
        let held = usual.keys().any(|k| crate::browser::chords(k, usual.modifiers).any(crate::webview::held_elsewhere));
        self.held.borrow_mut().insert(key, held);
        held
    }
}

fn badge_of(command: &'static str) -> Badge {
    match command {
        "shortcuts.open" => Badge::Icon(icons::MESSAGE_CIRCLE_QUESTION_MARK),
        "modelPicker.toggle" => Badge::Word("Model"),
        "composer.effort" => Badge::Word("Effort"),
        "composer.mode" => Badge::Word("Mode"),
        "composer.context" => Badge::Word("Context"),
        "composer.workspace" => Badge::Word("Folder"),
        "preview.toggle" => Badge::Word("Browser"),
        "preview.focusUrl" => Badge::Word("URL"),
        "thread.steerQueuedMessage" => Badge::Word("Send now"),
        "thread.editQueuedMessage" => Badge::Word("Edit"),
        "thread.cancelQueuedMessage" => Badge::Word("Remove"),
        "thread.approve" => Badge::Word("Approve"),
        "thread.decline" => Badge::Word("Decline"),
        "file.toggleWrap" => Badge::Word("Wrap"),
        "file.toggleTree" => Badge::Word("Tree"),
        "file.togglePreview" => Badge::Word("Source"),
        "file.toggleSplitPreview" => Badge::Word("Split"),
        "file.copyContents" => Badge::Word("Copy"),
        "file.refresh" => Badge::Word("Refresh"),
        "diff.toggleSplit" => Badge::Word("Split"),
        "diff.toggleWhitespace" => Badge::Word("Spaces"),
        "diff.toggleFoldAll" => Badge::Word("Fold"),
        "update.open" => Badge::Word("Update"),
        _ => find(command).map_or(Badge::Word(command), |action| Badge::Icon(action.icon)),
    }
}

/// Groups nearby controls on the same horizontal row into one compact strip.
fn group_entries(mut entries: Vec<Entry>) -> Vec<Group> {
    let by_place = |a: &Entry, b: &Entry| {
        a.rect.left().total_cmp(&b.rect.left()).then_with(|| a.rect.top().total_cmp(&b.rect.top()))
    };
    entries.sort_by(by_place);
    let mut groups: Vec<Group> = Vec::new();
    for entry in entries {
        let best = groups
            .iter_mut()
            .filter(|group| {
                (group.bounds.center().y - entry.rect.center().y).abs() <= GROUP_DY
                    && entry.rect.left() - group.bounds.right() <= GROUP_GAP_X
            })
            .min_by(|a, b| {
                (a.bounds.center().y - entry.rect.center().y)
                    .abs()
                    .total_cmp(&(b.bounds.center().y - entry.rect.center().y).abs())
            });
        if let Some(group) = best {
            group.bounds = group.bounds.union(entry.rect);
            group.items.push(entry);
        } else {
            groups.push(Group { bounds: entry.rect, items: vec![entry] });
        }
    }
    groups
}

/// Places a strip below `bounds` (or above when near the bottom edge), shifting away from earlier strips.
fn place_strip(bounds: Rect, size: egui::Vec2, screen: Rect, placed: &[Rect]) -> Rect {
    let x = (bounds.center().x - size.x * 0.5).clamp(screen.left() + 6.0, (screen.right() - size.x - 6.0).max(6.0));
    let above = bounds.bottom() + 4.0 + size.y > screen.bottom() - 4.0;
    let y = if above {
        (bounds.top() - size.y - 4.0).max(screen.top() + 4.0)
    } else {
        (bounds.bottom() + 4.0).max(screen.top() + 4.0)
    };
    let mut rect = Rect::from_min_size(pos2(x, y), size);
    for _ in 0..16 {
        let Some(hit) = placed.iter().find(|other| other.expand(2.0).intersects(rect)) else {
            break;
        };
        if above {
            let next = hit.top() - rect.height() - 4.0;
            if next < screen.top() + 4.0 {
                break;
            }
            rect = rect.translate(vec2(0.0, next - rect.top()));
        } else {
            let next = hit.bottom() + 4.0;
            if next + rect.height() > screen.bottom() - 4.0 {
                break;
            }
            rect = rect.translate(vec2(0.0, next - rect.top()));
        }
    }
    rect
}

impl App {
    /// Clears recorded spots for the new picture and opens or closes the in-place editor on a pointer press.
    pub fn peek_begin(&mut self, ui: &Ui) {
        self.peek.spots.borrow_mut().clear();
        let press = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, .. } => Some(*pos),
                _ => None,
            })
        });
        let Some(pos) = press else { return };
        if let Some(tag) = self.peek.shown.iter().rev().find(|tag| tag.rect.contains(pos)).copied() {
            let text = as_typed(&self.shortcuts.chords(tag.command));
            self.peek.clear_held_cache();
            self.peek.editor = Some(Editor { command: tag.command, anchor: tag.rect, text, problem: None, rect: None });
            self.peek.shown.clear();
            ui.input_mut(|input| {
                input.events.retain(|event| {
                    !matches!(event, Event::PointerButton { button: PointerButton::Primary, pressed: true, .. })
                });
            });
            return;
        }
        if let Some(rect) = self.peek.editor.as_ref().and_then(|editor| editor.rect)
            && !rect.contains(pos)
        {
            self.peek.editor = None;
        }
    }

    /// Warnings for `chords` when assigned to `id`: red for invalid/reserved keys, amber for clashes, system hotkeys
    /// and laptop-specific keys.
    pub fn shortcut_warnings(&self, id: &str, chords: &[Chord]) -> Vec<(String, Color32)> {
        let alone = self.shortcuts.is_alone(id);
        let mut out = Vec::new();
        for chord in chords {
            if let Some(problem) = chord.problem(alone) {
                out.push((problem, theme::error_text()));
            }
        }
        let clash_words = |clash: &Clash| {
            let who = if clash.wins { "This action gets it." } else { "That one gets it." };
            (format!("{} is also for \"{}\". {who}", clash.keys, clash.other), theme::warning_text())
        };
        out.extend(self.shortcuts.clashes_for(id, chords).iter().map(clash_words));
        for chord in chords {
            if self.peek.is_held_elsewhere(chord) {
                let label = chord.label();
                let words = format!("{label} is held by Windows or another program, so it may not reach this window.");
                out.push((words, theme::warning_text()));
            }
            if let Some(note) = chord.laptop_note() {
                out.push((note, theme::warning_text()));
            }
        }
        out
    }

    /// Draws the hold-Right-Ctrl shortcut strips or the in-place shortcut editor.
    pub fn peek_overlay(&mut self, ui: &mut Ui, area: Rect) {
        if self.peek.editor.is_some() {
            self.peek.shown.clear();
            self.peek_editor(ui, area);
            return;
        }
        if !self.reveals_keys() {
            self.peek.shown.clear();
            return;
        }
        let screen = ui.ctx().content_rect();
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        let mut browser = None;
        for spot in self.peek.spots.borrow().iter() {
            if !screen.intersects(spot.rect) || !seen.insert(spot.command) {
                continue;
            }
            if spot.command == "preview.toggle" {
                browser = Some(spot.rect);
            }
            let label = self.shortcuts.label(spot.command);
            if label.is_empty() {
                continue;
            }
            entries.push(Entry { rect: spot.rect, command: spot.command, label, badge: badge_of(spot.command) });
        }
        let mut groups = group_entries(entries);
        // Keep the two focus shortcuts together under the browser button, even when the top strip is full.
        if let Some(rect) = browser {
            let mut items = Vec::new();
            let target = if self.browser_focus_returns_to_chat() { "To chat" } else { "To browser" };
            for (command, text) in [(FOCUS_PAGE, target), (crate::to_box::COMMAND, "Focus chat")] {
                let label = self.shortcuts.label(command);
                if !label.is_empty() && seen.insert(command) {
                    items.push(Entry { rect, command, label, badge: Badge::Word(text) });
                }
            }
            if !items.is_empty() {
                groups.push(Group { bounds: rect, items });
            }
        }
        let mut placed = Vec::new();
        let mut shown = Vec::new();
        let measure = ui.painter().clone();
        for group in groups {
            let first = group.items[0].command;
            let measured: Vec<_> = group
                .items
                .into_iter()
                .map(|entry| {
                    let keys_w = xs(theme::keys_lit()).weight(500.0).lay(&measure, &entry.label, 140.0).size().x;
                    let badge_w = match entry.badge {
                        Badge::Icon(_) => 13.0,
                        Badge::Word(word) => xs(theme::muted()).lay(&measure, word, 90.0).size().x,
                    };
                    let cell_w = CELL_PAD + badge_w + 5.0 + keys_w + CELL_PAD;
                    (entry, cell_w)
                })
                .collect();
            let gaps = measured.len().saturating_sub(1) as f32 * DIVIDER_GAP;
            let total = STRIP_PAD * 2.0 + measured.iter().map(|(_, w)| *w).sum::<f32>() + gaps;
            let width = total.min((screen.width() - 12.0).max(40.0));
            let rect = place_strip(group.bounds, vec2(width, STRIP_HEIGHT), screen, &placed);
            placed.push(rect);
            egui::Area::new(Id::unique(("peek strip", first)))
                .order(Order::Tooltip)
                .fixed_pos(rect.min)
                .constrain(false)
                .movable(false)
                .fade_in(false)
                .interactable(true)
                .show(ui.ctx(), |ui| {
                    let (strip_rect, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
                    theme::float_in(ui.painter(), strip_rect, 7.0, theme::popup(), theme::popup_line());
                    let mut x = strip_rect.left() + STRIP_PAD;
                    for (i, (entry, cell_w)) in measured.into_iter().enumerate() {
                        if x + cell_w > strip_rect.right() - STRIP_PAD + 0.5 {
                            break;
                        }
                        if i > 0 {
                            let sep = Rect::from_min_size(
                                pos2(x - DIVIDER_GAP * 0.5 - 0.5, strip_rect.top() + 6.0),
                                vec2(1.0, 14.0),
                            );
                            theme::fill(ui.painter(), sep, 0.0, theme::border());
                        }
                        let cell =
                            Rect::from_min_size(pos2(x, strip_rect.top() + 3.0), vec2(cell_w, STRIP_HEIGHT - 6.0));
                        let id = ui.scope_id().with(("peek item", entry.command));
                        let response = ui.interact(cell, id, Sense::click());
                        if response.hovered() {
                            theme::fill(ui.painter(), cell, 4.0, theme::popup_control_hover());
                        }
                        let mut cx = cell.left() + CELL_PAD;
                        match entry.badge {
                            Badge::Icon(icon) => {
                                icon.draw(ui.painter(), pos2(cx + 6.5, strip_rect.center().y), 13.0, theme::muted());
                                cx += 18.0;
                            }
                            Badge::Word(word) => {
                                let g = xs(theme::muted()).lay(ui.painter(), word, 90.0);
                                let w = g.size().x;
                                ui.painter().galley(
                                    pos2(cx, strip_rect.center().y - g.size().y * 0.5),
                                    g,
                                    theme::muted(),
                                );
                                cx += w + 5.0;
                            }
                        }
                        let galley = xs(theme::keys_lit()).weight(500.0).lay(ui.painter(), &entry.label, 140.0);
                        ui.painter().galley(
                            pos2(cx, strip_rect.center().y - galley.size().y * 0.5),
                            galley,
                            theme::keys_lit(),
                        );
                        let tip = self.action_label(entry.command);
                        response
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(format!("{tip}\nClick to change shortcut"));
                        shown.push(Tag { rect: cell, command: entry.command });
                        x += cell_w + DIVIDER_GAP;
                    }
                });
        }
        self.peek.shown = shown;
    }

    fn action_label(&self, command: &str) -> String {
        find(command).map_or_else(|| command.to_owned(), |action| self.action_name(action))
    }

    fn peek_editor(&mut self, ui: &mut Ui, area: Rect) {
        let Some(command) = self.peek.editor.as_ref().map(|editor| editor.command) else { return };
        let key_event = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                Event::Key { key, physical_key, modifiers, pressed: true, repeat: false, .. } => {
                    Some((*key, *physical_key, *modifiers))
                }
                _ => None,
            })
        });
        if let Some((key, physical_key, modifiers)) = key_event {
            ui.input_mut(|input| {
                input.events.retain(|event| {
                    !matches!(
                        event,
                        Event::Key { pressed: true, .. } | Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Copy
                    )
                });
            });
            match key {
                Key::Escape => {
                    self.peek.editor = None;
                    return;
                }
                Key::Enter if modifiers.is_none() => {
                    let text = self.peek.editor.as_ref().map(|editor| editor.text.clone()).unwrap_or_default();
                    let alone = self.shortcuts.is_alone(command);
                    let check = read(&text).and_then(|chords| match chords.iter().find_map(|c| c.problem(alone)) {
                        Some(problem) => Err(problem),
                        None => Ok(()),
                    });
                    match check {
                        Ok(()) => {
                            self.save_shortcut(command, &text);
                            self.peek.editor = None;
                            return;
                        }
                        Err(problem) => {
                            if let Some(editor) = self.peek.editor.as_mut() {
                                editor.problem = Some(problem);
                            }
                        }
                    }
                }
                Key::Backspace | Key::Delete if modifiers.is_none() => {
                    if let Some(editor) = self.peek.editor.as_mut() {
                        editor.text.clear();
                        editor.problem = None;
                    }
                }
                key if !is_held(key) => {
                    let key_names = names(key, physical_key);
                    let chord = Chord::new(&key_names[0], [modifiers.ctrl, modifiers.shift, modifiers.alt]).usual();
                    if let Some(editor) = self.peek.editor.as_mut() {
                        editor.text = chord.label();
                        editor.problem = None;
                    }
                }
                _ => {}
            }
        }
        let Some(editor) = self.peek.editor.as_ref() else { return };
        let (anchor, text, saved_problem) = (editor.anchor, editor.text.clone(), editor.problem.clone());
        let warnings = match &saved_problem {
            Some(problem) => vec![(problem.clone(), theme::error_text())],
            None => match read(&text) {
                Ok(chords) => self.shortcut_warnings(command, &chords),
                Err(problem) => vec![(problem, theme::error_text())],
            },
        };
        let has_error = warnings.iter().any(|(_, color)| *color == theme::error_text());
        let painter = ui.painter().clone();
        let pad = 12.0;
        let inner_w = EDITOR_WIDTH - pad * 2.0;
        let note_galleys: Vec<_> = warnings
            .into_iter()
            .map(|(words, color)| (xs(color).size(12.0, 16.0).wrap(&painter, &words, inner_w), color))
            .collect();
        let notes_h: f32 = note_galleys.iter().map(|(g, _)| g.size().y + 4.0).sum();
        let changed = self.shortcuts.is_changed(command);
        let height = pad + 24.0 + 34.0 + notes_h + 22.0 + pad;
        let x = (anchor.center().x - EDITOR_WIDTH * 0.5)
            .clamp(area.left() + 12.0, (area.right() - EDITOR_WIDTH - 12.0).max(area.left() + 12.0));
        let mut y = anchor.bottom() + 6.0;
        if y + height > area.bottom() - 12.0 {
            y = (anchor.top() - height - 6.0).max(area.top() + 12.0);
        }
        let rect = Rect::from_min_size(pos2(x, y), vec2(EDITOR_WIDTH, height));
        if let Some(editor) = self.peek.editor.as_mut() {
            editor.rect = Some(rect);
        }
        let title = self.action_label(command);
        let place = self.shortcuts.place(command);
        let mut reset = false;
        egui::Area::new(Id::unique("peek editor"))
            .order(Order::Tooltip)
            .fixed_pos(rect.min)
            .constrain(false)
            .movable(false)
            .fade_in(false)
            .interactable(true)
            .show(ui.ctx(), |ui| {
                let (card, _) = ui.allocate_exact_size(rect.size(), Sense::click());
                theme::float_in(ui.painter(), card, 10.0, theme::popup(), theme::popup_line());
                let mut y = card.top() + pad;
                let left = card.left() + pad;
                let mut title_room = inner_w;
                if changed {
                    let words = xs(theme::text()).weight(500.0).lay(ui.painter(), "Put back", 80.0);
                    let size = words.size() + vec2(12.0, 6.0);
                    let back = Rect::from_min_size(pos2(card.right() - pad - size.x, y - 1.0), size);
                    let response = ui.interact(back, ui.scope_id().with("peek put back"), Sense::click());
                    let fill = if response.hovered() { theme::popup_control_hover() } else { theme::popup_control() };
                    theme::fill(ui.painter(), back, 5.0, fill);
                    ui.painter().galley(back.min + vec2(6.0, 3.0), words, theme::text());
                    let usual = usual_chords(command);
                    let usual = if usual.is_empty() { "No keys".to_owned() } else { as_typed(&usual) };
                    if response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!("The usual keys: {usual}"))
                        .clicked()
                    {
                        reset = true;
                    }
                    title_room -= size.x + 8.0;
                }
                let used = sm(theme::text()).weight(600.0).within(ui.painter(), pos2(left, y), &title, title_room);
                if !place.is_empty() && used + 50.0 < title_room {
                    xs(theme::muted()).within(
                        ui.painter(),
                        pos2(left + used + 6.0, y + 2.0),
                        place,
                        title_room - used - 6.0,
                    );
                }
                y += 24.0;
                let field = Rect::from_min_size(pos2(left, y), vec2(inner_w, 28.0));
                theme::fill(ui.painter(), field, 7.0, theme::popup_field());
                theme::outline(
                    ui.painter(),
                    field,
                    7.0,
                    if has_error { theme::error_text() } else { theme::focus_line() },
                );
                let (shown_text, color) =
                    if text.is_empty() { ("No keys", theme::muted()) } else { (&*text, theme::text()) };
                let g = sm(color).weight(500.0).lay(ui.painter(), shown_text, inner_w - 16.0);
                ui.painter().galley(pos2(field.left() + 8.0, field.center().y - g.size().y * 0.5), g, color);
                y += 34.0;
                for (galley, color) in note_galleys {
                    let h = galley.size().y + 4.0;
                    ui.painter().galley(pos2(left, y), galley, color);
                    y += h;
                }
                xs(theme::muted()).within(
                    ui.painter(),
                    pos2(left, y + 2.0),
                    "Press keys \u{00b7} Enter saves \u{00b7} Backspace clears \u{00b7} Esc cancels",
                    inner_w,
                );
            });
        if reset {
            self.forget_shortcuts(&[command]);
            self.peek.editor = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use eframe::egui::{Modifiers, RawInput};

    fn draw_at(app: &mut App, time: f64, modifiers: Modifiers, mut events: Vec<Event>) {
        events.insert(0, Event::ModifiersChanged(modifiers));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0))),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
        app.ctx.clone().run_ui(input, |ui| app.window(ui)).textures_delta.clear();
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }
    }

    #[test]
    fn nearby_row_controls_group_into_one_strip() {
        let entry = |x: f32, y: f32, command: &'static str| Entry {
            rect: Rect::from_min_size(pos2(x, y), vec2(28.0, 28.0)),
            command,
            label: "Ctrl+X".into(),
            badge: badge_of(command),
        };
        let groups = group_entries(vec![
            entry(1100.0, 8.5, "shortcuts.open"),
            entry(1132.0, 8.5, "idea.write"),
            entry(1164.0, 8.5, "preview.toggle"),
            entry(10.0, 8.5, "sidebar.toggle"),
            entry(1100.0, 60.0, "file.save"),
        ]);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].items.len(), 1);
        assert_eq!(groups[1].items.len(), 3);
        assert_eq!(groups[2].items.len(), 1);
    }

    #[test]
    fn overlapping_strips_move_down_without_colliding() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0));
        let size = vec2(120.0, STRIP_HEIGHT);
        let a = place_strip(Rect::from_min_size(pos2(100.0, 10.0), vec2(28.0, 28.0)), size, screen, &[]);
        let b = place_strip(Rect::from_min_size(pos2(120.0, 10.0), vec2(28.0, 28.0)), size, screen, &[a]);
        assert!(!a.intersects(b));
        assert!(b.top() >= a.bottom() + 4.0);
    }

    #[test]
    fn holding_ctrl_shows_grouped_strips_without_center_sheet_and_clicking_edits_in_place() {
        let (mut app, mut wire) = fake::window();
        crate::theme::install(&app.ctx);
        draw_at(&mut app, 0.5, Modifiers::NONE, Vec::new());
        draw_at(&mut app, 1.0, Modifiers::CTRL, vec![key(Key::ControlRight, Modifiers::CTRL)]);
        draw_at(&mut app, 1.25, Modifiers::CTRL, Vec::new());
        assert!(app.reveals_keys());
        let tag = app.peek.shown.iter().find(|tag| tag.command == "sidebar.toggle").copied().expect("sidebar tag");
        let count_at_250ms = app.peek.shown.len();
        // The buttons of the heading share one horizontal strip.
        let files = app.peek.shown.iter().find(|tag| tag.command == "layout.files").copied().expect("files tag");
        let term = app.peek.shown.iter().find(|tag| tag.command == "terminal.toggle").copied().expect("terminal tag");
        assert!((files.rect.top() - term.rect.top()).abs() < 0.5);
        let hint = |command| app.peek.shown.iter().find(|tag| tag.command == command).unwrap().rect;
        let browser = hint("preview.toggle");
        let switch = hint(FOCUS_PAGE);
        let chat = hint(crate::to_box::COMMAND);
        assert!(switch.top() > browser.bottom());
        assert_eq!(switch.top(), chat.top());
        assert!(!switch.intersects(chat));
        // Holding longer does not open a center popup sheet.
        draw_at(&mut app, 1.8, Modifiers::CTRL, Vec::new());
        assert_eq!(app.peek.shown.len(), count_at_250ms);
        // Click the tag: opens editor instead of toggling the sidebar.
        let had_list = app.sees_list();
        let press = Event::PointerButton {
            pos: tag.rect.center(),
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::CTRL,
        };
        draw_at(&mut app, 1.9, Modifiers::CTRL, vec![press]);
        assert!(app.peek.is_editing() && app.writes_shortcut());
        assert_eq!(app.sees_list(), had_list);
        // Press Alt+Q and Enter to save.
        draw_at(&mut app, 2.0, Modifiers::ALT, vec![key(Key::Q, Modifiers::ALT)]);
        assert_eq!(app.peek.editor.as_ref().unwrap().text, "Alt+Q");
        draw_at(&mut app, 2.1, Modifiers::NONE, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(!app.peek.is_editing());
        assert_eq!(wire.asked("slopFactory.changeShortcuts").1["changes"][0]["rules"][0]["key"], "alt+q");
    }

    #[test]
    fn editor_shows_clash_and_laptop_warnings_and_escape_cancels() {
        let (mut app, _wire) = fake::window();
        crate::theme::install(&app.ctx);
        draw_at(&mut app, 0.5, Modifiers::NONE, Vec::new());
        draw_at(&mut app, 1.0, Modifiers::CTRL, vec![key(Key::ControlRight, Modifiers::CTRL)]);
        draw_at(&mut app, 1.25, Modifiers::CTRL, Vec::new());
        let tag = app.peek.shown.iter().find(|tag| tag.command == "sidebar.toggle").copied().expect("sidebar tag");
        let press = Event::PointerButton {
            pos: tag.rect.center(),
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::CTRL,
        };
        draw_at(&mut app, 1.3, Modifiers::CTRL, vec![press]);
        // Ctrl+N clashes with New thread.
        let clash = app.shortcut_warnings("sidebar.toggle", &read("ctrl+n").unwrap());
        assert!(clash.iter().any(|(w, c)| *c == theme::warning_text() && w.contains("New thread")));
        // Ctrl+Space gives a laptop note.
        let laptop = app.shortcut_warnings("sidebar.toggle", &read("ctrl+space").unwrap());
        assert!(laptop.iter().any(|(w, c)| *c == theme::warning_text() && w.contains("input language")));
        // Ctrl+Alt+Tab is a red Windows problem.
        let win = app.shortcut_warnings("sidebar.toggle", &read("ctrl+alt+tab").unwrap());
        assert!(win.iter().any(|(_, c)| *c == theme::error_text()));
        // Backspace clears, Escape cancels without saving.
        draw_at(&mut app, 1.4, Modifiers::NONE, vec![key(Key::Backspace, Modifiers::NONE)]);
        assert_eq!(app.peek.editor.as_ref().unwrap().text, "");
        draw_at(&mut app, 1.5, Modifiers::NONE, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(!app.peek.is_editing());
    }
}
