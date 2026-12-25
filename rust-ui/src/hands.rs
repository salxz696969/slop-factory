//! The open and the closed hand of the mouse, for what can be dragged. Windows has neither, and the window library shows
//! a cross of four arrows for both, so they are pictures. Drawn after `hand` and `grab` of Lucide.

use eframe::egui::{Context, CursorIcon, CustomCursorImage, Id};

/// How large a hand is at 100 percent.
const SIDE: f32 = 24.0;

/// What is white, and the black lines.
const OPEN: (&str, &str) = (
    "M6 15V6a2 2 0 0 1 4 0V4a2 2 0 0 1 4 0V6a2 2 0 0 1 4 0V8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-5.99-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.82Z",
    "M18 11V6a2 2 0 0 0-2-2a2 2 0 0 0-2 2M14 10V4a2 2 0 0 0-2-2a2 2 0 0 0-2 2v2M10 10.5V6a2 2 0 0 0-2-2a2 2 0 0 0-2 2v8M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-5.99-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.82L7 15",
);
const CLOSED: (&str, &str) = (
    "M6 14V9a2 2 0 0 1 4 0V8a2 2 0 0 1 4 0V9a2 2 0 0 1 4 0V11a2 2 0 1 1 4 0v3a8 8 0 0 1-8 8h-4a8 8 0 0 1-8-8a2 2 0 1 1 4 0Z",
    "M18 11.5V9a2 2 0 0 0-2-2a2 2 0 0 0-2 2v1.4M14 10V8a2 2 0 0 0-2-2a2 2 0 0 0-2 2v2M10 9.9V9a2 2 0 0 0-2-2a2 2 0 0 0-2 2v5M6 14a2 2 0 0 0-2-2a2 2 0 0 0-2 2M18 11a2 2 0 1 1 4 0v3a8 8 0 0 1-8 8h-4a8 8 0 0 1-8-8 2 2 0 1 1 4 0",
);

fn picture((white, lines): (&str, &str), side: u16) -> Option<CustomCursorImage> {
    let text = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="{white}" fill="#fff"/><path d="{lines}"/></svg>"##
    );
    let tree = resvg::usvg::Tree::from_str(&text, &resvg::usvg::Options::default(), &resvg::usvg::Resolvers::default())
        .ok()?;
    let mut canvas = resvg::tiny_skia::Pixmap::new(side.into(), side.into())?;
    let scale = f32::from(side) / 24.0;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut canvas.as_mut());
    let dots = canvas.pixels().iter().map(|dot| dot.demultiply());
    let rgba: Vec<u8> = dots.flat_map(|dot| [dot.red(), dot.green(), dot.blue(), dot.alpha()]).collect();
    Some(CustomCursorImage { rgba: rgba.into(), size: [side; 2], hotspot: [side / 2; 2] })
}

/// Runs at the end of each picture, when it is known what the mouse is over. egui keeps the last hand until it is told
/// otherwise.
pub fn show(ctx: &Context) {
    let (name, drawing) = match ctx.output(|output| output.cursor_icon) {
        CursorIcon::Grab => ("open", OPEN),
        CursorIcon::Grabbing => ("closed", CLOSED),
        _ => return ctx.set_cursor_image(None),
    };
    // As large as the other pointers of Windows, which do not follow the zoom of the app.
    let side = (SIDE * ctx.native_pixels_per_point().unwrap_or(1.0)).round().clamp(16.0, 128.0) as u16;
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
            let dot = |x: usize, y: usize| &hand.rgba[(y * 24 + x) * 4..][..4];
            assert_eq!((hand.size, hand.rgba.len()), ([24, 24], 24 * 24 * 4));
            assert_eq!((dot(0, 0)[3], dot(13, 17)), (0, &[255; 4][..]), "see-through around it, and white inside");
        }
    }
}
