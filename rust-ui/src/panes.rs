//! Which terminals stand together: each group fills the strip with up to four of them, side by side or
//! one over the other, and the list at the right edge shows all groups.

use crate::app::App;
use crate::bar::{icon_button, tab_cross};
use crate::terminal::name_of;
use crate::theme::{self, Icon, MUTED, TEXT, icons, tint, xs};
use eframe::egui::{self, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};

const MOST: usize = 4;
const LIST: f32 = 144.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub ids: Vec<String>,
    /// One over the other instead of side by side.
    #[serde(default)]
    pub stacked: bool,
}

/// What the person asked for with a button or a key.
#[derive(Clone, Copy, PartialEq)]
pub enum Wish {
    Split { stacked: bool },
    New,
    Close,
    Hide,
    Step(isize),
}

/// Takes out terminals that are gone, and gives each new one a group of its own.
pub fn settle(groups: &mut Vec<Group>, there: &[String]) {
    for group in groups.iter_mut() {
        group.ids.retain(|id| there.contains(id));
    }
    groups.retain(|group| !group.ids.is_empty());
    for id in there {
        if !groups.iter().any(|group| group.ids.contains(id)) {
            groups.push(Group { ids: vec![id.clone()], stacked: false });
        }
    }
}

/// Puts a new terminal beside `active`. A full group takes no more.
pub fn split(groups: &mut [Group], active: &str, new: &str, stacked: bool) -> bool {
    let Some(group) = groups.iter_mut().find(|group| group.ids.iter().any(|id| id == active)) else { return false };
    if group.ids.len() >= MOST {
        return false;
    }
    let place = group.ids.iter().position(|id| id == active).map_or(0, |place| place + 1);
    group.ids.insert(place, new.to_owned());
    group.stacked = stacked;
    true
}

/// The terminal that is left beside one that closes: the one before it, or else the one after.
pub fn beside(groups: &[Group], id: &str) -> Option<String> {
    let group = groups.iter().find(|group| group.ids.iter().any(|known| known == id))?;
    let place = group.ids.iter().position(|known| known == id)?;
    group.ids.get(place.wrapping_sub(1)).or(group.ids.get(place + 1)).cloned()
}

/// The parts of the strip for the terminals of a group.
pub fn parts(area: Rect, count: usize, stacked: bool) -> Vec<Rect> {
    let count = count.max(1);
    let size = if stacked {
        vec2(area.width(), area.height() / count as f32)
    } else {
        vec2(area.width() / count as f32, area.height())
    };
    let step = if stacked { vec2(0.0, size.y) } else { vec2(size.x, 0.0) };
    (0..count).map(|place| Rect::from_min_size(area.min + step * place as f32, size)).collect()
}

const BUTTONS: [(&str, Icon, Wish); 5] = [
    ("Split Terminal Horizontally (Ctrl+D)", icons::SQUARE_SPLIT_HORIZONTAL, Wish::Split { stacked: false }),
    ("Split Terminal Vertically (Ctrl+Shift+D)", icons::SQUARE_SPLIT_VERTICAL, Wish::Split { stacked: true }),
    ("New Terminal (Ctrl+N)", icons::PLUS, Wish::New),
    ("Close Terminal (Ctrl+W)", icons::TRASH_2, Wish::Close),
    ("Hide Terminal (Ctrl+J)", icons::X, Wish::Hide),
];

fn buttons(ui: &Ui, right: f32, top: f32, lines: bool) -> Option<Wish> {
    let mut wish = None;
    for (place, (name, icon, it)) in BUTTONS.into_iter().enumerate() {
        let left = right - (BUTTONS.len() - place) as f32 * 22.0;
        let rect = Rect::from_min_size(pos2(left, top), vec2(21.0, 21.0));
        if icon_button(ui, rect, name, icon, 13.0, TEXT).on_hover_text(name).clicked() {
            wish = Some(it);
        }
        if lines && place > 0 {
            let line = Rect::from_min_size(pos2(left - 1.0, top + 2.5), vec2(1.0, 16.0));
            theme::fill(ui.painter(), line, 0.0, tint(theme::BORDER, 0.8));
        }
    }
    wish
}

/// The buttons over the only terminal.
pub fn toolbar(ui: &Ui, area: Rect) -> Option<Wish> {
    let bar = Rect::from_min_size(pos2(area.right() - 119.0, area.top() + 9.0), vec2(111.0, 23.0));
    // The gray of the terminal is behind them, so that no words of it run through.
    theme::fill(ui.painter(), bar, 6.0, theme::SURFACE);
    theme::outline(ui.painter(), bar, 6.0, theme::EDGE);
    buttons(ui, bar.right(), bar.top() + 1.0, true)
}

/// The list takes its room from the terminals once there is more than one.
pub fn with_list(area: Rect, count: usize) -> (Rect, Option<Rect>) {
    if count < 2 {
        return (area, None);
    }
    let (panes, list) = area.split_left_right_at_x(area.right() - LIST);
    (panes.with_max_x(panes.right() - 6.0), Some(list))
}

impl App {
    /// The groups with their terminals. Gives what was asked for, and the terminal that was clicked or
    /// whose cross was.
    pub fn terminal_list(&self, ui: &mut Ui, area: Rect, groups: &[Group], active: &str) -> (Option<Wish>, Click) {
        theme::fill(ui.painter(), area.with_max_x(area.left() + 1.0), 0.0, theme::EDGE);
        // The list has the tabs of the terminals, so its head and its open one look like those of the second bar.
        let shades = self.shades();
        let head = Rect::from_min_max(area.min + vec2(1.0, 0.0), pos2(area.right(), area.top() + 24.0));
        theme::fill(ui.painter(), head, 0.0, shades.band);
        theme::rule(ui.painter(), head.left(), head.right(), head.bottom() - 1.0, shades.band_line);
        let wish = buttons(ui, area.right() - 2.0, area.top() + 1.0, false);
        let mut click = Click::None;
        let inner = Rect::from_min_max(area.min + vec2(5.0, 24.0), area.max - vec2(5.0, 1.0));
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        let named = groups.len() > 1 || groups.iter().any(|group| group.ids.len() > 1);
        egui::ScrollArea::vertical().id_salt("terminals").auto_shrink(false).show(&mut inside, |ui| {
            ui.add_space(3.0);
            for group in groups {
                if named {
                    let (icon, name) = match (group.ids.len(), group.stacked) {
                        (1, _) => (icons::SQUARE, "Single"),
                        (_, true) => (icons::SQUARE_SPLIT_VERTICAL, "Stacked"),
                        (_, false) => (icons::SQUARE_SPLIT_HORIZONTAL, "Side by side"),
                    };
                    let (row, response) = ui.allocate_exact_size(vec2(inner.width(), 22.0), Sense::click());
                    let on = group.ids.iter().any(|id| id == active);
                    let color = if on || response.hovered() { TEXT } else { MUTED };
                    if on || response.hovered() {
                        theme::fill(ui.painter(), row, 4.0, tint(theme::HOVER, if on { 0.5 } else { 0.4 }));
                    }
                    icon.at(ui.painter(), row.min + vec2(6.0, 5.0), 12.0, color);
                    xs(color).size(11.0, 16.0).at(ui.painter(), row.min + vec2(22.0, 3.0), name);
                    let count = xs(MUTED).size(10.0, 14.0).lay(ui.painter(), &group.ids.len().to_string(), 20.0);
                    let at = pos2(row.right() - 6.0 - count.size().x, row.top() + 4.0);
                    ui.painter().galley(at, count, MUTED);
                    if !on && response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        click = Click::Show(group.ids[0].clone());
                    }
                }
                for id in &group.ids {
                    let (space, response) = ui.allocate_exact_size(vec2(inner.width(), 26.0), Sense::click());
                    let row = space.with_max_y(space.bottom() - 2.0);
                    let (on, near) = (id == active, ui.rect_contains_pointer(row));
                    if on || near {
                        let color = if on { shades.front } else { tint(theme::HOVER, 0.6) };
                        theme::fill(ui.painter(), row, 8.0, color);
                    }
                    let color = if on || near { TEXT } else { MUTED };
                    let label = name_of(&self.terminals, id);
                    icons::SQUARE_TERMINAL.at(ui.painter(), row.min + vec2(6.0, 6.0), 12.0, color);
                    xs(color).within(ui.painter(), row.min + vec2(22.0, 4.0), &label, row.width() - 52.0);
                    let name = format!("Close {label}");
                    if tab_cross(ui, row, id, &name, color).on_hover_text(&name).clicked() {
                        click = Click::Close(id.clone());
                    }
                    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if click == Click::None && response.clicked() {
                        click = Click::Show(id.clone());
                    }
                }
            }
        });
        (wish, click)
    }

    /// The keys that mean something else while a terminal has the keyboard.
    pub fn terminal_keys(&mut self, ui: &Ui) {
        if !self.terminals.shown || !self.terminals.has_keyboard {
            return;
        }
        let ctrl = Modifiers::CTRL;
        let keys = [
            (ctrl | Modifiers::SHIFT, Key::D, Wish::Split { stacked: true }),
            (ctrl, Key::D, Wish::Split { stacked: false }),
            (ctrl, Key::N, Wish::New),
            (ctrl, Key::W, Wish::Close),
            (ctrl | Modifiers::ALT, Key::OpenBracket, Wish::Step(-1)),
            (ctrl | Modifiers::ALT, Key::CloseBracket, Wish::Step(1)),
        ];
        let wish = ui.input_mut(|input| {
            keys.into_iter().find_map(|(modifiers, key, wish)| {
                let hit = |event: &egui::Event| {
                    matches!(event, egui::Event::Key { key: it, pressed: true, modifiers: held, .. }
                        if *it == key && held.ctrl && held.shift == modifiers.shift && held.alt == modifiers.alt)
                };
                let count = input.events.len();
                input.events.retain(|event| !hit(event));
                (input.events.len() != count).then_some(wish)
            })
        });
        self.terminals.wish = self.terminals.wish.or(wish);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    None,
    Show(String),
    Close(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(ids: &[&str], stacked: bool) -> Group {
        Group { ids: ids.iter().map(|id| (*id).to_owned()).collect(), stacked }
    }

    #[test]
    fn a_new_terminal_stands_beside_the_active_one() {
        let mut groups = vec![group(&["a", "b"], false), group(&["c"], false)];
        assert!(split(&mut groups, "a", "d", true));
        assert_eq!(groups[0], group(&["a", "d", "b"], true));
        assert!(split(&mut groups, "b", "e", true));
        assert!(!split(&mut groups, "b", "f", true));
        assert!(!split(&mut groups, "gone", "f", true));
        assert_eq!(beside(&groups, "d").as_deref(), Some("a"));
        assert_eq!(beside(&groups, "a").as_deref(), Some("d"));
        assert_eq!(beside(&groups, "c"), None);
    }

    #[test]
    fn groups_follow_the_terminals_that_are_there() {
        let mut groups = vec![group(&["a", "b"], true), group(&["c"], false)];
        settle(&mut groups, &["b".into(), "x".into()]);
        assert_eq!(groups, [group(&["b"], true), group(&["x"], false)]);
    }

    #[test]
    fn the_cross_at_the_right_of_a_terminal_closes_and_does_not_show_it() {
        let (app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let groups = [group(&["term-1"], false), group(&["term-2"], false)];
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(LIST, 300.0));
        // The second group has its heading at 74 and its terminal at 99.
        let click = |x: f32| {
            let at = pos2(x, 116.0);
            let mut found = Vec::new();
            for step in 0..4 {
                let button = egui::PointerButton::Primary;
                let pressed = step == 2;
                let event = match step {
                    0 | 1 => egui::Event::PointerMoved(at),
                    _ => egui::Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE },
                };
                let input = egui::RawInput { events: vec![event], ..Default::default() };
                let ctx = app.ctx.clone();
                let draw = |ui: &mut Ui| found.push(app.terminal_list(ui, area, &groups, "term-1").1);
                ctx.run_ui(input, draw).textures_delta.clear();
            }
            found.retain(|click| *click != Click::None);
            found
        };
        assert_eq!(click(LIST - 5.0 - 12.0), [Click::Close("term-2".into())]);
        assert_eq!(click(14.0), [Click::Show("term-2".into())], "the icon is no cross");
    }

    #[test]
    fn terminals_share_the_strip() {
        let area = Rect::from_min_size(pos2(0.0, 10.0), vec2(300.0, 90.0));
        let beside = parts(area, 3, false);
        assert_eq!(beside[2], Rect::from_min_size(pos2(200.0, 10.0), vec2(100.0, 90.0)));
        let stacked = parts(area, 3, true);
        assert_eq!(stacked[1], Rect::from_min_size(pos2(0.0, 40.0), vec2(300.0, 30.0)));
        assert_eq!(with_list(area, 1), (area, None));
    }
}
