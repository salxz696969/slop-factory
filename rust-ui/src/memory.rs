//! What uses the memory of the computer, behind "RAM" in the bottom bar.

use crate::app::{App, Topic};
use crate::composer::brand;
use crate::theme::{self, Icon, icons, sm, tint, xs};
use eframe::egui::{self, Color32, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

const GIGABYTE: f64 = 1024.0 * 1024.0 * 1024.0;
const SHOWN_PROGRAMS: usize = 4;

#[derive(Default)]
pub struct Memory {
    /// `None` until the first answer. The last one stays while the next is read.
    programs: Option<Vec<Part>>,
    asked: bool,
    is_open: bool,
    /// When the list came to the screen, because it grows into its place.
    since: Option<f64>,
    pointed: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Agent,
    Terminal,
    Server,
    Chrome,
    Program,
    Rest,
}

#[derive(Clone, Debug, PartialEq)]
struct Part {
    kind: Kind,
    name: String,
    bytes: f64,
}

#[derive(Clone, Copy)]
enum Look {
    Sign(Icon),
    Drawing(&'static str),
}

const CHROME: &str = r##"<path fill="#EA4335" d="M12 6.5h9.53a11 11 0 0 0-19.06 0l4.77 8.25Z"/><path fill="#FBBC05" d="M12 6.5h9.53a11 11 0 0 1-9.53 16.5l4.76-8.25Z"/><path fill="#34A853" d="M16.76 14.75 12 23A11 11 0 0 1 2.47 6.5l4.77 8.25Z"/><circle cx="12" cy="12" r="5.5" fill="#fff"/><circle cx="12" cy="12" r="4.3" fill="#4285F4"/>"##;
const EXPLORER: &str = r##"<path d="M2 5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2Z" fill="#D99A16"/><path d="M2 9h20v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2Z" fill="#FFCE45"/><path d="M8 14h8v7H8Z" fill="#58B8E8"/><path d="M10 16h4v2h-4Z" fill="#1879B9"/>"##;
const WINDOWS: &str =
    r##"<path fill="#00bcff" d="M2 2h9.5v9.5H2Zm10.5 0H22v9.5h-9.5ZM2 12.5h9.5V22H2Zm10.5 0H22V22h-9.5Z"/>"##;
const VS_CODE: &str = r##"<g transform="scale(.24)"><path fill="#0065A9" d="M96.461 10.796 75.857.876a6.23 6.23 0 0 0-7.107 1.207l-67.451 61.5a4.167 4.167 0 0 0 .004 6.162l5.51 5.009a4.167 4.167 0 0 0 5.32.236l81.228-61.62c2.725-2.067 6.639-.124 6.639 3.297v-.24a6.25 6.25 0 0 0-3.539-5.63Z"/><path fill="#007ACC" d="m96.461 89.204-20.604 9.92a6.229 6.229 0 0 1-7.107-1.207l-67.451-61.5a4.167 4.167 0 0 1 .004-6.162l5.51-5.009a4.167 4.167 0 0 1 5.32-.236l81.228 61.62c2.725 2.067 6.639.124 6.639-3.297v.24a6.25 6.25 0 0 1-3.539 5.63Z"/><path fill="#1F9CF0" d="M75.858 99.126a6.232 6.232 0 0 1-7.108-1.21c2.306 2.307 6.25.674 6.25-2.588V4.672c0-3.262-3.944-4.895-6.25-2.589a6.232 6.232 0 0 1 7.108-1.21l20.6 9.908A6.25 6.25 0 0 1 100 16.413v67.174a6.25 6.25 0 0 1-3.541 5.633l-20.601 9.906Z"/></g>"##;

fn parts_of(answer: &Value) -> Vec<Part> {
    let part = |entry: &Value| {
        let name = entry["name"].as_str().or(entry["command"].as_str()).unwrap_or_default().to_owned();
        let kind = match entry["status"].as_str() {
            Some("agent") => Kind::Agent,
            Some("terminal") => Kind::Terminal,
            Some("server") => Kind::Server,
            _ if name.eq_ignore_ascii_case("chrome") => Kind::Chrome,
            _ => Kind::Program,
        };
        Part { kind, name, bytes: entry["rssBytes"].as_f64().unwrap_or(0.0) }
    };
    answer["processes"].as_array().into_iter().flatten().map(part).collect()
}

/// The parts of Slop Factory, then Chrome, the largest other programs and one line for the rest.
fn lines_of(parts: &[Part], used: f64) -> (Vec<Part>, Vec<Part>) {
    let of = |kind: Kind| parts.iter().filter(move |part| part.kind == kind).cloned();
    let own: Vec<Part> = parts.iter().filter(|it| !matches!(it.kind, Kind::Program | Kind::Chrome)).cloned().collect();
    let mut others: Vec<Part> = of(Kind::Chrome).chain(of(Kind::Program).take(SHOWN_PROGRAMS)).collect();
    let rest = used - own.iter().chain(&others).map(|part| part.bytes).sum::<f64>();
    if rest > 0.0 {
        others.push(Part { kind: Kind::Rest, name: String::new(), bytes: rest });
    }
    (own, others)
}

/// `512 MB`, `98.4 MB` or `1.25 GB`, with three digits.
fn size(bytes: f64) -> String {
    if bytes.round() < 1024.0 {
        return format!("{bytes:.0} B");
    }
    let mut value = bytes / 1024.0;
    let mut text = String::new();
    for unit in ["KB", "MB", "GB", "TB"] {
        let digits = if value < 9.995 { 2 } else { usize::from(value < 99.95) };
        text = format!("{value:.digits$} {unit}");
        if value.round() < 1024.0 {
            break;
        }
        value /= 1024.0;
    }
    text
}

impl Part {
    fn label(&self, inside: bool) -> String {
        let agent = |name| match name {
            "claude" => "Claude",
            "codex" => "Codex",
            "agy" => "Google",
            "cursor-agent" => "Cursor",
            "opencode" => "OpenCode",
            "kiro-cli" => "Kiro",
            other => other,
        };
        match (self.kind, self.name.as_str()) {
            (Kind::Agent, name) => format!("{} agents", agent(name)),
            (Kind::Server, _) if inside => "Window and server".into(),
            (Kind::Server, _) => "Server".into(),
            (Kind::Terminal, _) => "Terminals".into(),
            (Kind::Chrome, _) => "Chrome".into(),
            (Kind::Rest, _) if cfg!(windows) => "Windows and other programs".into(),
            (Kind::Rest, _) => "Other programs".into(),
            (_, "Memory Compression") => "Compressed memory".into(),
            (_, "MsMpEng") => "Windows antivirus".into(),
            (_, "svchost") => "Windows services".into(),
            (_, "Taskmgr") => "Task Manager".into(),
            (_, "explorer") => "File Explorer".into(),
            (_, "Code") => "VS Code".into(),
            (_, name) => name.into(),
        }
    }

    /// The icon, and the shade that a line shares with its part of the bar.
    fn look(&self, place: usize) -> (Look, Color32) {
        use Look::{Drawing, Sign};
        // Parts of the bar take these in turn, so that neighbors differ.
        let shades = [theme::primary(), theme::icon(), theme::second(), theme::info_text()];
        let look = match (self.kind, self.name.to_lowercase().as_str()) {
            (Kind::Agent, name) => {
                let driver = match name {
                    "claude" => "claudeAgent",
                    "agy" => "antigravity",
                    other => other,
                };
                Sign(brand(driver).map_or(icons::BOT, |(icon, _)| icon))
            }
            (Kind::Server, _) => return (Sign(icons::SERVER), theme::primary()),
            (Kind::Terminal, _) => Sign(icons::SQUARE_TERMINAL),
            (Kind::Chrome, _) => Drawing(CHROME),
            (Kind::Rest, _) => return (Drawing(WINDOWS), theme::icon()),
            (_, "memory compression") => Sign(icons::FOLD_VERTICAL),
            (_, "msmpeng") => Sign(icons::SHIELD_CHECK),
            (_, "svchost") => Sign(icons::COG),
            (_, "taskmgr") => Sign(icons::ACTIVITY),
            (_, "explorer") => Drawing(EXPLORER),
            (_, "code") => Drawing(VS_CODE),
            _ => Sign(icons::APP_WINDOW),
        };
        (look, shades[place % shades.len()])
    }
}

impl Memory {
    pub fn is_open(&self) -> bool {
        self.is_open
    }
}

impl App {
    /// The list that a click on "RAM" opens.
    pub fn memory_menu(&mut self, response: &Response) {
        let menu = egui::Popup::menu(response)
            .align(egui::RectAlign::TOP_START)
            .gap(4.0)
            .frame(crate::title_menu::frame().inner_margin(16))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let is_open = menu.show(|ui| {
            let most = ui.ctx().content_rect().height() - 60.0;
            // The scroll bar gets a place of its own, but only when there is one.
            ui.spacing_mut().scroll.floating_allocated_width = 10.0;
            egui::ScrollArea::vertical().max_height(most).min_scrolled_height(most).show(ui, |ui| self.memory_list(ui))
        });
        let is_open = is_open.is_some();
        if is_open && !self.memory.is_open {
            self.memory.asked = true;
            self.ask("server.getProcessDiagnostics", json!({}), Topic::Memory);
        }
        if !is_open {
            self.memory.since = None;
        }
        self.memory.is_open = is_open;
    }

    pub fn hear_memory(&mut self, outcome: Result<Value, String>) {
        self.memory.asked = false;
        self.memory.programs = Some(outcome.as_ref().map(parts_of).unwrap_or_default());
    }

    fn memory_list(&mut self, ui: &mut Ui) {
        ui.set_width(286.0);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let parts = self.memory.programs.as_deref().unwrap_or_default();
        if parts.is_empty() {
            let words = match self.memory.asked || self.memory.programs.is_none() {
                true => "Checking what is using memory…",
                false => "Memory use per program is not available on this computer.",
            };
            let words = sm(theme::muted()).wrap(ui.painter(), words, 286.0);
            let (rect, _) = ui.allocate_exact_size(vec2(286.0, words.size().y), Sense::hover());
            theme::label(ui, rect.min, words, theme::muted());
            return;
        }
        let now = ui.input(|input| input.time);
        let grown = ((now - *self.memory.since.get_or_insert(now)) / 0.5).clamp(0.0, 1.0) as f32;
        let grown = 1.0 - (1.0 - grown).powi(3);
        if grown < 1.0 {
            ui.ctx().request_repaint();
        }
        let (total, used) = (self.host.total, self.host.total - self.host.free);
        let (own, others) = lines_of(parts, used);
        let inside = self.inside.is_some();
        let largest = own.iter().chain(&others).map(|part| part.bytes).fold(1.0, f64::max);
        let pointed = self.memory.pointed.take();

        let (head, _) = ui.allocate_exact_size(vec2(286.0, 28.0), Sense::hover());
        let gigabytes = |bytes: f64| format!("{:.1}", bytes / GIGABYTE);
        let big = sm(theme::text()).size(20.0, 28.0).weight(600.0);
        let wide = big.label(ui, head.min, &gigabytes(used)).rect.width();
        xs(theme::muted()).label(ui, head.min + vec2(wide + 3.4, 9.0), &format!("of {} GB", gigabytes(total)));
        let full = (used / total * 100.0).round() >= 90.0;
        let tone = if full { theme::error_text() } else { theme::info_text() };
        let free = format!("{} GB free", gigabytes(total - used));
        let free = xs(tone).weight(500.0).lay(ui.painter(), &free, 140.0);
        theme::label(ui, pos2(head.right() - free.size().x, head.top() + 9.0), free, tone);

        ui.add_space(8.0);
        let (bar, _) = ui.allocate_exact_size(vec2(286.0, 10.0), Sense::hover());
        let clip = bar.with_max_x(bar.left() + bar.width() * grown);
        theme::fill(ui.painter(), clip, 5.0, tint(theme::muted(), 0.2));
        let mut left = bar.left();
        let count = own.len() + others.len();
        for (place, part) in own.iter().chain(&others).enumerate() {
            let width = (part.bytes / total) as f32 * bar.width() * grown;
            let piece = Rect::from_min_size(pos2(left, bar.top()), vec2(width, bar.height()));
            let (_, tone) = part.look(place);
            let faded = pointed.is_some_and(|it| it != place);
            let round = |on: bool| if on { 5 } else { 0 };
            let corners = egui::CornerRadius { nw: round(place == 0), sw: round(place == 0), ..Default::default() };
            let last = place + 1 == count && self.host.free <= 0.0;
            let corners = egui::CornerRadius { ne: round(last), se: round(last), ..corners };
            ui.painter().rect_filled(piece, corners, tint(tone, if faded { 0.25 } else { 1.0 }));
            if ui.rect_contains_pointer(piece) {
                self.memory.pointed = Some(place);
            }
            left += width + 1.0;
        }
        for (first, title, icon, lines) in
            [(0, "Slop Factory", icons::FACTORY, &own), (own.len(), "Everything else", icons::LAPTOP, &others)]
        {
            ui.add_space(12.0);
            let (head, _) = ui.allocate_exact_size(vec2(286.0, 27.0), Sense::hover());
            icon.at(ui.painter(), head.min + vec2(0.0, 2.0), 16.0, theme::info());
            sm(theme::text()).weight(600.0).label(ui, head.min + vec2(24.0, 0.0), title);
            let sum = size(lines.iter().map(|part| part.bytes).sum());
            let sum = sm(theme::text()).weight(600.0).lay(ui.painter(), &sum, 140.0);
            theme::label(ui, pos2(head.right() - sum.size().x, head.top()), sum, theme::text());
            theme::rule(ui.painter(), head.left(), head.right(), head.bottom() - 1.0, theme::border());
            ui.add_space(4.0);
            for (place, part) in (first..).zip(lines) {
                let (space, _) = ui.allocate_exact_size(vec2(286.0, 32.0), Sense::hover());
                let row = space.expand2(vec2(6.0, 0.0));
                let (look, tone) = part.look(place);
                if ui.rect_contains_pointer(row) {
                    self.memory.pointed = Some(place);
                }
                if pointed == Some(place) {
                    theme::fill(ui.painter(), row, 6.0, tint(tone, 0.12));
                }
                let mark = Rect::from_min_size(space.min + vec2(0.0, 4.0), vec2(24.0, 24.0));
                theme::fill(ui.painter(), mark, 6.0, tint(tone, 0.18));
                match look {
                    Look::Sign(icon) => icon.brand_or_icon(ui.painter(), mark.center(), 14.0, tone),
                    Look::Drawing(drawing) => {
                        crate::file_icons::draw_svg(
                            ui.painter(),
                            mark.min + vec2(5.0, 5.0),
                            14.0,
                            "0 0 24 24",
                            drawing,
                        );
                    }
                }
                let left = mark.right() + 10.0;
                let bytes = xs(theme::muted()).weight(500.0).lay(ui.painter(), &size(part.bytes), 100.0);
                let room = space.right() - bytes.size().x - 16.0 - left;
                xs(theme::text()).fit(ui, pos2(left, space.top() + 4.0), &part.label(inside), room);
                theme::label(ui, pos2(space.right() - bytes.size().x, space.top() + 4.0), bytes, theme::muted());
                let track = Rect::from_min_max(pos2(left, space.top() + 24.0), pos2(space.right(), space.top() + 28.0));
                theme::fill(ui.painter(), track, 2.0, tint(tone, 0.12));
                let width = ((part.bytes / largest) as f32 * track.width()).max(4.0) * grown;
                theme::fill(ui.painter(), track.with_max_x(track.left() + width), 2.0, tone);
            }
        }
        if self.memory.pointed != pointed {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_have_three_digits() {
        let megabyte = 1024.0 * 1024.0;
        let sizes = [500.0, 1536.0, 98.44 * megabyte, 512.0 * megabyte, 1023.6 * megabyte, 1.25 * GIGABYTE];
        assert_eq!(sizes.map(size), ["500 B", "1.50 KB", "98.4 MB", "512 MB", "1.00 GB", "1.25 GB"]);
    }

    #[test]
    fn a_click_on_ram_asks_and_lists_the_programs() {
        let (mut app, mut wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let answer = json!({ "availableMemoryBytes": 6.0 * GIGABYTE, "totalMemoryBytes": 16.0 * GIGABYTE });
        app.host = crate::meters::Host::after(&Default::default(), &answer);
        let draw = |app: &mut App, events: Vec<egui::Event>| {
            let ctx = app.ctx.clone();
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0)));
            let input = egui::RawInput { screen_rect, events, ..Default::default() };
            let footer = Rect::from_min_max(pos2(0.0, 562.0), pos2(900.0, 600.0));
            ctx.run_ui(input, |ui| _ = app.meters(ui, footer.left() + 6.0, footer.top() + 11.5, 400.0))
                .textures_delta
                .clear();
        };
        let pos = pos2(60.0, 583.0);
        draw(&mut app, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            draw(&mut app, vec![egui::Event::PointerButton { pos, button, pressed, modifiers }]);
        }
        draw(&mut app, Vec::new());
        let (id, _) = wire.asked("server.getProcessDiagnostics");
        let entry = |status: &str, name: &str, gigabytes: f64| json!({ "status": status, "name": name, "rssBytes": gigabytes * GIGABYTE });
        let programs = [
            entry("other", "a", 3.0),
            entry("other", "chrome", 2.0),
            entry("agent", "claude", 1.0),
            entry("other", "b", 0.5),
            entry("other", "c", 0.4),
            entry("other", "d", 0.3),
            entry("other", "e", 0.2),
            entry("server", "server", 0.1),
        ];
        app.finish(id, Ok(json!({ "processes": programs })));
        draw(&mut app, Vec::new());
        assert!(app.memory.is_open && app.memory.since.is_some());
        let (own, others) = lines_of(app.memory.programs.as_deref().unwrap(), 10.0 * GIGABYTE);
        let names = |parts: &[Part]| parts.iter().map(|part| part.label(true)).collect::<Vec<_>>();
        assert_eq!(names(&own), ["Claude agents", "Window and server"]);
        assert_eq!(names(&others)[..5], ["Chrome", "a", "b", "c", "d"]);
        assert_eq!(size(others[5].bytes), "2.70 GB", "the rest");
    }
}
