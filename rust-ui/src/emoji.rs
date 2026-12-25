//! Emoji in color. The computer's own order of fonts asks the fonts for letters first, and some of
//! them hold drawings of emoji in one color, as Segoe UI does. A browser asks the emoji font first.

use eframe::egui::Context;
use eframe::epaint::text::{FallbackRequest, FontProvider};
use egui_system_font_provider::SystemFontProvider;
use std::sync::Arc;

/// An emoji that only a font of colored emoji has.
const PROBE: &str = if cfg!(windows) { "😀" } else { "🫠" };

pub fn install(ctx: &Context) {
    let system = Arc::new(SystemFontProvider::new());
    let same = Arc::clone(&system);
    let emoji = move |request: &FallbackRequest<'_>| {
        let probe = FallbackRequest { cluster: PROBE, family: request.family };
        is_emoji(request.cluster).then(|| same.font_for(&probe))?
    };
    // When the first gives a font without the sign that was asked for, the second is asked.
    ctx.set_font_providers(vec![Arc::new(emoji), system]);
}

/// Whether a browser shows this in color: the emoji of Unicode that need no sign for it, and what
/// has the sign.
fn is_emoji(cluster: &str) -> bool {
    let Some(first) = cluster.chars().next() else { return false };
    cluster.contains('\u{fe0f}')
        || matches!(first,
            '\u{1f000}'..='\u{1faff}' | '⌚' | '⌛' | '⏩'..='⏬' | '⏰' | '⏳' | '◽' | '◾' | '☔' | '☕'
            | '♈'..='♓' | '♿' | '⚓' | '⚡' | '⚪' | '⚫' | '⚽' | '⚾' | '⛄' | '⛅' | '⛎' | '⛔' | '⛪' | '⛲' | '⛳'
            | '⛵' | '⛺' | '⛽' | '✅' | '✊' | '✋' | '✨' | '❌' | '❎' | '❓'..='❕' | '❗' | '➕'..='➗' | '➰' | '➿'
            | '⬛' | '⬜' | '⭐' | '⭕')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_signs_are_no_emoji() {
        assert!(["🚀", "✅", "✔\u{fe0f}", "👩‍💻", "🇰🇭"].iter().all(|it| is_emoji(it)));
        assert!(["a", "→", "✔", "©", "1", "日", ""].iter().all(|it| !is_emoji(it)));
    }
}
