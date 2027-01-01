//! The page of the app in which code is edited and files are shown that the window cannot draw itself: videos, sounds,
//! 3D models, documents, tables, archives, maps and more. It comes from the app's own server (`rust/viewer`) and stands
//! where the file is in the panel. Where it cannot be, the window shows files as well as it can by itself.

use crate::app::{App, Topic};
use crate::browser::{chords, key_of, modifiers_of};
use crate::edit::place_of;
use crate::log::Area as Part;
use crate::theme;
use crate::webview::{self, Action, Area, Event, PageId, Place};
use crate::{covers, highlight, look};
use eframe::egui::{self, Color32, Rect, TextureHandle, Ui, pos2};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// How long the page may take before the window goes on without it.
const WAITS: i64 = 8_000;
/// The page stays a little after the last file was closed, so that it can still say what was typed last.
const STAYS: u64 = 5_000;
/// Larger files are shown by the window itself.
const MOST: usize = 8 << 20;

/// What the page does with a file, and whether it is text that can be edited too.
pub fn kind_of(path: &str) -> Option<(&'static str, bool)> {
    // A file of a message cannot be changed, so it is only shown.
    if let Some((_, name)) = crate::chat_files::attached(path) {
        let native = name.to_ascii_lowercase().ends_with(".pdf");
        return (!native).then(|| (kind_of(name).map_or("text", |(kind, _)| kind), false));
    }
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let end = name.rsplit_once('.').map(|(_, end)| end.to_ascii_lowercase())?;
    Some(match &*end {
        "mp4" | "webm" | "mov" | "m4v" | "ogv" => ("video", false),
        "mp3" | "wav" | "ogg" | "oga" | "m4a" | "aac" | "flac" | "opus" | "weba" => ("audio", false),
        "avif" | "tif" | "tiff" | "tga" | "exr" | "hdr" | "psd" | "heic" | "heif" => ("image", false),
        "svg" => ("image", true),
        "glb" | "gltf" | "obj" | "stl" | "ply" | "fbx" | "3mf" | "dae" | "usdz" | "3ds" | "amf" | "vox" | "pcd"
        | "lwo" | "md2" | "bvh" => ("model", false),
        "docx" | "odt" | "rtf" => ("word", false),
        "xlsx" | "xlsm" | "xls" | "xlsb" | "ods" | "numbers" => ("sheet", false),
        "pptx" => ("slides", false),
        "csv" | "tsv" => ("table", true),
        "zip" | "tar" | "tgz" | "gz" | "jar" | "cbz" | "apk" => ("zip", false),
        "dxf" => ("draw", true),
        "geojson" | "topojson" | "kml" | "gpx" | "tcx" => ("map", true),
        "kmz" | "shp" => ("map", false),
        "fits" | "fit" | "fts" => ("sky", false),
        "ttf" | "otf" | "woff" | "woff2" => ("font", false),
        "epub" => ("book", false),
        "eml" | "ics" | "ical" | "vcf" | "mbox" => ("mail", true),
        "ipynb" => ("nb", true),
        "mmd" | "mermaid" => ("diagram", true),
        "html" | "htm" => ("page", true),
        "json" => ("json", true),
        _ => return None,
    })
}

/// Where a file can be read by the page, for a while.
struct Link {
    url: String,
    /// Another one when the file is another.
    stamp: String,
}

struct Shown {
    key: String,
    area: Rect,
    code: bool,
}

#[derive(Default)]
pub struct FilesPage {
    page: Option<PageId>,
    since: i64,
    ready: bool,
    /// It did not come, so the window does without it.
    broken: bool,
    shown: Option<Shown>,
    /// What stands in it: the file, and how it is shown.
    now: String,
    /// The text of each file as the page has it.
    texts: HashMap<String, String>,
    links: HashMap<String, Link>,
    look: u64,
    zoom: f32,
    place: Area,
    picture: Option<TextureHandle>,
    picture_asked: bool,
    unused_since: Option<i64>,
    /// Code is on the screen in it.
    code: bool,
    /// A key that this picture hears was pressed in it.
    pub key_from_page: bool,
    /// The next video or sound begins at once, because it was clicked in the chat.
    pub plays: bool,
}

impl FilesPage {
    pub fn has_page(&self) -> bool {
        self.page.is_some()
    }

    pub fn has_keyboard(&self) -> bool {
        self.page.is_some_and(webview::has_keyboard)
    }

    /// The person writes code in it.
    pub fn edits_code(&self) -> bool {
        self.code && (self.key_from_page || self.has_keyboard())
    }

    pub fn hide(&self, window: webview::Window) {
        if let Some(page) = self.page {
            webview::hide(page, window);
        }
    }

    fn tell(&self, message: &Value) {
        if let Some(page) = self.page {
            webview::act(page, Action::Run(format!("slop({message})")));
        }
    }

    /// The file has no tab any more, or another content.
    pub fn drop_file(&mut self, key: &str) {
        self.links.remove(key);
        self.texts.remove(key);
        if self.now.split('\n').next() == Some(key) {
            self.now.clear();
        }
        if self.ready {
            self.tell(&json!({ "do": "drop", "key": key }));
        }
    }

    fn gone(&mut self) {
        let (links, broken) = (std::mem::take(&mut self.links), self.broken);
        *self = FilesPage { links, broken, ..FilesPage::default() };
    }
}

fn hex(color: Color32) -> String {
    let [red, green, blue, alpha] = color.to_srgba_unmultiplied();
    if alpha == 255 {
        format!("#{red:02x}{green:02x}{blue:02x}")
    } else {
        format!("#{red:02x}{green:02x}{blue:02x}{alpha:02x}")
    }
}

/// A color of glass as it looks on the page one reads, because words must not shine through a list.
fn solid(color: Color32) -> Color32 {
    let below = theme::canvas();
    Color32::from_rgb(below.r(), below.g(), below.b()).blend(color)
}

/// The colors of the window for the page.
fn look_of_page() -> Value {
    let (text, muted, accent) = (theme::text(), theme::muted(), theme::primary());
    let faint = |color, alpha| hex(theme::tint(color, alpha));
    let mut page = json!({
        "ink": hex(text), "muted": hex(muted), "surface-2": faint(text, 0.06), "nb": faint(text, 0.12),
        "acc": hex(accent), "on-acc": hex(theme::on_primary()), "sheet": hex(solid(theme::popup())),
        "key": hex(highlight::named()[10].1), "str": hex(highlight::named()[2].1), "num": hex(highlight::named()[3].1),
    });
    if cfg!(windows) {
        // There the window does not show through the page.
        page["bg"] = hex(theme::canvas()).into();
    }
    let code: HashMap<&str, String> = highlight::named().into_iter().map(|(name, color)| (name, hex(color))).collect();
    let (clear, float) = (faint(theme::canvas(), 0.0), hex(solid(theme::popup())));
    let editor: HashMap<&str, String> = HashMap::from([
        ("editor.background", if cfg!(windows) { hex(theme::canvas()) } else { clear.clone() }),
        ("editor.foreground", code["plain"].clone()),
        ("editorGutter.background", clear.clone()),
        ("minimap.background", clear.clone()),
        ("editorLineNumber.foreground", faint(muted, 0.6)),
        ("editorLineNumber.activeForeground", hex(text)),
        ("editorCursor.foreground", hex(accent)),
        ("editor.selectionBackground", faint(accent, 0.3)),
        ("editor.inactiveSelectionBackground", faint(accent, 0.18)),
        ("editor.selectionHighlightBackground", faint(accent, 0.16)),
        ("editor.wordHighlightBackground", faint(accent, 0.12)),
        ("editor.wordHighlightStrongBackground", faint(accent, 0.18)),
        ("editor.findMatchBackground", faint(accent, 0.45)),
        ("editor.findMatchHighlightBackground", faint(accent, 0.2)),
        ("editor.lineHighlightBackground", faint(text, 0.04)),
        ("editor.lineHighlightBorder", clear.clone()),
        ("editorIndentGuide.background1", faint(text, 0.08)),
        ("editorIndentGuide.activeBackground1", faint(text, 0.2)),
        ("editorBracketMatch.background", faint(accent, 0.2)),
        ("editorBracketMatch.border", clear.clone()),
        ("editorBracketHighlight.foreground1", code["sign"].clone()),
        ("editorBracketHighlight.foreground2", code["name"].clone()),
        ("editorBracketHighlight.foreground3", code["keyword"].clone()),
        ("editorOverviewRuler.border", clear.clone()),
        ("editorWidget.background", float.clone()),
        ("editorWidget.foreground", hex(text)),
        ("editorWidget.border", faint(text, 0.12)),
        ("editorSuggestWidget.background", float.clone()),
        ("editorSuggestWidget.foreground", hex(text)),
        ("editorSuggestWidget.border", faint(text, 0.12)),
        ("editorSuggestWidget.selectedBackground", faint(accent, 0.24)),
        ("editorSuggestWidget.selectedForeground", hex(text)),
        ("editorSuggestWidget.highlightForeground", hex(accent)),
        ("editorSuggestWidget.focusHighlightForeground", hex(accent)),
        ("editorHoverWidget.background", float.clone()),
        ("editorHoverWidget.foreground", hex(text)),
        ("editorHoverWidget.border", faint(text, 0.12)),
        ("list.hoverBackground", faint(text, 0.06)),
        ("list.focusBackground", faint(accent, 0.24)),
        ("list.activeSelectionBackground", faint(accent, 0.24)),
        ("list.activeSelectionForeground", hex(text)),
        ("input.background", faint(text, 0.06)),
        ("input.foreground", hex(text)),
        ("input.border", faint(text, 0.12)),
        ("input.placeholderForeground", hex(muted)),
        ("inputOption.activeBackground", faint(accent, 0.3)),
        ("inputOption.activeForeground", hex(text)),
        ("inputOption.activeBorder", hex(accent)),
        ("focusBorder", hex(accent)),
        ("widget.shadow", "#00000055".into()),
        ("menu.background", float.clone()),
        ("menu.foreground", hex(text)),
        ("menu.selectionBackground", faint(accent, 0.24)),
        ("menu.selectionForeground", hex(text)),
        ("menu.separatorBackground", faint(text, 0.12)),
        ("menu.border", faint(text, 0.12)),
        ("quickInput.background", float.clone()),
        ("quickInput.foreground", hex(text)),
        ("descriptionForeground", hex(muted)),
        ("scrollbarSlider.background", faint(text, 0.14)),
        ("scrollbarSlider.hoverBackground", faint(text, 0.24)),
        ("scrollbarSlider.activeBackground", faint(text, 0.32)),
        ("editorError.foreground", hex(theme::error())),
        ("editorWarning.foreground", hex(theme::warning())),
    ]);
    let font = "\"IBM Plex Mono\", ui-monospace, monospace";
    json!({ "dark": look::is_dark(), "page": page, "code": code, "editor": editor, "font": font, "size": 13 })
}

/// The keys of the app that count while the page has the keyboard.
const OVER_FILE: [&str; 15] = [
    "file.next",
    "file.previous",
    "file.right",
    "file.left",
    "file.togglePreview",
    "file.toggleSplitPreview",
    "file.toggleTree",
    "file.toggleWrap",
    "file.refresh",
    "filePicker.toggle",
    "projectSearch.toggle",
    "preview.toggle",
    "modelPicker.toggle",
    "composer.focus",
    "terminal.toggle",
];

/// Keys of a web page that VS Code has for something else in a file: cursors above and below, and saving.
const OF_EDITOR: [&str; 3] = ["layout.terminalTaller", "layout.terminalShorter", "thread.settle"];

/// Keys after which the person goes on in the file.
const STAYS_IN: [&str; 10] = [
    "file.next",
    "file.previous",
    "file.right",
    "file.left",
    "sidebar.toggle",
    "rightPanel.toggleMaximized",
    "file.toggleTree",
    "file.toggleWrap",
    "layout.chatWider",
    "layout.chatNarrower",
];

impl App {
    /// Whether files are shown in the page.
    pub fn has_files_page(&self) -> bool {
        // Tests have no page, and look at what the window does by itself.
        !cfg!(test) && !self.is_nested() && !self.files_page.broken && webview::shows_files()
    }

    /// Has the editor of the page do something. Gives whether it has the keyboard.
    pub fn have_editor_do(&mut self, action: &str) -> bool {
        let there = self.files_page.edits_code();
        if there {
            self.files_page.tell(&json!({ "do": "run", "action": action }));
        }
        there
    }

    /// Whether the page shows this file, and not its text.
    pub fn is_viewed(&self, path: &str) -> bool {
        let Some((kind, text)) = kind_of(path).filter(|_| self.has_files_page()) else { return false };
        // A line was asked for, which only the text has.
        let usual = text && (matches!(kind, "page" | "json") || self.viewers.as_source.contains(path));
        !text || !self.viewers.as_text.get(path).copied().unwrap_or(usual)
    }

    /// Whether the page can show this file as text and as what it looks like.
    pub fn has_both_ways(&self, path: &str) -> bool {
        self.has_files_page() && kind_of(path).is_some_and(|(_, text)| text)
    }

    /// Whether this file is only shown, so that nobody reads it as text.
    pub fn is_only_viewed(&self, path: &str) -> bool {
        self.has_files_page() && kind_of(path).is_some_and(|(_, text)| !text)
    }

    /// Asks where the page finds a file.
    pub fn link_file(&mut self, path: &str) {
        let Some((kind, _)) = kind_of(path).filter(|_| self.has_files_page()) else { return };
        let mut resource = json!({ "_tag": "draft-workspace-file", "cwd": self.view_folder(), "path": path });
        if let Some((id, name)) = crate::chat_files::attached(path) {
            resource = crate::chat_files::resource_of_attached(id, name);
        } else if !matches!(kind, "video" | "audio") {
            // As a download, because only then the server gives a file of any type.
            resource["disposition"] = "attachment".into();
        }
        let key = place_of(&self.view_folder(), path);
        self.ask("assets.createUrl", json!({ "resource": resource }), Topic::Linked(key));
    }

    pub fn hear_link_of_file(&mut self, key: String, outcome: Result<Value, String>) {
        let answer = outcome.unwrap_or_default();
        let stamp = answer["fileRevision"].as_str().unwrap_or_default().to_owned();
        let url = answer["relativeUrl"].as_str().map(|end| format!("{}{end}", self.address));
        // Without an address the page says that the file cannot be shown.
        let url = url.unwrap_or_else(|| format!("{}/viewer/none", self.address));
        self.files_page.links.insert(key, Link { url, stamp });
    }

    /// Shows what a file looks like in the page.
    pub fn show_file(&mut self, ui: &mut Ui, area: Rect, path: &str) {
        let Some((kind, _)) = kind_of(path) else { return };
        let key = place_of(&self.view_folder(), path);
        if !self.stands_in_page(ui, area, &key, false) {
            return;
        }
        let plays = self.files_page.plays;
        let page = &mut self.files_page;
        let Some(link) = page.links.get(&key) else { return crate::light::loading(ui, area, "Loading…") };
        let now = format!("{key}\n{}", link.stamp);
        if page.now == now {
            return;
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        let ext = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
        page.tell(&json!({
            "do": "view", "key": key, "name": name, "kind": kind, "ext": ext, "url": link.url, "stamp": link.stamp,
            "plays": plays,
        }));
        (page.now, page.plays) = (now, false);
    }

    /// Shows the text of a file in the editor of the page. Gives false when the page cannot take it.
    pub fn show_code(&mut self, ui: &mut Ui, area: Rect, path: &str, text: &str, fixed: bool) -> bool {
        if !self.has_files_page() || text.len() > MOST {
            return false;
        }
        let folder = self.view_folder();
        let key = place_of(&folder, path);
        if !self.stands_in_page(ui, area, &key, true) {
            return true;
        }
        let line = self.viewers.goto.take_if(|(file, _)| file == path).map(|(_, line)| line.max(1));
        let wraps = !self.stored.long_file_lines;
        let page = &mut self.files_page;
        let now = format!("{key}\n{wraps} {fixed}");
        let same = page.texts.get(&key).is_some_and(|known| known == text);
        if same && page.now == now && line.is_none() {
            return true;
        }
        let whole = if crate::links::absolute(path) { path.to_owned() } else { format!("{folder}/{path}") };
        page.tell(&json!({
            "do": "edit", "key": key, "path": whole.replace('\\', "/"), "text": if same { None } else { Some(text) },
            "wraps": wraps, "fixed": fixed, "line": line, "focus": false,
        }));
        if !same {
            page.texts.insert(key, text.to_owned());
        }
        page.now = now;
        true
    }

    /// Gives the page this place in the picture that is being made. True once it listens.
    fn stands_in_page(&mut self, ui: &mut Ui, area: Rect, key: &str, code: bool) -> bool {
        let page = &mut self.files_page;
        page.shown = Some(Shown { key: key.to_owned(), area, code });
        if let Some(picture) = &page.picture {
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(picture.id(), area, whole, Color32::WHITE);
        }
        if !page.ready {
            crate::light::loading(ui, area, "Loading…");
            ui.request_repaint_after(std::time::Duration::from_secs(1));
            return false;
        }
        let zoom = ui.ctx().zoom_factor();
        if page.zoom != zoom {
            page.zoom = zoom;
            if let Some(page) = page.page {
                webview::act(page, Action::Zoom(f64::from(zoom)));
            }
        }
        let worn = look::changes() + 1;
        if page.look != worn {
            page.look = worn;
            page.tell(&json!({ "do": "look", "look": look_of_page() }));
        }
        true
    }

    /// Takes what the page has to say.
    pub fn hear_files_page(&mut self, ctx: &egui::Context) {
        self.files_page.key_from_page = false;
        let Some(page) = self.files_page.page else { return };
        for event in webview::news(page) {
            match event {
                Event::Said(words) => self.hear_said(&serde_json::from_str(&words).unwrap_or_default()),
                Event::Focus | Event::FocusAlone => {
                    self.leave_field();
                    self.to_box.holds = false;
                    self.area = Part::View;
                    egui::Popup::close_all(ctx);
                    ctx.memory_mut(|memory| memory.stop_text_input());
                    self.share_file_keys();
                }
                Event::Key { chord, repeat } => {
                    let Some(key) = key_of(chord) else { continue };
                    let modifiers = modifiers_of(chord);
                    self.files_page.key_from_page = true;
                    let event = egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat, modifiers };
                    ctx.input_mut(|input| input.events.insert(0, event));
                }
                Event::Picture(picture) if self.takes_picture(page, &picture) => {}
                Event::Picture(picture) => {
                    if self.files_page.picture_asked
                        && let Ok(picture) = crate::pictures::decode(&picture)
                    {
                        let texture = ctx.load_texture("page of files", picture, egui::TextureOptions::LINEAR);
                        self.files_page.picture = Some(texture);
                    }
                }
                Event::Gone(why) => {
                    self.log(json!({ "type": "files-page", "gone": why }));
                    self.files_page.broken = !self.files_page.ready;
                    self.files_page.gone();
                    if self.files_page.broken {
                        self.refresh_views();
                    }
                }
                _ => {}
            }
        }
        if !self.files_page.ready && !self.files_page.broken && self.now - self.files_page.since > WAITS {
            self.do_without_page();
        }
    }

    fn do_without_page(&mut self) {
        if let Some(page) = self.files_page.page {
            webview::close(page);
        }
        self.files_page = FilesPage { broken: true, ..FilesPage::default() };
        self.refresh_views();
    }

    fn hear_said(&mut self, said: &Value) {
        let key = said["key"].as_str().unwrap_or_default();
        match said["say"].as_str() {
            Some("ready") => {
                self.files_page.ready = true;
                self.files_page.texts.clear();
                self.files_page.now.clear();
                (self.files_page.look, self.files_page.zoom) = (0, 0.0);
            }
            Some("text") => {
                let Some(text) = said["text"].as_str() else { return };
                self.files_page.texts.insert(key.to_owned(), text.to_owned());
                self.typed_in_page(key, text);
            }
            Some("save") => {
                self.save_front_file();
            }
            Some("broken") => self.do_without_page(),
            _ => {}
        }
    }

    fn share_file_keys(&self) {
        let command = |key, modifiers| {
            self.shortcuts.command_of(key, modifiers, &["fileEditorFocus", "filesFocus", "rightPanelOpen"])
        };
        let over = crate::browser::OVER_PAGE.iter().filter(|command| !command.starts_with("preview."));
        let over = over.filter(|command| !OF_EDITOR.contains(command));
        let wanted: HashSet<&str> = over.chain(&OVER_FILE).copied().collect();
        let commands: Vec<&str> = wanted.iter().copied().collect();
        let mut keys = HashMap::new();
        for (key, modifiers) in self.shortcuts.keys_of(&commands) {
            let Some(command) = command(key, modifiers).filter(|command| wanted.contains(&**command)) else { continue };
            let leaves = !STAYS_IN.contains(&&*command);
            keys.extend(chords(key, modifiers).map(|chord| (chord, leaves)));
        }
        webview::want_own_keys(keys);
    }

    /// After all else was drawn: makes the page when a file needs it, and puts it where the file is.
    pub fn place_files_page(&mut self, ui: &Ui) -> Option<Rect> {
        if self.is_nested() {
            return None;
        }
        let shown = self.files_page.shown.take();
        self.files_page.code = shown.as_ref().is_some_and(|shown| shown.code);
        let window = self.browser.window()?;
        let Some(Shown { key, area, .. }) = shown else {
            self.rest_files_page(ui, window);
            return None;
        };
        self.files_page.unused_since = None;
        if self.files_page.page.is_none() {
            self.set_up_pages();
            self.share_file_keys();
            let url = format!("{}/viewer/index.html", self.address);
            self.files_page.page = Some(webview::open_own(window, &url));
            self.files_page.since = self.now;
        }
        let page = &mut self.files_page;
        let id = page.page?;
        if area.width() < 1.0 || area.height() < 1.0 {
            webview::hide(id, window);
            return None;
        }
        let sight = crate::lens::sight(ui.ctx());
        let mut covers = covers::find(ui.ctx(), area);
        if !covers.dimmed {
            (page.picture, page.picture_asked) = (None, false);
        } else if !std::mem::replace(&mut page.picture_asked, true) {
            webview::act(id, Action::Picture);
        }
        // What stood there before is not shown until the new file is.
        let covered = page.picture.is_some() || !page.now.starts_with(&*key);
        covers.holes.iter_mut().for_each(|(hole, _)| *hole = hole.translate(-sight.corner));
        let holes = if covered { Vec::new() } else { covers::holes(&covers, sight.dots) };
        page.place = covers::in_pixels(area.translate(-sight.corner), sight.dots);
        let grown = (sight.grown * 1000.0).round() as u32;
        let place = Place { area: page.place, shown: true, covered, holes, grown };
        if !covered {
            self.placed.push((id, place.clone()));
        }
        webview::place(id, window, place);
        Some(area)
    }

    fn rest_files_page(&mut self, ui: &Ui, window: webview::Window) {
        let has_files = self.viewers.tabs.iter().any(|tab| matches!(tab, crate::viewers::View::File(_)));
        let page = &mut self.files_page;
        let Some(id) = page.page else { return };
        webview::hide(id, window);
        (page.picture, page.picture_asked) = (None, false);
        if !std::mem::take(&mut page.now).is_empty() {
            page.tell(&json!({ "do": "rest" }));
        }
        if has_files {
            page.unused_since = None;
            return;
        }
        let since = *page.unused_since.get_or_insert(self.now);
        if self.now - since < STAYS as i64 {
            ui.request_repaint_after(std::time::Duration::from_millis(STAYS));
            return;
        }
        webview::close(id);
        *page = FilesPage::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_shown_by_their_kind() {
        assert_eq!(kind_of("a/film.MP4"), Some(("video", false)));
        assert_eq!(kind_of("a/table.csv"), Some(("table", true)));
        assert_eq!(kind_of("src/main.rs"), None);
        assert_eq!(kind_of("a.mp4/Makefile"), None);
        // The server gives sounds and videos with their type, so all of these must be known to it.
        for (path, kind) in [("a.mov", "video"), ("a.opus", "audio"), ("a.stl", "model"), ("a.docx", "word")] {
            assert_eq!(kind_of(path).map(|(kind, _)| kind), Some(kind));
        }
    }

    #[test]
    fn the_look_has_a_color_for_everything() {
        let look = look_of_page();
        for part in ["page", "code", "editor"] {
            let colors = look[part].as_object().unwrap();
            assert!(colors.len() > 9);
            assert!(colors.values().all(|color| color.as_str().is_some_and(|color| color.starts_with('#'))), "{part}");
        }
    }

    #[test]
    fn without_the_page_the_window_shows_files_itself() {
        let (app, _wire) = crate::app::fake::window();
        assert!(!app.has_files_page() && !app.is_viewed("a.csv") && !app.is_only_viewed("a.mp4"));
    }
}
