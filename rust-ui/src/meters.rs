//! How full and busy the computer is, in the bottom bar: a few parts of one kind, each with a small upright bar.

use crate::app::App;
use crate::theme::{self, Icon, MUTED, TEXT, icons, rgb, tint, xs};
use eframe::egui::{self, Color32, Painter, Rect, Sense, Ui, pos2, vec2};
use serde_json::Value;

/// From how many percent on a bar has its color, and one step further the next.
const STEPS: [(f64, Color32); 4] =
    [(0.0, theme::SUCCESS), (60.0, rgb(0xfdc700)), (80.0, rgb(0xff8904)), (90.0, theme::ERROR)];
/// A color goes back only so many points below its step, so that it does not flicker.
const BACK: f64 = 3.0;

const ICON: f32 = 15.0;
const BAR: egui::Vec2 = vec2(5.0, 16.0);
const INSIDE: f32 = 5.0;
const WORD: f32 = 3.4;
const BETWEEN: f32 = 16.0;

/// A share from 0 to 1, and which of the `STEPS` it is on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    share: f64,
    step: usize,
}

impl Load {
    fn after(before: Option<Load>, share: f64) -> Self {
        let share = share.clamp(0.0, 1.0);
        let percent = (share * 100.0).round();
        let reached = |back: f64| STEPS.iter().rposition(|(from, _)| percent > from - back).unwrap_or(0);
        // The percent is a whole number, so half a point less is the step itself.
        let step = before.map_or(0, |before| before.step).min(reached(BACK)).max(reached(0.5));
        Self { share, step }
    }

    fn color(self) -> Color32 {
        STEPS[self.step].1
    }

    fn is_full(self) -> bool {
        self.step + 1 == STEPS.len()
    }

    fn percent(self) -> String {
        format!("{:.0}%", self.share * 100.0)
    }
}

/// The last answer of the server.
#[derive(Clone, Default)]
pub struct Host {
    pub free: f64,
    pub total: f64,
    ram: Option<Load>,
    cpu: Option<Load>,
}

impl Host {
    pub fn after(before: &Host, answer: &Value) -> Self {
        let number = |name: &str| answer[name].as_f64();
        let (free, total) = (number("availableMemoryBytes").unwrap_or(0.0), number("totalMemoryBytes").unwrap_or(0.0));
        Self {
            free,
            total,
            ram: (total > 0.0).then(|| Load::after(before.ram, (total - free) / total)),
            cpu: number("cpuUtilization").map(|share| Load::after(before.cpu, share)),
        }
    }
}

fn gigabytes(bytes: f64) -> String {
    format!("{:.1}", bytes / f64::from(1 << 30))
}

/// The same text with the widest digits.
fn widest(text: &str) -> String {
    text.chars().map(|sign| if sign.is_ascii_digit() { '8' } else { sign }).collect()
}

/// One part of the bar. Each text has the widest one it usually is, so that the parts after it stay where they are.
struct Meter {
    icon: Icon,
    name: &'static str,
    fill: f64,
    color: Color32,
    is_full: bool,
    number: String,
    /// What stands behind the number only moves for a longer one than this.
    number_usual: String,
    number_room: String,
    /// What belongs to the number and stays with it.
    unit: String,
    unit_room: &'static str,
    /// What gives way first.
    more: String,
    more_room: String,
    about: String,
}

impl Meter {
    fn of(icon: Icon, name: &'static str, load: Load) -> Self {
        Self {
            icon,
            name,
            fill: load.share,
            color: load.color(),
            is_full: load.is_full(),
            number: load.percent(),
            number_usual: "88%".into(),
            number_room: "100%".into(),
            unit: String::new(),
            unit_room: "",
            more: String::new(),
            more_room: String::new(),
            about: format!("{name}: {} in use", load.percent()),
        }
    }

    /// Draws it from `left` on, and gives how wide it is. An invisible painter only measures.
    fn draw(&self, painter: &Painter, left: f32, line: f32, room: Room) -> f32 {
        let alarm = |quiet| if self.is_full { theme::ERROR_TEXT } else { quiet };
        let mut x = left;
        let middle = Icon::settled(painter, pos2(x + ICON / 2.0, line + 8.0), ICON);
        self.icon.draw(painter, middle, ICON, alarm(MUTED));
        x += ICON + INSIDE;
        if room.names {
            x += xs(TEXT).weight(500.0).at(painter, pos2(x, line), self.name) + INSIDE;
        }
        upright(painter, pos2(x, line), self.fill, self.color);
        x += BAR.x + INSIDE;
        let strong = xs(alarm(TEXT)).weight(600.0);
        let quiet = xs(MUTED).weight(500.0);
        let width = |style: theme::Type, text: &str| style.lay(painter, text, f32::INFINITY).size().x;
        let begin = x;
        let mut end = begin + width(strong, &self.number_room);
        x += strong.at(painter, pos2(x, line), &self.number);
        if !self.unit_room.is_empty() {
            end += WORD + width(quiet, self.unit_room);
            x += WORD + quiet.at(painter, pos2(x + WORD, line), &self.unit);
        }
        if room.more && !self.more.is_empty() {
            let after = x.max(begin + width(strong, &self.number_usual)) + WORD;
            x = after + quiet.at(painter, pos2(after, line), &self.more);
            end += WORD + width(quiet, &self.more_room);
        }
        end.max(x) - left
    }
}

/// A bar that fills from below.
fn upright(painter: &Painter, at: egui::Pos2, share: f64, color: Color32) {
    use egui::emath::GuiRounding as _;
    let track = Rect::from_min_size(at.round_to_pixels(painter.pixels_per_point()), BAR);
    let round = BAR.x / 2.0;
    painter.rect_filled(track, round, tint(MUTED, 0.25));
    if share > 0.0 {
        let high = (BAR.y * share as f32).max(2.0);
        // Below its own width it is the end of the track.
        let fill = track.with_min_y(track.bottom() - high.max(BAR.x));
        let seen = track.with_min_y(track.bottom() - high).expand2(vec2(1.0, 0.0));
        painter.with_clip_rect(seen.intersect(painter.clip_rect())).rect_filled(fill, round, color);
    }
}

/// What there is room for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Room {
    more: bool,
    names: bool,
    parts: usize,
}

/// Leaves out, in this order, what stands behind the numbers, the names, and the last parts, until `width` is no more than
/// `most`. The first two parts always stay.
fn room_for(parts: usize, most: f32, width: impl Fn(Room) -> f32) -> Room {
    let first = [(true, true), (false, true), (false, false)].map(|(more, names)| Room { more, names, parts });
    let fewer = (parts.min(2)..parts).rev().map(|parts| Room { more: false, names: false, parts });
    let smallest = Room { more: false, names: false, parts: parts.min(2) };
    first.into_iter().chain(fewer).find(|room| width(*room) <= most).unwrap_or(smallest)
}

impl Host {
    fn meters(&self) -> Vec<Meter> {
        let ram = self.ram.map(|load| {
            let (used, total) = (gigabytes(self.total - self.free), gigabytes(self.total));
            let about = format!("RAM: {used} of {total} GB in use");
            let more = format!("of {total} GB");
            Meter {
                number_usual: widest(&total),
                number_room: widest(&total),
                number: used,
                more_room: more.clone(),
                more,
                about,
                ..Meter::of(icons::MEMORY_STICK, "RAM", load)
            }
        });
        let cpu = self.cpu.map(|load| Meter::of(icons::CPU, "CPU", load));
        [ram, cpu].into_iter().flatten().collect()
    }
}

impl App {
    /// Draws the parts at the left end of the bottom bar, and gives where they end. All of them are one button for the list of
    /// what uses the memory.
    pub fn meters(&mut self, ui: &mut Ui, left: f32, line: f32, most_right: f32) -> f32 {
        let mut meters = self.host.meters();
        if meters.is_empty() {
            return left;
        }
        let lit = self.shades().band.blend(theme::HOVER);
        for meter in &mut meters {
            meter.color = theme::readable(meter.color, lit, theme::FOR_ICONS);
        }
        let painter = &ui.painter().clone();
        let mut unseen = painter.clone();
        unseen.set_invisible();
        let wide = |room: Room| {
            let parts = meters[..room.parts].iter().map(|meter| meter.draw(&unseen, 0.0, line, room));
            parts.sum::<f32>() + BETWEEN * (room.parts - 1) as f32
        };
        let first = left + 8.0;
        let room = room_for(meters.len(), most_right - 8.0 - first, wide);
        let behind = painter.add(egui::Shape::Noop);
        let mut x = first;
        let mouse = ui.input(|input| input.pointer.hover_pos());
        let mut about = meters[0].about.as_str();
        for meter in &meters[..room.parts] {
            if mouse.is_some_and(|mouse| mouse.x >= x - BETWEEN / 2.0) {
                about = &meter.about;
            }
            x += meter.draw(painter, x, line, room) + BETWEEN;
        }
        let end = x - BETWEEN + 8.0;
        let button = Rect::from_min_max(pos2(left, line - 5.0), pos2(end, line + 21.0));
        let response = ui.interact(button, ui.scope_id().with("memory"), Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, "What uses the memory"));
        let mut response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if !self.memory.is_open() {
            response = response.on_hover_text(about);
        }
        self.memory_menu(&response);
        if response.hovered() || self.memory.is_open() {
            painter.set(behind, egui::Shape::rect_filled(button, 8.0, theme::HOVER));
        }
        end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_begins_at_its_step_and_ends_three_points_below() {
        let mut load = None;
        let mut step = |percent: f64| {
            load = Some(Load::after(load, percent / 100.0));
            load.unwrap().step
        };
        let up = [0.0, 59.4, 59.6, 79.0, 80.0, 89.0, 90.0, 100.0].map(&mut step);
        assert_eq!(up, [0, 0, 1, 1, 2, 2, 3, 3]);
        let down = [88.0, 87.0, 78.0, 77.0, 58.0, 57.0, 59.0, 60.0, 0.0].map(&mut step);
        assert_eq!(down, [3, 2, 2, 1, 1, 0, 0, 1, 0]);
        assert_eq!(Load::after(None, 0.88).step, 2, "without a color before it");
        assert!(Load::after(None, 0.9).is_full());
    }

    #[test]
    fn a_narrow_bar_loses_words_then_names_then_the_last_parts() {
        let width = |room: Room| {
            room.parts as f32 * (40.0 + if room.names { 30.0 } else { 0.0 } + if room.more { 50.0 } else { 0.0 })
        };
        let kept = |most: f32| {
            let room = room_for(5, most, width);
            (room.more, room.names, room.parts)
        };
        assert_eq!(kept(600.0), (true, true, 5));
        assert_eq!(kept(599.0), (false, true, 5));
        assert_eq!(kept(349.0), (false, false, 5));
        assert_eq!(kept(199.0), (false, false, 4));
        assert_eq!(kept(159.0), (false, false, 3));
        assert_eq!(kept(119.0), (false, false, 2));
        assert_eq!(kept(-10.0), (false, false, 2));
        assert_eq!(room_for(1, 0.0, width).parts, 1);
    }
}
