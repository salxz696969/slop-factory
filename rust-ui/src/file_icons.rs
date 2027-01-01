//! Material Icon Theme for files and folders. `assets/file-icons.txt` holds the drawings
//! and which file gets which; `tools/file-icons.mjs` writes it.

use crate::theme::{self, icons};
use eframe::egui::{self, Color32, ColorImage, Painter, Pos2, Rect, vec2};
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Default)]
struct Icons {
    rules: HashMap<(&'static str, &'static str), &'static str>,
    drawings: HashMap<&'static str, &'static str>,
}

static ICONS: LazyLock<Icons> = LazyLock::new(|| {
    let mut icons = Icons::default();
    for line in include_str!("../assets/file-icons.txt").lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(table), Some(key), Some(value)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if table == "drawing" {
            icons.drawings.insert(key, value);
        } else {
            icons.rules.insert((table, key), value);
        }
    }
    icons
});

fn rule(table: &str, key: &str) -> Option<&'static str> {
    ICONS.rules.get(&(table, key)).copied()
}

fn icon_of(path: &str) -> &'static str {
    let path = path.replace('\\', "/").to_lowercase();
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", &path));
    let parent = parent.rsplit('/').next().unwrap_or_default();
    rule("name", &format!("{parent}/{name}"))
        .or_else(|| rule("name", name))
        // A compound extension takes precedence over its last segment.
        .or_else(|| {
            name.match_indices('.').find_map(|(dot, _)| {
                let end = &name[dot + 1..];
                rule("end", &format!("{parent}/{end}")).or_else(|| rule("end", end))
            })
        })
        .unwrap_or_else(|| ICONS.rules[&("default", "file")])
}

fn folder_icon(path: &str, open: bool) -> &'static str {
    let table = if open { "folder-open" } else { "folder" };
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase();
    rule(table, &name).unwrap_or_else(|| ICONS.rules[&("default", table)])
}

/// Whether there is more than the plain sheet of paper for this file.
pub fn is_known(path: &str) -> bool {
    icon_of(path) != ICONS.rules[&("default", "file")]
}

/// A name of a file in the language, for the head of a block of code.
pub fn file_of_language(language: &str) -> String {
    let language = language.to_lowercase();
    let end = match &*language {
        "dockerfile" => return language,
        "bash" | "shell" | "shellscript" => "sh",
        "csharp" => "cs",
        "elixir" => "ex",
        "haskell" => "hs",
        "javascript" => "js",
        "kotlin" => "kt",
        "markdown" => "md",
        "plaintext" => "txt",
        "powershell" => "ps1",
        "python" => "py",
        "ruby" => "rb",
        "rust" => "rs",
        "typescript" => "ts",
        "yaml" => "yml",
        other => other,
    };
    format!("file.{end}")
}

fn picture(icon: &str, side: u32) -> Option<ColorImage> {
    render(ICONS.drawings.get(icon)?, side)
}

fn render(svg: &str, side: u32) -> Option<ColorImage> {
    let tree =
        resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default(), &resvg::usvg::Resolvers::default()).ok()?;
    let mut canvas = resvg::tiny_skia::Pixmap::new(side, side)?;
    let scale = side as f32 / 16.0;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut canvas.as_mut());
    Some(ColorImage::from_rgba_premultiplied([side as usize; 2], canvas.data()))
}

/// Draws the icon of the file with its top left corner at `at`. Each drawing is made once per size.
pub fn draw(painter: &Painter, at: Pos2, side: f32, path: &str) {
    let icon = icon_of(path);
    if !draw_once(painter, at, side, ("material", icon), Color32::WHITE, |pixels| picture(icon, pixels)) {
        icons::FILE.at(painter, at, side, theme::muted());
    }
}

pub fn draw_folder(painter: &Painter, at: Pos2, side: f32, path: &str, open: bool) {
    let icon = folder_icon(path, open);
    if !draw_once(painter, at, side, ("material", icon), Color32::WHITE, |pixels| picture(icon, pixels)) {
        let fallback = if open { icons::FOLDER_OPEN } else { icons::FOLDER };
        fallback.at(painter, at, side, theme::muted());
    }
}

/// Draws what stands inside of an SVG with colors of its own.
pub fn draw_svg(painter: &Painter, at: Pos2, side: f32, frame: &'static str, body: &'static str) {
    draw_svg_tinted(painter, at, side, (frame, body), Color32::WHITE);
}

/// Draws an SVG multiplied by `tint`, cached per pixel size.
pub fn draw_svg_tinted(painter: &Painter, at: Pos2, side: f32, svg: (&'static str, &'static str), tint: Color32) {
    draw_once(painter, at, side, svg, tint, |pixels| render_svg(svg.0, svg.1, pixels));
}

/// Draws a whole SVG document, fitted inside `side`. White `tint` keeps the file's own fills.
pub fn draw_svg_document(painter: &Painter, at: Pos2, side: f32, svg: &'static str, tint: Color32) -> bool {
    draw_once(painter, at, side, ("doc", svg), tint, |pixels| render_document(svg, pixels))
}

pub(crate) fn render_document(svg: &str, side: u32) -> Option<ColorImage> {
    let tree =
        resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default(), &resvg::usvg::Resolvers::default()).ok()?;
    let mut canvas = resvg::tiny_skia::Pixmap::new(side, side)?;
    let size = tree.size();
    let (width, height) = (size.width(), size.height());
    let scale = side as f32 / width.max(height).max(1.0);
    let tx = (side as f32 - width * scale) / 2.0;
    let ty = (side as f32 - height * scale) / 2.0;
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty);
    resvg::render(&tree, transform, &mut canvas.as_mut());
    Some(ColorImage::from_rgba_premultiplied([side as usize; 2], canvas.data()))
}

pub(crate) fn render_svg(frame: &str, body: &str, pixels: u32) -> Option<ColorImage> {
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="{frame}" color="#fff">{body}</svg>"##
    );
    render(&svg, pixels)
}

fn draw_once(
    painter: &Painter,
    at: Pos2,
    side: f32,
    name: (&str, &str),
    tint: Color32,
    make: impl FnOnce(u32) -> Option<ColorImage>,
) -> bool {
    let ctx = painter.ctx();
    let dots = ctx.pixels_per_point();
    let pixels = (side * dots).round().max(1.0) as u32;
    let id = egui::Id::unique(("file icon", name.0, name.1, pixels));
    let known: Option<Option<egui::TextureHandle>> = ctx.data(|data| data.get_temp(id));
    let texture = known.unwrap_or_else(|| {
        let made = make(pixels).map(|image| ctx.load_texture("icon", image, egui::TextureOptions::LINEAR));
        ctx.data_mut(|data| data.insert_temp(id, made.clone()));
        made
    });
    let Some(texture) = texture else { return false };
    // On whole pixels, or the thin lines get blurred.
    let corner = ((at.to_vec2() * dots).round() / dots).to_pos2();
    let place = Rect::from_min_size(corner, vec2(pixels as f32, pixels as f32) / dots);
    let whole = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
    painter.image(texture.id(), place, whole, tint);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_and_folders_get_material_icons() {
        assert_eq!(icon_of("src/main.rs"), "rust");
        assert_eq!(icon_of("a/Package.json"), "nodejs");
        assert_eq!(icon_of("a.test.ts"), "test-ts");
        assert_eq!(icon_of("a.b.tsx"), "react_ts");
        assert_eq!(icon_of("AGENTS.md"), "agent");
        assert_eq!(icon_of("C:\\work\\letter.docx"), "word");
        assert_eq!(icon_of("without"), "file");
        assert_eq!(icon_of("a.constructor"), "file");
        assert_eq!(folder_icon("project/src", false), "folder-src");
        assert_eq!(folder_icon("C:\\work\\src", true), "folder-src-open");
        assert_eq!(folder_icon("project/unknown", true), "folder-open");
    }

    #[test]
    fn every_icon_can_be_drawn() {
        for icon in ICONS.drawings.keys() {
            let image = picture(icon, 16).unwrap_or_else(|| panic!("{icon} is broken"));
            assert!(image.pixels().iter().any(|pixel| pixel.a() > 60), "{icon} is empty");
        }
    }

    #[test]
    fn official_logos_keep_their_colors() {
        for (name, svg) in [
            ("antigravity", include_str!("../assets/official/antigravity.svg")),
            ("gemini", include_str!("../assets/official/gemini.svg")),
            ("junie", include_str!("../assets/official/junie.svg")),
            ("kiro", include_str!("../assets/official/kiro.svg")),
            ("kimi", include_str!("../assets/official/kimi.svg")),
            ("opencode", include_str!("../assets/official/opencode.svg")),
            ("vibe", include_str!("../assets/official/vibe.svg")),
        ] {
            let image = render_document(svg, 32).unwrap_or_else(|| panic!("{name} did not draw"));
            let colored = image.pixels().iter().any(|pixel| pixel.a() > 200 && *pixel != Color32::WHITE);
            assert!(colored, "{name} lost its color");
        }
    }
}
