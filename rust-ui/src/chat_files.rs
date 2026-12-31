//! Files that a reply names, as cards below its words: a video with its first picture, a document with its first page.
//! A click opens them beside the chat. Files that the person sent open in the same way.

use crate::app::App;
use crate::files_page::kind_of;
use crate::motion;
use crate::pictures::{self, Picture};
use crate::reader::Hint;
use crate::theme::{self, Type, icons, sm, tint};
use crate::viewers::is_picture;
use eframe::egui::{self, ColorImage, Pos2, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const MOST: usize = 8;
const GAP: f32 = 8.0;
/// The line of a card with the name of its file.
const LINE: f32 = 40.0;
const POSTER: f32 = 144.0;

/// A file that a message has. Its place is not one of the project, so the address says which it is.
pub fn attached(path: &str) -> Option<(&str, &str)> {
    path.strip_prefix("/attached:/")?.split_once('/')
}

pub fn place_of_attached(file: &Value) -> Option<String> {
    let name = file["name"].as_str().unwrap_or("file").replace(['/', '\\'], "_");
    Some(format!("/attached:/{}/{name}", file["id"].as_str()?))
}

/// What the server is asked for to read a file of a message.
pub fn resource_of_attached(id: &str, name: &str) -> Value {
    let mut resource = json!({ "_tag": "attachment", "attachmentId": id, "fileName": name, "disposition": "inline" });
    // The server takes only the type of a video from here.
    let end = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    if kind_of(name).is_some_and(|(kind, _)| kind == "video") {
        resource["mimeType"] = if end == "mov" { "video/quicktime".into() } else { format!("video/{end}").into() };
    }
    resource
}

pub fn is_video(file: &Value) -> bool {
    let name = file["name"].as_str().unwrap_or_default();
    kind_of(name).is_some_and(|(kind, _)| kind == "video")
}

fn plays(path: &str) -> bool {
    matches!(kind_of(path), Some(("video" | "audio", _)))
}

/// Whether a reply gets a card for this file. Code is read in the words around it.
fn gets_card(path: &str) -> bool {
    kind_of(path).is_some_and(|(kind, _)| kind != "json") || is_picture(path) || is_pdf(path)
}

fn is_pdf(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".pdf")
}

fn has_poster(path: &str) -> bool {
    let kind = kind_of(path).map(|(kind, _)| kind);
    is_picture(path)
        || (cfg!(target_os = "macos")
            && !(cfg!(test) && std::env::var_os("SHOTS").is_none())
            && (is_pdf(path)
                || matches!(kind, Some("video" | "word" | "sheet" | "slides" | "image" | "page" | "table"))))
}

/// The first picture of a file, as the Finder shows it. One at a time, because each needs a program of the system.
fn poster(file: &Path) -> Result<ColorImage, String> {
    static ONE: Mutex<()> = Mutex::new(());
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let none = || "There is no picture of this file.".to_owned();
    if is_picture(&file.to_string_lossy()) {
        return pictures::decode(&std::fs::read(file).map_err(|_| none())?);
    }
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let name = format!("slop-factory-poster-{}-{}", std::process::id(), NUMBER.fetch_add(1, Ordering::Relaxed));
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).map_err(|_| none())?;
    let made = (|| {
        let mut maker = Command::new("/usr/bin/qlmanage")
            .args(["-t", "-s", "640", "-o"])
            .arg(&folder)
            .arg(file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let until = Instant::now() + Duration::from_secs(10);
        while maker.try_wait().ok()?.is_none() {
            if Instant::now() > until {
                let _ = maker.kill();
                let _ = maker.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let picture = std::fs::read_dir(&folder).ok()?.flatten().next()?.path();
        std::fs::read(picture).ok()
    })();
    let _ = std::fs::remove_dir_all(&folder);
    pictures::decode(&made.ok_or_else(none)?)
}

/// The first picture of a video that a message has.
fn poster_of(address: &str, name: &str) -> Result<ColorImage, String> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let bytes = pictures::fetch(address)?;
    let end = name.rsplit('.').next().unwrap_or("mp4");
    let name = format!("slop-factory-video-{}-{}.{end}", std::process::id(), NUMBER.fetch_add(1, Ordering::Relaxed));
    let file = std::env::temp_dir().join(name);
    std::fs::write(&file, bytes).map_err(|_| "The video could not be read.")?;
    let made = poster(&file);
    let _ = std::fs::remove_file(file);
    made
}

pub fn poster_key(reply: &str, path: &str) -> String {
    format!("attachment:card/{reply}/{path}")
}

fn play_sign(ui: &Ui, at: Pos2) {
    ui.painter().circle_filled(at, 20.0, egui::Color32::from_black_alpha(130));
    icons::PLAY.draw(ui.painter(), at + vec2(1.0, 0.0), 18.0, egui::Color32::WHITE);
}

impl App {
    /// The files that a finished reply names and that are here.
    fn files_named(&mut self, item: usize) -> Vec<String> {
        let entry = &self.conversation.items[item];
        if entry.kind != "assistant_message" || entry.streaming || self.timeline.writes_out(&entry.id) {
            return Vec::new();
        }
        if let Some((_, files)) = self.timeline.named.get(&entry.id).filter(|(known, _)| *known == entry.version) {
            return files.clone();
        }
        let (folder, home) = (self.view_folder(), &self.config.home);
        let mut files: Vec<String> = Vec::new();
        for link in crate::markdown::files_in(&entry.text) {
            let Some((named, _)) = crate::links::file_of(&link) else { continue };
            let named = match named.strip_prefix("~/") {
                Some(rest) => format!("{}/{rest}", home.replace('\\', "/")),
                None => named,
            };
            let path = crate::links::inside(&folder, home, &named).unwrap_or(named);
            let place: PathBuf = Path::new(&folder).join(&path);
            if gets_card(&path) && !path.starts_with("//") && !files.contains(&path) && place.is_file() {
                files.push(path);
            }
            if files.len() == MOST {
                break;
            }
        }
        let (id, version) = (entry.id.clone(), entry.version);
        self.timeline.named.insert(id, (version, files.clone()));
        files
    }

    /// Where the cards of a reply go below its words, and how high all of them are.
    fn cards(&mut self, item: usize, width: f32) -> (Vec<(String, Rect, bool)>, f32) {
        let files = self.files_named(item);
        if files.is_empty() {
            return (Vec::new(), 0.0);
        }
        let id = self.conversation.items[item].id.clone();
        let folder = self.view_folder();
        let mut cards = Vec::new();
        let across = if width >= 380.0 && files.len() > 1 { 2 } else { 1 };
        let wide = ((width - GAP * (across - 1) as f32) / across as f32).min(280.0);
        let mut top = GAP;
        for row in files.chunks(across) {
            let mut high: f32 = 0.0;
            for (column, path) in row.iter().enumerate() {
                let key = poster_key(&id, path);
                if has_poster(path) && self.pictures.get(&key).is_none() {
                    let file = Path::new(&folder).join(path);
                    self.pictures.expect(&key);
                    self.pictures.load_with(&self.ctx, key.clone(), move || poster(&file));
                }
                let shows = has_poster(path) && !matches!(self.pictures.get(&key), Some(Picture::Broken(_)));
                let size = vec2(wide, if shows { POSTER + LINE } else { LINE });
                high = high.max(size.y);
                let place = Rect::from_min_size(pos2(column as f32 * (wide + GAP), top), size);
                cards.push((path.clone(), place, shows));
            }
            top += high + GAP;
        }
        (cards, top)
    }

    pub fn cards_height(&mut self, item: usize, width: f32) -> f32 {
        self.cards(item, width).1
    }

    pub fn show_cards(&mut self, ui: &mut Ui, item: usize, corner: Pos2, width: f32) {
        let id = self.conversation.items[item].id.clone();
        for (path, place, shows) in self.cards(item, width).0 {
            let key = shows.then(|| poster_key(&id, &path));
            let spot = ui.scope_id().with(("card", &id, &path));
            if self.file_card(ui, place.translate(corner.to_vec2()), spot, &path, key).clicked() {
                self.files_page.plays = plays(&path);
                self.open_file_at(path, None);
            }
        }
    }

    /// A file with its name, under its first picture when it has one.
    fn file_card(&self, ui: &Ui, place: Rect, id: egui::Id, path: &str, key: Option<String>) -> egui::Response {
        let response = ui.interact(place, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        theme::fill(ui.painter(), place, 12.0, motion::near(ui, &response, theme::code_in_box(), theme::hover()));
        let kind = kind_of(path).map(|(kind, _)| kind);
        if let Some(key) = key {
            let area = place.with_max_y(place.bottom() - LINE).shrink(4.0);
            match self.pictures.get(&key) {
                // The top of a page says more than its middle.
                Some(Picture::Ready(texture)) if !matches!(kind, Some("video" | "image")) && !is_picture(path) => {
                    let part = crate::attach::cover(texture.resolution_vec2(), area.size());
                    let part = part.translate(vec2(0.0, -part.top()));
                    let shape = egui::epaint::RectShape::filled(area, 9.0, egui::Color32::WHITE);
                    ui.painter().add(shape.with_texture(texture.id(), part));
                }
                picture => crate::attach::thumbnail(ui, area, 9.0, picture),
            }
            if kind == Some("video") {
                play_sign(ui, area.center());
            }
        }
        crate::glass::edge(ui.painter(), place, 12.0);
        let name = path.rsplit('/').next().unwrap_or(path);
        self.name_line(ui, place.with_min_y(place.bottom() - LINE), name, plays(path));
        crate::keyboard::named(ui, &response, name);
        response
    }

    fn name_line(&self, ui: &Ui, line: Rect, name: &str, plays: bool) {
        let painter = ui.painter();
        crate::file_icons::draw(painter, line.min + vec2(12.0, 12.0), 16.0, name);
        let look: Type = sm(theme::text());
        look.within(painter, line.min + vec2(36.0, 10.0), name, line.width() - if plays { 68.0 } else { 48.0 });
        if plays {
            icons::PLAY.draw(painter, pos2(line.right() - 20.0, line.center().y), 14.0, theme::muted());
        }
    }

    /// The first picture of a file in a message, or none when there is no way to get one.
    pub fn attached_poster(&mut self, file: &Value) -> Option<String> {
        let name = file["name"].as_str()?;
        // What is not known here is text for the most part, which the system can draw.
        if !has_poster("a.mp4") || !(has_poster(name) || kind_of(name).is_none()) {
            return None;
        }
        let key = crate::timeline::picture_key(file);
        let small = file["sizeBytes"].as_u64().is_none_or(|size| size < 60 << 20);
        if self.pictures.get(&key).is_none() && self.open.is_some() && small {
            let resource = resource_of_attached(file["id"].as_str()?, file["name"].as_str()?);
            self.pictures.expect(&key);
            let topic = crate::app::Topic::Poster { key: key.clone(), name: file["name"].as_str()?.to_owned() };
            self.ask("assets.createUrl", json!({ "resource": resource }), topic);
        }
        (small && !matches!(self.pictures.get(&key), Some(Picture::Broken(_)))).then_some(key)
    }

    pub fn hear_poster(&mut self, key: String, name: String, outcome: Result<Value, String>) {
        let Some(relative) = outcome.ok().and_then(|answer| answer["relativeUrl"].as_str().map(str::to_owned)) else {
            return self.pictures.fail(&key, "The video is unavailable.".into());
        };
        let address = format!("{}{relative}", self.address);
        self.pictures.load_with(&self.ctx, key, move || poster_of(&address, &name));
    }

    /// Opens a file of a message beside the chat.
    pub fn open_attached(&mut self, file: &Value) {
        if let Some(path) = place_of_attached(file) {
            self.files_page.plays = plays(&path);
            self.open_file_at(path, None);
        }
    }

    /// The size of a card with a picture, for a message with this much room.
    pub fn card_size(room: f32) -> egui::Vec2 {
        vec2(room.min(280.0), POSTER + LINE)
    }

    /// A file of a message, under its first picture.
    pub fn show_attached(&mut self, ui: &Ui, place: Rect, file: &Value, key: &str) {
        let Some(path) = place_of_attached(file) else { return };
        if self.file_card(ui, place, ui.scope_id().with(key), &path, Some(key.to_owned())).clicked() {
            self.open_attached(file);
        }
    }

    /// A video of a message: its first picture with a sign to play it.
    pub fn show_video(&mut self, ui: &mut Ui, place: Rect, file: &Value, key: &str) {
        crate::attach::thumbnail(ui, place, 16.0, self.pictures.get(key));
        theme::outline(ui.painter(), place, 16.0, tint(theme::text(), 0.08));
        play_sign(ui, place.center());
        let response = ui
            .interact(place, ui.scope_id().with(key), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .hint(file["name"].as_str().unwrap_or("Video"));
        if response.clicked() {
            self.open_attached(file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_of_a_message_has_a_place_of_its_own() {
        let path = place_of_attached(&json!({ "id": "a-1", "name": "my/film.mp4" })).unwrap();
        assert_eq!(attached(&path), Some(("a-1", "my_film.mp4")));
        assert!(crate::links::absolute(&path));
        assert_eq!(attached("/home/a.mp4"), None);
        assert_eq!(resource_of_attached("a", "b.MOV")["mimeType"], "video/quicktime");
        assert!(resource_of_attached("a", "b.pdf")["mimeType"].is_null());
    }

    #[test]
    fn a_reply_gets_cards_for_the_files_it_names() {
        let (mut app, _wire) = crate::app::fake::window();
        let folder = std::env::temp_dir().join(format!("slop-cards-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("film.mp4"), "x").unwrap();
        std::fs::write(folder.join("table.csv"), "a,b").unwrap();
        let place = folder.to_string_lossy().replace('\\', "/");
        let text = format!(
            "Made [the film]({place}/film.mp4) and `{place}/table.csv`, not [this]({place}/gone.mp4) or [that]({place}/a.rs)."
        );
        let item = json!({ "id": "r", "type": "assistant_message", "ordinal": 0, "status": "completed", "text": text });
        app.conversation.items = vec![serde_json::from_value(item).unwrap()];
        let files = app.files_named(0);
        assert_eq!(files.len(), 2, "{files:?}");
        assert!(app.cards_height(0, 600.0) > LINE);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
