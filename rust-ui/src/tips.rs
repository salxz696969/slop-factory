//! A card above the message box with a tip, such as the keys of something that is often done with the mouse.
//! The server counts (`rust/src/tips.rs`); here one is chosen, shown, and put away for good.

use crate::app::App;
use crate::composer::PLACE_FOR_TIP;
use crate::log::Answer;
use crate::reader::Hint;
use crate::theme::{self, icons, tint, xs};
use eframe::egui::{self, Rect, Sense, Ui, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use slop_factory_server::tips::{COMMANDS, LEARNED, find};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

const FILE: &str = "tips.json";
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
/// The counts are asked for this often.
const LOOK: i64 = HOUR;
/// Another tip comes no sooner than this after the last one, so at most four in a day.
const REST: i64 = 6 * HOUR;
/// One about something that was never used comes less often.
const REST_UNUSED: i64 = 48 * HOUR;
/// So often without its keys, a command is worth a tip.
const OFTEN: u64 = 5;
/// Without so many commands in the log nobody knows yet what is not used.
const KNOWN: u64 = 30;
/// So long after a reply it may still be read, and after typing somebody still thinks.
const READING: i64 = 2 * MINUTE;
const TYPING: i64 = 10_000;

/// The card has the gray, the line and the corners of the menus (`theme::float`), but no shadow.
const HIGH: f32 = 34.0;
const CORNER: f32 = 12.0;
/// Between the card and the message box, and between the bulb and the words.
const GAP: f32 = 8.0;
/// Before and behind the keys.
const AROUND_KEYS: f32 = 10.0;
/// A key as in the command palette, see `palette::key_cap`, which cannot fade.
const CAP: f32 = 20.0;
const BETWEEN_CAPS: f32 = 4.0;
const BULB: f32 = 14.0;
const CROSS: f32 = 22.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Tip {
    command: String,
    /// Why, in the words of the app or of the model.
    #[serde(default)]
    reason: String,
    /// How often its keys were used since it is there.
    #[serde(default)]
    used: u64,
}

/// What stays between two starts, in a file beside the window's own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    off: bool,
    shown: Option<Tip>,
    /// Commands whose tip never comes back.
    gone: BTreeSet<String>,
    /// When each one came last.
    shown_at: BTreeMap<String, i64>,
    changed_at: i64,
    unused_at: i64,
}

/// All windows have the same tip.
#[derive(Clone, Default)]
pub struct Shared(Arc<Mutex<Kept>>);

impl Shared {
    pub fn read(folder: &Path) -> Self {
        let text = std::fs::read_to_string(folder.join(FILE)).unwrap_or_default();
        Shared(Arc::new(Mutex::new(serde_json::from_str(&text).unwrap_or_default())))
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(|held| held.into_inner())
    }

    fn change(&self, folder: &Path, change: impl FnOnce(&mut Kept)) {
        let mut kept = self.kept();
        let before = kept.clone();
        change(&mut kept);
        if *kept != before && !folder.as_os_str().is_empty() {
            let text = serde_json::to_string_pretty(&*kept).unwrap_or_default();
            let _ = crate::stored::replace(&folder.join(FILE), &text);
        }
    }
}

/// The tips of one window.
#[derive(Default)]
pub struct Tips {
    pub shared: Shared,
    /// What the server said last.
    facts: Option<Value>,
    asked_at: Option<i64>,
    /// What the line showed last, so that it can fade.
    drawn: Option<Tip>,
    /// A click on the tip, which counts in the next picture: a menu that opens now would close with the click.
    wish: Option<String>,
}

/// The tip that is worth most now, and whether it is about something that was never used.
fn choose(facts: &Value, kept: &Kept, has_keys: impl Fn(&str) -> bool, now: i64) -> Option<(Tip, bool)> {
    let count = |command: &str, name: &str| facts["counts"][command][name].as_u64().unwrap_or(0);
    let open = |command: &str| !kept.gone.contains(command) && count(command, "keys") < LEARNED;
    let tip = |command: &str, reason: String| Tip { command: command.to_owned(), reason, used: 0 };
    let by_mouse = COMMANDS.iter().filter(|known| open(known.id) && has_keys(known.id));
    let by_mouse = by_mouse.map(|known| (count(known.id, "clicks"), count(known.id, "keys"), known.id));
    let by_mouse = by_mouse.filter(|(clicks, keys, _)| *clicks >= OFTEN && keys * 3 <= *clicks);
    let mut by_mouse: Vec<_> = by_mouse.collect();
    by_mouse.sort_by_key(|(clicks, ..)| std::cmp::Reverse(*clicks));
    let by_mouse = by_mouse.into_iter().map(|(clicks, _, id)| tip(id, format!("{clicks} times with the mouse lately")));
    let suggested = facts["suggested"].as_array().into_iter().flatten().filter_map(|one| {
        let known = one["command"].as_str().and_then(find).filter(|known| open(known.id))?;
        let fits = has_keys(known.id) || (known.useful && facts["counts"][known.id].is_null());
        fits.then(|| tip(known.id, one["reason"].as_str().unwrap_or_default().to_owned()))
    });
    // They take turns: the one that was shown the longest time ago, and the most used one of those.
    let mut all: Vec<Tip> = by_mouse.chain(suggested).collect();
    all.sort_by_key(|tip| kept.shown_at.get(&tip.command).copied().unwrap_or(0));
    if let Some(tip) = all.into_iter().next() {
        return Some((tip, false));
    }
    let all = facts["counts"].as_object()?.values();
    let all: u64 = all.flat_map(|one| [one["clicks"].as_u64(), one["keys"].as_u64()]).flatten().sum();
    if all < KNOWN || now - kept.unused_at < REST_UNUSED {
        return None;
    }
    let unused = COMMANDS.iter().find(|known| known.useful && open(known.id) && facts["counts"][known.id].is_null())?;
    Some((tip(unused.id, "you have not used this yet".into()), true))
}

impl App {
    /// The keys of a command as the person has them now.
    pub fn keys_for(&self, command: &str) -> String {
        self.shortcuts.label(command)
    }

    /// The room that the line has above the message box, also while it is empty, so that nothing jumps.
    pub fn tip_room(&self, area: Rect) -> f32 {
        let small = area.width() < 380.0 || area.height() < 420.0;
        if self.is_side || small || self.tips.shared.kept().off { 0.0 } else { PLACE_FOR_TIP }
    }

    /// Asks for the counts now and then, and takes another tip in a quiet moment.
    pub fn keep_tips(&mut self, ui: &Ui) {
        if let Some(command) = self.tips.wish.take() {
            self.do_tip(ui, &command);
        }
        if self.is_side || self.tips.shared.kept().off {
            return;
        }
        let waited = self.tips.asked_at.is_none_or(|at| self.now - at > LOOK || at > self.now);
        if self.connected && waited {
            self.tips.asked_at = Some(self.now);
            let keys = COMMANDS.iter().map(|known| (known.id, self.keys_for(known.id)));
            let keys: serde_json::Map<String, Value> =
                keys.filter(|(_, keys)| !keys.is_empty()).map(|(id, keys)| (id.to_owned(), keys.into())).collect();
            // What was done until now counts too. Only the first window lets the model be asked.
            self.send_log();
            let body = json!({ "op": "tips", "ask": !self.is_guest, "keys": keys });
            self.post_activity(body, |outcome| Some(Answer::Tips(outcome)));
        }
        if self.is_calm() {
            self.take_tip();
        }
    }

    pub fn hear_tips(&mut self, outcome: Result<Value, String>) {
        // Another server may not know this, and then there are no tips.
        if let Ok(facts) = outcome {
            self.tips.facts = Some(facts);
        }
    }

    /// Nobody types or reads a reply that just came.
    fn is_calm(&self) -> bool {
        let done = self.open_thread().and_then(|thread| thread.latest_run_completed_at).unwrap_or(0);
        !self.has_text()
            && !self.ui_busy()
            && self.now - done > READING
            && self.now - self.keyboard.typed_at > TYPING
            && !self.gives_way()
    }

    /// Something that matters more is above the box, or in it.
    fn gives_way(&self) -> bool {
        self.has_files() || self.conversation.open_request().is_some() || !self.conversation.queued().is_empty()
    }

    fn take_tip(&mut self) {
        let Some(facts) = &self.tips.facts else { return };
        let kept = self.tips.shared.kept().clone();
        // A clock that was wrong before must not stop this for ever.
        if (0..REST).contains(&(self.now - kept.changed_at)) {
            return;
        }
        let Some((tip, unused)) = choose(facts, &kept, |command| !self.keys_for(command).is_empty(), self.now) else {
            return;
        };
        let now = self.now;
        self.tips.shared.change(&self.stored.folder, |kept| {
            kept.shown_at.insert(tip.command.clone(), now);
            kept.changed_at = now;
            // The same one stays as it is.
            if kept.shown.as_ref().is_some_and(|shown| shown.command == tip.command) {
                return;
            }
            kept.shown = Some(tip);
            if unused {
                kept.unused_at = now;
            }
        });
    }

    /// The person used the keys of a command. After a few times its tip is not needed any more.
    pub fn count_for_tip(&mut self, command: &str) {
        self.tips.shared.change(&self.stored.folder, |kept| {
            let Some(tip) = kept.shown.as_mut().filter(|tip| tip.command == command) else { return };
            tip.used += 1;
            if tip.used >= LEARNED {
                kept.gone.insert(command.to_owned());
                kept.shown = None;
            }
        });
    }

    pub fn toggle_tips(&mut self) {
        self.tips.shared.change(&self.stored.folder, |kept| kept.off = !kept.off);
        let off = self.tips.shared.kept().off;
        self.say(if off { "Tips are off. The command palette turns them on again." } else { "Tips are on." });
    }

    pub fn has_tips(&self) -> bool {
        !self.tips.shared.kept().off
    }

    /// Does what the tip is about, or says how when that would send, stop, close or change something.
    fn do_tip(&mut self, ui: &Ui, command: &str) {
        let Some(known) = find(command) else { return };
        let keys = self.keys_for(command);
        self.log_command("tip.open", None);
        if known.harmless && self.run_command(ui, command) {
            return;
        }
        self.composer.focus = true;
        self.say(match command {
            "side-chat" => "Write /btw and a question in the message box. The answer comes beside this chat.".into(),
            _ if keys.is_empty() => format!("{}.", known.name),
            _ => format!("{}: {keys}.", known.name),
        });
    }

    /// The upper edge of the tip, or that of the message box when there is none.
    pub fn tip_top(&self, frame: Rect) -> f32 {
        if self.tips.drawn.is_some() { frame.top() - GAP - HIGH } else { frame.top() }
    }

    /// The line above the message box, whose top is that of `frame`.
    pub fn tip_line(&mut self, ui: &mut Ui, frame: Rect, covered: bool) {
        let now = self.tips.shared.kept().shown.clone().filter(|_| !covered && !self.gives_way());
        let id = ui.scope_id().with("tip");
        // The old one fades before the new one comes.
        let same = now.is_some() && self.tips.drawn == now;
        let shown = crate::motion::shows(ui.ctx(), id, same, crate::motion::COLORS);
        if shown <= 0.0 && !same {
            self.tips.drawn = now;
            if self.tips.drawn.is_some() {
                ui.ctx().request_repaint();
            }
        }
        let Some(tip) = self.tips.drawn.clone().filter(|_| shown > 0.0) else { return };
        let Some(known) = find(&tip.command) else { return };
        let keys = if tip.command == "side-chat" { "/btw".into() } else { self.keys_for(&tip.command) };
        let painter = ui.painter().clone();
        let color = |color, part: f32| tint(color, shown * part);
        // As wide as the box, with the cross at its end.
        let card = Rect::from_min_size(pos2(frame.left(), frame.top() - GAP - HIGH), vec2(frame.width(), HIGH));
        let middle = card.center().y;
        let cross = Rect::from_center_size(pos2(card.right() - 17.0, middle), Vec2::splat(CROSS));
        let left = card.left() + CORNER + BULB + GAP;
        // Where the words end at the latest, because the cross stands behind them.
        let most = cross.left() - GAP;
        let caps = crate::keys::caps(&keys).into_iter();
        let caps: Vec<_> =
            caps.map(|key| xs(color(theme::muted(), 1.0)).weight(500.0).lay(&painter, key, 80.0)).collect();
        let wide = |cap: &egui::Galley| (cap.size().x + 8.0).max(CAP);
        let all_caps: f32 = caps.iter().map(|cap| wide(cap) + BETWEEN_CAPS).sum();
        let chip = if caps.is_empty() { 0.0 } else { AROUND_KEYS + all_caps - BETWEEN_CAPS };
        // The keys say more than the end of a long name.
        let name =
            xs(color(theme::text(), 1.0)).weight(500.0).lay(&painter, known.name, (most - left - chip).max(20.0));
        let after = left + name.size().x + chip;
        // Without room for the reason there is none.
        let reason = xs(color(theme::muted(), 1.0)).lay(&painter, &tip.reason, 600.0);
        let reason =
            Some(reason).filter(|words| !tip.reason.is_empty() && after + AROUND_KEYS + words.size().x <= most);
        let clipped = name.elided
            || caps.iter().any(|cap| cap.elided)
            || after > most
            || (!tip.reason.is_empty() && reason.as_ref().is_none_or(|words| words.elided));
        // It never takes the keyboard, not even with Tab.
        let response = ui.interact(card, id.with(&tip.command), Sense::CLICK);
        let near = crate::motion::lit(ui, &response, same && response.hovered());
        theme::fill(&painter, card, CORNER, color(theme::popup(), 1.0));
        theme::fill(&painter, card, CORNER, color(theme::hover(), near * 0.6));
        theme::outline(&painter, card, CORNER, color(theme::popup_line(), 1.0));

        let bulb = pos2(card.left() + CORNER + BULB / 2.0, middle);
        icons::LIGHTBULB.draw(&painter, bulb, BULB, color(theme::info_text(), 1.0));
        let at = |left: f32, words: &egui::Galley| pos2(left, middle - words.size().y / 2.0);
        let mut cap_left = left + name.size().x + AROUND_KEYS;
        for cap in caps {
            let place = Rect::from_min_size(pos2(cap_left, middle - CAP / 2.0), vec2(wide(&cap), CAP));
            theme::fill(&painter, place, 4.0, color(theme::text(), 0.07));
            painter.galley(place.center() - cap.size() / 2.0, cap, theme::muted());
            cap_left = place.right() + BETWEEN_CAPS;
        }
        painter.galley(at(left, &name), name, theme::text());
        if let Some(reason) = reason {
            painter.galley(at(after + AROUND_KEYS, &reason), reason, theme::muted());
        }
        let away = ui.interact(cross, id.with(("away", &tip.command)), Sense::CLICK);
        let over = crate::motion::lit(ui, &away, same && away.hovered());
        theme::fill(&painter, cross, 6.0, color(theme::hover(), over));
        icons::X.draw(
            &painter,
            cross.center(),
            14.0,
            color(crate::motion::blend(theme::muted(), theme::text(), over), 1.0),
        );
        crate::keyboard::named(ui, &response, &format!("Tip: {}", known.name));
        crate::keyboard::named(ui, &away, "Do not show this tip again");
        if !same {
            return;
        }
        let response = if clipped && !away.hovered() {
            response.on_hover_ui(|ui| {
                ui.label(egui::RichText::new(known.name).strong());
                if !keys.is_empty() {
                    ui.label(keys.as_str());
                }
                if !tip.reason.is_empty() {
                    ui.label(tip.reason.as_str());
                }
            })
        } else {
            response
        };
        if away.on_hover_cursor(egui::CursorIcon::PointingHand).hint("Do not show this tip again").clicked() {
            let now = self.now;
            self.tips.shared.change(&self.stored.folder, |kept| {
                kept.gone.insert(tip.command.clone());
                (kept.shown, kept.changed_at) = (None, now);
            });
            self.composer.focus = true;
        } else if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.tips.wish = Some(tip.command);
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake::window;
    use eframe::egui::{Event, Key, Modifiers, PointerButton, RawInput, Shape};

    const SIZE: egui::Vec2 = vec2(1400.0, 900.0);
    const NOON: i64 = 1_800_000_000_000;

    fn draw_in(app: &mut App, size: egui::Vec2, events: Vec<Event>) -> Vec<Shape> {
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, size));
        let time = Some(ctx.input(|input| input.time) + 0.2);
        let mut output = ctx.run_ui(RawInput { screen_rect, time, events, ..RawInput::default() }, |ui| app.window(ui));
        output.textures_delta.clear();
        output.shapes.into_iter().map(|clipped| clipped.shape).collect()
    }

    /// Long enough for the line to fade in or out.
    fn draw(app: &mut App) -> Vec<Shape> {
        (0..4).for_each(|_| drop(draw_in(app, SIZE, Vec::new())));
        draw_in(app, SIZE, Vec::new())
    }

    fn place_of(shapes: &[Shape], words: &str) -> Option<egui::Pos2> {
        shapes.iter().find_map(|shape| match shape {
            Shape::Text(text) if text.galley.text() == words => Some(text.visual_bounding_rect().center()),
            _ => None,
        })
    }

    fn click(app: &mut App, pos: egui::Pos2) {
        let press =
            |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for events in [vec![Event::PointerMoved(pos)], vec![press(true)], vec![press(false)], Vec::new()] {
            draw_in(app, SIZE, events);
        }
    }

    fn facts(counts: Value, suggested: Value) -> Value {
        json!({ "counts": counts, "suggested": suggested })
    }

    /// A window with a tip about the terminal.
    fn with_tip() -> (App, crate::app::fake::Wire) {
        let (mut app, wire) = window();
        app.tips.facts = Some(facts(json!({ "terminal.toggle": { "clicks": 14, "keys": 1 } }), json!([])));
        draw(&mut app);
        (app, wire)
    }

    fn shown(app: &App) -> Option<String> {
        app.tips.shared.kept().shown.as_ref().map(|tip| tip.command.clone())
    }

    #[test]
    fn a_strip_on_the_box_takes_the_room_of_the_tip_without_a_jump() {
        let (mut app, _wire) = with_tip();
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0));
        let room = |app: &mut App, time: f64| {
            let input = egui::RawInput { screen_rect: Some(area), time: Some(time), ..Default::default() };
            let mut room = 0.0;
            app.ctx.clone().run_ui(input, |ui| room = app.composer(ui, area)).textures_delta.clear();
            room
        };
        let start = app.ctx.input(|input| input.time) + 1.0;
        let before = (0..5).map(|step| room(&mut app, start + f64::from(step))).last().unwrap();
        let key = app.draft_key();
        app.stored.replies.insert(key, json!({ "label": "Words", "itemId": "x" }));
        let rooms: Vec<f32> = (0..20).map(|step| room(&mut app, start + 5.0 + f64::from(step) * 0.016)).collect();
        assert_eq!(rooms[19] - before, crate::replies::STRIP - PLACE_FOR_TIP);
        assert!(rooms.windows(2).all(|two| (two[1] - two[0]).abs() < 4.0), "{before} {rooms:?}");
    }

    #[test]
    fn it_is_as_wide_as_the_message_box_and_above_it() {
        for (size, view, new) in [
            (SIZE, false, false),
            (SIZE, true, false),
            (SIZE, false, true),
            (vec2(1000.0, 700.0), true, false),
            (vec2(700.0, 620.0), false, true),
            (vec2(500.0, 620.0), false, false),
        ] {
            let (mut app, _wire) = with_tip();
            if view {
                app.open_view(crate::viewers::View::Files);
            }
            if new {
                app.show_draft();
            }
            (0..12).for_each(|_| drop(draw_in(&mut app, size, Vec::new())));
            let shapes = draw_in(&mut app, size, Vec::new());
            let cards = shapes.iter().filter_map(|shape| match shape {
                Shape::Rect(it) if it.fill == theme::popup() => Some(it.rect),
                _ => None,
            });
            let cards: Vec<Rect> = cards.collect();
            let place = app.composer.place.unwrap();
            assert_eq!(cards.len(), 1, "{size} {view} {new}");
            assert_eq!((cards[0].left(), cards[0].right()), (place.left(), place.right()), "{size} {view} {new}");
            assert_eq!((cards[0].height(), cards[0].bottom()), (HIGH, place.top() - GAP));
        }
    }

    #[test]
    fn what_is_often_done_with_the_mouse_gives_a_tip_with_the_present_keys() {
        let (mut app, _wire) = with_tip();
        let shapes = draw(&mut app);
        for words in ["Show or hide the terminal", "Ctrl", "J", "14 times with the mouse lately"] {
            assert!(place_of(&shapes, words).is_some(), "{words}");
        }
        app.shortcuts.learn(&json!([{ "command": "terminal.toggle", "shortcut": { "key": "y", "ctrlKey": true } }]));
        assert!(place_of(&draw(&mut app), "Y").is_some());
    }

    #[test]
    fn a_tip_is_chosen_from_counts_then_from_the_model_then_from_what_is_new() {
        let kept = Kept::default();
        let pick = |facts: Value, kept: &Kept, keys: bool| {
            choose(&facts, kept, |_| keys, NOON).map(|(tip, unused)| (tip.command, unused))
        };
        let often = json!({ "diff.toggle": { "clicks": 6, "keys": 2 }, "chat.new": { "clicks": 9, "keys": 0 } });
        assert_eq!(pick(facts(often.clone(), json!([])), &kept, true), Some(("chat.new".into(), false)));
        // Without keys there is no tip about them.
        assert_eq!(pick(facts(often.clone(), json!([])), &kept, false), None);
        let turns = Kept { shown_at: [("chat.new".to_owned(), 5)].into(), ..Kept::default() };
        assert_eq!(pick(facts(often, json!([])), &turns, true), Some(("diff.toggle".into(), false)));
        let few = json!({ "diff.toggle": { "clicks": 4, "keys": 0 }, "chat.new": { "clicks": 20, "keys": 30 } });
        let model = json!([{ "command": "made.up", "reason": "x" }, { "command": "chat.new", "reason": "x" }, { "command": "diff.toggle", "reason": "why" }]);
        assert_eq!(pick(facts(few.clone(), model), &kept, true), Some(("diff.toggle".into(), false)));
        let unused = pick(facts(few.clone(), json!([])), &kept, true);
        assert_eq!(unused, Some(("commandPalette.toggle".into(), true)));
        let soon = Kept { unused_at: NOON - HOUR, ..Kept::default() };
        assert_eq!(pick(facts(few, json!([])), &soon, true), None);
        assert_eq!(pick(facts(json!({ "diff.toggle": { "clicks": 4, "keys": 0 } }), json!([])), &kept, true), None);
        assert_eq!(pick(json!("damaged"), &kept, true), None);
    }

    #[test]
    fn a_tip_that_was_put_away_never_comes_back_also_after_a_restart() {
        let folder = std::env::temp_dir().join(format!("slop-tips-{}", crate::app::new_id()));
        let (mut app, _wire) = with_tip();
        app.stored.folder.clone_from(&folder);
        let shapes = draw(&mut app);
        let reason = shapes.iter().find_map(|shape| match shape {
            Shape::Text(text) if text.galley.text().starts_with("14 times") => Some(text.visual_bounding_rect()),
            _ => None,
        });
        // The cross stands at the end of the box.
        let end = app.composer.place.unwrap().right();
        click(&mut app, pos2(end - 17.0, reason.unwrap().center().y));
        assert_eq!(shown(&app), None);
        let again = Shared::read(&folder);
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(again.kept().gone.contains("terminal.toggle"));
        app.tips.shared = again;
        app.now += 100 * HOUR;
        app.take_tip();
        assert_eq!(shown(&app), None);
    }

    #[test]
    fn a_shortcut_that_was_used_a_few_times_needs_no_tip() {
        let (mut app, _wire) = with_tip();
        app.log_command("terminal.toggle", None);
        app.log_command("diff.toggle", Some("Ctrl+D"));
        (0..2).for_each(|_| app.log_command("terminal.toggle", Some("Ctrl+J")));
        assert!(shown(&app).is_some());
        app.log_command("terminal.toggle", Some("Ctrl+J"));
        assert_eq!(shown(&app), None);
        app.now += 100 * HOUR;
        app.take_tip();
        assert_eq!(shown(&app), None);
    }

    #[test]
    fn a_click_does_what_is_harmless_and_explains_the_rest() {
        let (mut app, _wire) = with_tip();
        let shapes = draw(&mut app);
        click(&mut app, place_of(&shapes, "Show or hide the terminal").unwrap());
        assert!(app.terminals.shown);
        let (mut app, mut wire) = window();
        app.tips.facts = Some(facts(json!({ "thread.settle": { "clicks": 14, "keys": 0 } }), json!([])));
        let shapes = draw(&mut app);
        click(&mut app, place_of(&shapes, "Move the open thread to Archive").unwrap());
        assert_eq!(app.notice.as_ref().unwrap().0, "Move the open thread to Archive: Ctrl+Shift+S.");
        assert!(!wire.has_asked("orchestration.dispatchCommand", "thread.settle"));
        // None of the harmless ones sends, stops, deletes or closes.
        let not = ["thread.stop", "thread.settle", "thread.steerQueuedMessage", "project.close", "rightPanel.close"];
        assert!(not.iter().all(|command| find(command).is_some_and(|known| !known.harmless)));
    }

    #[test]
    fn nothing_jumps_and_nothing_comes_while_somebody_types() {
        let (mut app, _wire) = window();
        let ctx = app.ctx.clone();
        let boxed = |app: &mut App| {
            draw(app);
            (app.room, ctx.read_response(app.message_box()).unwrap().rect)
        };
        let before = boxed(&mut app);
        app.tips.facts = Some(facts(json!({ "terminal.toggle": { "clicks": 14, "keys": 1 } }), json!([])));
        app.stored.set_draft("a", "words".into());
        draw(&mut app);
        assert_eq!(shown(&app), None);
        app.stored.set_draft("a", String::new());
        assert_eq!(boxed(&mut app), before);
        assert!(shown(&app).is_some());
        // It never has the keyboard, not even with Tab.
        let tip = place_of(&draw(&mut app), "Show or hide the terminal").unwrap();
        let mut stops = BTreeSet::new();
        for _ in 0..40 {
            let modifiers = Modifiers::NONE;
            let key = Event::Key { key: Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers };
            draw_in(&mut app, SIZE, vec![key]);
            let focused = ctx.memory(|memory| memory.focused()).and_then(|id| ctx.read_response(id));
            stops.extend(focused.as_ref().map(|it| format!("{:?}", it.id)));
            assert!(focused.is_none_or(|it| !it.rect.contains(tip)));
        }
        assert!(stops.len() > 3, "Tab goes somewhere: {stops:?}");
    }

    #[test]
    fn another_tip_comes_only_after_hours() {
        let (mut app, _wire) = with_tip();
        let counts =
            json!({ "terminal.toggle": { "clicks": 14, "keys": 1 }, "diff.toggle": { "clicks": 12, "keys": 0 } });
        app.tips.facts = Some(facts(counts, json!([])));
        app.now += REST - 1000;
        app.take_tip();
        assert_eq!(shown(&app).as_deref(), Some("terminal.toggle"));
        app.now += 2000;
        app.take_tip();
        assert_eq!(shown(&app).as_deref(), Some("diff.toggle"));
    }

    #[test]
    fn it_gives_way_to_a_small_window_and_can_be_switched_off() {
        let (mut app, _wire) = with_tip();
        let words = "Show or hide the terminal";
        let area = |width, height| Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height));
        assert_eq!((app.tip_room(area(900.0, 700.0)), app.tip_room(area(900.0, 400.0))), (PLACE_FOR_TIP, 0.0));
        assert_eq!(app.tip_room(area(300.0, 700.0)), 0.0);
        app.toggle_tips();
        assert_eq!((place_of(&draw(&mut app), words), app.tip_room(area(900.0, 700.0))), (None, 0.0));
        app.toggle_tips();
        assert!(place_of(&draw(&mut app), words).is_some());
        app.is_side = true;
        assert_eq!(app.tip_room(area(900.0, 700.0)), 0.0);
    }
}
