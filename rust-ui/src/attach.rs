//! Files and pictures that go along with a message: chosen, dropped on the window or pasted.

use crate::app::{App, Topic, new_id};
use crate::bar::{icon_button, square};
use crate::pictures::{Picture, Pictures, decode};
use crate::theme::{self, MUTED, TEXT, icons, rgb, sm, tint, xs};
use eframe::egui::{self, Color32, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc;

/// The server takes no larger pictures. They go along as files, which the agent opens itself.
const MOST_PICTURE: u64 = 10 << 20;
const MOST_FILE: u64 = 2 << 30;
/// A file that comes back from an earlier message is held in memory.
const MOST_BACK: u64 = 256 << 20;
const TILE: f32 = 64.0;
const GAP: f32 = 8.0;
const LINE: f32 = 28.0;

#[derive(Clone)]
enum Source {
    Path(PathBuf),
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

/// What the threads beside the window tell it.
enum News {
    #[cfg_attr(not(windows), allow(dead_code))]
    Chosen(String, Vec<PathBuf>),
    /// The file with this key is on the server under this id, or not.
    Sent(String, String, Result<(), String>),
    /// A file of an earlier message with its name, for a draft.
    Back(String, String, Result<Vec<u8>, String>),
}

pub struct Attachments {
    /// By the draft they belong to.
    all: HashMap<String, Vec<Attached>>,
    /// Pictures of files that are not on the server yet.
    previews: Pictures,
    /// When Ctrl was held last.
    held: f64,
    send: mpsc::Sender<News>,
    receive: mpsc::Receiver<News>,
}

impl Default for Attachments {
    fn default() -> Self {
        let (send, receive) = mpsc::channel();
        Attachments { all: HashMap::new(), previews: Pictures::default(), held: 0.0, send, receive }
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

/// Tiles for pictures, then a line for each file. Gives the height of both.
fn room(files: &[Attached], width: f32) -> f32 {
    let pictures = files.iter().filter(|file| file.picture).count();
    let others = files.len() - pictures;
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

/// The part of a picture that fills a place of this shape.
pub fn cover(picture: egui::Vec2, place: egui::Vec2) -> Rect {
    let scale = (place.x / picture.x).max(place.y / picture.y);
    let shown = place / (picture * scale);
    Rect::from_center_size(pos2(0.5, 0.5), shown)
}

pub fn thumbnail(ui: &Ui, place: Rect, radius: f32, picture: Option<&Picture>) {
    theme::fill(ui.painter(), place, radius, rgb(0x0b090c));
    match picture {
        Some(Picture::Ready(texture)) => {
            let part = cover(texture.resolution_vec2(), place.size());
            let shape = egui::epaint::RectShape::filled(place, radius, Color32::WHITE).with_texture(texture.id(), part);
            ui.painter().add(shape);
        }
        Some(Picture::Broken(_)) => icons::CIRCLE_ALERT.draw(ui.painter(), place.center(), 16.0, theme::WARNING),
        _ => icons::IMAGE.draw(ui.painter(), place.center(), 16.0, MUTED),
    }
}

/// Files that were copied in Explorer. egui knows only text and pictures, and says nothing when
/// Ctrl+V finds neither, so this looks when V is let go. Ctrl is often let go just before it.
#[cfg(windows)]
fn copied_files(ui: &Ui, held: &mut f64) -> Vec<PathBuf> {
    let pasted = ui.input(|input| {
        let command = |event: &egui::Event| matches!(event, egui::Event::ModifiersChanged(held) if held.command_only());
        if input.modifiers.command_only() || input.events.iter().any(command) {
            *held = input.time;
        }
        let up = |event: &egui::Event| matches!(event, egui::Event::Key { key: egui::Key::V, pressed: false, .. });
        input.events.iter().any(up) && input.time - *held < 0.5
    });
    if !pasted {
        return Vec::new();
    }
    arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get().file_list()).unwrap_or_default()
}

#[cfg(not(windows))]
fn copied_files(_: &Ui, _: &mut f64) -> Vec<PathBuf> {
    Vec::new()
}

impl App {
    pub fn has_files(&self) -> bool {
        self.attachments.all.get(&self.draft_key()).is_some_and(|files| !files.is_empty())
    }

    pub fn choose_files(&mut self) {
        #[cfg(windows)]
        {
            let (send, key, ctx) = (self.attachments.send.clone(), self.draft_key(), self.ctx.clone());
            std::thread::spawn(move || {
                let paths = rfd::FileDialog::new().set_title("Attach files").pick_files();
                let _ = send.send(News::Chosen(key, paths.unwrap_or_default()));
                ctx.request_repaint();
            });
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
        self.attach(&draft, "image.png".into(), png.len() as u64, Source::Bytes(png));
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
        if file.picture {
            self.attachments.previews.expect(&file.key);
            let source = file.source.clone();
            self.attachments.previews.load_with(&self.ctx, file.key.clone(), move || {
                let bytes = match source {
                    Source::Bytes(bytes) => Ok(bytes),
                    Source::Path(path) => std::fs::read(path),
                };
                decode(&bytes.map_err(|_| "The picture could not be read.")?)
            });
        }
        self.upload(&file);
        self.attachments.all.entry(draft.to_owned()).or_default().push(file);
    }

    /// Fetches a file of an earlier message, to send it again with this draft.
    pub fn bring_back(&mut self, draft: &str, file: &Value) {
        let name = file["name"].as_str().unwrap_or("file").to_owned();
        let payload = json!({ "resource": { "_tag": "attachment", "attachmentId": file["id"] } });
        self.ask("assets.createUrl", payload, Topic::Restore(draft.to_owned(), name));
    }

    pub fn hear_restore(&mut self, draft: &str, name: String, outcome: Result<Value, String>) {
        let relative = outcome.ok().and_then(|answer| answer["relativeUrl"].as_str().map(str::to_owned));
        let Some(relative) = relative else { return self.say(format!("{name} is not there any more.")) };
        let (address, draft) = (format!("{}{relative}", self.address), draft.to_owned());
        let (send, ctx) = (self.attachments.send.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let answer = ureq::get(&address).call();
            let bytes = answer.and_then(|mut answer| answer.body_mut().with_config().limit(MOST_BACK).read_to_vec());
            let _ = send.send(News::Back(draft, name, bytes.map_err(|error| error.to_string())));
            ctx.request_repaint();
        });
    }

    fn upload(&mut self, file: &Attached) {
        let payload = json!({
            "type": if file.picture { "image" } else { "file" },
            "name": file.name, "mimeType": file.mime, "sizeBytes": file.size,
        });
        self.ask("attachments.createUploadUrl", payload, Topic::Upload(file.key.clone()));
    }

    fn attached(&mut self, key: &str) -> Option<&mut Attached> {
        self.attachments.all.values_mut().flatten().find(|file| file.key == key)
    }

    /// The server said where the file goes.
    pub fn hear_upload(&mut self, key: &str, outcome: Result<Value, String>) {
        let (address, cookie) = (self.address.clone(), self.stored.sessions.get(&self.address).cloned());
        let (send, ctx) = (self.attachments.send.clone(), self.ctx.clone());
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
                Source::Path(path) => match std::fs::File::open(path) {
                    Ok(file) => request
                        .send(ureq::SendBody::from_owned_reader(file.take(size)))
                        .map_err(|error| error.to_string()),
                    Err(error) => Err(error.to_string()),
                },
            };
            let _ = send.send(News::Sent(key, id, sent.map(|_| ())));
            ctx.request_repaint();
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
                News::Back(draft, name, Ok(bytes)) => {
                    self.attach(&draft, name, bytes.len() as u64, Source::Bytes(bytes));
                }
                News::Back(_, name, Err(problem)) => self.say(format!("{name} did not come back. {problem}")),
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
        // With a side chat open, files go to the message box that has the keyboard.
        let mine = match self.is_side {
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
        let pasted: Vec<_> = ui.input(|input| {
            let pictures = input.events.iter().filter_map(|event| match event {
                egui::Event::PasteImage(image) => Some(image.clone()),
                _ => None,
            });
            pictures.collect()
        });
        for image in pasted {
            self.attach_picture(&image);
        }
        for path in copied_files(ui, &mut self.attachments.held) {
            self.attach_path(&draft, path);
        }
        if ui.input(|input| !input.raw.hovered_files.is_empty()) {
            let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drop"));
            let painter = ui.ctx().layer_painter(layer);
            let all = ui.ctx().content_rect();
            painter.rect_filled(all, 0.0, tint(rgb(0x09090d), 0.7));
            let words = sm(TEXT).size(18.0, 26.0).weight(600.0).lay(&painter, "Drop files to attach them", 400.0);
            painter.galley(all.center() - words.size() / 2.0, words, TEXT);
        }
    }

    pub fn files_room(&self, width: f32) -> f32 {
        self.attachments.all.get(&self.draft_key()).map_or(0.0, |files| room(files, width))
    }

    /// The files of the open draft, above its text.
    pub fn attached_files(&mut self, ui: &mut Ui, at: egui::Pos2, width: f32) {
        let draft = self.draft_key();
        let Some(files) = self.attachments.all.get(&draft) else { return };
        let painter = ui.painter().clone();
        let (mut x, mut y) = (at.x, at.y);
        let mut gone = None;
        let mut again = None;
        let mut shown = None;
        for file in files.iter().filter(|file| file.picture) {
            if x > at.x && x + TILE > at.x + width {
                (x, y) = (at.x, y + TILE + GAP);
            }
            let tile = square(x, y, TILE);
            thumbnail(ui, tile, 8.0, self.attachments.previews.get(&file.key));
            theme::outline(&painter, tile, 8.0, tint(theme::BORDER, 0.8));
            let response = ui.interact(tile, ui.scope_id().with(("file", &file.key)), Sense::click());
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                shown = Some(file.key.clone());
            }
            match &file.state {
                State::Sending => {
                    theme::fill(&painter, tile, 8.0, tint(Color32::BLACK, 0.45));
                    let words = xs(TEXT).lay(&painter, "Sending", TILE);
                    painter.galley(tile.center() - words.size() / 2.0, words, TEXT);
                }
                State::Broken(why) => {
                    theme::fill(&painter, tile, 8.0, tint(Color32::BLACK, 0.6));
                    let retry = square(x + 20.0, y + 20.0, 24.0);
                    let retry = icon_button(ui, retry, "Send again", icons::REFRESH_CW, 14.0, theme::WARNING);
                    if retry.on_hover_text(why).clicked() {
                        again = Some(file.key.clone());
                    }
                }
                State::Ready(_) => {}
            }
            let cross = square(x + TILE - 24.0, y + 4.0, 20.0);
            theme::fill(&painter, cross, 6.0, tint(Color32::BLACK, 0.65));
            if icon_button(ui, cross, &format!("Remove {}", file.key), icons::X, 12.0, TEXT).clicked() {
                gone = Some(file.key.clone());
            }
            x += TILE + GAP;
        }
        if files.iter().any(|file| file.picture) {
            y += TILE + 12.0;
        }
        for file in files.iter().filter(|file| !file.picture) {
            crate::file_icons::draw(&painter, pos2(at.x, y + 6.0), 16.0, &file.name);
            let (about, color) = match &file.state {
                State::Sending => ("Sending…".to_owned(), MUTED),
                State::Ready(_) => (size_name(file.size), MUTED),
                State::Broken(why) => (format!("Not sent: {why}"), theme::ERROR_TEXT),
            };
            let about = xs(color).lay(&painter, &about, width / 2.0);
            let left = at.x + width - 28.0 - about.size().x;
            sm(TEXT).within(&painter, pos2(at.x + 24.0, y + 4.0), &file.name, left - at.x - 36.0);
            painter.galley(pos2(left, y + 6.0), about, color);
            let cross = square(at.x + width - 22.0, y + 3.0, 22.0);
            if icon_button(ui, cross, &format!("Remove {}", file.key), icons::X, 12.0, MUTED).clicked() {
                gone = Some(file.key.clone());
            }
            y += LINE + 4.0;
        }
        if let Some(key) = shown {
            self.enlarged = Some((key, true));
        }
        if let Some(key) = again
            && let Some(mut files) = self.attachments.all.remove(&draft)
        {
            for file in files.iter_mut().filter(|file| file.key == key) {
                file.state = State::Sending;
                self.upload(file);
            }
            self.attachments.all.insert(draft.clone(), files);
        }
        if let Some(key) = gone {
            let files = self.attachments.all.get_mut(&draft).into_iter();
            for files in files {
                if let Some(place) = files.iter().position(|file| file.key == key) {
                    let file = files.remove(place);
                    self.attachments.previews.forget(&file.key);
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
        let files = self.attachments.all.get(&self.draft_key()).into_iter().flatten();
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

    /// The files went along with a message. They come back if it does not arrive.
    pub fn take_attached(&mut self) -> Vec<Attached> {
        self.attachments.all.remove(&self.draft_key()).unwrap_or_default()
    }

    pub fn put_back(&mut self, draft: &str, mut files: Vec<Attached>) {
        // The server may have taken over what it got, so the files are sent again.
        for file in &mut files {
            file.state = State::Sending;
            self.upload(file);
        }
        self.attachments.all.entry(draft.to_owned()).or_default().splice(0..0, files);
    }

    pub fn forget_files(&mut self, files: &[Attached]) {
        for file in files {
            self.attachments.previews.forget(&file.key);
        }
    }

    /// One picture over the whole window.
    pub fn enlarged_picture(&mut self, ui: &mut Ui) {
        let Some((key, own)) = self.enlarged.clone() else { return };
        let picture = if own { self.attachments.previews.get(&key) } else { self.pictures.get(&key) };
        let area = ui.ctx().content_rect();
        let modal = egui::Modal::new(egui::Id::unique("enlarged")).frame(egui::Frame::NONE);
        let shown = modal.backdrop_color(tint(Color32::BLACK, 0.82)).show(ui.ctx(), |ui| {
            let (rect, response) = ui.allocate_exact_size(area.size() - vec2(48.0, 48.0), Sense::click());
            crate::viewers::draw_picture(ui, rect, picture);
            let close = square(rect.right() - 32.0, rect.top(), 32.0);
            icon_button(ui, close, "Close picture", icons::X, 18.0, TEXT).clicked() || response.clicked()
        });
        if shown.inner || shown.should_close() {
            self.enlarged = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
