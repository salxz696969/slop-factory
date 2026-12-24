//! Slop Factory with its screens written in Rust. It speaks to the same servers as the web app.
#![allow(dead_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod bar;
mod client;
mod clock;
mod composer;
mod highlight;
mod markdown;
mod model;
mod sidebar;
mod stored;
mod theme;
mod timeline;

use eframe::egui;
use std::path::PathBuf;

const USAGE: &str = "\
Usage: slop-factory --server <address or pairing link> [options]

Options:
  --server <address>     The server to use, such as http://127.0.0.1:13773, or its whole pairing link
  --state-dir <folder>   Where the window keeps its tabs, drafts and sign-in
  --size <width>x<height>";

pub struct Options {
    pub server: String,
    pub state_dir: PathBuf,
    size: [f32; 2],
}

fn options() -> Result<Options, String> {
    let mut server = None;
    let mut state_dir = None;
    let mut size = [1440.0, 900.0];
    let mut arguments = std::env::args().skip(1);
    while let Some(name) = arguments.next() {
        let value = arguments.next().ok_or(USAGE)?;
        match name.as_str() {
            "--server" => server = Some(value.trim_end_matches('/').to_owned()),
            "--state-dir" => state_dir = Some(PathBuf::from(value)),
            "--size" => {
                let (width, height) = value.split_once('x').ok_or(USAGE)?;
                size = [width.parse().map_err(|_| USAGE)?, height.parse().map_err(|_| USAGE)?];
            }
            _ => return Err(USAGE.into()),
        }
    }
    let state_dir = match state_dir {
        Some(folder) => folder,
        None => default_state_dir().ok_or("No home folder was found, so name a folder with --state-dir.")?,
    };
    let forbidden = state_dir.components().any(|part| part.as_os_str().eq_ignore_ascii_case(".t3"));
    if forbidden {
        return Err("The folder .t3 belongs to the normal Slop Factory. Choose another one.".into());
    }
    Ok(Options { server: server.ok_or(USAGE)?, state_dir, size })
}

fn default_state_dir() -> Option<PathBuf> {
    let folder = match std::env::var_os("LOCALAPPDATA") {
        Some(local) => PathBuf::from(local),
        None => std::env::home_dir()?.join(".local").join("share"),
    };
    Some(folder.join("SlopFactoryRust"))
}

fn main() -> std::process::ExitCode {
    let options = match options() {
        Ok(options) => options,
        Err(problem) => {
            eprintln!("{problem}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Slop Factory")
            .with_inner_size(options.size)
            .with_min_inner_size([480.0, 320.0]),
        ..Default::default()
    };
    let started = eframe::run_native(
        "slop-factory",
        native,
        Box::new(move |context| Ok(Box::new(app::App::new(&context.egui_ctx, &options)))),
    );
    match started {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("The window could not open: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
