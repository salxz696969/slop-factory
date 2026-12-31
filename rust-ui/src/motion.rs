//! What moves, how long and along which curve, as in the web app (`vscodeMotion.css` and the components).
//!
//! A value goes from where it is to a new goal, can turn around halfway, and asks for pictures only until it is
//! there. Things that lie over the window get their opening and closing in `layers`, at the end of each picture:
//! what is gone is drawn from the shapes of its last picture, so nothing in it can be clicked or typed in.

use eframe::egui::{
    self, Context, Id, LayerId, Order, Pos2, Rect, Response, Shape, Ui, Vec2, emath::TSTransform, epaint,
    epaint::ClippedShape, layers::ShapeIdx, pos2, vec2,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// Windows has "Animation effects" switched off, so everything is at its end at once.
static STILL: AtomicBool = AtomicBool::new(false);

pub fn follow_system() {
    STILL.store(!slop_factory_webview::animations(), Ordering::Relaxed);
}

/// The person wants no motion on this computer.
pub fn is_off() -> bool {
    STILL.load(Ordering::Relaxed)
}

/// `cubic-bezier` of CSS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve(f32, f32, f32, f32);

impl Curve {
    /// How far the value is after this part of the time.
    fn at(self, time: f32) -> f32 {
        if time <= 0.0 || time >= 1.0 {
            return time.clamp(0.0, 1.0);
        }
        let along = |one: f32, two: f32, t: f32| {
            let rest = 1.0 - t;
            3.0 * rest * rest * t * one + 3.0 * rest * t * t * two + t * t * t
        };
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..20 {
            let middle = (low + high) / 2.0;
            if along(self.0, self.2, middle) < time { low = middle } else { high = middle }
        }
        along(self.1, self.3, (low + high) / 2.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    seconds: f32,
    curve: Curve,
}

const fn motion(milliseconds: u16, curve: Curve) -> Motion {
    Motion { seconds: milliseconds as f32 / 1000.0, curve }
}

const LINEAR: Curve = Curve(0.0, 0.0, 1.0, 1.0);
const POPUP: Curve = Curve(0.22, 1.0, 0.36, 1.0);
/// The curve of Tailwind when a component names none, and its `ease-out`.
const USUAL: Curve = Curve(0.4, 0.0, 0.2, 1.0);
const TAILWIND_OUT: Curve = Curve(0.0, 0.0, 0.2, 1.0);
const EASE: Curve = Curve(0.25, 0.1, 0.25, 1.0);
const EASE_OUT: Curve = Curve(0.0, 0.0, 0.58, 1.0);

const OPEN: Motion = motion(250, POPUP);
const CLOSE: Motion = motion(150, POPUP);
const RISE_CLOSE: Motion = motion(100, POPUP);
const BACKDROP: Motion = motion(200, USUAL);
const MEDIA: Motion = motion(200, Curve(0.4, 0.0, 0.2, 1.0));
const TOOLTIP: Motion = motion(100, LINEAR);
const TOAST: Motion = motion(500, POPUP);
const TOAST_FADE: Motion = motion(500, EASE);
/// What only appears, such as the field that searches a thread.
const APPEAR: Motion = motion(150, TAILWIND_OUT);
/// `transition-colors`, `transition-opacity` and `transition-transform` without a time.
pub const COLORS: Motion = motion(150, USUAL);
/// The same with `duration-200`.
pub const SLOWER: Motion = motion(200, USUAL);
/// Parts that fold, and the rows of the thread list.
pub const FOLD: Motion = motion(150, EASE_OUT);
/// Going to another place of a conversation that is near.
pub const TRAVEL: Motion = motion(180, USUAL);
/// The message box moving between the center of a new thread and the bottom, and the first message settling in.
pub const LAUNCH: Motion = motion(320, POPUP);
/// Another thread or another place far away, which only fades.
pub const PAGE: Motion = motion(100, USUAL);
/// The message box while it gets higher. The first picture has more than half of it already.
pub const ROOM: Motion = motion(130, POPUP);
/// The effort thumb settles on a stop after a click or drag.
const GLIDE: Curve = Curve(0.2, 0.0, 0.0, 1.0);
pub const EFFORT: Motion = motion(300, GLIDE);
pub const CHEVRON: Motion = motion(200, GLIDE);
/// Words that say something for some seconds.
pub const NOTE: Motion = motion(200, TAILWIND_OUT);
/// Panes of the main chat making room for a thread that is dragged in, and settling where it was let go.
/// Slower than a popup and with a soft landing, like a window that Windows snaps to a side.
pub const PANES: Motion = motion(340, Curve(0.25, 1.0, 0.5, 1.0));
/// The mark of the chosen tab: the end that goes ahead, and the one that is pulled along.
const AHEAD: Motion = motion(190, POPUP);
const BEHIND: Motion = motion(330, POPUP);
/// A page that takes the place of another one.
const ENTER: Motion = motion(240, POPUP);
/// The thumb of a switch.
pub const THUMB: Motion = motion(150, EASE);

/// A value on its way.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    from: f32,
    goal: f32,
    start: f64,
    seconds: f32,
    curve: Curve,
}

impl Glide {
    pub fn at(value: f32) -> Self {
        Glide { from: value, goal: value, start: 0.0, seconds: 0.0, curve: LINEAR }
    }

    pub fn value(&self, now: f64) -> f32 {
        let time = (now - self.start) as f32;
        if self.seconds <= 0.0 || time >= self.seconds {
            return self.goal;
        }
        self.from + (self.goal - self.from) * self.curve.at(time / self.seconds)
    }

    pub fn moves(&self, now: f64) -> bool {
        self.from != self.goal && now - self.start < f64::from(self.seconds)
    }

    /// Another goal, from where the value is. Turning around takes only as long as the way back, as in CSS.
    pub fn go(&mut self, goal: f32, motion: Motion, now: f64) {
        if goal == self.goal {
            return;
        }
        let value = self.value(now);
        let whole = (self.goal - self.from).abs();
        let turns = self.moves(now) && goal == self.from && whole > 0.0;
        let part = if turns { (value - self.from).abs() / whole } else { 1.0 };
        *self = Glide { from: value, goal, start: now, seconds: motion.seconds * part, curve: motion.curve };
    }

    /// Goes another way: the same as `go`, but it starts elsewhere.
    pub fn from(value: f32, goal: f32, motion: Motion, now: f64) -> Self {
        let mut glide = Glide::at(value);
        glide.go(goal, motion, now);
        glide
    }
}

/// How something that lies over the window comes and goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Popup,
    Effort,
    Rise,
    Media,
    Tooltip,
    Toast,
    SlideLeft,
    Appears,
}

/// Layers that are painted on without being windows of egui.
fn loose() -> [(LayerId, Kind); 14] {
    let layer = |order, name: &str| LayerId::new(order, Id::unique(name));
    [
        (layer(Order::Foreground, "notice"), Kind::SlideLeft),
        (layer(Order::Foreground, crate::zoom::LAYER), Kind::SlideLeft),
        (layer(Order::Foreground, "clones"), Kind::Toast),
        (layer(Order::Foreground, "menu"), Kind::Rise),
        (layer(Order::Tooltip, "thread card"), Kind::Popup),
        (layer(Order::Tooltip, "turn preview"), Kind::Popup),
        (layer(Order::Tooltip, crate::copied::CARD), Kind::Popup),
        (layer(Order::Tooltip, crate::copied::NOTE), Kind::Tooltip),
        (layer(Order::Middle, "find"), Kind::Appears),
        (layer(Order::Middle, crate::floating::PANEL), Kind::Popup),
        (layer(Order::Middle, crate::floating::BUTTON), Kind::Tooltip),
        (layer(Order::Middle, "broken"), Kind::Appears),
        (layer(Order::Middle, crate::speech::LAYER), Kind::Popup),
        (layer(Order::Middle, crate::room::LIST), Kind::Appears),
    ]
}

struct Layer {
    kind: Kind,
    shown: Glide,
    backdrop: Glide,
    closing: bool,
    /// Where it grows from.
    origin: Pos2,
    /// Its resting rect, for layers that rise out of their lower edge.
    bounds: Rect,
    shapes: Vec<ClippedShape>,
    /// Names the picture of what is behind it, which is taken as it opens.
    behind: u64,
}

#[derive(Default)]
struct Moving {
    effort: Option<LayerId>,
    values: HashMap<Id, (Glide, f64)>,
    layers: HashMap<LayerId, Layer>,
    passing: HashMap<Id, Passing>,
    /// What is drawn right now, from the outside in.
    around: Vec<Id>,
    /// Where the mouse was pressed last, and when.
    pressed: Option<(Pos2, f64)>,
    /// The look of the last picture, and how many pictures more what is behind a dialog changes with it.
    worn: Option<u64>,
    recolors: u8,
}

type Shared = std::sync::Arc<egui::mutex::Mutex<Moving>>;

/// Each window has its own, because the same names stand in all of them.
fn moving(ctx: &Context) -> Shared {
    let id = Id::unique("motion").with(ctx.viewport_id());
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Shared>(id).clone())
}

/// Nobody sees the window, or wants to see things move.
pub fn still(ctx: &Context) -> bool {
    STILL.load(Ordering::Relaxed)
        || ctx.input(|input| input.viewport().minimized == Some(true) || input.viewport().occluded == Some(true))
}

/// The value on its way to `goal`. The first time it is `first`. What rests at nothing takes no room, if it also
/// begins there.
fn value(ctx: &Context, id: Id, first: Option<f32>, goal: f32, motion: Motion) -> f32 {
    let now = ctx.input(|input| input.time);
    if still(ctx) {
        moving(ctx).lock().values.insert(id, (Glide::at(goal), now));
        return goal;
    }
    let moving = moving(ctx);
    let mut moving = moving.lock();
    if first == Some(goal) && !moving.values.contains_key(&id) && goal == 0.0 {
        return goal;
    }
    let (glide, seen) = moving.values.entry(id).or_insert((Glide::at(first.unwrap_or(goal)), now));
    *seen = now;
    glide.go(goal, motion, now);
    let (value, moves) = (glide.value(now), glide.moves(now));
    if first.is_some() && value == 0.0 && goal == 0.0 {
        moving.values.remove(&id);
    }
    drop(moving);
    if moves {
        ctx.request_repaint();
    }
    value
}

pub fn effort_popup(ui: &Ui) {
    moving(ui.ctx()).lock().effort = Some(ui.layer_id());
}

/// A value that starts at its goal, as a thing in the web app that was just made.
pub fn toward(ctx: &Context, id: Id, goal: f32, motion: Motion) -> f32 {
    value(ctx, id, None, goal, motion)
}

/// Where the mark of the chosen one of several is. It glides there from the one before, and stretches on the way.
/// `origin` is a point that moves with all of them, so that nothing glides when only the window moves.
pub fn glide(ui: &Ui, id: Id, origin: Pos2, goal: Rect) -> Rect {
    let goal = goal.translate(-origin.to_vec2());
    let now = goal.left() + goal.top();
    let (last, on) = ui.data(|data| data.get_temp::<(f32, bool)>(id)).unwrap_or((now, true));
    let on = if now == last { on } else { now > last };
    ui.data_mut(|data| data.insert_temp(id, (now, on)));
    let (first, second) = if on { (BEHIND, AHEAD) } else { (AHEAD, BEHIND) };
    let part = |name: &str, goal: f32, motion: Motion| toward(ui.ctx(), id.with(name), goal, motion);
    let min = pos2(part("left", goal.left(), first), part("top", goal.top(), first));
    let max = pos2(part("right", goal.right(), second), part("bottom", goal.bottom(), second));
    Rect::from_min_max(min, max).translate(origin.to_vec2())
}

/// How much shows of a page that has the place of another one since `page` changed. The first one is there at once.
pub fn enters(ui: &Ui, id: Id, page: &str) -> f32 {
    let now = soon(ui.ctx());
    let kept = ui.data(|data| data.get_temp::<(String, f64)>(id));
    let start = match kept {
        Some((last, start)) if last == page => start,
        kept => {
            let start = if kept.is_some() { now } else { f64::NEG_INFINITY };
            ui.data_mut(|data| data.insert_temp(id, (page.to_owned(), start)));
            start
        }
    };
    since(ui.ctx(), start, ENTER)
}

/// Paints below what stands there already, at a place that was kept with an empty shape.
pub fn lay_under(ui: &Ui, place: ShapeIdx, paint: impl FnOnce(&egui::Painter)) {
    let since = mark(ui);
    paint(ui.painter());
    let shapes = painted(ui, since).into_iter().map(|it| it.shape).collect();
    ui.ctx().graphics_mut(|graphics| {
        let Some(list) = graphics.get_mut(ui.layer_id()) else { return };
        (since..list.next_idx().0).for_each(|it| list.reset_shape(ShapeIdx(it)));
    });
    ui.painter().set(place, Shape::Vec(shapes));
}

/// A value that is there at once, such as a thing that the mouse holds. `toward` goes on from it afterwards.
pub fn hold(ctx: &Context, id: Id, value: f32) -> f32 {
    let now = ctx.input(|input| input.time);
    moving(ctx).lock().values.insert(id, (Glide::at(value), now));
    value
}

/// How much something shows, from 0 to 1, that begins hidden.
pub fn shows(ctx: &Context, id: Id, on: bool, motion: Motion) -> f32 {
    value(ctx, id, Some(0.0), f32::from(u8::from(on)), motion)
}

/// How much shows of something that came at this time.
pub fn since(ctx: &Context, start: f64, motion: Motion) -> f32 {
    let time = (soon(ctx) - start) as f32 / motion.seconds;
    if time >= 1.0 || still(ctx) {
        return 1.0;
    }
    ctx.request_repaint();
    motion.curve.at(time)
}

/// When the picture is seen that is drawn now, so that the first one after a click already shows something.
pub fn soon(ctx: &Context) -> f64 {
    ctx.input(|input| input.time + f64::from(input.predicted_dt).min(1.0 / 60.0))
}

/// How far a color is that changes under the mouse.
pub fn lit(ui: &Ui, response: &Response, on: bool) -> f32 {
    shows(ui.ctx(), response.id.with("lit"), on, COLORS)
}

/// The color of something that is another one under the mouse.
pub fn near(ui: &Ui, response: &Response, from: egui::Color32, to: egui::Color32) -> egui::Color32 {
    blend(from, to, lit(ui, response, response.hovered()))
}

/// Something of the chat that comes and goes, by its last picture.
struct Passing {
    shown: Glide,
    layer: LayerId,
    shapes: Vec<ClippedShape>,
    /// How much showed when that was painted.
    at: f32,
    /// How far it comes up while it appears.
    travel: f32,
    seen: f64,
    /// What it is a part of. That one's last picture has it too.
    part_of: Option<Id>,
}

impl Passing {
    /// Its last picture as it looks now that it goes.
    fn leaving(&self, now: f64) -> impl Iterator<Item = (Rect, Shape)> + '_ {
        let shown = self.shown.value(now);
        let down = vec2(0.0, self.travel * (self.at - shown));
        self.shapes.iter().map(move |it| {
            let mut shape = it.shape.clone();
            shape.translate(down);
            fade(&mut shape, (shown / self.at.max(0.01)).min(1.0));
            (it.clip_rect, shape)
        })
    }
}

/// Draws something that fades in and comes up by `travel`, and gives how much of it shows. `there` says whether it is
/// there. `at_once` is for what was there already, as in a thread that just opened. What is not there any more, or is
/// not drawn at all, fades out by itself and takes no clicks. What says that it is not there chooses where that is
/// painted.
pub fn passing<R>(
    ui: &mut Ui,
    id: Id,
    (there, at_once): (bool, bool),
    (motion, travel): (Motion, f32),
    draw: impl FnOnce(&mut Ui, f32) -> R,
) -> (f32, Option<R>) {
    let ctx = ui.ctx().clone();
    let (now, seen) = (ctx.input(|input| input.time), soon(&ctx));
    let (shared, layer) = (moving(&ctx), ui.layer_id());
    let still = still(&ctx);
    let mut moving = shared.lock();
    if !there && (still || at_once || !moving.passing.contains_key(&id)) {
        moving.passing.remove(&id);
        return (0.0, None);
    }
    let new =
        || Passing { shown: Glide::at(0.0), layer, shapes: Vec::new(), at: 0.0, travel, seen: now, part_of: None };
    let part_of = moving.around.last().copied();
    let it = moving.passing.entry(id).or_insert_with(new);
    (it.seen, it.travel, it.part_of) = (now, travel, part_of);
    it.shown.go(f32::from(u8::from(there)), motion, now);
    if there && (still || at_once) {
        it.shown = Glide::at(1.0);
    }
    let shown = it.shown.value(seen);
    if it.shown.moves(now) {
        ctx.request_repaint();
    }
    if there {
        moving.around.push(id);
        drop(moving);
        let (since, opacity) = (mark(ui), ui.opacity());
        ui.multiply_opacity(shown);
        let drawn = draw(ui, travel * (1.0 - shown));
        ui.set_opacity(opacity);
        let shapes = painted(ui, since);
        let mut moving = shared.lock();
        moving.around.pop();
        if let Some(it) = moving.passing.get_mut(&id) {
            (it.shapes, it.at) = (shapes, shown);
        }
        return (shown, Some(drawn));
    }
    let shapes: Vec<_> = it.leaving(seen).collect();
    if !it.shown.moves(now) {
        moving.passing.remove(&id);
    }
    drop(moving);
    for (clip, shape) in shapes {
        ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())).add(shape);
    }
    (shown, None)
}

/// Fades out what was not drawn in this picture any more.
fn passed(ctx: &Context, moving: &mut Moving, now: f64) -> bool {
    let (still, seen) = (still(ctx), soon(ctx));
    moving.around.clear();
    let goes = |it: &Passing| it.seen < now || it.shown.goal == 0.0;
    let going: Vec<Id> = moving.passing.iter().filter(|(_, it)| goes(it)).map(|(id, _)| *id).collect();
    // A layer that closed fades as a whole, and its last picture has these parts too.
    let closed: Vec<LayerId> = ctx.graphics(|graphics| {
        let empty =
            |layer: &LayerId| graphics.get(*layer).is_none_or(|list| !list.all_entries().any(|it| is_there(&it.shape)));
        moving.layers.keys().filter(|layer| empty(layer)).copied().collect()
    });
    moving.passing.retain(|_, it| {
        if it.seen >= now {
            return true;
        }
        if still || closed.contains(&it.layer) || it.part_of.is_some_and(|whole| going.contains(&whole)) {
            return false;
        }
        it.shown.go(0.0, COLORS, now);
        ctx.graphics_mut(|graphics| {
            let list = graphics.entry(it.layer);
            for (clip, shape) in it.leaving(seen) {
                list.add(clip, shape);
            }
        });
        it.shown.moves(now)
    });
    moving.passing.values().any(|it| it.shown.moves(now))
}

/// A value on its way that is a step ahead, for what must not be late, such as room for a new line of text.
pub fn ahead(ctx: &Context, id: Id, goal: f32, motion: Motion, at_once: bool) -> f32 {
    ahead_from(ctx, id, goal, goal, motion, at_once)
}

/// The same with the value that it begins with.
pub fn ahead_from(ctx: &Context, id: Id, first: f32, goal: f32, motion: Motion, at_once: bool) -> f32 {
    let now = ctx.input(|input| input.time);
    let still = at_once || still(ctx);
    let shared = moving(ctx);
    let mut moving = shared.lock();
    let (glide, seen) = moving.values.entry(id).or_insert((Glide::at(first), now));
    *seen = now;
    if still {
        *glide = Glide::at(goal)
    } else {
        glide.go(goal, motion, now)
    }
    let (value, moves) = (glide.value(soon(ctx)), glide.moves(now));
    drop(moving);
    if moves {
        ctx.request_repaint();
    }
    value
}

/// The colors between two, as a transition in CSS shows them.
pub fn blend(from: egui::Color32, to: egui::Color32, part: f32) -> egui::Color32 {
    let channel = |place: usize| {
        let (a, b) = (from.to_array()[place], to.to_array()[place]);
        (f32::from(a) + (f32::from(b) - f32::from(a)) * part).round() as u8
    };
    egui::Color32::from_rgba_premultiplied(channel(0), channel(1), channel(2), channel(3))
}

/// How many shapes the layer of this part has, for `press`.
pub fn mark(ui: &Ui) -> usize {
    ui.ctx().graphics(|graphics| graphics.get(ui.layer_id()).map_or(0, |list| list.all_entries().len()))
}

/// What was painted there since `mark`.
pub fn painted(ui: &Ui, since: usize) -> Vec<ClippedShape> {
    let layer = ui.layer_id();
    ui.ctx().graphics(|graphics| {
        graphics.get(layer).map_or(Vec::new(), |list| list.all_entries().skip(since).cloned().collect())
    })
}

pub fn is_held(response: &Response) -> bool {
    response.is_pointer_button_down_on() && response.enabled()
}

/// A button gets a little smaller while it is held down. `since` is the `mark` from before it was painted.
pub fn press(ui: &Ui, response: &Response, since: usize) {
    let part = shows(ui.ctx(), response.id.with("held"), is_held(response), COLORS);
    if part > 0.0 {
        let change = about(response.rect.center(), 1.0 - 0.03 * part);
        ui.ctx().graphics_mut(|graphics| {
            if let Some(list) = graphics.get_mut(ui.layer_id()) {
                let end = list.next_idx();
                list.transform_after_rounding_range(ShapeIdx(since.min(end.0)), end, change);
            }
        });
    }
}

/// Moves what was painted in this layer since `since`, which is a `mark`, or 0 for all of it. Nothing of it shows outside
/// of `within`. Places for clicks stay where they are, so this is for what is on its way to them.
pub fn slide(ctx: &Context, layer: LayerId, since: usize, by: Vec2, within: Rect) {
    if by == Vec2::ZERO {
        return;
    }
    // Between two pixels letters would get blurred.
    let scale = ctx.pixels_per_point();
    let change = TSTransform::from_translation((by * scale).round() / scale);
    ctx.graphics_mut(|graphics| {
        let Some(list) = graphics.get_mut(layer) else { return };
        for place in since..list.next_idx().0 {
            list.mutate_shape(ShapeIdx(place), |it| {
                it.clip_rect = change.mul_rect(it.clip_rect).intersect(within);
                it.transform_after_tessellation = change * it.transform_after_tessellation;
            });
        }
    });
}

/// All that is painted in a layer, to paint it `again` when it is gone.
pub fn all_of(ctx: &Context, layer: LayerId) -> Vec<ClippedShape> {
    ctx.graphics(|graphics| graphics.get(layer).map_or(Vec::new(), |list| list.all_entries().cloned().collect()))
}

pub fn again(ctx: &Context, layer: LayerId, shapes: &[ClippedShape]) {
    ctx.graphics_mut(|graphics| {
        let list = graphics.entry(layer);
        for it in shapes {
            let place = list.add(it.clip_rect, it.shape.clone());
            list.mutate_shape(place, |added| added.transform_after_tessellation = it.transform_after_tessellation);
        }
    });
}

/// Another size around a point that stays.
fn about(origin: Pos2, scale: f32) -> TSTransform {
    TSTransform::new(origin.to_vec2() * (1.0 - scale), scale)
}

pub fn fade(shape: &mut Shape, by: f32) {
    match shape {
        Shape::Vec(shapes) => shapes.iter_mut().for_each(|shape| fade(shape, by)),
        // Its letters are shared with the next pictures, so they stay as they are.
        Shape::Text(text) => text.opacity_factor *= by,
        other => epaint::shape_transform::adjust_colors(other, move |color| *color = color.gamma_multiply(by)),
    }
}

/// What is behind a dialog gets blurred, and dark over that. `key` stays the same while the dialog is open.
fn soften(shape: &mut Shape, screen: Rect, shown: f32, key: u64) {
    let mut behind = egui::Mesh::with_texture(eframe::egui_glow::blur::behind(key));
    // OpenGL counts from the lower edge.
    let whole = Rect::from_min_max(pos2(0.0, 1.0), pos2(1.0, 0.0));
    behind.add_rect_with_uv(screen, whole, egui::Color32::from_white_alpha((shown * 255.0).round() as u8));
    let dark = std::mem::replace(shape, Shape::Noop);
    *shape = Shape::Vec(vec![Shape::mesh(behind), dark]);
}

fn is_there(shape: &Shape) -> bool {
    match shape {
        Shape::Noop => false,
        Shape::Vec(shapes) => shapes.iter().any(is_there),
        _ => true,
    }
}

/// The dark behind a dialog, which only fades.
fn is_backdrop(shape: &Shape, screen: Rect) -> bool {
    matches!(shape, Shape::Rect(it) if it.blur_width == 0.0 && it.rect.contains_rect(screen))
}

/// The place of all that is painted, without shadows and without the dark behind it.
fn place(shapes: &[ClippedShape], screen: Rect) -> Rect {
    let solid = shapes.iter().filter(|it| is_there(&it.shape) && !is_backdrop(&it.shape, screen));
    let solid = solid.filter(|it| !matches!(&it.shape, Shape::Rect(it) if it.blur_width > 0.0));
    let places = solid.map(|it| it.shape.visual_bounding_rect().intersect(it.clip_rect));
    places.filter(|place| place.is_finite() && place.is_positive()).fold(Rect::NOTHING, Rect::union)
}

impl Layer {
    fn new(kind: Kind, now: f64) -> Self {
        let shown = Glide::from(0.0, 1.0, Self::timing(kind, true), now);
        let backdrop = if kind == Kind::Popup { Glide::from(0.0, 1.0, BACKDROP, now) } else { Glide::at(1.0) };
        Layer {
            kind,
            shown,
            backdrop,
            closing: false,
            origin: Pos2::ZERO,
            bounds: Rect::NOTHING,
            shapes: Vec::new(),
            behind: 0,
        }
    }

    fn timing(kind: Kind, open: bool) -> Motion {
        match (kind, open) {
            (Kind::Effort, _) => motion(130, GLIDE),
            (Kind::Popup, true) => OPEN,
            (Kind::Popup, false) => CLOSE,
            (Kind::Rise, true) => ROOM,
            (Kind::Rise, false) => RISE_CLOSE,
            (Kind::Media, _) => MEDIA,
            (Kind::Tooltip, _) => TOOLTIP,
            (Kind::Toast, _) => TOAST,
            (Kind::SlideLeft, _) => NOTE,
            (Kind::Appears, _) => APPEAR,
        }
    }

    fn go(&mut self, open: bool, now: f64) {
        self.closing = !open;
        let goal = f32::from(u8::from(open));
        self.shown.go(goal, Self::timing(self.kind, open), now);
        if self.kind == Kind::Popup {
            self.backdrop.go(goal, BACKDROP, now);
        }
    }

    fn moves(&self, now: f64) -> bool {
        self.shown.moves(now) || self.backdrop.moves(now)
    }

    /// Where its parts are now, and how much they show.
    fn change(&self, now: f64, screen: Rect, scale: f32) -> (TSTransform, f32) {
        let shown = self.shown.value(now);
        match self.kind {
            Kind::Effort => {
                let lift = TSTransform::from_translation(vec2(0.0, 4.0 * (1.0 - shown)));
                (lift * about(self.origin, 0.985 + 0.015 * shown), shown)
            }
            Kind::Popup | Kind::Media => {
                let least = match (self.kind, self.closing) {
                    (Kind::Popup, false) => 0.97,
                    (Kind::Popup, true) => 0.99,
                    _ => 0.98,
                };
                (about(self.origin, least + (1.0 - least) * shown), shown)
            }
            Kind::Rise => {
                // Comes up out of the top edge of the message box and tucks back down when it goes.
                let away = (self.bounds.height() * (1.0 - shown) * scale).round() / scale;
                (TSTransform::from_translation(vec2(0.0, away)), shown)
            }
            Kind::Tooltip | Kind::Appears => (TSTransform::IDENTITY, shown),
            Kind::Toast => {
                // It comes in from the right at once in full color, and fades only when it goes.
                let away = (screen.right() - self.origin.x).max(0.0) * (1.0 - shown);
                let time = (now - self.shown.start) as f32 / TOAST.seconds;
                let part = if self.closing { 1.0 - TOAST_FADE.curve.at(time.clamp(0.0, 1.0)) } else { 1.0 };
                (TSTransform::from_translation(vec2(away, 0.0)), part)
            }
            Kind::SlideLeft => {
                // Slides in from the left edge and back out to the left when it goes.
                let away = -(self.bounds.right() - screen.left()).max(0.0) * (1.0 - shown);
                (TSTransform::from_translation(vec2(away, 0.0)), 1.0)
            }
        }
    }

    fn move_shape(&self, it: &mut ClippedShape, now: f64, screen: Rect, change: TSTransform, shown: f32) {
        if is_backdrop(&it.shape, screen) {
            return fade(&mut it.shape, self.backdrop.value(now));
        }
        if shown < 1.0 {
            fade(&mut it.shape, shown);
        }
        if change != TSTransform::IDENTITY {
            it.clip_rect = match self.kind {
                Kind::Rise => it.clip_rect.intersect(self.bounds),
                _ => change.mul_rect(it.clip_rect),
            };
            it.transform_after_tessellation = change * it.transform_after_tessellation;
        }
    }
}

/// Moves what opened, and draws what closed a little longer. Called once at the end of each picture.
///
/// A web page lies above all that is drawn, with holes for menus. Something half transparent in such a hole would show
/// no page behind it, so over a page (`page` is its place) nothing moves.
pub fn layers(ctx: &Context, page: Option<Rect>) {
    let (now, screen, step) = ctx.input(|input| (input.time, input.content_rect(), f64::from(input.predicted_dt)));
    // The picture is seen one step from now, so the first one after a click already shows something.
    let seen = now + step.min(1.0 / 60.0);
    let moving = moving(ctx);
    let mut moving = moving.lock();
    let pressed = ctx.input(|input| {
        input.events.iter().rev().find_map(|event| match event {
            egui::Event::PointerButton { pos, pressed: true, .. } => Some(*pos),
            _ => None,
        })
    });
    if let Some(pos) = pressed {
        moving.pressed = Some((pos, now));
    }
    moving.values.retain(|_, (_, seen)| *seen >= now);
    let still = still(ctx);
    let media = Id::unique("enlarged");
    let known: Vec<LayerId> = ctx.memory(|memory| memory.layer_ids().collect());
    let known = known.into_iter().filter_map(|layer| match layer.order {
        Order::Foreground if layer.id == media => Some((layer, Kind::Media)),
        Order::Foreground => Some((layer, Kind::Popup)),
        Order::Tooltip => Some((layer, Kind::Tooltip)),
        _ => None,
    });
    let mut kinds: HashMap<LayerId, Kind> = known.collect();
    kinds.extend(loose());
    if let Some(layer) = moving.effort.take() {
        kinds.insert(layer, Kind::Effort);
    }
    let pressed = moving.pressed.filter(|(_, at)| now - at < 0.5).map(|(pos, _)| pos);
    let mut again = passed(ctx, &mut moving, now);
    let (ctx_window, scale) = (ctx.viewport_id(), ctx.pixels_per_point());
    let glass = crate::glass::Over::now(scale);
    // What is behind an open dialog has other colors after a change of the look, and all of them one picture later.
    let worn = crate::look::worn();
    if moving.worn.replace(worn).is_some_and(|before| before != worn) {
        moving.recolors = 2;
    }
    if moving.recolors > 0 {
        moving.recolors -= 1;
        eframe::egui_glow::blur::look_again();
        again = true;
    }
    ctx.graphics_mut(|graphics| {
        for (layer, kind) in kinds {
            let list = graphics.get(layer);
            let there = list.is_some_and(|list| list.all_entries().any(|it| is_there(&it.shape)));
            let over = |shapes: &[ClippedShape]| {
                page.is_some_and(|page| {
                    shapes.iter().any(|it| is_backdrop(&it.shape, screen)) || place(shapes, screen).intersects(page)
                })
            };
            if there {
                let new = !moving.layers.contains_key(&layer);
                let known = moving.layers.entry(layer).or_insert_with(|| Layer::new(kind, now));
                if new {
                    known.behind = Id::unique("behind").with((ctx_window, layer, now.to_bits())).value();
                }
                known.go(true, now);
                known.shapes = list.map(|list| list.all_entries().cloned().collect()).unwrap_or_default();
                if matches!(kind, Kind::Rise | Kind::SlideLeft) {
                    known.bounds = place(&known.shapes, screen);
                }
                if new {
                    let place = place(&known.shapes, screen);
                    let has_backdrop = known.shapes.iter().any(|it| is_backdrop(&it.shape, screen));
                    known.origin = match kind {
                        Kind::Toast => place.min,
                        // A menu grows out of the button that was pressed.
                        Kind::Popup if !has_backdrop && layer.order == Order::Foreground => {
                            pressed.map_or(place.center(), |at| place.clamp(at))
                        }
                        Kind::Popup if layer.order == Order::Tooltip => pos2(place.left(), place.center().y),
                        _ => place.center(),
                    };
                }
                if known.moves(now) && (still || over(&known.shapes)) {
                    (known.shown, known.backdrop) = (Glide::at(1.0), Glide::at(1.0));
                }
                let glass = if over(&known.shapes) { glass.solid() } else { glass };
                let list = graphics.entry(layer);
                let mut is_glass = false;
                for place in 0..list.next_idx().0 {
                    list.mutate_shape(ShapeIdx(place), |it| is_glass |= glass.glaze(&mut it.shape, known.behind));
                }
                if known.moves(now) {
                    again = true;
                    let (change, shown) = known.change(seen, screen, scale);
                    let list = graphics.entry(layer);
                    for place in 0..list.next_idx().0 {
                        list.mutate_shape(ShapeIdx(place), |it| known.move_shape(it, seen, screen, change, shown));
                    }
                }
                let dark = known.shapes.iter().position(|it| is_backdrop(&it.shape, screen));
                if let Some(dark) = dark.filter(|_| known.kind == Kind::Popup) {
                    let shown = known.backdrop.value(seen);
                    graphics
                        .entry(layer)
                        .mutate_shape(ShapeIdx(dark), |it| soften(&mut it.shape, screen, shown, known.behind));
                }
                if is_glass {
                    graphics.entry(layer).mutate_shape(ShapeIdx(0), |it| glass.first(&mut it.shape, known.behind));
                }
            } else if let Some(known) = moving.layers.get_mut(&layer) {
                if !known.closing {
                    known.go(false, now);
                }
                if !known.moves(now) || still || over(&known.shapes) {
                    moving.layers.remove(&layer);
                    continue;
                }
                again = true;
                let (change, shown) = known.change(seen, screen, scale);
                let list = graphics.entry(layer);
                let start = list.next_idx();
                let mut is_glass = false;
                for mut it in known.shapes.iter().cloned() {
                    is_glass |= glass.glaze(&mut it.shape, known.behind);
                    known.move_shape(&mut it, seen, screen, change, shown);
                    if known.kind == Kind::Popup && is_backdrop(&it.shape, screen) {
                        soften(&mut it.shape, screen, known.backdrop.value(seen), known.behind);
                    }
                    let place = list.add(it.clip_rect, it.shape);
                    list.mutate_shape(place, |added| {
                        added.transform_after_tessellation = it.transform_after_tessellation;
                    });
                }
                if is_glass {
                    list.mutate_shape(start, |it| glass.first(&mut it.shape, known.behind));
                }
            }
        }
    });
    drop(moving);
    if again {
        ctx.request_repaint();
    }
}

/// An arrow that turns by a quarter when its part opens. `open` is 1 when it points down, and 3 when it points up.
pub fn chevron(painter: &egui::Painter, center: Pos2, size: f32, color: egui::Color32, open: f32) {
    let font = egui::FontId::new(size, egui::FontFamily::Name("icons".into()));
    let galley = painter.layout_no_wrap(crate::theme::icons::CHEVRON_RIGHT.0.to_string(), font, color);
    let at: Pos2 = center - galley.size() / 2.0;
    if open <= 0.0 {
        painter.galley(at, galley, color);
    } else if open >= 3.0 {
        crate::theme::icons::CHEVRON_UP.draw(painter, center, size, color);
    } else if open == 1.0 {
        crate::theme::icons::CHEVRON_DOWN.draw(painter, center, size, color);
    } else {
        let angle = open * std::f32::consts::FRAC_PI_2;
        let half: Vec2 = galley.size() / 2.0;
        let corner = center - egui::emath::Rot2::from_angle(angle) * half;
        painter.add(epaint::TextShape::new(corner, galley, color).with_angle(angle));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, RawInput, ViewportId};
    use std::time::Duration;

    #[test]
    fn a_value_arrives_and_can_turn_around_halfway() {
        let mut glide = Glide::at(0.0);
        glide.go(1.0, FOLD, 10.0);
        assert_eq!(glide.value(10.0), 0.0);
        let half = glide.value(10.075);
        assert!(half > 0.6 && half < 0.8, "ease-out is past the middle after half of the time: {half}");
        glide.go(0.0, FOLD, 10.075);
        assert!((glide.value(10.075) - half).abs() < 1e-5, "it goes on from where it is");
        // The way back is shorter, and so is its time.
        assert!(glide.value(10.13) < half && glide.moves(10.13));
        assert!(!glide.moves(10.075 + 0.15 * f64::from(half) + 0.001));
        assert_eq!(glide.value(11.0), 0.0);
    }

    #[test]
    fn the_curves_are_those_of_css() {
        assert!((EASE.at(0.5) - 0.8024).abs() < 0.001);
        assert!((USUAL.at(0.5) - 0.7756).abs() < 0.002, "{}", USUAL.at(0.5));
        assert!((LINEAR.at(0.3) - 0.3).abs() < 0.001);
        assert_eq!((POPUP.at(0.0), POPUP.at(1.0)), (0.0, 1.0));
    }

    /// Draws one picture, and gives the shapes and whether another one is wanted at once.
    fn draw(ctx: &Context, time: f64, ui: impl FnMut(&mut Ui)) -> (Vec<ClippedShape>, bool) {
        let mut ui = ui;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            time: Some(time),
            ..RawInput::default()
        };
        let output = ctx.run_ui(input, |inside| {
            ui(inside);
            layers(inside.ctx(), None);
        });
        let mut output = output;
        output.textures_delta.clear();
        let wait = output.viewport_output[&ViewportId::ROOT].repaint_delay;
        (output.shapes, wait < Duration::from_millis(20))
    }

    #[test]
    fn a_dialog_grows_and_goes_and_then_nothing_is_drawn() {
        let ctx = Context::default();
        crate::theme::install(&ctx);
        let place = Rect::from_min_size(pos2(200.0, 200.0), vec2(400.0, 200.0));
        let dialog = |ui: &mut Ui| {
            egui::Modal::new(Id::unique("d")).frame(egui::Frame::NONE).show(ui.ctx(), |ui| {
                ui.allocate_exact_size(place.size(), egui::Sense::click());
                ui.painter().rect_filled(ui.min_rect(), 0.0, Color32::RED);
            });
        };
        let panel = |shapes: &[ClippedShape]| {
            shapes.iter().find_map(|it| match &it.shape {
                Shape::Rect(shape) if shape.fill.r() > 0 && shape.fill.g() == 0 => {
                    Some((it.transform_after_tessellation.scaling, shape.fill.a()))
                }
                _ => None,
            })
        };
        draw(&ctx, 0.0, |_| {});
        draw(&ctx, 0.99, dialog);
        draw(&ctx, 1.0, dialog);
        let (shapes, again) = draw(&ctx, 1.02, dialog);
        let (scale, alpha) = panel(&shapes).unwrap();
        assert!(again && scale > 0.97 && scale < 1.0 && alpha > 0 && alpha < 255, "{scale} {alpha}");
        draw(&ctx, 1.3, dialog);
        draw(&ctx, 1.35, dialog);
        let (shapes, again) = draw(&ctx, 1.4, dialog);
        assert_eq!((panel(&shapes), again), (Some((1.0, 255)), false));
        // It is closed, but still there for a moment. It takes no click, because it is only a picture.
        draw(&ctx, 2.0, |_| {});
        let (shapes, again) = draw(&ctx, 2.03, |_| {});
        let (scale, alpha) = panel(&shapes).unwrap();
        assert!(again && (0.99..1.0).contains(&scale) && alpha < 255, "{scale} {alpha}");
        assert_eq!(ctx.layer_id_at(place.center()).map(|layer| layer.order), Some(Order::Background));
        draw(&ctx, 2.3, |_| {});
        draw(&ctx, 2.35, |_| {});
        let (shapes, again) = draw(&ctx, 2.4, |_| {});
        assert_eq!((panel(&shapes), again), (None, false));
    }

    #[test]
    fn what_passes_fades_out_once_and_takes_no_clicks() {
        let ctx = Context::default();
        let (outer, inner) = (Id::unique("outer"), Id::unique("inner"));
        let place = Rect::from_min_size(pos2(10.0, 10.0), vec2(50.0, 50.0));
        let there = |ui: &mut Ui| {
            passing(ui, outer, (true, false), (FOLD, 0.0), |ui, _| {
                ui.painter().rect_filled(place, 0.0, Color32::RED);
                passing(ui, inner, (true, false), (FOLD, 0.0), |ui, _| {
                    ui.interact(place, inner, egui::Sense::click());
                    ui.painter().rect_filled(place, 0.0, Color32::GREEN);
                });
            });
        };
        let count = |shapes: &[ClippedShape]| {
            let alphas = shapes.iter().filter_map(|it| match &it.shape {
                Shape::Rect(shape) => Some(shape.fill.a()),
                _ => None,
            });
            alphas.collect::<Vec<_>>()
        };
        draw(&ctx, 0.9, |_| {});
        let (shapes, again) = draw(&ctx, 1.0, there);
        assert!(again && count(&shapes).iter().all(|alpha| *alpha < 200), "{:?}", count(&shapes));
        for time in [1.3, 1.4, 1.5] {
            draw(&ctx, time, there);
        }
        assert_eq!(count(&draw(&ctx, 1.6, there).0), [255, 255]);
        // Not drawn any more: one picture of both, paler each time, and then nothing.
        let first = count(&draw(&ctx, 2.0, |_| {}).0);
        let second = count(&draw(&ctx, 2.06, |_| {}).0);
        assert_eq!((first.len(), second.len()), (2, 2));
        assert!(second[0] < first[0] && second[0] > 0, "{first:?} {second:?}");
        assert!(ctx.read_response(inner).is_none());
        for time in [2.3, 2.4, 2.5] {
            draw(&ctx, time, |_| {});
        }
        let (shapes, again) = draw(&ctx, 2.6, |_| {});
        assert!(count(&shapes).is_empty() && !again);
    }

    #[test]
    fn an_arrow_that_rests_at_nothing_turns_when_it_opens() {
        let ctx = Context::default();
        let mut turned = 0.0;
        for (time, open) in [(0.0, 0.0), (0.5, 0.0), (1.0, 1.0), (1.07, 1.0)] {
            draw(&ctx, time, |ui| turned = toward(ui.ctx(), Id::unique("a"), open, FOLD));
        }
        assert!(turned > 0.3 && turned < 0.9, "{turned}");
    }

    #[test]
    fn a_value_at_rest_asks_for_no_picture() {
        let ctx = Context::default();
        let id = Id::unique("v");
        let mut seen = Vec::new();
        // egui draws one more picture after each that was asked for.
        for (time, on) in [
            (0.0, false),
            (0.5, false),
            (0.9, false),
            (1.0, true),
            (1.05, true),
            (1.2, true),
            (1.3, true),
            (2.0, false),
            (2.05, true),
            (3.0, true),
            (3.1, true),
        ] {
            let mut value = 0.0;
            let (_, again) = draw(&ctx, time, |ui| value = shows(ui.ctx(), id, on, COLORS));
            seen.push((value, again));
        }
        assert_eq!((seen[2], seen[3]), ((0.0, false), (0.0, true)));
        assert!(seen[4].0 > 0.0 && seen[4].0 < 1.0 && seen[4].1);
        assert_eq!((seen[5].0, seen[6]), (1.0, (1.0, false)));
        assert!(seen[8].0 < 1.0 && seen[8].1);
        assert_eq!(seen[10], (1.0, false));
    }

    #[test]
    fn the_slash_menu_animates_in_and_out() {
        let ctx = Context::default();
        let menu_layer = LayerId::new(Order::Foreground, Id::unique("menu"));
        let place = Rect::from_min_size(pos2(100.0, 200.0), vec2(300.0, 120.0));
        let show_menu = |ui: &mut Ui| {
            let mut child = ui.new_child(egui::UiBuilder::new().layer_id(menu_layer).max_rect(place));
            child.set_clip_rect(place);
            child.painter().rect_filled(place, 12.0, Color32::RED);
        };
        let panel = |shapes: &[ClippedShape]| {
            shapes.iter().find_map(|it| match &it.shape {
                Shape::Rect(rect) if rect.rect == place => {
                    let shift = it.transform_after_tessellation;
                    Some((shift.translation.y, shift.scaling, it.clip_rect.bottom(), rect.fill.a()))
                }
                _ => None,
            })
        };
        draw(&ctx, 0.0, |_| {});
        draw(&ctx, 1.0, show_menu);
        let (shapes, again) = draw(&ctx, 1.02, show_menu);
        let (down, scale, bottom, alpha) = panel(&shapes).unwrap();
        assert!(
            again && down > 0.0 && down < place.height() && scale == 1.0 && bottom <= place.bottom() && alpha > 0,
            "{down} {scale} {bottom} {alpha}"
        );
        draw(&ctx, 1.15, show_menu);
        let (shapes, again) = draw(&ctx, 1.2, show_menu);
        assert_eq!((panel(&shapes), again), (Some((0.0, 1.0, place.bottom(), 255)), false));
        draw(&ctx, 2.0, |_| {});
        let (shapes, again) = draw(&ctx, 2.02, |_| {});
        let (down, scale, bottom, alpha) = panel(&shapes).unwrap();
        assert!(
            again && down > 0.0 && down < place.height() && scale == 1.0 && bottom <= place.bottom() && alpha < 255,
            "{down} {scale} {bottom} {alpha}"
        );
        draw(&ctx, 2.12, |_| {});
        let (shapes, again) = draw(&ctx, 2.16, |_| {});
        assert_eq!((panel(&shapes), again), (None, false));
    }

    #[test]
    fn bottom_left_notices_slide_in_and_back_to_the_left() {
        let ctx = Context::default();
        let notice_layer = LayerId::new(Order::Foreground, Id::unique("notice"));
        let place = Rect::from_min_size(pos2(10.0, 500.0), vec2(200.0, 40.0));
        let show = |ui: &mut Ui| {
            ui.ctx().layer_painter(notice_layer).rect_filled(place, 12.0, Color32::RED);
        };
        let panel = |shapes: &[ClippedShape]| {
            shapes.iter().find_map(|it| match &it.shape {
                Shape::Rect(rect) if rect.rect == place => {
                    Some((it.transform_after_tessellation.translation.x, rect.fill.a()))
                }
                _ => None,
            })
        };
        draw(&ctx, 0.0, |_| {});
        draw(&ctx, 1.0, show);
        let (shapes, again) = draw(&ctx, 1.04, show);
        let (shift, alpha) = panel(&shapes).unwrap();
        assert!(again && shift < 0.0 && shift > -place.right() && alpha == 255, "{shift} {alpha}");
        draw(&ctx, 1.25, show);
        let (shapes, again) = draw(&ctx, 1.3, show);
        assert_eq!((panel(&shapes), again), (Some((0.0, 255)), false));
        draw(&ctx, 2.0, |_| {});
        let (shapes, again) = draw(&ctx, 2.04, |_| {});
        let (shift, alpha) = panel(&shapes).unwrap();
        assert!(again && shift < 0.0 && shift > -place.right() && alpha == 255, "{shift} {alpha}");
        draw(&ctx, 2.25, |_| {});
        let (shapes, again) = draw(&ctx, 2.3, |_| {});
        assert_eq!((panel(&shapes), again), (None, false));
    }
}
