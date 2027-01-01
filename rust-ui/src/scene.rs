//! The picture behind the window. The chat has it below a thin layer of the color of the page, and the strips beside it
//! have it blurred, as seen through glass. Words must be read on every part of it, so the pictures are made darker or
//! lighter first, and the layer is as thick as the theme needs.

use crate::look;
use crate::theme::{self, tint};
use eframe::egui::{self, Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2, vec2};
use image::{RgbImage, imageops};
use std::time::Duration;

/// Each picture and its name. "sky" is twenty-four, one for each hour.
pub const SCENES: [(&str, &str); 18] = [
    ("sky", "Real sky"),
    ("rain", "Rainy window"),
    ("train", "Night train"),
    ("orbit", "From orbit"),
    ("angkor", "Angkor sunrise"),
    ("aurora", "Aurora"),
    ("fire", "Fireflies"),
    ("snow", "Snowy cabin"),
    ("sea", "Deep sea"),
    ("camp", "Campfire"),
    ("petals", "Falling petals"),
    ("rice", "Rice fields"),
    ("galaxy", "Galaxy"),
    ("city", "City night"),
    ("koi", "Koi pond"),
    ("lantern", "Floating lanterns"),
    ("balloon", "Hot-air balloons"),
    ("dune", "Desert night"),
];

macro_rules! files {
    ($($name:literal)*) => { [$(($name, include_bytes!(concat!("../assets/scenes/", $name, ".webp")).as_slice())),*] };
}

static FILES: [(&str, &[u8]); 41] = files!(
    "rain" "train" "orbit" "angkor" "aurora" "fire" "snow" "sea" "camp" "petals" "rice" "galaxy" "city" "koi"
    "lantern" "balloon" "dune" "sky00" "sky01" "sky02" "sky03" "sky04" "sky05" "sky06" "sky07" "sky08" "sky09" "sky10"
    "sky11" "sky12" "sky13" "sky14" "sky15" "sky16" "sky17" "sky18" "sky19" "sky20" "sky21" "sky22" "sky23"
);

/// Every picture is this much wider than high.
const SHAPE: f32 = 1.6;
/// The brightest part of a picture on a dark window and the darkest one on a light window.
const BRIGHTEST: u8 = 140;
const DARKEST: u8 = 95;
pub const WORST_ON_LIGHT: Color32 = Color32::from_gray(DARKEST);
/// The least that the page and the strips cover of the picture.
const PAGE: f32 = 0.62;
const STRIP: f32 = 0.6;
const PANE: f32 = 0.5;
/// The sky moves on after this time.
const SKY: Duration = Duration::from_secs(600);

fn file(name: &str) -> Option<RgbImage> {
    let (_, bytes) = FILES.iter().find(|(known, _)| *known == name)?;
    Some(image::load_from_memory(bytes).ok()?.into_rgb8())
}

/// The picture, and the sky as it is `slot` times ten minutes after midnight.
fn picture(name: &str, slot: u32) -> Option<RgbImage> {
    if name != "sky" {
        return file(name);
    }
    let (hour, part) = (slot / 6 % 24, slot % 6);
    let mut now = file(&format!("sky{hour:02}"))?;
    if part > 0 {
        let next = file(&format!("sky{:02}", (hour + 1) % 24))?;
        for (one, other) in now.pixels_mut().zip(next.pixels()) {
            for (a, b) in one.0.iter_mut().zip(other.0) {
                *a = ((u32::from(*a) * (6 - part) + u32::from(b) * part) / 6) as u8;
            }
        }
    }
    Some(now)
}

/// Takes the picture out of the way of the words on it.
fn calm(picture: &mut RgbImage, dark: bool) {
    for channel in picture.pixels_mut().flat_map(|pixel| pixel.0.iter_mut()) {
        let value = u32::from(*channel);
        *channel = if dark {
            (value * u32::from(BRIGHTEST) / 255) as u8
        } else {
            (u32::from(DARKEST) + value * u32::from(255 - DARKEST) / 255) as u8
        };
    }
}

fn image_of(picture: &RgbImage) -> ColorImage {
    ColorImage::from_rgb([picture.width() as usize, picture.height() as usize], picture.as_raw())
}

/// What is on the graphics card now.
#[derive(Clone)]
struct Shown {
    name: String,
    slot: u32,
    dark: bool,
    textures: Option<(TextureHandle, TextureHandle)>,
}

/// The number of ten minutes since midnight, for the sky.
fn slot() -> u32 {
    use chrono::Timelike as _;
    chrono::Local::now().num_seconds_from_midnight() / SKY.as_secs() as u32
}

/// The picture and the same blurred. Nothing when the person wants none.
fn textures(ctx: &egui::Context) -> Option<(TextureHandle, TextureHandle)> {
    // Tests that are no pictures to look at need none, and reading one takes them long.
    if cfg!(test) && std::env::var_os("SHOTS").is_none() {
        return None;
    }
    let name = look::chosen()?.scene?;
    let dark = look::is_dark();
    let slot = if name == "sky" { slot() } else { 0 };
    let id = egui::Id::unique("scene");
    let known = ctx.data(|data| data.get_temp::<Shown>(id));
    if let Some(shown) = known
        && (shown.name.as_str(), shown.slot, shown.dark) == (name.as_str(), slot, dark)
    {
        return shown.textures;
    }
    let textures = picture(&name, slot).map(|mut picture| {
        calm(&mut picture, dark);
        let small = imageops::resize(&picture, 200, 125, imageops::FilterType::Triangle);
        let blurred = imageops::blur(&small, 5.0);
        let load = |name: &str, image: &RgbImage| ctx.load_texture(name, image_of(image), TextureOptions::LINEAR);
        (load("scene", &picture), load("scene blurred", &blurred))
    });
    ctx.data_mut(|data| data.insert_temp(id, Shown { name, slot, dark, textures: textures.clone() }));
    textures
}

/// The next picture of the sky is due then, also when nothing else happens.
pub fn keep(ctx: &egui::Context) {
    if look::chosen().is_some_and(|choice| choice.scene.as_deref() == Some("sky")) {
        ctx.request_repaint_after(SKY);
    }
}

/// The part of the picture that lies behind `part`, when it covers all of `whole`.
fn part_of(whole: Rect, part: Rect) -> Rect {
    let (width, height) = (whole.width().max(whole.height() * SHAPE), whole.height().max(whole.width() / SHAPE));
    let covers = Rect::from_center_size(whole.center(), vec2(width.max(1.0), height.max(1.0)));
    let at = |pos: Pos2| pos2((pos.x - covers.left()) / covers.width(), (pos.y - covers.top()) / covers.height());
    Rect::from_min_max(at(part.min), at(part.max))
}

/// How much of `ground` lies over the picture: as little as the words allow, and never less than `least`.
fn cover(ground: Color32, least: f32) -> f32 {
    cover_of(ground, least, theme::hover(), if look::is_dark() { BRIGHTEST } else { DARKEST })
}

/// The same where a row under the mouse has the color `row`, and the gray `extreme` is the hardest that lies below.
pub fn cover_of(ground: Color32, least: f32, row: Color32, extreme: u8) -> f32 {
    let extreme = Color32::from_gray(extreme);
    (0..=40)
        .map(|step| least + (1.0 - least) * step as f32 / 40.0)
        .find(|part| reads(ground, *part, extreme, row))
        .unwrap_or(1.0)
}

fn reads(ground: Color32, part: f32, below: Color32, row: Color32) -> bool {
    let seen = theme::mix(ground, part, below);
    let lit = seen.blend(row);
    let words = [
        theme::text(),
        theme::muted(),
        theme::error_text(),
        theme::warning_text(),
        theme::info_text(),
        theme::link_web(),
        theme::link_file(),
    ];
    words.into_iter().all(|color| theme::contrast(color, lit) >= theme::FOR_WORDS)
}

fn paint(painter: &Painter, area: Rect, ground: Color32, blurred: bool, least: f32) {
    let Some((sharp, soft)) = textures(painter.ctx()) else {
        return theme::fill(painter, area, 0.0, ground);
    };
    let texture = if blurred { soft } else { sharp };
    let part = part_of(painter.ctx().content_rect(), area);
    painter.image(texture.id(), area, part, Color32::WHITE);
    painter.rect_filled(area, 0.0, tint(ground, cover(ground, least)));
}

/// A pane of glass over the picture. Gives whether there is a picture to show.
pub fn behind(painter: &Painter, rect: Rect, round: f32, ground: Color32) -> bool {
    let Some((_, soft)) = textures(painter.ctx()) else {
        return false;
    };
    let part = part_of(painter.ctx().content_rect(), rect);
    let shape = egui::epaint::RectShape::filled(rect, round, Color32::WHITE);
    painter.add(shape.with_texture(soft.id(), part));
    painter.rect_filled(rect, round, tint(ground, cover(ground, PANE)));
    true
}

/// The ground of the page. It hides what is below it, as one color would.
pub fn page(painter: &Painter, area: Rect) {
    paint(painter, area, theme::canvas(), false, PAGE);
}

/// The ground of the page that comes in from above to below: how far down, and how much of it is there.
pub fn page_fade(painter: &Painter, area: Rect, steps: &[(f32, f32)]) {
    let ground = theme::canvas();
    let mut layers = vec![(egui::TextureId::default(), ground)];
    let mut covered = None;
    if let Some((picture, _)) = textures(painter.ctx()) {
        let part = cover(ground, PAGE);
        covered = Some(part);
        layers = vec![(picture.id(), Color32::WHITE), (egui::TextureId::default(), tint(ground, part))];
    }
    let part = part_of(painter.ctx().content_rect(), area);
    for (texture, color) in layers {
        let mut mesh = egui::Mesh::with_texture(texture);
        let plain = texture == egui::TextureId::default();
        for (number, (down, share)) in (0u32..).zip(steps) {
            // The color comes over the picture, so half of both would show more of the picture than all of both.
            let share = match covered {
                Some(part) if !plain => (1.0 - part) * share / (1.0 - part * share).max(0.001),
                _ => *share,
            };
            for (x, across) in [(area.left(), part.left()), (area.right(), part.right())] {
                let pos = pos2(x, area.top() + area.height() * down);
                let uv = if plain { egui::epaint::WHITE_UV } else { pos2(across, part.top() + part.height() * down) };
                mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: tint(color, share) });
            }
            if number > 0 {
                let last = number * 2;
                mesh.add_triangle(last - 2, last - 1, last);
                mesh.add_triangle(last - 1, last, last + 1);
            }
        }
        painter.add(mesh);
    }
}

/// The ground of the strips beside the chat.
pub fn panel(painter: &Painter, area: Rect) {
    if look::current().glass {
        paint(painter, area, theme::ground(), true, STRIP);
    } else {
        theme::fill(painter, area, 0.0, theme::ground());
    }
}

/// A picture as small as a tile, for the page where one is chosen.
pub fn small(ctx: &egui::Context, name: &str) -> Option<TextureHandle> {
    let id = egui::Id::unique(("small scene", name));
    if let Some(known) = ctx.data(|data| data.get_temp::<Option<TextureHandle>>(id)) {
        return known;
    }
    let made = picture(name, slot()).map(|picture| {
        let small = imageops::thumbnail(&picture, 320, 200);
        ctx.load_texture("small scene", image_of(&small), TextureOptions::LINEAR)
    });
    ctx.data_mut(|data| data.insert_temp(id, made.clone()));
    made
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::{Choice, Look, Mode, THEMES};

    #[test]
    fn every_scene_has_its_picture() {
        for (name, _) in SCENES.iter().skip(1) {
            assert!(FILES.iter().any(|(known, _)| known == name), "{name}");
        }
        assert_eq!(FILES.iter().filter(|(name, _)| name.starts_with("sky")).count(), 24);
        assert!(picture("rain", 0).is_some() && picture("sky", 143).is_some());
    }

    #[test]
    fn a_picture_covers_a_window_of_every_shape_and_keeps_its_own() {
        let usual = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 1000.0));
        assert_eq!(part_of(usual, usual), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)));
        for size in [vec2(400.0, 1000.0), vec2(3000.0, 500.0)] {
            let whole = Rect::from_min_size(Pos2::ZERO, size);
            let part = part_of(whole, whole);
            assert!(part.min.x >= -1e-4 && part.min.y >= -1e-4 && part.max.x <= 1.0001 && part.max.y <= 1.0001);
            let shape = part.width() * SHAPE / part.height();
            assert!((shape - size.x / size.y).abs() < 0.01, "{shape}");
        }
    }

    /// The words of a chat and of the list, on the brightest or the darkest thing that a picture can have.
    #[test]
    fn words_can_be_read_on_every_picture() {
        for theme in &THEMES {
            for mode in [Mode::Dark, Mode::Light] {
                look::wear(Look::of(&Choice { theme: theme.id.into(), mode, ..Choice::default() }, true));
                let extreme = Color32::from_gray(if look::is_dark() { BRIGHTEST } else { DARKEST });
                for (ground, least) in [(theme::canvas(), PAGE), (theme::ground(), STRIP)] {
                    let part = cover(ground, least);
                    let seen = theme::mix(ground, part, extreme);
                    let mut words = vec![theme::text(), theme::muted(), theme::link(), theme::error_text()];
                    words.extend([theme::info_text(), theme::warning_text(), theme::link_file(), theme::link_web()]);
                    for color in words {
                        let found = theme::contrast(color, seen);
                        assert!(found >= theme::FOR_WORDS, "{} {mode:?} {part}: {color:?} {found}", theme.name);
                    }
                    assert!(part < 0.95, "{} {mode:?} shows nothing of the picture: {part}", theme.name);
                }
            }
        }
    }
}
