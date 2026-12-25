//! What the window remembers between two starts. The web app keeps the same in the browser.

use crate::attach::Kept;
use crate::drafts::Editing;
use crate::edit::Unsaved;
use crate::viewers::View;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    /// The session with each server, by its address. Whoever reads this can use the server.
    pub sessions: BTreeMap<String, String>,
    /// The projects with a tab, in order. The laptop's tab is always there.
    pub tabs: Vec<String>,
    pub active: Option<String>,
    /// The first start opens a tab for each project in use. After that the tabs are the person's.
    pub started: bool,
    /// The thread each tab last showed.
    pub open: BTreeMap<String, String>,
    pub collapsed: BTreeSet<String>,
    pub sidebar_hidden: bool,
    /// How wide the chat is beside a view.
    pub chat_width: Option<f32>,
    /// The color of the bar for projects whose picture has none, by project.
    pub bar_colors: BTreeMap<String, String>,
    /// The part of the usage page and its number of days.
    pub usage_tab: u8,
    pub usage_days: u16,
    /// Changes stand side by side.
    pub split_changes: bool,
    /// Long lines of changes go on beyond the edge instead of in the next row.
    pub long_lines: bool,
    /// Text that was typed and not sent, by thread.
    pub drafts: BTreeMap<String, String>,
    /// The reply that the next message of a thread answers.
    pub replies: BTreeMap<String, Value>,
    /// What drafts name besides, such as a comment on a line, by the id in their link.
    pub records: BTreeMap<String, Value>,
    /// The waiting message that is changed in the box of a thread.
    pub editing: BTreeMap<String, Editing>,
    /// An idea that was typed and not saved.
    pub idea: String,
    /// The files of drafts.
    pub files: BTreeMap<String, Vec<Kept>>,
    /// Changed files that are not saved, by their folder and path.
    pub edits: BTreeMap<String, Unsaved>,
    /// The views beside each thread, and which one was in front.
    pub views: BTreeMap<String, (Vec<View>, usize)>,
    /// The tabs of the browser, the pages it visited and its profiles.
    pub browser: crate::browser::Kept,
    /// Which terminals of a thread stand together.
    pub terminals: BTreeMap<String, Vec<crate::panes::Group>>,
    /// The size of the window, and whether it filled the screen.
    pub window: Option<([f32; 2], bool)>,
    /// The other windows that were open, to open them again. They have no sessions of their own here.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<Stored>,
    #[serde(skip)]
    file: PathBuf,
    /// The folder of that file, which all windows share.
    #[serde(skip)]
    pub folder: PathBuf,
    /// What the file holds.
    #[serde(skip)]
    written: String,
}

impl Stored {
    /// What another window starts with: one project, or none yet.
    pub fn for_another(&self, project: Option<String>) -> Stored {
        Stored {
            sessions: self.sessions.clone(),
            tabs: project.iter().cloned().collect(),
            active: project,
            started: true,
            collapsed: self.collapsed.clone(),
            chat_width: self.chat_width,
            split_changes: self.split_changes,
            long_lines: self.long_lines,
            bar_colors: self.bar_colors.clone(),
            browser: self.browser.for_another(),
            folder: self.folder.clone(),
            ..Stored::default()
        }
    }

    /// This window as the file of the first one remembers it.
    pub fn as_other(&self) -> Stored {
        Stored {
            sessions: BTreeMap::new(),
            others: Vec::new(),
            file: PathBuf::new(),
            folder: PathBuf::new(),
            written: String::new(),
            ..self.clone()
        }
    }

    /// Goes on in the file of a window that closes.
    pub fn take_place_of(&mut self, other: &mut Stored) {
        self.file = std::mem::take(&mut other.file);
    }

    pub fn read(folder: &Path) -> Self {
        let file = folder.join("window.json");
        let text = std::fs::read_to_string(&file);
        let stored = text.as_ref().ok().and_then(|text| serde_json::from_str::<Stored>(text).ok());
        if stored.is_none() && file.exists() {
            // It cannot be read now, but its drafts must not be written over.
            let _ = std::fs::rename(&file, folder.join("window-unreadable.json"));
        }
        let text = text.ok().filter(|_| stored.is_some()).unwrap_or_default();
        Stored { file, folder: folder.to_owned(), written: text, ..stored.unwrap_or_default() }
    }

    /// Writes the file if something changed, and gives whether it did. What could not be written counts as
    /// changed, so it is tried again.
    pub fn save(&mut self) -> std::io::Result<bool> {
        self.drop_old_records();
        // Only the first window has a file.
        if self.file.as_os_str().is_empty() {
            return Ok(false);
        }
        let text = serde_json::to_string_pretty(self)?;
        if text == self.written {
            return Ok(false);
        }
        replace(&self.file, &text)?;
        self.written = text;
        Ok(true)
    }
}

fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let new = file.with_extension("new");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&new)?.write_all(text.as_bytes())?;
    std::fs::rename(new, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_comes_back_as_it_was() {
        let folder = std::env::temp_dir().join(format!("slop-factory-stored-{}", std::process::id()));
        let mut stored = Stored::read(&folder);
        stored.tabs = vec!["a".into()];
        stored.drafts.insert("t".into(), "ខ្មែរ".into());
        assert!(stored.save().unwrap() && !stored.save().unwrap());
        // What could not be written is tried again, and not taken for written.
        std::fs::create_dir(folder.join("window.new")).unwrap();
        stored.collapsed.insert("c".into());
        assert!(stored.save().is_err());
        std::fs::remove_dir(folder.join("window.new")).unwrap();
        assert!(stored.save().unwrap());
        let again = Stored::read(&folder);
        assert!(again.collapsed.contains("c"));
        assert_eq!(again.tabs, ["a"]);
        assert_eq!(again.drafts["t"], "ខ្មែរ");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
