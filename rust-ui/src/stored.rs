//! What the window remembers between two starts. The web app keeps the same in the browser.

use crate::attach::Kept;
use crate::drafts::{Answers, Editing, UnderWay};
use crate::edit::Unsaved;
use crate::viewers::{View, Viewers};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The session with each server, by its address. Whoever has one can use the server, so on Windows the file
/// holds them only as this user of the computer can read them, and on a Mac with a key from its keychain. Elsewhere
/// only this user can open the file.
#[derive(Clone, Default)]
pub struct Sessions {
    open: BTreeMap<String, String>,
    /// The same for the file. Windows makes another text of it each time, so each is made once.
    sealed: BTreeMap<String, String>,
}

#[cfg(windows)]
const SEALED: &str = "windows:";

#[cfg(windows)]
fn seal(secret: &str) -> Option<String> {
    let bytes = windows_dpapi::encrypt_data(secret.as_bytes(), windows_dpapi::Scope::User, None).ok()?;
    Some(SEALED.to_owned() + &bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>())
}

#[cfg(windows)]
fn unseal(text: &str) -> Option<String> {
    // Earlier versions wrote it as it is. It is sealed with the next change of the file.
    let Some(hex) = text.strip_prefix(SEALED) else { return Some(text.to_owned()) };
    let byte = |place: usize| u8::from_str_radix(hex.get(place..place + 2)?, 16).ok();
    let bytes: Option<Vec<u8>> = (0..hex.len()).step_by(2).map(byte).collect();
    String::from_utf8(windows_dpapi::decrypt_data(&bytes?, windows_dpapi::Scope::User, None).ok()?).ok()
}

#[cfg(not(windows))]
use slop_factory_server::keychain::{seal, unseal};

impl Sessions {
    pub fn get(&self, address: &str) -> Option<&String> {
        self.open.get(address)
    }

    pub fn insert(&mut self, address: String, session: String) {
        // Without the help of the system it is not written down, and the next start signs in again.
        match seal(&session) {
            Some(sealed) => self.sealed.insert(address.clone(), sealed),
            None => self.sealed.remove(&address),
        };
        self.open.insert(address, session);
    }

    pub fn remove(&mut self, address: &str) {
        self.open.remove(address);
        self.sealed.remove(address);
    }
}

impl Serialize for Sessions {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        self.sealed.serialize(to)
    }
}

impl<'de> Deserialize<'de> for Sessions {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let mut sessions = Sessions::default();
        for (address, text) in BTreeMap::<String, String>::deserialize(from)? {
            // What another user or computer sealed is of no use here.
            let Some(session) = unseal(&text) else { continue };
            if text == session {
                sessions.insert(address, session);
            } else {
                sessions.sealed.insert(address.clone(), text);
                sessions.open.insert(address, session);
            }
        }
        Ok(sessions)
    }
}

/// One project tab in the top strip. Multiple tabs can point to the same project, each with its own
/// independent thread and drafts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectTab {
    /// Unique identifier of this tab. For the first tab of a project this is usually the project id itself.
    pub id: String,
    /// The project shown in this tab.
    pub project: String,
    /// The thread last shown in this tab (`None` for the new-thread page).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
}

impl ProjectTab {
    pub fn of(project: impl Into<String>) -> Self {
        let project = project.into();
        ProjectTab { id: project.clone(), project, thread: None }
    }

    pub fn with_id(id: impl Into<String>, project: impl Into<String>, thread: Option<String>) -> Self {
        ProjectTab { id: id.into(), project: project.into(), thread }
    }

    /// True when this tab uses its own unique id rather than the legacy project id.
    pub fn is_distinct(&self) -> bool {
        !self.id.is_empty() && self.id != self.project
    }
}

fn deserialize_tabs<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Vec<ProjectTab>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Legacy(String),
        Tab(ProjectTab),
    }
    let entries = Vec::<Entry>::deserialize(from)?;
    Ok(entries
        .into_iter()
        .map(|entry| match entry {
            Entry::Legacy(project) => ProjectTab::of(project),
            Entry::Tab(mut tab) => {
                if tab.id.is_empty() {
                    tab.id.clone_from(&tab.project);
                }
                tab
            }
        })
        .collect())
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    pub sessions: Sessions,
    /// The project tabs in order. The laptop's Home tab is always first and not listed here.
    #[serde(deserialize_with = "deserialize_tabs")]
    pub tabs: Vec<ProjectTab>,
    /// The list shows the agents of the project in front only, and not those of all.
    pub one_project: bool,
    pub active: Option<String>,
    /// When each project was opened last, for the list of them.
    pub used: BTreeMap<String, i64>,
    /// The first start opens a tab for each project in use. After that the tabs are the person's.
    pub started: bool,
    /// The thread each tab last showed.
    pub open: BTreeMap<String, String>,
    /// Extra threads shown alongside the primary thread in the main chat grid, keyed by tab id (or "home").
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra_threads: BTreeMap<String, Vec<String>>,
    /// How those threads share the main chat area, by the same id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub splits: BTreeMap<String, crate::split::Split>,
    /// The projects that are on the screen together with the one of a tab, by the same id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub together: BTreeMap<String, Vec<String>>,
    /// The projects of which the list shows only the name.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub projects_closed: BTreeSet<String>,
    /// The folders of chats from outside that show only their names.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub outside_closed: BTreeSet<String>,
    /// How large everything is drawn, on top of the text size of Windows: 1.25 is 125%.
    pub zoom: Option<f32>,
    pub sidebar_hidden: bool,
    /// Buttons and words are described to a screen reader.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub screen_reader: bool,
    /// How wide the person made the thread list, in each layout.
    pub list_width: Option<f32>,
    pub short_list_width: Option<f32>,
    /// What the person chose under "Appearance".
    pub look: crate::look::Choice,
    /// How wide the chat is beside a view.
    pub chat_width: Option<f32>,
    /// How wide the browser is beside another view or side chat.
    pub browser_width: Option<f32>,
    /// How wide a side chat is beside the main one.
    pub side_width: Option<f32>,
    /// The side chats that stand there, by the thread they belong to.
    pub beside: BTreeMap<String, Vec<String>>,
    /// The color of the bar for projects whose picture has none, by project.
    pub bar_colors: BTreeMap<String, String>,
    /// The accounts as the person sorted them in the list of models.
    pub account_order: Vec<String>,
    /// The part of the usage page and its number of days.
    pub usage_tab: u8,
    pub usage_days: u16,
    /// Changes stand side by side.
    pub split_changes: bool,
    /// The tree of the files stands beside the changes.
    pub change_tree: bool,
    /// Long lines of changes go on beyond the edge instead of in the next row.
    pub long_lines: bool,
    /// Markdown files open as raw source instead of the live Markdown editor.
    pub markdown_source: bool,
    /// The same for files.
    pub long_file_lines: bool,
    /// The tree beside an open file is hidden.
    pub tree_hidden: bool,
    pub tree_width: Option<f32>,
    /// Text that was typed and not sent, by thread.
    pub drafts: BTreeMap<String, String>,
    /// The reply that the next message of a thread answers.
    pub replies: BTreeMap<String, Value>,
    /// What drafts name besides, such as a comment on a line, by the id in their link.
    pub records: BTreeMap<String, Value>,
    /// The waiting message that is changed in the box of a thread.
    pub editing: BTreeMap<String, Editing>,
    /// What was picked for the questions of an agent, by `answer_key`.
    pub answers: BTreeMap<String, Answers>,
    /// Files of earlier messages that are still to come back, by draft.
    pub restoring: BTreeMap<String, Vec<Value>>,
    /// An idea that was typed and not saved.
    pub idea: String,
    /// The files of drafts.
    pub files: BTreeMap<String, Vec<Kept>>,
    /// Messages that were on their way.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub under_way: Vec<UnderWay>,
    /// Changed files that are not saved, by their folder and path.
    pub edits: BTreeMap<String, Unsaved>,
    /// Other texts of changed files, from windows that closed, which could not be written into files yet.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aside: Vec<(String, Unsaved)>,
    /// The views beside each thread, and which one was in front.
    pub views: BTreeMap<String, (Vec<View>, usize)>,
    /// The chat that floats over the window.
    pub floating: crate::floating::Floating,
    /// The tabs of the browser, the pages it visited and its profiles.
    pub browser: crate::browser::Kept,
    /// Which terminals of a thread stand together.
    pub terminals: BTreeMap<String, Vec<crate::panes::Group>>,
    /// The size of the window, and whether it filled the screen.
    pub window: Option<([f32; 2], bool)>,
    /// The top-left position of the window (in points), for restoring it on the same monitor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_pos: Option<[f32; 2]>,
    /// Warnings about the computer that stay away for now.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden_warnings: Vec<crate::warnings::Hidden>,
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
    /// The file holds something that could not be read, and lies there still.
    #[serde(skip)]
    unread: bool,
}

impl Stored {
    pub fn tab(&self, id: &str) -> Option<&ProjectTab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn tab_mut(&mut self, id: &str) -> Option<&mut ProjectTab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    pub fn active_tab(&self) -> Option<&ProjectTab> {
        self.active.as_deref().and_then(|id| self.tab(id))
    }

    pub fn active_project(&self) -> Option<&str> {
        self.active_tab().map(|tab| tab.project.as_str())
    }

    pub fn has_project(&self, project: &str) -> bool {
        self.tabs.iter().any(|tab| tab.project == project)
    }

    pub fn tab_projects(&self) -> Vec<String> {
        self.tabs.iter().map(|tab| tab.project.clone()).collect()
    }

    /// What another window starts with: one project, or none yet.
    pub fn for_another(&self, project: Option<String>) -> Stored {
        Stored {
            sessions: self.sessions.clone(),
            tabs: project.iter().cloned().map(ProjectTab::of).collect(),
            one_project: project.is_some(),
            active: project,
            started: true,
            used: self.used.clone(),
            look: self.look.clone(),
            list_width: self.list_width,
            short_list_width: self.short_list_width,
            chat_width: self.chat_width,
            browser_width: self.browser_width,
            side_width: self.side_width,
            floating: self.floating.for_another(),
            split_changes: self.split_changes,
            change_tree: self.change_tree,
            long_lines: self.long_lines,
            markdown_source: self.markdown_source,
            long_file_lines: self.long_file_lines,
            tree_hidden: self.tree_hidden,
            tree_width: self.tree_width,
            bar_colors: self.bar_colors.clone(),
            account_order: self.account_order.clone(),
            hidden_warnings: self.hidden_warnings.clone(),
            browser: self.browser.for_another(),
            folder: self.folder.clone(),
            ..Stored::default()
        }
    }

    /// What stood beside the chat of a thread at the end of the last start.
    pub fn viewers_of(&self, thread: &str) -> Option<Viewers> {
        let (views, beside) = (self.views.get(thread), self.beside.get(thread));
        if views.is_none() && beside.is_none() {
            return None;
        }
        let (tabs, active) = views.cloned().unwrap_or_default();
        let mut viewers = Viewers::with(tabs, active);
        viewers.beside = beside.cloned().unwrap_or_default();
        Some(viewers)
    }

    /// This window as the file of the first one remembers it.
    pub fn as_other(&self) -> Stored {
        Stored {
            sessions: Sessions::default(),
            others: Vec::new(),
            file: PathBuf::new(),
            folder: PathBuf::new(),
            written: String::new(),
            ..self.clone()
        }
    }

    /// The files that drafts and messages on their way name.
    pub fn named_files(&self) -> impl Iterator<Item = PathBuf> {
        let sent = self.under_way.iter().flat_map(|one| &one.files);
        self.files.values().flatten().chain(sent).map(|file| file.path.clone())
    }

    /// Forgets that these threads were on the screen, here and in the other windows.
    pub fn leave_closed(&mut self, threads: &[String]) {
        self.open.retain(|_, thread| !threads.contains(thread));
        for tab in &mut self.tabs {
            if tab.thread.as_ref().is_some_and(|thread| threads.contains(thread)) {
                tab.thread = None;
            }
        }
        self.floating.aside |= self.floating.thread.as_ref().is_some_and(|thread| threads.contains(thread));
        self.others.iter_mut().for_each(|other| other.leave_closed(threads));
    }

    /// Goes on in the file of a window that closes.
    pub fn take_place_of(&mut self, other: &mut Stored) {
        self.file = std::mem::take(&mut other.file);
        self.unread = std::mem::take(&mut other.unread);
    }

    pub fn read(folder: &Path) -> Self {
        let file = folder.join("window.json");
        let mut text = std::fs::read_to_string(&file);
        // Another program, such as a virus scanner, can hold it for a moment.
        for _ in 0..10 {
            let known = |error: &std::io::Error| matches!(error.kind(), ErrorKind::NotFound | ErrorKind::InvalidData);
            if text.as_ref().err().is_none_or(known) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            text = std::fs::read_to_string(&file);
        }
        let stored = text.as_ref().ok().and_then(|text| serde_json::from_str::<Stored>(text).ok());
        // It cannot be read now, but its drafts must not be written over.
        let missing = text.as_ref().is_err_and(|error| error.kind() == ErrorKind::NotFound);
        let unread = stored.is_none() && !missing && move_away(&file).is_err();
        let text = text.ok().filter(|_| stored.is_some()).unwrap_or_default();
        Stored { file, folder: folder.to_owned(), written: text, unread, ..stored.unwrap_or_default() }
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
        if self.unread {
            move_away(&self.file)?;
            self.unread = false;
        }
        replace(&self.file, &text)?;
        self.written = text;
        Ok(true)
    }
}

/// Keeps a file that could not be read under another name.
fn move_away(file: &Path) -> std::io::Result<()> {
    match std::fs::rename(file, file.with_file_name("window-unreadable.json")) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        outcome => outcome,
    }
}

pub fn replace(file: &Path, text: &str) -> std::io::Result<()> {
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
        stored.tabs = vec![ProjectTab::of("a")];
        stored.sessions.insert("http://a".into(), "t3_session=secret".into());
        stored.drafts.insert("t".into(), "ខ្មែរ".into());
        assert!(stored.save().unwrap() && !stored.save().unwrap());
        // What could not be written is tried again, and not taken for written.
        std::fs::create_dir(folder.join("window.new")).unwrap();
        stored.one_project = true;
        assert!(stored.save().is_err());
        std::fs::remove_dir(folder.join("window.new")).unwrap();
        assert!(stored.save().unwrap());
        let again = Stored::read(&folder);
        assert!(again.one_project);
        assert_eq!(again.tab_projects(), ["a"]);
        assert_eq!(again.sessions.get("http://a").unwrap(), "t3_session=secret");
        #[cfg(windows)]
        assert!(!again.written.contains("secret") && again.written.contains(SEALED));
        assert_eq!(again.drafts["t"], "ខ្មែរ");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn a_file_that_cannot_be_read_now_is_not_written_over() {
        let folder = std::env::temp_dir().join(crate::app::new_id());
        let file = folder.join("window.json");
        // A folder in its place can neither be read nor, with the name taken, be moved away.
        std::fs::create_dir_all(folder.join("window-unreadable.json/x")).unwrap();
        std::fs::write(&file, b"\xff").unwrap();
        let mut stored = Stored::read(&folder);
        stored.tabs = vec![ProjectTab::of("new")];
        assert!(stored.save().is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"\xff");
        std::fs::remove_dir_all(folder.join("window-unreadable.json")).unwrap();
        assert!(stored.save().unwrap());
        assert_eq!(std::fs::read(folder.join("window-unreadable.json")).unwrap(), b"\xff");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
