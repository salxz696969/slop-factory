//! The order in which accounts take over from each other: a group for each provider with its accounts, and how a
//! group or an account is dragged to another place. The settings and the usage page both show it.
//!
//! What is kept is the flat list `accountPriority`, one group after another, because the server and the phone read it.

use crate::app::App;
use crate::model::ModelSelection;
use crate::motion;
use crate::new_account::AGENTS;
use eframe::egui::{self, Id, Key, Modifiers, Rect, Response, Sense, Ui};
use serde_json::{Value, json};

/// The page scrolls when something is held this close to its edge.
const EDGE: f32 = 36.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    /// Its line in the order. Without one the account stands dimmed at the end of its group.
    pub choice: Option<ModelSelection>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub driver: String,
    pub entries: Vec<Entry>,
}

impl Group {
    /// How many of its accounts are in the order. They come first.
    pub fn ranked(&self) -> usize {
        self.entries.iter().filter(|entry| entry.choice.is_some()).count()
    }

    pub fn name(&self) -> &str {
        AGENTS.iter().find(|(driver, _)| *driver == self.driver).map_or(&*self.driver, |(_, name)| name)
    }
}

/// What can be dragged: a group by its provider, or an account.
#[derive(Clone, Debug, PartialEq, Hash)]
pub enum What {
    Group(String),
    Account(String),
}

/// What the mouse holds.
pub struct Held {
    what: What,
    /// How far the mouse is below its upper edge.
    grab: f32,
    /// Where it goes when it is let go: the number among its neighbours.
    place: usize,
}

/// Where a head or an account is drawn.
#[derive(Clone, Debug)]
pub struct Placed {
    pub what: What,
    pub rect: Rect,
    /// Its number in the order, from 1.
    pub rank: Option<usize>,
    pub held: bool,
}

pub fn list(settings: &Value) -> Vec<ModelSelection> {
    let all = settings["accountPriority"].as_array().into_iter().flatten();
    all.filter_map(|one| serde_json::from_value(one.clone()).ok()).collect()
}

/// The accounts in their groups. Groups stand where their provider comes first in the order, and those without an
/// account in it at the end.
pub fn groups(settings: &Value, providers: &[Value]) -> Vec<Group> {
    let order = list(settings);
    let driver_of = |id: &str| {
        let known = providers.iter().find(|it| it["instanceId"] == id).map(|it| &it["driver"]);
        let known = known.unwrap_or(&settings["providerInstances"][id]["driver"]).as_str();
        // The first account of a provider has its name.
        known.or_else(|| AGENTS.iter().map(|(driver, _)| *driver).find(|driver| *driver == id)).map(str::to_owned)
    };
    let mut all: Vec<Group> = Vec::new();
    let mut last: Option<String> = None;
    let first = order.iter().find_map(|one| driver_of(&one.instance_id));
    for one in &order {
        // An account that is gone stays beside the one it followed.
        let own = driver_of(&one.instance_id);
        let Some(driver) = own.or_else(|| last.clone()).or_else(|| first.clone()).or(Some(String::new())) else { continue };
        let entry = Entry { id: one.instance_id.clone(), choice: Some(one.clone()) };
        match all.iter_mut().find(|group| group.driver == driver) {
            Some(group) => group.entries.push(entry),
            None => all.push(Group { driver: driver.clone(), entries: vec![entry] }),
        }
        last = Some(driver);
    }
    let mut free: Vec<&Value> = providers.iter().filter(|it| it["enabled"] == true && it["installed"] != false).collect();
    // Those of one provider stand together, the providers as the settings list them.
    free.sort_by_key(|it| AGENTS.iter().position(|(driver, _)| it["driver"] == *driver).unwrap_or(AGENTS.len()));
    for provider in free {
        let text = |name: &str| provider[name].as_str().unwrap_or_default().to_owned();
        let (id, driver) = (text("instanceId"), text("driver"));
        if order.iter().any(|one| one.instance_id == id) {
            continue;
        }
        let entry = Entry { id, choice: None };
        match all.iter_mut().find(|group| group.driver == driver) {
            Some(group) => group.entries.push(entry),
            None => all.push(Group { driver, entries: vec![entry] }),
        }
    }
    all
}

/// The groups one after another, as they are kept.
pub fn flat(groups: &[Group]) -> Vec<ModelSelection> {
    groups.iter().flat_map(|group| &group.entries).filter_map(|entry| entry.choice.clone()).collect()
}

/// The group and the number of an account.
fn find(groups: &[Group], id: &str) -> Option<(usize, usize)> {
    let place = |group: &Group| group.entries.iter().position(|entry| entry.id == id);
    groups.iter().enumerate().find_map(|(number, group)| Some((number, place(group)?)))
}

/// How many groups have an account in the order. Only those have a place of their own.
fn ranked_groups(groups: &[Group]) -> usize {
    groups.iter().take_while(|group| group.ranked() > 0).count()
}

/// Puts something at another place. `usual` is the line of an account that comes into the order with it.
fn put(groups: &mut Vec<Group>, what: &What, place: usize, usual: Option<ModelSelection>) {
    match what {
        What::Group(driver) => {
            let ranked = ranked_groups(groups);
            let Some(from) = groups[..ranked].iter().position(|group| group.driver == *driver) else { return };
            let group = groups.remove(from);
            groups.insert(place.min(ranked - 1), group);
        }
        What::Account(id) => {
            let Some((group, from)) = find(groups, id) else { return };
            let (group, ranked) = (&mut groups[group], groups[group].ranked());
            let entry = &mut group.entries[from];
            if entry.choice.is_none() {
                // Among the others without a place there is nothing to order.
                if place > ranked || usual.is_none() {
                    return;
                }
                entry.choice = usual;
                let entry = group.entries.remove(from);
                group.entries.insert(place, entry);
            } else {
                let entry = group.entries.remove(from);
                group.entries.insert(place.min(ranked - 1), entry);
            }
        }
    }
}

/// How high the parts are: the head of a group, and each account.
pub struct Sizes<'a> {
    pub head: f32,
    pub entry: &'a dyn Fn(&App, &str) -> f32,
    /// Between accounts, and more between groups.
    pub gap: f32,
    pub between: f32,
}

impl App {
    pub fn ranking(&self) -> Vec<Group> {
        groups(&self.config.settings, &self.config.providers)
    }

    /// The line that an account gets when it comes into the order: with the model that is usual for it.
    pub fn usual_choice(&self, id: &str) -> Option<ModelSelection> {
        let models = self.config.provider(id)?["models"].as_array()?;
        let is_shown = |model: &&Value| !self.is_hidden_model(id, model["slug"].as_str().unwrap_or_default());
        let usual = models.iter().find(|model| model["isDefault"] == true).filter(is_shown);
        let model = usual.or_else(|| models.iter().find(is_shown)).or(models.first())?;
        let wanted = self.set_model().filter(|wanted| wanted.instance_id == id);
        Some(wanted.unwrap_or(ModelSelection {
            instance_id: id.to_owned(),
            model: model["slug"].as_str()?.to_owned(),
            options: None,
        }))
    }

    /// Keeps another order. Nothing is written when it is the same.
    pub fn save_ranking(&mut self, groups: &[Group]) {
        let next = flat(groups);
        if next == list(&self.config.settings) {
            return;
        }
        // Shown at once, and again as the server says it.
        self.config.settings["accountPriority"] = json!(next);
        self.change_settings(json!({ "accountPriority": next }));
    }

    pub fn add_to_ranking(&mut self, id: &str) {
        let mut groups = self.ranking();
        let last = find(&groups, id).map_or(0, |(group, _)| groups[group].ranked());
        put(&mut groups, &What::Account(id.to_owned()), last, self.usual_choice(id));
        self.save_ranking(&groups);
    }

    pub fn take_out_of_ranking(&mut self, id: &str) {
        let mut groups = self.ranking();
        groups.iter_mut().for_each(|group| group.entries.retain(|entry| entry.id != id));
        self.save_ranking(&groups);
    }

    /// The order as it would be if what is held was let go now.
    fn with_held(&self, mut groups: Vec<Group>) -> Vec<Group> {
        if let Some(held) = &self.pages.held {
            let usual = match &held.what {
                What::Account(id) => self.usual_choice(id),
                What::Group(_) => None,
            };
            put(&mut groups, &held.what, held.place, usual);
        }
        groups
    }

    /// Where everything stands in this picture, from `top` down: what is held under the mouse and last in the list,
    /// the others on their way to where they go. Gives that and the end. To be drawn with `grip` for each.
    pub fn arrange(&mut self, ui: &Ui, area: Rect, page: &str, sizes: &Sizes) -> (Vec<Placed>, f32) {
        let whole = self.ranking();
        self.follow_held(ui, &whole, area, sizes);
        let groups = self.with_held(whole);
        let held = self.pages.held.as_ref().map(|held| (held.what.clone(), held.grab));
        let mouse = ui.input(|input| input.pointer.latest_pos()).map_or(0.0, |mouse| mouse.y);
        let mut placed = Vec::new();
        let mut y = area.top();
        for (number, group) in groups.iter().enumerate() {
            let what = What::Group(group.driver.clone());
            let own = held.as_ref().filter(|(it, _)| *it == what);
            // The accounts of a group that is held come along with its head.
            let along = own.map(|(_, grab)| mouse - grab - y);
            let rank = (group.ranked() > 0).then_some(number + 1);
            let mut add = |what: What, height: f32, rank, along: Option<f32>, y: &mut f32| {
                let id = Id::unique(("place in the order", page, &what)).with(ui.ctx().viewport_id());
                let goal = *y - area.top();
                let at = match along {
                    Some(along) => motion::hold(ui.ctx(), id, goal + along),
                    None => motion::toward(ui.ctx(), id, goal, motion::COLORS),
                };
                let rect = Rect::from_min_size(area.min + egui::vec2(0.0, at), egui::vec2(area.width(), height));
                placed.push(Placed { what, rect, rank, held: along.is_some() });
                *y += height;
            };
            add(what, sizes.head, rank, along, &mut y);
            for (number, entry) in group.entries.iter().enumerate() {
                let what = What::Account(entry.id.clone());
                let own = held.as_ref().filter(|(it, _)| *it == what);
                let along = along.or_else(|| own.map(|(_, grab)| mouse - grab - y));
                let rank = entry.choice.is_some().then_some(number + 1);
                add(what, (sizes.entry)(self, &entry.id), rank, along, &mut y);
                y += sizes.gap;
            }
            y += sizes.between;
        }
        placed.sort_by_key(|it| it.held);
        (placed, y - sizes.between)
    }

    /// Finds the place for what is held, lets it go, or puts it back with Escape.
    fn follow_held(&mut self, ui: &Ui, groups: &[Group], area: Rect, sizes: &Sizes) {
        let Some(mut held) = self.pages.held.take() else { return };
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            return;
        }
        let height = |group: &Group| {
            let entries: f32 = group.entries.iter().map(|entry| (sizes.entry)(self, &entry.id) + sizes.gap).sum();
            sizes.head + entries + sizes.between
        };
        // The tops and heights of its neighbours without itself, and how far it may go.
        let (own, others, first): (usize, Vec<f32>, f32) = match &held.what {
            What::Group(driver) => {
                let ranked = ranked_groups(groups);
                let Some(own) = groups[..ranked].iter().position(|group| group.driver == *driver) else { return };
                (own, groups[..ranked].iter().map(height).collect(), area.top())
            }
            What::Account(id) => {
                let Some((group, own)) = find(groups, id) else { return };
                let first = area.top() + groups[..group].iter().map(height).sum::<f32>() + sizes.head;
                let heights = groups[group].entries.iter().map(|it| (sizes.entry)(self, &it.id) + sizes.gap);
                (own, heights.collect(), first)
            }
        };
        if let Some(mouse) = ui.input(|input| input.pointer.latest_pos()) {
            let (mut at, mut place) = (first, 0);
            for height in others.iter().enumerate().filter(|(number, _)| *number != own).map(|(_, height)| height) {
                if mouse.y - held.grab <= at + height / 2.0 {
                    break;
                }
                at += height;
                place += 1;
            }
            held.place = place;
            let seen = ui.clip_rect();
            let (above, below) = (seen.top() + EDGE - mouse.y, mouse.y - seen.bottom() + EDGE);
            if above > 0.0 || below > 0.0 {
                let by = above.clamp(0.0, EDGE) - below.clamp(0.0, EDGE);
                ui.scroll_with_delta_animation(egui::vec2(0.0, by / 3.0), egui::style::ScrollAnimation::none());
                ui.ctx().request_repaint();
            }
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        self.pages.held = Some(held);
        if !ui.input(|input| input.pointer.primary_down()) {
            let next = self.with_held(groups.to_vec());
            self.pages.held = None;
            self.save_ranking(&next);
        }
    }

    /// The whole row or head as something to take with the mouse, below the buttons in it. With the keyboard on it,
    /// Alt and the arrows move it.
    pub fn grip(&mut self, ui: &Ui, placed: &Placed) -> Response {
        // A group without an account in the order has no place there.
        let moves = placed.rank.is_some() || matches!(placed.what, What::Account(_));
        let sense = if moves { Sense::click_and_drag() } else { Sense::hover() };
        let response = ui.interact(placed.rect, ui.scope_id().with(("grip", &placed.what)), sense);
        if !moves {
            return response;
        }
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(from) = ui.input(|input| input.pointer.press_origin())
        {
            let grab = from.y - placed.rect.top();
            self.pages.held = Some(Held { what: placed.what.clone(), grab, place: usize::MAX });
            ui.ctx().request_repaint();
        }
        if response.has_focus() {
            let (up, down) = ui.input_mut(|input| {
                let mut taken = |key| input.consume_key(Modifiers::ALT, key);
                (taken(Key::ArrowUp), taken(Key::ArrowDown))
            });
            if up || down {
                // egui would go to another part of the page.
                ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
                self.step_in_ranking(&placed.what, down);
            }
        }
        response.on_hover_cursor(egui::CursorIcon::Grab)
    }

    fn step_in_ranking(&mut self, what: &What, down: bool) {
        let mut groups = self.ranking();
        let (own, last) = match what {
            What::Group(driver) => {
                (groups.iter().position(|group| group.driver == *driver), ranked_groups(&groups).max(1) - 1)
            }
            What::Account(id) => {
                let Some((group, place)) = find(&groups, id) else { return };
                let ranked = groups[group].ranked();
                // One without a place gets the last one with the first step up.
                if place >= ranked && !down {
                    (Some(ranked + 1), ranked)
                } else {
                    (Some(place), ranked.max(1) - 1)
                }
            }
        };
        let Some(own) = own else { return };
        let next = if down { own + 1 } else { own.max(1) - 1 };
        if own == 0 && !down || next > last {
            return;
        }
        let usual = match what {
            What::Account(id) => self.usual_choice(id),
            What::Group(_) => None,
        };
        put(&mut groups, what, next, usual);
        self.save_ranking(&groups);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use eframe::egui::{Event, PointerButton, RawInput, pos2, vec2};

    fn choice(id: &str) -> Value {
        json!({ "instanceId": id, "model": "m" })
    }

    /// Two accounts of Codex and three of Claude. `order` names those in the order.
    fn window(order: &[&str]) -> (App, fake::Wire) {
        let (mut app, wire) = fake::window();
        crate::theme::install(&app.ctx);
        let provider = |id: &str, driver: &str| {
            json!({ "instanceId": id, "displayName": id, "driver": driver, "enabled": true, "installed": true, "auth": {},
                "models": [{ "slug": "old", "name": "old" }, { "slug": "m", "name": "m", "isDefault": true }],
                "usageLimits": { "checkedAt": "2026-12-25T00:00:00Z", "windows": [{ "id": "w", "kind": "weekly", "label": "Week", "usedPercent": 1 }] } })
        };
        app.config.providers = [("x1", "codex"), ("x2", "codex"), ("c1", "claudeAgent"), ("c2", "claudeAgent"), ("c3", "claudeAgent")]
            .map(|(id, driver)| provider(id, driver))
            .to_vec();
        app.config.settings = json!({ "accountPriority": order.iter().map(|id| choice(id)).collect::<Vec<_>>() });
        (app, wire)
    }

    fn order(app: &App) -> Vec<String> {
        list(&app.config.settings).into_iter().map(|one| one.instance_id).collect()
    }

    fn names(groups: &[Group]) -> Vec<(String, Vec<String>)> {
        let of = |group: &Group| {
            let name = |entry: &Entry| format!("{}{}", entry.id, if entry.choice.is_some() { "" } else { "?" });
            (group.driver.clone(), group.entries.iter().map(name).collect())
        };
        groups.iter().map(of).collect()
    }

    fn shown(text: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        text.iter().map(|(driver, ids)| ((*driver).into(), ids.iter().map(|id| (*id).into()).collect())).collect()
    }

    #[test]
    fn a_mixed_order_is_shown_in_groups_and_the_rest_dimmed_below() {
        let (app, _wire) = window(&["c2", "x1", "gone", "c1"]);
        let all = app.ranking();
        assert_eq!(names(&all), shown(&[("claudeAgent", &["c2", "c1", "c3?"]), ("codex", &["x1", "gone", "x2?"])]));
        assert_eq!(order(&app), ["c2", "x1", "gone", "c1"], "showing it changes nothing");
        let (app, _wire) = window(&[]);
        assert_eq!(names(&app.ranking()), shown(&[("codex", &["x1?", "x2?"]), ("claudeAgent", &["c1?", "c2?", "c3?"])]));
        // An account that is off is not offered, but one in the order stays.
        let (mut app, _wire) = window(&["x1"]);
        app.config.providers.iter_mut().for_each(|it| it["enabled"] = false.into());
        assert_eq!(names(&app.ranking()), shown(&[("codex", &["x1"])]));
    }

    #[test]
    fn one_is_added_with_its_usual_model_and_taken_out_again() {
        let (mut app, mut wire) = window(&["x1"]);
        app.add_to_ranking("c1");
        let (_, asked) = wire.asked("server.updateSettings");
        assert_eq!(asked["patch"], json!({ "accountPriority": [choice("x1"), choice("c1")] }));
        app.add_to_ranking("x2");
        assert_eq!(order(&app), ["x1", "x2", "c1"]);
        app.take_out_of_ranking("x1");
        assert_eq!(order(&app), ["x2", "c1"]);
    }

    struct Mouse {
        app: App,
        time: f64,
        page: crate::pages::Sheet,
    }

    impl Mouse {
        fn draw(&mut self, events: Vec<Event>) {
            self.time += 0.3;
            self.app.sheet = Some(self.page);
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 1000.0)));
            let input = RawInput { screen_rect, events, time: Some(self.time), ..RawInput::default() };
            let ctx = self.app.ctx.clone();
            ctx.run_ui(input, |ui| self.app.window(ui)).textures_delta.clear();
        }

        fn to(&mut self, at: egui::Pos2) {
            self.draw(vec![Event::PointerMoved(at)]);
        }

        fn button(&mut self, pos: egui::Pos2, pressed: bool) {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            self.draw(vec![Event::PointerMoved(pos), Event::PointerButton { pos, button, pressed, modifiers }]);
        }

        fn place(&self, what: &What) -> Rect {
            let placed = self.app.pages.placed.iter().find(|it| it.what == *what);
            placed.unwrap_or_else(|| panic!("{what:?} is not there")).rect
        }

        /// Takes one by a point without a button and holds it so that its upper edge is at `y`.
        fn hold(&mut self, what: &What, y: impl Fn(&Self) -> f32) {
            (0..3).for_each(|_| self.draw(Vec::new()));
            let from = self.place(what);
            let grab = pos2(from.center().x, from.top() + 6.0);
            self.button(grab, true);
            self.to(grab + vec2(0.0, 9.0));
            let y = y(self);
            self.to(pos2(grab.x + 40.0, y + 6.0));
            self.to(pos2(grab.x + 40.0, y + 6.0));
        }

        fn drop(&mut self) {
            let at = self.app.ctx.input(|input| input.pointer.latest_pos()).unwrap();
            self.button(at, false);
            self.draw(Vec::new());
        }
    }

    fn account(id: &str) -> What {
        What::Account(id.into())
    }

    #[test]
    fn accounts_and_groups_are_dragged_on_both_pages() {
        for page in [crate::pages::Sheet::Settings, crate::pages::Sheet::Usage] {
            let (app, mut wire) = window(&["c1", "x1", "c2"]);
            let mut mouse = Mouse { app, time: 0.0, page };
            let saves = |wire: &mut fake::Wire| wire.has_asked_any("server.updateSettings");
            // The second account of Claude over the first one.
            mouse.hold(&account("c2"), |mouse| mouse.place(&account("c1")).top() - 4.0);
            assert_eq!(order(&mouse.app), ["c1", "x1", "c2"], "{page:?}: nothing is kept before it is let go");
            assert_eq!(saves(&mut wire), 0);
            mouse.drop();
            assert_eq!((order(&mouse.app), saves(&mut wire)), (["c2", "c1", "x1"].map(str::to_owned).to_vec(), 1));
            // Never into the group of another provider.
            mouse.hold(&account("c2"), |mouse| mouse.place(&account("x1")).bottom() + 200.0);
            mouse.drop();
            assert_eq!(order(&mouse.app), ["c1", "c2", "x1"]);
            // One without a place comes in where it is dropped.
            mouse.hold(&account("c3"), |mouse| mouse.place(&account("c2")).top() - 4.0);
            mouse.drop();
            assert_eq!(order(&mouse.app), ["c1", "c3", "c2", "x1"]);
            // The whole group of Codex over that of Claude.
            let group = |driver: &str| What::Group(driver.into());
            mouse.hold(&group("codex"), |mouse| mouse.place(&group("claudeAgent")).top() - 10.0);
            mouse.drop();
            assert_eq!(order(&mouse.app), ["x1", "c1", "c3", "c2"], "{page:?}");
            // Escape puts it back, and the page stays open.
            saves(&mut wire);
            mouse.hold(&account("c2"), |mouse| mouse.place(&account("c1")).top() - 4.0);
            let key = |key, modifiers| Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers };
            mouse.draw(vec![key(Key::Escape, Modifiers::NONE)]);
            assert_eq!(mouse.app.sheet, Some(page));
            mouse.drop();
            assert_eq!((order(&mouse.app)[1].as_str(), saves(&mut wire)), ("c1", 0));
            // With the keyboard.
            let id = mouse.app.pages.grips[&account("c3")];
            mouse.app.ctx.memory_mut(|memory| memory.request_focus(id));
            mouse.draw(Vec::new());
            mouse.draw(vec![key(Key::ArrowUp, Modifiers::ALT)]);
            assert_eq!(order(&mouse.app), ["x1", "c3", "c1", "c2"], "{page:?}");
            mouse.draw(Vec::new());
            assert!(mouse.app.ctx.memory(|memory| memory.has_focus(id)));
            mouse.draw(vec![key(Key::ArrowDown, Modifiers::ALT)]);
            assert_eq!(order(&mouse.app), ["x1", "c1", "c3", "c2"]);
        }
    }

    #[test]
    fn a_drag_goes_on_while_the_accounts_change() {
        let (app, mut wire) = window(&["c1", "c2", "x1"]);
        let mut mouse = Mouse { app, time: 0.0, page: crate::pages::Sheet::Settings };
        mouse.hold(&account("c2"), |mouse| mouse.place(&account("c1")).top() - 4.0);
        // Another window adds one in front, and a limit changes.
        mouse.app.config.settings = json!({ "accountPriority": [choice("c3"), choice("c1"), choice("c2"), choice("x1")] });
        mouse.draw(Vec::new());
        mouse.drop();
        assert_eq!(order(&mouse.app), ["c2", "c3", "c1", "x1"]);
        // What is held goes away: nothing is dropped anywhere.
        wire.has_asked_any("server.updateSettings");
        mouse.hold(&account("c1"), |mouse| mouse.place(&account("c2")).top() - 4.0);
        mouse.app.config.settings = json!({ "accountPriority": [choice("c2"), choice("x1")] });
        mouse.app.config.providers.retain(|it| it["instanceId"] != "c1");
        mouse.drop();
        assert_eq!((order(&mouse.app).len(), wire.has_asked_any("server.updateSettings")), (2, 0));
    }

    #[test]
    fn a_chat_goes_to_the_first_account_of_the_order_that_has_something_left() {
        let (app, _wire) = window(&["c1", "c2", "x1"]);
        let mut mouse = Mouse { app, time: 0.0, page: crate::pages::Sheet::Usage };
        let group = |driver: &str| What::Group(driver.into());
        mouse.hold(&group("codex"), |mouse| mouse.place(&group("claudeAgent")).top() - 10.0);
        mouse.drop();
        for provider in &mut mouse.app.config.providers {
            if provider["instanceId"] == "c1" || provider["instanceId"] == "c2" {
                provider["usageLimits"]["windows"][0]["usedPercent"] = 99.into();
            }
        }
        let wanted = |id: &str| ModelSelection { instance_id: id.into(), model: "m".into(), options: None };
        assert_eq!(mouse.app.with_enough_left(wanted("c1")).instance_id, "x1");
        assert_eq!(mouse.app.with_enough_left(wanted("c3")).instance_id, "c3");
    }
}
