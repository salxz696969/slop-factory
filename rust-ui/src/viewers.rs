//! What opens beside a conversation: the files of the project and its changes.

use crate::app::{App, HEADER, Topic};
use crate::bar::{icon_control, square, tab_cross};
use crate::branches::Compare;
use crate::diff::{self, Change, Kind, Line};
use crate::file_icons;
use crate::highlight;
use crate::log::Area;
use crate::markdown::{Document, Known};
use crate::mascot::Scene;
use crate::pdf::Pdf;
use crate::peek::Keyed;
use crate::pictures::Picture;
use crate::reader::Hint;
use crate::review::{self, Written};
use crate::strip::Strip;
use crate::theme::{self, Icon, Type, icons, sm, tint, xs};
use eframe::egui::{self, Color32, CornerRadius, Rect, Sense, Ui, pos2, text::LayoutJob, vec2};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::mpsc;

const CODE_LINE: f32 = 20.0;
/// For so many milliseconds after Ctrl+Tab the next one goes further back in the files used before.
const STEPS_FOR: i64 = 1_200;
fn added_color() -> Color32 {
    theme::success()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum View {
    Files,
    Changes,
    Repo,
    File(String),
    /// Asks for the browser. What is open are its pages.
    Browser,
    /// A tab of the browser, by its id.
    Page(String),
    /// A side chat, by its thread.
    Side(String),
}

impl View {
    fn look(&self) -> (Icon, String) {
        match self {
            View::Files => (icons::FOLDER, "Files".into()),
            View::Changes => (icons::FILE_DIFF, "Diff".into()),
            View::Repo => (icons::GIT_BRANCH, "Repo".into()),
            View::Browser | View::Page(_) => (icons::GLOBE, "Browser".into()),
            View::Side(_) => (icons::MESSAGES_SQUARE, "Side chat".into()),
            View::File(path) => (icons::FILE_TEXT, path.rsplit('/').next().unwrap_or(path).to_owned()),
        }
    }
}

pub struct Entry {
    pub path: String,
    pub folder: bool,
    /// Git leaves it out, so opening all folders does too.
    pub ignored: bool,
}

enum Content {
    Loading,
    /// The text, the place of each of its lines, and the colors of each line.
    Code {
        text: String,
        lines: Vec<std::ops::Range<usize>>,
        colors: Vec<highlight::Piece>,
        cut: bool,
    },
    Problem(String),
}

/// The views of the open thread.
#[derive(Default)]
pub struct Viewers {
    pub tabs: Vec<View>,
    pub active: usize,
    /// The file that was only looked at from the tree. The next one takes its tab, unless this one was changed.
    pub glance: Option<String>,
    /// The side chats that stand beside the main one or float for a view, the newest at the end. See `beside.rs`.
    pub beside: Vec<String>,
    /// Those that are tabs only because another side chat has the panel.
    pub parked: Vec<String>,
    /// The window has no room for both, and the person wants the main chat and not the side chat.
    pub chat_first: bool,
    /// The open files, the last used one first, and where Ctrl+Tab is in them: its files, the place, and since when.
    recent: Vec<String>,
    stepping: Option<(Vec<String>, usize, i64)>,
    /// The views that were closed, the last one at the end.
    pub closed: Vec<View>,
    /// The field for looking for files gets the keyboard in the next picture.
    pub find_file: bool,
    /// The line of a file to bring to the screen, counted from 1.
    pub goto: Option<(String, usize)>,
    /// The chat is hidden, so the view has the whole width.
    pub full: bool,
    /// The panel is there without a view, and shows what can be opened.
    empty: bool,
    /// The line there that Enter takes.
    pub marked: Option<usize>,
    /// The person closed the views as a whole. Their tabs are still there.
    away: bool,
    pub folders: BTreeMap<String, Option<Vec<Entry>>>,
    pub open_folders: BTreeSet<String>,
    /// Folders open as soon as they are known.
    pub expand_all: bool,
    pub search: String,
    pub searched: String,
    pub found: Vec<Entry>,
    files: HashMap<String, Content>,
    /// Restoring tabs and refreshing files must never launch another app.
    opening: Option<String>,
    /// The folder that all of this was read from.
    pub folder: String,
    documents: HashMap<String, Document>,
    /// The look that these have the colors of.
    look: u64,
    pdfs: HashMap<String, Pdf>,
    /// Files over a megabyte that are being read as a whole.
    whole: HashMap<String, mpsc::Receiver<Option<Content>>>,
    /// Markdown files that are shown at one of their lines, and so not as a page.
    pub as_source: BTreeSet<String>,
    /// Files that can be shown in both ways, and whether the person wants their text.
    pub as_text: BTreeMap<String, bool>,
    split_markdown: BTreeSet<String>,
    pub changes: Option<Result<Vec<diff::File>, String>>,
    /// Folders that are closed in the tree of the changes.
    pub closed_changes: BTreeSet<String>,
    pub open_changes: BTreeSet<String>,
    /// The comment being written on a changed line.
    pub comment: Option<review::Draft>,
    pub compare: Compare,
    /// Whose changes are shown, and the repository that was chosen, as seen from the folder.
    pub scope: crate::repos::Scope,
    pub repo: Option<String>,
    /// The folder they were chosen in.
    pub repo_of: String,
    /// The repositories in the folder, once they are known.
    pub repos: Option<Vec<crate::repos::Repository>>,
    /// What was asked for last, with how many edits the chat had then.
    pub asked_scope: (crate::repos::Scope, usize),
    /// The branches of a chosen repository below the folder.
    pub nested: crate::branches::Branches,
    /// The branch to compare with, if it is not the usual one.
    pub base: Option<String>,
    /// The branch the server compared with.
    pub compared_with: Option<String>,
    /// Lines count as changed where only the space in them is different.
    pub whitespace: bool,
    pub commits: Vec<(String, String)>,
    /// The number of the last question about changes.
    pub asked_changes: u64,
}

impl Viewers {
    pub fn has_pdf(&self, path: &str) -> bool {
        self.pdfs.contains_key(path)
    }

    pub fn is_over_pdf(&self, path: &str) -> bool {
        self.pdfs.get(path).is_some_and(|pdf| pdf.hovered)
    }

    pub fn pinch_pdf(&mut self, path: &str, notches: f32) {
        if let Some(pdf) = self.pdfs.get_mut(path) {
            pdf.pinch(notches);
        }
    }

    pub fn zoom_pdf(&mut self, path: &str, step: i32) {
        if let Some(pdf) = self.pdfs.get_mut(path) {
            pdf.step(step);
        }
    }

    /// The text of a file as it is shown.
    pub fn text_of(&self, path: &str) -> Option<&str> {
        match self.files.get(path)? {
            Content::Code { text, .. } => Some(text),
            _ => None,
        }
    }

    /// The views of an earlier start. What they show is read when their thread opens.
    pub fn with(tabs: Vec<View>, active: usize) -> Self {
        // Earlier versions kept browser tabs among the views of a thread.
        let tabs: Vec<View> = tabs.into_iter().filter(|view| !matches!(view, View::Browser | View::Page(_))).collect();
        Viewers { active: active.min(tabs.len().saturating_sub(1)), tabs, ..Viewers::default() }
    }

    pub fn shown(&self) -> bool {
        (!self.tabs.is_empty() || self.empty) && !self.away
    }

    pub fn is_launcher(&self) -> bool {
        self.tabs.is_empty() && self.shown()
    }

    /// Opens the panel, with what was in it before if there was something.
    pub fn show_empty_or_again(&mut self) {
        (self.away, self.empty, self.marked) = (false, self.tabs.is_empty(), None);
    }

    /// Brings the views back that were closed as a whole. Gives whether there were some.
    pub fn show_again(&mut self) -> bool {
        std::mem::take(&mut self.away) && !self.tabs.is_empty()
    }

    /// There are tabs, or a comment that is being written.
    pub fn is_worth_keeping(&self) -> bool {
        !self.tabs.is_empty() || !self.beside.is_empty() || self.comment.is_some()
    }

    /// The panel without a view closes.
    pub fn close_empty(&mut self) {
        self.empty = false;
    }

    pub fn put_away(&mut self) {
        (self.away, self.empty) = (true, false);
    }

    /// Keeps the tabs and what was chosen in them, and gives the memory of all that was read back.
    pub fn forget_contents(&mut self) {
        *self = Viewers {
            tabs: std::mem::take(&mut self.tabs),
            active: self.active,
            glance: self.glance.take(),
            closed: std::mem::take(&mut self.closed),
            beside: std::mem::take(&mut self.beside),
            parked: std::mem::take(&mut self.parked),
            chat_first: self.chat_first,
            full: self.full,
            away: self.away,
            empty: self.empty,
            open_folders: std::mem::take(&mut self.open_folders),
            as_source: std::mem::take(&mut self.as_source),
            split_markdown: std::mem::take(&mut self.split_markdown),
            open_changes: std::mem::take(&mut self.open_changes),
            comment: self.comment.take(),
            compare: std::mem::take(&mut self.compare),
            base: self.base.take(),
            scope: self.scope,
            repo: self.repo.take(),
            repo_of: std::mem::take(&mut self.repo_of),
            whitespace: self.whitespace,
            ..Viewers::default()
        };
    }
}

fn is_pdf(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".pdf")
}

/// Whether a file is shown as a picture.
pub fn is_picture(path: &str) -> bool {
    matches!(extension(path).as_str(), "png" | "apng" | "jpg" | "jpeg" | "jfif" | "gif" | "webp" | "bmp" | "ico")
}

pub fn is_markdown(path: &str) -> bool {
    matches!(extension(path).as_str(), "md" | "markdown" | "mdown" | "mkd" | "mkdn")
}

fn extension(path: &str) -> String {
    path.rsplit_once('.').map_or_else(String::new, |(_, end)| end.to_ascii_lowercase())
}

// Links can come from replies. Only hand data formats to the shell, never programs, scripts or shortcuts.
fn document(path: &str) -> bool {
    const TYPES: &str = "doc docx xls xlsx ppt pptx pps ppsx odt ods odp odg rtf epub mobi pages numbers key \
        zip rar 7z tar gz bz2 xz zst tgz mp4 mkv avi mov webm m4v mpg mpeg wmv flv ogv m2ts 3gp opus oga aiff aif \
        mid midi m4b heic heif avif tif tiff jxl raw dng psd ai eps indd sketch fig xcf dwg dxf stl obj blend glb gltf \
        ttf otf woff woff2 eml msg ics vcf txt log csv tsv json xml html htm svg db sqlite sqlite3 parquet";
    let end = extension(path);
    is_picture(path)
        || is_pdf(path)
        || is_markdown(path)
        || crate::links::audio(path)
        || TYPES.split_ascii_whitespace().any(|kind| end == kind)
}

/// The server gives at most a megabyte of a file as text. The whole of a larger one comes like a picture.
const MOST_TEXT: u64 = 64 * 1024 * 1024;
const LONGEST_LINE: usize = 20_000;

fn read_whole(address: &str, path: &str) -> Option<Content> {
    let mut answer = crate::client::PLAIN.get(address).call().ok()?;
    let bytes = answer.body_mut().with_config().limit(MOST_TEXT).read_to_vec().ok()?;
    let text = String::from_utf8(bytes).unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned());
    Some(code(text, path, false))
}

fn code(text: String, path: &str, cut: bool) -> Content {
    // Tabs have no width of their own in a galley, so they become spaces.
    let text = text.replace("\r\n", "\n").replace('\t', "    ");
    let name = path.rsplit(['.', '/']).next().unwrap_or_default().to_owned();
    // Coloring a very large file would take longer than anybody reads it.
    let colors = if text.len() < 2_000_000 {
        highlight::colors(&text, &name)
    } else {
        vec![(0..text.len(), theme::text(), false)]
    };
    let mut start = 0;
    let lines = text
        .split_inclusive('\n')
        .map(|line| {
            let range = start..start + line.trim_end_matches('\n').len();
            start += line.len();
            range
        })
        .collect();
    Content::Code { text, lines, colors, cut }
}

/// One line of code out of a longer text, in its colors.
fn code_line(text: &str, range: &std::ops::Range<usize>, colors: &[highlight::Piece], base: Type) -> LayoutJob {
    let mut job = LayoutJob::default();
    // A file without line ends can be one line of many megabytes.
    let range = range.start..range.end.min(text.floor_char_boundary(range.start + LONGEST_LINE));
    job.wrap.max_width = f32::INFINITY;
    let first = colors.partition_point(|(piece, ..)| piece.end <= range.start);
    for (piece, color, slanted) in &colors[first..] {
        if piece.start >= range.end {
            break;
        }
        let mut format = Type { color: *color, ..base }.format();
        format.italics = *slanted;
        job.append(&text[piece.start.max(range.start)..piece.end.min(range.end)], 0.0, format);
    }
    job
}

impl App {
    /// The folder that the files and changes on screen are from.
    pub fn view_folder(&self) -> String {
        let root = self.root();
        if !root.is_empty() {
            return root;
        }
        // Before the conversation is there, the list knows where its thread works.
        let own = match &self.open {
            Some(_) => self.open_thread().and_then(|it| it.worktree_path.clone().or(self.root_of(&it.project_id))),
            None => self.project_id().and_then(|id| self.root_of(&id)),
        };
        own.unwrap_or_default()
    }

    pub fn root_of(&self, project: &str) -> Option<String> {
        self.shell.project(project).map(|project| project.workspace_root.clone())
    }

    pub fn toggle_view_wrap(&mut self) -> bool {
        if !self.viewers.shown() {
            return false;
        }
        match self.viewers.tabs.get(self.viewers.active) {
            Some(View::Changes) => self.stored.long_lines = !self.stored.long_lines,
            Some(View::File(_)) => self.stored.long_file_lines = !self.stored.long_file_lines,
            _ => return false,
        }
        true
    }

    pub fn toggle_view_tree(&mut self) -> bool {
        if !self.viewers.shown() {
            return false;
        }
        match self.viewers.tabs.get(self.viewers.active) {
            Some(View::Changes) => self.stored.change_tree = !self.stored.change_tree,
            Some(View::File(_)) => self.stored.tree_hidden = !self.stored.tree_hidden,
            _ => return false,
        }
        true
    }

    pub fn toggle_markdown_source(&mut self) -> bool {
        if !self.viewers.shown() {
            return false;
        }
        let Some(View::File(path)) = self.viewers.tabs.get(self.viewers.active).cloned() else { return false };
        if self.has_both_ways(&path) {
            let viewed = self.is_viewed(&path);
            self.viewers.as_text.insert(path, viewed);
            return true;
        }
        if !is_markdown(&path) {
            return false;
        }
        let as_source = self.stored.markdown_source || self.viewers.as_source.contains(&path);
        self.viewers.split_markdown.remove(&path);
        self.viewers.as_source.remove(&path);
        self.stored.markdown_source = !as_source;
        true
    }

    pub fn toggle_markdown_split(&mut self) -> bool {
        if !self.viewers.shown() {
            return false;
        }
        let Some(View::File(path)) = self.viewers.tabs.get(self.viewers.active).cloned() else { return false };
        if !is_markdown(&path) {
            return false;
        }
        if self.viewers.split_markdown.contains(&path) {
            self.viewers.split_markdown.remove(&path);
            self.viewers.as_source.insert(path);
        } else {
            self.viewers.split_markdown.insert(path);
        }
        true
    }

    pub fn copy_open_file(&mut self, ui: &Ui) -> bool {
        if !self.viewers.shown() {
            return false;
        }
        let Some(View::File(path)) = self.viewers.tabs.get(self.viewers.active).cloned() else { return false };
        let place = crate::edit::place_of(&self.view_folder(), &path);
        let text = self.edits.get(&place).map(crate::edit::Edit::contents);
        let text = text.or_else(|| self.viewers.text_of(&path).map(str::to_owned));
        let Some(text) = text else { return false };
        ui.copy_text(text);
        self.say("Copied");
        true
    }

    pub fn refresh_active_view(&mut self) -> bool {
        if !self.viewers.shown() {
            return false;
        }
        match self.viewers.tabs.get(self.viewers.active) {
            Some(View::Changes) => self.load_changes(),
            Some(View::Files | View::File(_)) => self.refresh_views(),
            _ => return false,
        }
        true
    }

    pub fn toggle_diff_split(&mut self) -> bool {
        if !self.viewers.shown() || !matches!(self.viewers.tabs.get(self.viewers.active), Some(View::Changes)) {
            return false;
        }
        self.stored.split_changes = !self.stored.split_changes;
        true
    }

    pub fn toggle_diff_whitespace(&mut self) -> bool {
        if !self.viewers.shown() || !matches!(self.viewers.tabs.get(self.viewers.active), Some(View::Changes)) {
            return false;
        }
        self.viewers.whitespace = !self.viewers.whitespace;
        self.load_changes();
        true
    }

    pub fn toggle_fold_all(&mut self) -> bool {
        if !self.viewers.shown() {
            return false;
        }
        match self.viewers.tabs.get(self.viewers.active) {
            Some(View::Changes) => {
                let Some(Ok(files)) = &self.viewers.changes else { return false };
                let paths: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
                let all_open = paths.iter().all(|path| self.viewers.open_changes.contains(path));
                if all_open {
                    self.viewers.open_changes.clear();
                } else {
                    self.viewers.open_changes.extend(paths);
                }
                true
            }
            Some(View::Files) => {
                let open = self.viewers.expand_all || self.all_folders_open();
                self.viewers.expand_all = !open;
                if open {
                    self.viewers.open_folders.clear();
                } else {
                    self.open_folders_in("");
                }
                true
            }
            _ => false,
        }
    }

    /// Reads everything that has a tab again when it is from another folder: another thread came to the
    /// screen, or this one got a worktree.
    fn settle_folder(&mut self) {
        let folder = self.view_folder();
        if folder.is_empty() || folder == self.viewers.folder || !self.connected {
            return;
        }
        self.viewers.forget_contents();
        self.forget_file_pictures();
        // After a lost connection it is the same folder again, with the same repository.
        if self.viewers.repo_of != folder {
            (self.viewers.scope, self.viewers.repo) = Default::default();
            self.viewers.repo_of = folder.clone();
        }
        self.viewers.folder = folder;
        self.viewers.repos = None;
        self.refresh_views();
        self.branches();
        self.inspect_repo();
    }

    /// Opens a view, or closes it when it is the one on screen.
    pub fn toggle_view(&mut self, view: View) {
        match view {
            View::Browser => return self.toggle_browser(),
            View::Files => return self.toggle_files(),
            _ => {}
        }
        let place = self.viewers.tabs.iter().position(|tab| *tab == view).filter(|_| self.viewers.shown());
        match place {
            Some(place) if place == self.viewers.active => self.close_view(place),
            _ => self.open_view(view),
        }
    }

    /// The key of the files: the files with their tree, where the person was last, or puts them away when they are on the screen.
    fn toggle_files(&mut self) {
        let is_file = |view: &View| matches!(view, View::Files | View::File(_));
        if self.viewers.shown() && self.viewers.tabs.get(self.viewers.active).is_some_and(is_file) {
            self.close_views();
            self.composer.focus = true;
            return;
        }
        self.stored.tree_hidden = false;
        let last = self.viewers.tabs.iter().rfind(|view| is_file(view)).cloned();
        self.open_view(last.unwrap_or(View::Files));
    }

    pub fn open_document(&mut self, path: &str) -> bool {
        if !document(path) || path.starts_with("//") || path.starts_with(r"\\") {
            return false;
        }
        let file = std::path::Path::new(&self.view_folder()).join(path);
        let Ok(real) = file.canonicalize() else { return false };
        if !file.is_absolute() || !real.is_file() || !document(&real.to_string_lossy()) {
            return false;
        }
        if !std::path::Path::new(path).is_absolute()
            && !std::fs::canonicalize(self.view_folder()).is_ok_and(|root| real.starts_with(root))
        {
            return false;
        }
        if slop_factory_webview::open_document(&file) {
            return true;
        }
        self.say("Could not open the file in the default app.");
        false
    }

    pub fn open_view(&mut self, view: View) {
        if let View::File(path) = &view
            && crate::links::audio(path)
            && !self.is_only_viewed(path)
        {
            let file = std::path::Path::new(&self.view_folder()).join(path);
            if !file.is_file() {
                return self.say("Audio file not found.");
            }
            self.viewers.full = false;
            if self.speech.audio(&file.to_string_lossy()).is_err() && !self.open_document(path) {
                self.say("Could not play this audio file.");
            }
            return;
        }
        if view == View::Browser {
            self.open_page_tab("", crate::browser::DEFAULT);
            return;
        }
        self.settle_folder();
        self.area = Area::View;
        self.viewers.show_again();
        if matches!(view, View::File(_)) {
            // The tree stands beside the file now.
            self.viewers.tabs.retain(|tab| *tab != View::Files);
        }
        let place = self.viewers.tabs.iter().position(|tab| *tab == view);
        self.viewers.active = place.unwrap_or_else(|| {
            self.viewers.tabs.push(view.clone());
            self.viewers.tabs.len() - 1
        });
        match view {
            View::Files => {
                self.list_folder("");
                self.viewers.find_file = true;
            }
            View::Changes => self.load_changes(),
            View::Repo => self.load_repo_view(),
            View::File(path) => {
                let external = crate::links::absolute(&path);
                if !external && path.len() <= 400 {
                    self.log(json!({ "type": "file", "path": path }));
                }
                if matches!(self.viewers.files.get(&path), Some(Content::Problem(_))) {
                    self.viewers.files.remove(&path);
                }
                self.viewers.opening = Some(path.clone());
                self.load_file(&path);
                if !external {
                    self.reveal_in_tree(&path);
                }
            }
            View::Browser | View::Page(_) | View::Side(_) => {}
        }
    }

    pub fn open_files(&self) -> Vec<String> {
        let file = |view: &View| if let View::File(path) = view { Some(path.clone()) } else { None };
        if self.viewers.shown() { self.viewers.tabs.iter().filter_map(file).collect() } else { Vec::new() }
    }

    /// Whether the keys are for the files now.
    pub fn is_in_files(&self) -> bool {
        self.area == Area::View
            && self.viewers.shown()
            && matches!(self.viewers.tabs.get(self.viewers.active), Some(View::File(_) | View::Files))
    }

    /// Notes the file in front as the last used one, but not while Ctrl+Tab goes past it.
    fn note_recent(&mut self, path: &str) {
        self.viewers.stepping.take_if(|(.., since)| self.now - *since > STEPS_FOR);
        if self.viewers.stepping.is_none() && self.viewers.recent.first().is_none_or(|first| first != path) {
            self.viewers.recent.retain(|known| known != path);
            self.viewers.recent.insert(0, path.to_owned());
        }
    }

    /// To another open file: by its place among the tabs, or by when it was used, as in VS Code.
    pub fn step_file(&mut self, command: &str) -> bool {
        let tabs = self.open_files();
        let Some(View::File(front)) = self.viewers.tabs.get(self.viewers.active).cloned() else {
            let Some(last) = self.viewers.recent.iter().find(|path| tabs.contains(path)).or(tabs.first()) else {
                return false;
            };
            self.open_view(View::File(last.clone()));
            return true;
        };
        if tabs.len() < 2 {
            return false;
        }
        let step = |place: usize, back: bool, count: usize| (place + if back { count - 1 } else { 1 }) % count;
        let back = matches!(command, "file.previous" | "file.left");
        let to = if matches!(command, "file.right" | "file.left") {
            let place = tabs.iter().position(|path| *path == front).unwrap_or(0);
            tabs[step(place, back, tabs.len())].clone()
        } else {
            self.note_recent(&front);
            let (files, place, _) = self.viewers.stepping.take().unwrap_or_else(|| {
                let mut files: Vec<String> =
                    self.viewers.recent.iter().filter(|path| tabs.contains(path)).cloned().collect();
                files.extend(tabs.iter().filter(|path| !self.viewers.recent.contains(path)).cloned());
                (files, 0, self.now)
            });
            let place = step(place, back, files.len());
            let to = files[place].clone();
            self.viewers.stepping = Some((files, place, self.now));
            to
        };
        self.open_view(View::File(to));
        true
    }

    pub fn close_view(&mut self, place: usize) {
        self.viewers.empty = false;
        if place >= self.viewers.tabs.len() {
            return;
        }
        let view = self.viewers.tabs.remove(place);
        if !matches!(view, View::Side(_)) {
            self.viewers.closed.push(view.clone());
        }
        if let View::File(path) = view {
            self.viewers.opening.take_if(|file| *file == path);
            self.viewers.pdfs.remove(&path);
            self.viewers.files.remove(&path);
            self.viewers.whole.remove(&path);
            self.viewers.as_text.remove(&path);
            self.viewers.recent.retain(|known| *known != path);
            self.viewers.stepping = None;
            self.files_page.drop_file(&crate::edit::place_of(&self.view_folder(), &path));
            self.viewers.documents.remove(&path);
            let picture = self.picture_key(&path);
            self.pictures.forget(&picture);
            self.save_edits();
        }
        if self.viewers.active >= place {
            self.viewers.active = self.viewers.active.saturating_sub(1);
        }
        if self.viewers.tabs.is_empty() {
            self.viewers.full = false;
            self.composer.focus = true;
            self.area = Area::Chat;
        }
    }

    /// Closes all views at once. They come back with the same key, or when one of them is opened.
    pub fn close_views(&mut self) {
        self.save_edits();
        self.area = Area::Chat;
        self.viewers.full = false;
        (self.viewers.away, self.viewers.empty) = (true, false);
        self.viewers.forget_contents();
        self.forget_file_pictures();
    }

    /// Gives the memory of the pictures among the files back. Those of the conversation stay.
    fn forget_file_pictures(&mut self) {
        self.pictures.keep(|key| !crate::edit::is_place(key));
    }

    /// The name of a picture among the files, with its folder.
    pub(crate) fn picture_key(&self, path: &str) -> String {
        crate::edit::place_of(&self.view_folder(), path)
    }

    pub fn list_folder(&mut self, path: &str) {
        self.viewers.folders.entry(path.to_owned()).or_insert(None);
        let payload = json!({ "cwd": self.view_folder(), "directoryPath": path });
        self.ask("projects.listEntries", payload, Topic::Folder(path.to_owned()));
    }

    pub fn reload_file(&mut self, path: &str) {
        self.load_file(path);
    }

    fn load_file(&mut self, path: &str) {
        if is_picture(path) || is_pdf(path) {
            let resource = match crate::chat_files::attached(path) {
                Some((id, name)) => crate::chat_files::resource_of_attached(id, name),
                None => json!({ "_tag": "draft-workspace-file", "cwd": self.view_folder(), "path": path }),
            };
            let topic = if is_pdf(path) {
                Topic::Pdf(path.to_owned())
            } else {
                // The old one stays until the new one is there.
                let key = self.picture_key(path);
                self.stop_topics(|topic| matches!(topic, Topic::Picture(asked) if *asked == key));
                if self.pictures.get(&key).is_none() {
                    self.pictures.expect(&key);
                }
                Topic::Picture(key)
            };
            self.ask("assets.createUrl", json!({ "resource": resource }), topic);
            return;
        }
        self.link_file(path);
        if self.is_only_viewed(path) {
            return;
        }
        self.viewers.files.entry(path.to_owned()).or_insert(Content::Loading);
        let payload = json!({ "cwd": self.view_folder(), "relativePath": path });
        self.ask("projects.readFile", payload, Topic::File(path.to_owned()));
    }

    /// Asks for the address of a picture once. The key names it for `pictures.get`.
    pub fn load_picture(&mut self, key: String, resource: Value) {
        if self.pictures.get(&key).is_none() {
            self.pictures.expect(&key);
            self.ask("assets.createUrl", json!({ "resource": resource }), Topic::Picture(key));
        }
    }

    /// Files may be different after a turn, so what is on screen is read again.
    pub fn refresh_views(&mut self) {
        self.viewers.opening = None;
        if self.viewers.tabs.contains(&View::Changes) {
            self.load_changes();
        }
        if self.viewers.tabs.contains(&View::Repo) {
            self.load_repo_view();
        }
        let has_tree = |tab: &View| matches!(tab, View::Files | View::File(_));
        if self.viewers.tabs.iter().any(has_tree) && self.viewers.folders.is_empty() {
            self.list_folder("");
        }
        for folder in self.viewers.folders.keys().cloned().collect::<Vec<_>>() {
            self.list_folder(&folder);
        }
        for view in self.viewers.tabs.clone() {
            if let View::File(path) = view {
                self.load_file(&path);
            }
        }
    }

    pub fn hear_folder(&mut self, path: String, outcome: Result<Value, String>) {
        let entries = |answer: &Value| {
            let mut entries: Vec<Entry> = answer["entries"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|entry| Entry {
                    path: entry["path"].as_str().unwrap_or_default().to_owned(),
                    folder: entry["kind"] == "directory",
                    ignored: entry["ignored"] == true,
                })
                .collect();
            entries.sort_by_key(|entry| (!entry.folder, entry.path.to_lowercase()));
            entries
        };
        match outcome {
            Ok(answer) => {
                self.viewers.folders.insert(path.clone(), Some(entries(&answer)));
                if self.viewers.expand_all {
                    self.open_folders_in(&path);
                }
            }
            Err(problem) => {
                self.viewers.folders.insert(path, Some(Vec::new()));
                self.say(problem);
            }
        }
    }

    pub fn hear_found(&mut self, query: &str, outcome: Result<Value, String>) {
        if query != self.viewers.searched {
            return;
        }
        let answer = outcome.unwrap_or_default();
        let found = answer["entries"].as_array().into_iter().flatten().filter(|entry| entry["kind"] != "directory");
        let path = |entry: &Value| entry["path"].as_str().unwrap_or_default().to_owned();
        self.viewers.found = found.map(|entry| Entry { path: path(entry), folder: false, ignored: false }).collect();
    }

    pub fn hear_file(&mut self, path: String, outcome: Result<Value, String>) {
        if !self.has_file(&path) {
            return;
        }
        let whole = outcome.as_ref().ok().filter(|answer| answer["truncated"] != true && answer["readOnly"] != true);
        let whole = whole
            .and_then(|answer| answer["contents"].as_str())
            .filter(|text| !crate::links::absolute(&path) && !text.contains('\0'));
        self.refresh_edit(&path, whole);
        let content = match outcome {
            Ok(answer) => match answer["contents"].as_str() {
                Some(text) if text.contains('\0') => Content::Problem(crate::client::BINARY_FILE.into()),
                Some(text) => code(text.to_owned(), &path, answer["truncated"] == true),
                None => Content::Problem("This file is unavailable.".into()),
            },
            Err(problem) => Content::Problem(problem),
        };
        self.viewers.whole.remove(&path);
        if matches!(content, Content::Code { cut: true, .. }) {
            let folder = self.view_folder();
            // As a download, because only then the server gives a file of any type.
            let resource =
                json!({ "_tag": "draft-workspace-file", "cwd": folder, "path": path, "disposition": "attachment" });
            self.ask("assets.createUrl", json!({ "resource": resource }), Topic::Whole(path.clone()));
            // What is on the screen stays until all of the new one is there.
            if matches!(self.viewers.files.get(&path), Some(Content::Code { cut: false, .. })) {
                return;
            }
        }
        self.viewers.documents.remove(&path);
        self.viewers.files.insert(path, content);
    }

    pub fn hear_whole(&mut self, path: String, outcome: Result<Value, String>) {
        let answer = outcome.unwrap_or_default();
        let Some(relative) = answer["relativeUrl"].as_str().filter(|_| self.has_file(&path)) else { return };
        let (address, name) = (format!("{}{relative}", self.address), path.clone());
        let (send, news) = mpsc::channel();
        let wake = crate::windows::waker(&self.ctx);
        let read = move || {
            let _ = send.send(read_whole(&address, &name));
            wake();
        };
        if std::thread::Builder::new().name("file".into()).spawn(read).is_ok() {
            self.viewers.whole.insert(path, news);
        }
    }

    /// Takes the whole of a large file when it is there.
    fn take_whole(&mut self, path: &str) {
        let Some(news) = self.viewers.whole.get(path) else { return };
        let read = match news.try_recv() {
            Ok(read) => read,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        self.viewers.whole.remove(path);
        if let Some(content) = read {
            self.viewers.documents.remove(path);
            self.viewers.files.insert(path.to_owned(), content);
        }
    }

    pub fn hear_picture(&mut self, key: String, outcome: Result<Value, String>) {
        // Its view was closed meanwhile.
        if self.pictures.get(&key).is_none() {
            return;
        }
        if outcome.is_err() && self.viewers.opening.as_ref().is_some_and(|path| self.picture_key(path) == key) {
            self.viewers.opening = None;
        }
        match outcome.as_ref().map(|answer| answer["relativeUrl"].as_str()) {
            Ok(Some(relative)) => {
                let address = format!("{}{relative}", self.address);
                self.pictures.load(&self.ctx, key, address);
            }
            Ok(None) => self.pictures.fail(&key, "The picture is unavailable.".into()),
            Err(problem) => self.pictures.fail(&key, problem.clone()),
        }
    }

    /// Whether the file still has a tab. What comes after its tab was closed would stay for ever.
    fn has_file(&self, path: &str) -> bool {
        self.viewers.tabs.iter().any(|tab| matches!(tab, View::File(file) if file == path))
    }

    pub fn hear_pdf(&mut self, path: String, outcome: Result<Value, String>) {
        if !self.has_file(&path) {
            return;
        }
        let relative = outcome.map(|answer| answer["relativeUrl"].as_str().map(str::to_owned));
        match relative {
            Ok(Some(relative)) => {
                let address = format!("{}{relative}", self.address);
                match self.viewers.pdfs.get_mut(&path) {
                    Some(pdf) => pdf.load_again(&self.ctx, address),
                    None => drop(self.viewers.pdfs.insert(path, Pdf::load(&self.ctx, address))),
                }
            }
            Ok(None) => {
                self.viewers.files.insert(path, Content::Problem("This file is unavailable.".into()));
            }
            Err(problem) => {
                self.viewers.files.insert(path, Content::Problem(problem));
            }
        }
    }

    /// The views in `area`, with their tabs on top.
    pub fn view_panel(&mut self, ui: &mut Ui, area: Rect) {
        if crate::look::current().old_chrome {
            self.old_view_panel(ui, area);
            return;
        }
        self.settle_folder();
        let look = crate::look::changes();
        if std::mem::replace(&mut self.viewers.look, look) != look {
            self.viewers.documents.clear();
        }
        let painter = ui.painter().clone();
        crate::scene::page(&painter, area.with_min_y(area.top() + HEADER));
        let Some(mut head) = self.panel_head(ui, area, false) else { return };
        let is_tab = |view: &View| matches!(view, View::File(_) | View::Side(_));
        if self.viewers.tabs.get(self.viewers.active).is_some_and(|view| is_tab(view) || *view == View::Files)
            && self.viewers.tabs.iter().any(is_tab)
        {
            if !self.file_tabs(ui, area.with_min_y(head)) {
                return;
            }
            head += TABS;
        }
        let below = area.with_min_y(head);
        // The gray buttons of these rows do not touch the line of the bar.
        let body = below.with_min_y(below.top() + BELOW_BAR);
        let (since, before) = (crate::motion::mark(ui), ui.opacity());
        let kind = self.viewers.tabs.get(self.viewers.active).map_or(String::new(), |view| match view {
            View::Files | View::File(_) => "files".to_owned(),
            view => view.look().1,
        });
        let shown = crate::motion::enters(ui, ui.scope_id().with("panel enters"), &kind);
        ui.multiply_opacity(shown);
        self.view_body(ui, below, body);
        ui.set_opacity(before);
        crate::motion::slide(ui.ctx(), ui.layer_id(), since, vec2(0.0, 12.0 * (1.0 - shown)), below);
    }

    /// Files, changes, and the repo sit in the heading bar, as they used to.
    fn old_view_panel(&mut self, ui: &mut Ui, area: Rect) {
        self.settle_folder();
        let look = crate::look::changes();
        if std::mem::replace(&mut self.viewers.look, look) != look {
            self.viewers.documents.clear();
        }
        let painter = ui.painter().clone();
        theme::fill(&painter, area.with_min_y(area.top() + HEADER), 0.0, theme::canvas());
        let shades = self.shades();
        // A little taller than the old 24, so the name and the cross are not against the edge.
        let top = area.top() + 12.0;
        let room = Rect::from_min_max(pos2(area.left() + 8.0, top), pos2(area.right() - 141.0, top + 28.0));
        let strip = Strip::begin(ui, "views", room);
        let mut left = strip.left();
        let (mut front, mut closes, mut opens) = (None, None, None);
        for (place, view) in self.viewers.tabs.clone().into_iter().enumerate() {
            let (icon, name) = view.look();
            let name = self.view_name(&view).unwrap_or(name);
            let glance = matches!(&view, View::File(path) if self.viewers.glance.as_ref() == Some(path));
            let most = 144.0 - 24.0 - 30.0;
            let words =
                if glance { slanted(&painter, &name, most) } else { xs(theme::text()).lay(&painter, &name, most) };
            let on = place == self.viewers.active;
            let tab = Rect::from_min_size(pos2(left, top), vec2(24.0 + words.size().x + 30.0, 28.0));
            let response = ui.interact(tab, ui.scope_id().with(("view", place)), Sense::click());
            let near = ui.rect_contains_pointer(tab);
            if on || near {
                theme::fill(&painter, tab, 8.0, if on { shades.front } else { theme::hover() });
            }
            if on {
                front = Some((place, tab));
            }
            let color = if on || near { theme::text() } else { theme::muted() };
            if let View::File(path) = &view {
                file_icons::draw(&painter, tab.min + vec2(8.0, 8.0), 12.0, path);
            } else {
                icon.at(&painter, tab.min + vec2(8.0, 8.0), 12.0, color);
            }
            painter.galley_with_override_text_color(tab.min + vec2(24.0, 6.0), words, color);
            let close = format!("Close {name}");
            let cross = tab_cross(ui, tab, ("view", place), &close, color);
            let cross = if on { cross.keys(self, &close, "rightPanel.close") } else { cross.hint(close) };
            let response = response.hint(&name);
            if response.double_clicked() && glance {
                self.viewers.glance = None;
            }
            if response.middle_clicked() || cross.middle_clicked() || cross.clicked() {
                closes = Some(place);
            } else if response.clicked() {
                opens = Some(view.clone());
            }
            left = tab.right() + 4.0;
        }
        let left = strip.end(ui, left, front);
        if let Some(view) = opens {
            self.open_view(view);
        }
        if let Some(place) = closes {
            if place == self.viewers.active {
                self.log_command("rightPanel.close", None);
            }
            self.close_tab_of_view(place);
            return;
        }
        if !self.viewers.shown() {
            return;
        }
        let painter = ui.painter().clone();
        let plus = icon_control(ui, square(left, top + 2.0, 24.0), "Open a view", icons::PLUS, 14.0, theme::muted())
            .keys(self, "Open a view", "rightPanel.toggle");
        egui::Popup::menu(&plus).show(|ui| {
            ui.set_width(200.0);
            for (view, icon, name, command) in [
                (View::Files, icons::FOLDER, "Files", "layout.files"),
                (View::Changes, icons::FILE_DIFF, "Diff", "diff.toggle"),
                (View::Repo, icons::GIT_BRANCH, "Repo", "repo.toggle"),
            ] {
                if view == View::Changes && !self.has_git() {
                    continue;
                }
                if view == View::Repo && !self.has_repo_remote() {
                    continue;
                }
                if crate::title_menu::line(ui, icon, name, &self.shortcuts.label(command), false) {
                    self.log_command(command, None);
                    self.open_view(view);
                }
            }
        });
        let right = area.right();
        let full = self.views_cover_chat();
        let narrow = self.is_narrow();
        for (from_right, name, icon, on, command) in [
            (105.0, "Show or hide the chat", icons::MESSAGE_SQUARE, !full, "layout.chat"),
            (73.0, "Full width", icons::MAXIMIZE_2, full, "rightPanel.toggleMaximized"),
            (41.0, "Close the views", icons::PANEL_RIGHT, true, "rightPanel.toggle"),
        ] {
            if narrow && icon == icons::MAXIMIZE_2 {
                continue;
            }
            let place = square(
                right - from_right + if narrow && from_right > 100.0 { 32.0 } else { 0.0 },
                area.top() + 12.0,
                28.0,
            );
            if on {
                theme::fill(&painter, place, 8.0, shades.on);
            }
            if icon_control(ui, place, name, icon, 16.0, tint(theme::text(), 0.8)).keys(self, name, command).clicked() {
                if icon == icons::PANEL_RIGHT {
                    self.log_command("rightPanel.toggle", None);
                    self.close_views();
                    return;
                }
                self.log_command("rightPanel.toggleMaximized", None);
                self.toggle_full_views();
            }
        }
        let below = area.with_min_y(area.top() + HEADER);
        let body = below.with_min_y(below.top() + BELOW_BAR);
        self.view_body(ui, below, body);
    }

    /// The open files and side chats, below the tabs of the panel. Gives whether they are all still there.
    fn file_tabs(&mut self, ui: &mut Ui, area: Rect) -> bool {
        let shades = self.shades();
        let top = area.top() + 5.0;
        let room = Rect::from_min_max(pos2(area.left() + 12.0, top), pos2(area.right() - 12.0, top + 24.0));
        let strip = Strip::begin(ui, "views", room);
        let painter = ui.painter().clone();
        let start = pos2(strip.left(), top);
        let mut left = start.x;
        let under = painter.add(egui::Shape::Noop);
        let (mut front, mut closes, mut opens) = (None, None, None);
        for (place, view) in self.viewers.tabs.clone().into_iter().enumerate() {
            if !matches!(view, View::File(_) | View::Side(_)) {
                continue;
            }
            let (icon, name) = view.look();
            let name = self.view_name(&view).unwrap_or(name);
            let glance = matches!(&view, View::File(path) if self.viewers.glance.as_ref() == Some(path));
            let most = 144.0 - 22.0 - 22.0;
            let words =
                if glance { slanted(&painter, &name, most) } else { xs(theme::text()).lay(&painter, &name, most) };
            let on = place == self.viewers.active;
            let tab = Rect::from_min_size(pos2(left, top), vec2(22.0 + words.size().x + 22.0, 24.0));
            let response = ui.interact(tab, ui.scope_id().with(("view", place)), Sense::click());
            let near = ui.rect_contains_pointer(tab);
            if near && !on {
                theme::fill(&painter, tab, 8.0, theme::hover());
            }
            if on {
                front = Some((place, tab));
            }
            let color = if on || near { theme::text() } else { theme::muted() };
            if let View::File(path) = &view {
                file_icons::draw(&painter, tab.min + vec2(6.0, 6.0), 12.0, path);
            } else {
                icon.at(&painter, tab.min + vec2(6.0, 6.0), 12.0, color);
            }
            painter.galley_with_override_text_color(tab.min + vec2(22.0, 4.0), words, color);
            let close = format!("Close {name}");
            let cross = tab_cross(ui, tab, ("view", place), &close, color);
            let cross = if on { cross.keys(self, &close, "rightPanel.close") } else { cross.hint(close) };
            let response = response.hint(&name);
            if response.double_clicked() && glance {
                self.viewers.glance = None;
            }
            if response.middle_clicked() || cross.middle_clicked() || cross.clicked() {
                closes = Some(place);
            } else if response.clicked() {
                opens = Some(view.clone());
            }
            left = tab.right() + 4.0;
        }
        if let Some((_, tab)) = front {
            let mark = crate::motion::glide(ui, ui.scope_id().with("file in front"), start, tab);
            crate::motion::lay_under(ui, under, |painter| theme::fill(painter, mark, 8.0, shades.front));
        }
        strip.end(ui, left, front);
        if let Some(view) = opens {
            self.open_view(view);
        }
        if let Some(place) = closes {
            // The key closes the one in front.
            if place == self.viewers.active {
                self.log_command("rightPanel.close", None);
            }
            // The files stay in the panel without an open one.
            let last = self.viewers.tabs.iter().filter(|view| matches!(view, View::File(_))).count() == 1;
            let was_file = matches!(self.viewers.tabs[place], View::File(_));
            self.close_tab_of_view(place);
            if last && was_file && !self.viewers.tabs.contains(&View::Files) {
                self.open_view(View::Files);
            }
            return false;
        }
        true
    }

    fn view_body(&mut self, ui: &mut Ui, below: Rect, body: Rect) {
        match self.viewers.tabs.get(self.viewers.active).cloned() {
            Some(View::Files) if crate::file_tree::has_tree_room(body) => {
                let rest = self.tree_beside(ui, body, None);
                if rest.width() >= 200.0 {
                    let width = 260.0_f32.min(rest.width() - 48.0);
                    let mut at = pos2(rest.center().x - width / 2.0, rest.center().y - 33.0);
                    if crate::look::current().mascot && rest.height() > 340.0 {
                        crate::mascot::paint(ui, at + vec2(width / 2.0, -44.0), 156.0, Scene::Folder);
                        at.y += 48.0;
                    }
                    let caps = width >= 220.0;
                    self.action_row(
                        ui,
                        Rect::from_min_size(at, vec2(width, 32.0)),
                        icons::FILE_SEARCH,
                        "Go to file",
                        "filePicker.toggle",
                        caps,
                    );
                    self.action_row(
                        ui,
                        Rect::from_min_size(at + vec2(0.0, 34.0), vec2(width, 32.0)),
                        icons::TEXT_SEARCH,
                        "Search in files",
                        "projectSearch.toggle",
                        caps,
                    );
                } else {
                    crate::mascot::state(ui, rest, Scene::Folder, "Choose a file", "");
                }
            }
            Some(View::Files) => self.file_tree(ui, body, None),
            Some(View::Changes) => self.change_list(ui, body),
            Some(View::Repo) => self.repo_view(ui, body),
            Some(View::File(path)) => {
                self.note_recent(&path);
                let body = if crate::links::absolute(&path) { body } else { self.tree_beside(ui, body, Some(&path)) };
                self.file_view(ui, body, &path);
                self.finish_open(&path);
            }
            Some(View::Side(thread)) => self.side_view(ui, below, &thread, false),
            Some(View::Browser | View::Page(_)) => {}
            None => self.launcher(ui, below),
        }
    }

    fn finish_open(&mut self, path: &str) {
        if self.viewers.opening.as_deref() != Some(path) {
            return;
        }
        let failed = if self.is_viewed(path) {
            false
        } else if is_picture(path) {
            match self.pictures.get(&self.picture_key(path)) {
                Some(Picture::Broken(_)) => true,
                Some(Picture::Ready(_)) => false,
                _ => return,
            }
        } else if let Some(pdf) = self.viewers.pdfs.get(path) {
            let Some(failed) = pdf.failed() else { return };
            failed
        } else {
            match self.viewers.files.get(path) {
                Some(Content::Problem(problem)) => problem == crate::client::BINARY_FILE,
                Some(Content::Code { .. }) => false,
                _ => return,
            }
        };
        self.viewers.opening = None;
        if failed && self.open_document(path) {
            let count = self.viewers.closed.len();
            self.close_view(self.viewers.active);
            self.viewers.closed.truncate(count);
            if self.viewers.tabs.is_empty() && !crate::links::absolute(path) {
                self.open_view(View::Files);
            }
        }
    }

    fn file_view(&mut self, ui: &mut Ui, area: Rect, path: &str) {
        self.take_whole(path);
        let has_text = matches!(self.viewers.files.get(path), Some(Content::Code { .. }));
        let markdown = is_markdown(path);
        let viewed = self.is_viewed(path);
        let split = markdown && self.viewers.split_markdown.contains(path);
        let as_source = split || self.stored.markdown_source || self.viewers.as_source.contains(path);
        let right = self.file_head(ui, area, path, has_text, !viewed && (!markdown || as_source));
        let body = area.with_min_y(area.top() + 32.0);
        if is_picture(path) {
            let key = self.picture_key(path);
            let frame = body.shrink(16.0);
            draw_picture(ui, frame, self.pictures.get(&key));
            let response = ui.interact(frame, ui.scope_id().with(("viewer_picture", path)), Sense::click());
            self.photo_menu(&response, &key, false);
            return;
        }
        if let Some(pdf) = self.viewers.pdfs.get_mut(path) {
            pdf.show(ui, body);
            return;
        }
        let both = self.has_both_ways(path);
        if both {
            let (icon, name) =
                if viewed { (icons::CODE_XML, "Show the text") } else { (icons::EYE, "Show the preview") };
            if icon_control(ui, square(right - 28.0, area.top() + 2.0, 24.0), name, icon, 14.0, theme::muted())
                .keys(self, name, "file.togglePreview")
                .clicked()
            {
                self.viewers.as_text.insert(path.to_owned(), viewed);
            }
        }
        if viewed {
            return self.show_file(ui, body, path);
        }
        if markdown {
            let preview = square(right - 56.0, area.top() + 2.0, 24.0);
            let label = if split { "Close live preview" } else { "Edit with live preview" };
            if icon_control(
                ui,
                preview,
                label,
                icons::COLUMNS_2,
                14.0,
                if split { theme::text() } else { theme::muted() },
            )
            .keys(self, label, "file.toggleSplitPreview")
            .clicked()
            {
                if split {
                    self.viewers.split_markdown.remove(path);
                    self.viewers.as_source.insert(path.to_owned());
                } else {
                    self.viewers.split_markdown.insert(path.to_owned());
                }
            }
            let (icon, name) = if as_source {
                (icons::EYE, "Show markdown editor")
            } else {
                (icons::CODE_XML, "Show markdown source")
            };
            if icon_control(ui, square(right - 28.0, area.top() + 2.0, 24.0), name, icon, 14.0, theme::muted())
                .keys(self, name, "file.togglePreview")
                .clicked()
            {
                self.viewers.split_markdown.remove(path);
                self.viewers.as_source.remove(path);
                self.stored.markdown_source = !as_source;
            }
        }
        let right = right - if markdown { 56.0 } else { 0.0 } - if both { 28.0 } else { 0.0 };
        if markdown && !as_source {
            if self.markdown_edit_view(ui, area, right, path) {
                return;
            }
            return self.markdown_page(ui, body, path);
        }
        if split {
            let (source, page) = if area.width() >= 540.0 {
                (area.with_max_x(area.center().x - 2.0), body.with_min_x(area.center().x + 2.0))
            } else {
                (area.with_max_y(body.center().y - 2.0), body.with_min_y(body.center().y + 2.0))
            };
            if self.edit_view(ui, source, right, path) {
                return self.markdown_page(ui, page, path);
            }
        }
        if self.edit_view(ui, area, right, path) {
            return;
        }
        if let Some(content) = self.viewers.files.remove(path) {
            let shown = match &content {
                Content::Code { text, cut: false, .. } => self.show_code(ui, body, path, text, true),
                _ => false,
            };
            self.viewers.files.insert(path.to_owned(), content);
            if shown {
                return;
            }
        }
        let asked = |topic: &Topic| matches!(topic, Topic::Whole(asked) if asked == path);
        let loads = self.viewers.whole.contains_key(path) || self.topics.values().any(|it| asked(&it.topic));
        match self.viewers.files.get(path) {
            Some(Content::Code { text, lines, colors, cut }) => {
                let base = sm(theme::text()).size(13.0, CODE_LINE).mono();
                let digits = lines.len().to_string().len().max(2) as f32 * 7.8;
                let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(body));
                let mut scroll = egui::ScrollArea::both().id_salt(("code", path)).auto_shrink(false);
                if let Some((_, line)) = self.viewers.goto.take_if(|(file, _)| file == path) {
                    scroll = scroll.vertical_scroll_offset(offset_of(line, CODE_LINE, body.height()));
                }
                scroll.show_rows(&mut inside, CODE_LINE, lines.len() + 1, |ui, range| {
                    for number in range {
                        let Some(line) = lines.get(number) else {
                            let words = match (*cut, loads) {
                                (false, _) => "",
                                (true, true) => "Loading the rest of this large file…",
                                (true, false) => "The rest of this large file is not shown.",
                            };
                            let (row, _) = ui.allocate_exact_size(vec2(320.0, CODE_LINE), Sense::hover());
                            if loads && *cut {
                                crate::light::loading_at(ui, row.min + vec2(16.0, 2.0), xs(theme::muted()), words);
                            } else {
                                xs(theme::muted()).at(ui.painter(), row.min + vec2(16.0, 2.0), words);
                            }
                            continue;
                        };
                        let galley = ui.painter().layout_job(code_line(text, line, colors, base));
                        let width = digits + 40.0 + galley.size().x;
                        let (row, _) = ui.allocate_exact_size(vec2(width, CODE_LINE), Sense::hover());
                        let label = Type { color: tint(theme::muted(), 0.6), ..base }.lay(
                            ui.painter(),
                            &(number + 1).to_string(),
                            90.0,
                        );
                        ui.painter().galley(
                            pos2(row.left() + 12.0 + digits - label.size().x, row.top()),
                            label,
                            theme::muted(),
                        );
                        let at = pos2(row.left() + digits + 28.0, row.top());
                        crate::markdown::text(ui, at, &galley, &[], ui.scope_id().with(("line", number)));
                    }
                });
            }
            Some(Content::Problem(why)) => problem(ui, body, why),
            Some(Content::Loading) | None => crate::light::loading(ui, body, "Loading…"),
        }
    }

    /// Loads local project pictures referenced by a Markdown file and returns their paths and known sizes.
    pub(crate) fn markdown_pictures(
        &mut self,
        path: &str,
        text: &str,
    ) -> (HashMap<String, String>, HashMap<String, egui::Vec2>) {
        let folder = path.rsplit_once('/').map(|(folder, _)| format!("{folder}/")).unwrap_or_default();
        // Pictures from the web would tell their server that this was read.
        let pictures = if text.contains("![") { Document::pictures_in(text) } else { Vec::new() };
        let keys: HashMap<String, String> = pictures
            .into_iter()
            .filter(|address| !address.contains(':'))
            .filter_map(|address| {
                let name = crate::links::file_of(&address).map_or(address.clone(), |(name, _)| name);
                let named = if name.starts_with('/') { name } else { format!("{folder}{name}") };
                let file = crate::links::inside(&self.view_folder(), &self.config.home, &named)?;
                is_picture(&file).then_some((address, file))
            })
            .collect();
        let mut sizes = HashMap::new();
        for (address, file) in &keys {
            let key = self.picture_key(file);
            let resource = json!({ "_tag": "draft-workspace-file", "cwd": self.view_folder(), "path": file });
            self.load_picture(key.clone(), resource);
            if let Some(Picture::Ready(texture)) = self.pictures.get(&key) {
                sizes.insert(address.clone(), texture.resolution_vec2());
            }
        }
        (keys, sizes)
    }

    /// A Markdown file as it is meant to look, with its pictures out of the project.
    fn markdown_page(&mut self, ui: &mut Ui, body: Rect, path: &str) {
        // Also what was typed and is not saved yet.
        let typed = self.edits.get(&crate::edit::place_of(&self.view_folder(), path)).map(|edit| edit.text.clone());
        let text = match (typed, self.viewers.files.get(path)) {
            (Some(typed), _) => typed,
            (None, Some(Content::Code { text, .. })) => text.clone(),
            (None, Some(Content::Problem(why))) => return problem(ui, body, why),
            _ => return crate::light::loading(ui, body, "Loading…"),
        };
        let (keys, sizes) = self.markdown_pictures(path, &text);
        let margin = (body.width() * 0.06).clamp(12.0, 40.0);
        let width = (body.width() - margin * 2.0).clamp(1.0, 720.0);
        let left = (body.width() - width) * 0.5;
        let mut document = self.viewers.documents.remove(path).unwrap_or_default();
        document.know_pictures(Known { sizes, ..Known::default() });
        document.update_page(ui.painter(), &text, width);
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(body));
        egui::ScrollArea::vertical().id_salt(("page", path)).auto_shrink(false).show(&mut inside, |ui| {
            let (space, _) = ui.allocate_exact_size(vec2(left + width, document.height + 72.0), Sense::hover());
            let at = space.min + vec2(left, 32.0);
            document.show(ui, at, ui.scope_id().with(path));
            for (rect, address) in document.pictures(at) {
                let key = keys.get(address).map(|file| self.picture_key(file)).unwrap_or_default();
                let Some(Picture::Ready(texture)) = self.pictures.get(&key) else { continue };
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                let image = egui::epaint::RectShape::filled(rect, 8.0, Color32::WHITE);
                ui.painter().add(image.with_texture(texture.id(), whole));
                theme::outline(ui.painter(), rect, 8.0, tint(theme::border(), 0.4));
                let response = ui.interact(rect, ui.scope_id().with(("picture", address)), Sense::click());
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.enlarged = Some((key, false));
                }
            }
        });
        self.viewers.documents.insert(path.to_owned(), document);
    }

    fn change_list(&mut self, ui: &mut Ui, area: Rect) {
        self.follow_scope();
        let nothing = !matches!(&self.viewers.changes, Some(Ok(files)) if !files.is_empty());
        if self.is_without_git() && nothing {
            return self.no_git_page(ui, area);
        }
        let painter = ui.painter().clone();
        // Three buttons stand behind those that are drawn from here to the left.
        let right = area.right() - 90.0;
        // Where the choice and the buttons do not fit in one row, there are two.
        let scoped = self.scope_choice(ui, area.left() + 8.0, area.top() + 1.5);
        let is_one = self.scope() == crate::repos::Scope::One;
        let room = if is_one { 560.0 + scoped - area.left() - 8.0 } else { 380.0 };
        let row = area.top() + if area.width() < room { 34.0 } else { 0.0 };
        if is_one {
            self.compare_choice(ui, scoped, area.top() + 1.5);
        }
        let wraps = !self.stored.long_lines;
        let name = if wraps { "Disable line wrapping" } else { "Enable line wrapping" };
        let wrap_rect = square(right - 4.0, row - 0.5, 28.0);
        if !self.is_side {
            self.peek.record(wrap_rect, "file.toggleWrap");
        }
        if review::toggle(ui, wrap_rect, &self.with_keys(name, "file.toggleWrap"), icons::TEXT_WRAP, wraps) {
            self.stored.long_lines = wraps;
        }
        let tree = self.stored.change_tree;
        let name = if tree { "Hide file tree" } else { "Show file tree" };
        let tree_rect = square(right + 60.0, row - 0.5, 28.0);
        if area.width() > 480.0 {
            if !self.is_side {
                self.peek.record(tree_rect, "file.toggleTree");
            }
            if review::toggle(ui, tree_rect, &self.with_keys(name, "file.toggleTree"), icons::FOLDER_TREE, tree) {
                self.stored.change_tree = !tree;
            }
        }
        let hides = !self.viewers.whitespace;
        let name = if hides { "Show whitespace changes" } else { "Hide whitespace changes" };
        let ws_rect = square(right + 28.0, row - 0.5, 28.0);
        if !self.is_side {
            self.peek.record(ws_rect, "diff.toggleWhitespace");
        }
        if review::toggle(ui, ws_rect, &self.with_keys(name, "diff.toggleWhitespace"), icons::PILCROW, hides) {
            self.viewers.whitespace = hides;
            self.load_changes();
        }
        if icon_control(
            ui,
            square(right - 144.0, row - 0.5, 28.0),
            "Look again",
            icons::REFRESH_CW,
            14.0,
            theme::muted(),
        )
        .keys(self, "Look again", "file.refresh")
        .clicked()
        {
            self.load_changes();
        }
        let body = area.with_min_y(row + 40.0);
        if let Some(why) = self.repo_problem().filter(|_| is_one) {
            crate::mascot::state(ui, body, Scene::Folder, "Git can’t read this repo", why);
            return;
        }
        let files = match &self.viewers.changes {
            Some(Ok(files)) if files.is_empty() && matches!(self.viewers.compare, Compare::Turn(_)) => {
                crate::mascot::state(
                    ui,
                    body,
                    Scene::Sleep,
                    "Nothing changed",
                    "These steps left the files as they were.",
                );
                return;
            }
            Some(Ok(files)) if files.is_empty() => {
                crate::mascot::state(ui, body, Scene::Sleep, "No changes", "What the agent edits shows up here.");
                return;
            }
            Some(Ok(files)) => files,
            Some(Err(why)) => return problem(ui, body, why),
            None => return crate::light::loading(ui, body, "Loading…"),
        };
        // In a narrow panel the changes need the room.
        let tree = Some(body.with_min_x(body.right() - crate::change_tree::WIDE));
        let tree = tree.filter(|_| self.stored.change_tree && area.width() > 480.0);
        let mut closed = std::mem::take(&mut self.viewers.closed_changes);
        let picked = tree.and_then(|tree| self.change_tree(ui, tree, files, &mut closed));
        let body = tree.map_or(body, |tree| body.with_max_x(tree.left()));
        let split = self.stored.split_changes && body.width() > 420.0;
        if !self.is_side {
            self.peek.record(Rect::from_min_size(pos2(right - 76.0, row - 0.5), vec2(68.0, 28.0)), "diff.toggleSplit");
        }
        let chosen = review::layout_buttons(ui, right - 8.0, row - 0.5, split);
        let mut writing = self.viewers.comment.take();
        let records: Vec<Value> = self.open_comments().cloned().collect();
        let (mut written, mut unwanted) = (None, None);
        let mut busy = false;
        let mut toggled = None;
        let all_open = files.iter().all(|file| self.viewers.open_changes.contains(&file.path));
        let fold = square(right - 112.0, row - 0.5, 28.0);
        let name = if all_open { "Close all files" } else { "Open all files" };
        let fold = icon_control(ui, fold, name, icons::CHEVRONS_UP_DOWN, 14.0, theme::muted())
            .keys(self, name, "diff.toggleFoldAll")
            .clicked();
        let added: usize = files.iter().map(|file| file.added).sum();
        let removed: usize = files.iter().map(|file| file.removed).sum();
        let small = |color| xs(color).size(11.0, 16.0).mono();
        let minus = small(theme::error_text()).lay(&painter, &format!("-{removed}"), 80.0);
        let plus = small(added_color()).lay(&painter, &format!("+{added}"), 80.0);
        let mut x = right - 152.0 - minus.size().x;
        painter.galley(pos2(x, row + 5.5), minus, theme::error_text());
        x -= 4.0 + plus.size().x;
        painter.galley(pos2(x, row + 5.5), plus, added_color());

        let base = sm(theme::text()).size(13.0, CODE_LINE).mono();
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(body));
        let shown = files.iter().filter(|file| self.viewers.open_changes.contains(&file.path));
        let letter =
            painter.layout_job(egui::text::LayoutJob::single_section("m".repeat(20), base.format())).size().x / 20.0;
        let widest = shown.map(|file| file.widest).max().unwrap_or(0) as f32 * letter + 60.0;
        let half = (body.width() / 2.0).floor();
        // So many letters stand in a row, or nothing when long lines go on.
        let most = wraps.then(|| (((if split { half } else { body.width() }) - 57.0) / letter).max(8.0) as usize);
        let room = most.map(|most| most as f32 * letter + 0.5);
        let widest = if wraps { 0.0 } else { widest };
        egui::ScrollArea::both().id_salt("changes").auto_shrink(false).show_viewport(&mut inside, |ui, _| {
            let corner = ui.max_rect().min;
            // The names and numbers stay when the text is scrolled sideways.
            let side = ui.clip_rect().left().max(corner.x);
            let width = body.width();
            let mut y = corner.y;
            for file in files {
                let head = Rect::from_min_size(pos2(side, y), vec2(width, 32.0));
                let open = self.viewers.open_changes.contains(&file.path) || picked.as_ref() == Some(&file.path);
                if picked.as_ref() == Some(&file.path) {
                    ui.scroll_to_rect(head, Some(egui::Align::Min));
                }
                if ui.is_rect_visible(head) {
                    let response = ui.interact(head, ui.scope_id().with(("change", &file.path)), Sense::click());
                    let near = response.hovered() || ui.rect_contains_pointer(head);
                    let clicked = change_head(ui, head, file, open, near);
                    let clicked = clicked || response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                    if clicked {
                        toggled = Some(file.path.clone());
                    }
                    if near {
                        let name = format!("Copy path of {}", file.path);
                        let place = square(head.right() - 128.0, head.top() + 4.0, 24.0);
                        let copy = icon_control(ui, place, &name, icons::COPY, 12.0, theme::muted());
                        if copy.hint("Copy path").clicked() {
                            ui.copy_text(file.path.clone());
                        }
                    }
                }
                y += 32.0;
                if !open {
                    continue;
                }
                if file.binary {
                    xs(theme::muted()).label(ui, pos2(corner.x + 42.0, y + 2.0), "This file is not text.");
                    y += CODE_LINE;
                }
                let kind = file.path.rsplit(['.', '/']).next().unwrap_or_default();
                let comments = review::comments(records.iter(), file);
                let rows_of = |line: usize| {
                    file.rows(line, most, || match &file.lines[line] {
                        Line::Text { text, .. } => painter.layout_job(change_job(text, kind, base, room)).rows.len(),
                        Line::Gap(_) => 1,
                    })
                };
                for row in review::rows(file, split) {
                    let high = match row {
                        review::Row::One(line) => rows_of(line),
                        review::Row::Pair(before, after) => {
                            let rows = |line: Option<usize>| line.map_or(1, rows_of);
                            rows(before).max(rows(after))
                        }
                    };
                    let high = high as f32 * CODE_LINE;
                    let place = Rect::from_min_size(pos2(side, y), vec2(width, high));
                    if ui.is_rect_visible(place) {
                        let scope = ui.scope_id();
                        let id = |line: usize| scope.with((&file.path, line));
                        let halves = [place.with_max_x(side + half), place.with_min_x(side + half)];
                        let lines = match row {
                            review::Row::One(line) => [Some((line, place, corner.x, false)), None],
                            review::Row::Pair(before, after) => [
                                before.map(|line| (line, halves[0], corner.x, true)),
                                after.map(|line| (line, halves[1], corner.x + half, false)),
                            ],
                        };
                        for (line, place, left, before) in lines.into_iter().flatten() {
                            let ids = [id(line).with(before), id(line).with((before, "plus"))];
                            change_line(ui, place, left, &file.lines[line], kind, base, ids[0], before, room);
                            let is_text = matches!(file.lines[line], Line::Text { .. });
                            if is_text && review::plus(ui, place, ids[1]) {
                                match writing.as_mut().filter(|draft| draft.is_begun()) {
                                    Some(begun) => {
                                        begun.focus();
                                        busy = true;
                                    }
                                    None => writing = Some(review::Draft::new(&file.path, line, &file.lines[line])),
                                }
                            }
                        }
                        if let review::Row::Pair(before, after) = row {
                            for (_, half) in [before, after].iter().zip(halves).filter(|(line, _)| line.is_none()) {
                                review::nothing(ui, half);
                            }
                        }
                    }
                    y += high;
                    let draft = writing.as_mut().filter(|draft| draft.path == file.path);
                    let below = review::below(row, &comments, draft.as_ref().map(|draft| draft.line));
                    let mut top = y;
                    y += below.height();
                    for (id, text) in &below.comments {
                        let place = Rect::from_min_size(pos2(side + 33.0, top), vec2(width - 33.0, review::COMMENT));
                        if review::comment(ui, place, id, text) {
                            unwanted = Some((*id).to_owned());
                        }
                        top += review::COMMENT;
                    }
                    if let Some(draft) = draft.filter(|_| below.writing) {
                        let place = Rect::from_min_size(pos2(side + 33.0, top), vec2(width - 33.0, review::EDITOR));
                        match draft.show(ui, place) {
                            Written::Nothing => {}
                            Written::Cancelled => written = Some(None),
                            Written::Done(text) => written = Some(Some((file.path.clone(), draft.line, text))),
                        }
                    }
                }
                y += 8.0;
            }
            ui.allocate_rect(
                Rect::from_min_max(corner, pos2(corner.x + (width - 12.0).max(widest), y + 16.0)),
                Sense::hover(),
            );
        });
        if fold {
            let all: BTreeSet<String> = files.iter().map(|file| file.path.clone()).collect();
            self.viewers.open_changes = if all_open { BTreeSet::new() } else { all };
        }
        self.viewers.closed_changes = closed;
        self.viewers.open_changes.extend(picked);
        if let Some(path) = toggled
            && !self.viewers.open_changes.remove(&path)
        {
            self.viewers.open_changes.insert(path);
        }
        self.stored.split_changes = if chosen == split { self.stored.split_changes } else { chosen };
        match written {
            Some(Some((path, line, text))) => {
                let files = self.viewers.changes.as_ref().and_then(|changes| changes.as_ref().ok());
                let file = files.and_then(|files| files.iter().find(|file| file.path == path));
                if let Some(line) = file.and_then(|file| file.lines.get(line)).cloned() {
                    self.add_comment(&path, &line, &text);
                }
            }
            Some(None) => self.composer.focus = true,
            None => self.viewers.comment = writing,
        }
        if let Some(id) = unwanted {
            self.remove_comment(&id);
        }
        if busy {
            self.say("Finish the comment you are writing first, or cancel it.");
        }
    }
}

fn change_head(ui: &Ui, head: Rect, file: &diff::File, open: bool, hovered: bool) -> bool {
    let painter = ui.painter();
    let arrow = square(head.left() + 6.0, head.top() + 6.0, 20.0);
    if hovered {
        theme::fill(painter, head, 0.0, theme::hover());
    }
    let icon = if open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT };
    icon.draw(painter, arrow.center(), 16.0, tint(theme::muted(), 0.8));
    let (sign, color) = match file.change {
        Change::Changed => ("", theme::info_text()),
        Change::New => ("+", theme::success()),
        Change::Deleted => ("−", theme::error_text()),
        Change::Renamed => ("»", theme::info_text()),
    };
    let tile = Rect::from_center_size(pos2(head.left() + 42.0, head.center().y), vec2(16.0, 16.0));
    painter.rect_stroke(tile, CornerRadius::same(4), egui::Stroke::new(1.3, color), egui::StrokeKind::Inside);
    if sign.is_empty() {
        painter.circle_filled(tile.center(), 3.0, color);
    } else if file.change == Change::Renamed {
        icons::CHEVRONS_RIGHT.draw(painter, tile.center(), 11.0, color);
    } else {
        let sign = xs(color).weight(700.0).lay(painter, sign, 20.0);
        painter.galley(tile.center() - sign.size() / 2.0, sign, color);
    }
    let (look, room) = (|color| sm(color).size(12.0, 20.0), head.width() - 190.0);
    let mut at = head.min + vec2(58.0, 6.0);
    let mut clicked = false;
    if let Some(before) = &file.before {
        let old = look(theme::muted()).fit(ui, at, before, room / 2.0);
        clicked |= old.clicked();
        at.x += old.rect.width() + 10.0;
        icons::ARROW_RIGHT.at(painter, at + vec2(0.0, 4.0), 13.0, theme::text());
        at.x += 22.0;
    }
    clicked |= look(theme::text()).fit(ui, at, &file.path, room - (at.x - head.left() - 58.0)).clicked();
    let look = |color| xs(color).size(12.0, 16.0).mono();
    let at = pos2(head.right() - 64.0, head.top() + 8.0);
    clicked |= look(added_color()).label(ui, at, &format!("+{}", file.added)).clicked();
    clicked |= look(theme::error_text()).label(ui, at + vec2(38.0, 0.0), &format!("-{}", file.removed)).clicked();
    clicked
}

/// The text of a changed line, in several rows when it is wider than `room`.
fn change_job(text: &str, kind: &str, base: Type, room: Option<f32>) -> LayoutJob {
    let mut job = code_line(text, &(0..text.len()), &highlight::colors(text, kind), base);
    job.wrap.max_width = room.unwrap_or(f32::INFINITY);
    job
}

/// One line of a change. `left` is where its text begins, which moves when it is scrolled sideways.
/// `before` names it by its place before the change.
#[allow(clippy::too_many_arguments)]
fn change_line(
    ui: &mut Ui,
    row: Rect,
    left: f32,
    line: &Line,
    kind: &str,
    base: Type,
    id: egui::Id,
    before: bool,
    room: Option<f32>,
) {
    let painter = ui.painter().clone();
    let (what, old, new, text, marks) = match line {
        Line::Text { kind, old, new, text, marks } => (*kind, *old, *new, text, marks),
        Line::Gap(words) => {
            theme::fill(&painter, row.shrink2(vec2(6.0, 1.0)), 4.0, theme::panel());
            xs(theme::muted()).size(11.0, 16.0).at(&painter, row.min + vec2(48.0, 2.0), words);
            return;
        }
    };
    let (fill, mark, number) = match what {
        Kind::Added => (theme::mix(theme::success(), 0.1, theme::canvas()), Some(theme::success()), new),
        Kind::Removed => (theme::mix(theme::error(), 0.1, theme::canvas()), Some(theme::error()), old),
        Kind::Same => (Color32::TRANSPARENT, None, if before { old } else { new }),
    };
    painter.rect_filled(row, 0.0, fill);
    if let Some(mark) = mark {
        painter.rect_filled(row.with_max_x(row.left() + 4.0), 0.0, mark);
    }
    let label =
        Type { color: mark.unwrap_or(tint(theme::muted(), 0.9)), ..base }.lay(&painter, &number.to_string(), 80.0);
    painter.galley(pos2(row.left() + 23.0 - label.size().x.min(20.0), row.top()), label, theme::muted());
    let galley = painter.layout_job(change_job(text, kind, base, room));
    let clip = ui.clip_rect();
    let clip_text = clip.intersect(row.with_min_x(row.left() + 32.0));
    ui.set_clip_rect(clip_text);
    let start = pos2(left + 41.0, row.top());
    let mut first = 0;
    for line in &galley.rows {
        let letters = line.glyphs.len();
        for marked in marks {
            let part = marked.start.max(first)..marked.end.min(first + letters);
            if part.is_empty() {
                continue;
            }
            let x = |letter: usize| start.x + line.pos.x + line.x_offset((letter - first).into());
            let top = start.y + line.pos.y;
            let place = Rect::from_min_max(pos2(x(part.start), top + 1.0), pos2(x(part.end), top + CODE_LINE - 1.0));
            theme::fill(ui.painter(), place, 3.0, tint(mark.unwrap_or(theme::text()), 0.25));
        }
        first += letters;
    }
    crate::markdown::text(ui, start, &galley, &[], id);
    ui.set_clip_rect(clip);
}

/// How far down a file is scrolled so that a line stands in the upper part.
/// The name of a file that is only looked at.
fn slanted(painter: &egui::Painter, name: &str, width: f32) -> std::sync::Arc<egui::Galley> {
    let format = egui::TextFormat { italics: true, ..xs(theme::text()).format() };
    let mut job = LayoutJob::single_section(name.to_owned(), format);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}

pub fn offset_of(line: usize, high: f32, room: f32) -> f32 {
    (line.saturating_sub(1) as f32 * high - room / 3.0).max(0.0)
}

/// Something of a file or of the changes could not be shown.
fn problem(ui: &Ui, area: Rect, words: &str) {
    if words == crate::client::BINARY_FILE {
        crate::mascot::state(ui, area, Scene::Search, "No preview", "This is a binary file.");
    } else {
        crate::mascot::state(ui, area, Scene::Oops, "This did not open", words);
    }
}

/// Where a picture sits inside `area`, never larger than it is.
pub fn picture_rect(area: Rect, picture: Option<&Picture>) -> Option<Rect> {
    let Some(Picture::Ready(texture)) = picture else { return None };
    let size = texture.resolution_vec2();
    let scale = (area.width() / size.x).min(area.height() / size.y).min(1.0);
    Some(Rect::from_center_size(area.center(), size * scale))
}

/// Where a picture sits inside `area`, scaling up to fill the space while capping tiny icons.
pub fn picture_rect_fit(area: Rect, picture: Option<&Picture>) -> Option<Rect> {
    let Some(Picture::Ready(texture)) = picture else { return None };
    let size = texture.resolution_vec2();
    if size.x <= 0.0 || size.y <= 0.0 {
        return None;
    }
    let max_scale = if size.x.min(size.y) < 128.0 { 4.0 } else { 8.0 };
    let scale = (area.width() / size.x).min(area.height() / size.y).min(max_scale);
    Some(Rect::from_center_size(area.center(), size * scale))
}

/// A picture in the middle of its place, never larger than it is.
pub fn draw_picture(ui: &Ui, area: Rect, picture: Option<&Picture>) {
    draw_picture_in(ui, area, picture, picture_rect);
}

/// A large picture fits into its place, and a small one is not blown up until it is blurred.
pub fn picture_rect_calm(area: Rect, picture: Option<&Picture>) -> Option<Rect> {
    let place = picture_rect_fit(area, picture)?;
    let Some(Picture::Ready(texture)) = picture else { return None };
    let size = texture.resolution_vec2();
    let most = (280.0 / size.x.max(size.y)).clamp(1.0, 4.0);
    Some(Rect::from_center_size(place.center(), place.size().min(size * most)))
}

/// The same with round corners, in the window over all others.
pub fn draw_picture_calm(ui: &Ui, area: Rect, picture: Option<&Picture>) {
    if let (Some(Picture::Ready(texture)), Some(place)) = (picture, picture_rect_calm(area, picture)) {
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        egui::Image::from_texture(egui::load::SizedTexture::new(texture.id(), place.size()))
            .uv(whole)
            .corner_radius(10.0)
            .paint_at(ui, place);
        crate::glass::edge(ui.painter(), place, 10.0);
    } else {
        draw_picture_in(ui, area, picture, picture_rect_fit);
    }
}

fn draw_picture_in(ui: &Ui, area: Rect, picture: Option<&Picture>, fit: fn(Rect, Option<&Picture>) -> Option<Rect>) {
    match picture {
        Some(Picture::Ready(texture)) => {
            if let Some(place) = fit(area, picture) {
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(texture.id(), place, whole, Color32::WHITE);
            }
        }
        Some(Picture::Broken(why)) => problem(ui, area, why),
        _ => crate::light::loading(ui, area, "Loading…"),
    }
}

/// How far the first row of files and changes is below the second bar.
pub const BELOW_BAR: f32 = 4.0;
/// The row with the open files, or with the pages of the browser.
pub const TABS: f32 = 34.0;

/// The line between a view and the chat. In the second bar it has the color of the line there.
pub fn border(ui: &Ui, area: Rect, in_band: Color32) {
    let (band, rest) = area.with_max_x(area.left() + 1.0).split_top_bottom_at_y(area.top() + HEADER);
    theme::fill(ui.painter(), band, 0.0, in_band);
    theme::fill(ui.painter(), rest, 0.0, theme::border());
}

/// What the mouse takes to move the edge of a part of the window.
pub fn edge_at(x: f32, area: Rect) -> Rect {
    Rect::from_min_max(pos2(x - 4.0, area.top()), pos2(x + 4.0, area.bottom()))
}

/// An edge lights up under the mouse and while it is held.
pub fn edge_light(ui: &Ui, edge: &egui::Response, x: f32, area: Rect) {
    let near = crate::motion::lit(ui, edge, edge.hovered() || edge.dragged());
    if near > 0.0 {
        let line = Rect::from_center_size(pos2(x, area.center().y), vec2(2.0, area.height()));
        ui.painter().rect_filled(line, 0.0, tint(theme::focus_line(), 0.8 * near));
    }
    if edge.hovered() || edge.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_markdown_file_opens_in_the_live_editor_and_loads_project_pictures() {
        let (mut app, mut wire) = crate::app::fake::window();
        app.open_view(View::File("docs/a.md".into()));
        let (id, _) = wire.asked("projects.readFile");
        let text = "![One](one.png)\n\n![Two](../two.png) ![Web](https://a.b/c.png) ![Out](../../out.png)";
        app.finish(id, Ok(json!({ "contents": text })));
        let draw = |app: &mut App| {
            let ctx = app.ctx.clone();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0))),
                ..Default::default()
            };
            let body = Rect::from_min_size(egui::Pos2::ZERO, vec2(700.0, 500.0));
            let mut picture = ctx.run_ui(input, |ui| app.file_view(ui, body, "docs/a.md"));
            picture.textures_delta.clear();
        };
        crate::theme::install(&app.ctx);
        draw(&mut app);
        assert!(app.viewers.documents.is_empty() && app.edits.contains_key("/p\0docs/a.md"));
        let mut asked = [wire.asked("assets.createUrl").1, wire.asked("assets.createUrl").1]
            .map(|payload| payload["resource"]["path"].as_str().unwrap().to_owned());
        asked.sort();
        assert_eq!(asked, ["docs/one.png", "two.png"]);
        app.viewers.split_markdown.insert("docs/a.md".into());
        let edit = app.edits.get_mut("/p\0docs/a.md").unwrap();
        edit.text = "# Heading".into();
        draw(&mut app);
        let before = app.viewers.documents["docs/a.md"].height;
        app.edits.get_mut("/p\0docs/a.md").unwrap().text.push_str("\n\nA new paragraph");
        draw(&mut app);
        assert!(app.viewers.documents["docs/a.md"].height > before);
        assert!(wire.open.iter().all(|(_, tag, _)| *tag != "assets.createUrl"));
    }

    #[test]
    fn the_cross_at_the_right_of_a_tab_closes_and_does_not_open_it() {
        let (mut app, _wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        let long = format!("{}.txt", "a long name ".repeat(12));
        for name in [&long, "b.txt", "c.txt"] {
            app.open_view(View::File(name.into()));
        }
        let press = |app: &mut App, events: Vec<egui::Event>| {
            let (ctx, mut widths) = (app.ctx.clone(), Vec::new());
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0)));
            let mut picture = ctx.run_ui(egui::RawInput { screen_rect, events, ..Default::default() }, |ui| {
                let wide = |name: &str| 44.0 + xs(theme::text()).lay(ui.painter(), name, 100.0).size().x;
                widths = vec![wide(&long), wide("b.txt")];
                app.view_panel(ui, Rect::from_min_size(egui::Pos2::ZERO, vec2(700.0, 500.0)));
            });
            picture.textures_delta.clear();
            widths
        };
        let click = |app: &mut App, x: f32, button: egui::PointerButton| {
            let pos = egui::pos2(x, HEADER + TABS / 2.0);
            press(app, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                let modifiers = egui::Modifiers::NONE;
                press(app, vec![egui::Event::PointerButton { pos, button, pressed, modifiers }]);
            }
            press(app, Vec::new())
        };
        let widths = click(&mut app, 690.0, egui::PointerButton::Primary);
        assert!(widths[0] > 130.0 && widths[0] <= 144.0, "a long name is cut before the cross: {widths:?}");
        let names = |app: &App| app.viewers.tabs.iter().map(|tab| tab.look().1).collect::<Vec<_>>();
        let second = 12.0 + widths[0] + 4.0;
        click(&mut app, second + 12.0, egui::PointerButton::Primary);
        assert_eq!((names(&app).len(), app.viewers.active), (3, 1), "the icon opens the tab");
        click(&mut app, second + widths[1] + 4.0 + widths[1] - 12.0, egui::PointerButton::Primary);
        assert_eq!((names(&app)[1].as_str(), names(&app).len(), app.viewers.active), ("b.txt", 2, 1));
        click(&mut app, 12.0 + widths[0] - 12.0, egui::PointerButton::Primary);
        assert_eq!((names(&app), app.viewers.active), (vec!["b.txt".to_owned()], 0));
        click(&mut app, 12.0 + widths[1] - 12.0, egui::PointerButton::Middle);
        assert_eq!(app.viewers.tabs, [View::Files], "the panel stays with the files");
    }

    #[test]
    fn a_file_over_a_megabyte_is_shown_whole() {
        use std::io::{Read, Write};
        let (mut app, mut wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        let (first, whole) = ("one\ntw", format!("one\ntwo\n{}\nend", "é".repeat(LONGEST_LINE)));
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        app.address = format!("http://{}", server.local_addr().unwrap());
        let text = whole.clone();
        let serves = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]).unwrap();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{text}", text.len()).unwrap();
        });
        app.open_view(View::File("big.log".into()));
        let (id, _) = wire.asked("projects.readFile");
        app.finish(id, Ok(json!({ "contents": first, "truncated": true })));
        assert!(app.edits.is_empty() && app.viewers.text_of("big.log") == Some(first));
        let (id, asked) = wire.asked("assets.createUrl");
        assert_eq!(asked["resource"]["disposition"], "attachment");
        app.finish(id, Ok(json!({ "relativeUrl": "/big.log" })));
        serves.join().unwrap();
        let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0));
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.viewers.whole.contains_key("big.log") && std::time::Instant::now() < end {
            let input = egui::RawInput { screen_rect: Some(area), ..Default::default() };
            let ctx = app.ctx.clone();
            ctx.run_ui(input, |ui| app.file_view(ui, area, "big.log")).textures_delta.clear();
        }
        assert_eq!(app.viewers.text_of("big.log"), Some(&*whole));
        // It is read again after a turn, and stays on the screen meanwhile.
        app.reload_file("big.log");
        let (id, _) = wire.asked("projects.readFile");
        app.finish(id, Ok(json!({ "contents": first, "truncated": true })));
        assert_eq!(app.viewers.text_of("big.log"), Some(&*whole));
        let (id, _) = wire.asked("assets.createUrl");
        app.finish(id, Err("No.".into()));
        assert_eq!(app.viewers.text_of("big.log"), Some(&*whole));
    }

    #[test]
    fn closing_all_views_gives_the_memory_of_their_pictures_back() {
        let (mut app, _wire) = crate::app::fake::window();
        app.open_view(View::File("a.png".into()));
        app.pictures.expect("of the conversation");
        let key = app.picture_key("a.png");
        assert!(app.pictures.get(&key).is_some());
        app.close_views();
        assert!(app.pictures.get(&key).is_none() && app.pictures.get("of the conversation").is_some());
    }

    #[test]
    fn lines_keep_their_colors_and_text() {
        let Content::Code { text, lines, colors, .. } = code("let a = 1;\r\n\tb\n\n".into(), "x.rs", false) else {
            panic!()
        };
        assert_eq!(lines.len(), 3);
        let base = sm(theme::text()).mono();
        assert_eq!(code_line(&text, &lines[0], &colors, base).text, "let a = 1;");
        assert_eq!(code_line(&text, &lines[1], &colors, base).text, "    b");
        assert_eq!(code_line(&text, &lines[2], &colors, base).text, "");
    }

    #[test]
    fn only_known_pictures_are_loaded() {
        assert!(is_picture("a/B.PNG"));
        assert!(!is_picture("a.svg"));
        for name in ["a.ico", "scan.BMP", "photo.jfif", "a.apng"] {
            assert!(is_picture(name));
        }
        assert!(is_markdown("docs/guide.Markdown"));
    }

    #[test]
    fn only_the_initial_preview_can_open_another_app() {
        let (mut app, _wire) = crate::app::fake::window();
        let path = "note.txt";
        app.open_view(View::File(path.into()));
        app.finish_open(path);
        assert_eq!(app.viewers.opening.as_deref(), Some(path));
        app.hear_file(path.into(), Ok(json!({ "contents": "hello" })));
        app.finish_open(path);
        assert!(app.viewers.opening.is_none());
        app.open_view(View::File(path.into()));
        app.refresh_views();
        assert!(app.viewers.opening.is_none());
    }

    #[test]
    fn control_and_tab_go_through_the_files_by_when_they_were_used() {
        let (mut app, _wire) = crate::app::fake::window();
        let front = |app: &App| match &app.viewers.tabs[app.viewers.active] {
            View::File(path) => path.clone(),
            _ => String::new(),
        };
        for path in ["a.rs", "b.rs", "c.rs"] {
            app.open_view(View::File(path.into()));
            app.note_recent(path);
        }
        assert!(app.is_in_files());
        // Twice in a row goes further back, and later once goes to the one before.
        app.step_file("file.next");
        assert_eq!(front(&app), "b.rs");
        app.step_file("file.next");
        assert_eq!(front(&app), "a.rs");
        app.now += STEPS_FOR + 1;
        app.note_recent("a.rs");
        app.step_file("file.next");
        assert_eq!(front(&app), "c.rs");
        app.now += STEPS_FOR + 1;
        app.step_file("file.left");
        assert_eq!(front(&app), "b.rs");
        app.step_file("file.right");
        app.step_file("file.right");
        assert_eq!(front(&app), "a.rs");
    }

    #[test]
    fn only_documents_go_to_the_desktop() {
        for name in ["a.docx", "a.XLSX", "a.zip", "a.mp4", "a.pdf", "a.png", "a.mp3"] {
            assert!(document(name));
        }
        for name in ["a.exe", "a.cmd", "a.ps1", "a.js", "a.pdf.lnk", "a.url", "a.docx/other"] {
            assert!(!document(name));
        }
    }
}
