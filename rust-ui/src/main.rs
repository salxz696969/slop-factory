//! Slop Factory with its screens written in Rust. It speaks to the same servers as the web app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod accounts;
mod actions;
mod activity;
mod addresses;
mod advanced;
mod agent_browser;
mod agent_list;
mod app;
mod attach;
mod bar;
mod beside;
mod branches;
mod browser;
mod browser_view;
mod cache_warning;
mod change_tree;
mod chat_files;
mod chips;
mod chooser;
mod claude_tools;
mod cleartype;
mod client;
mod clock;
mod commands;
mod composer;
mod contents;
mod context;
mod control;
mod copied;
mod covers;
mod dialogs;
mod dictation;
mod diff;
mod drafts;
mod edit;
mod emoji;
mod file_icons;
mod file_picker;
mod file_tree;
mod files_page;
mod find;
mod floating;
mod flow;
mod folds;
mod glass;
mod hands;
mod heading;
mod highlight;
mod highlight_shell;
mod inside;
mod install;
mod key;
mod keyboard;
mod keys;
mod launcher;
mod lens;
mod light;
mod limited;
mod limits;
mod links;
mod log;
mod look;
mod look_page;
#[cfg(target_os = "macos")]
mod mac;
mod machine;
mod markdown;
mod markdown_edit;
mod mascot;
mod memory;
mod menu;
#[cfg(target_os = "macos")]
mod menu_bar;
mod meters;
mod minimap;
mod model;
mod motion;
mod mouse;
mod multi;
mod new_account;
mod notices;
mod occurrences;
mod order;
mod outside;
mod packs;
mod page_host;
mod pages;
mod palette;
mod panes;
mod pdf;
mod peek;
mod pets;
mod phone_link;
mod picker;
mod pictures;
mod priority;
mod project_icons;
mod rail;
mod reader;
mod reading;
mod recall;
mod replies;
mod repo;
mod repos;
mod resets;
mod review;
mod rich;
mod room;
mod rows;
mod safe;
mod scene;
mod screen_card;
mod search;
mod select;
mod setup;
mod shell_block;
mod shortcut_page;
mod shortcuts;
#[cfg(test)]
mod shots;
mod side;
mod sidebar;
mod signin;
mod sounds;
mod spark;
#[cfg(test)]
mod specimen;
mod speech;
mod spend;
mod split;
mod status;
mod stored;
mod strip;
mod switcher;
mod tab_drag;
mod tabs;
mod talk;
mod terminal;
mod text_size;
mod theme;
mod timeline;
mod tips;
mod title_menu;
mod to_box;
mod together;
mod tool_servers;
mod update;
mod upstream;
mod usage_report;
mod viewers;
mod warnings;
mod welcome;
mod windows;
mod work;
mod writing;
mod zoom;

use eframe::egui;
use slop_factory_webview as webview;
use std::path::PathBuf;

const USAGE: &str = "\
Usage:
  slop-factory [options]                  Start with the server inside
  slop-factory --server <address>         Use a server that runs already
  slop-factory import <from> <to>         Copy a data folder; the original is only read
  slop-factory install [--quiet]          Copy the program to its place on Windows or Linux
  slop-factory uninstall [--quiet]        Remove it again. Threads and data stay

Options:
  --data-dir <folder>    Where the server inside keeps its data. Default: .slop-factory-rust-full/userdata in your home folder
  --port <number>        The port of the server inside. Default: 14073
  --server <address>     Such as http://127.0.0.1:13773, or the whole pairing link of that server
  --state-dir <folder>   Where the window keeps its tabs, drafts and sign-in. Default: beside the data
  --size <width>x<height>
  --text-size <percent>  Instead of the text size of Windows
  --status-port <number> Tells a measuring program on this computer what the window shows. Off unless given
  --status-key <text>    With it that port also gives the session, to a program that asks with ?key=<text>.
                         At least 16 letters, made anew for each run";

pub enum Server {
    Inside { data_dir: PathBuf, port: u16 },
    At(String),
}

pub struct Options {
    pub server: Server,
    pub state_dir: PathBuf,
    /// The size of the window if it was given, instead of that of the last time.
    size: Option<[f32; 2]>,
    /// How much larger everything is drawn, if it was given.
    pub text_scale: Option<f32>,
    pub status_port: Option<u16>,
    /// Who knows it gets the session from that port.
    pub status_key: Option<String>,
    /// True when started with the default folders, not a trial or remote server.
    default_install: bool,
}

enum Command {
    Window(Options),
    Import(PathBuf, PathBuf),
    /// Without asking anything if it is true.
    Install(bool),
    Uninstall(bool),
}

fn command() -> Result<Command, String> {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().is_some_and(|first| first == "import") {
        arguments.remove(0);
        let [from, to] = <[String; 2]>::try_from(arguments).map_err(|_| USAGE)?;
        return Ok(Command::Import(from.into(), to.into()));
    }
    let quiet = arguments.last().is_some_and(|last| last == "--quiet");
    let first = arguments.first().map(String::as_str).filter(|_| arguments.len() == 1 + usize::from(quiet));
    match first {
        Some("install") if cfg!(target_os = "macos") => {
            return Err("On a Mac, move Slop Factory to the Applications folder.".into());
        }
        Some("install") => return Ok(Command::Install(quiet)),
        Some("uninstall") => return Ok(Command::Uninstall(quiet)),
        _ => {}
    }
    if arguments.len() == usize::from(quiet) && std::env::current_exe().is_ok_and(|own| install::is_setup(&own)) {
        return Ok(Command::Install(quiet));
    }
    let (mut server, mut data_dir, mut state_dir) = (None, None, None);
    let mut port = 14073;
    let mut size = None;
    let (mut text_scale, mut status_port, mut status_key) = (None, None, None);
    let mut arguments = arguments.into_iter();
    while let Some(name) = arguments.next() {
        let value = arguments.next().ok_or(USAGE)?;
        match name.as_str() {
            "--server" => server = Some(value.trim_end_matches('/').to_owned()),
            "--data-dir" => data_dir = Some(PathBuf::from(value)),
            "--port" => port = value.parse().map_err(|_| USAGE)?,
            "--state-dir" => state_dir = Some(PathBuf::from(value)),
            "--text-size" => text_scale = Some(text_size::scale_of(value.parse().map_err(|_| USAGE)?)),
            "--status-port" => status_port = Some(value.parse().map_err(|_| USAGE)?),
            "--status-key" if value.len() < 16 => {
                return Err("The text after --status-key opens the session to every program that knows it. Make a new one of at least 16 letters for each run.".into());
            }
            "--status-key" => status_key = Some(value),
            "--size" => {
                let (width, height) = value.split_once('x').ok_or(USAGE)?;
                size = Some([width.parse().map_err(|_| USAGE)?, height.parse().map_err(|_| USAGE)?]);
            }
            _ => return Err(USAGE.into()),
        }
    }
    let default_install = server.is_none() && data_dir.is_none() && state_dir.is_none();
    let home = std::env::home_dir().map(|home| home.join(".slop-factory-rust-full"));
    let missing = "No home folder was found, so name the folders with --data-dir and --state-dir.";
    let (server, usual) = match server {
        Some(address) => (Server::At(address), home),
        None => {
            let data_dir = data_dir.or_else(|| Some(home?.join("userdata"))).ok_or(missing)?;
            let beside = data_dir.parent().map(PathBuf::from);
            (Server::Inside { data_dir, port }, beside)
        }
    };
    let state_dir = state_dir.or_else(|| Some(usual?.join("window"))).ok_or(missing)?;
    if state_dir.components().any(|part| part.as_os_str().eq_ignore_ascii_case(".t3")) {
        return Err("The folder .t3 belongs to the normal Slop Factory. Choose another one.".into());
    }
    // A link can lead there under another name, and the system knows the real one.
    let state_dir = slop_factory_server::check_allowed(&state_dir).map_err(|error| error.to_string())?;
    Ok(Command::Window(Options { server, state_dir, size, text_scale, status_port, status_key, default_install }))
}

/// Says in a window why the program cannot start, because on Windows it has no console.
struct Problem(String);

impl eframe::App for Problem {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let area = ui.max_rect().shrink(24.0);
        theme::fill(ui.painter(), ui.max_rect(), 0.0, theme::canvas());
        let look = theme::sm(theme::text());
        let look = if self.0.starts_with("Usage") { look.size(12.0, 18.0).mono() } else { look };
        let text = look.wrap(ui.painter(), &self.0, area.width());
        ui.painter().galley(area.min, text, theme::text());
    }
}

/// `scale` is how much larger everything is drawn: the window is made before it can be told.
fn window(size: [f32; 2], pos: Option<[f32; 2]>, full: bool, scale: f32) -> eframe::NativeOptions {
    let size = size.map(|side| side * scale);
    let least = zoom::SMALLEST * scale;
    let mut viewport = egui::ViewportBuilder::default().with_title("Slop Factory").with_inner_size(size);
    if let Some([x, y]) = pos
        && !full
    {
        viewport = viewport.with_position(egui::pos2(x * scale, y * scale));
    }
    let viewport = under_title_bar(viewport.with_maximized(full).with_icon(icon()));
    eframe::NativeOptions { viewport: viewport.with_min_inner_size(least), ..Default::default() }
}

/// On a Mac the window reaches up to its upper edge, with the three lights over the strip of projects.
pub fn under_title_bar(window: egui::ViewportBuilder) -> egui::ViewportBuilder {
    if !cfg!(target_os = "macos") {
        return window;
    }
    window.with_fullsize_content_view(true).with_title_shown(false).with_titlebar_shown(false)
}

/// The logo, for the window, the taskbar and notifications.
const LOGO: &[u8] = include_bytes!("../../assets/prod/slop-black-web-icon-192x192.png");

fn icon() -> egui::IconData {
    let logo = image::load_from_memory(LOGO).expect("the logo is a picture").into_rgba8();
    egui::IconData { width: logo.width(), height: logo.height(), rgba: logo.into_raw() }
}

fn show_problem(problem: String) -> std::process::ExitCode {
    eprintln!("{problem}");
    show(problem);
    std::process::ExitCode::FAILURE
}

/// A small window with a few words.
fn show(problem: String) {
    let scale = text_size::scale();
    let _ = eframe::run_native(
        "slop-factory",
        window([900.0, 360.0], None, false, scale),
        Box::new(move |context| {
            theme::install(&context.egui_ctx);
            context.egui_ctx.set_zoom_factor(scale);
            Ok(Box::new(Problem(problem)))
        }),
    );
}

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "macos")]
    mac::take_login_path();
    cleartype::follow_system();
    let options = match command() {
        Ok(Command::Window(options)) => options,
        Ok(Command::Import(from, to)) => {
            return match slop_factory_server::import(&from, &to) {
                Ok(()) => {
                    // Without a console on Windows nobody would see that it is done.
                    if cfg!(windows) {
                        show(format!("The threads were copied to {}", to.display()));
                    }
                    std::process::ExitCode::SUCCESS
                }
                Err(error) => show_problem(error.to_string()),
            };
        }
        Ok(Command::Install(quiet)) => return setup::install(quiet),
        Ok(Command::Uninstall(quiet)) => return setup::uninstall(quiet),
        Err(problem) => return show_problem(problem),
    };
    // Launching the app again while an instance is already running opens a new window in the existing
    // instance, sharing one backend server, database and memory pool.
    if options.status_port.is_none()
        && matches!(options.server, Server::Inside { .. })
        && slop_factory::cli_wire::connect(&options.state_dir, 0, slop_factory::cli_wire::Action::NewWindow).is_ok()
    {
        return std::process::ExitCode::SUCCESS;
    }
    if let Server::Inside { data_dir, .. } = &options.server {
        advanced::put_backup_in_place(data_dir, &options.state_dir);
    }
    control::provide_cli(&options.state_dir);
    if options.default_install {
        install::register();
        slop_factory_server::keychain::use_own_key();
    }
    safe::note_problems(&options.state_dir);
    let stored = stored::Stored::read(&options.state_dir);
    let last = stored.window.unwrap_or(([1440.0, 900.0], false));
    let pos = options.size.is_none().then_some(stored.window_pos).flatten();
    let level = zoom::known(stored.zoom);
    let (size, full) = options.size.map_or(last, |size| (size, false));
    let scale = options.text_scale.unwrap_or_else(text_size::scale);
    let folders = match &options.server {
        Server::Inside { data_dir, .. } => Some((data_dir.clone(), options.state_dir.clone())),
        Server::At(_) => None,
    };
    let run = move || {
        eframe::run_native(
            "slop-factory",
            window(size, pos, full, scale * level),
            Box::new(move |context| {
                zoom::begin(&context.egui_ctx, scale, level);
                let status =
                    status::Status::listen(options.status_port, options.status_key.clone(), &context.egui_ctx)?;
                let control = control::Control::start(&options.state_dir, windows::waker(&context.egui_ctx))
                    .unwrap_or_else(|error| {
                        eprintln!("Could not start the CLI connection: {error}");
                        control::Control::default()
                    });
                let mut windows = windows::Windows::new(app::App::new(&context.egui_ctx, options, status));
                windows.control = control;
                Ok(Box::new(windows))
            }),
        )
    };
    match safe::tried(run) {
        Some(Ok(())) => {
            if let Some((data, state)) = folders {
                update::finish(&data, &state);
            }
            if advanced::starts_again() {
                safe::start_again();
            }
            std::process::ExitCode::SUCCESS
        }
        // What was open is gone, but a new start brings it back.
        None if safe::start_again() => std::process::ExitCode::SUCCESS,
        None => std::process::ExitCode::FAILURE,
        Some(Err(error)) => {
            eprintln!("The window could not open: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
