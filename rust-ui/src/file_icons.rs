//! The colored icons of files, the same as in the web app. `assets/file-icons.txt` holds the drawings
//! and which file gets which; `tools/file-icons.mjs` writes it.

use crate::theme::{self, MUTED};
use eframe::egui::{self, Color32, ColorImage, Painter, Pos2, Rect, vec2};
use std::collections::HashMap;
use std::sync::LazyLock;

type Rules = HashMap<&'static str, (&'static str, &'static str)>;

#[derive(Default)]
struct Icons {
    /// By the table a rule is in: whole names and endings, of this app and of the icon set.
    rules: HashMap<&'static str, Rules>,
    drawings: HashMap<&'static str, (&'static str, &'static str)>,
}

static ICONS: LazyLock<Icons> = LazyLock::new(|| {
    let mut icons = Icons::default();
    for line in include_str!("../assets/file-icons.txt").lines() {
        let mut parts = line.splitn(4, '\t');
        let mut next = || parts.next().unwrap_or_default();
        let (table, key, second, third) = (next(), next(), next(), next());
        if table == "drawing" {
            icons.drawings.insert(key, (second, third));
        } else {
            icons.rules.entry(table).or_default().insert(key, (second, third));
        }
    }
    icons
});

/// The name of the icon for a file and its color.
fn icon_of(path: &str) -> (&'static str, &'static str) {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase();
    let find = |table: &str, key: &str| ICONS.rules.get(table)?.get(key).copied();
    // The longest ending first, so that `a.test.ts` is a test before it is TypeScript.
    let by_end = |table: &str| name.match_indices('.').find_map(|(dot, _)| find(table, &name[dot + 1..]));
    find("own-name", &name)
        .or_else(|| by_end("own-end"))
        .or_else(|| find("name", &name))
        .or_else(|| by_end("end"))
        .unwrap_or(("file-tree-builtin-default", "#adadb1"))
}

/// Whether there is more than the plain sheet of paper for this file.
pub fn is_known(path: &str) -> bool {
    icon_of(path).0 != "file-tree-builtin-default"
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

fn picture(icon: &str, color: &str, side: u32) -> Option<ColorImage> {
    let (frame, body) = ICONS.drawings.get(icon)?;
    render(frame, color, body, side)
}

fn render(frame: &str, color: &str, body: &str, side: u32) -> Option<ColorImage> {
    let text = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="{frame}" color="{color}">{body}</svg>"#
    );
    let tree = resvg::usvg::Tree::from_str(&text, &resvg::usvg::Options::default(), &resvg::usvg::Resolvers::default())
        .ok()?;
    let mut canvas = resvg::tiny_skia::Pixmap::new(side, side)?;
    let scale = side as f32 / 16.0;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut canvas.as_mut());
    Some(ColorImage::from_rgba_premultiplied([side as usize; 2], canvas.data()))
}

/// Draws the icon of the file with its top left corner at `at`. Each drawing is made once per size.
pub fn draw(painter: &Painter, at: Pos2, side: f32, path: &str) {
    let (icon, color) = icon_of(path);
    if !draw_once(painter, at, side, (icon, color), |pixels| picture(icon, color, pixels)) {
        theme::icons::FILE.at(painter, at, side, MUTED);
    }
}

/// The same on a ground with a color, where some icons need a lighter one.
pub fn draw_on(painter: &Painter, at: Pos2, side: f32, path: &str, ground: Color32) {
    let (icon, color) = icon_of(path);
    let usual = Color32::from_hex(color).unwrap_or(MUTED);
    let lighter = theme::readable(usual, ground, theme::FOR_ICONS);
    if lighter == usual {
        return draw(painter, at, side, path);
    }
    let [red, green, blue, _] = lighter.to_array();
    let color = format!("#{red:02x}{green:02x}{blue:02x}");
    if !draw_once(painter, at, side, (icon, &color), |pixels| picture(icon, &color, pixels)) {
        theme::icons::FILE.at(painter, at, side, theme::readable(MUTED, ground, theme::FOR_ICONS));
    }
}

/// Draws what stands inside of an SVG with colors of its own.
pub fn draw_svg(painter: &Painter, at: Pos2, side: f32, frame: &'static str, body: &'static str) {
    draw_once(painter, at, side, (frame, body), |pixels| render(frame, "#fff", body, pixels));
}

fn draw_once(
    painter: &Painter,
    at: Pos2,
    side: f32,
    name: (&str, &str),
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
    painter.image(texture.id(), place, whole, Color32::WHITE);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_get_the_icons_of_the_web_app() {
        let name = |path| icon_of(path).0;
        assert_eq!(icon_of("src/main.rs"), ("file-tree-builtin-rust", "#ffa359"));
        assert_eq!(name("a/Package.json"), "file-tree-builtin-npm");
        assert_eq!(name("a.test.ts"), "t3-file-icon-typescript-test");
        assert_eq!(name("a.b.tsx"), "file-tree-builtin-react");
        assert_eq!(name("AGENTS.md"), "t3-file-icon-agents");
        assert_eq!(name("C:\\work\\letter.docx"), "t3-file-icon-word");
        assert_eq!(name("without"), "file-tree-builtin-default");
        assert_eq!(name("a.constructor"), "file-tree-builtin-default");
    }

    #[test]
    fn every_icon_can_be_drawn() {
        for (icon, color) in ICONS.rules.values().flat_map(HashMap::values) {
            let image = picture(icon, color, 16).unwrap_or_else(|| panic!("{icon} is broken"));
            assert!(image.pixels().iter().any(|pixel| pixel.a() > 60), "{icon} is empty");
        }
    }
}
