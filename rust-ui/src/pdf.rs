//! PDF files, drawn page by page on a thread of their own. Links and scripts in them do nothing.

use crate::theme::{self, MUTED, sm};
use eframe::egui::{self, Color32, ColorImage, Rect, Sense, TextureHandle, Ui, Vec2, pos2, vec2};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, hayro_syntax::Pdf as File};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc;

/// The most pixels of a page in each direction.
const MOST: f32 = 4096.0;
const MOST_BYTES: u64 = 200 << 20;
const GAP: f32 = 12.0;

enum News {
    /// The size of each page.
    Opened(Vec<Vec2>),
    Page(usize, u32, Option<ColorImage>),
    Broken(String),
}

struct Page {
    /// How wide it was asked for, in pixels.
    width: u32,
    picture: Option<TextureHandle>,
    broken: bool,
}

/// An open PDF. Its thread ends when this is dropped.
pub struct Pdf {
    sizes: Vec<Vec2>,
    pages: HashMap<usize, Page>,
    problem: Option<String>,
    zoom: f32,
    /// The mouse was over it in the last picture, so the wheel zooms it.
    pub hovered: bool,
    orders: mpsc::Sender<(usize, u32)>,
    news: mpsc::Receiver<News>,
    /// The same file as it is now, which takes the place of this one once it is open.
    next: Option<Box<Pdf>>,
}

fn open(address: &str) -> Result<File, String> {
    let mut answer = crate::client::PLAIN.get(address).call().map_err(|_| "The PDF could not be loaded.")?;
    let bytes = answer.body_mut().with_config().limit(MOST_BYTES).read_to_vec();
    let bytes = bytes.map_err(|_| "The PDF is too large to show.")?;
    read(bytes)
}

fn read(bytes: Vec<u8>) -> Result<File, String> {
    // A file can be made to break the reader. That must not end the program.
    let file = catch_unwind(AssertUnwindSafe(|| File::new(bytes)));
    file.ok().and_then(Result::ok).ok_or_else(|| "This PDF is damaged or has a password.".into())
}

fn sizes(file: &File) -> Vec<Vec2> {
    let side = |length: f32| if length.is_finite() { length.clamp(1.0, 20_000.0) } else { 1.0 };
    file.pages().iter().map(|page| page.render_dimensions()).map(|(x, y)| vec2(side(x), side(y))).collect()
}

fn draw(file: &File, page: usize, width: u32) -> Option<ColorImage> {
    let known = file.pages().get(page)?;
    let size = *sizes(file).get(page)?;
    let scale = (width as f32 / size.x).min(MOST / size.x).min(MOST / size.y);
    let picture = catch_unwind(AssertUnwindSafe(|| {
        let how = PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
        let cache = RenderCache::new();
        hayro::render(known, &cache, &InterpreterSettings::default(), &RenderSettings::default(), &how)
    }));
    let picture = picture.ok()?;
    let size = [usize::from(picture.width()), usize::from(picture.height())];
    let pixels = picture.data().iter().map(|pixel| Color32::from_rgb(pixel.r, pixel.g, pixel.b)).collect();
    (size[0] > 0 && size[1] > 0).then(|| ColorImage::new(size, pixels))
}

impl Pdf {
    pub fn load(ctx: &egui::Context, address: String) -> Self {
        let (orders, taken) = mpsc::channel::<(usize, u32)>();
        let (send, news) = mpsc::channel();
        let wake = crate::windows::waker(ctx);
        let work = move || {
            let tell = |news| {
                let kept = send.send(news).is_ok();
                wake();
                kept
            };
            let file = match open(&address) {
                Ok(file) => file,
                Err(problem) => {
                    tell(News::Broken(problem));
                    return;
                }
            };
            tell(News::Opened(sizes(&file)));
            while let Ok((page, width)) = taken.recv() {
                if !tell(News::Page(page, width, draw(&file, page, width))) {
                    return;
                }
            }
        };
        // Pages can be deeply nested.
        let started = std::thread::Builder::new().name("pdf".into()).stack_size(16 << 20).spawn(work);
        let problem = started.err().map(|error| error.to_string());
        Pdf { sizes: Vec::new(), pages: HashMap::new(), problem, zoom: 1.0, hovered: false, orders, news, next: None }
    }

    /// The file can be another one now.
    pub fn load_again(&mut self, ctx: &egui::Context, address: String) {
        self.next = Some(Box::new(Pdf::load(ctx, address)));
    }

    pub fn failed(&self) -> Option<bool> {
        (self.problem.is_some() || !self.sizes.is_empty()).then_some(self.problem.is_some())
    }

    pub fn show(&mut self, ui: &mut Ui, area: Rect) {
        if let Some(next) = &mut self.next {
            next.hear(ui);
        }
        if let Some(next) = self.next.take_if(|next| !next.sizes.is_empty() || next.problem.is_some()) {
            *self = Pdf { zoom: self.zoom, ..*next };
        }
        self.hear(ui);
        self.draw(ui, area);
    }

    /// Two fingers on the touchpad over it, in notches of a wheel.
    pub fn pinch(&mut self, notches: f32) {
        self.zoom = (self.zoom * 1.25_f32.powf(notches)).clamp(0.25, 5.0);
    }

    /// One step of Chrome larger or smaller, or as wide as its place with 0.
    pub fn step(&mut self, step: i32) {
        let steps = crate::browser::ZOOM.map(|step| step as f32);
        self.zoom = match step {
            0 => 1.0,
            1.. => steps.into_iter().find(|it| *it > self.zoom + 0.001).unwrap_or(self.zoom),
            _ => steps.into_iter().rev().find(|it| *it < self.zoom - 0.001).unwrap_or(self.zoom),
        };
    }

    fn hear(&mut self, ui: &Ui) {
        for news in self.news.try_iter() {
            match news {
                News::Opened(sizes) if sizes.is_empty() => self.problem = Some("This PDF has no pages.".into()),
                News::Opened(sizes) => self.sizes = sizes,
                News::Broken(problem) => self.problem = Some(problem),
                News::Page(page, width, picture) => {
                    if let Some(page) = self.pages.get_mut(&page).filter(|page| page.width == width) {
                        page.broken = picture.is_none();
                        let picture = picture.map(|image| ui.ctx().load_texture("pdf page", image, Default::default()));
                        page.picture = picture.or(page.picture.take());
                    }
                }
            }
        }
    }

    fn draw(&mut self, ui: &mut Ui, area: Rect) {
        if self.sizes.is_empty() {
            let Some(problem) = self.problem.as_deref() else { return crate::light::loading(ui, area, "Loading…") };
            let words = sm(MUTED).wrap(ui.painter(), problem, (area.width() - 40.0).max(80.0));
            ui.painter().galley(area.center() - words.size() / 2.0, words, MUTED);
            return;
        }
        let widest = self.sizes.iter().fold(1.0, |most, size| f32::max(most, size.x));
        self.hovered = ui.rect_contains_pointer(area);
        if self.hovered {
            self.zoom = (self.zoom * ui.input(|input| input.zoom_delta())).clamp(0.25, 5.0);
        }
        let scale = ((area.width() - 32.0) / widest).clamp(0.05, 2.0) * self.zoom;
        let height: f32 = self.sizes.iter().map(|size| size.y * scale + GAP).sum();
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let mut near = Vec::new();
        egui::ScrollArea::both().auto_shrink(false).show(&mut inside, |ui| {
            let whole = vec2((widest * scale + 32.0).max(area.width()), height + GAP);
            let (space, _) = ui.allocate_exact_size(whole, Sense::hover());
            let mut top = space.top() + GAP;
            let seen = ui.clip_rect().expand2(vec2(0.0, 400.0));
            for (place, size) in self.sizes.iter().enumerate() {
                let size = *size * scale;
                let rect = Rect::from_min_size(pos2(space.center().x - size.x / 2.0, top), size);
                top += size.y + GAP;
                if !seen.intersects(rect) {
                    continue;
                }
                near.push(place);
                ui.painter().rect_filled(rect, 2.0, Color32::WHITE);
                let width = (size.x * ui.ctx().pixels_per_point()).round() as u32;
                match self.pages.get(&place) {
                    Some(Page { picture: Some(picture), .. }) => {
                        let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        ui.painter().image(picture.id(), rect, all, Color32::WHITE);
                    }
                    Some(Page { broken: true, .. }) => {
                        let color = theme::rgb(0x808080);
                        sm(color).at(ui.painter(), rect.min + vec2(16.0, 16.0), "This page could not be shown.");
                    }
                    _ => {}
                }
                if self.pages.get(&place).is_none_or(|page| page.width != width) {
                    let picture = self.pages.remove(&place).and_then(|page| page.picture);
                    self.pages.insert(place, Page { width, picture, broken: false });
                    let _ = self.orders.send((place, width));
                }
            }
        });
        // Pages out of sight give their memory back.
        self.pages.retain(|page, _| near.contains(page));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R>>endobj\n4 0 obj<</Length 24>>stream\n1 0 0 rg 0 0 100 100 re f\nendstream endobj\ntrailer<</Root 1 0 R>>\n";

    #[test]
    fn draws_a_page_and_refuses_what_is_no_pdf() {
        let file = read(SMALL.as_bytes().to_vec()).unwrap();
        assert_eq!(sizes(&file), [vec2(200.0, 100.0)]);
        let picture = draw(&file, 0, 400).unwrap();
        assert_eq!(picture.resolution(), [400, 200]);
        assert_eq!((picture.pixels()[0], picture.pixels()[399]), (Color32::from_rgb(255, 0, 0), Color32::WHITE));
        assert!(read(b"no pdf".to_vec()).is_err());
    }
}
