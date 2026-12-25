//! ClearType, added for Slop Factory: glyphs with their own coverage for the red, green and blue third of a pixel.
//!
//! Such a texel holds the three coverages as its color and an alpha of 0, which no other texel with a color has.
//! `egui_glow` blends each color for itself. A font whose tweak names `HintingTarget::Mono` stays gray (icons).

use core::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

/// Call it before the first text is laid out.
pub fn switch(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Chrome's letters stand this much further to the right on Windows, in pixels. Found with `src/specimen.rs`.
pub(crate) const SHIFT: f64 = 0.04;

/// Makes one row of pixels out of one with three coverages for each pixel. Each third of a pixel shares its light
/// with those beside it, which was the closest to Chrome of five filters that were tried.
pub(crate) fn filter(thirds: &[u8]) -> impl Iterator<Item = [u8; 3]> + '_ {
    let share = |place: usize| {
        let near = thirds.get(place.saturating_sub(1)..(place + 2).min(thirds.len())).unwrap_or_default();
        let sum: u32 = near.iter().map(|it| u32::from(*it)).sum();
        ((sum + 1) / 3) as u8
    };
    (0..thirds.len() / 3).map(move |pixel| [share(pixel * 3), share(pixel * 3 + 1), share(pixel * 3 + 2)])
}
