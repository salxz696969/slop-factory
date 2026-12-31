//! The page with what few people change: what the app looks after by itself, backups and screen readers. Also saving
//! one chat as a file.

use crate::actions::Question;
use crate::app::{App, Topic};
use crate::composer::button;
use crate::pages::{segments, switch};
use crate::theme::{self, Icon, icons, sm};
use eframe::egui::{Rect, Ui, ViewportCommand, ViewportId, pos2, vec2};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};

const LINE: f32 = 52.0;
/// The choices of `keepProjectsFresh`, and their names.
const FRESH: [&str; 3] = ["off", "fetch", "pull"];
const FRESH_NAMES: [&str; 3] = ["Off", "Check", "Check and pull"];

/// The program starts again once its windows are closed.
static STARTS_AGAIN: AtomicBool = AtomicBool::new(false);
/// What to say about a backup that was put in place at this start.
static NEWS: Mutex<Option<String>> = Mutex::new(None);

#[derive(Default)]
pub struct Advanced {
    /// A backup is being written or read.
    busy: bool,
    chosen: Option<mpsc::Receiver<Option<PathBuf>>>,
}

pub fn starts_again() -> bool {
    STARTS_AGAIN.load(Ordering::Relaxed)
}

/// Before anything is read: a backup that waits takes the place of the data.
pub fn put_backup_in_place(data: &Path, window: &Path) {
    let words = match slop_factory_server::put_in_place(data, window) {
        Ok(None) => return,
        Ok(Some(before)) => {
            format!("Everything from the backup is back. What was here before is in {}", before.display())
        }
        Err(error) => format!("The backup could not be put in place: {error}"),
    };
    *NEWS.lock().unwrap_or_else(|held| held.into_inner()) = Some(words);
}

fn downloads() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_else(std::env::temp_dir);
    Some(home.join("Downloads")).filter(|it| it.is_dir()).unwrap_or(home)
}

/// A name in this folder that no file has yet: "Cart.md", then "Cart 2.md".
fn free_name(folder: &Path, name: &str) -> PathBuf {
    let (stem, end) = name.rsplit_once('.').unwrap_or((name, "txt"));
    let names = std::iter::once(name.to_owned()).chain((2..).map(|number| format!("{stem} {number}.{end}")));
    let mut free = names.map(|name| folder.join(name)).filter(|file| !file.exists());
    free.next().expect("some number is free")
}

/// Shows the file in the program that the system has for folders.
fn show_in_folder(file: &Path) {
    if cfg!(test) {
        return;
    }
    #[cfg(target_os = "macos")]
    let started = std::process::Command::new("/usr/bin/open").arg("-R").arg(file).spawn();
    #[cfg(windows)]
    let started = {
        use std::os::windows::process::CommandExt;
        // It takes the comma and the quotes only like this.
        let place = format!("/select,\"{}\"", file.display());
        std::process::Command::new("explorer.exe").raw_arg(place).spawn()
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let started = std::process::Command::new("xdg-open").arg(file.parent().unwrap_or(file)).spawn();
    if let Err(error) = started {
        eprintln!("The folder could not be shown: {error}");
    }
}

#[cfg(target_os = "macos")]
fn ask_for_backup(ctx: &eframe::egui::Context) -> Option<mpsc::Receiver<Option<PathBuf>>> {
    let (send, receive) = mpsc::channel();
    let ctx = ctx.clone();
    let asks = crate::webview::mac::choose("Choose a backup", Some(&downloads()), false, move |chosen| {
        let _ = send.send(chosen.into_iter().next());
        ctx.request_repaint();
    });
    asks.then_some(receive)
}

#[cfg(windows)]
fn ask_for_backup(ctx: &eframe::egui::Context) -> Option<mpsc::Receiver<Option<PathBuf>>> {
    let (send, receive) = mpsc::channel();
    let (owner, answered) = (crate::webview::owner(), crate::windows::answered(ctx));
    std::thread::spawn(move || {
        let dialog = crate::dialogs::file_dialog(owner.as_ref()).set_title("Choose a backup");
        let _ = send.send(dialog.add_filter("Backup", &["slopbackup"]).set_directory(downloads()).pick_file());
        answered();
    });
    Some(receive)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn ask_for_backup(_: &eframe::egui::Context) -> Option<mpsc::Receiver<Option<PathBuf>>> {
    None
}

/// A card with one line for each choice.
struct Card<'a> {
    ui: &'a Ui,
    area: Rect,
    line: f32,
}

impl<'a> Card<'a> {
    fn new(ui: &'a Ui, left: f32, width: f32, top: f32, (icon, title): (Icon, &str), lines: usize) -> Self {
        icon.at(ui.painter(), pos2(left + 16.0, top + 4.0), 16.0, theme::text());
        sm(theme::text()).size(16.0, 24.0).weight(600.0).label(ui, pos2(left + 40.0, top), title);
        let area = Rect::from_min_size(pos2(left, top + 36.0), vec2(width, LINE * lines as f32));
        theme::fill(ui.painter(), area, 12.0, theme::popup_card());
        Card { ui, area, line: area.top() }
    }

    /// The words of the next line. Gives its top.
    fn next(&mut self, words: &str) -> f32 {
        let top = self.line;
        if top > self.area.top() {
            theme::rule(self.ui.painter(), self.area.left() + 16.0, self.area.right() - 16.0, top, theme::border());
        }
        sm(theme::text()).weight(500.0).label(self.ui, pos2(self.area.left() + 17.0, top + 16.0), words);
        self.line = top + LINE;
        top
    }

    /// A line with a switch. Gives whether it was turned.
    fn switch(&mut self, words: &str, on: bool) -> bool {
        let top = self.next(words);
        switch(self.ui, pos2(self.area.right() - 46.0, top + 17.0), words, on).clicked()
    }
}

impl App {
    /// The server works on this computer, so that it can write a file here.
    fn has_files_here(&self) -> bool {
        ["//127.0.0.1", "//localhost", "//[::1]"].iter().any(|host| self.address.contains(host))
    }

    pub fn advanced_page(&mut self, ui: &mut Ui, left: f32, width: f32, top: f32) -> f32 {
        let settings = self.config.settings.clone();
        let mut card = Card::new(ui, left, width, top, (icons::CLOCK, "In the background"), 3);
        let awake = settings["keepAwakeWhileAgentsWork"] != false;
        if card.switch("Keep the computer awake while agents work", awake) {
            self.change_settings(json!({ "keepAwakeWhileAgentsWork": !awake }));
        }
        let line = card.next("Get new commits for projects");
        let now = FRESH.iter().position(|it| settings["keepProjectsFresh"] == *it).unwrap_or(0);
        let hints = ["", "Only looks what is new", "Also brings it in, when nothing is changed and no agent works"];
        let hints = hints.map(str::to_owned);
        if let Some(chosen) = segments(ui, card.area.right() - 16.0, line + 12.0, &FRESH_NAMES, now, &hints) {
            self.change_settings(json!({ "keepProjectsFresh": FRESH[chosen] }));
        }
        let removes = settings["storageCleanup"]["worktreeOnDelete"] == true;
        if card.switch("Remove the worktrees of deleted chats", removes) {
            self.change_settings(json!({ "storageCleanup": { "worktreeOnDelete": !removes } }));
        }
        let mut bottom = card.area.bottom();

        if self.has_files_here() {
            let mut card = Card::new(ui, left, width, bottom + 32.0, (icons::ARCHIVE, "Backup"), 1);
            let line = card.next("All chats and settings, without passwords");
            let right = card.area.right() - 16.0;
            let place = |from: f32| Rect::from_min_size(pos2(right - from, line + 10.0), vec2(92.0, 32.0));
            let words = if self.advanced.busy { "Working…" } else { "Back up" };
            if button(ui, place(92.0), words, "back up", false).clicked() && !self.advanced.busy {
                self.back_up();
            }
            if button(ui, place(192.0), "Restore…", "restore", false).clicked() && !self.advanced.busy {
                self.choose_backup();
            }
            bottom = card.area.bottom();
        }

        let mut card = Card::new(ui, left, width, bottom + 32.0, (icons::EYE, "Accessibility"), 1);
        let reads = crate::reader::is_on(ui.ctx());
        if card.switch("Screen reader support", reads) {
            crate::reader::choose(ui.ctx(), !reads);
        }
        card.area.bottom()
    }

    pub fn back_up(&mut self) {
        let day = chrono::Local::now().format("%Y-%m-%d");
        let file = free_name(&downloads(), &format!("Slop Factory {day}.slopbackup"));
        self.advanced.busy = true;
        self.ask("backup.save", json!({ "to": file, "window": self.stored.folder }), Topic::BackedUp);
    }

    pub fn hear_backed_up(&mut self, outcome: Result<Value, String>) {
        self.advanced.busy = false;
        match outcome {
            Ok(answer) => {
                self.say("The backup is in Downloads");
                show_in_folder(Path::new(answer["file"].as_str().unwrap_or_default()));
            }
            Err(problem) => self.say(problem),
        }
    }

    fn choose_backup(&mut self) {
        if self.advanced.chosen.is_none() {
            self.advanced.chosen = ask_for_backup(&self.ctx);
            if self.advanced.chosen.is_none() {
                self.say("In a terminal: slop restore <file>");
            }
        }
    }

    /// What arrived since the last picture.
    pub fn follow_advanced(&mut self) {
        let news = NEWS.try_lock().ok().and_then(|mut news| news.take());
        if let Some(news) = news {
            self.say(news);
        }
        match self.advanced.chosen.as_ref().map(mpsc::Receiver::try_recv) {
            None | Some(Err(mpsc::TryRecvError::Empty)) => {}
            Some(answer) => {
                self.advanced.chosen = None;
                if let Ok(Some(file)) = answer {
                    self.question = Some(Question::Restore(file));
                }
            }
        }
    }

    pub fn restore(&mut self, file: &Path) {
        self.advanced.busy = true;
        self.ask("backup.restore", json!({ "from": file }), Topic::Restored);
    }

    pub fn hear_restored(&mut self, outcome: Result<Value, String>) {
        self.advanced.busy = false;
        match outcome {
            Ok(_) => {
                STARTS_AGAIN.store(true, Ordering::Relaxed);
                self.ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
            }
            Err(problem) => self.say(problem),
        }
    }

    /// Saves a chat as a text file.
    pub fn save_chat(&mut self, thread: &str) {
        self.ask("thread.export", json!({ "threadId": thread }), Topic::ChatWritten);
    }

    pub fn hear_chat_written(&mut self, outcome: Result<Value, String>) {
        let written = outcome.and_then(|answer| {
            let file = free_name(&downloads(), answer["name"].as_str().unwrap_or("Chat.md"));
            let text = answer["text"].as_str().unwrap_or_default();
            std::fs::write(&file, text).map_err(|error| format!("The chat could not be saved: {error}"))?;
            Ok(file)
        });
        match written {
            Ok(file) => {
                self.say("The chat is in Downloads");
                show_in_folder(&file);
            }
            Err(problem) => self.say(problem),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_never_takes_the_place_of_another() {
        let folder = std::env::temp_dir().join(format!("slop-names-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(free_name(&folder, "A.b.md"), folder.join("A.b.md"));
        std::fs::write(folder.join("A.b.md"), "").unwrap();
        std::fs::write(folder.join("A.b 2.md"), "").unwrap();
        assert_eq!(free_name(&folder, "A.b.md"), folder.join("A.b 3.md"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_backup_that_cannot_be_read_closes_nothing() {
        let (mut app, mut wire) = crate::app::fake::window();
        app.restore(Path::new("/a.slopbackup"));
        assert!(app.advanced.busy);
        let (request, payload) = wire.asked("backup.restore");
        assert_eq!(payload["from"], "/a.slopbackup");
        app.finish(request, Err("This is not a backup of Slop Factory.".into()));
        assert!(!app.advanced.busy && !starts_again());
        assert!(app.notice.as_ref().is_some_and(|(words, _)| words.starts_with("This is not")));
    }
}
