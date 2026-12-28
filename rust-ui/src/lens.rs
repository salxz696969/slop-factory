//! A closer look at the window, as two fingers give it in Chrome: what is at the pointer grows and stays there, and nothing
//! gets another place in the window. It lies between the window and egui. The app draws the whole window as always; on
//! its way out the picture is made larger and moved, and on its way in the pointer is told where it is in the whole.
//!
//! The other zoom, with the keys, is in `zoom.rs`: it gives everything a new place.

use eframe::egui::{
    self, Context, Event, FullOutput, MouseWheelUnit, Pos2, RawInput, Rect, Shape, TouchPhase, Vec2, ViewportId, pos2,
};
use std::collections::HashMap;

/// The closest look is five times as large, as in Chrome.
const LEAST: f32 = 0.2;
/// How much closer one notch of the wheel comes.
const STEP: f32 = 1.25;
/// How fast the picture follows, in seconds.
const SLOW: f32 = 0.035;
/// When the fingers rest for so long, texts are laid out again for the new size. That takes longer than one picture, so
/// it must not happen when they only slow down.
const REST: f64 = 0.25;
/// Texts are not made for more pixels than this for each point: pages of a PDF would take too much memory.
const MOST_DOTS: f32 = 4.0;

/// Which part of the window is seen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    /// The share of the window, in each direction. 1 is all of it.
    part: f32,
    /// Its upper left corner in the whole window.
    corner: Vec2,
}

const WHOLE: Look = Look { part: 1.0, corner: Vec2::ZERO };

impl Look {
    /// Nothing beside the window is ever seen.
    fn kept(self, size: Vec2) -> Self {
        let most = size * (1.0 - self.part);
        let corner = Vec2::new(self.corner.x.min(most.x).max(0.0), self.corner.y.min(most.y).max(0.0));
        Look { part: self.part, corner }
    }

    /// From a place in the window to the one in the whole.
    fn whole(self, at: Pos2) -> Pos2 {
        (self.corner + at.to_vec2() * self.part).to_pos2()
    }

    fn in_window(self, rect: Rect) -> Rect {
        let at = |at: Pos2| ((at.to_vec2() - self.corner) / self.part).to_pos2();
        Rect::from_min_max(at(rect.min), at(rect.max))
    }
}

/// The look into one window.
struct View {
    size: Vec2,
    /// Pixels for each point without this zoom.
    dots: f32,
    seen: Look,
    goal: Look,
    /// With which look the pointer got its place last.
    told: Look,
    /// With which look the last picture was painted.
    painted: Look,
    /// Where the pointer is in the window.
    pointer: Option<Pos2>,
    /// How much larger texts are laid out.
    sharp: f32,
    /// When the size changed last, and when the last picture was made.
    changed: f64,
    time: f64,
    /// The part moved below the pointer since the last picture.
    glides: bool,
    /// Somebody writes, so the caret has to be seen.
    writes: bool,
    /// Something under the mouse zooms by itself.
    passes: bool,
}

impl Default for View {
    fn default() -> Self {
        View {
            size: Vec2::ZERO,
            dots: 1.0,
            seen: WHOLE,
            goal: WHOLE,
            told: WHOLE,
            painted: WHOLE,
            pointer: None,
            sharp: 1.0,
            changed: f64::MIN,
            time: 0.0,
            glides: false,
            writes: false,
            passes: false,
        }
    }
}

impl View {
    /// So many notches closer, or further away when it is less than nothing.
    fn turn(&mut self, notches: f32) {
        if notches == 0.0 || !notches.is_finite() {
            return;
        }
        let at = self.pointer.unwrap_or((self.size / 2.0).to_pos2());
        let stays = self.seen.whole(at);
        let part = (self.goal.part * STEP.powf(-notches)).clamp(LEAST, 1.0);
        // At its end the zoom has nowhere to go, and nothing changes. The corner would, by what is lost in rounding.
        if part != self.goal.part {
            let corner = stays.to_vec2() - at.to_vec2() * part;
            (self.goal, self.changed) = (Look { part, corner }.kept(self.size), self.time);
        }
    }

    /// What was scrolled and found nothing to scroll moves the part that is seen.
    fn pull(&mut self, by: Vec2) {
        for look in [&mut self.seen, &mut self.goal] {
            look.corner -= by;
            *look = look.kept(self.size);
        }
    }

    fn step(&mut self, seconds: f32, at_once: bool) {
        if self.seen == self.goal {
            return;
        }
        if self.seen.part != self.goal.part {
            self.changed = self.time;
        }
        // Both go the same share of their way, so what is at the pointer stays there on the whole way.
        let share = 1.0 - (-seconds / SLOW).exp();
        let part = self.seen.part + (self.goal.part - self.seen.part) * share;
        let corner = self.seen.corner + (self.goal.corner - self.seen.corner) * share;
        let near = (part - self.goal.part).abs() < 0.0005 && (corner - self.goal.corner).length() < 0.1;
        self.seen = if near || at_once { self.goal } else { Look { part, corner } };
    }

    /// How large texts should be laid out once nothing moves.
    fn wanted_sharp(&self) -> f32 {
        (1.0 / self.seen.part).min(MOST_DOTS / self.dots).max(1.0)
    }

    fn rests(&self) -> bool {
        self.seen == self.goal && self.time - self.changed >= REST
    }

    fn hear(&mut self, event: &mut Event) -> bool {
        match event {
            Event::PointerMoved(pos) | Event::PointerButton { pos, .. } => self.pointer = Some(*pos),
            Event::PointerGone => self.pointer = None,
            Event::Zoom(factor) if !self.passes => {
                if *factor > 0.0 {
                    self.turn(notches(*factor));
                }
                return false;
            }
            Event::MouseWheel { unit, delta, phase, modifiers, .. }
                if modifiers.command && !modifiers.alt && !self.passes =>
            {
                if *phase == TouchPhase::Move {
                    self.turn(if *unit == MouseWheelUnit::Point { delta.y / 40.0 } else { delta.y });
                }
                return false;
            }
            Event::Text(_) | Event::Ime(_) | Event::Paste(_) | Event::Key { pressed: true, .. } => self.writes = true,
            _ => {}
        }
        true
    }

    fn tell(&self, event: &mut Event) {
        match event {
            Event::PointerMoved(pos)
            | Event::PointerButton { pos, .. }
            | Event::Touch { pos, .. }
            | Event::MiddleClickPaste { pos, .. } => *pos = self.seen.whole(*pos),
            // On the screen everything goes as far as without the zoom.
            Event::MouseWheel { delta, modifiers, .. } if !modifiers.command => *delta *= self.seen.part,
            _ => {}
        }
    }

    fn begin(&mut self, ctx: &Context, input: &mut RawInput) {
        let time = input.time.unwrap_or(self.time + f64::from(input.predicted_dt));
        // After a pause the first step is as long as any other.
        let moved = self.seen != self.goal;
        let seconds = if moved { ((time - self.time) as f32).clamp(0.0, 0.05) } else { input.predicted_dt };
        self.time = time;
        if let Some(rect) = input.screen_rect {
            self.size = rect.size();
            (self.seen, self.goal) = (self.seen.kept(self.size), self.goal.kept(self.size));
        }
        input.events.retain_mut(|event| self.hear(event));
        self.step(seconds, crate::motion::is_off());
        if self.rests() {
            // Almost all of the window is all of it, or a page would stay a little too large.
            if self.goal != WHOLE && self.goal.part > 0.97 {
                (self.goal, self.changed) = (WHOLE, time);
            } else {
                self.sharp = self.wanted_sharp();
            }
        }
        input.events.iter_mut().for_each(|event| self.tell(event));
        self.glides = self.seen != self.told;
        self.told = self.seen;
        if self.glides
            && let Some(at) = self.pointer
        {
            // The mouse did not move, but what is below it did.
            input.events.insert(0, Event::PointerMoved(self.seen.whole(at)));
        }
        let id = input.viewport_id;
        if let Some(info) = input.viewports.get_mut(&id) {
            let own = info.native_pixels_per_point.unwrap_or(1.0);
            self.dots = ctx.zoom_factor() * own;
            info.native_pixels_per_point = Some(own * self.sharp);
        }
    }

    fn end(&mut self, ctx: &Context, id: ViewportId, output: &mut FullOutput) {
        if std::mem::take(&mut self.writes)
            && let Some(ime) = &output.platform_output.ime
        {
            self.show(ime.cursor_rect);
        }
        if std::mem::replace(&mut self.painted, self.seen) != self.seen {
            eframe::egui_glow::blur::look_again();
        }
        if self.seen != self.goal || self.seen != self.told {
            ctx.request_repaint_of(id);
        } else if self.sharp != self.wanted_sharp() || (self.goal != WHOLE && self.goal.part > 0.97) {
            ctx.request_repaint_after_for(std::time::Duration::from_secs_f64(REST), id);
        }
        if self.seen == WHOLE && self.sharp == 1.0 {
            return;
        }
        let Sight { dots, corner, .. } = self.sight();
        // How much larger everything is seen than it was laid out.
        let stretched = dots / output.pixels_per_point;
        if (stretched - 1.0).abs() > 0.0001 {
            self.stretch(output, stretched, if self.seen == self.goal { corner } else { self.seen.corner });
            return self.place_ime(output);
        }
        output.pixels_per_point = dots;
        let window = Rect::from_min_size(Pos2::ZERO, self.size * self.seen.part);
        for shape in &mut output.shapes {
            if shape.transform_after_tessellation == egui::emath::TSTransform::IDENTITY {
                shift(&mut shape.shape, -corner);
                shape.clip_rect = shape.clip_rect.translate(-corner);
            } else {
                shape.transform(egui::emath::TSTransform::from_translation(-corner));
            }
            shape.clip_rect = shape.clip_rect.intersect(window);
        }
        self.place_ime(output);
    }

    /// Makes the finished picture larger as a whole. Drawn anew for each size, every line of text and every box would go
    /// to a whole pixel by itself, and they would tremble against each other.
    fn stretch(&self, output: &mut FullOutput, stretched: f32, corner: Vec2) {
        let change = egui::emath::TSTransform::new(-corner * stretched, stretched);
        let window = Rect::from_min_size(Pos2::ZERO, self.size * self.seen.part * stretched);
        for shape in &mut output.shapes {
            shape.clip_rect = change.mul_rect(shape.clip_rect).intersect(window);
            shape.transform_after_tessellation = change * shape.transform_after_tessellation;
        }
    }

    fn place_ime(&self, output: &mut FullOutput) {
        if let Some(ime) = &mut output.platform_output.ime {
            (ime.rect, ime.cursor_rect) = (self.seen.in_window(ime.rect), self.seen.in_window(ime.cursor_rect));
        }
    }

    /// Moves only as far as it has to.
    fn show(&mut self, place: Rect) {
        if self.goal == WHOLE || !place.is_finite() {
            return;
        }
        let place = place.expand(24.0);
        let seen = self.size * self.goal.part;
        for side in 0..2 {
            let corner = &mut self.goal.corner[side];
            *corner = corner.max(place.max[side] - seen[side]).min(place.min[side].max(0.0));
        }
        self.goal = self.goal.kept(self.size);
    }

    fn sight(&self) -> Sight {
        let dots = self.dots / self.seen.part;
        // Whole pixels, or letters would tremble while the part moves.
        let corner = pos2((self.seen.corner.x * dots).round(), (self.seen.corner.y * dots).round()).to_vec2() / dots;
        Sight { dots, corner, grown: 1.0 / self.seen.part }
    }
}

/// Moves a shape without copying its texts, which `Shape::translate` would do.
fn shift(shape: &mut Shape, by: Vec2) {
    match shape {
        Shape::Vec(shapes) => shapes.iter_mut().for_each(|shape| shift(shape, by)),
        Shape::Text(text) => text.pos += by,
        other => other.translate(by),
    }
}

/// How the window shows what the app draws, for what is not drawn by egui.
#[derive(Clone, Copy, Debug)]
pub struct Sight {
    /// Pixels for each point.
    pub dots: f32,
    /// The point of the app in the upper left corner of the window.
    pub corner: Vec2,
    /// How much larger than usual everything is.
    pub grown: f32,
}

impl Sight {
    /// Pixels for each point while the whole window is seen.
    pub fn usual(&self) -> f32 {
        self.dots / self.grown
    }
}

/// How many notches of the wheel make everything so many times as large.
pub fn notches(factor: f32) -> f32 {
    factor.ln() / STEP.ln()
}

/// Knows the look into each window, and stands between it and egui.
#[derive(Default)]
struct Lens {
    views: HashMap<ViewportId, View>,
    /// The windows whose picture is being made.
    drawn: Vec<ViewportId>,
}

impl egui::Plugin for Lens {
    fn debug_name(&self) -> &'static str {
        "lens"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        self.drawn.push(input.viewport_id);
        self.views.retain(|id, _| input.viewports.contains_key(id));
        self.views.entry(input.viewport_id).or_default().begin(ctx, input);
    }

    fn output_hook(&mut self, ctx: &Context, output: &mut FullOutput) {
        let Some(id) = self.drawn.pop() else { return };
        if let Some(view) = self.views.get_mut(&id) {
            view.end(ctx, id, output);
        }
    }
}

/// To be called before the first picture. Another call changes nothing.
pub fn begin(ctx: &Context) {
    ctx.add_plugin(Lens::default());
}

fn with<R>(ctx: &Context, look: impl FnOnce(&mut View) -> R) -> Option<R> {
    let id = ctx.viewport_id();
    ctx.with_plugin(|lens: &mut Lens| lens.views.get_mut(&id).map(look)).flatten()
}

/// `passes` says that something under the mouse zooms by itself. `pinched` is how far two fingers went apart on the
/// touchpad, in notches of a wheel.
pub fn follow(ctx: &Context, passes: bool, pinched: f32) {
    with(ctx, |view| {
        view.passes = passes;
        if !passes {
            view.turn(pinched);
        }
    });
}

/// Back to the whole window.
pub fn reset(ctx: &Context) {
    with(ctx, |view| {
        if view.goal != WHOLE {
            (view.goal, view.changed) = (WHOLE, view.time);
        }
    });
}

/// To be called when all is drawn that can scroll: what is left of the wheel moves the part that is seen.
pub fn take_rest(ctx: &Context) {
    let rest = ctx.input(|input| input.smooth_scroll_delta());
    if rest != Vec2::ZERO {
        with(ctx, |view| view.pull(rest));
    }
}

/// Whether the size changes, or did a moment ago.
pub fn moves(ctx: &Context) -> bool {
    with(ctx, |view| view.seen.part != view.goal.part || view.time - view.changed < REST).unwrap_or(false)
}

/// Whether something else came below the mouse without the mouse moving.
pub fn glides(ctx: &Context) -> bool {
    with(ctx, |view| view.glides).unwrap_or(false)
}

pub fn sight(ctx: &Context) -> Sight {
    with(ctx, |view| view.sight()).unwrap_or(Sight { dots: ctx.pixels_per_point(), corner: Vec2::ZERO, grown: 1.0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, Modifiers, vec2};

    const SIZE: Vec2 = vec2(1000.0, 800.0);

    struct Window {
        ctx: Context,
        time: f64,
        /// Where the app thinks the pointer is.
        pointer: Option<Pos2>,
        dots: f32,
    }

    impl Window {
        fn new() -> Self {
            let ctx = Context::default();
            begin(&ctx);
            Window { ctx, time: 0.0, pointer: None, dots: 1.0 }
        }

        /// Draws a list of 2000 points at the left, which scrolls, and nothing else that does.
        fn draw(&mut self, events: Vec<Event>) -> FullOutput {
            self.time += 0.016;
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, SIZE));
            let input = RawInput { screen_rect, time: Some(self.time), events, ..RawInput::default() };
            let mut output = self.ctx.clone().run_ui(input, |ui| {
                self.pointer = ui.input(|input| input.pointer.latest_pos());
                self.dots = ui.pixels_per_point();
                let list = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 800.0));
                let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
                egui::ScrollArea::vertical().auto_shrink(false).show(&mut inside, |ui| {
                    ui.allocate_space(vec2(300.0, 2000.0));
                });
                ui.painter().rect_filled(Rect::from_min_size(pos2(500.0, 400.0), vec2(10.0, 10.0)), 0.0, Color32::RED);
                take_rest(ui.ctx());
            });
            output.textures_delta.clear();
            output
        }

        fn rest(&mut self) -> FullOutput {
            (0..60).for_each(|_| drop(self.draw(vec![])));
            self.draw(vec![])
        }

        fn look(&self) -> Look {
            with(&self.ctx, |view| view.seen).unwrap()
        }
    }

    fn wheel(delta: Vec2, modifiers: Modifiers) -> Event {
        let (unit, phase) = (MouseWheelUnit::Line, TouchPhase::Move);
        Event::MouseWheel { unit, delta, phase, modifiers, source: egui::MouseWheelSource::Unknown }
    }

    fn closer(notches: f32) -> Event {
        wheel(vec2(0.0, notches), Modifiers::COMMAND | Modifiers::CTRL)
    }

    fn square(output: &FullOutput) -> Rect {
        let find = |it: &egui::epaint::ClippedShape| match &it.shape {
            Shape::Rect(rect) if rect.fill == Color32::RED => {
                Some(it.transform_after_tessellation.mul_rect(rect.rect) * output.pixels_per_point)
            }
            _ => None,
        };
        output.shapes.iter().find_map(find).unwrap()
    }

    #[test]
    fn what_is_at_the_pointer_stays_there_on_the_whole_way() {
        let mut window = Window::new();
        window.draw(vec![Event::PointerMoved(pos2(500.0, 400.0))]);
        let mut last = 1.0;
        for step in 0..40 {
            let output = window.draw(if step < 4 { vec![closer(1.0)] } else { vec![] });
            let place = square(&output);
            assert!((place.min - pos2(500.0, 400.0)).length() < 1.01, "{place:?}");
            assert!(window.pointer.unwrap().distance(pos2(500.0, 400.0)) < 0.1);
            assert!(1.0 / window.look().part >= last);
            last = 1.0 / window.look().part;
        }
        assert!((last - STEP.powi(4)).abs() < 0.01);
        // Texts are laid out for the new size when the fingers rest, and the picture stays as large.
        let before = square(&window.draw(vec![])).width();
        let after = square(&window.rest()).width();
        assert!((window.dots - last).abs() < 0.01 && (before - after).abs() < 0.01);
    }

    #[test]
    fn while_it_moves_the_picture_is_stretched_as_a_whole() {
        let mut window = Window::new();
        window.draw(vec![Event::PointerMoved(pos2(500.0, 400.0)), closer(3.0)]);
        for _ in 0..5 {
            let output = window.draw(vec![]);
            let change = output.shapes[0].transform_after_tessellation;
            assert!(change.scaling > 1.0 && output.pixels_per_point == window.dots, "{change:?}");
            assert!(output.shapes.iter().all(|it| it.transform_after_tessellation == change));
        }
        // At rest everything is laid out for its size, and sharp.
        let output = window.rest();
        assert!(output.shapes.iter().all(|it| it.transform_after_tessellation == egui::emath::TSTransform::IDENTITY));
        assert!(window.dots > 1.9);
    }

    #[test]
    fn it_ends_at_five_times_and_at_the_whole_window() {
        let mut window = Window::new();
        window.draw(vec![Event::PointerMoved(pos2(900.0, 100.0)), closer(30.0)]);
        window.rest();
        assert_eq!(window.look().part, LEAST);
        window.draw(vec![Event::PointerMoved(pos2(10.0, 790.0)), closer(-3.0)]);
        window.rest();
        let Look { part, corner } = window.look();
        assert!(corner.x >= 0.0 && corner.x + 1000.0 * part <= 1000.01 && corner.y + 800.0 * part <= 800.01);
        window.draw(vec![closer(-30.0)]);
        let output = window.rest();
        assert_eq!((window.look(), window.dots, output.pixels_per_point), (WHOLE, 1.0, 1.0));
        // Small steps add up, and what is almost the whole window becomes it.
        (0..20).for_each(|_| drop(window.draw(vec![closer(0.1)])));
        assert!(window.look().part < 0.75);
        window.draw(vec![closer(-1.95)]);
        window.rest();
        assert_eq!(window.look(), WHOLE);
    }

    #[test]
    fn a_click_reaches_what_is_seen_there() {
        let mut window = Window::new();
        window.draw(vec![Event::PointerMoved(pos2(500.0, 400.0)), closer(4.0)]);
        window.rest();
        let place = square(&window.draw(vec![Event::PointerMoved(pos2(520.0, 410.0))]));
        assert!(place.contains(pos2(520.0, 410.0)));
        let own = Rect::from_min_size(pos2(500.0, 400.0), vec2(10.0, 10.0));
        assert!(own.contains(window.pointer.unwrap()));
    }

    #[test]
    fn the_wheel_scrolls_the_list_first_and_then_the_window() {
        let mut window = Window::new();
        window.draw(vec![Event::PointerMoved(pos2(200.0, 400.0)), closer(4.0)]);
        window.rest();
        let before = window.look();
        let down = || wheel(vec2(0.0, -3.0), Modifiers::NONE);
        window.draw(vec![down()]);
        window.rest();
        assert_eq!(window.look(), before);
        // The list ends after 1200 points.
        (0..40).for_each(|_| drop(window.draw(vec![down()])));
        window.rest();
        assert!(window.look().corner.y > before.corner.y);
        // Nothing scrolls sideways here.
        window.draw(vec![wheel(vec2(-2.0, 0.0), Modifiers::NONE)]);
        window.rest();
        assert!(window.look().corner.x > before.corner.x);
        // Without the zoom nothing moves.
        reset(&window.ctx);
        window.rest();
        (0..20).for_each(|_| drop(window.draw(vec![down()])));
        assert_eq!(window.look(), WHOLE);
    }

    #[test]
    fn the_pointer_hears_that_the_window_moved_below_it() {
        let mut window = Window::new();
        window.draw(vec![Event::PointerMoved(pos2(900.0, 400.0)), closer(4.0)]);
        window.rest();
        assert!(!glides(&window.ctx));
        let before = window.pointer.unwrap();
        window.draw(vec![wheel(vec2(0.0, -2.0), Modifiers::NONE)]);
        window.draw(vec![]);
        assert!(glides(&window.ctx));
        window.rest();
        assert!(window.pointer.unwrap().y > before.y + 10.0 && !glides(&window.ctx));
    }

    #[test]
    fn what_zooms_by_itself_gets_the_wheel() {
        let mut window = Window::new();
        window.draw(vec![Event::PointerMoved(pos2(500.0, 400.0))]);
        follow(&window.ctx, true, 2.0);
        window.draw(vec![closer(2.0)]);
        window.rest();
        assert_eq!(window.look(), WHOLE);
        follow(&window.ctx, false, 2.0);
        window.rest();
        assert!((window.look().part - STEP.powi(-2)).abs() < 0.001);
    }

    #[test]
    fn the_caret_comes_into_view() {
        let mut view = View { size: SIZE, goal: Look { part: 0.5, corner: Vec2::ZERO }, ..View::default() };
        view.show(Rect::from_min_size(pos2(700.0, 780.0), vec2(1.0, 16.0)));
        assert!(view.goal.corner.x > 200.0 && (view.goal.corner.y - 400.0).abs() < 0.01);
        let before = view.goal;
        view.show(Rect::from_min_size(pos2(600.0, 600.0), vec2(1.0, 16.0)));
        assert_eq!(view.goal, before);
    }

    #[test]
    fn only_another_size_counts_as_one() {
        let mut window = Window::new();
        window.draw(vec![Event::PointerMoved(pos2(333.3, 471.7)), closer(30.0)]);
        assert!(moves(&window.ctx));
        window.rest();
        assert!(!moves(&window.ctx));
        for at in 0..20 {
            window.draw(vec![Event::PointerMoved(pos2(333.3 + 7.1 * at as f32, 471.7)), closer(1.0)]);
            assert!(!moves(&window.ctx), "it is as close as it can be");
        }
        with(&window.ctx, |view| view.show(Rect::from_min_size(pos2(980.0, 20.0), vec2(1.0, 16.0))));
        window.draw(vec![]);
        assert!(!moves(&window.ctx), "the caret only moves the part that is seen");
    }
}
