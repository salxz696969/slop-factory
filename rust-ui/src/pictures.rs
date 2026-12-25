//! Pictures from the server: loaded beside the window, made smaller if they are very large.

use eframe::egui::{self, ColorImage, TextureHandle, Vec2};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::mpsc;

/// Larger pictures are made smaller, because each one is held in the memory of the graphics card.
const MOST: u32 = 2048;
const MOST_BYTES: u64 = 32 << 20;

pub enum Picture {
    Loading,
    Ready(TextureHandle),
    Broken(String),
}

/// The key, which load it was, and the picture.
type Loaded = (String, u64, Result<ColorImage, String>);

pub struct Pictures {
    all: HashMap<String, Picture>,
    /// How large those were that gave their memory back, so that they get the same space again.
    sizes: HashMap<String, Vec2>,
    /// The last load of each. What an earlier one brings is old.
    latest: HashMap<String, u64>,
    loads: u64,
    /// Pictures that were to be drawn and are not here.
    pub missed: RefCell<BTreeSet<String>>,
    send: mpsc::Sender<Loaded>,
    receive: mpsc::Receiver<Loaded>,
}

impl Default for Pictures {
    fn default() -> Self {
        let (send, receive) = mpsc::channel();
        let (all, sizes, latest) = (HashMap::new(), HashMap::new(), HashMap::new());
        Pictures { all, sizes, latest, loads: 0, missed: RefCell::default(), send, receive }
    }
}

fn load(address: &str) -> Result<ColorImage, String> {
    decode(&fetch(address)?)
}

pub fn fetch(address: &str) -> Result<Vec<u8>, String> {
    let mut answer = crate::client::PLAIN.get(address).call().map_err(|_| "The picture could not be loaded.")?;
    let bytes = answer.body_mut().with_config().limit(MOST_BYTES).read_to_vec();
    Ok(bytes.map_err(|_| "The picture is too large to show.")?)
}

pub fn decode(bytes: &[u8]) -> Result<ColorImage, String> {
    let unknown = |_| "This kind of picture cannot be shown.".to_owned();
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes));
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(512 << 20);
    reader.limits(limits);
    let reader = reader.with_guessed_format().map_err(|_| "The picture could not be read.")?;
    let mut picture = reader.decode().map_err(unknown)?;
    if picture.width() > MOST || picture.height() > MOST {
        picture = picture.resize(MOST, MOST, image::imageops::FilterType::Triangle);
    }
    let picture = picture.into_rgba8();
    let size = [picture.width() as usize, picture.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, picture.as_raw()))
}

impl Pictures {
    pub fn get(&self, key: &str) -> Option<&Picture> {
        self.all.get(key)
    }

    /// The address is being asked for, so that it is asked for once.
    pub fn expect(&mut self, key: &str) {
        self.all.insert(key.to_owned(), Picture::Loading);
    }

    pub fn fail(&mut self, key: &str, why: String) {
        self.all.insert(key.to_owned(), Picture::Broken(why));
        self.latest.remove(key);
    }

    pub fn load(&mut self, ctx: &egui::Context, key: String, address: String) {
        self.load_with(ctx, key, move || load(&address));
    }

    /// Reads a picture in another way, on a thread of its own.
    pub fn load_with(
        &mut self,
        ctx: &egui::Context,
        key: String,
        read: impl FnOnce() -> Result<ColorImage, String> + Send + 'static,
    ) {
        let (send, wake) = (self.send.clone(), crate::windows::waker(ctx));
        self.loads += 1;
        let load = self.loads;
        self.latest.insert(key.clone(), load);
        std::thread::spawn(move || {
            let picture = crate::safe::tried(read).unwrap_or_else(|| Err("The picture is damaged.".into()));
            let _ = send.send((key, load, picture));
            wake();
        });
    }

    pub fn size(&self, key: &str) -> Option<Vec2> {
        self.sizes.get(key).copied()
    }

    pub fn count(&self) -> usize {
        self.all.len()
    }

    /// How many are on their way.
    pub fn loading(&self) -> usize {
        self.all.values().filter(|picture| matches!(picture, Picture::Loading)).count()
    }

    /// Gives the memory of the others back.
    pub fn keep(&mut self, wanted: impl Fn(&str) -> bool) {
        self.all.retain(|key, _| wanted(key));
        self.latest.retain(|key, _| wanted(key));
    }

    pub fn forget(&mut self, key: &str) {
        self.all.remove(key);
        self.latest.remove(key);
    }

    pub fn take_loaded(&mut self, ctx: &egui::Context) {
        for (key, load, outcome) in self.receive.try_iter() {
            // Nobody waits for it any more, or a newer one is on its way.
            if self.latest.get(&key) != Some(&load) {
                continue;
            }
            self.latest.remove(&key);
            let picture = match outcome {
                Ok(image) => {
                    let texture = ctx.load_texture(&key, image, egui::TextureOptions::LINEAR);
                    self.sizes.insert(key.clone(), texture.resolution_vec2());
                    Picture::Ready(texture)
                }
                Err(why) => Picture::Broken(why),
            };
            self.all.insert(key, picture);
        }
    }

    /// Gives the memory of all pictures back, when another thread is shown.
    pub fn clear(&mut self) {
        self.all.clear();
        self.sizes.clear();
        self.latest.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_load_does_not_replace_a_newer_one() {
        let (ctx, mut pictures) = (egui::Context::default(), Pictures::default());
        let (hold, held) = mpsc::channel::<()>();
        let size = |side: usize| Ok(ColorImage::filled([side, side], egui::Color32::RED));
        pictures.expect("a");
        pictures.load_with(&ctx, "a".into(), move || {
            let _ = held.recv();
            size(1)
        });
        pictures.load_with(&ctx, "a".into(), move || size(2));
        let side = |pictures: &Pictures| match pictures.get("a") {
            Some(Picture::Ready(texture)) => texture.resolution()[0],
            _ => 0,
        };
        let mut wait = |wanted: &dyn Fn(&Pictures) -> bool| {
            for _ in 0..500 {
                pictures.take_loaded(&ctx);
                if wanted(&pictures) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            side(&pictures)
        };
        assert_eq!(wait(&|pictures| side(pictures) > 0), 2);
        hold.send(()).unwrap();
        // The first one is ready now, and is not taken.
        assert_eq!(wait(&|pictures| side(pictures) == 1), 2);
    }

    #[test]
    fn large_pictures_are_made_smaller_and_broken_ones_say_so() {
        let mut bytes = Vec::new();
        let large = image::DynamicImage::new_rgb8(4096, 1024);
        large.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        assert_eq!(decode(&bytes).unwrap().resolution(), [2048, 512]);
        assert!(decode(b"<svg onload=alert(1)>").is_err());
    }
}
