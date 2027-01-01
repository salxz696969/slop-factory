//! Handles CLI requests on the desktop UI thread using the same actions as the window.
use crate::app::{App, Topic};
use crate::webview::{Area, PageId, Place};
use eframe::egui::{
    self, Color32, ColorImage, Context, Event, Key, Modifiers, PointerButton, RawInput, Ui, ViewportCommand,
    ViewportId, pos2, vec2,
};
use image::ImageEncoder;
use serde_json::json;
use slop_factory::cli_wire::{self, Action, Input, Reply, Request};
use std::io;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub type Answer = Sender<Reply>;

pub fn provide_cli(state: &Path) {
    const BUNDLED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/slop-cli.exe"));
    let result = install_cli(BUNDLED).map(|folder| {
        if let Some(folder) = folder {
            slop_factory_server::provide_cli(folder, state.to_owned());
        }
    });
    if let Err(error) = result {
        eprintln!("Could not provide slop to agents: {error}");
    }
}

fn install_cli(bundled: &[u8]) -> io::Result<Option<std::path::PathBuf>> {
    let app = std::env::current_exe()?;
    let Some(folder) = app.parent() else { return Ok(None) };
    let name = if cfg!(windows) { "slop.exe" } else { "slop" };
    if bundled.is_empty() {
        return Ok(folder.join(name).is_file().then(|| folder.to_owned()));
    }
    let folder = folder.join("cli").join(env!("SLOP_FACTORY_RELEASE"));
    let cli = folder.join(name);
    if std::fs::read(&cli).as_deref().is_ok_and(|known| known == bundled) {
        return Ok(Some(folder));
    }
    std::fs::create_dir_all(&folder)?;
    let temp = folder.join(format!("slop-{}.download", std::process::id()));
    std::fs::write(&temp, bundled)?;
    crate::update::let_run(&temp)?;
    let result = std::fs::rename(&temp, cli);
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result.map(|()| Some(folder))
}

struct Work {
    action: Action,
    window: u64,
    answer: Answer,
}

#[derive(Clone, Default)]
pub struct DrawCommand(Arc<Mutex<Option<InFrame>>>);

struct InFrame {
    target: ViewportId,
    work: Work,
}

impl DrawCommand {
    pub fn handle(&self, app: &mut App, ui: &Ui) {
        let target = ui.ctx().viewport_id();
        let frame = self.0.lock().unwrap_or_else(PoisonError::into_inner).take_if(|frame| frame.target == target);
        if let Some(InFrame { work, .. }) = frame {
            app.cli_action(ui, work.action, work.answer);
        }
    }
}

#[derive(Default)]
pub struct Control {
    work: Option<Receiver<Work>>,
    waiting: Option<Work>,
    /// The next frame is drawn although nobody can see the window.
    draws_covered: bool,
    new_windows: usize,
    pub draw: DrawCommand,
}

impl Control {
    pub fn take_new_windows(&mut self) -> usize {
        std::mem::take(&mut self.new_windows)
    }

    pub fn start(folder: &Path, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let mut proof = [0; 32];
        getrandom::fill(&mut proof).map_err(|error| io::Error::other(error.to_string()))?;
        let port = listener.local_addr()?.port();
        let (send, work) = mpsc::sync_channel(8);
        std::thread::Builder::new().name("slop-cli".into()).spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = answer(&stream, &proof, &send, &wake);
            }
        })?;
        cli_wire::publish(folder, port, proof)?;
        Ok(Self { work: Some(work), ..Self::default() })
    }

    pub fn input(&mut self, ctx: &Context, raw: &mut RawInput, windows: impl FnOnce() -> Vec<(u64, ViewportId)>) {
        let work = self.waiting.take().or_else(|| self.work.as_ref()?.try_recv().ok());
        let Some(work) = work else { return };
        let windows = windows();
        if matches!(work.action, Action::NewWindow) {
            self.new_windows += 1;
            ctx.request_repaint_of(ViewportId::ROOT);
            let _ = work.answer.send(Ok(json!({ "opened": true })));
            return;
        }
        if matches!(work.action, Action::Windows) {
            let list: Vec<_> = windows.iter().map(|(id, viewport)| {
                let info = raw.viewports.get(viewport);
                json!({ "id": id, "focused": info.and_then(|info| info.focused), "minimized": info.and_then(|info| info.minimized) })
            }).collect();
            let _ = work.answer.send(Ok(json!(list)));
            return;
        }
        let Some((_, target)) = windows.iter().find(|(window, _)| *window == work.window) else {
            let _ = work.answer.send(Err("This Slop Factory window is closed. Run slop windows.".into()));
            return;
        };
        let target = *target;
        if let Action::Window { command } = &work.action {
            let _ = work.answer.send(window_command(ctx, target, command));
            return;
        }
        let minimized = raw.viewports.get(&target).and_then(|info| info.minimized) == Some(true);
        if minimized {
            ctx.send_viewport_cmd_to(target, ViewportCommand::Minimized(false));
        }
        if target != raw.viewport_id || minimized {
            self.waiting = Some(work);
            ctx.request_repaint_of(target);
            return;
        }
        // macOS says when other windows cover this one, and then it is not drawn unless that is asked for.
        let covered = raw.viewport().occluded == Some(true);
        self.draws_covered = covered && !self.draws_covered;
        if self.draws_covered {
            ctx.send_viewport_cmd_to(target, ViewportCommand::RequestPaintWhileHidden);
            self.waiting = Some(work);
            ctx.request_repaint_of(target);
            return;
        }
        ctx.request_repaint_of(target);
        match work.action {
            Action::Input { input } => {
                let result = events(input).map(|events| {
                    raw.events.extend(events);
                    json!({ "accepted": true })
                });
                let _ = work.answer.send(result);
            }
            _ => *self.draw.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(InFrame { target, work }),
        }
    }
}

fn window_command(ctx: &Context, target: ViewportId, command: &str) -> Reply {
    let viewport_command = match command {
        "focus" => {
            ctx.send_viewport_cmd_to(target, ViewportCommand::Minimized(false));
            ViewportCommand::Focus
        }
        "minimize" => ViewportCommand::Minimized(true),
        "maximize" => {
            ctx.send_viewport_cmd_to(target, ViewportCommand::Minimized(false));
            ViewportCommand::Maximized(true)
        }
        "restore" => {
            ctx.send_viewport_cmd_to(target, ViewportCommand::Minimized(false));
            ViewportCommand::Maximized(false)
        }
        "close" => ViewportCommand::Close,
        _ => return Err("Use focus, minimize, maximize, restore, or close.".into()),
    };
    ctx.send_viewport_cmd_to(target, viewport_command);
    Ok(json!({ "command": command }))
}

/// A picture of the window that waits for those of its pages, which the window does not draw itself.
pub struct Taking {
    answer: Answer,
    since: i64,
    pages: Vec<(PageId, Place, Option<ColorImage>)>,
}

/// So long a page may take to give its picture, in milliseconds.
const TAKES: i64 = 2_000;

/// Puts the picture of a page where it stands, below what the window has over it.
fn lay(bytes: &mut [u8], [width, height]: [usize; 2], place: &Place, picture: &ColorImage) {
    let Area { x, y, width: wide, height: tall } = place.area;
    let [w, h] = picture.resolution();
    if wide <= 0 || tall <= 0 || w == 0 || h == 0 {
        return;
    }
    let is_in = |area: &Area, at: i32, down: i32| {
        (area.x..area.right()).contains(&at) && (area.y..area.bottom()).contains(&down)
    };
    for down in y.max(0)..(y + tall).min(height as i32) {
        for at in x.max(0)..(x + wide).min(width as i32) {
            if place.holes.iter().any(|hole| is_in(&hole.area, at, down)) {
                continue;
            }
            let (left, top) = ((at - x) as usize * w / wide as usize, (down - y) as usize * h / tall as usize);
            let start = (down as usize * width + at as usize) * 4;
            let below = Color32::from_rgb(bytes[start], bytes[start + 1], bytes[start + 2]);
            let color = below.blend(picture.pixels()[top * w + left]);
            bytes[start..start + 4].copy_from_slice(&color.to_array());
        }
    }
}

fn screenshot(ctx: &Context, target: ViewportId, scale: f32, pages: Vec<(Place, ColorImage)>, answer: Answer) {
    let capture = egui::ScreenshotCallback::new(move |image| {
        let [width, height] = image.resolution();
        let mut png = Vec::new();
        let mut bytes: Vec<_> = image.pixels().iter().flat_map(|pixel| pixel.to_array()).collect();
        for (place, picture) in &pages {
            lay(&mut bytes, [width, height], place, picture);
        }
        let result = image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&bytes, width as u32, height as u32, image::ExtendedColorType::Rgba8)
            .map_err(|error| error.to_string())
            .map(|()| {
                let png: String = png.iter().map(|byte| format!("{byte:02x}")).collect();
                json!({ "png": png, "width": width, "height": height, "pixelsPerPoint": scale })
            });
        let _ = answer.send(result);
    });
    ctx.send_viewport_cmd_to(target, ViewportCommand::Screenshot(capture));
}

fn button(name: &str) -> Result<PointerButton, String> {
    match name {
        "left" => Ok(PointerButton::Primary),
        "right" => Ok(PointerButton::Secondary),
        "middle" => Ok(PointerButton::Middle),
        _ => Err("Use left, right, or middle for the pointer button.".into()),
    }
}

fn events(input: Input) -> Result<Vec<Event>, String> {
    let pointer = |pos, button, pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
    let events = match input {
        Input::Move { x, y } => vec![Event::PointerMoved(pos2(x, y))],
        Input::Click { x, y, button: name } => {
            let pos = pos2(x, y);
            let button = button(name.as_deref().unwrap_or("left"))?;
            vec![Event::PointerMoved(pos), pointer(pos, button, true), pointer(pos, button, false)]
        }
        Input::Button { x, y, button: name, down } => {
            let pos = pos2(x, y);
            vec![Event::PointerMoved(pos), pointer(pos, button(&name)?, down)]
        }
        Input::Scroll { x, y, dx, dy } => vec![
            Event::PointerMoved(pos2(x, y)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(dx, dy),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            },
        ],
        Input::Text { text } => vec![Event::Text(text)],
        Input::Key { chord } => {
            let mut parts = chord.rsplit('+');
            let key = parts.next().and_then(Key::from_name).ok_or("Unknown key name.")?;
            let mut modifiers = Modifiers::NONE;
            for part in parts {
                match part.to_ascii_lowercase().as_str() {
                    "ctrl" | "control" => {
                        modifiers.ctrl = true;
                        modifiers.command |= !cfg!(target_os = "macos");
                    }
                    "cmd" | "command" => {
                        modifiers.command = true;
                        modifiers.mac_cmd = cfg!(target_os = "macos");
                        modifiers.ctrl |= !cfg!(target_os = "macos");
                    }
                    "shift" => modifiers.shift = true,
                    "alt" => modifiers.alt = true,
                    _ => return Err(format!("Unknown key modifier {part}.")),
                }
            }
            [true, false]
                .into_iter()
                .map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers })
                .collect()
        }
    };
    Ok(events)
}

fn answer(stream: &TcpStream, proof: &[u8; 32], send: &SyncSender<Work>, wake: &impl Fn()) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let Request { proof: supplied, window, action } = cli_wire::read(stream)?;
    // The comparison takes the same path for each byte, regardless of where the first difference is.
    let different = supplied.iter().zip(proof).fold(0, |difference, (left, right)| difference | (left ^ right));
    let reply = if different == 0 {
        let (answer, response) = mpsc::channel();
        match send.try_send(Work { action, window, answer }) {
            Ok(()) => {
                wake();
                response
                    .recv_timeout(cli_wire::WAIT)
                    .unwrap_or_else(|_| Err("Timed out waiting for Slop Factory.".into()))
            }
            Err(_) => Err("Slop Factory is busy. Try again.".into()),
        }
    } else {
        Err("The CLI credential does not match this Slop Factory window.".into())
    };
    cli_wire::send(stream, &reply)
}

impl App {
    fn cli_action(&mut self, ui: &Ui, action: Action, answer: Answer) {
        let reply = match action {
            Action::State => {
                let projects: Vec<_> = self
                    .shell
                    .projects
                    .iter()
                    .map(|project| json!({ "id": project.id, "title": project.title, "path": project.workspace_root }))
                    .collect();
                let mut threads: Vec<_> = self.shell.threads.values().collect();
                threads.sort_unstable_by(|left, right| left.id.cmp(&right.id));
                let threads: Vec<_> = threads
                    .iter()
                    .map(|thread| json!({ "id": thread.id, "title": thread.title, "project": thread.project_id }))
                    .collect();
                Ok(json!({
                    "connected": self.connected, "activeProject": self.stored.active_project(),
                    "activeTab": self.stored.active, "activeThread": self.open,
                                                     "lastSpokenLine": self.last_spoken,
                    "tabs": self.stored.tab_projects(), "projects": projects, "threads": threads,
                }))
            }
            Action::Commands => Ok(json!(
                crate::commands::ACTIONS
                    .iter()
                    .map(|command| json!({
                        "id": command.id, "name": self.action_name(command), "group": command.part.name(),
                        "shortcuts": self.shortcuts.labels(command.id), "unavailable": self.why_not(command.id),
                    }))
                    .collect::<Vec<_>>()
            )),
            Action::Run { command } => self.cli_run(ui, &command),
            Action::Agents { install } => self.cli_agents(install.as_deref()),
            Action::Look { part, value } => self.cli_look(part.as_deref(), value.as_deref()),
            Action::OpenProject { path } => {
                if !self.connected || self.is_covered(ui.ctx()) {
                    let _ =
                        answer.send(Err("Connect the app and close any open dialog before opening a project.".into()));
                    return;
                }
                ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
                self.cli_project(&path, answer);
                return;
            }
            Action::OpenThread { id } if !self.is_covered(ui.ctx()) && self.shell.threads.contains_key(&id) => {
                self.go_to_thread(&id);
                ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
                Ok(json!({ "threadId": id }))
            }
            Action::SplitThread { id, side } if !self.is_covered(ui.ctx()) && self.shell.project(&id).is_some() => {
                match crate::split::Side::named(&side) {
                    Some(crate::split::Side::Here) => {
                        self.show_project_alone(&id);
                        self.show_project(Some(id.clone()).filter(|id| !self.is_laptop(id)));
                        self.show_all_projects(false);
                        Ok(json!({ "projects": self.projects_together(), "threads": self.main_threads() }))
                    }
                    Some(side) => {
                        let at = self.focused_thread().map(str::to_owned);
                        self.add_project_beside(&id, at.as_deref(), side);
                        Ok(json!({ "projects": self.projects_together(), "threads": self.main_threads() }))
                    }
                    None => Err("Name a side: left, right, above, below or here.".into()),
                }
            }
            Action::SplitThread { id, side } if !self.is_covered(ui.ctx()) && self.shell.threads.contains_key(&id) => {
                match crate::split::Side::named(&side) {
                    Some(side) => {
                        let at = self.focused_thread().map(str::to_owned);
                        self.split_thread(&id, at.as_deref(), side);
                        Ok(json!({ "threads": self.main_threads() }))
                    }
                    None => Err("Name a side: left, right, above, below or here.".into()),
                }
            }
            Action::PanelThread { id } if !self.is_covered(ui.ctx()) && self.is_thread_in_main(&id) => {
                self.give_panel(&id);
                Ok(json!({ "threadId": id }))
            }
            Action::PanelThread { .. } => Err("This thread is not on the screen.".into()),
            Action::OpenThread { .. } | Action::SplitThread { .. } => {
                Err("The thread is unavailable in this window.".into())
            }
            Action::OpenFile { path } if !self.is_covered(ui.ctx()) => {
                self.open_file_link(&path);
                Ok(json!({ "requested": path }))
            }
            Action::OpenPage { url } if !self.is_covered(ui.ctx()) => {
                if let Some(thread) = self.open.clone() {
                    let payload = json!({ "command": "open", "threadId": thread, "arguments": { "url": url } });
                    self.cli_rpc(ui, "slop.browser".into(), payload, false, answer);
                    return;
                }
                let url = crate::addresses::whole(&url).ok_or(crate::addresses::ONLY_WEB);
                url.map_err(str::to_owned).map(|url| {
                    let page = self.open_page_tab(&url, crate::browser::DEFAULT);
                    json!({ "localTabId": page })
                })
            }
            Action::OpenFile { .. } | Action::OpenPage { .. } => Err("Close the open dialog first.".into()),
            Action::Rpc { method, payload, first } => {
                self.cli_rpc(ui, method, payload, first, answer);
                return;
            }
            Action::Screen => {
                self.take_screen(answer);
                ui.ctx().request_repaint();
                return;
            }
            Action::Input { .. } | Action::Windows | Action::Window { .. } | Action::NewWindow => {
                Err("This action needs an active desktop frame.".into())
            }
        };
        let _ = answer.send(reply);
    }

    fn take_screen(&mut self, answer: Answer) {
        let pages: Vec<_> = self.placed.iter().map(|(page, place)| (*page, place.clone(), None)).collect();
        pages.iter().for_each(|(page, ..)| crate::webview::act(*page, crate::webview::Action::Picture));
        self.taking = Some(Taking { answer, since: self.now, pages });
    }

    /// Whether this picture of a page was asked for by a picture of the window.
    pub fn takes_picture(&mut self, page: PageId, picture: &[u8]) -> bool {
        let pages = self.taking.iter_mut().flat_map(|taking| &mut taking.pages);
        let Some((.., taken)) = pages.into_iter().find(|(id, _, taken)| *id == page && taken.is_none()) else {
            return false;
        };
        *taken = crate::pictures::decode(picture).ok().or_else(|| Some(ColorImage::default()));
        true
    }

    /// Takes the picture of the window once those of its pages are there.
    pub fn finish_taking(&mut self, ctx: &Context) {
        let now = crate::clock::now();
        let ready = |taking: &mut Taking| {
            now - taking.since > TAKES || taking.pages.iter().all(|(.., picture)| picture.is_some())
        };
        if let Some(Taking { answer, pages, .. }) = self.taking.take_if(ready) {
            let pages = pages.into_iter().filter_map(|(_, place, picture)| Some((place, picture?))).collect();
            screenshot(ctx, ctx.viewport_id(), ctx.pixels_per_point(), pages, answer);
        } else if self.taking.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn cli_rpc(&mut self, ui: &Ui, method: String, payload: serde_json::Value, first: bool, answer: Answer) {
        let wait = cli_wire::WAIT - Duration::from_secs(1);
        let deadline = Instant::now() + wait;
        ui.ctx().request_repaint_after(wait);
        self.ask(method, payload, Topic::CliReply { answer, first, deadline });
    }

    fn cli_run(&mut self, ui: &Ui, command: &str) -> Reply {
        if crate::commands::find(command).is_none() {
            return Err(format!("Unknown desktop command {command}. Run slop commands to list them."));
        }
        if self.is_covered(ui.ctx()) {
            return Err("Close the open dialog first.".into());
        }
        if let Some(why) = self.why_not(command) {
            return Err(why);
        }
        if !self.run_command(ui, command) {
            return Err("The command is unavailable in the current view.".into());
        }
        Ok(json!({ "command": command }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cli_project_goes_through_the_desktop_project_mutation() {
        let (mut app, mut wire) = crate::app::fake::window();
        let (answer, result) = mpsc::channel();
        app.cli_project("/work/snapkh", answer);
        let (request, payload) = wire.asked("projects.mutate");
        assert_eq!(payload["type"], "project.create");
        assert_eq!(payload["workspaceRoot"], "/work/snapkh");
        assert_eq!(payload["title"], "snapkh");
        app.finish(request, Ok(json!({ "projectId": "snap" })));
        assert_eq!(result.try_recv().unwrap().unwrap()["projectId"], "snap");
        assert_eq!(app.stored.active.as_deref(), Some("snap"));
    }

    #[test]
    fn a_click_emits_a_press_and_release_in_the_app() {
        let events = events(Input::Click { x: 10.0, y: 12.0, button: Some("right".into()) }).unwrap();
        assert!(matches!(
            &events[..],
            [
                Event::PointerMoved(_),
                Event::PointerButton { button: PointerButton::Secondary, pressed: true, .. },
                Event::PointerButton { button: PointerButton::Secondary, pressed: false, .. },
            ]
        ));
    }
}
