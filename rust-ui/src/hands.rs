//! The open and the closed hand of the mouse, for what can be dragged. Windows has neither, and the window library shows
//! a cross of four arrows for both, so they are pictures: the hands that Chrome brings along for Windows, dot for dot.

use eframe::egui::{Context, CursorIcon, CustomCursorImage, Id};
use image::imageops::{FilterType, resize};

/// How large the pictures are, with room around the hand as in all pointers of Windows, and where they point.
const SIDE: u16 = 32;
const HOTSPOT: u16 = 13;

const OPEN: &[u8] = include_bytes!("../assets/hand-open.png");
const CLOSED: &[u8] = include_bytes!("../assets/hand-closed.png");

fn picture(png: &[u8], side: u16) -> Option<CustomCursorImage> {
    let mut hand = image::load_from_memory(png).ok()?.into_rgba8();
    if side != SIDE {
        hand = resize(&hand, side.into(), side.into(), FilterType::Triangle);
    }
    Some(CustomCursorImage { rgba: hand.into_raw().into(), size: [side; 2], hotspot: [HOTSPOT * side / SIDE; 2] })
}

/// Runs at the end of each picture, when it is known what the mouse is over.
pub fn show(ctx: &Context) {
    let (name, drawing) = match ctx.output(|output| output.cursor_icon) {
        CursorIcon::Grab => ("open", OPEN),
        CursorIcon::Grabbing => ("closed", CLOSED),
        _ => return ctx.set_cursor_image(None),
    };
    // As large as the other pointers of Windows, which do not follow the zoom of the app.
    // Below 150 percent Windows leaves them at 32 dots, which also keeps the hands sharp.
    let scale = crate::lens::sight(ctx).usual() / ctx.zoom_factor();
    let side = if scale < 1.5 { SIDE } else { (f32::from(SIDE) * scale).round().min(128.0) as u16 };
    let id = Id::unique(("hand", name, side));
    let known: Option<Option<CustomCursorImage>> = ctx.data(|data| data.get_temp(id));
    // The same picture each time, because it is known by its place in memory.
    let hand = known.unwrap_or_else(|| {
        let made = picture(drawing, side);
        ctx.data_mut(|data| data.insert_temp(id, made.clone()));
        made
    });
    ctx.set_cursor_image(hand);
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::RawInput;

    #[test]
    fn only_what_can_be_dragged_gets_a_hand_and_it_is_drawn_once() {
        let ctx = Context::default();
        let hand = |icon: CursorIcon| {
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                ui.ctx().set_cursor_icon(icon);
                show(ui.ctx());
            });
            output.textures_delta.clear();
            output.platform_output.cursor_image
        };
        let open = hand(CursorIcon::Grab).unwrap();
        let closed = hand(CursorIcon::Grabbing).unwrap();
        assert!(open != closed && hand(CursorIcon::PointingHand).is_none());
        assert!(std::sync::Arc::ptr_eq(&open.rgba, &hand(CursorIcon::Grab).unwrap().rgba));
        for hand in [open, closed] {
            let dot = |x: usize, y: usize| &hand.rgba[(y * 32 + x) * 4..][..4];
            assert_eq!((hand.size, hand.rgba.len()), ([32, 32], 32 * 32 * 4));
            assert_eq!((dot(0, 0)[3], dot(13, 13)[3]), (0, 255), "see-through around the hand");
        }
    }
}
