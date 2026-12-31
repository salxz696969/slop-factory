//! The menus at the top of the screen of a Mac. They offer commands that the app has anyway, with their keys.

use crate::app::App;
use crate::keys::Chord;
use crate::webview::mac::{self, Keys, Line, Menu};
use eframe::egui::{self, Ui, ViewportCommand};

const CUT: &str = "edit.cut";
const COPY: &str = "edit.copy";
const PASTE: &str = "edit.paste";

/// The menus after that of the program. An empty name is a line between groups.
const MENUS: [(&str, &[(&str, &str)]); 6] = [
    (
        "File",
        &[
            ("chat.new", "New Thread"),
            ("chat.newIn", "New Thread In..."),
            ("window.new", "New Window"),
            ("", ""),
            ("project.existing", "Open Project..."),
            ("project.new", "New Project..."),
            ("", ""),
            ("composer.attach", "Attach Files..."),
            ("filePicker.toggle", "Go to File..."),
        ],
    ),
    (
        "Edit",
        &[
            (CUT, "Cut"),
            (COPY, "Copy"),
            (PASTE, "Paste"),
            ("", ""),
            ("chat.find", "Find in Thread"),
            ("threadSearch.focus", "Search Threads"),
            ("projectSearch.toggle", "Search in Files"),
            ("commandPalette.toggle", "Search Everything"),
        ],
    ),
    (
        "View",
        &[
            ("sidebar.toggle", "Agents"),
            ("layout.files", "Files"),
            ("diff.toggle", "Changes"),
            ("preview.toggle", "Browser"),
            ("repo.toggle", "Repo"),
            ("terminal.toggle", "Terminal"),
            ("side.toggle", "Side Chat"),
            ("", ""),
            ("usage.open", "Usage"),
            ("activity.open", "Activity"),
            ("look.open", "Look"),
        ],
    ),
    (
        "Agent",
        &[
            ("thread.approve", "Allow"),
            ("thread.decline", "No"),
            ("thread.stop", "Stop"),
            ("thread.restart", "Restart"),
            ("", ""),
            ("modelPicker.toggle", "Model..."),
            ("composer.mode", "Access..."),
            ("", ""),
            ("thread.rename", "Rename..."),
            ("thread.pin", "Pin or Unpin"),
            ("thread.settle", "Archive"),
            ("thread.copyReference", "Copy Link"),
        ],
    ),
    ("Window", &[]),
    ("Help", &[("shortcuts.open", "Keyboard Shortcuts"), ("update.open", "Updates")]),
];

/// How a Mac writes these keys. Those that it has no sign for are left out.
fn keys(chord: &Chord) -> Option<Keys> {
    let key = match chord.key.as_str() {
        "arrowup" => "\u{f700}",
        "arrowdown" => "\u{f701}",
        "arrowleft" => "\u{f702}",
        "arrowright" => "\u{f703}",
        "enter" => "\r",
        "backspace" => "\u{8}",
        "f2" => "\u{f705}",
        "f5" => "\u{f708}",
        "f6" => "\u{f709}",
        key if key.chars().count() == 1 => key,
        _ => return None,
    };
    let held = chord.modifiers;
    Some(Keys { key: key.into(), command: held.ctrl, control: false, shift: held.shift, option: held.alt })
}

impl App {
    fn menu_line(&self, id: &str, name: &str) -> Line {
        let edits = |key: &str| Some(Keys { key: key.into(), command: true, ..Keys::default() });
        let keys = match id {
            "" => return Line::Rule,
            CUT => edits("x"),
            COPY => edits("c"),
            PASTE => edits("v"),
            _ => self.shortcuts.chords(id).first().and_then(keys),
        };
        Line::Own { id: id.into(), name: name.into(), keys }
    }

    /// The line for the settings, which a Mac has in the menu of the program, and the menus after that.
    pub fn menus(&self) -> (Line, Vec<Menu>) {
        let menus = MENUS.iter().map(|(name, lines)| {
            let lines = match *name {
                "Window" => vec![Line::Minimize, Line::Zoom],
                _ => lines.iter().map(|(id, name)| self.menu_line(id, name)).collect(),
            };
            Menu { name: (*name).into(), lines }
        });
        (self.menu_line("settings.open", "Settings..."), menus.collect())
    }

    /// Does what was chosen in the menus while this window was in front.
    pub fn follow_menus(&mut self, ui: &Ui) {
        for id in std::mem::take(&mut self.chosen_in_menus) {
            let edit = match id.as_str() {
                CUT => Some(ViewportCommand::RequestCut),
                COPY => Some(ViewportCommand::RequestCopy),
                PASTE => Some(ViewportCommand::RequestPaste),
                _ => None,
            };
            if let Some(edit) = edit {
                let page = match id.as_str() {
                    CUT => "cut",
                    COPY => "copy",
                    _ => "paste",
                };
                if crate::webview::edit(page) {
                    continue;
                }
                ui.ctx().send_viewport_cmd(edit);
                continue;
            }
            // What is asked for would come up behind it.
            self.sheet = None;
            if self.run_command(ui, &id) {
                self.log_command(&id, None);
            }
        }
    }
}

/// The menus as they were shown last, and when.
#[derive(Default)]
pub struct MenuBar {
    shown: Option<(Line, Vec<Menu>)>,
    looked: f64,
}

impl MenuBar {
    /// Shows the menus again when a key has changed, and gives what was chosen in them.
    pub fn follow(&mut self, app: &App, ctx: &egui::Context) -> Vec<String> {
        let now = ctx.input(|input| input.time);
        if self.shown.is_none() || now - self.looked > 2.0 {
            self.looked = now;
            let menus = app.menus();
            if self.shown.as_ref() != Some(&menus) {
                let again = ctx.clone();
                mac::show_menus(&menus.1, &menus.0, move || again.request_repaint_of(egui::ViewportId::ROOT));
                self.shown = Some(menus);
            }
        }
        mac::show_waiting(app.waiting_threads());
        mac::chosen()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake::window;

    #[test]
    fn the_menus_offer_only_what_the_app_can_do() {
        for (menu, lines) in MENUS {
            for (id, _) in lines.iter().filter(|(id, _)| !id.is_empty() && !id.starts_with("edit.")) {
                assert!(crate::commands::find(id).is_some(), "{menu}: {id}");
            }
        }
        let (app, _wire) = window();
        let (settings, menus) = app.menus();
        assert!(matches!(settings, Line::Own { id, keys: Some(keys), .. } if id == "settings.open" && keys.key == ","));
        let Line::Own { keys: Some(new), .. } = &menus[0].lines[0] else { panic!("New Thread has keys") };
        assert_eq!((new.key.as_str(), new.command, new.shift), ("n", true, false));
    }

    #[test]
    fn a_line_does_what_its_command_does() {
        let (mut app, _wire) = window();
        app.chosen_in_menus = vec!["terminal.toggle".into(), "usage.open".into()];
        let ctx = app.ctx.clone();
        ctx.run_ui(egui::RawInput::default(), |ui| app.follow_menus(ui)).textures_delta.clear();
        assert!(app.terminals.shown && app.sheet == Some(crate::pages::Sheet::Usage));
        assert!(app.chosen_in_menus.is_empty());
    }
}
