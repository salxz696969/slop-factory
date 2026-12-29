//! Hold Ctrl to see the shortcut of every control on screen, hold a moment longer for the rest, and click any tag to
//! change its keys in place.

use crate::app::App;
use crate::commands::{ACTIONS, Action, Part, find};
use crate::keys::{Chord, as_typed, names, read};
use crate::log::Area;
use crate::pages::Sheet;
use crate::shortcuts::{Clash, is_held, usual_chords};
use crate::theme::{self, ERROR_TEXT, MUTED, TEXT, WARNING_TEXT, sm, xs};
use eframe::egui::{self, Color32, Event, Id, Key, Order, PointerButton, Rect, Response, Sense, Ui, pos2, vec2};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

const EDITOR_WIDTH: f32 = 280.0;
const TAG_HEIGHT: f32 = 20.0;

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
    /// Tags and sheet rows drawn in the last picture, hit-tested on a primary press.
    shown: Vec<Tag>,
    /// Small in-place editor opened by clicking a tag or sheet row.
    editor: Option<Editor>,
    /// Cached `webview::held_elsewhere` results by `chord.text()`.
    held: RefCell<HashMap<String, bool>>,
}

/// Records a control for the hold-Ctrl overlay and attaches its tooltip with keys.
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

/// Places a tag below `control` (or above when near the bottom edge), shifting away from earlier tags.
fn place_tag(control: Rect, size: egui::Vec2, screen: Rect, placed: &[Rect]) -> Rect {
    let x = (control.center().x - size.x * 0.5).clamp(screen.left() + 6.0, (screen.right() - size.x - 6.0).max(6.0));
    let above = control.bottom() + 4.0 + size.y > screen.bottom() - 4.0;
    let y = if above {
        (control.top() - size.y - 4.0).max(screen.top() + 4.0)
    } else {
        (control.bottom() + 4.0).max(screen.top() + 4.0)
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
                out.push((problem, ERROR_TEXT));
            }
        }
        let clash_words = |clash: &Clash| {
            let who = if clash.wins { "This action gets it." } else { "That one gets it." };
            (format!("{} is also for \"{}\". {who}", clash.keys, clash.other), WARNING_TEXT)
        };
        out.extend(self.shortcuts.clashes_for(id, chords).iter().map(clash_words));
        for chord in chords {
            if self.peek.is_held_elsewhere(chord) {
                let label = chord.label();
                let words = format!("{label} is held by Windows or another program, so it may not reach this window.");
                out.push((words, WARNING_TEXT));
            }
            if let Some(note) = chord.laptop_note() {
                out.push((note, WARNING_TEXT));
            }
        }
        out
    }

    /// Draws the hold-Ctrl tags, the off-screen shortcut sheet (after 0.6 s), or the in-place shortcut editor.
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
        let spots = self.peek.spots.borrow().clone();
        let screen = ui.ctx().content_rect();
        let mut seen = HashSet::new();
        let mut placed = Vec::new();
        let mut shown = Vec::new();
        let measure = ui.painter().clone();
        for spot in spots {
            if !screen.intersects(spot.rect) || !seen.insert(spot.command) {
                continue;
            }
            let label = self.shortcuts.label(spot.command);
            if label.is_empty() {
                continue;
            }
            let words = xs(theme::KEYS_LIT).weight(500.0).lay(&measure, &label, 160.0);
            let size = vec2((words.size().x + 12.0).max(24.0), TAG_HEIGHT);
            let rect = place_tag(spot.rect, size, screen, &placed);
            placed.push(rect);
            shown.push(Tag { rect, command: spot.command });
            let tip = self.action_label(spot.command);
            egui::Area::new(Id::unique(("peek tag", spot.command)))
                .order(Order::Tooltip)
                .fixed_pos(rect.min)
                .constrain(false)
                .movable(false)
                .fade_in(false)
                .interactable(true)
                .show(ui.ctx(), |ui| {
                    let (tag_rect, response) = ui.allocate_exact_size(rect.size(), Sense::click());
                    let hovered = response.hovered();
                    let fill = if hovered { theme::POPUP_CONTROL_HOVER } else { theme::POPUP };
                    let border = if hovered { theme::FOCUS } else { theme::POPUP_LINE };
                    theme::float_in(ui.painter(), tag_rect, 5.0, fill, border);
                    let galley = xs(theme::KEYS_LIT).weight(500.0).lay(ui.painter(), &label, 160.0);
                    ui.painter().galley(tag_rect.center() - galley.size() / 2.0, galley, theme::KEYS_LIT);
                    response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!("{tip}\nClick to change shortcut"));
                });
        }
        if self.reveals_sheet() {
            self.peek_sheet(ui, area, &seen, &mut shown);
        }
        self.peek.shown = shown;
    }

    fn action_label(&self, command: &str) -> String {
        find(command).map_or_else(|| command.to_owned(), |action| self.action_name(action))
    }

    fn place_fits(&self, ui: &Ui, place: &str) -> bool {
        match place {
            "" => true,
            "on the usage page" => self.sheet == Some(Sheet::Usage),
            "in a page of the browser" => self.browser_shown(),
            "in the file editor" => self.focused_editor(),
            "in the terminal" => self.terminals.shown && self.area == Area::Terminal,
            "in the message box" => self.holds_now(ui, "composerFocus", false),
            "with an empty message box" => self.is_box_empty(ui.ctx()),
            _ => true,
        }
    }

    /// Actions that work here and have keys, but have no control on screen.
    fn off_screen_actions(&self, ui: &Ui, on_screen: &HashSet<&'static str>) -> Vec<(Part, Vec<&'static Action>)> {
        let mut groups = Vec::new();
        for part in Part::ALL {
            let items: Vec<&'static Action> = ACTIONS
                .iter()
                .filter(|action| {
                    action.part == part
                        && !on_screen.contains(action.id)
                        && !self.shortcuts.label(action.id).is_empty()
                        && self.place_fits(ui, self.shortcuts.place(action.id))
                        && self.why_not(action.id).is_none()
                })
                .collect();
            if !items.is_empty() {
                groups.push((part, items));
            }
        }
        groups
    }

    fn peek_sheet(&self, ui: &Ui, area: Rect, on_screen: &HashSet<&'static str>, shown: &mut Vec<Tag>) {
        let groups = self.off_screen_actions(ui, on_screen);
        if groups.is_empty() {
            return;
        }
        let cols = if area.width() >= 680.0 { 2 } else { 1 };
        let width = (area.width() - 96.0).clamp(320.0, if cols == 2 { 720.0 } else { 420.0 });
        let max_height = (area.height() - 180.0).clamp(180.0, 560.0);
        let pad = 16.0;
        let col_gap = 20.0;
        let col_width = (width - pad * 2.0 - if cols == 2 { col_gap } else { 0.0 }) / cols as f32;
        let head_h = 26.0;
        let row_h = 22.0;
        let group_h = |items: &[&Action]| 22.0 + items.len() as f32 * row_h + 10.0;
        let (left_groups, right_groups) = if cols == 2 {
            let total: f32 = groups.iter().map(|(_, items)| group_h(items)).sum();
            let mut left_h = 0.0;
            let mut split = groups.len();
            for (index, (_, items)) in groups.iter().enumerate() {
                let h = group_h(items);
                if left_h > 0.0 && left_h + h * 0.5 > total * 0.5 {
                    split = index;
                    break;
                }
                left_h += h;
            }
            (&groups[..split], &groups[split..])
        } else {
            (&groups[..], &groups[0..0])
        };
        let col_height = |list: &[(Part, Vec<&Action>)]| list.iter().map(|(_, items)| group_h(items)).sum::<f32>();
        let body_h = col_height(left_groups).max(col_height(right_groups));
        let height = (pad * 2.0 + head_h + body_h).min(max_height);
        let rect = Rect::from_center_size(area.center(), vec2(width, height));
        egui::Area::new(Id::unique("peek sheet"))
            .order(Order::Tooltip)
            .fixed_pos(rect.min)
            .constrain(false)
            .movable(false)
            .fade_in(false)
            .interactable(true)
            .show(ui.ctx(), |ui| {
                let (box_rect, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
                theme::float_in(ui.painter(), box_rect, 12.0, theme::POPUP, theme::POPUP_LINE);
                let title_at = pos2(box_rect.left() + pad, box_rect.top() + pad - 2.0);
                sm(TEXT).weight(600.0).at(ui.painter(), title_at, "More shortcuts");
                let hint = "Click any shortcut to change it";
                let hint_g = xs(MUTED).lay(ui.painter(), hint, width - 160.0);
                ui.painter().galley(pos2(box_rect.right() - pad - hint_g.size().x, title_at.y + 3.0), hint_g, MUTED);
                let body_top = box_rect.top() + pad + head_h;
                theme::rule(ui.painter(), box_rect.left() + pad, box_rect.right() - pad, body_top - 6.0, theme::BORDER);
                let mut draw_col = |x: f32, list: &[(Part, Vec<&Action>)]| {
                    let mut y = body_top;
                    for (part, items) in list {
                        if y + 22.0 > box_rect.bottom() - pad {
                            break;
                        }
                        xs(MUTED).weight(600.0).at(ui.painter(), pos2(x, y + 2.0), part.name());
                        y += 22.0;
                        for action in items {
                            if y + row_h > box_rect.bottom() - pad {
                                break;
                            }
                            let row = Rect::from_min_size(pos2(x - 6.0, y), vec2(col_width + 12.0, row_h));
                            let row_id = ui.scope_id().with(("sheet row", action.id));
                            let response = ui.interact(row, row_id, Sense::click());
                            if response.hovered() {
                                theme::fill(ui.painter(), row, 5.0, theme::HOVER);
                            }
                            let keys = self.shortcuts.label(action.id);
                            let keys_g = xs(theme::KEYS_LIT).weight(500.0).lay(ui.painter(), &keys, 120.0);
                            let keys_w = keys_g.size().x;
                            let name = self.action_name(action);
                            let name_room = (col_width - keys_w - 12.0).max(40.0);
                            xs(TEXT).within(ui.painter(), pos2(x, y + 3.0), &name, name_room);
                            ui.painter().galley(
                                pos2(x + col_width - keys_w, y + (row_h - keys_g.size().y) * 0.5),
                                keys_g,
                                theme::KEYS_LIT,
                            );
                            response.on_hover_cursor(egui::CursorIcon::PointingHand);
                            shown.push(Tag { rect: row, command: action.id });
                            y += row_h;
                        }
                        y += 10.0;
                    }
                };
                draw_col(box_rect.left() + pad, left_groups);
                if cols == 2 {
                    draw_col(box_rect.left() + pad + col_width + col_gap, right_groups);
                }
            });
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
            Some(problem) => vec![(problem.clone(), ERROR_TEXT)],
            None => match read(&text) {
                Ok(chords) => self.shortcut_warnings(command, &chords),
                Err(problem) => vec![(problem, ERROR_TEXT)],
            },
        };
        let has_error = warnings.iter().any(|(_, color)| *color == ERROR_TEXT);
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
                theme::float_in(ui.painter(), card, 10.0, theme::POPUP, theme::POPUP_LINE);
                let mut y = card.top() + pad;
                let left = card.left() + pad;
                let mut title_room = inner_w;
                if changed {
                    let words = xs(TEXT).weight(500.0).lay(ui.painter(), "Put back", 80.0);
                    let size = words.size() + vec2(12.0, 6.0);
                    let back = Rect::from_min_size(pos2(card.right() - pad - size.x, y - 1.0), size);
                    let response = ui.interact(back, ui.scope_id().with("peek put back"), Sense::click());
                    let fill = if response.hovered() { theme::POPUP_CONTROL_HOVER } else { theme::POPUP_CONTROL };
                    theme::fill(ui.painter(), back, 5.0, fill);
                    ui.painter().galley(back.min + vec2(6.0, 3.0), words, TEXT);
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
                let used = sm(TEXT).weight(600.0).within(ui.painter(), pos2(left, y), &title, title_room);
                if !place.is_empty() && used + 50.0 < title_room {
                    xs(MUTED).within(ui.painter(), pos2(left + used + 6.0, y + 2.0), place, title_room - used - 6.0);
                }
                y += 24.0;
                let field = Rect::from_min_size(pos2(left, y), vec2(inner_w, 28.0));
                theme::fill(ui.painter(), field, 7.0, theme::POPUP_FIELD);
                theme::outline(ui.painter(), field, 7.0, if has_error { ERROR_TEXT } else { theme::FOCUS });
                let (shown_text, color) = if text.is_empty() { ("No keys", MUTED) } else { (&*text, TEXT) };
                let g = sm(color).weight(500.0).lay(ui.painter(), shown_text, inner_w - 16.0);
                ui.painter().galley(pos2(field.left() + 8.0, field.center().y - g.size().y * 0.5), g, color);
                y += 34.0;
                for (galley, color) in note_galleys {
                    let h = galley.size().y + 4.0;
                    ui.painter().galley(pos2(left, y), galley, color);
                    y += h;
                }
                xs(MUTED).within(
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
    fn overlapping_tags_move_down_without_colliding() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0));
        let size = vec2(60.0, TAG_HEIGHT);
        let a = place_tag(Rect::from_min_size(pos2(100.0, 10.0), vec2(28.0, 28.0)), size, screen, &[]);
        let b = place_tag(Rect::from_min_size(pos2(120.0, 10.0), vec2(28.0, 28.0)), size, screen, &[a]);
        assert!(!a.intersects(b));
        assert!(b.top() >= a.bottom() + 4.0);
    }

    #[test]
    fn holding_ctrl_shows_tags_then_sheet_and_clicking_tag_edits_in_place() {
        let (mut app, mut wire) = fake::window();
        crate::theme::install(&app.ctx);
        draw_at(&mut app, 0.5, Modifiers::NONE, Vec::new());
        draw_at(&mut app, 1.0, Modifiers::CTRL, vec![key(Key::ControlLeft, Modifiers::CTRL)]);
        draw_at(&mut app, 1.25, Modifiers::CTRL, Vec::new());
        assert!(app.reveals_keys() && !app.reveals_sheet());
        let tag = app.peek.shown.iter().find(|tag| tag.command == "sidebar.toggle").copied().expect("sidebar tag");
        draw_at(&mut app, 1.65, Modifiers::CTRL, Vec::new());
        assert!(app.reveals_sheet());
        assert!(app.peek.shown.len() > 5);
        // Click the tag: opens editor instead of toggling the sidebar.
        let had_list = app.sees_list();
        let press = Event::PointerButton {
            pos: tag.rect.center(),
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::CTRL,
        };
        draw_at(&mut app, 1.7, Modifiers::CTRL, vec![press]);
        assert!(app.peek.is_editing() && app.writes_shortcut());
        assert_eq!(app.sees_list(), had_list);
        // Press Alt+Q and Enter to save.
        draw_at(&mut app, 1.8, Modifiers::ALT, vec![key(Key::Q, Modifiers::ALT)]);
        assert_eq!(app.peek.editor.as_ref().unwrap().text, "Alt+Q");
        draw_at(&mut app, 1.9, Modifiers::NONE, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(!app.peek.is_editing());
        assert_eq!(wire.asked("slopFactory.changeShortcuts").1["changes"][0]["rules"][0]["key"], "alt+q");
    }

    #[test]
    fn editor_shows_clash_and_laptop_warnings_and_escape_cancels() {
        let (mut app, _wire) = fake::window();
        crate::theme::install(&app.ctx);
        draw_at(&mut app, 0.5, Modifiers::NONE, Vec::new());
        draw_at(&mut app, 1.0, Modifiers::CTRL, vec![key(Key::ControlLeft, Modifiers::CTRL)]);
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
        assert!(clash.iter().any(|(w, c)| *c == WARNING_TEXT && w.contains("New thread")));
        // Ctrl+Space gives a laptop note.
        let laptop = app.shortcut_warnings("sidebar.toggle", &read("ctrl+space").unwrap());
        assert!(laptop.iter().any(|(w, c)| *c == WARNING_TEXT && w.contains("input language")));
        // Ctrl+Alt+Tab is a red Windows problem.
        let win = app.shortcut_warnings("sidebar.toggle", &read("ctrl+alt+tab").unwrap());
        assert!(win.iter().any(|(_, c)| *c == ERROR_TEXT));
        // Backspace clears, Escape cancels without saving.
        draw_at(&mut app, 1.4, Modifiers::NONE, vec![key(Key::Backspace, Modifiers::NONE)]);
        assert_eq!(app.peek.editor.as_ref().unwrap().text, "");
        draw_at(&mut app, 1.5, Modifiers::NONE, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(!app.peek.is_editing());
    }
}
