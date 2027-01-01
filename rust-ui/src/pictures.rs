//! Pictures from the server: loaded beside the window, made smaller if they are very large.

use eframe::egui::{self, ColorImage, TextureHandle, Vec2};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, mpsc};

/// Larger pictures are made smaller, because each one is held in the memory of the graphics card.
const MOST: u32 = 2048;
/// Pictures whose key begins with this are only shown small, and are kept so.
pub const SMALL: &str = "attachment:small/";
const MOST_SMALL: u32 = 480;
const MOST_BYTES: u64 = 32 << 20;
/// How many conversation pictures stay loaded across thread switches.
pub const KEPT: usize = 40;

pub enum Picture {
    Loading,
    Ready(TextureHandle),
    Broken(String),
}

/// The key, which load it was, and the picture.
type Loaded = (String, u64, Result<ColorImage, String>);

pub struct Pictures {
    all: HashMap<String, Picture>,
    /// Decoded pixels kept alongside loaded textures so a photo can be copied to the clipboard.
    images: HashMap<String, Arc<ColorImage>>,
    /// How large those were that gave their memory back, so that they get the same space again.
    sizes: HashMap<String, Vec2>,
    /// The last load of each. What an earlier one brings is old.
    latest: HashMap<String, u64>,
    loads: u64,
    /// When each picture was last used, so older ones give their memory back first.
    tick: Cell<u64>,
    used: RefCell<HashMap<String, u64>>,
    /// Pictures that were to be drawn and are not here.
    pub missed: RefCell<BTreeSet<String>>,
    send: mpsc::Sender<Loaded>,
    receive: mpsc::Receiver<Loaded>,
}

impl Default for Pictures {
    fn default() -> Self {
        let (send, receive) = mpsc::channel();
        let (all, images, sizes, latest) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
        Pictures {
            all,
            images,
            sizes,
            latest,
            loads: 0,
            tick: Cell::new(0),
            used: RefCell::default(),
            missed: RefCell::default(),
            send,
            receive,
        }
    }
}

pub fn fetch(address: &str) -> Result<Vec<u8>, String> {
    let mut answer = crate::client::PLAIN.get(address).call().map_err(|_| "The picture could not be loaded.")?;
    let bytes = answer.body_mut().with_config().limit(MOST_BYTES).read_to_vec();
    Ok(bytes.map_err(|_| "The picture is too large to show.")?)
}

pub fn decode(bytes: &[u8]) -> Result<ColorImage, String> {
    decode_within(bytes, MOST)
}

fn decode_within(bytes: &[u8], most: u32) -> Result<ColorImage, String> {
    let unknown = |_| "This kind of picture cannot be shown.".to_owned();
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes));
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(512 << 20);
    reader.limits(limits);
    let reader = reader.with_guessed_format().map_err(|_| "The picture could not be read.")?;
    let mut picture = reader.decode().map_err(unknown)?;
    if picture.width() > most || picture.height() > most {
        picture = picture.resize(most, most, image::imageops::FilterType::Triangle);
    }
    let picture = picture.into_rgba8();
    let size = [picture.width() as usize, picture.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, picture.as_raw()))
}

impl Pictures {
    fn touch(&self, key: &str) {
        let next = self.tick.get() + 1;
        self.tick.set(next);
        let mut used = self.used.borrow_mut();
        if let Some(at) = used.get_mut(key) {
            *at = next;
        } else {
            used.insert(key.to_owned(), next);
        }
    }

    pub fn get(&self, key: &str) -> Option<&Picture> {
        let picture = self.all.get(key)?;
        self.touch(key);
        Some(picture)
    }

    /// Returns the decoded pixels of a loaded picture, if available.
    pub fn image(&self, key: &str) -> Option<&ColorImage> {
        self.images.get(key).map(Arc::as_ref)
    }

    /// Replaces a loaded picture in place with new pixels (for example after annotating an attached photo).
    pub fn replace(&mut self, ctx: &egui::Context, key: &str, image: ColorImage) {
        let size = Vec2::new(image.width() as f32, image.height() as f32);
        let shared = Arc::new(image);
        let texture = ctx.load_texture(key, Arc::clone(&shared), egui::TextureOptions::LINEAR);
        self.sizes.insert(key.to_owned(), size);
        self.images.insert(key.to_owned(), shared);
        self.all.insert(key.to_owned(), Picture::Ready(texture));
        self.latest.remove(key);
        self.touch(key);
    }

    /// The address is being asked for, so that it is asked for once.
    pub fn expect(&mut self, key: &str) {
        self.all.insert(key.to_owned(), Picture::Loading);
        self.touch(key);
    }

    pub fn fail(&mut self, key: &str, why: String) {
        self.all.insert(key.to_owned(), Picture::Broken(why));
        self.images.remove(key);
        self.latest.remove(key);
        self.touch(key);
    }

    pub fn load(&mut self, ctx: &egui::Context, key: String, address: String) {
        let most = if key.starts_with(SMALL) { MOST_SMALL } else { MOST };
        self.load_with(ctx, key, move || decode_within(&fetch(&address)?, most));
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
        self.touch(&key);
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
        self.images.retain(|key, _| wanted(key));
        self.latest.retain(|key, _| wanted(key));
        self.used.borrow_mut().retain(|key, _| wanted(key));
    }

    /// Drops the least recently used pictures that are not `pinned` until at most `limit` remain
    /// among those matching `counted`.
    pub fn trim(&mut self, limit: usize, counted: impl Fn(&str) -> bool, pinned: impl Fn(&str) -> bool) {
        let total = self.all.keys().filter(|key| counted(key)).count();
        if total <= limit {
            return;
        }
        let mut extra: Vec<(u64, String)> = {
            let used = self.used.borrow();
            self.all
                .keys()
                .filter(|key| counted(key) && !pinned(key))
                .map(|key| (used.get(key).copied().unwrap_or(0), key.clone()))
                .collect()
        };
        extra.sort_by_key(|(at, _)| *at);
        let mut used = self.used.borrow_mut();
        for (_, key) in extra.into_iter().take(total - limit) {
            self.all.remove(&key);
            self.images.remove(&key);
            self.latest.remove(&key);
            used.remove(&key);
        }
    }

    pub fn forget(&mut self, key: &str) {
        self.all.remove(key);
        self.images.remove(key);
        self.latest.remove(key);
        self.used.borrow_mut().remove(key);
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
                    let texture = ctx.load_texture(&key, image.clone(), egui::TextureOptions::LINEAR);
                    self.sizes.insert(key.clone(), texture.resolution_vec2());
                    self.images.insert(key.clone(), Arc::new(image));
                    Picture::Ready(texture)
                }
                Err(why) => {
                    self.images.remove(&key);
                    Picture::Broken(why)
                }
            };
            self.touch(&key);
            self.all.insert(key, picture);
        }
    }

    /// Drops pictures of files and broken ones when another thread is shown, keeping recent
    /// conversation pictures and all known sizes so returning to a thread shows them at once.
    pub fn clear(&mut self) {
        self.all.retain(|key, picture| !crate::edit::is_place(key) && !matches!(picture, Picture::Broken(_)));
        self.images.retain(|key, _| self.all.contains_key(key));
        self.latest.retain(|key, _| self.all.contains_key(key));
        self.used.borrow_mut().retain(|key, _| self.all.contains_key(key));
        self.trim(KEPT, |_| true, |_| false);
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

    #[test]
    fn switching_threads_keeps_recent_pictures_and_all_sizes() {
        let (ctx, mut pictures) = (egui::Context::default(), Pictures::default());
        for i in 0..(KEPT + 5) {
            let key = format!("attachment:{i}");
            pictures.expect(&key);
            pictures.load_with(&ctx, key, || Ok(ColorImage::filled([16, 12], egui::Color32::RED)));
        }
        pictures.expect(&crate::edit::place_of("/p", "file.png"));
        pictures.fail("attachment:broken", "Gone.".into());
        for _ in 0..500 {
            pictures.take_loaded(&ctx);
            if pictures.loading() <= 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        // Establish a deterministic recency order, with attachment:1 oldest and attachment:0 newest.
        for i in 1..(KEPT + 5) {
            assert!(pictures.get(&format!("attachment:{i}")).is_some());
        }
        assert!(pictures.get("attachment:0").is_some());
        pictures.clear();
        assert_eq!(pictures.count(), KEPT);
        assert!(pictures.get("attachment:0").is_some());
        assert!(pictures.get("attachment:1").is_none());
        assert!(pictures.get("attachment:broken").is_none());
        assert!(pictures.get(&crate::edit::place_of("/p", "file.png")).is_none());
        // Sizes are kept even for evicted pictures.
        assert_eq!(pictures.size("attachment:1"), Some(Vec2::new(16.0, 12.0)));
    }
}
