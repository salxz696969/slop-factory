//! Draws the lines of `trial/look/specimen.html` with our fonts and compares them with how Chrome draws them on
//! the owner's Windows (`specimen.png`). `cargo test --release specimen -- --nocapture` prints the numbers.
//!
//! The lines in Consolas are left out: that font is only on Windows.

use crate::theme::{Type, rgb, sm, xs};
use eframe::egui::{self, Color32, ColorImage, Context, RawInput, Rect, pos2, vec2};

const SCALE: f32 = 1.2;
const WORDS: &str = "The quick brown fox jumps over 1,234 lazy dogs: Illinois, WAVE, minimum (file.ts)";
/// The place of a line, how high it is, its colors and its look.
pub type Line = (usize, usize, Color32, Type);

pub fn lines() -> Vec<Line> {
    let mut lines = Vec::new();
    let places = [(0x0a0a0d, 0xffffff), (0x0a0a0d, 0xa3a9c6), (0x282828, 0xffffff), (0x004f99, 0xffffff)];
    for (group, (below, color)) in places.into_iter().enumerate() {
        let color = rgb(color);
        // The page was drawn with these weights, and `Type::weight` makes words bolder than it is told.
        let exact = |look: Type, weight: f32| Type { weight, ..look };
        let (small, tiny) = (sm(color), xs(color));
        let looks = [small, exact(small, 500.0), exact(small, 600.0), tiny, exact(tiny, 500.0)];
        for (number, look) in looks.into_iter().enumerate() {
            lines.push((10 + (group * 6 + number) * 25, look.line as usize, rgb(below), look));
        }
    }
    lines
}

pub fn chrome() -> image::RgbImage {
    image::load_from_memory(include_bytes!("../../trial/look/specimen.png")).unwrap().into_rgb8()
}

/// The same as in `patched/egui_glow/src/shader/fragment.glsl`.
fn corrected(cover: f32, light: f32) -> f32 {
    let (gamma, contrast) = (2.2, 1.0);
    let below = 1.0 - light;
    let (linear, linear_below) = (light.powf(gamma), below.powf(gamma));
    let cover = cover + (1.0 - cover) * contrast * linear_below * cover;
    if (below - light).abs() < 1.0 / 256.0 {
        return cover;
    }
    let out = (linear * cover + linear_below * (1.0 - cover)).powf(1.0 / gamma);
    ((out - below) / (light - below)).clamp(0.0, 1.0)
}

/// The line as our window draws it, on its background, 672 pixels wide.
fn ours(ctx: &Context, line: &Line) -> image::RgbImage {
    let (_, high, below, look) = *line;
    let (wide, high) = (700, (high as f32 * SCALE).round() as u32 + 4);
    let input =
        RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 100.0))), ..RawInput::default() };
    let mut output = ctx.run_ui(input, |ui| {
        let words = look.lay(ui.painter(), WORDS, 800.0);
        ui.painter().galley(pos2(0.0, 0.0), words, look.color);
    });
    output.textures_delta.clear();
    let meshes = ctx.tessellate(output.shapes, SCALE);
    let atlas: ColorImage = ctx.fonts(|fonts| fonts.image());
    let mut picture = image::RgbImage::from_pixel(wide, high, image::Rgb([below.r(), below.g(), below.b()]));
    for mesh in meshes {
        let egui::epaint::Primitive::Mesh(mesh) = mesh.primitive else { continue };
        for corners in mesh.vertices.as_chunks::<4>().0 {
            let (first, last) = (corners[0], corners[3]);
            let from =
                [first.uv.x * atlas.width() as f32, first.uv.y * atlas.height() as f32].map(|it| it.round() as usize);
            let to =
                [last.uv.x * atlas.width() as f32, last.uv.y * atlas.height() as f32].map(|it| it.round() as usize);
            let at = [first.pos.x * SCALE, first.pos.y * SCALE].map(|it| it.round() as i32);
            for y in from[1]..to[1] {
                for x in from[0]..to[0] {
                    let place = (at[0] + (x - from[0]) as i32, at[1] + (y - from[1]) as i32);
                    if place.0 < 0 || place.1 < 0 || place.0 >= wide as i32 || place.1 >= high as i32 {
                        continue;
                    }
                    let texel = atlas[(x, y)].to_array();
                    let color = first.color.to_array();
                    let pixel = picture.get_pixel_mut(place.0 as u32, place.1 as u32);
                    let lcd = texel[3] == 0;
                    for channel in 0..3 {
                        let part = |share: u8| f32::from(share) / 255.0;
                        let texel = |place: usize| match lcd {
                            true => corrected(part(texel[channel]), part(color[channel])),
                            false => part(texel[place]),
                        };
                        let cover = texel(3) * part(color[3]);
                        let paint = texel(channel) * part(color[channel]);
                        let below = part(pixel[channel]);
                        pixel[channel] = ((paint + below * (1.0 - cover)) * 255.0).round() as u8;
                    }
                }
            }
        }
    }
    picture
}

/// How different two lines are, at the best place for ours: the mean difference of a channel, the light of both, and
/// where that place is.
fn compare(chrome: &image::RgbImage, ours: &image::RgbImage, line: &Line) -> (f64, f64, f64, (i32, i32)) {
    let top = (line.0 as f32 * SCALE).round() as i32;
    let high = (line.1 as f32 * SCALE).round() as i32;
    let below = [line.2.r(), line.2.g(), line.2.b()];
    let mut best = (f64::MAX, 0.0, 0.0, (0, 0));
    for down in -2..=2 {
        for right in -1..=1 {
            let (mut sum, mut light, mut wanted) = (0.0, 0.0, 0.0);
            for y in 0..high {
                for x in 0..680 {
                    let one = chrome.get_pixel((x + 11) as u32, (top + y) as u32);
                    let at = (x - 1 - right, y - down);
                    let inside = at.0 >= 0 && at.1 >= 0 && at.1 < ours.height() as i32;
                    let two = if inside { ours.get_pixel(at.0 as u32, at.1 as u32).0 } else { below };
                    for channel in 0..3 {
                        let base = f64::from(below[channel]);
                        sum += (f64::from(one[channel]) - f64::from(two[channel])).abs();
                        wanted += f64::from(one[channel]) - base;
                        light += f64::from(two[channel]) - base;
                    }
                }
            }
            let count = f64::from(high) * 680.0 * 3.0;
            if sum / count < best.0 {
                best = (sum / count, light / 765.0, wanted / 765.0, (right, down));
            }
        }
    }
    best
}

/// The mean difference of all lines, and the light of ours for each part of Chrome's.
pub fn score(set: impl Fn(&Context), tell: bool) -> (f64, f64) {
    let ctx = Context::default();
    crate::theme::install(&ctx);
    ctx.set_pixels_per_point(SCALE);
    set(&ctx);
    let chrome = chrome();
    // The fonts are there from the second picture on.
    let _ = ours(&ctx, &lines()[0]);
    let (mut all, mut light) = (0.0, 0.0);
    let lines = lines();
    for line in &lines {
        let found = compare(&chrome, &ours(&ctx, line), line);
        if tell {
            let (size, weight) = (line.3.size, line.3.weight);
            println!(
                "{size} {weight} on {:?}: {:.2}, light {:.0} of {:.0}, at {:?}",
                line.2, found.0, found.1, found.2, found.3
            );
        }
        all += found.0 / lines.len() as f64;
        light += found.1 / found.2 / lines.len() as f64;
    }
    (all, light)
}

#[test]
fn specimen() {
    use egui::epaint::FontColorTransferFunction::{Gamma, Off, TwoCoverageMinusCoverageSq};
    if std::env::var("SPECIMEN").is_err() {
        return;
    }
    println!("now: {:?}", score(|_| {}, true));
    for transfer in
        [Off, Gamma(0.9), Gamma(0.8), Gamma(0.7), Gamma(0.6), Gamma(0.5), Gamma(0.4), TwoCoverageMinusCoverageSq]
    {
        for hint in [false, true] {
            for bins in [false, true] {
                let found = score(
                    |ctx| {
                        ctx.all_styles_mut(|style| {
                            let options = &mut style.visuals.text_options;
                            (options.color_transfer_function, options.font_hinting, options.subpixel_binning) =
                                (transfer, hint, bins);
                        });
                    },
                    false,
                );
                println!("{transfer:?} hinting {hint} bins {bins}: {:.3} light {:.3}", found.0, found.1);
            }
        }
    }
}

/// The colors of ClearType are not lost or weakened by a change here or in `patched/`.
#[test]
fn cleartype() {
    egui::epaint::lcd::switch(true);
    let (apart, light) = score(|_| {}, std::env::var("SPECIMEN").is_ok());
    egui::epaint::lcd::switch(false);
    println!("ClearType: {apart:.3}, light {light:.3}");
    assert!(apart < 2.6 && (light - 1.0).abs() < 0.02, "{apart} {light}");
}
