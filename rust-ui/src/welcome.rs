//! What somebody new sees first: hello, light or dark, the agents, and the first folder. The command menu shows it
//! again.

use crate::agent_list::Stand;
use crate::app::App;
use crate::composer::{brand, take_shortcut};
use crate::look::{self, Mode};
use crate::mascot::{self, Scene};
use crate::motion;
use crate::signin::{Look, wide_button};
use crate::theme::{self, icons, mix, rgb, sm, tint, xs};
use eframe::egui::{self, Color32, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;
use slop_factory_server::agents::{self, Agent};

const SIZE: egui::Vec2 = vec2(800.0, 480.0);
/// The part with Stack.
const ART: f32 = 292.0;
const ROW: f32 = 46.0;
/// The blue of the logo.
const BLUE: u32 = 0x4c8dff;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Hello,
    Light,
    Agents,
    Folder,
}

const STEPS: [Step; 4] = [Step::Hello, Step::Light, Step::Agents, Step::Folder];

pub struct Welcome {
    at: usize,
    /// The account whose sign-in has the place of the list.
    pub signs_in: Option<String>,
}

impl Step {
    fn words(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Step::Hello => ("Hi, I'm Stack.", "All your coding agents, side by side in one place.", "Get started"),
            Step::Light => ("Light or dark?", "You can change this any time.", "Next"),
            Step::Agents => ("Your agents", "Install one, or sign in to one you have.", "Next"),
            Step::Folder => ("Open a project", "Pick a folder with your code.", "Choose a folder"),
        }
    }

    fn scene(self) -> Scene {
        match self {
            Step::Hello => Scene::Hello,
            Step::Light => Scene::Idea,
            Step::Agents => Scene::Work,
            Step::Folder => Scene::Folder,
        }
    }
}

/// The agents in the order of the list, with those that are here first.
fn sorted(app: &App) -> Vec<(&'static Agent, Stand)> {
    let mut all: Vec<_> = agents::ALL
        .iter()
        .filter(|agent| agent.driver != agents::OTHER)
        .map(|agent| (agent, app.stand_of(agent)))
        .collect();
    all.sort_by_key(|(agent, _)| app.is_agent_missing(agent.driver));
    all
}

impl App {
    pub fn open_welcome(&mut self) {
        self.sheet = None;
        self.look_for_agents();
        self.welcome = Some(Welcome { at: 0, signs_in: None });
    }

    #[cfg(test)]
    pub fn welcome_step(&mut self, at: usize) {
        self.welcome = Some(Welcome { at, signs_in: None });
    }

    /// The account that signs in here now.
    pub fn welcome_account(&self) -> Option<String> {
        self.welcome.as_ref()?.signs_in.clone()
    }

    pub fn welcome_window(&mut self, ui: &mut Ui) {
        // It is put back at the end, unless it is closed.
        let Some(mut welcome) = self.welcome.take() else { return };
        self.want_agents();
        let busy = egui::Popup::is_any_open(ui.ctx()) || self.question.is_some();
        let types = ui.ctx().egui_wants_keyboard_input();
        let key = |key| !busy && !types && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, key));
        let mut close = false;
        let (escape, before, after) = (key(Key::Escape), key(Key::ArrowLeft), key(Key::ArrowRight));
        let mut goes = key(Key::Enter) || key(Key::Space);
        match &welcome.signs_in {
            Some(_) if escape || before => welcome.signs_in = None,
            Some(_) => {}
            None if escape => close = true,
            None if before => welcome.at = welcome.at.saturating_sub(1),
            None if after => welcome.at = (welcome.at + 1).min(STEPS.len() - 1),
            None => {}
        }
        let modal = egui::Modal::new(egui::Id::unique("welcome")).frame(theme::frame(20));
        modal.backdrop_color(crate::palette::scrim()).show(ui.ctx(), |ui| {
            let size = SIZE.min(ui.ctx().content_rect().size() - vec2(32.0, 32.0));
            crate::room::dialog(ui, vec2(size.x, SIZE.y), |ui, rect| {
                let step = STEPS[welcome.at];
                let art = if rect.width() < 640.0 { 0.0 } else { ART };
                let (left, right) = rect.split_left_right_at_x(rect.left() + art);
                if art > 0.0 {
                    picture(ui, left, step);
                }
                let area = Rect::from_min_max(right.min + vec2(32.0, 0.0), right.max - vec2(32.0, 0.0));
                let foot = rect.bottom() - 60.0;
                let (since, opacity) = (motion::mark(ui), ui.opacity());
                let page = welcome.signs_in.clone().unwrap_or_else(|| format!("{step:?}"));
                let shown = motion::enters(ui, ui.scope_id().with("step enters"), &page);
                ui.multiply_opacity(shown);
                let (title, about, mut main) = step.words();
                match welcome.signs_in.clone() {
                    Some(id) => {
                        main = if self.welcome_sign_in(ui, area, &id) { "Done" } else { "Back" };
                    }
                    None => {
                        let top = if matches!(step, Step::Hello | Step::Folder) { 168.0 } else { 40.0 };
                        let at = pos2(area.left(), rect.top() + top);
                        theme::title(theme::text()).size(26.0, 34.0).fit(ui, at, title, area.width());
                        sm(theme::muted()).size(15.0, 22.0).fit(ui, at + vec2(0.0, 42.0), about, area.width());
                        let body = Rect::from_min_max(at + vec2(0.0, 86.0), pos2(area.right(), foot - 12.0));
                        match step {
                            Step::Light => self.welcome_light(ui, body),
                            Step::Agents => welcome.signs_in = self.welcome_agents(ui, body),
                            Step::Hello | Step::Folder => {}
                        }
                    }
                }
                ui.set_opacity(opacity);
                motion::slide(ui.ctx(), ui.layer_id(), since, vec2(18.0 * (1.0 - shown), 0.0), right.with_max_y(foot));

                if let Some(chosen) = dots(ui, pos2(area.left(), foot + 14.0), welcome.at) {
                    (welcome.at, welcome.signs_in) = (chosen, None);
                }
                let (clicked, end) = wide_button(ui, area.right(), foot, main, "go on", Look::Main, true);
                goes |= clicked;
                let last = step == Step::Folder;
                let skips = welcome.signs_in.is_none()
                    && wide_button(ui, end - 8.0, foot, if last { "Later" } else { "Skip" }, "skip", Look::Quiet, true)
                        .0;
                close |= skips;
                if goes && welcome.signs_in.take().is_none() {
                    if last {
                        close = true;
                        self.open_folder();
                    } else {
                        welcome.at += 1;
                    }
                }
            });
        });
        if !close {
            self.welcome = Some(welcome);
        }
    }

    fn welcome_light(&mut self, ui: &Ui, area: Rect) {
        let mut next = self.stored.look.clone();
        let wide = (area.width() - 24.0) / 3.0;
        let machine = if cfg!(target_os = "macos") { "Like this Mac" } else { "Automatic" };
        for (place, (mode, name)) in
            [(Mode::Light, "Light"), (Mode::Dark, "Dark"), (Mode::System, machine)].into_iter().enumerate()
        {
            let at = area.min + vec2(place as f32 * (wide + 12.0), 8.0);
            let tile = Rect::from_min_size(at, vec2(wide, 134.0));
            let on = next.mode == mode;
            let response = crate::look_page::tile(ui, tile, name, on);
            let small = tile.with_max_y(tile.top() + 98.0);
            let dark = match mode {
                Mode::Light => false,
                Mode::Dark => true,
                Mode::System => ui.ctx().system_theme() != Some(egui::Theme::Light),
            };
            let shown = look::Choice { mode, ..next.clone() };
            crate::look_page::window(ui.painter(), small, &shown.palette(dark), 1.0);
            crate::look_page::name(ui.painter(), tile, name, on);
            if response.clicked() {
                next.mode = mode;
            }
        }
        self.wear(next);
    }

    /// The agents, each with what can be done next. Gives the account that a sign-in was asked for.
    fn welcome_agents(&mut self, ui: &mut Ui, area: Rect) -> Option<String> {
        let all = sorted(self);
        let mut signs_in = None;
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area.expand2(vec2(8.0, 0.0))));
        egui::ScrollArea::vertical().id_salt("agents to begin with").auto_shrink(false).show(&mut inside, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (agent, stand) in all {
                let problem = self.agent_problem(agent.driver).filter(|_| stand == Stand::Missing).map(str::to_owned);
                let room = ui.available_width() - 16.0;
                let words =
                    problem.map(|it| xs(theme::error_text()).size(12.0, 17.0).wrap(ui.painter(), &it, room - 36.0));
                let more = words.as_ref().map_or(0.0, |words| words.size().y + 6.0);
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW + more), Sense::hover());
                let line = Rect::from_min_size(row.min + vec2(8.0, 0.0), vec2(room, ROW));
                let painter = ui.painter().clone();
                let (icon, color) = brand(agent.driver).unwrap_or((icons::BOT, theme::muted()));
                icon.brand_or_icon(&painter, line.left_center() + vec2(12.0, 0.0), 18.0, color);
                let left = line.left() + 36.0;
                let name = sm(theme::text()).weight(560.0).fit(ui, pos2(left, line.top() + 13.0), agent.name, 120.0);
                let after = name.rect.right() + 10.0;
                let about = xs(theme::muted()).size(12.0, 18.0);
                about.fit(ui, pos2(after, line.top() + 14.0), agent.about, line.right() - 96.0 - after);
                if let Some(words) = words {
                    theme::label(ui, pos2(left, line.bottom() - 4.0), words, theme::error_text());
                }
                if let Some(id) = self.welcome_action(ui, line, agent, stand) {
                    signs_in = Some(id);
                }
                theme::rule(&painter, line.left(), line.right(), row.bottom() - 0.5, tint(theme::border(), 0.6));
            }
        });
        if let Some(id) = &signs_in {
            self.sign_in_soon(id);
        }
        signs_in
    }

    /// What stands at the end of the line of an agent.
    fn welcome_action(&mut self, ui: &mut Ui, line: Rect, agent: &'static Agent, stand: Stand) -> Option<String> {
        let (right, top) = (line.right(), line.center().y - 14.0);
        let button = |ui: &mut Ui, words: &str| {
            let name = format!("{words} {}", agent.name);
            wide_button(ui, right, top, words, &name, Look::Outline, true).0
        };
        let says = |words: &str| {
            let words = xs(theme::muted()).size(12.0, 18.0).lay(ui.painter(), words, 120.0);
            let at = pos2(right - 6.0 - words.size().x, line.center().y - words.size().y / 2.0);
            ui.painter().galley(at, words, theme::muted());
        };
        match stand {
            Stand::Unknown => {}
            Stand::Checking => says("Checking…"),
            Stand::Installing => {
                let place = Rect::from_center_size(pos2(right - 15.0, line.center().y), vec2(16.0, 16.0));
                ui.put(place, egui::Spinner::new().size(14.0).color(theme::muted()));
            }
            Stand::Missing if agent.install_here().is_some() => {
                if button(ui, "Install") {
                    self.install_agent(agent);
                }
            }
            Stand::Missing => {
                if button(ui, "Open page") {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(agent.page));
                }
            }
            Stand::Here => {
                if button(ui, "Add") {
                    self.add_agent(agent.driver);
                }
            }
            Stand::SignedOut(id) => {
                if button(ui, "Sign in") {
                    return Some(id);
                }
            }
            Stand::Ready => {
                let mark = pos2(right - 15.0, line.center().y);
                ui.painter().circle_filled(mark, 9.0, tint(theme::success(), 0.18));
                icons::CHECK.draw(ui.painter(), mark, 12.0, theme::success());
            }
        }
        None
    }

    /// Signs in to one account. Says whether somebody is signed in.
    fn welcome_sign_in(&mut self, ui: &mut Ui, area: Rect, id: &str) -> bool {
        let missing = json!({ "instanceId": id, "enabled": true });
        let provider = self.config.provider(id).cloned().unwrap_or(missing);
        let driver = provider["driver"].as_str().unwrap_or(id);
        let (icon, color) = brand(driver).unwrap_or((icons::BOT, theme::muted()));
        icon.brand_or_icon(ui.painter(), pos2(area.left() + 12.0, area.top() + 57.0), 22.0, color);
        let at = pos2(area.left() + 36.0, area.top() + 40.0);
        theme::title(theme::text()).size(24.0, 34.0).fit(ui, at, &self.config.account_name(id), area.width() - 40.0);
        self.sign_in_section(ui, area, area.top() + 88.0, id, &provider);
        crate::signin::is_signed_in(&provider, &serde_json::Value::Null)
    }
}

/// Stack in the colors of the step.
fn picture(ui: &Ui, area: Rect, step: Step) {
    let painter = ui.painter();
    let dark = look::is_dark();
    let ground = mix(rgb(BLUE), if dark { 0.2 } else { 0.16 }, theme::popup());
    let light = mix(rgb(BLUE), if dark { 0.42 } else { 0.05 }, theme::popup());
    let corner = theme::bend(area, 19.0);
    let round = egui::CornerRadius { nw: corner as u8, sw: corner as u8, ne: 0, se: 0 };
    painter.rect_filled(area.shrink2(vec2(0.0, 1.0)).with_min_x(area.left() + 1.0), round, ground);
    // A soft light behind it.
    let middle = area.center() - vec2(0.0, 8.0);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(middle, light);
    let edge = tint(ground, 0.0);
    for turn in 0..=48 {
        let angle = turn as f32 / 48.0 * std::f32::consts::TAU;
        mesh.colored_vertex(middle + 144.0 * vec2(angle.cos(), angle.sin()), edge);
        if turn > 0 {
            mesh.add_triangle(0, turn, turn + 1);
        }
    }
    painter.with_clip_rect(area).add(mesh);
    mascot::paint(ui, middle, 208.0, step.scene());
}

/// Where the person is. Gives another step that was clicked.
fn dots(ui: &Ui, at: egui::Pos2, now: usize) -> Option<usize> {
    let mut chosen = None;
    let mut x = at.x;
    for place in 0..STEPS.len() {
        let on = motion::toward(
            ui.ctx(),
            ui.scope_id().with(("dot", place)),
            f32::from(u8::from(place == now)),
            motion::SLOWER,
        );
        let dot = Rect::from_min_size(pos2(x, at.y - 3.0), vec2(6.0 + 12.0 * on, 6.0));
        let response = ui.interact(dot.expand(5.0), ui.scope_id().with(("step", place)), Sense::click());
        let color: Color32 = motion::blend(tint(theme::muted(), 0.45), theme::primary(), on);
        ui.painter().rect_filled(dot, 3.0, color);
        crate::keyboard::named(ui, &response, &format!("Step {}", place + 1));
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && place != now {
            chosen = Some(place);
        }
        x = dot.right() + 7.0;
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use eframe::egui::{Event, RawInput};
    use serde_json::Value;

    fn draw(app: &mut App, keys: &[Key]) {
        let ctx = app.ctx.clone();
        let press = |key: &Key| Event::Key {
            key: *key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let screen_rect = Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1200.0, 800.0)));
        let input = RawInput { screen_rect, events: keys.iter().map(press).collect(), ..RawInput::default() };
        ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
    }

    #[test]
    fn it_goes_on_and_back_with_keys_and_ends_with_escape() {
        let (mut app, _wire) = fake::window();
        theme::install(&app.ctx);
        app.open_welcome();
        let at = |app: &App| app.welcome.as_ref().map(|welcome| welcome.at);
        draw(&mut app, &[]);
        assert_eq!(at(&app), Some(0));
        draw(&mut app, &[Key::Enter]);
        draw(&mut app, &[Key::ArrowRight]);
        draw(&mut app, &[Key::Space]);
        draw(&mut app, &[Key::ArrowRight]);
        assert_eq!(at(&app), Some(3));
        draw(&mut app, &[Key::ArrowLeft]);
        assert_eq!(at(&app), Some(2));
        app.welcome.as_mut().unwrap().signs_in = Some("codex".into());
        draw(&mut app, &[Key::Escape]);
        assert_eq!(app.welcome_account(), None, "Escape goes back to the list first");
        draw(&mut app, &[Key::Escape]);
        assert_eq!(at(&app), None);
    }

    #[test]
    fn only_somebody_new_sees_it() {
        let (mut app, _wire) = fake::window();
        app.stored.tabs.clear();
        let snapshot =
            |projects: Value| json!({ "kind": "snapshot", "snapshot": { "projects": projects, "threads": [] } });
        app.shell = Default::default();
        app.shell.apply(snapshot(json!([])));
        app.stored.started = true;
        app.settle_tabs();
        assert!(app.welcome.is_none(), "this window was used before");
        app.stored.started = false;
        app.address = "http://127.0.0.1:1".into();
        app.settle_tabs();
        assert!(app.welcome.is_some() && app.stored.started);
    }
}
