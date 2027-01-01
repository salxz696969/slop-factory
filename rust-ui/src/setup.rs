//! The small window that installs Slop Factory, or takes it away. It opens when the program has the name
//! `slop-factory-setup`, which is how a release offers it.

use crate::look::{self, Choice};
use crate::mascot::{self, Scene};
use crate::theme::{self, sm};
use crate::{install, text_size, update};
use eframe::egui::{self, Key, Rect, Ui, ViewportCommand, pos2, vec2};
use slop_factory::cli_wire::{self, Action};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const SIZE: egui::Vec2 = vec2(420.0, 440.0);
const OPEN: &str = "Slop Factory is open. Close it first.";

#[derive(Clone, Copy, PartialEq)]
enum Task {
    Install,
    Update,
    Remove,
}

struct Setup {
    task: Task,
    problem: Option<String>,
    /// The person said yes and it is done.
    done: Arc<AtomicBool>,
}

/// Installs the program that runs. Without `quiet` a window asks first, and the program opens afterwards.
pub fn install(quiet: bool) -> ExitCode {
    let task = if install::home().is_some_and(|home| home.exists()) { Task::Update } else { Task::Install };
    if quiet {
        return said(put());
    }
    let done = match ask(task) {
        Ok(done) => done,
        // Without a graphics card the window may not open, but Windows can ask by itself.
        Err(_) if crate::webview::confirm("Slop Factory", "Install Slop Factory?") => match put() {
            Ok(()) => true,
            problem => return said(problem),
        },
        Err(problem) => return said(Err(problem)),
    };
    if done && let Some(home) = install::home() {
        return said(start(&home).map_err(|error| format!("Slop Factory did not start: {error}")));
    }
    ExitCode::SUCCESS
}

/// Takes the program away. Threads and data stay.
pub fn uninstall(quiet: bool) -> ExitCode {
    const PROMPT: &str = "Uninstall Slop Factory?\n\nThis removes the program and its Start Menu shortcut. \
        Your threads and data are kept.";
    let agreed = if quiet {
        true
    } else if cfg!(windows) {
        crate::webview::confirm("Uninstall Slop Factory", PROMPT)
    } else {
        match ask(Task::Remove) {
            Ok(done) => done,
            Err(problem) => return said(Err(format!("{problem}\nUse `slop-factory uninstall --quiet`."))),
        }
    };
    if agreed {
        install::take_away();
    }
    ExitCode::SUCCESS
}

fn said(outcome: Result<(), String>) -> ExitCode {
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

fn put() -> Result<(), String> {
    let home = install::home().ok_or("No home folder was found.")?;
    let own = std::env::current_exe().map_err(|error| error.to_string())?;
    if own == home {
        return Ok(());
    }
    install::put(&own, &home)
}

fn start(program: &Path) -> std::io::Result<()> {
    let folder = std::env::home_dir().unwrap_or_else(std::env::temp_dir);
    std::process::Command::new(program).current_dir(folder).spawn().map(|_| ())
}

fn is_open() -> bool {
    cli_wire::state_dir().is_some_and(|folder| cli_wire::connect(&folder, 0, Action::State).is_ok())
}

/// Opens the window and gives whether the person agreed and it worked.
fn ask(task: Task) -> Result<bool, String> {
    let scale = text_size::scale();
    let done = Arc::new(AtomicBool::new(false));
    let setup = Setup { task, problem: None, done: done.clone() };
    let viewport = egui::ViewportBuilder::default().with_title("Slop Factory").with_inner_size(SIZE * scale);
    let viewport = viewport.with_resizable(false).with_maximize_button(false).with_icon(crate::icon());
    let opened = eframe::run_native(
        "slop-factory",
        eframe::NativeOptions { viewport, centered: true, ..Default::default() },
        Box::new(move |context| {
            theme::install(&context.egui_ctx);
            context.egui_ctx.set_zoom_factor(scale);
            Ok(Box::new(setup))
        }),
    );
    opened.map_err(|error| format!("The window could not open: {error}"))?;
    Ok(done.load(Ordering::Relaxed))
}

impl eframe::App for Setup {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let dark = ui.ctx().system_theme() != Some(egui::Theme::Light);
        if look::wear(look::Look::of(&Choice::default(), dark)) {
            theme::dress(ui.ctx());
        }
        match self.page(ui) {
            Some(true) => self.act(ui.ctx()),
            Some(false) => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
            None => {}
        }
    }
}

impl Setup {
    fn act(&mut self, ctx: &egui::Context) {
        self.problem = if is_open() {
            Some(OPEN.to_owned())
        } else if self.task == Task::Remove {
            None
        } else {
            put().err()
        };
        if self.problem.is_none() {
            self.done.store(true, Ordering::Relaxed);
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// Draws the window. Gives yes or no once the person said it.
    fn page(&self, ui: &mut Ui) -> Option<bool> {
        let area = ui.max_rect();
        theme::fill(ui.painter(), area, 0.0, theme::canvas());
        let (scene, title, line, yes) = match self.task {
            Task::Install => (Scene::Hello, "Slop Factory", format!("Version {}", update::RELEASE), "Install"),
            Task::Update => (Scene::Hello, "Slop Factory", format!("Version {}", update::RELEASE), "Update"),
            Task::Remove => (Scene::Sleep, "Remove Slop Factory?", "Your threads and data stay.".to_owned(), "Remove"),
        };
        let scene = if self.problem.is_some() { Scene::Oops } else { scene };
        mascot::paint(ui, pos2(area.center().x, area.top() + 128.0), 176.0, scene);
        let middle = |ui: &Ui, look: theme::Type, text: &str, top: f32| {
            let words = look.wrap(ui.painter(), text, area.width() - 48.0);
            let size = words.size();
            ui.painter().galley(pos2(area.center().x - size.x / 2.0, top), words, theme::text());
        };
        middle(ui, theme::title(theme::text()).size(24.0, 32.0), title, area.top() + 236.0);
        match &self.problem {
            Some(problem) => middle(ui, sm(theme::error_text()), problem, area.top() + 278.0),
            None => middle(ui, sm(theme::muted()).size(15.0, 22.0), &line, area.top() + 276.0),
        }
        let yes = if self.problem.is_some() { "Try again" } else { yes };
        let wide = area.width() - 112.0;
        let main = Rect::from_min_size(pos2(area.left() + 56.0, area.bottom() - 108.0), vec2(wide, 38.0));
        let other = main.translate(vec2(0.0, 48.0));
        let agreed = crate::composer::button(ui, main, yes, "yes", true).clicked();
        let refused = crate::composer::button(ui, other, "Cancel", "no", false).clicked();
        let key = |key| ui.input(|input| input.key_pressed(key));
        if agreed || key(Key::Enter) {
            Some(true)
        } else if refused || key(Key::Escape) {
            Some(false)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With `SHOTS` set it writes pictures of the window into that folder.
    #[test]
    fn the_window_asks_once_and_takes_an_answer() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut camera = crate::shots::Camera::default();
        let done = Arc::new(AtomicBool::new(false));
        let mut setup = Setup { task: Task::Install, problem: None, done };
        for (dark, task, problem) in [
            (true, Task::Install, None),
            (false, Task::Update, None),
            (true, Task::Remove, None),
            (false, Task::Install, Some(OPEN.to_owned())),
        ] {
            look::wear(look::Look::of(&Choice::default(), dark));
            theme::dress(&ctx);
            (setup.task, setup.problem) = (task, problem);
            let mut answer = None;
            let picture = camera.take(&ctx, SIZE, 1.0, 12, |ui| answer = setup.page(ui).or(answer));
            assert_eq!(answer, None);
            crate::shots::save(&picture, &format!("setup-{dark}-{}", setup.problem.is_some() || task == Task::Remove));
        }
        for (key, agreed) in [(Key::Enter, true), (Key::Escape, false)] {
            let press = |pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            camera.events = vec![press(true), press(false)];
            let mut answer = None;
            camera.take(&ctx, SIZE, 1.0, 1, |ui| answer = setup.page(ui).or(answer));
            assert_eq!(answer, Some(agreed));
        }
    }
}
