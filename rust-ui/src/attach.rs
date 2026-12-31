//! Files and pictures that go along with a message: chosen, dropped on the window or pasted. Until it is
//! sent, a picture that was pasted lies in a folder of this program, so that it is there after a restart.

use crate::app::{App, Topic, new_id};
use crate::bar::{icon_button, icon_control, square};
use crate::client;
use crate::motion;
use crate::pictures::{Picture, Pictures, decode};
use crate::reader::Hint;
use crate::theme::{self, icons, rgb, sm, tint, xs};
use eframe::egui::{self, Color32, Rect, Sense, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, mpsc};
use std::time::Duration;

/// The server takes no larger pictures. They go along as files, which the agent opens itself.
const MOST_PICTURE: u64 = 10 << 20;
const MOST_FILE: u64 = 2 << 30;
/// A file that comes back from an earlier message is held in memory.
const MOST_BACK: u64 = 256 << 20;
/// So long it may take. The others wait for it.
const LONGEST_BACK: Duration = Duration::from_secs(5 * 60);
const TILE: f32 = 64.0;
const GAP: f32 = 8.0;
const LINE: f32 = 28.0;
/// The folder for pasted pictures, beside the state of the window.
const FOLDER: &str = "attached";
/// Files there that no draft names are deleted when they are older than this.
const FORGOTTEN: Duration = Duration::from_secs(24 * 60 * 60);
/// Highlight colors for circling or marking parts of an attached photo.
const MARK_COLORS: [Color32; 4] = [rgb(0xef4444), rgb(0xfacc15), rgb(0x22c55e), rgb(0x3b82f6)];

#[derive(Clone)]
struct StrokeMark {
    color: Color32,
    /// Normalized coordinates in `[0.0, 1.0]` relative to the photo bounds.
    points: Vec<egui::Pos2>,
}

/// A file of a draft as the next start finds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub name: String,
    pub path: PathBuf,
    /// It lies in the folder of this program, and goes with the draft.
    pub own: bool,
}

#[derive(Clone)]
enum Source {
    Path(PathBuf),
    /// A file in the folder of this program.
    Own(PathBuf),
    /// It could not be written down, so it is only here.
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    Sending,
    /// The server has it under this id.
    Ready(String),
    Broken(String),
}

pub struct Attached {
    key: String,
    name: String,
    mime: String,
    size: u64,
    picture: bool,
    source: Source,
    state: State,
}

impl Attached {
    fn read(source: Source) -> std::io::Result<Vec<u8>> {
        match source {
            Source::Bytes(bytes) => Ok(bytes),
            Source::Path(path) | Source::Own(path) => std::fs::read(path),
        }
    }

    fn question(&self) -> Value {
        json!({
            "type": if self.picture { "image" } else { "file" },
            "name": self.name, "mimeType": self.mime, "sizeBytes": self.size,
        })
    }

    pub fn kept(&self) -> Option<Kept> {
        let (path, own) = match &self.source {
            Source::Path(path) => (path, false),
            Source::Own(path) => (path, true),
            Source::Bytes(_) => return None,
        };
        Some(Kept { name: self.name.clone(), path: path.clone(), own })
    }

    /// Nobody needs its copy in the folder of this program any more.
    fn delete_copy(&self) {
        if let Source::Own(path) = &self.source {
            let _ = std::fs::remove_file(path);
        }
    }
}

type Work = Box<dyn FnOnce() + Send>;

/// Files of earlier messages come back one after another, for all windows, so that few are in memory at once.
static ONE_BY_ONE: LazyLock<mpsc::Sender<Work>> = LazyLock::new(|| {
    let (send, receive) = mpsc::channel::<Work>();
    // Without the thread nobody receives, and each file says that it did not come back.
    let _ = std::thread::Builder::new().name("files".into()).spawn(move || receive.iter().for_each(|work| work()));
    send
});

fn fetch(address: &str) -> Result<Vec<u8>, ureq::Error> {
    let request = client::PLAIN.get(address).config().timeout_recv_body(Some(LONGEST_BACK)).build();
    request.call()?.body_mut().with_config().limit(MOST_BACK).read_to_vec()
}

/// A file of an earlier message in a draft: the draft and the id of the file.
type Wanted = (String, String);

fn wanted(draft: &str, file: &Value) -> Wanted {
    (draft.to_owned(), file["id"].as_str().unwrap_or_default().to_owned())
}

/// What the threads beside the window tell it.
enum News {
    #[cfg_attr(not(windows), allow(dead_code))]
    Chosen(String, Vec<PathBuf>),
    /// The file with this key is on the server under this id, or not.
    Sent(String, String, Result<(), String>),
    /// A file of an earlier message, for a draft.
    Back(String, Value, Result<Vec<u8>, String>),
}

pub struct Attachments {
    /// By the draft they belong to.
    all: HashMap<String, Vec<Attached>>,
    /// Pictures of files that are not on the server yet.
    previews: Pictures,
    /// Files that are asked for or on their way back.
    coming: HashSet<Wanted>,
    /// Files that did not come back, and why. They wait for the person.
    pub lost: HashMap<Wanted, String>,
    /// Ends with this state, and then nobody waits for its files.
    alive: Arc<()>,
    /// When Ctrl was held last.
    held: f64,
    /// Freehand highlights drawn on attached draft photos, keyed by `Attached::key`.
    marks: HashMap<String, Vec<StrokeMark>>,
    /// Unmodified pixels kept before the first highlight so undo and clear stay lossless.
    originals: HashMap<String, Arc<egui::ColorImage>>,
    /// Active highlight color index in `MARK_COLORS`.
    mark_color: usize,
    /// Stroke currently being dragged in the enlarged photo modal.
    drawing: Option<StrokeMark>,
    /// Whether the currently open enlarged draft photo has unbaked stroke changes.
    dirty: bool,
    send: mpsc::Sender<News>,
    receive: mpsc::Receiver<News>,
}

impl Default for Attachments {
    fn default() -> Self {
        let (send, receive) = mpsc::channel();
        Attachments {
            all: HashMap::new(),
            previews: Pictures::default(),
            coming: HashSet::new(),
            lost: HashMap::new(),
            alive: Arc::new(()),
            held: 0.0,
            marks: HashMap::new(),
            originals: HashMap::new(),
            mark_color: 0,
            drawing: None,
            dirty: false,
            send,
            receive,
        }
    }
}

impl Attachments {
    pub fn any(&self, draft: &str) -> bool {
        self.all.get(draft).is_some_and(|files| !files.is_empty())
    }

    pub fn take(&mut self, draft: &str) -> Vec<Attached> {
        self.all.remove(draft).unwrap_or_default()
    }

    pub fn take_all(&mut self) -> HashMap<String, Vec<Attached>> {
        std::mem::take(&mut self.all)
    }

    /// What the next start needs to have the files again.
    pub fn kept(&self) -> BTreeMap<String, Vec<Kept>> {
        let of = |files: &Vec<Attached>| files.iter().filter_map(Attached::kept).collect::<Vec<_>>();
        self.all
            .iter()
            .map(|(draft, files)| (draft.clone(), of(files)))
            .filter(|(_, files)| !files.is_empty())
            .collect()
    }
}

/// Whether this program gave a file its name: an id and an ending.
fn is_copy(path: &Path) -> bool {
    let name = path.file_stem().and_then(|name| name.to_str()).unwrap_or_default();
    let parts = name.split('-').map(|part| part.bytes().all(|one| one.is_ascii_hexdigit()).then_some(part.len()));
    path.extension().is_some() && parts.eq([8, 4, 4, 4, 12].map(Some))
}

/// Deletes copies that no draft names, such as those of messages that were sent just before an end.
pub fn delete_forgotten(folder: &Path, named: &[PathBuf]) {
    let folder = folder.join(FOLDER);
    // A link or a junction leads to a folder of somebody else.
    if !std::fs::symlink_metadata(&folder).is_ok_and(|about| about.is_dir()) {
        return;
    }
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if !is_copy(&entry.path()) || !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let age = entry.metadata().and_then(|about| about.modified()).ok().and_then(|time| time.elapsed().ok());
        if age.is_some_and(|age| age > FORGOTTEN) && !named.contains(&entry.path()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The kind of a picture the server takes, by the ending of its name.
fn picture_kind(name: &str) -> Option<&'static str> {
    let ending = name.rsplit_once('.')?.1.to_ascii_lowercase();
    match ending.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn name_of(file: &Value) -> String {
    file["name"].as_str().unwrap_or("file").to_owned()
}

fn file_kind(name: &str) -> &'static str {
    let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_ascii_lowercase()).unwrap_or_default();
    match ending.as_str() {
        "pdf" => "application/pdf",
        "json" => "application/json",
        "zip" => "application/zip",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "md" => "text/markdown",
        "txt" | "log" | "rs" | "ts" | "tsx" | "js" | "py" | "toml" | "yaml" | "yml" => "text/plain",
        _ => picture_kind(name).unwrap_or("application/octet-stream"),
    }
}

/// As the web app writes it: `12 KB`, `3.4 MB`.
pub fn size_name(bytes: u64) -> String {
    let kilobytes = bytes.div_ceil(1024);
    match kilobytes {
        0 => "0 bytes".into(),
        1..1024 => format!("{kilobytes} KB"),
        _ => format!("{:.1} MB", kilobytes as f64 / 1024.0),
    }
}

/// Tiles for pictures, then a line for each file and for those that come back. Gives the height of all.
fn room(files: &[Attached], coming: usize, width: f32) -> f32 {
    let pictures = files.iter().filter(|file| file.picture).count();
    let others = files.len() - pictures + coming;
    let in_row = ((width + GAP) / (TILE + GAP)).floor().max(1.0) as usize;
    let mut height = 0.0;
    if pictures > 0 {
        height += pictures.div_ceil(in_row) as f32 * (TILE + GAP) - GAP + 12.0;
    }
    if others > 0 {
        height += others as f32 * (LINE + 4.0) - 4.0 + 12.0;
    }
    height
}

/// Distance from point `p` to segment `a..b`.
fn segment_distance(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq <= 1e-6 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn blend_pixel(dst: Color32, src: Color32, alpha: f32) -> Color32 {
    let [dr, dg, db, da] = dst.to_srgba_unmultiplied();
    let [sr, sg, sb, _] = src.to_srgba_unmultiplied();
    let a = alpha.clamp(0.0, 1.0);
    let mix = |d: u8, s: u8| (d as f32 * (1.0 - a) + s as f32 * a).round() as u8;
    Color32::from_rgba_unmultiplied(mix(dr, sr), mix(dg, sg), mix(db, sb), da.max((a * 255.0).round() as u8))
}

/// Bakes normalized highlight strokes onto a copy of `base` with anti-aliased circular brush strokes.
fn rasterize_marks(base: &egui::ColorImage, marks: &[StrokeMark]) -> egui::ColorImage {
    let mut out = base.clone();
    let (w, h) = (out.width(), out.height());
    if w == 0 || h == 0 || marks.is_empty() {
        return out;
    }
    let (fw, fh) = ((w.saturating_sub(1)).max(1) as f32, (h.saturating_sub(1)).max(1) as f32);
    let radius = (w.min(h) as f32 * 0.0045).clamp(2.0, 9.0);
    let pad = radius.ceil() as isize + 1;
    for mark in marks {
        if mark.points.is_empty() {
            continue;
        }
        let to_px = |pt: egui::Pos2| pos2(pt.x.clamp(0.0, 1.0) * fw, pt.y.clamp(0.0, 1.0) * fh);
        let pairs: Vec<(egui::Pos2, egui::Pos2)> = if mark.points.len() == 1 {
            let p = to_px(mark.points[0]);
            vec![(p, p)]
        } else {
            mark.points.windows(2).map(|win| (to_px(win[0]), to_px(win[1]))).collect()
        };
        for (a, b) in pairs {
            let min_x = ((a.x.min(b.x) as isize) - pad).clamp(0, w as isize - 1) as usize;
            let max_x = ((a.x.max(b.x) as isize) + pad).clamp(0, w as isize - 1) as usize;
            let min_y = ((a.y.min(b.y) as isize) - pad).clamp(0, h as isize - 1) as usize;
            let max_y = ((a.y.max(b.y) as isize) + pad).clamp(0, h as isize - 1) as usize;
            for py in min_y..=max_y {
                for px in min_x..=max_x {
                    let dist = segment_distance(pos2(px as f32, py as f32), a, b);
                    let coverage = (radius + 0.5 - dist).clamp(0.0, 1.0);
                    if coverage > 0.0 {
                        out[(px, py)] = blend_pixel(out[(px, py)], mark.color, coverage);
                    }
                }
            }
        }
    }
    out
}

fn encode_png(image: &egui::ColorImage) -> Option<Vec<u8>> {
    let [width, height] = image.resolution().map(|side| side as u32);
    let bytes: Vec<u8> = image.pixels().iter().flat_map(|pixel| pixel.to_srgba_unmultiplied()).collect();
    let mut png = std::io::Cursor::new(Vec::new());
    let kind = image::ExtendedColorType::Rgba8;
    image::write_buffer_with_format(&mut png, &bytes, width, height, kind, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// The part of a picture that fills a place of this shape.
pub fn cover(picture: egui::Vec2, place: egui::Vec2) -> Rect {
    let scale = (place.x / picture.x).max(place.y / picture.y);
    let shown = place / (picture * scale);
    Rect::from_center_size(pos2(0.5, 0.5), shown)
}

/// The cross that takes a file away: a solid circle, so that it shows on every photo.
fn round_cross(ui: &Ui, place: Rect, name: &str) -> egui::Response {
    let spot = ui.painter().add(egui::Shape::Noop);
    let response = icon_button(ui, place, name, icons::X, 12.0, theme::text());
    let color = crate::motion::near(ui, &response, theme::cross(), theme::cross_hover());
    ui.painter().set(spot, egui::Shape::circle_filled(place.center(), 10.0, color));
    response
}

pub fn thumbnail(ui: &Ui, place: Rect, radius: f32, picture: Option<&Picture>) {
    theme::fill(ui.painter(), place, radius, theme::control_rest());
    match picture {
        Some(Picture::Ready(texture)) => {
            let part = cover(texture.resolution_vec2(), place.size());
            let shape = egui::epaint::RectShape::filled(place, radius, Color32::WHITE).with_texture(texture.id(), part);
            ui.painter().add(shape);
        }
        Some(Picture::Broken(_)) => icons::CIRCLE_ALERT.draw(ui.painter(), place.center(), 16.0, theme::warning()),
        _ => icons::IMAGE.draw(ui.painter(), place.center(), 16.0, theme::muted()),
    }
}

/// Files that were copied in Explorer. egui knows only text and pictures, and says nothing when
/// Ctrl+V finds neither, so this looks when V is let go. Ctrl is often let go just before it.
#[cfg(windows)]
fn copied_files(ui: &Ui, held: &mut f64, wanted: bool) -> Vec<PathBuf> {
    let pasted = ui.input(|input| {
        let command = |event: &egui::Event| matches!(event, egui::Event::ModifiersChanged(held) if held.command_only());
        if input.modifiers.command_only() || input.events.iter().any(command) {
            *held = input.time;
        }
        let up = |event: &egui::Event| matches!(event, egui::Event::Key { key: egui::Key::V, pressed: false, .. });
        input.events.iter().any(up) && input.time - *held < 0.5
    });
    if !pasted || !wanted {
        return Vec::new();
    }
    arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get().file_list()).unwrap_or_default()
}

/// Files that were copied in the Finder. It gives their names and pictures too, which are then not pasted.
#[cfg(target_os = "macos")]
fn copied_files(ui: &Ui, _: &mut f64, wanted: bool) -> Vec<PathBuf> {
    let pastes = |event: &egui::Event| matches!(event, egui::Event::Paste(_) | egui::Event::PasteImage(_));
    if cfg!(test) || !wanted || !ui.input(|input| input.events.iter().any(pastes)) {
        return Vec::new();
    }
    let files = arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get().file_list()).unwrap_or_default();
    if !files.is_empty() {
        ui.input_mut(|input| input.events.retain(|event| !pastes(event)));
    }
    files
}

#[cfg(not(any(windows, target_os = "macos")))]
fn copied_files(_: &Ui, _: &mut f64, _: bool) -> Vec<PathBuf> {
    Vec::new()
}

impl App {
    pub fn has_files(&self) -> bool {
        self.attachments.any(&self.draft_key())
    }

    pub fn choose_files(&mut self) {
        #[cfg(windows)]
        {
            let (send, key) = (self.attachments.send.clone(), self.draft_key());
            let (owner, answered) = (crate::webview::owner(), crate::windows::answered(&self.ctx));
            std::thread::spawn(move || {
                let paths = crate::dialogs::file_dialog(owner.as_ref()).set_title("Attach files").pick_files();
                let _ = send.send(News::Chosen(key, paths.unwrap_or_default()));
                answered();
            });
        }
        #[cfg(target_os = "macos")]
        {
            let (send, key, ctx) = (self.attachments.send.clone(), self.draft_key(), self.ctx.clone());
            let asks = crate::webview::mac::choose("Attach files", None, false, move |paths| {
                let _ = send.send(News::Chosen(key.clone(), paths));
                ctx.request_repaint();
            });
            if asks {
                return;
            }
        }
        #[cfg(not(windows))]
        self.say("Drop the files on this window to attach them.");
    }

    pub fn attach_path(&mut self, draft: &str, path: PathBuf) {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let size = match std::fs::metadata(&path) {
            Ok(about) if about.is_file() => about.len(),
            Ok(_) => return self.say("Folders cannot be attached. Write the path of the folder instead."),
            Err(_) => return self.say(format!("{name} could not be read.")),
        };
        self.attach(draft, name, size, Source::Path(path));
    }

    pub fn attach_picture(&mut self, image: &egui::ColorImage) {
        let [width, height] = image.resolution().map(|side| side as u32);
        let bytes: Vec<u8> = image.pixels().iter().flat_map(|pixel| pixel.to_srgba_unmultiplied()).collect();
        let mut png = std::io::Cursor::new(Vec::new());
        let kind = image::ExtendedColorType::Rgba8;
        if image::write_buffer_with_format(&mut png, &bytes, width, height, kind, image::ImageFormat::Png).is_err() {
            return self.say("The picture could not be pasted.");
        }
        let png = png.into_inner();
        let draft = self.draft_key();
        self.attach_bytes(&draft, "image.png".into(), png);
    }

    /// A file that is nowhere on this computer is written down first, so that it is not lost.
    fn attach_bytes(&mut self, draft: &str, name: String, bytes: Vec<u8>) {
        let size = bytes.len() as u64;
        let folder = self.stored.folder.join(FOLDER);
        let ending = name.rsplit_once('.').map(|(_, ending)| ending).filter(|ending| {
            (1..=8).contains(&ending.len()) && ending.bytes().all(|letter| letter.is_ascii_alphanumeric())
        });
        let path = folder.join(format!("{}.{}", new_id(), ending.unwrap_or("bin")));
        let known = !self.stored.folder.as_os_str().is_empty();
        let written = known && std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&path, &bytes)).is_ok();
        let source = if written { Source::Own(path) } else { Source::Bytes(bytes) };
        self.attach(draft, name, size, source);
    }

    /// A file of a draft from the last time.
    pub fn attach_kept(&mut self, draft: &str, name: String, path: PathBuf, own: bool) {
        match std::fs::metadata(&path) {
            Ok(about) if about.is_file() => {
                let source = if own { Source::Own(path) } else { Source::Path(path) };
                self.attach(draft, name, about.len(), source);
            }
            _ => self.say(format!("{name} is not there any more, so it is not attached now.")),
        }
    }

    fn attach(&mut self, draft: &str, name: String, size: u64, source: Source) {
        if size == 0 || size > MOST_FILE {
            let why = if size == 0 { "is empty" } else { "is larger than 2 GB" };
            return self.say(format!("{name} {why}, so it cannot be attached."));
        }
        let picture = picture_kind(&name).filter(|_| size <= MOST_PICTURE);
        let mime = picture.unwrap_or_else(|| file_kind(&name)).to_owned();
        let file =
            Attached { key: new_id(), name, mime, size, picture: picture.is_some(), source, state: State::Sending };
        self.preview(&file);
        // It must be there before it is sent, because the answer can be a refusal at once.
        let key = file.key.clone();
        self.attachments.all.entry(draft.to_owned()).or_default().push(file);
        self.upload_again(&key);
    }

    fn preview(&mut self, file: &Attached) {
        if file.picture && self.attachments.previews.get(&file.key).is_none() {
            self.attachments.previews.expect(&file.key);
            let source = file.source.clone();
            self.attachments.previews.load_with(&self.ctx, file.key.clone(), move || {
                decode(&Attached::read(source).map_err(|_| "The picture could not be read.")?)
            });
        }
    }

    /// Fetches a file of an earlier message, to send it again with this draft.
    /// It is written down until it is here, so that a new connection or start asks again.
    pub fn bring_back(&mut self, draft: &str, file: Value) {
        let files = self.stored.restoring.entry(draft.to_owned()).or_default();
        if !files.iter().any(|one| one["id"] == file["id"]) {
            files.push(file.clone());
        }
        self.fetch_back(draft, file);
    }

    fn fetch_back(&mut self, draft: &str, file: Value) {
        let wanted = wanted(draft, &file);
        if self.attachments.lost.contains_key(&wanted) || !self.attachments.coming.insert(wanted) {
            return;
        }
        let payload = json!({ "resource": { "_tag": "attachment", "attachmentId": file["id"] } });
        self.ask("assets.createUrl", payload, Topic::Restore(draft.to_owned(), file));
    }

    /// Asks for all files that are still to come back. Those of a side chat it fetches itself.
    pub fn fetch_restoring(&mut self) {
        let mine = self.stored.restoring.iter().filter(|(draft, _)| !self.sides.contains_key(*draft));
        let mine: Vec<_> =
            mine.flat_map(|(draft, files)| files.iter().map(|file| (draft.clone(), file.clone()))).collect();
        for (draft, file) in mine {
            self.fetch_back(&draft, file);
        }
    }

    /// The file is here or will never be. Gives whether it was still waited for.
    fn end_restore(&mut self, draft: &str, file: &Value) -> bool {
        let Some(files) = self.stored.restoring.get_mut(draft) else { return false };
        let place = files.iter().position(|one| one["id"] == file["id"]);
        if let Some(place) = place {
            files.remove(place);
        }
        if files.is_empty() {
            self.stored.restoring.remove(draft);
        }
        place.is_some()
    }

    /// The person wants a file that did not come back.
    pub fn fetch_again(&mut self, draft: &str, file: &Value) {
        self.attachments.lost.remove(&wanted(draft, file));
        self.fetch_back(draft, file.clone());
    }

    /// The message goes without this file of the earlier one.
    pub fn leave_out(&mut self, draft: &str, file: &Value) {
        self.attachments.lost.remove(&wanted(draft, file));
        self.end_restore(draft, file);
    }

    /// The file stays with the draft, and the person can try it again or leave it out.
    fn not_back(&mut self, draft: &str, file: &Value, why: String) {
        let waits =
            self.stored.restoring.get(draft).is_some_and(|files| files.iter().any(|one| one["id"] == file["id"]));
        // A side chat asks for its files itself.
        if waits && !self.sides.contains_key(draft) {
            self.say(format!("{} did not come back. {why}", name_of(file)));
            self.attachments.lost.insert(wanted(draft, file), why);
        }
    }

    /// The download of a file ended.
    fn came_back(&mut self, draft: &str, file: &Value, outcome: Result<Vec<u8>, String>) {
        self.attachments.coming.remove(&wanted(draft, file));
        match outcome {
            Ok(bytes) => {
                let owner = match self.sides.get_mut(draft) {
                    Some(side) => side,
                    None => self,
                };
                if owner.end_restore(draft, file) {
                    owner.attach_bytes(draft, name_of(file), bytes);
                }
            }
            // Without a connection it is asked for again with the next one.
            Err(_) if !self.connected => {}
            Err(problem) => self.not_back(draft, file, problem),
        }
    }

    pub fn hear_restore(&mut self, draft: &str, file: Value, outcome: Result<Value, String>) {
        self.attachments.coming.remove(&wanted(draft, &file));
        let relative = match outcome {
            Err(problem) if problem == client::LOST || problem == client::AWAY => return,
            Err(problem) if !problem.contains("NotFound") => return self.not_back(draft, &file, problem),
            Err(_) => None,
            Ok(answer) => answer["relativeUrl"].as_str().map(str::to_owned),
        };
        let Some(relative) = relative else {
            return self.not_back(draft, &file, "It is not there any more.".into());
        };
        self.attachments.coming.insert(wanted(draft, &file));
        let (address, draft) = (format!("{}{relative}", self.address), draft.to_owned());
        let (send, wake) = (self.attachments.send.clone(), crate::windows::waker(&self.ctx));
        let (alive, back) = (Arc::downgrade(&self.attachments.alive), (draft.clone(), file.clone()));
        let work = move || {
            if alive.strong_count() > 0 {
                let _ = send.send(News::Back(draft, file, fetch(&address).map_err(|error| error.to_string())));
                wake();
            }
        };
        if ONE_BY_ONE.send(Box::new(work)).is_err() {
            self.came_back(&back.0, &back.1, Err("The computer is too busy.".into()));
        }
    }

    fn attached(&mut self, key: &str) -> Option<&mut Attached> {
        self.attachments.all.values_mut().flatten().find(|file| file.key == key)
    }

    /// The server said where the file goes.
    pub fn hear_upload(&mut self, key: &str, outcome: Result<Value, String>) {
        let (address, cookie) = (self.address.clone(), self.stored.sessions.get(&self.address).cloned());
        let (send, wake) = (self.attachments.send.clone(), crate::windows::waker(&self.ctx));
        let Some(file) = self.attached(key) else { return };
        let answer = match outcome {
            Ok(answer) => answer,
            Err(problem) => {
                file.state = State::Broken(problem);
                return;
            }
        };
        let text = |name: &str| answer[name].as_str().unwrap_or_default().to_owned();
        let (id, address) = (text("attachmentId"), format!("{address}{}", text("relativeUrl")));
        let (source, size, key) = (file.source.clone(), file.size, file.key.clone());
        std::thread::spawn(move || {
            let mut request = ureq::post(&address).header("content-length", size.to_string());
            if let Some(cookie) = cookie {
                request = request.header("cookie", cookie);
            }
            let sent = match source {
                Source::Bytes(bytes) => request.send(bytes).map_err(|error| error.to_string()),
                Source::Path(path) | Source::Own(path) => match std::fs::File::open(path) {
                    Ok(file) => request
                        .send(ureq::SendBody::from_owned_reader(file.take(size)))
                        .map_err(|error| error.to_string()),
                    Err(error) => Err(error.to_string()),
                },
            };
            let _ = send.send(News::Sent(key, id, sent.map(|_| ())));
            wake();
        });
    }

    pub fn take_files(&mut self, ui: &Ui) {
        self.attachments.previews.take_loaded(ui.ctx());
        let news: Vec<News> = self.attachments.receive.try_iter().collect();
        for news in news {
            match news {
                News::Chosen(draft, paths) => {
                    for path in paths {
                        self.attach_path(&draft, path);
                    }
                    self.composer.focus = true;
                }
                News::Back(draft, file, outcome) => self.came_back(&draft, &file, outcome),
                News::Sent(key, id, outcome) => {
                    if let Some(file) = self.attached(&key) {
                        file.state = match outcome {
                            Ok(()) => State::Ready(id),
                            Err(problem) => State::Broken(problem),
                        };
                    }
                }
            }
        }
        // With a side chat or nested pane open, files go to the message box that has the keyboard.
        let mine = match self.is_nested() {
            true => ui.memory(|memory| memory.has_focus(self.message_box())),
            false => !self.side_has_keyboard(ui.ctx()),
        };
        if !mine {
            return;
        }
        let dropped = ui.input(|input| input.raw.dropped_files.clone());
        let draft = self.draft_key();
        for file in dropped {
            self.attach_path(&draft, file.path().to_path_buf());
        }
        // What is pasted into another field or a terminal is not for the message.
        let pastes = self.box_takes_words(ui);
        for path in copied_files(ui, &mut self.attachments.held, pastes) {
            self.attach_path(&draft, path);
        }
        let pasted: Vec<_> = ui.input(|input| {
            let pictures = input.events.iter().filter_map(|event| match event {
                egui::Event::PasteImage(image) if pastes => Some(image.clone()),
                _ => None,
            });
            pictures.collect()
        });
        for image in pasted {
            self.attach_picture(&image);
        }
        if ui.input(|input| !input.raw.hovered_files.is_empty()) {
            let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drop"));
            let painter = ui.ctx().layer_painter(layer);
            let all = ui.ctx().content_rect();
            painter.rect_filled(all, 0.0, tint(rgb(0x09090d), 0.7));
            let words =
                sm(theme::text()).size(18.0, 26.0).weight(600.0).lay(&painter, "Drop files to attach them", 400.0);
            painter.galley(all.center() - words.size() / 2.0, words, theme::text());
        }
    }

    pub fn files_room(&self, width: f32) -> f32 {
        let draft = self.draft_key();
        let coming = self.stored.restoring.get(&draft).map_or(0, Vec::len);
        room(self.attachments.all.get(&draft).map_or(&[], Vec::as_slice), coming, width)
    }

    /// The files of the open draft, above its text.
    pub fn attached_files(&mut self, ui: &mut Ui, at: egui::Pos2, width: f32, at_once: bool) {
        let draft = self.draft_key();
        let coming = self.stored.restoring.get(&draft).cloned().unwrap_or_default();
        let files = self.attachments.all.get(&draft).map_or(&[][..], Vec::as_slice);
        let painter = ui.painter().clone();
        let (mut x, mut y) = (at.x, at.y);
        let mut gone = None;
        let mut again = None;
        let mut shown = None;
        let mut copied = None;
        for file in files.iter().filter(|file| file.picture) {
            if x > at.x && x + TILE > at.x + width {
                (x, y) = (at.x, y + TILE + GAP);
            }
            let id = ui.scope_id().with(("tile", &draft, &file.key));
            // The others move up when one is taken out.
            let left = at.x + motion::ahead(ui.ctx(), id.with("x"), x - at.x, motion::FOLD, at_once);
            let top = at.y + motion::ahead(ui.ctx(), id.with("y"), y - at.y, motion::FOLD, at_once);
            motion::passing(ui, id, (true, at_once), (motion::COLORS, 4.0), |ui, down| {
                let (x, y) = (left, top + down);
                let painter = ui.painter().clone();
                let tile = square(x, y, TILE);
                thumbnail(ui, tile, 8.0, self.attachments.previews.get(&file.key));
                let response = ui
                    .interact(tile, ui.scope_id().with(("file", &file.key)), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                egui::Popup::context_menu(&response).frame(crate::title_menu::frame()).show(|ui| {
                    ui.set_width(150.0);
                    if crate::title_menu::line(ui, icons::COPY, "Copy photo", "", false) {
                        copied = Some(file.key.clone());
                    }
                });
                if response.clicked() {
                    shown = Some(file.key.clone());
                }
                match &file.state {
                    State::Sending => {
                        theme::fill(&painter, tile, 8.0, tint(Color32::BLACK, 0.45));
                        let words = xs(theme::text()).lay(&painter, "Sending", TILE);
                        painter.galley(tile.center() - words.size() / 2.0, words, theme::text());
                    }
                    State::Broken(why) => {
                        theme::fill(&painter, tile, 8.0, tint(Color32::BLACK, 0.6));
                        let retry = square(x + 20.0, y + 20.0, 24.0);
                        let retry = icon_control(ui, retry, "Send again", icons::REFRESH_CW, 14.0, theme::warning());
                        if retry.hint(why).clicked() {
                            again = Some(file.key.clone());
                        }
                    }
                    State::Ready(_) => {}
                }
                let cross = square(x + TILE - 24.0, y + 4.0, 20.0);
                if round_cross(ui, cross, &format!("Remove {}", file.key)).clicked() {
                    gone = Some(file.key.clone());
                }
            });
            x += TILE + GAP;
        }
        if files.iter().any(|file| file.picture) {
            y += TILE + 12.0;
        }
        for file in files.iter().filter(|file| !file.picture) {
            let id = ui.scope_id().with(("line", &draft, &file.key));
            let top = at.y + motion::ahead(ui.ctx(), id.with("y"), y - at.y, motion::FOLD, at_once);
            motion::passing(ui, id, (true, at_once), (motion::COLORS, 4.0), |ui, down| {
                let y = top + down;
                let painter = ui.painter().clone();
                crate::file_icons::draw(&painter, pos2(at.x, y + 6.0), 16.0, &file.name);
                let (about, color) = match &file.state {
                    State::Sending => ("Sending…".to_owned(), theme::muted()),
                    State::Ready(_) => (size_name(file.size), theme::muted()),
                    State::Broken(why) => (format!("Not sent: {why}"), theme::error_text()),
                };
                let about = xs(color).lay(&painter, &about, width / 2.0);
                let left = at.x + width - 28.0 - about.size().x;
                sm(theme::text()).fit(ui, pos2(at.x + 24.0, y + 4.0), &file.name, left - at.x - 36.0);
                theme::label(ui, pos2(left, y + 6.0), about, color);
                let cross = square(at.x + width - 22.0, y + 3.0, 22.0);
                if round_cross(ui, cross, &format!("Remove {}", file.key)).clicked() {
                    gone = Some(file.key.clone());
                }
            });
            y += LINE + 4.0;
        }
        let (mut wanted_again, mut left_out) = (None, None);
        for file in &coming {
            let name = name_of(file);
            crate::file_icons::draw(&painter, pos2(at.x, y + 6.0), 16.0, &name);
            let why = self.attachments.lost.get(&wanted(&draft, file));
            let (about, color) = match why {
                None => ("Coming back…".to_owned(), theme::muted()),
                Some(why) => (format!("Did not come back: {why}"), theme::error_text()),
            };
            let about = xs(color).lay(&painter, &about, width / 2.0);
            let left = at.x + width - 54.0 - about.size().x;
            sm(theme::text()).fit(ui, pos2(at.x + 24.0, y + 4.0), &name, left - at.x - 36.0);
            theme::label(ui, pos2(left, y + 6.0), about, color);
            let id = file["id"].as_str().unwrap_or_default();
            let place = |right: f32| square(at.x + width - right, y + 3.0, 22.0);
            let retry = format!("Try again {id}");
            if why.is_some()
                && icon_button(ui, place(48.0), &retry, icons::REFRESH_CW, 12.0, theme::warning()).clicked()
            {
                wanted_again = Some(file);
            }
            if round_cross(ui, place(22.0), &format!("Remove {id}")).clicked() {
                left_out = Some(file);
            }
            y += LINE + 4.0;
        }
        if let Some(file) = wanted_again {
            self.fetch_again(&draft, file);
        }
        if let Some(file) = left_out {
            self.leave_out(&draft, file);
        }
        if let Some(key) = copied {
            self.copy_picture(ui.ctx(), &key, true);
        }
        if let Some(key) = shown {
            self.timeline.gallery = self
                .attachments
                .all
                .get(&draft)
                .into_iter()
                .flatten()
                .filter(|f| f.picture)
                .map(|f| (f.key.clone(), Value::Null))
                .collect();
            self.enlarged = Some((key, true));
        }
        if let Some(key) = again {
            self.upload_again(&key);
        }
        if let Some(key) = gone {
            let files = self.attachments.all.get_mut(&draft).into_iter();
            for files in files {
                if let Some(place) = files.iter().position(|file| file.key == key) {
                    let file = files.remove(place);
                    file.delete_copy();
                    self.attachments.previews.forget(&file.key);
                    self.attachments.marks.remove(&file.key);
                    self.attachments.originals.remove(&file.key);
                    if let State::Ready(id) = file.state {
                        self.ask("attachments.delete", json!({ "attachmentId": id }), Topic::Quiet);
                    }
                    break;
                }
            }
        }
    }

    /// What the message says about its files, or why it cannot go yet.
    pub fn files_to_send(&self) -> Result<Vec<Value>, &'static str> {
        let draft = self.draft_key();
        if let Some(files) = self.stored.restoring.get(&draft) {
            if files.iter().any(|file| self.attachments.lost.contains_key(&wanted(&draft, file))) {
                return Err("A file did not come back. Try it again or remove it.");
            }
            return Err("The files are still on their way. Send the message in a moment.");
        }
        let files = self.attachments.all.get(&draft).into_iter().flatten();
        let ready = files.map(|file| match &file.state {
            State::Ready(id) => Ok(json!({
                "type": if file.picture { "image" } else { "file" }, "id": id,
                "name": file.name, "mimeType": file.mime, "sizeBytes": file.size,
            })),
            State::Sending => Err("The files are still on their way. Send the message in a moment."),
            State::Broken(_) => Err("A file did not arrive. Send it again or remove it."),
        });
        ready.collect()
    }

    /// Files come back to a draft. The server may have taken over what it got, so they are sent again.
    pub fn send_files_again(&mut self, draft: &str, files: Vec<Attached>) {
        for mut file in files {
            file.state = State::Sending;
            self.preview(&file);
            let key = file.key.clone();
            self.attachments.all.entry(draft.to_owned()).or_default().push(file);
            self.upload_again(&key);
        }
    }

    /// Files of another state of the window. Those that are on the server stay there.
    pub fn take_files_over(&mut self, draft: &str, files: Vec<Attached>) {
        let (ready, others): (Vec<_>, _) = files.into_iter().partition(|file| matches!(file.state, State::Ready(_)));
        for file in ready {
            self.preview(&file);
            self.attachments.all.entry(draft.to_owned()).or_default().push(file);
        }
        self.send_files_again(draft, others);
    }

    fn upload_again(&mut self, key: &str) {
        let Some(file) = self.attached(key) else { return };
        file.state = State::Sending;
        let (key, payload) = (file.key.clone(), file.question());
        self.ask("attachments.createUploadUrl", payload, Topic::Upload(key));
    }

    pub fn forget_files(&mut self, files: &[Attached]) {
        for file in files {
            self.attachments.previews.forget(&file.key);
            self.attachments.marks.remove(&file.key);
            self.attachments.originals.remove(&file.key);
            file.delete_copy();
        }
    }

    /// Bakes any highlight strokes onto the attached photo, updates its thumbnail, and re-uploads it.
    fn bake_marks(&mut self, ctx: &egui::Context, key: &str) {
        let base = self.attachments.originals.get(key).cloned().or_else(|| {
            let img = Arc::new(self.attachments.previews.image(key)?.clone());
            self.attachments.originals.insert(key.to_owned(), Arc::clone(&img));
            Some(img)
        });
        let Some(base) = base else { return };
        let marks = self.attachments.marks.get(key).map_or(&[][..], Vec::as_slice);
        let baked = rasterize_marks(&base, marks);
        let Some(png) = encode_png(&baked) else { return };
        self.attachments.previews.replace(ctx, key, baked);
        let size = png.len() as u64;
        let folder = self.stored.folder.join(FOLDER);
        let path = folder.join(format!("{}.png", new_id()));
        let known = !self.stored.folder.as_os_str().is_empty();
        let written = known && std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&path, &png)).is_ok();
        let source = if written { Source::Own(path) } else { Source::Bytes(png) };
        let old_id = {
            let Some(file) = self.attached(key) else { return };
            file.delete_copy();
            file.source = source;
            file.size = size;
            file.mime = "image/png".to_owned();
            match std::mem::replace(&mut file.state, State::Sending) {
                State::Ready(id) => Some(id),
                _ => None,
            }
        };
        if let Some(id) = old_id {
            self.ask("attachments.delete", json!({ "attachmentId": id }), Topic::Quiet);
        }
        self.upload_again(key);
    }

    /// What a picture is called, wherever it is from.
    fn picture_name(&self, key: &str, own: bool) -> String {
        if own {
            let file = self.attachments.all.values().flatten().find(|file| file.key == key);
            return file.map(|file| file.name.clone()).unwrap_or_default();
        }
        let files =
            self.conversation.items.iter().filter_map(|item| item.more.get("attachments")?.as_array()).flatten();
        let mut named = files.filter(|file| crate::timeline::picture_key(file) == key);
        let name = named.find_map(|file| file["name"].as_str());
        name.map_or_else(|| key.rsplit(['/', '\\', '\0']).next().unwrap_or_default().to_owned(), str::to_owned)
    }

    /// Right-click menu on a photo with an option to copy it to the clipboard.
    pub fn photo_menu(&mut self, response: &egui::Response, key: &str, own: bool) {
        let mut copy = false;
        egui::Popup::context_menu(response).frame(crate::title_menu::frame()).show(|ui| {
            ui.set_width(150.0);
            if crate::title_menu::line(ui, icons::COPY, "Copy photo", "", false) {
                copy = true;
            }
        });
        if copy {
            self.copy_picture(&response.ctx, key, own);
        }
    }

    /// Copies a loaded photo to the clipboard and shows a short notice.
    pub fn copy_picture(&mut self, ctx: &egui::Context, key: &str, own: bool) {
        let image = if own { self.attachments.previews.image(key) } else { self.pictures.image(key) };
        if let Some(image) = image {
            ctx.copy_image(image.clone());
            self.say("Photo copied.");
        } else {
            self.say("The photo is not loaded yet.");
        }
    }

    /// One picture over the whole window. Draft photos can be highlighted by dragging directly on them.
    pub fn enlarged_picture(&mut self, ui: &mut Ui) {
        let Some((key, own)) = self.enlarged.clone() else { return };
        let picture = if own { self.attachments.previews.get(&key) } else { self.pictures.get(&key) };
        let area = ui.ctx().content_rect();
        let name = self.picture_name(&key, own);
        let gallery = self.timeline.gallery.clone();
        let index = gallery.iter().position(|(id, _)| *id == key).filter(|_| gallery.len() > 1);
        let mut next = None;
        let mut copy = false;
        let mut undo = false;
        let mut clear = false;
        let mut pick_color = None;
        let mut started_mark = None;
        let mut added_point = None;
        let mut finished_mark = false;
        let active_color = MARK_COLORS[self.attachments.mark_color.min(MARK_COLORS.len() - 1)];
        let has_marks = self.attachments.marks.get(&key).is_some_and(|list| !list.is_empty());
        let saved_marks = self.attachments.marks.get(&key).cloned().unwrap_or_default();
        let drawing_now = self.attachments.drawing.clone();
        let whole =
            egui::Modal::default_area(egui::Id::unique("enlarged")).anchor(egui::Align2::LEFT_TOP, vec2(0.0, 0.0));
        crate::pages::to_front(ui.ctx(), "enlarged");
        let modal = egui::Modal::new(egui::Id::unique("enlarged")).frame(egui::Frame::NONE).area(whole);
        let shown = modal.backdrop_color(tint(Color32::BLACK, 0.72)).show(ui.ctx(), |ui| {
            let (rect, response) = ui.allocate_exact_size(area.size(), Sense::click());
            // Room on all sides, so that the window behind it stays in sight. A small window has less of it.
            let room = vec2((area.width() * 0.09).min(120.0), (area.height() * 0.08).clamp(56.0, 96.0));
            let frame = rect.shrink2(room);
            crate::viewers::draw_picture_calm(ui, frame, picture);
            let place = crate::viewers::picture_rect_calm(frame, picture);
            let mut toolbar_rect = None;
            if own && let Some(place) = place {
                let draw_zone = ui
                    .interact(place, ui.scope_id().with(("annotate", &key)), Sense::click_and_drag())
                    .on_hover_cursor(egui::CursorIcon::Crosshair);
                let to_norm = |pos: egui::Pos2| {
                    pos2(
                        ((pos.x - place.left()) / place.width().max(1.0)).clamp(0.0, 1.0),
                        ((pos.y - place.top()) / place.height().max(1.0)).clamp(0.0, 1.0),
                    )
                };
                if draw_zone.drag_started_by(egui::PointerButton::Primary)
                    && let Some(pos) = draw_zone.interact_pointer_pos()
                {
                    started_mark = Some(to_norm(pos));
                } else if draw_zone.dragged_by(egui::PointerButton::Primary)
                    && let Some(pos) = draw_zone.interact_pointer_pos()
                {
                    added_point = Some(to_norm(pos));
                } else if draw_zone.drag_stopped() {
                    finished_mark = true;
                }
                let stroke_w = (place.width().min(place.height()) * 0.009).clamp(3.0, 12.0);
                let painter = ui.painter().with_clip_rect(place);
                let draw_mark = |mark: &StrokeMark| {
                    let pts: Vec<egui::Pos2> = mark
                        .points
                        .iter()
                        .map(|p| pos2(place.left() + p.x * place.width(), place.top() + p.y * place.height()))
                        .collect();
                    if pts.len() == 1 {
                        painter.circle_filled(pts[0], stroke_w * 0.5, mark.color);
                    } else if pts.len() > 1 {
                        painter.add(egui::Shape::line(pts.clone(), egui::Stroke::new(stroke_w, mark.color)));
                        painter.circle_filled(pts[0], stroke_w * 0.5, mark.color);
                        if let Some(&last) = pts.last() {
                            painter.circle_filled(last, stroke_w * 0.5, mark.color);
                        }
                    }
                };
                for mark in &saved_marks {
                    draw_mark(mark);
                }
                if let Some(mark) = &drawing_now {
                    draw_mark(mark);
                }
                // Compact top-center highlight toolbar.
                let bar_w = 248.0;
                let bar =
                    Rect::from_min_size(pos2(rect.center().x - bar_w * 0.5, rect.top() + 14.0), vec2(bar_w, 30.0));
                toolbar_rect = Some(bar);
                theme::float_in(ui.painter(), bar, 8.0, theme::popup(), theme::popup_line());
                for (i, color) in MARK_COLORS.iter().enumerate() {
                    let dot = square(bar.left() + 10.0 + i as f32 * 24.0, bar.top() + 5.0, 20.0);
                    let r = ui
                        .interact(dot, ui.scope_id().with(("mark color", i)), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().circle_filled(dot.center(), 6.5, *color);
                    if *color == active_color {
                        ui.painter().circle_stroke(dot.center(), 8.5, egui::Stroke::new(1.5, Color32::WHITE));
                    }
                    if r.clicked() {
                        pick_color = Some(i);
                    }
                }
                let sep_x = bar.left() + 110.0;
                let sep = Rect::from_min_size(pos2(sep_x, bar.top() + 7.0), vec2(1.0, 16.0));
                theme::fill(ui.painter(), sep, 0.0, theme::border());
                let undo_rect = Rect::from_min_size(pos2(sep_x + 8.0, bar.top() + 3.0), vec2(58.0, 24.0));
                let clear_rect = Rect::from_min_size(pos2(undo_rect.right() + 6.0, bar.top() + 3.0), vec2(58.0, 24.0));
                let pill = |ui: &Ui, r: Rect, label: &str, enabled: bool| -> bool {
                    let resp = ui.interact(r, ui.scope_id().with(("mark btn", label)), Sense::click());
                    let bg =
                        if enabled && resp.hovered() { theme::popup_control_hover() } else { theme::popup_control() };
                    theme::fill(ui.painter(), r, 6.0, if enabled { bg } else { tint(theme::popup_control(), 0.45) });
                    let fg = if enabled { theme::text() } else { tint(theme::muted(), 0.5) };
                    let g = xs(fg).weight(500.0).lay(ui.painter(), label, r.width());
                    ui.painter().galley(r.center() - g.size() * 0.5, g, fg);
                    if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() } else { false }
                };
                if pill(ui, undo_rect, "Undo", has_marks)
                    || (has_marks && ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)))
                {
                    undo = true;
                }
                if pill(ui, clear_rect, "Clear", has_marks) {
                    clear = true;
                }
                if !has_marks && drawing_now.is_none() {
                    let hint = xs(theme::text()).lay(ui.painter(), "Drag on photo to circle or highlight", 240.0);
                    let pill_size = hint.size() + vec2(16.0, 8.0);
                    let pill_top = (place.bottom() + 8.0).min(rect.bottom() - pill_size.y - 4.0);
                    let pill = Rect::from_min_size(pos2(place.center().x - pill_size.x * 0.5, pill_top), pill_size);
                    theme::fill(ui.painter(), pill, 8.0, tint(Color32::BLACK, 0.65));
                    ui.painter().galley(pill.min + vec2(8.0, 4.0), hint, theme::text());
                }
            }
            egui::Popup::context_menu(&response).frame(crate::title_menu::frame()).show(|ui| {
                ui.set_width(150.0);
                if crate::title_menu::line(ui, icons::COPY, "Copy photo", "", false) {
                    copy = true;
                }
            });
            if let Some(i) = index {
                let label = format!("{} / {}", i + 1, gallery.len());
                let words = xs(tint(Color32::WHITE, 0.6)).weight(500.0).lay(ui.painter(), &label, 90.0);
                let at = pos2(rect.center().x - words.size().x / 2.0, frame.bottom() + 14.0);
                ui.painter().galley(at, words, theme::muted());
                for (target, x, icon, key, hint) in [
                    (
                        i.checked_sub(1),
                        rect.left() + room.x / 2.0,
                        icons::ARROW_LEFT,
                        egui::Key::ArrowLeft,
                        "Previous photo",
                    ),
                    (
                        (i + 1 < gallery.len()).then_some(i + 1),
                        rect.right() - room.x / 2.0,
                        icons::ARROW_RIGHT,
                        egui::Key::ArrowRight,
                        "Next photo",
                    ),
                ] {
                    let Some(target) = target else { continue };
                    let button = square(x - 18.0, frame.center().y - 18.0, 36.0);
                    theme::fill(ui.painter(), button, 10.0, tint(theme::control_rest(), 0.94));
                    theme::outline(ui.painter(), button, 10.0, tint(theme::text(), 0.14));
                    if icon_button(ui, button, hint, icon, 20.0, theme::text()).clicked()
                        || ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key))
                    {
                        next = Some(target);
                    }
                }
            }

            // The name stands below the picture, away from the buttons of the window.
            let look = xs(tint(Color32::WHITE, 0.6)).weight(500.0);
            if index.is_none() && !own {
                let words = look.lay(ui.painter(), &name, frame.width());
                let below = place.map_or(frame.bottom(), |place| place.bottom());
                ui.painter().galley(pos2(rect.center().x - words.size().x / 2.0, below + 12.0), words, look.color);
            }
            let close = square(rect.right() - 52.0, rect.top() + 14.0, 34.0);
            theme::fill(ui.painter(), close, 17.0, tint(Color32::WHITE, 0.12));
            crate::glass::edge(ui.painter(), close, 17.0);
            let outside_click = response.clicked()
                && (!own
                    || response.interact_pointer_pos().is_none_or(|at| {
                        place.is_none_or(|p| !p.contains(at)) && toolbar_rect.is_none_or(|b| !b.contains(at))
                    }));
            icon_button(ui, close, "Close picture", icons::X, 16.0, Color32::WHITE).clicked() || outside_click
        });
        if let Some(i) = pick_color {
            self.attachments.mark_color = i;
        }
        if let Some(pt) = started_mark {
            if !self.attachments.originals.contains_key(&key)
                && let Some(img) = self.attachments.previews.image(&key)
            {
                self.attachments.originals.insert(key.clone(), Arc::new(img.clone()));
            }
            self.attachments.drawing = Some(StrokeMark { color: active_color, points: vec![pt] });
        }
        if let Some(pt) = added_point
            && let Some(mark) = self.attachments.drawing.as_mut()
            && mark.points.last().is_none_or(|last| last.distance(pt) >= 0.002)
        {
            mark.points.push(pt);
        }
        if finished_mark && let Some(mark) = self.attachments.drawing.take() {
            self.attachments.marks.entry(key.clone()).or_default().push(mark);
            self.attachments.dirty = true;
        }
        if undo && let Some(list) = self.attachments.marks.get_mut(&key) {
            list.pop();
            self.attachments.dirty = true;
            // Re-render immediately so the user sees the undone stroke disappear.
            self.bake_marks(ui.ctx(), &key);
            self.attachments.dirty = false;
        }
        if clear {
            self.attachments.marks.remove(&key);
            self.attachments.drawing = None;
            self.bake_marks(ui.ctx(), &key);
            self.attachments.dirty = false;
        }
        if copy {
            if own && self.attachments.dirty {
                self.bake_marks(ui.ctx(), &key);
                self.attachments.dirty = false;
            }
            self.copy_picture(ui.ctx(), &key, own);
        }
        if let Some(target) = next {
            if own && self.attachments.dirty {
                self.bake_marks(ui.ctx(), &key);
                self.attachments.dirty = false;
            }
            self.attachments.drawing = None;
            let (key, resource) = gallery[target].clone();
            if !own {
                self.load_picture(key.clone(), resource);
            }
            self.enlarged = Some((key, own));
            ui.ctx().request_repaint();
        } else if shown.inner || shown.should_close() {
            if own && self.attachments.dirty {
                self.bake_marks(ui.ctx(), &key);
                self.attachments.dirty = false;
            }
            self.attachments.drawing = None;
            self.timeline.gallery.clear();
            self.enlarged = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_picture_is_there_after_a_restart() {
        let folder = std::env::temp_dir().join(new_id());
        let (mut app, _wire) = crate::app::fake::window();
        app.stored.folder.clone_from(&folder);
        app.attach_picture(&egui::ColorImage::filled([2, 2], Color32::RED));
        app.note_unsent();
        let kept = app.stored.files["a"][0].clone();
        assert!(kept.own && kept.path.is_file());

        let (mut next, _wire) = crate::app::fake::window();
        (next.brought, next.stored.files) = (false, app.stored.files.clone());
        // Before the first connection nothing is forgotten.
        next.note_unsent();
        assert_eq!(next.stored.files.len(), 1);
        next.bring_unsent();
        assert!(next.has_files());
        let files = next.attachments.take("a");
        next.forget_files(&files);
        // Windows deletes a file when its last reader is done, which here is the one for the preview.
        let gone = (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            !kept.path.exists()
        });
        assert!(gone);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_forgotten_copies_of_this_program_are_deleted() {
        let folder = std::env::temp_dir().join(new_id());
        let mine = folder.join(FOLDER);
        std::fs::create_dir_all(&mine).unwrap();
        let old = |path: PathBuf| {
            let file = std::fs::File::create(&path).unwrap();
            file.set_modified(std::time::SystemTime::now() - 2 * FORGOTTEN).unwrap();
            path
        };
        let copy = || format!("{}.png", new_id());
        let (forgotten, named, other) = (old(mine.join(copy())), old(mine.join(copy())), old(mine.join("Letter.docx")));
        delete_forgotten(&folder, std::slice::from_ref(&named));
        assert!(!forgotten.exists() && named.exists() && other.exists());
        // The folder leads somewhere else.
        #[cfg(unix)]
        {
            let elsewhere = folder.join("elsewhere");
            std::fs::rename(&mine, &elsewhere).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &mine).unwrap();
            delete_forgotten(&folder, &[]);
            assert!(elsewhere.join(named.file_name().unwrap()).exists());
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_that_did_not_come_back_is_asked_for_once_and_can_be_tried_again() {
        let (mut app, mut wire) = crate::app::fake::window();
        let file = json!({ "id": "f", "name": "a.png" });
        app.rewound("a", "words", vec![file.clone()], Vec::new());
        // Each side chat that closes asks for all files again.
        app.fetch_restoring();
        let (id, _) = wire.asked("assets.createUrl");
        assert!(wire.open.iter().all(|(_, tag, _)| *tag != "assets.createUrl"));
        app.finish(id, Err("Busy.".into()));
        assert_eq!(app.stored.restoring["a"], std::slice::from_ref(&file));
        app.send(false);
        assert_eq!(app.stored.draft("a"), "words");
        app.fetch_restoring();
        assert!(wire.open.iter().all(|(_, tag, _)| *tag != "assets.createUrl"));
        app.fetch_again("a", &file);
        let (id, _) = wire.asked("assets.createUrl");
        app.finish(id, Err("Busy.".into()));
        app.leave_out("a", &file);
        app.send(false);
        assert_eq!(wire.command().1["text"], "words");
    }

    #[test]
    fn a_file_that_comes_back_goes_into_the_open_side_chat() {
        let (mut app, _wire) = crate::app::fake::window();
        let (mut side, _side) = crate::app::fake::window();
        let file = json!({ "id": "f", "name": "a.txt" });
        side.stored.restoring.insert("b".into(), vec![file.clone()]);
        app.sides.insert("b".into(), Box::new(side));
        app.came_back("b", &file, Ok(b"text".to_vec()));
        app.came_back("b", &file, Ok(b"text".to_vec()));
        assert_eq!((app.sides["b"].attachments.all["b"].len(), app.attachments.any("b")), (1, false));
        assert!(app.sides["b"].stored.restoring.is_empty());
    }

    #[test]
    fn a_message_under_way_is_there_after_a_crash() {
        let folder = std::env::temp_dir().join(new_id());
        let (mut app, mut wire) = crate::app::fake::window();
        app.stored.folder.clone_from(&folder);
        app.attach_picture(&egui::ColorImage::filled([2, 2], Color32::RED));
        app.attachments.all.get_mut("a").unwrap()[0].state = State::Ready("f".into());
        app.stored.set_draft("a", "words".into());
        app.send(false);
        app.note_unsent();
        let written = serde_json::to_string(&app.stored).unwrap();

        let (mut next, _wire) = crate::app::fake::window();
        (next.brought, next.stored) = (false, serde_json::from_str(&written).unwrap());
        next.bring_unsent();
        assert_eq!(next.stored.draft("a"), "words");
        assert_eq!(next.attachments.all["a"][0].name, "image.png");
        next.note_unsent();
        assert!(next.stored.under_way.is_empty());

        let (id, _) = wire.command();
        app.finish(id, Ok(Value::Null));
        app.note_unsent();
        assert!(app.stored.under_way.is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn large_and_unknown_pictures_go_as_files() {
        assert_eq!(picture_kind("Photo.JPG"), Some("image/jpeg"));
        assert_eq!((picture_kind("a.svg"), file_kind("a.svg")), (None, "application/octet-stream"));
        assert_eq!(
            (size_name(1), size_name(5000), size_name(3 << 20)),
            ("1 KB".into(), "5 KB".into(), "3.0 MB".into())
        );
    }

    #[test]
    fn a_wide_picture_is_cut_at_its_sides() {
        let part = cover(vec2(200.0, 100.0), vec2(64.0, 64.0));
        assert_eq!((part.width(), part.height()), (0.5, 1.0));
    }

    #[test]
    fn highlighting_an_attached_photo_bakes_strokes_and_persists_after_close() {
        let (mut app, mut wire) = crate::app::fake::window();
        let ctx = app.ctx.clone();
        let base = egui::ColorImage::filled([64, 64], Color32::BLACK);
        app.attach_picture(&base);
        let _ = wire.asked("attachments.createUploadUrl");
        let key = app.attachments.all["a"][0].key.clone();
        app.attachments.previews.replace(&ctx, &key, base.clone());
        let mark = StrokeMark { color: MARK_COLORS[0], points: vec![pos2(0.25, 0.5), pos2(0.75, 0.5)] };
        app.attachments.marks.insert(key.clone(), vec![mark]);
        app.bake_marks(&ctx, &key);
        let baked = app.attachments.previews.image(&key).expect("baked preview");
        // Center pixel on the stroke is now red; corner pixel stays black.
        assert_eq!(baked[(32, 32)], MARK_COLORS[0]);
        assert_eq!(baked[(0, 0)], Color32::BLACK);
        // Re-uploaded the annotated PNG to the server.
        let _ = wire.asked("attachments.createUploadUrl");
        // Clearing strokes restores the unmodified original pixels.
        app.attachments.marks.remove(&key);
        app.bake_marks(&ctx, &key);
        let restored = app.attachments.previews.image(&key).expect("restored preview");
        assert_eq!(restored[(32, 32)], Color32::BLACK);
    }
}
