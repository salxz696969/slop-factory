//! The order in which accounts take over from each other: groups by provider, each with its accounts, that are
//! dragged into place. The Settings page and the usage page show the same list, each with rows of its own.
//!
//! `accountPriority` stays the flat list that the server and the phone app read. What is dragged is worked out anew
//! in each picture from that list and the place of the mouse, so a list that changes meanwhile breaks nothing.

use crate::app::{App, Topic};
use crate::composer::brand;
use crate::model::ModelSelection;
use crate::motion::{self, COLORS, FOLD};
use crate::theme::{self, icons, sm, tint, xs};
use eframe::egui::{self, CursorIcon, Id, Key, Modifiers, Pos2, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;

/// The line between the accounts of a group that are in the order and those that are not.
const LINE: f32 = 28.0;
/// The room between the side of the box of a provider and its accounts.
const SIDE: f32 = 6.0;
/// The room below an account on the usage page, as wide as that beside it.
const GAP: f32 = SIDE;
/// How far something can be pulled over the end of where it may go.
const PULL: f32 = 10.0;
/// Near an edge of the page a drag scrolls it.
const EDGE: f32 = 48.0;

pub const NOBODY: &str = "No account is in the order yet. Drag them into the order you like to see them in.";

/// The list as the settings have it.
pub fn list(settings: &Value) -> Vec<ModelSelection> {
    let all = settings["accountPriority"].as_array().into_iter().flatten();
    all.filter_map(|one| serde_json::from_value(one.clone()).ok()).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct One {
    /// The account, with a number when it is in the list more than once.
    pub key: String,
    pub id: String,
    /// The model it takes over with. `None` for an account that is not in the order.
    pub choice: Option<ModelSelection>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    One(One),
    Line,
}

impl Row {
    fn key(&self) -> &str {
        match self {
            Row::One(one) => &one.key,
            Row::Line => "",
        }
    }
}

/// A provider with its accounts: first those in the order, then the line and the others.
#[derive(Clone, Debug, PartialEq)]
pub struct Shelf {
    pub driver: String,
    pub rows: Vec<Row>,
}

impl Shelf {
    fn is_ranked(&self) -> bool {
        matches!(self.rows.first(), Some(Row::One(One { choice: Some(_), .. })))
    }
}

/// The provider of each entry. One whose account is gone is known by its model, or stays with the one before it.
fn drivers(list: &[ModelSelection], providers: &[Value], settings: &Value) -> Vec<String> {
    let known = |one: &ModelSelection| {
        let provider = providers.iter().find(|it| it["instanceId"] == one.instance_id.as_str());
        let driver = provider.and_then(|it| it["driver"].as_str());
        let driver = driver.or_else(|| settings["providerInstances"][&one.instance_id]["driver"].as_str());
        let by_model = || match one.model.as_str() {
            model if model.starts_with("gemini-") => Some("antigravity"),
            model if model.contains("claude") => Some("claudeAgent"),
            model if model.starts_with("gpt") || model.contains("codex") => Some("codex"),
            _ => None,
        };
        let usual = crate::new_account::AGENTS.iter().map(|(driver, _)| *driver);
        let usual = || usual.clone().find(|driver| *driver == one.instance_id);
        driver.or_else(usual).or_else(by_model).map(str::to_owned)
    };
    let known: Vec<Option<String>> = list.iter().map(known).collect();
    let first = known.iter().flatten().next().cloned().unwrap_or_else(|| "codex".to_owned());
    let mut last = first;
    known
        .into_iter()
        .map(|driver| {
            last = driver.unwrap_or_else(|| last.clone());
            last.clone()
        })
        .collect()
}

/// `others` are the accounts that are not in the order but could be, with their providers.
fn shelves(list: &[ModelSelection], providers: &[Value], settings: &Value, others: &[(String, String)]) -> Vec<Shelf> {
    let mut out: Vec<Shelf> = Vec::new();
    let shelf = |out: &mut Vec<Shelf>, driver: &str| match out.iter().position(|it| it.driver == driver) {
        Some(place) => place,
        None => {
            out.push(Shelf { driver: driver.to_owned(), rows: Vec::new() });
            out.len() - 1
        }
    };
    for (place, (one, driver)) in list.iter().zip(drivers(list, providers, settings)).enumerate() {
        let number = list[..place].iter().filter(|other| other.instance_id == one.instance_id).count();
        let key = if number == 0 { one.instance_id.clone() } else { format!("{} #{number}", one.instance_id) };
        let at = shelf(&mut out, &driver);
        out[at].rows.push(Row::One(One { key, id: one.instance_id.clone(), choice: Some(one.clone()) }));
    }
    for (id, driver) in others {
        let at = shelf(&mut out, driver);
        if !out[at].rows.contains(&Row::Line) {
            out[at].rows.push(Row::Line);
        }
        out[at].rows.push(Row::One(One { key: id.clone(), id: id.clone(), choice: None }));
    }
    out
}

/// The list to save: one group after the other, without the accounts below the lines.
fn flat(shelves: &[Shelf]) -> Vec<ModelSelection> {
    let above = |shelf: &Shelf| shelf.rows.iter().take_while(|row| **row != Row::Line).cloned().collect::<Vec<_>>();
    let all = shelves.iter().flat_map(above);
    all.filter_map(|row| if let Row::One(one) = row { one.choice } else { None }).collect()
}

/// Something that can be dragged.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Group(String),
    /// The provider and the key of the account.
    Account(String, String),
}

/// Puts something at this place among the others of its kind. An account that goes above the line gets the model that
/// is usual for it, and one that goes below the line loses it. A provider with nobody in the order brings all its
/// accounts when it goes up, because the list has no other way to keep its place. A place that is not there changes nothing.
fn moved(
    shelves: &[Shelf],
    item: &Item,
    slot: usize,
    usual: impl Fn(&str) -> Option<ModelSelection>,
) -> Option<Vec<Shelf>> {
    let mut out = shelves.to_vec();
    match item {
        Item::Group(driver) => {
            let from = out.iter().position(|it| it.driver == *driver)?;
            let mut shelf = out.remove(from);
            // Groups with nobody in the order stay at the end.
            let count = out.iter().filter(|it| it.is_ranked()).count();
            if !shelf.is_ranked() {
                if slot >= from {
                    return Some(shelves.to_vec());
                }
                shelf.rows.retain(|row| *row != Row::Line);
                for row in &mut shelf.rows {
                    if let Row::One(one) = row {
                        one.choice = Some(usual(&one.id)?);
                    }
                }
            }
            out.insert(slot.min(count), shelf);
        }
        Item::Account(driver, key) => {
            let rows = &mut out.iter_mut().find(|it| it.driver == *driver)?.rows;
            let from = rows.iter().position(|row| row.key() == key)?;
            let row = rows.remove(from);
            rows.insert(slot.min(rows.len()), row);
            let mut above = true;
            for row in rows {
                match row {
                    Row::Line => above = false,
                    Row::One(one) if above && one.choice.is_none() => one.choice = Some(usual(&one.id)?),
                    Row::One(one) if !above => one.choice = None,
                    Row::One(_) => {}
                }
            }
        }
    }
    Some(out)
}

/// Where something belongs whose top is here now, among others with these heights.
pub fn slot_at(heights: &[f32], top: f32) -> usize {
    let (mut best, mut least, mut edge) = (0, top.abs(), 0.0);
    for (place, height) in heights.iter().enumerate() {
        edge += height;
        let away = (edge - top).abs();
        if away < least {
            (best, least) = (place + 1, away);
        }
    }
    best
}

/// The page on which the order is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Settings,
    Usage,
}

impl Page {
    /// The head of a box, the room in it below the accounts, and that between two boxes.
    fn sizes(self) -> (f32, f32, f32) {
        match self {
            Page::Settings => (40.0, 8.0, 8.0),
            // The accounts have room below them already.
            Page::Usage => (40.0, 0.0, 12.0),
        }
    }

    /// How high a box is, with the room below it.
    fn whole(self, shelf: &Shelf, heights: &HashMap<String, f32>) -> f32 {
        let (head, inside, between) = self.sizes();
        head + inside + between + shelf.rows.iter().map(|row| height(heights, row)).sum::<f32>()
    }
}

struct Held {
    item: Item,
    page: Page,
    /// Where in it the mouse took it.
    grab: f32,
}

/// A list that was sent and not confirmed yet.
struct Sent {
    number: u64,
    list: Value,
    /// What counts if it is refused.
    before: Value,
}

#[derive(Default)]
pub struct Order {
    held: Option<Held>,
    sent: Option<Sent>,
    number: u64,
}

impl Order {
    pub fn is_dragging(&self) -> bool {
        self.held.is_some()
    }

    pub fn let_go(&mut self) {
        self.held = None;
    }
}

/// What a row wants, and the places in it that are buttons.
#[derive(Default)]
pub struct Drawn {
    pub buttons: Vec<Rect>,
    pub act: Option<Act>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Add,
    Remove,
    Choose(ModelSelection),
}

/// One picture of the list.
struct Picture<'a> {
    page: Page,
    left: f32,
    width: f32,
    top: f32,
    shelves: &'a [Shelf],
    heights: &'a HashMap<String, f32>,
    /// What is dragged, with its top from the start of the list or of its group.
    held: Option<(Item, f32)>,
    /// Nobody is in the order, so nobody is dimmed for not being in it.
    empty: bool,
}

/// What happened in it.
#[derive(Default)]
struct Told {
    taken: Option<(Item, f32)>,
    /// A step up or down with the keyboard.
    step: Option<(Item, isize)>,
    act: Option<(Item, Act)>,
}

impl Picture<'_> {
    fn height(&self, row: &Row) -> f32 {
        height(self.heights, row)
    }

    fn id(&self, item: &Item) -> Id {
        let name = match item {
            Item::Group(driver) => ("order", self.page, driver.clone(), None),
            Item::Account(driver, key) => ("order", self.page, driver.clone(), Some(key.clone())),
        };
        Id::unique(name)
    }

    /// Where something stands now: with the mouse, or on its way to its place.
    fn top_of(&self, ui: &Ui, item: &Item, goal: f32) -> f32 {
        let id = self.id(item).with("top");
        match &self.held {
            Some((held, top)) if held == item => motion::hold(ui.ctx(), id, *top),
            _ => motion::toward(ui.ctx(), id, goal, FOLD),
        }
    }

    fn is_held(&self, item: &Item) -> bool {
        self.held.as_ref().is_some_and(|(held, _)| held == item)
    }

    /// Lets something be dragged, and moved with Alt and the arrows.
    fn grip(&self, ui: &Ui, item: &Item, response: &Response, buttons: &[Rect], told: &mut Told) {
        let (start, mouse) = ui.input(|input| (input.pointer.press_origin(), input.pointer.hover_pos()));
        let on_button = |place: Option<Pos2>| place.is_some_and(|place| buttons.iter().any(|it| it.contains(place)));
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(start) = start.filter(|start| !on_button(Some(*start)))
        {
            told.taken = Some((item.clone(), start.y - response.rect.top()));
        }
        if response.clicked() {
            response.request_focus();
        }
        if response.has_focus() {
            for (key, step) in [(Key::ArrowUp, -1), (Key::ArrowDown, 1)] {
                if ui.input_mut(|input| input.consume_key(Modifiers::ALT, key)) {
                    told.step = Some((item.clone(), step));
                }
            }
        }
        // The mouse is over the row too while it is over a button in it, which has a hand of its own.
        if self.is_held(item) || (response.is_pointer_button_down_on() && !on_button(start)) {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if response.hovered() && !on_button(start) && !on_button(mouse) {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
    }

    /// What can be dragged is a little lighter under the mouse, and lies over the others while the mouse holds it. A
    /// box has its color always. An account has it only then, and on the usage page a darker one before.
    fn ground(&self, ui: &Ui, response: &Response, item: &Item, place: Rect) {
        let held = self.is_held(item);
        let is_box = matches!(item, Item::Group(_));
        let (round, color) = if is_box { (12.0, theme::popup_card()) } else { (8.0, theme::popup_control()) };
        let lifted = motion::shows(ui.ctx(), response.id.with("lifted"), held, COLORS);
        if lifted > 0.0 {
            let shadow = theme::shadow().as_shape(place, round);
            let mut shadow = egui::Shape::from(shadow);
            motion::fade(&mut shadow, lifted);
            ui.painter().add(shadow);
        }
        let is_dark = !is_box && self.page == Page::Usage;
        if is_dark {
            theme::fill(ui.painter(), place, round, theme::popup());
        }
        let shown = if is_box { 1.0 } else { lifted };
        theme::fill(ui.painter(), place, round, tint(color, shown));
        theme::outline(ui.painter(), place, round, tint(theme::popup_line(), lifted));
        let lit = motion::lit(ui, response, response.hovered() || held);
        // With less a dark one would get the color of the box.
        let light = if is_dark { 0.09 - 0.05 * lifted } else { 0.04 };
        theme::fill(ui.painter(), place, round, tint(theme::text(), light * lit));
        crate::keyboard::ring(ui.painter(), &response.clone().with_new_rect(place.shrink(2.0)), round - 2.0);
    }
}

fn height(heights: &HashMap<String, f32>, row: &Row) -> f32 {
    match row {
        Row::Line => LINE,
        Row::One(one) => heights.get(&one.key).copied().unwrap_or(32.0),
    }
}

fn mark_of_grip(ui: &Ui, center: Pos2, response: &Response) {
    let lit = motion::lit(ui, response, response.hovered() || response.has_focus());
    icons::GRIP_VERTICAL.draw(ui.painter(), center, 14.0, tint(theme::muted(), 0.45 + 0.55 * lit));
}

/// The name of a provider.
pub fn name_of(driver: &str) -> &str {
    if driver == "antigravity" {
        return "Google";
    }
    crate::new_account::AGENTS.iter().find(|(known, _)| *known == driver).map_or(driver, |(_, name)| name)
}

impl App {
    /// The model that an account takes over with when nobody chose one.
    pub fn usual_model(&self, id: &str) -> Option<ModelSelection> {
        let models = self.config.provider(id)?["models"].as_array()?;
        let slug = |model: &Value| model["slug"].as_str().map(str::to_owned);
        let shown = || models.iter().filter(|it| !self.is_hidden_model(id, it["slug"].as_str().unwrap_or_default()));
        let model = shown().find(|it| it["isDefault"] == true).or_else(|| shown().next()).or(models.first())?;
        Some(ModelSelection { instance_id: id.to_owned(), model: slug(model)?, options: None })
    }

    pub fn can_take_over(&self, id: &str) -> bool {
        let provider = self.config.provider(id);
        provider.is_some_and(|it| it["enabled"] == true && it["installed"] == true) && self.usual_model(id).is_some()
    }

    fn shelves(&self) -> Vec<Shelf> {
        let list = list(&self.config.settings);
        let known = crate::accounts::known_accounts(&self.config.providers, &self.config.settings);
        let others: Vec<(String, String)> = known
            .iter()
            .filter_map(|it| Some((it["instanceId"].as_str()?.to_owned(), it["driver"].as_str()?.to_owned())))
            .filter(|(id, _)| self.can_take_over(id) && list.iter().all(|one| one.instance_id != *id))
            .collect();
        shelves(&list, &self.config.providers, &self.config.settings, &others)
    }

    /// The accounts that the order shows on both pages.
    pub fn has_place_in_order(&self, id: &str) -> bool {
        self.can_take_over(id) || list(&self.config.settings).iter().any(|one| one.instance_id == id)
    }

    fn save_order(&mut self, list: &[ModelSelection]) {
        let list = json!(list);
        let now = std::mem::replace(&mut self.config.settings["accountPriority"], list.clone());
        // Shown at once, and until the server has answered to the last change also when it tells of older ones.
        let before = self.order.sent.take().map_or(now, |sent| sent.before);
        self.order.number += 1;
        let number = self.order.number;
        self.order.sent = Some(Sent { number, list: list.clone(), before });
        let patch = json!({ "patch": { "accountPriority": list } });
        self.ask("server.updateSettings", patch, Topic::Ordered(number));
    }

    /// New settings came from the server.
    pub fn keep_order(&mut self) {
        if let Some(sent) = &mut self.order.sent {
            let told = std::mem::replace(&mut self.config.settings["accountPriority"], sent.list.clone());
            sent.before = told;
        }
    }

    pub fn hear_order(&mut self, number: u64, outcome: Result<Value, String>) {
        let Some(sent) = self.order.sent.take_if(|sent| sent.number == number) else { return };
        if let Err(problem) = outcome {
            self.config.settings["accountPriority"] = sent.before;
            self.say(format!("The order was not saved. {problem}"));
        }
    }

    pub fn is_order_empty(&self) -> bool {
        list(&self.config.settings).is_empty()
    }

    /// What the order does now, in a sentence.
    pub fn about_order(&self) -> &'static str {
        if self.is_order_empty() {
            NOBODY
        } else {
            "Drag the accounts into the order you like to see them in. Chats do not move to another account by themselves."
        }
    }

    /// The whole order from `top` on. Gives where it ends.
    pub fn order_list(&mut self, ui: &mut Ui, page: Page, left: f32, width: f32, top: f32) -> f32 {
        let now = self.shelves();
        let heights: HashMap<String, f32> = now
            .iter()
            .flat_map(|shelf| &shelf.rows)
            .filter_map(|row| if let Row::One(one) = row { Some(one) } else { None })
            .map(|one| (one.key.clone(), self.order_row_height(page, one)))
            .collect();
        let (shown, held) = self.follow_drag(ui, page, top, &now, &heights);
        let picture =
            Picture { page, left, width, top, shelves: &shown, heights: &heights, held, empty: flat(&now).is_empty() };
        let mut told = Told::default();
        let mut goal = 0.0;
        let mut last = None;
        for (number, shelf) in shown.iter().enumerate() {
            let item = Item::Group(shelf.driver.clone());
            let at = picture.top_of(ui, &item, goal);
            goal += page.whole(shelf, &heights);
            if picture.is_held(&item) {
                last = Some((number, at));
            } else {
                self.order_shelf(ui, &picture, number, at, &mut told);
            }
        }
        // What is dragged lies over the rest.
        if let Some((number, at)) = last {
            self.order_shelf(ui, &picture, number, at, &mut told);
        }
        self.finish_picture(ui, page, &now, &shown, told);
        top + motion::toward(ui.ctx(), Id::unique(("order ends", page)), goal, FOLD)
    }

    /// The order with what is dragged where the mouse would put it now, and where that is drawn.
    fn follow_drag(
        &mut self,
        ui: &Ui,
        page: Page,
        top: f32,
        now: &[Shelf],
        heights: &HashMap<String, f32>,
    ) -> (Vec<Shelf>, Option<(Item, f32)>) {
        let Some(held) = self.order.held.take_if(|held| held.page == page) else { return (now.to_vec(), None) };
        let stays = (now.to_vec(), None);
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            return stays;
        }
        let Some(mouse) = ui.input(|input| input.pointer.interact_pos()) else { return stays };
        let whole = |shelf: &Shelf| page.whole(shelf, heights);
        let (base, others): (f32, Vec<f32>) = match &held.item {
            Item::Group(driver) => {
                let Some(place) = now.iter().position(|it| it.driver == *driver) else { return stays };
                // One with nobody in the order can only go up.
                let end = if now[place].is_ranked() { now.len() } else { place };
                let others = now[..end].iter().filter(|it| it.is_ranked() || !now[place].is_ranked());
                (0.0, others.filter(|it| it.driver != *driver).map(whole).collect())
            }
            Item::Account(driver, key) => {
                let Some(place) = now.iter().position(|it| it.driver == *driver) else { return stays };
                let base = now[..place].iter().map(whole).sum::<f32>() + page.sizes().0;
                let others = now[place].rows.iter().filter(|row| row.key() != key);
                (base, others.map(|row| height(heights, row)).collect())
            }
        };
        let at = (mouse.y - held.grab - top - base).clamp(-PULL, others.iter().sum::<f32>() + PULL);
        let Some(shown) = moved(now, &held.item, slot_at(&others, at), |id| self.usual_model(id)) else {
            // It went away meanwhile.
            return stays;
        };
        let clip = ui.clip_rect();
        let past = if mouse.y < clip.top() + EDGE {
            clip.top() + EDGE - mouse.y
        } else {
            (clip.bottom() - EDGE - mouse.y).min(0.0)
        };
        if past != 0.0 {
            let step = past.clamp(-EDGE, EDGE) * 14.0 * ui.input(|input| input.stable_dt.min(0.05));
            ui.scroll_with_delta_animation(vec2(0.0, step), egui::style::ScrollAnimation::none());
            ui.ctx().request_repaint();
        }
        // An account is drawn from the first row of its group on.
        let item = held.item.clone();
        self.order.held = Some(held);
        (shown, Some((item, at)))
    }

    fn finish_picture(&mut self, ui: &Ui, page: Page, now: &[Shelf], shown: &[Shelf], told: Told) {
        if self.order.held.as_ref().is_some_and(|held| held.page == page)
            && !ui.input(|input| input.pointer.primary_down())
        {
            self.order.held = None;
            let list = flat(shown);
            if list != flat(now) {
                self.save_order(&list);
            }
            return;
        }
        if let Some((item, grab)) = told.taken {
            self.order.held = Some(Held { item, page, grab });
            ui.ctx().request_repaint();
        }
        let next = match (told.step, told.act) {
            (Some((item, step)), _) => {
                let place = match &item {
                    Item::Group(driver) => now.iter().position(|it| it.driver == *driver),
                    Item::Account(driver, key) => {
                        let shelf = now.iter().find(|it| it.driver == *driver);
                        shelf.and_then(|shelf| shelf.rows.iter().position(|row| row.key() == key))
                    }
                };
                let slot = place.and_then(|place| place.checked_add_signed(step));
                slot.and_then(|slot| moved(now, &item, slot, |id| self.usual_model(id)))
            }
            (None, Some((Item::Account(driver, key), act))) => {
                let mut next = now.to_vec();
                let shelf = next.iter_mut().find(|it| it.driver == driver);
                let rows = shelf.map(|shelf| &mut shelf.rows);
                match (rows, act) {
                    (Some(rows), Act::Remove) => rows.retain(|row| row.key() != key),
                    (Some(rows), Act::Choose(choice)) => {
                        for row in rows {
                            if let Row::One(one) = row
                                && one.key == key
                            {
                                one.choice = Some(choice.clone());
                            }
                        }
                    }
                    (Some(rows), Act::Add) => {
                        let line = rows.iter().position(|row| *row == Row::Line).unwrap_or(rows.len());
                        let item = Item::Account(driver, key);
                        next = moved(now, &item, line, |id| self.usual_model(id)).unwrap_or(next);
                    }
                    (None, _) => {}
                }
                Some(next)
            }
            _ => None,
        };
        if let Some(list) = next.map(|next| flat(&next)).filter(|list| *list != flat(now)) {
            self.save_order(&list);
        }
    }

    /// The box of a provider with its accounts.
    fn order_shelf(&mut self, ui: &mut Ui, picture: &Picture, number: usize, at: f32, told: &mut Told) {
        let shelf = &picture.shelves[number];
        let (left, width, page) = (picture.left, picture.width, picture.page);
        let (tall, _, between) = page.sizes();
        let item = Item::Group(shelf.driver.clone());
        let head = Rect::from_min_size(pos2(left, picture.top + at), vec2(width, tall));
        let response = ui.interact(head, ui.scope_id().with(("group", &shelf.driver)), Sense::click_and_drag());
        let whole = page.whole(shelf, picture.heights) - between;
        let whole = motion::toward(ui.ctx(), picture.id(&item).with("height"), whole, FOLD);
        picture.ground(ui, &response, &item, head.with_max_y(head.top() + whole));
        let name = name_of(&shelf.driver);
        picture.grip(ui, &item, &response, &[], told);
        let line = head.center().y;
        mark_of_grip(ui, pos2(left + SIDE + 14.0, line), &response);
        let painter = ui.painter().clone();
        let mut x = left + SIDE + 28.0;
        if shelf.is_ranked() {
            sm(theme::muted()).at(&painter, pos2(x, line - 10.0), &(number + 1).to_string());
        }
        x += 18.0;
        let (icon, color) = brand(&shelf.driver).unwrap_or((icons::BOT, theme::muted()));
        icon.brand_or_icon(&painter, pos2(x + 8.0, line), 16.0, color);
        sm(theme::text()).weight(600.0).fit(ui, pos2(x + 26.0, line - 10.0), name, width - 92.0);
        let place = if shelf.is_ranked() { format!("provider {}", number + 1) } else { "not in the order".to_owned() };
        let (enabled, words) = (ui.is_enabled(), format!("{name}, {place}"));
        response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ListItem, enabled, &words));

        let start = head.bottom();
        let mut goal = 0.0;
        let mut last = None;
        let mut line_at = None;
        for (place, row) in shelf.rows.iter().enumerate() {
            let own = Item::Account(shelf.driver.clone(), row.key().to_owned());
            let at = start + picture.top_of(ui, &own, goal);
            goal += picture.height(row);
            match row {
                Row::Line => line_at = Some(at),
                Row::One(_) if picture.is_held(&own) => last = Some((place, at)),
                Row::One(one) => self.order_row(ui, picture, &own, one, place, at, told),
            }
        }
        let id = picture.id(&item).with("line");
        let shows = motion::shows(ui.ctx(), id, line_at.is_some(), COLORS);
        if shows > 0.0 {
            let words = xs(tint(theme::muted(), 0.8 * shows)).lay(&painter, "Not in the order", width);
            let at = pos2(left + SIDE + 46.0, line_at.unwrap_or(start + goal) + 6.0);
            theme::rule(
                &painter,
                at.x + words.size().x + 10.0,
                left + width - SIDE - 8.0,
                at.y + 8.0,
                tint(theme::text(), 0.09 * shows),
            );
            theme::label(ui, at, words, theme::muted());
        }
        if let Some((place, at)) = last
            && let Row::One(one) = &shelf.rows[place]
        {
            let own = Item::Account(shelf.driver.clone(), one.key.clone());
            self.order_row(ui, picture, &own, one, place, at, told);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn order_row(
        &mut self,
        ui: &mut Ui,
        picture: &Picture,
        item: &Item,
        one: &One,
        place: usize,
        at: f32,
        told: &mut Told,
    ) {
        let tall = picture.heights.get(&one.key).copied().unwrap_or(32.0);
        let tall = motion::toward(ui.ctx(), picture.id(item).with("height"), tall, FOLD);
        let gap = if picture.page == Page::Usage { GAP } else { 0.0 };
        let rect = Rect::from_min_size(pos2(picture.left + SIDE, at), vec2(picture.width - 2.0 * SIDE, tall - gap));
        let moves = one.choice.is_some() || self.can_take_over(&one.id);
        let sense = if moves { Sense::click_and_drag() } else { Sense::hover() };
        let held = picture.is_held(item);
        let response = ui.interact(rect, ui.scope_id().with(("in order", &one.key)), sense);
        if !ui.is_rect_visible(rect) && !held && !response.has_focus() {
            return;
        }
        picture.ground(ui, &response, item, rect);
        let bright = one.choice.is_some() || picture.empty;
        let share = motion::toward(ui.ctx(), picture.id(item).with("bright"), if bright { 1.0 } else { 0.55 }, COLORS);
        let before = ui.opacity();
        ui.multiply_opacity(share);
        let number = one.choice.as_ref().map(|_| place + 1);
        let drawn = match picture.page {
            Page::Settings => self.priority_row(ui, rect, one, number),
            Page::Usage => self.limits_card(ui, rect, one, number),
        };
        ui.set_opacity(before);
        if moves {
            picture.grip(ui, item, &response, &drawn.buttons, told);
            let line = if picture.page == Page::Usage { rect.top() + 30.0 } else { rect.center().y };
            mark_of_grip(ui, pos2(rect.left() + 14.0, line), &response);
        }
        let name = self.config.account_name(&one.id);
        let words = number.map_or(format!("{name}, not in the order"), |number| format!("{name}, number {number}"));
        let enabled = ui.is_enabled();
        response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ListItem, enabled, &words));
        if let Some(act) = drawn.act {
            told.act = Some((item.clone(), act));
        }
    }

    fn order_row_height(&self, page: Page, one: &One) -> f32 {
        match page {
            Page::Settings => 32.0,
            Page::Usage => self.limits_card_height(&one.id) + GAP,
        }
    }
}

/// The accounts of the Settings page in the same order. Those that are not in it keep the order they have.
pub fn sort(accounts: &mut [Value], providers: &[Value], settings: &Value) {
    let list = list(settings);
    let drivers = drivers(&list, providers, settings);
    accounts.sort_by_key(|one| {
        let group = drivers.iter().position(|driver| one["driver"] == driver.as_str());
        let place = list.iter().position(|it| one["instanceId"] == it.instance_id.as_str());
        (group.unwrap_or(usize::MAX), place.unwrap_or(usize::MAX))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use crate::pages::Sheet;
    use eframe::egui::{Event, PointerButton, RawInput};

    const CLAUDE: &str = "claudeAgent";

    fn choice(id: &str, model: &str) -> Value {
        json!({ "instanceId": id, "model": model })
    }

    fn provider(id: &str, driver: &str) -> Value {
        let model = |slug: &str, usual: bool| json!({ "slug": slug, "name": slug, "isDefault": usual });
        let window = json!({ "id": "five_hour", "kind": "session", "label": "Session", "usedPercent": 10 });
        json!({ "instanceId": id, "driver": driver, "displayName": id, "enabled": true, "installed": true,
            "auth": { "status": "authenticated" }, "usageLimits": { "checkedAt": "", "windows": [window] },
            "models": [model("old", false), model("usual", true)] })
    }

    /// Codex with `x` and `y`, Claude with `a`, `b` and `c`.
    fn window(list: Value) -> (App, fake::Wire) {
        let (mut app, wire) = fake::window();
        let all = [("x", "codex"), ("y", "codex"), ("a", CLAUDE), ("b", CLAUDE), ("c", CLAUDE)];
        app.config.providers = all.map(|(id, driver)| provider(id, driver)).to_vec();
        let own = all.map(|(id, driver)| (id.to_owned(), json!({ "driver": driver, "usageAccess": "allowed" })));
        let own: serde_json::Map<String, Value> = own.into_iter().collect();
        app.config.settings = json!({ "accountPriority": list, "providerInstances": own });
        (app, wire)
    }

    /// The groups in few words: `codex: x | y` has `x` in the order and `y` not.
    fn told(shelves: &[Shelf]) -> Vec<String> {
        let row = |row: &Row| if let Row::One(one) = row { one.key.clone() } else { "|".to_owned() };
        let words = |shelf: &Shelf| shelf.rows.iter().map(row).collect::<Vec<_>>().join(" ");
        shelves.iter().map(|shelf| format!("{}: {}", shelf.driver, words(shelf))).collect()
    }

    fn draw(app: &mut App, time: &mut f64, page: Page, events: Vec<Event>) {
        let ctx = app.ctx.clone();
        *time += 0.3;
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(700.0, 700.0));
        let input = RawInput { screen_rect: Some(screen), time: Some(*time), events, ..RawInput::default() };
        ctx.run_ui(input, |ui| {
            theme::install(ui.ctx());
            app.order_list(ui, page, 0.0, 600.0, 0.0);
        })
        .textures_delta
        .clear();
    }

    fn at(y: f32) -> Pos2 {
        pos2(200.0, y)
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    /// Takes what is at `from` and moves it to `to`, but does not let go.
    fn take(app: &mut App, time: &mut f64, page: Page, from: Pos2, to: Pos2) {
        draw(app, time, page, Vec::new());
        draw(app, time, page, vec![Event::PointerMoved(from)]);
        draw(app, time, page, vec![button(from, true)]);
        draw(app, time, page, vec![Event::PointerMoved(from + vec2(0.0, 9.0_f32.copysign(to.y - from.y)))]);
        draw(app, time, page, vec![Event::PointerMoved(to)]);
    }

    fn ids(app: &App) -> Vec<String> {
        list(&app.config.settings).into_iter().map(|one| one.instance_id).collect()
    }

    fn is_quiet(wire: &mut fake::Wire) -> bool {
        !wire.has_asked("", "") && wire.open.iter().all(|(_, tag, _)| *tag != "server.updateSettings")
    }

    #[test]
    fn a_mixed_list_is_shown_in_groups_and_nothing_gets_lost() {
        let mixed = json!([
            choice("b", "old"),
            choice("x", "m"),
            choice("gone", "claude-9"),
            choice("a", "m"),
            choice("b", "m")
        ]);
        let (mut app, mut wire) = window(mixed.clone());
        let shown = app.shelves();
        assert_eq!(told(&shown), ["claudeAgent: b gone a b #1 | c", "codex: x | y"]);
        // Only a drag writes it in groups.
        let mut time = 0.0;
        draw(&mut app, &mut time, Page::Settings, Vec::new());
        assert!(is_quiet(&mut wire) && app.config.settings["accountPriority"] == mixed);
        let flat: Vec<_> = flat(&shown).into_iter().map(|one| (one.instance_id, one.model)).collect();
        let wanted = [("b", "old"), ("gone", "claude-9"), ("a", "m"), ("b", "m"), ("x", "m")];
        assert_eq!(flat, wanted.map(|(id, model)| (id.to_owned(), model.to_owned())));
        // The Settings page lists its accounts in the same order.
        let mut all = app.config.providers.clone();
        sort(&mut all, &app.config.providers, &app.config.settings);
        let all: Vec<_> = all.iter().filter_map(|it| it["instanceId"].as_str()).collect();
        assert_eq!(all, ["b", "a", "c", "x", "y"]);
    }

    #[test]
    fn accounts_and_groups_go_to_their_places() {
        let (app, _wire) = window(json!([choice("x", "m"), choice("a", "m"), choice("b", "m")]));
        let now = app.shelves();
        assert_eq!(told(&now), ["codex: x | y", "claudeAgent: a b | c"]);
        let put = |item: Item, slot| {
            let usual = |id: &str| app.usual_model(id);
            moved(&now, &item, slot, usual).map(|shelves| (told(&shelves), flat(&shelves)))
        };
        let account = |driver: &str, id: &str| Item::Account(driver.into(), id.into());
        assert_eq!(put(account(CLAUDE, "b"), 0).unwrap().0[1], "claudeAgent: b a | c");
        // Above the line it is in the order, with the usual model of the account, and below it is not.
        let (shown, saved) = put(account(CLAUDE, "c"), 1).unwrap();
        assert_eq!((shown[1].as_str(), saved[2].model.as_str()), ("claudeAgent: a c b |", "usual"));
        let (shown, saved) = put(account(CLAUDE, "a"), 3).unwrap();
        assert_eq!((shown[1].as_str(), saved.len()), ("claudeAgent: b | c a", 2));
        assert_eq!(put(Item::Group(CLAUDE.into()), 0).unwrap().0, ["claudeAgent: a b | c", "codex: x | y"]);
        assert_eq!(put(account(CLAUDE, "x"), 0), None, "not in the group of another provider");
        assert_eq!(put(account(CLAUDE, "gone"), 0), None);

        // A provider with nobody in the order brings its accounts when it goes up, and stays the same otherwise.
        let (app, _wire) = window(json!([choice("a", "m")]));
        let now = app.shelves();
        assert_eq!(told(&now), ["claudeAgent: a | b c", "codex: | x y"]);
        let put = |slot| moved(&now, &Item::Group("codex".into()), slot, |id| app.usual_model(id)).unwrap();
        assert_eq!(told(&put(0)), ["codex: x y", "claudeAgent: a | b c"]);
        let order: Vec<_> = flat(&put(0)).into_iter().map(|one| (one.instance_id, one.model)).collect();
        let wanted = [("x", "usual"), ("y", "usual"), ("a", "m")];
        assert_eq!(order, wanted.map(|(id, model)| (id.to_owned(), model.to_owned())));
        assert!(put(1) == now && put(2) == now);

        let heights = [40.0, 100.0, 20.0];
        let slots: Vec<_> =
            [-10.0, 19.0, 21.0, 89.0, 91.0, 149.0, 151.0, 900.0].map(|top| slot_at(&heights, top)).into();
        assert_eq!(slots, [0, 0, 1, 1, 2, 2, 3, 3]);
    }

    #[test]
    fn a_drag_is_saved_once_when_it_is_let_go() {
        // The head of Codex to 40, `x`, the line, `y`, and the room to 148. Then Claude: `a` from 188, `b` from 220.
        let (mut app, mut wire) = window(json!([choice("x", "m"), choice("a", "m"), choice("b", "m")]));
        let mut time = 0.0;
        take(&mut app, &mut time, Page::Settings, at(236.0), at(200.0));
        assert!(app.order.is_dragging() && is_quiet(&mut wire));
        draw(&mut app, &mut time, Page::Settings, vec![button(at(200.0), false)]);
        assert!(!app.order.is_dragging());
        let (id, payload) = wire.asked("server.updateSettings");
        let wanted = json!([choice("x", "m"), choice("b", "m"), choice("a", "m")]);
        assert_eq!(payload, json!({ "patch": { "accountPriority": wanted } }));
        assert_eq!(ids(&app), ["x", "b", "a"], "seen at once");
        draw(&mut app, &mut time, Page::Settings, Vec::new());
        assert!(is_quiet(&mut wire));
        app.finish(id, Err("No.".into()));
        assert_eq!(ids(&app), ["x", "a", "b"], "it was refused");

        // The whole group of Claude above that of Codex, on the page of the limits.
        let head = 40.0 + app.order_row_height(Page::Usage, &one("x")) * 2.0 + LINE + 12.0 + 20.0;
        let mut time = 100.0;
        take(&mut app, &mut time, Page::Usage, at(head), at(10.0));
        draw(&mut app, &mut time, Page::Usage, vec![button(at(10.0), false)]);
        wire.asked("server.updateSettings");
        assert_eq!(ids(&app), ["a", "b", "x"]);
    }

    #[test]
    fn a_provider_with_nobody_in_the_order_can_be_dragged_to_the_top() {
        // The head of Claude to 40, `a`, the line, `b`, `c`, and the room to 180. Then the head of Codex.
        let (mut app, mut wire) = window(json!([choice("a", "m")]));
        let mut time = 0.0;
        take(&mut app, &mut time, Page::Settings, at(200.0), at(10.0));
        draw(&mut app, &mut time, Page::Settings, vec![button(at(10.0), false)]);
        wire.asked("server.updateSettings");
        assert_eq!(ids(&app), ["x", "y", "a"]);
        // Down it has nowhere to go.
        let (mut app, mut wire) = window(json!([choice("a", "m")]));
        let mut time = 0.0;
        take(&mut app, &mut time, Page::Settings, at(200.0), at(400.0));
        draw(&mut app, &mut time, Page::Settings, vec![button(at(400.0), false)]);
        assert!(!app.order.is_dragging() && is_quiet(&mut wire) && ids(&app) == ["a"]);
    }

    #[test]
    fn the_mouse_is_a_hand_that_closes_when_it_takes_something() {
        let (mut app, _wire) = window(json!([choice("a", "m"), choice("b", "m")]));
        let ctx = app.ctx.clone();
        let mut time = 0.0;
        let mut icon = |events: Vec<Event>| {
            time += 0.3;
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(700.0, 700.0));
            let input = RawInput { screen_rect: Some(screen), time: Some(time), events, ..RawInput::default() };
            let mut output = ctx.run_ui(input, |ui| {
                theme::install(ui.ctx());
                app.order_list(ui, Page::Settings, 0.0, 600.0, 0.0);
            });
            output.textures_delta.clear();
            output.platform_output.cursor_icon
        };
        icon(Vec::new());
        // The head of the provider, and then an account in it.
        for place in [at(20.0), at(56.0)] {
            icon(vec![Event::PointerMoved(place)]);
            assert_eq!(icon(Vec::new()), CursorIcon::Grab);
            icon(vec![button(place, true)]);
            assert_eq!(icon(Vec::new()), CursorIcon::Grabbing);
            icon(vec![Event::PointerMoved(place + vec2(0.0, 12.0))]);
            assert_eq!(icon(Vec::new()), CursorIcon::Grabbing);
            icon(vec![Event::PointerMoved(place)]);
            icon(vec![button(place, false)]);
            assert_eq!(icon(Vec::new()), CursorIcon::Grab);
        }
        // The cross of the account, also while it is pressed, and then the page beside the boxes.
        let cross = pos2(600.0 - SIDE - 20.0, 56.0);
        for events in [vec![Event::PointerMoved(cross)], vec![button(cross, true)]] {
            icon(events);
            assert_eq!(icon(Vec::new()), CursorIcon::PointingHand);
        }
        icon(vec![Event::PointerMoved(pos2(650.0, 56.0))]);
        icon(vec![button(pos2(650.0, 56.0), false)]);
        assert_eq!(icon(Vec::new()), CursorIcon::Default);
    }

    fn one(id: &str) -> One {
        One { key: id.into(), id: id.into(), choice: None }
    }

    #[test]
    fn escape_a_button_and_a_changed_list_do_no_harm() {
        let (mut app, mut wire) = window(json!([choice("a", "m"), choice("b", "m")]));
        let mut time = 0.0;
        let page = Page::Settings;
        // `a` from 40 and `b` from 72.
        take(&mut app, &mut time, page, at(56.0), at(96.0));
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        draw(&mut app, &mut time, page, vec![escape]);
        draw(&mut app, &mut time, page, vec![Event::PointerMoved(at(101.0))]);
        draw(&mut app, &mut time, page, vec![button(at(101.0), false)]);
        assert!(!app.order.is_dragging() && is_quiet(&mut wire));

        // The cross at the end of the row takes no drag.
        let cross = pos2(600.0 - SIDE - 20.0, 56.0);
        take(&mut app, &mut time, page, cross, cross + vec2(0.0, 40.0));
        assert!(!app.order.is_dragging());
        draw(&mut app, &mut time, page, vec![button(cross + vec2(0.0, 40.0), false)]);
        assert!(is_quiet(&mut wire));

        // Another account goes away and new limits come while `b` is dragged up.
        take(&mut app, &mut time, page, at(88.0), at(46.0));
        app.config.providers[2]["usageLimits"]["windows"][0]["usedPercent"] = json!(90);
        app.config.settings["accountPriority"] = json!([choice("c", "m"), choice("a", "m"), choice("b", "m")]);
        draw(&mut app, &mut time, page, Vec::new());
        draw(&mut app, &mut time, page, vec![button(at(46.0), false)]);
        assert_eq!(ids(&app), ["b", "c", "a"]);
        wire.asked("server.updateSettings");
        // What is dragged goes away itself.
        take(&mut app, &mut time, page, at(56.0), at(96.0));
        app.config.settings["accountPriority"] = json!([choice("c", "m"), choice("a", "m")]);
        app.config.providers.retain(|it| it["instanceId"] != "b");
        app.order.sent = None;
        draw(&mut app, &mut time, page, Vec::new());
        draw(&mut app, &mut time, page, vec![button(at(96.0), false)]);
        assert!(ids(&app) == ["c", "a"] && is_quiet(&mut wire));
    }

    #[test]
    fn the_keyboard_moves_the_row_that_has_the_focus() {
        let (mut app, mut wire) = window(json!([]));
        assert!(app.about_order().starts_with("No account"));
        let mut time = 0.0;
        let page = Page::Settings;
        let press =
            |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::ALT };
        // Nobody is in the order: the line is the first row of Codex, from 40, and `x` stands from 68.
        for events in
            [vec![], vec![Event::PointerMoved(at(84.0))], vec![button(at(84.0), true)], vec![button(at(84.0), false)]]
        {
            draw(&mut app, &mut time, page, events);
        }
        assert!(is_quiet(&mut wire), "a click alone changes nothing");
        draw(&mut app, &mut time, page, vec![press(Key::ArrowUp)]);
        assert_eq!(ids(&app), ["x"]);
        let (first, _) = wire.asked("server.updateSettings");
        draw(&mut app, &mut time, page, vec![press(Key::ArrowUp)]);
        assert!(is_quiet(&mut wire), "it is at the top");
        draw(&mut app, &mut time, page, vec![press(Key::ArrowDown)]);
        assert!(ids(&app).is_empty());
        // The server tells of the first change after the second one was made.
        app.config.settings["accountPriority"] = json!([choice("x", "usual")]);
        app.keep_order();
        assert!(ids(&app).is_empty());
        let (second, _) = wire.asked("server.updateSettings");
        app.finish(first, Ok(json!({})));
        app.finish(second, Err("No.".into()));
        assert_eq!(ids(&app), ["x"], "what the server has counts again");
    }

    #[test]
    fn chats_follow_the_order_that_was_dragged() {
        let (mut app, mut wire) = window(json!([choice("a", "usual"), choice("b", "usual"), choice("c", "usual")]));
        let mut time = 0.0;
        // `c` from 104 to the top.
        take(&mut app, &mut time, Page::Settings, at(120.0), at(46.0));
        draw(&mut app, &mut time, Page::Settings, vec![button(at(46.0), false)]);
        let (_, payload) = wire.asked("server.updateSettings");
        let settings = payload["patch"].clone();
        let mut providers = app.config.providers.clone();
        let used = |providers: &mut Vec<Value>, id: &str| {
            let it = providers.iter_mut().find(|it| it["instanceId"] == id).unwrap();
            it["usageLimits"]["windows"][0]["usedPercent"] = json!(100);
        };
        let next = |providers: &[Value], id: &str| {
            let next = slop_factory_server::for_new_thread(&settings, providers, "p", &choice(id, "usual"));
            next.map(|next| next["instanceId"].as_str().unwrap_or_default().to_owned())
        };
        assert_eq!(next(&providers, "a"), None);
        used(&mut providers, "a");
        assert_eq!(next(&providers, "a").as_deref(), Some("c"));
        used(&mut providers, "c");
        assert_eq!(next(&providers, "a").as_deref(), Some("b"));
    }

    #[test]
    fn both_pages_draw_the_order() {
        let (mut app, _wire) = window(json!([choice("a", "usual"), choice("gone", "m")]));
        app.config.providers[3]["usageLimits"] = json!({ "windows": [], "unavailable": { "reason": "probeFailed" } });
        for sheet in [Sheet::Settings, Sheet::Usage] {
            app.open_sheet(sheet);
            let ctx = app.ctx.clone();
            for time in 0..4 {
                let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 1400.0));
                let input = RawInput { screen_rect: Some(screen), time: Some(f64::from(time)), ..RawInput::default() };
                ctx.run_ui(input, |ui| {
                    theme::install(ui.ctx());
                    app.sheet_window(ui);
                })
                .textures_delta
                .clear();
            }
            assert_eq!(app.sheet, Some(sheet));
        }
    }
}
