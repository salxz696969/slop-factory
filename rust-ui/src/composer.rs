//! The message box, with everything that is sent from it, and the page for a new thread.

use crate::app::{App, Asked, Topic, new_id};
use crate::bar::{icon_button, icon_control, square};
use crate::drafts::{Editing, Unsent, answer_key};
use crate::keyboard::line as menu_line;
use crate::model::{Conversation, ModelSelection, Request, Thread};
use crate::peek::Keyed;
use crate::reader::Hint;
use crate::theme::{self, Icon, Type, body, icons, rgb, sm, tint, xs};
use eframe::egui::{self, Color32, Key, Modifiers, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const PLACEHOLDER: &str = "Ask anything. @ files, $ skills, / commands, ! shell";
/// The box grows with its text up to this height, and scrolls after that.
const MOST_TEXT: f32 = 230.0;
/// How much of the page above the box is for a tip: 2 above its card of 34, and 8 below it.
pub const PLACE_FOR_TIP: f32 = 44.0;
/// A question that is only one line.
const SMALL_QUESTION: f32 = 43.5;

const MODES: [(&str, &str, &str, Icon); 4] = [
    ("approval-required", "Supervised", "Ask before commands and file changes.", icons::LOCK),
    ("auto-accept-edits", "Auto-accept edits", "Auto-approve edits, ask before other actions.", icons::PENCIL),
    ("auto", "Auto", "Supported providers approve routine actions; others still ask.", icons::SHIELD_CHECK),
    ("full-access", "Full access", "Allow commands and edits without prompts.", icons::SHIELD_OFF),
];

/// What the person chose and typed besides the text, which is kept with the drafts.
#[derive(Default)]
pub struct Composer {
    /// The frame of the message box in the last picture.
    pub place: Option<Rect>,
    /// Choices for the next message, by thread or by project for a new thread.
    pub models: BTreeMap<String, ModelSelection>,
    pub modes: BTreeMap<String, String>,
    /// Threads whose access is being changed: how many answers are missing, and what was sent meanwhile.
    changing: BTreeMap<String, (u32, Vec<Held>)>,
    /// The branch a new thread starts a worktree from, by project.
    pub worktrees: BTreeMap<String, String>,
    /// The folder of another thread that a new one works in too, by project.
    pub folders: BTreeMap<String, String>,
    pub picker: crate::picker::Picker,
    pub search: String,
    /// The list of models opens in the next picture.
    pub show_models: bool,
    /// The choice of the access lies over the list of models.
    pub picks_mode: bool,
    /// The sizes of the context lie over it.
    pub picks_size: bool,
    /// The thread whose work in the background is listed over the box.
    pub lists_work: Option<String>,
    /// What is typed as an own size of the context.
    pub own_size: String,
    /// The menu of the box that a key asked for: "mode", "context", "workspace" or "branch".
    pub opens: Option<&'static str>,
    /// The list of models opens with the keyboard on the slider of the effort.
    takes_effort: bool,
    /// The menu that a key opened begins at the line that is chosen now.
    marks: bool,
    /// The next new thread starts behind the page for new ones.
    stays: bool,
    pub focus: bool,
    /// The text of the box in the last picture. Another one was put there, so the cursor goes to its end.
    pub last: String,
    /// Which draft that was. What can be undone belongs to it.
    shown: String,
    pub recalled: Option<crate::recall::Recalled>,
    /// A steer brought back into the box. It is not kept across a restart.
    pub taking: Option<crate::recall::Taking>,
    /// The next picture selects the whole box. Moving the cursor to the end would undo that.
    pub select_text: bool,
    pub height: f32,
    /// The thread whose message box and conversation were in the last picture. What changes there from now on moves.
    pub ready: Option<String>,
    /// How high the question above the box was in the last picture.
    question: f32,
    /// The page for a new thread becomes that thread, or comes instead of one, so the box goes to its place.
    pub moves: bool,
    /// A new thread that was just sent from the draft page and is already shown as a conversation while starting.
    pub launching: Option<Launching>,
}

/// The optimistic launch state while `orchestration.launchThread` is on its way to the server.
pub struct Launching {
    pub draft: String,
    pub thread: String,
    pub stop: bool,
}

/// A message as it was when the person sent it, which waits until the access of its thread is changed.
pub struct Held {
    pub unsent: Unsent,
    /// What it says about its files.
    pub files: Vec<Value>,
    pub model: ModelSelection,
    pub queued: bool,
    pub kind: Kind,
}

/// What a message that waits does.
pub enum Kind {
    Message,
    /// It starts a side chat, which floats or not.
    Side(bool),
    /// It goes on with this reply, which was stopped or ended at a limit, and with what waits behind it.
    GoOn(String, bool),
}

impl Composer {
    /// Keeps a message until the access of its thread is changed. Gives it back when nothing is changing.
    pub fn hold(&mut self, thread: &str, held: Held) -> Option<Held> {
        match self.changing.get_mut(thread) {
            Some((_, waiting)) => waiting.push(held),
            None => return Some(held),
        }
        None
    }

    pub fn held(&self) -> impl Iterator<Item = (&String, &Unsent)> {
        self.changing.iter().flat_map(|(thread, (_, held))| held.iter().map(move |held| (thread, &held.unsent)))
    }

    /// The choices for a new thread that did not start.
    pub fn put_choices(
        &mut self,
        key: &str,
        model: Option<ModelSelection>,
        mode: Option<String>,
        worktree: Option<String>,
    ) {
        if let Some(mode) = mode {
            self.modes.entry(key.to_owned()).or_insert(mode);
        }
        if let Some(model) = model {
            self.models.entry(key.to_owned()).or_insert(model);
        }
        if let Some(worktree) = worktree {
            self.worktrees.entry(key.to_owned()).or_insert(worktree);
        }
    }

    /// A new thread starts with this model, or the usual one, and with the usual access and folder.
    pub fn start_over(&mut self, key: &str, model: Option<ModelSelection>) {
        match model {
            Some(model) => self.models.insert(key.to_owned(), model),
            None => self.models.remove(key),
        };
        self.modes.remove(key);
        self.worktrees.remove(key);
        self.folders.remove(key);
    }
}

/// The line under the list of models that sets the effort: its name, the slider, and the level. Gives the level that
/// is chosen now. `take` gives it the keyboard.
fn effort_slider(ui: &mut Ui, area: Rect, levels: &[&Value], at: usize, take: bool) -> usize {
    use crate::motion;
    let painter = ui.painter().clone();
    let middle = area.center().y;
    icons::GAUGE.draw(&painter, pos2(area.left() + 21.0, middle), 15.0, theme::muted());
    let named = sm(theme::muted()).weight(500.0).lay(&painter, "Effort", 80.0);
    let name_end = area.left() + 34.0 + named.size().x;
    painter.galley(pos2(area.left() + 34.0, middle - named.size().y / 2.0), named, theme::muted());
    let track = Rect::from_min_max(pos2(name_end + 18.0, middle - 11.0), pos2(area.right() - 104.0, middle + 11.0));
    let id = ui.scope_id().with("effort slider");
    let response = ui.interact(track.expand2(vec2(5.0, 7.0)), id, Sense::click_and_drag());
    if take {
        response.request_focus();
    }
    let last = levels.len() - 1;
    let mut next = at;
    if response.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() },
            )
        });
        let close = ui.input_mut(|input| {
            let mut key = |k| input.consume_key(Modifiers::NONE, k);
            if key(Key::ArrowLeft) || key(Key::ArrowDown) {
                next = at.saturating_sub(1);
            } else if key(Key::ArrowRight) || key(Key::ArrowUp) {
                next = (at + 1).min(last);
            } else if key(Key::Home) {
                next = 0;
            } else if key(Key::End) {
                next = last;
            }
            key(Key::Enter) || key(Key::Escape)
        });
        if close {
            ui.close();
        }
    }
    let start = track.left() + 11.0;
    let travel = track.width() - 22.0;
    if (response.is_pointer_button_down_on() || response.clicked() || response.drag_stopped())
        && let Some(pos) = response.interact_pointer_pos()
    {
        response.request_focus();
        next = (((pos.x - start) / travel).clamp(0.0, 1.0) * last as f32).round() as usize;
    }
    let label = levels[next]["label"].as_str().or_else(|| levels[next]["id"].as_str()).unwrap_or_default();
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::slider(enabled, next as f64, format!("Effort: {label}")));
    crate::keyboard::ring(&painter, &response, 11.0);
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let words = sm(theme::text()).weight(600.0).lay(&painter, label, 88.0);
    painter.galley(pos2(area.right() - 14.0 - words.size().x, middle - words.size().y / 2.0), words, theme::text());
    let part = motion::toward(ui.ctx(), id.with("thumb"), next as f32 / last as f32, motion::EFFORT);
    let thumb = pos2(start + travel * part, middle);
    theme::fill(&painter, track, 11.0, theme::popup_control());
    theme::fill(&painter, track.with_max_x(thumb.x + 11.0), 11.0, theme::primary());
    theme::outline(&painter, track, 11.0, tint(theme::text(), 0.08));
    for i in 0..=last {
        let x = start + travel * i as f32 / last as f32;
        let color = if x < thumb.x { tint(theme::on_primary(), 0.55) } else { tint(theme::text(), 0.3) };
        painter.circle_filled(pos2(x, middle), 2.0, color);
    }
    painter.circle_filled(thumb + vec2(0.0, 1.0), 8.8, tint(Color32::BLACK, 0.18));
    painter.circle_filled(thumb, 8.3, theme::on_primary());
    next
}

/// How high the line of the effort is in the list of models.
pub const EFFORT_LINE: f32 = 46.0;
/// A bar for each level of the effort beside the name of the model, and the step from one to the next.
const BAR: (f32, f32) = (3.0, 5.0);

/// How wide the bars of so many levels are, with the space before them.
fn bars_width(levels: usize) -> f32 {
    if levels == 0 { 0.0 } else { 7.0 + levels as f32 * BAR.1 }
}

fn text_of(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// `Claude Sonnet 5.6` is `Sonnet 5.6` in the box, and `GPT-6 Luna` is `6 Luna`.
pub fn short(name: &str) -> &str {
    split_trailing_effort(name).0.trim_start_matches("Claude ").trim_start_matches("GPT-")
}

/// Splits a trailing parenthesized effort like `Gemini Neon (High)` into `("Gemini Neon", Some("High"))`
/// when a model does not expose a separate effort option.
fn split_trailing_effort(name: &str) -> (&str, Option<&str>) {
    let trimmed = name.trim();
    let Some(rest) = trimmed.strip_suffix(')') else { return (trimmed, None) };
    let Some((head, tail)) = rest.rsplit_once(" (") else { return (trimmed, None) };
    let label = match tail.trim().to_ascii_lowercase().as_str() {
        "minimal" => "Minimal",
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" | "extra high" => "Extra High",
        "max" => "Max",
        _ => return (trimmed, None),
    };
    let head = head.trim();
    if head.is_empty() { (trimmed, None) } else { (head, Some(label)) }
}

/// The company's own mark. A colored file is drawn as published. Claude keeps its orange.
pub fn brand(driver: &str) -> Option<(Icon, Color32)> {
    let icon = match driver {
        "claudeAgent" => Icon('\u{e001}'),
        "codex" => Icon('\u{e000}'),
        "cursor" => Icon('\u{e002}'),
        "antigravity" => Icon('\u{e003}'),
        other => return theme::agent_mark(other).map(|icon| (icon, logo_color(other))),
    };
    Some((icon, logo_color(driver)))
}

/// Claude already has its orange. A black mark stays the color of the window, which is how the company draws it.
fn logo_color(driver: &str) -> Color32 {
    match driver {
        "claudeAgent" => rgb(0xd97757),
        "cursor" => theme::icon(),
        _ => theme::text(),
    }
}

/// The logo of a provider beside the name of a model, without the color of an account.
pub fn provider_logo(painter: &egui::Painter, center: egui::Pos2, driver: &str) {
    let (icon, color) = brand(driver).unwrap_or((icons::BOT, theme::muted()));
    icon.brand_or_icon(painter, center, 16.0, color);
}

impl App {
    /// The key under which the text and choices of the open page are kept.
    /// Duplicate project tabs get their own key prefix so two tabs viewing the same thread keep independent drafts.
    pub fn draft_key(&self) -> String {
        if let Some(tab) = self.stored.active_tab().filter(|tab| tab.is_distinct()) {
            return match &self.open {
                Some(thread) => format!("tab:{}:{thread}", tab.id),
                None => format!("tab:{}:new", tab.id),
            };
        }
        match &self.open {
            Some(thread) => thread.clone(),
            None => format!("new:{}", self.project_id().unwrap_or_default()),
        }
    }

    /// The key of what the box holds: the draft, or the answer to the question that is open.
    pub fn box_key(&self) -> String {
        let key = self.draft_key();
        match self.conversation.open_request().filter(|request| request.kind == "user_input") {
            Some(request) => answer_key(&key, &request.id),
            None => key,
        }
    }

    pub fn chosen_model(&self) -> ModelSelection {
        let key = self.draft_key();
        if let Some(choice) = self.composer.models.get(&key) {
            return choice.clone();
        }
        if let Some(thread) = self.open_thread() {
            return thread.model_selection.clone();
        }
        // The conversation can appear before the new thread reaches the sidebar.
        let current = &self.conversation.thread;
        let id = self.open.as_ref().or_else(|| {
            self.composer.launching.as_ref().filter(|launch| launch.draft == key).map(|launch| &launch.thread)
        });
        if id == Some(&current.id) && !current.model_selection.model.is_empty() {
            return current.model_selection.clone();
        }
        self.new_model()
    }

    pub fn chosen_mode(&self) -> String {
        let own = || self.open_thread().map(|thread| thread.runtime_mode.clone());
        let usual = || self.config.settings["defaultRuntimeMode"].as_str().unwrap_or("full-access").to_owned();
        self.composer.modes.get(&self.draft_key()).cloned().or_else(own).unwrap_or_else(usual)
    }

    pub fn model_entry(&self, choice: &ModelSelection) -> Option<&Value> {
        let models = self.config.provider(&choice.instance_id)?["models"].as_array()?;
        let has_alias = |model: &Value| {
            model["aliases"].as_array().is_some_and(|all| all.iter().any(|alias| alias == choice.model.as_str()))
        };
        models.iter().find(|model| model["slug"] == choice.model.as_str() || has_alias(model))
    }

    /// The canonical slug of a chosen model, resolving aliases such as legacy effort-suffixed slugs.
    pub fn canonical_model(&self, choice: &ModelSelection) -> String {
        let slug = self.model_entry(choice).and_then(|model| model["slug"].as_str());
        slug.map_or_else(|| choice.model.clone(), str::to_owned)
    }

    pub fn model_name(&self, choice: &ModelSelection) -> String {
        let known = self.model_entry(choice).and_then(|model| model["name"].as_str());
        known.unwrap_or(&choice.model).to_owned()
    }

    /// The options of a model where one of several values is chosen, such as how much it thinks.
    pub fn choices<'a>(&'a self, choice: &ModelSelection) -> Vec<&'a Value> {
        let options = self.model_entry(choice).and_then(|model| model["capabilities"]["optionDescriptors"].as_array());
        options.into_iter().flatten().filter(|option| option["type"] == "select").collect()
    }

    pub fn chosen_option(choice: &ModelSelection, option: &Value) -> Option<String> {
        let values = option["options"].as_array()?;
        let has = |id: &str| values.iter().any(|value| value["id"] == id);
        let set = choice.options.as_ref().and_then(Value::as_array).into_iter().flatten();
        let set = set.clone().find(|one| one["id"] == option["id"]).and_then(|one| one["value"].as_str());
        let set = set.filter(|id| has(id));
        let from_slug = || {
            if option["id"] != "effort" && option["id"] != "reasoningEffort" {
                return None;
            }
            let mut ids = values.iter().filter_map(|value| value["id"].as_str());
            ids.find(|id| choice.model.strip_suffix(id).is_some_and(|head| head.ends_with('-')))
        };
        let usual = || values.iter().find(|value| value["isDefault"] == true).and_then(|value| value["id"].as_str());
        Some(set.or_else(from_slug).or_else(usual)?.to_owned())
    }

    pub fn effort_option(&self, choice: &ModelSelection) -> Option<&Value> {
        self.choices(choice).into_iter().find(|one| matches!(one["id"].as_str(), Some("effort" | "reasoningEffort")))
    }

    pub fn effort_name(&self, choice: &ModelSelection) -> Option<String> {
        let option = self.effort_option(choice)?;
        let chosen = Self::chosen_option(choice, option)?;
        let value = option["options"].as_array()?.iter().find(|value| value["id"] == chosen.as_str())?;
        Some(value["label"].as_str().unwrap_or(&chosen).to_owned())
    }

    pub fn has_text(&self) -> bool {
        !self.stored.draft(&self.box_key()).trim().is_empty()
    }

    pub fn ui_busy(&self) -> bool {
        let works = self.conversation.live_run().is_some() && !self.is_outside_open();
        works || self.open_thread().is_some_and(Thread::is_running)
    }

    /// A new thread was just sent from this draft page and is already shown as a conversation.
    pub fn is_launching(&self) -> bool {
        self.open.is_none() && self.composer.launching.as_ref().is_some_and(|it| it.draft == self.draft_key())
    }

    /// The message box in the lower part of the conversation, or in the middle for a new thread.
    /// Gives how much room it takes.
    pub fn composer(&mut self, ui: &mut Ui, area: Rect) -> f32 {
        let (left, width) = crate::timeline::column(area);
        let (key, holds) = (self.draft_key(), self.box_key());
        if self.conversation.loaded {
            self.stored.end_answers(&key, Some(&holds));
        }
        self.recall_keys(ui, &holds);
        if self.composer.taking.as_ref().is_some_and(|taking| taking.draft != key) {
            self.end_take();
        }
        let mut text = self.stored.draft(&holds).to_owned();
        if text != self.composer.last || holds != self.composer.shown {
            let select = std::mem::take(&mut self.composer.select_text);
            self.place_cursor(ui, text.chars().count(), select);
            // Ctrl+Z must not bring the words of another thread.
            self.forget_undo(ui);
            self.composer.shown.clone_from(&holds);
        }
        let request = self.conversation.open_request().cloned();
        let question = request.as_ref().filter(|request| request.kind == "user_input").cloned();
        let settles = self.settles();
        let id = ui.scope_id().with("room of the box");
        let ahead = |ui: &Ui, name: &str, goal: f32, motion, at_once| {
            crate::motion::ahead(ui.ctx(), id.with(name), goal, motion, at_once)
        };
        let files_room = self.files_room(width - 34.0);
        // In a low window the box scrolls earlier, so that it never lies over the heading.
        let most = (area.height() - 98.0 - files_room).clamp(46.0, MOST_TEXT);
        let text_height = self.composer.height.clamp(46.0, most);
        let edit_height = ahead(ui, "text", text_height, crate::motion::ROOM, settles);
        let files = ahead(ui, "files", files_room, crate::motion::ROOM, settles);
        let height = 17.0 + files + edit_height + 53.0;
        // It stands below a thread, and in the middle of the page for a new one. Between them it glides.
        let under = if crate::look::current().old_chrome { 36.0 } else { 20.0 };
        let below = area.bottom() - under - height;
        // In a low window it stands lower, so that the first words and the mascot have room over it.
        let middle = (area.center().y - 79.0).max(area.top() + 262.0).min(area.bottom() - 60.0 - height);
        let draft_page = self.open.is_none() && !self.is_launching();
        let up = f32::from(u8::from(draft_page));
        let up = ahead(ui, "place", up, crate::motion::LAUNCH, settles && !self.composer.moves);
        let top = below + (middle - below) * up;
        let frame = Rect::from_min_size(pos2(left, top), vec2(width, height));
        self.composer.place = Some(frame);
        // Anywhere in the box is a click on its text. What lies over it takes its own clicks.
        if ui.interact(frame, ui.scope_id().with("box"), Sense::click_and_drag()).clicked() {
            self.composer.focus = true;
        }
        let mut taken = area.bottom() - frame.top();
        let edits = question.is_none() && self.stored.editing.contains_key(&key);
        let taking =
            question.is_none() && !edits && self.composer.taking.as_ref().is_some_and(|taking| taking.draft == key);
        let answers = question.is_none() && !edits;
        let replies = answers && self.stored.replies.contains_key(&key);
        let limited = answers && self.conversation.limit().is_some();
        // The room of the tip is always there. What matters more takes it, and slides over the tip that fades.
        let (box_room, tip) = (taken, self.tip_room(area));
        if tip > 0.0 {
            self.tip_line(ui, frame, edits || replies || limited);
        }
        // What stands on the box comes out from behind it and goes back there.
        let clip = ui.clip_rect();
        ui.set_clip_rect(clip.with_max_y(clip.bottom().min(frame.bottom() - 8.0)));
        let panel = id.with(("question", &key));
        let travel = if question.is_some() { 0.0 } else { self.composer.question };
        let (shown, high) =
            crate::motion::passing(ui, panel, (question.is_some(), settles), (crate::motion::FOLD, travel), |ui, _| {
                question
                    .as_ref()
                    .map_or(0.0, |question| self.question_panel(ui, frame, area.top() + 4.0, question, settles))
            });
        self.composer.question = high.unwrap_or(self.composer.question);
        taken += if high.is_some() { self.composer.question } else { self.composer.question * shown };
        if question.is_some() {
            text = self.stored.draft(&holds).to_owned();
        }
        let strip = crate::replies::STRIP;
        let mut stands =
            |app: &mut App, name: &str, there: bool, high: f32, draw: &mut dyn FnMut(&mut App, &mut Ui, Rect)| {
                let place = frame.translate(vec2(0.0, area.bottom() - taken - frame.top()));
                let shown = crate::motion::passing(
                    ui,
                    id.with((name, &key)),
                    (there, settles),
                    (crate::motion::FOLD, high),
                    |ui, down| draw(app, ui, place.translate(vec2(0.0, down))),
                );
                taken += high * shown.0;
            };
        stands(self, "edit", edits, strip, &mut |app, ui, place| app.edit_strip(ui, place, &key));
        stands(self, "take", taking, strip, &mut |app, ui, place| app.take_strip(ui, place));
        stands(self, "reply", replies, strip, &mut |app, ui, place| app.reply_strip(ui, place));
        let limit_height = crate::limited::bar_height(frame);
        stands(self, "limit", limited, limit_height, &mut |app, ui, place| app.limit_bar(ui, place));
        ui.set_clip_rect(clip);
        let strips = taken - box_room;
        let taken = taken + tip * (1.0 - strips / strip).max(0.0);
        if edits || taking {
            // Without an edit the box holds something else now. The cross puts the old text back.
            text = self.stored.draft(&key).to_owned();
        }
        if taking && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape)) {
            self.end_take();
            text = self.stored.draft(&key).to_owned();
        }
        let page = ui.scope_id().with("page for a new thread");
        if !draft_page {
            crate::motion::passing(ui, page, (false, false), (crate::motion::PAGE, -10.0), |_, _| {});
        }
        let painter = ui.painter().clone();
        // The pet stands on the box when nothing else does.
        let look = &self.stored.look;
        let has_pet = look.pets && look.pet_place == crate::look::PetPlace::Chat;
        let has_pet = has_pet && !self.is_side && !draft_page && up < 0.01 && width >= 380.0;
        if has_pet && strips < 1.0 {
            let mood = self.open_thread().map_or(crate::pets::Mood::Awake, |thread| self.mood_of(thread));
            // "Scroll to end" has its place at the right end.
            let floor = frame.with_min_y(self.tip_top(frame)).with_max_x(frame.right() - 120.0);
            crate::pets::on_floor(ui, floor, &look.pet, &look.hat, mood, self.conversation.items.len());
        }
        crate::glass::pane(&painter, frame, 16.0, theme::composer());
        if let Some(ring) = self.composer_ring {
            theme::outline_of(&painter, frame, 16.0, 2.0, ring);
        } else {
            theme::outline(&painter, frame, 16.0, theme::border());
        }

        let hint = match &request {
            Some(request) if request.kind == "user_input" && width < 300.0 => "Your own answer, or leave it blank",
            Some(request) if request.kind == "user_input" => {
                "Type your own answer, or leave this blank to use the selected option"
            }
            Some(_) if !self.stored.editing.contains_key(&key) => "Send feedback to decline this request",
            // In the narrowest side chat the whole one would run into the buttons below.
            _ if self.is_outside_open() => "Go on from here",
            _ if width < 230.0 => "Ask anything",
            _ => PLACEHOLDER,
        };
        self.attached_files(ui, frame.min + vec2(17.0, 17.0), width - 34.0, settles);
        if let Some(cursor) = self.menu_keys(ui, &mut text) {
            self.set_cursor(ui, cursor);
        }
        let sends = self.edit(ui, frame.with_min_y(top + files), &mut text, hint, (text_height, most));
        if let Some(cursor) = self.menu_list(ui, frame, &mut text) {
            self.set_cursor(ui, cursor);
            self.stored.set_draft(&holds, text.clone());
            self.composer.focus = true;
        }
        if holds == key && self.taking_matches(&key) && text.trim().is_empty() && !self.has_files() {
            self.drop_taken_steer(None);
        }
        let bottom = frame.bottom();
        let clip = square(left + 9.0, bottom - if question.is_some() { 37.0 } else { 41.0 }, 28.0);
        if icon_control(ui, clip, "Attach files", icons::PAPERCLIP, 16.0, theme::muted())
            .keys(self, "Attach files", "composer.attach")
            .clicked()
        {
            self.choose_files();
        }
        // Left of the names of the model and the rest. What runs in the background needs at least its number there.
        let works = !self.background_work().is_empty();
        let tools = if works { 45.0 + crate::work::LEAST } else { 45.0 };

        let busy = self.ui_busy();
        let mut right = frame.right();
        let empty = text.trim().is_empty() && (!self.has_files() || request.is_some());
        let picked =
            question.is_some() && self.stored.answers.get(&holds).is_some_and(|answers| !answers.picked.is_empty());
        let mut goes_on = false;
        let mut clicked_send = false;
        if question.is_some() {
            if !busy {
                right += 37.0;
            } else {
                let place = square(right - 37.0, bottom - 37.0, 28.0);
                if !self.is_side {
                    self.peek.record(place, "thread.stop");
                }
                let motion = (crate::motion::COLORS, 0.0);
                let hint = self.with_keys("Stop reply with an empty message box", "thread.stop");
                let stop = |ui: &mut Ui, _| stop_button(ui, place, &hint);
                if crate::motion::passing(ui, id.with("small stop"), (true, settles), motion, stop).1 == Some(true) {
                    self.log_command("thread.stop", None);
                    self.stop();
                }
            }
            let ready = !empty || picked;
            let submit = Rect::from_min_size(pos2(right - 113.86, bottom - 37.0), vec2(70.86, 28.0));
            let response = ui.interact(submit, ui.scope_id().with("submit"), Sense::click());
            crate::motion::passing(ui, id.with("submit"), (true, settles), (crate::motion::COLORS, 0.0), |ui, _| {
                let goal = if ready { 1.0 } else { 0.64 };
                let shown = crate::motion::toward(ui.ctx(), response.id.with("on"), goal, crate::motion::COLORS);
                let since = crate::motion::mark(ui);
                let fill = theme::mix(theme::primary(), shown, theme::composer());
                crate::key::key(ui, &response, submit, 10.0, fill);
                let words = sm(theme::on_primary()).weight(600.0).lay(ui.painter(), "Submit", 80.0);
                ui.painter().galley(submit.center() - words.size() / 2.0, words, theme::on_primary());
                crate::motion::press(ui, &response, since);
            });
            if ready && response.on_hover_cursor(egui::CursorIcon::PointingHand).hint("Submit answer (Enter)").clicked()
            {
                self.send(false);
                return taken;
            }
            right -= 119.86;
        } else {
            let round = square(right - 45.0, bottom - 45.0, 36.0);
            let what = if busy && empty {
                Round::Stop
            } else if empty && !self.stored.editing.contains_key(&key) && self.conversation.can_go_on() {
                Round::GoOn
            } else {
                Round::Send
            };
            let on = what != Round::Send || (!empty && self.connected && !self.is_launching());
            let motion = (crate::motion::COLORS, 0.0);
            let stop_hint = self.with_keys("Stop reply", "thread.stop");
            if what == Round::Stop && !self.is_side {
                self.peek.record(round, "thread.stop");
            }
            let (_, clicked) = crate::motion::passing(ui, id.with("round"), (true, settles), motion, |ui, _| {
                round_button(ui, round, what, on, settles, &stop_hint)
            });
            let clicked = clicked == Some(true);
            match what {
                Round::Stop if clicked => {
                    self.log_command("thread.stop", None);
                    self.stop();
                }
                Round::GoOn => goes_on = clicked || sends.is_some_and(|held| !held.command),
                Round::Send if clicked => clicked_send = true,
                _ => {}
            }
            right -= 53.0;
        }
        let line = if question.is_some() { 37.0 } else { 41.0 };
        let line = bottom - ahead(ui, "line", line, crate::motion::FOLD, settles);
        right = frame.right() - ahead(ui, "right", frame.right() - right, crate::motion::FOLD, settles);
        if crate::dictation::CAN_HEAR && width >= 320.0 && !crate::look::current().old_chrome {
            let place = square(right - 28.0, line, 28.0);
            right -= 32.0;
            let (on, words) = (self.is_dictating(), "Write by voice");
            let ink = if on { theme::on_primary() } else { theme::muted() };
            if on {
                crate::key::still(ui.painter(), place, 8.0, theme::primary());
            }
            let mic = icon_control(ui, place, words, icons::MIC, 16.0, ink);
            if mic.keys(self, if on { "Stop listening" } else { words }, crate::dictation::COMMAND).clicked() {
                self.toggle_dictation();
                self.composer.focus = true;
            }
        }
        // In a narrow box the access is only its icon, then the name of the model gets short.
        let room = right - left - tools;
        if self.open.is_some() && !crate::look::current().old_chrome && self.chosen_mode() != "full-access" {
            let look = sm(theme::text()).weight(500.0);
            let whole = self.model_width(ui) + self.mode_width(ui, look, 16.0) + 8.0;
            right = self.mode_button(ui, right, line, look, 16.0, whole <= room);
        }
        right = self.model_button(ui, right, line, right - left - tools);
        if let Some(thread) = self.open_thread()
            && let Some(warning) = self.cache_warning(thread)
            && self.chosen_model() == thread.model_selection
        {
            right = warning.show(ui, right, line, right - left - tools);
        }
        let room = Rect::from_min_max(pos2(clip.right() + 2.0, clip.top()), pos2(right - 8.0, clip.bottom()));
        self.background_line(ui, room, (works, settles));
        self.background_list(ui, frame, room);
        self.screen_sheet(ui, frame);
        if draft_page {
            crate::motion::passing(ui, page, (true, false), (crate::motion::COLORS, 0.0), |ui, _| {
                self.draft_page(ui, area, frame.with_min_y(frame.top() - self.tip_room(area)));
            });
        }
        // A button that is not there now must not open its menu later.
        self.composer.opens = None;
        if self.conversation.loaded || self.open.is_none() {
            self.composer.ready.clone_from(&self.open);
            self.composer.moves = false;
        }
        if clicked_send {
            self.send(false);
        } else if let Some(held) = sends.filter(|_| !empty || picked) {
            self.send_and_go(held, busy, &text);
        } else if sends.is_some_and(|held| held.command) {
            self.send_first_waiting();
        }
        if goes_on && self.connected {
            self.go_on();
        }
        taken
    }

    /// Each window, each grid pane, and each side chat has a message box of its own.
    pub fn message_box(&self) -> egui::Id {
        let own = self.open.as_deref().filter(|_| self.is_side || self.is_pane);
        egui::Id::unique(("message box", self.ctx.viewport_id(), self.is_side, own))
    }

    /// Puts the cursor of the message box after this many letters.
    fn set_cursor(&self, ui: &Ui, letters: usize) {
        self.place_cursor(ui, letters, false);
    }

    /// Puts the cursor after this many letters, or selects all of them.
    fn place_cursor(&self, ui: &Ui, letters: usize, select_all: bool) {
        let id = self.message_box();
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let end = egui::text::CCursor::new(letters);
        let range = if select_all {
            egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)
        } else {
            egui::text::CCursorRange::one(end)
        };
        state.cursor.set_char_range(Some(range));
        state.store(ui.ctx(), id);
    }

    fn forget_undo(&self, ui: &Ui) {
        let id = self.message_box();
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
            state.clear_undoer();
            state.store(ui.ctx(), id);
        }
    }

    /// The text itself. Gives the keys that were held with Enter, if it was pressed to send.
    fn edit(
        &mut self,
        ui: &mut Ui,
        frame: Rect,
        text: &mut String,
        hint: &str,
        (height, most): (f32, f32),
    ) -> Option<Modifiers> {
        let area = Rect::from_min_size(frame.min + vec2(17.0, 16.0), vec2(frame.width() - 34.0, height + 1.0));
        let id = self.message_box();
        let mut sends = None;
        if ui.memory(|memory| memory.has_focus(id)) {
            crate::rich::keys(ui, id, text);
            // Enter sends, with Shift it starts a new line. An input method takes its own Enter first.
            sends = ui.input_mut(take_enter).filter(|_| !self.holds_enter());
        }
        if ui.memory(|memory| memory.has_focus(id)) {
            crate::chips::delete_key(ui, id, text);
        }
        let before = egui::TextEdit::load_state(ui.ctx(), id).and_then(|state| state.cursor.char_range());
        let caret = before.map(|range| range.primary.index.0).filter(|_| ui.memory(|memory| memory.has_focus(id)));
        let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, width: f32| {
            crate::rich::lay_out(ui, id, text.as_str(), width, caret).galley.clone()
        };
        // Escape closes a list and leaves the message box focused.
        let keys = egui::EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: true };
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        use egui::scroll_area::ScrollBarVisibility::{AlwaysHidden, VisibleWhenNeeded};
        // While the box grows by a line there is nothing to scroll.
        let bar = if self.composer.height > most { VisibleWhenNeeded } else { AlwaysHidden };
        let scroll = egui::ScrollArea::vertical().id_salt("message").auto_shrink(false).scroll_bar_visibility(bar);
        let output = scroll.show(&mut inside, |ui| {
            // The boxes behind code are known once the text has its place.
            let behind = ui.painter().add(egui::Shape::Noop);
            let output = egui::TextEdit::multiline(text)
                .id(id)
                .event_filter(keys)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .desired_width(f32::INFINITY)
                .desired_rows(2)
                .layouter(&mut layouter)
                .show(ui);
            if let Some(laid) = crate::rich::laid(ui, id) {
                ui.painter().set(behind, laid.extras(ui, output.galley_pos));
                laid.icons(ui, output.galley_pos);
            }
            output
        });
        self.composer.height = output.inner.galley.size().y;
        self.composer.last.clone_from(text);
        crate::chips::step_over(ui, id, text, before.map_or(0, |range| range.primary.index.0));
        let cursor = output.inner.cursor_range.map(|range| range.primary.index.0);
        if output.inner.response.response.has_focus() {
            self.note_selection(self.box_key(), text, output.inner.cursor_range);
        }
        if cursor != caret && output.inner.response.response.has_focus() {
            // The signs around the words where the cursor is now get shown.
            ui.ctx().request_repaint();
        }
        match cursor.filter(|_| output.inner.response.response.has_focus()) {
            Some(cursor) => self.find_word(text, cursor),
            None if text.is_empty() => self.find_word("", 0),
            None => {}
        }
        if text.is_empty() {
            let words = body(theme::muted()).wrap(ui.painter(), hint, area.width());
            ui.painter().galley(area.min - vec2(0.0, 0.4), words, theme::muted());
        }
        if self.composer.focus && !self.is_covered(ui.ctx()) {
            self.composer.focus = false;
            self.box_takes_keyboard();
            output.inner.response.response.request_focus();
        }
        if output.inner.response.response.changed() {
            self.area = crate::log::Area::Chat;
        }
        if output.inner.response.response.changed() || !text.is_empty() {
            let key = self.box_key();
            if self.stored.drafts.get(&key) != Some(text) {
                self.stored.drafts.insert(key, text.clone());
            }
        } else {
            self.stored.drafts.remove(&self.box_key());
        }
        sends
    }

    /// Sends as the keys beside Enter say. With Ctrl a new thread starts while its page stays for another,
    /// and after a message the next thread comes; with Alt too, the page for a new thread comes. While a
    /// reply runs, Ctrl changes between waiting and joining it.
    fn send_and_go(&mut self, held: Modifiers, busy: bool, text: &str) {
        let edits = self.stored.editing.contains_key(&self.draft_key());
        let taking = self.taking_matches(&self.draft_key());
        let answers = self.conversation.open_request().is_some() || edits || taking;
        let is_command = text.trim_start().starts_with(['!', '/']);
        if !held.command || answers || is_command || self.is_side {
            return self.send(held.command);
        }
        if self.open.is_none() && !self.is_launching() {
            self.composer.stays = true;
            self.send(false);
            self.composer.stays = false;
            return;
        }
        if busy && !held.alt {
            return self.send(true);
        }
        let next = self.neighbour(1).filter(|next| Some(next) != self.open.as_ref() && !held.alt);
        self.send(false);
        // What could not be sent is still in the box.
        if !self.has_text() && !self.has_files() {
            match next {
                Some(next) => self.show_thread(&next),
                None => self.show_draft(),
            }
        }
    }

    /// Hands the first message that waits to the agent now. Without one, the agent reads at once what it has already.
    pub fn send_first_waiting(&mut self) -> bool {
        let first = self.conversation.queued().first().map(|run| run.id.clone());
        first.inspect(|run| self.send_waiting(run)).is_some() || self.read_now()
    }

    /// The run in which a message waits for the next step, when its agent can read that at once.
    pub fn can_read_now(&self) -> Option<&str> {
        let run = self.conversation.live_run().filter(|run| run.status == "running")?;
        let waits = self.conversation.items.iter().any(crate::folds::is_unread);
        let driver = self.driver_of(&self.conversation.thread.model_selection.instance_id);
        (waits && driver.as_deref() == Some("claudeAgent")).then_some(run.id.as_str())
    }

    /// The agent leaves what it does and reads what waits. A command that runs goes on in the background.
    pub fn read_now(&mut self) -> bool {
        let Some(run) = self.can_read_now().map(str::to_owned) else { return false };
        let command = json!({ "type": "run.read-now", "threadId": self.open, "runId": run });
        self.command("The agent could not read it now", command);
        true
    }

    fn send_waiting(&mut self, run: &str) {
        let thread = self.open.clone();
        let live = self.conversation.live_run().map(|run| run.id.clone());
        let command = match live {
            Some(live) => {
                json!({ "type": "queued-message.promote-to-steer", "threadId": thread, "queuedRunId": run, "targetRunId": live })
            }
            None => json!({ "type": "queued-run.start", "threadId": thread, "runId": run }),
        };
        self.command("The message was not sent", command);
    }

    /// Brings the last message that waits back into the box.
    pub fn edit_last_waiting(&mut self) -> bool {
        let last = self.conversation.queued().last().map(|run| run.id.clone());
        last.inspect(|run| self.edit_waiting(run)).is_some()
    }

    /// Removes the last message that waits in the queue.
    pub fn cancel_last_waiting(&mut self) -> bool {
        let Some(run) = self.conversation.queued().last().map(|run| run.id.clone()) else { return false };
        let command = json!({ "type": "queued-run.cancel", "threadId": self.open, "runId": run });
        self.command("The message was not removed", command);
        true
    }

    /// Approves or declines the open approval request, if one is waiting.
    pub fn decide_open_approval(&mut self, decision: &str) -> bool {
        let request = self.conversation.open_request().filter(|request| request.kind != "user_input");
        let Some(id) = request.map(|request| request.id.clone()) else { return false };
        self.decide(&id, decision);
        true
    }

    /// A message that waits, and what it names by its links.
    fn waiting(&self, run: &str) -> Option<(String, Vec<Value>)> {
        let queued = self.conversation.queued();
        let message = queued.iter().find(|queued| queued.id == run)?.user_message_id.as_ref()?;
        let records = self.conversation.records.get(message).cloned().unwrap_or_default();
        Some((self.conversation.messages.get(message)?.clone(), records))
    }

    /// A message that comes back into the box names these by its links.
    pub fn know_records(&mut self, records: Vec<Value>) {
        for record in records {
            if let Some(id) = record["contextId"].as_str().map(str::to_owned) {
                self.stored.records.entry(id).or_insert(record);
            }
        }
    }

    /// What is in the box now waits until the change is done.
    pub fn edit_waiting(&mut self, run: &str) {
        self.composer.focus = true;
        let key = self.draft_key();
        if self.taking_matches(&key) {
            self.say("Leave the steer you brought back first, or clear the box.");
            return;
        }
        let Some((text, records)) = self.waiting(run) else { return };
        if let Some(editing) = self.stored.editing.get(&key) {
            let changed = self.waiting(&editing.run).is_none_or(|(before, _)| before != self.stored.draft(&key));
            if editing.run == run {
                return;
            }
            if changed {
                return self.say("Save the queued message you are changing first, or leave it with the cross.");
            }
        }
        self.know_records(records);
        let run = run.to_owned();
        let before = match self.stored.editing.remove(&key) {
            Some(editing) => editing.before,
            None => self.stored.draft(&key).to_owned(),
        };
        self.stored.editing.insert(key.clone(), Editing { run, before });
        self.stored.set_draft(&key, text);
    }

    /// Puts what was in the box before a change of a waiting message back.
    pub(crate) fn end_edit(&mut self, thread: &str) {
        if let Some(editing) = self.stored.editing.remove(thread) {
            self.stored.set_draft(thread, editing.before);
        }
    }

    pub fn hear_edited(&mut self, thread: &str, run: &str, text: &str, outcome: Result<Value, String>) {
        if self.stored.editing.get(thread).is_none_or(|editing| editing.run != run) {
            if let Err(problem) = outcome {
                self.say(format!("The queued message was not changed. {problem}"));
            }
            return;
        }
        match outcome {
            Ok(_) if self.stored.draft(thread) == text => self.end_edit(thread),
            Ok(_) => self.say("The earlier edit was saved. Review your newer changes and save again."),
            Err(problem) => {
                let gone = self.open.as_deref() == Some(thread)
                    && self.connected
                    && !self.conversation.queued().iter().any(|queued| queued.id == run);
                if gone {
                    // It is a new message now, and what was in the box before stands below it.
                    if let Some(editing) = self.stored.editing.remove(thread) {
                        self.stored.put_text(thread, &editing.before);
                    }
                }
                let more = if gone { " It waits no longer. Your text is still in the box." } else { "" };
                self.say(format!("The queued message was not changed. {problem}{more}"));
            }
        }
    }

    /// Says that the box holds a message that waits, with a cross to leave it as it was.
    fn edit_strip(&mut self, ui: &mut Ui, frame: Rect, key: &str) {
        let (strip, cross) = crate::replies::strip(ui, frame, icons::PENCIL, "Cancel editing queued message");
        xs(theme::text()).weight(500.0).label(ui, strip.min + vec2(32.0, 8.0), "Editing a queued message");
        if cross {
            self.end_edit(key);
            self.composer.focus = true;
        }
    }

    fn taking_matches(&self, key: &str) -> bool {
        self.composer.taking.as_ref().is_some_and(|taking| taking.draft == key)
    }

    /// Puts back what was in the box, and leaves the steer with the agent.
    fn end_take(&mut self) {
        let Some(taking) = self.composer.taking.take() else { return };
        self.stored.set_draft(&taking.draft, taking.before);
    }

    /// Says that the box holds a steer the agent has not read, with a cross to leave it.
    fn take_strip(&mut self, ui: &mut Ui, frame: Rect) {
        let (strip, cross) = crate::replies::strip(ui, frame, icons::UNDO_2, "Leave this steer");
        xs(theme::text()).weight(500.0).label(ui, strip.min + vec2(32.0, 8.0), "Taking a steer back");
        if cross {
            self.end_take();
            self.composer.focus = true;
        }
    }

    /// Asks the agent to drop the steer. `next` is sent only after that succeeds.
    fn drop_taken_steer(&mut self, next: Option<String>) {
        let Some(taking) = self.composer.taking.clone() else { return };
        let pending = self
            .topics
            .values()
            .any(|asked| matches!(&asked.topic, Topic::SteerBack { message, .. } if message == &taking.message));
        if pending {
            self.composer.taking = None;
            return;
        }
        self.composer.taking = None;
        self.stored.set_draft(&taking.draft, String::new());
        let command = json!({
            "type": "steer.withdraw",
            "commandId": new_id(),
            "threadId": taking.draft,
            "messageId": taking.message,
        });
        self.ask(
            "orchestration.dispatchCommand",
            command,
            Topic::SteerBack {
                thread: taking.draft,
                message: taking.message,
                text: taking.text,
                before: taking.before,
                next,
            },
        );
    }

    pub fn hear_steer_back(
        &mut self,
        thread: String,
        message: String,
        text: String,
        before: String,
        next: Option<String>,
        outcome: Result<Value, String>,
    ) {
        match outcome {
            Ok(_) => {
                let Some(next) = next else { return };
                self.stored.set_draft(&thread, next);
                if self.draft_key() == thread {
                    self.send(false);
                }
            }
            Err(problem) => {
                let looking = self.draft_key() == thread;
                let empty = self.stored.draft(&thread).trim().is_empty();
                if empty && self.composer.taking.is_none() {
                    let shown = next.unwrap_or_else(|| text.clone());
                    self.stored.set_draft(&thread, shown);
                    if looking {
                        self.composer.taking = Some(crate::recall::Taking { draft: thread, message, text, before });
                        self.composer.select_text = true;
                        self.composer.focus = true;
                    }
                }
                self.say(format!("The steer was not removed. {problem}"));
            }
        }
    }

    /// Sends the text. While a reply runs it waits in the queue or joins the reply, as the setting
    /// says; `other` does the opposite, as Ctrl+Enter does.
    pub fn send(&mut self, other: bool) {
        let key = self.draft_key();
        let text = self.stored.draft(&self.box_key()).to_owned();
        // The same words again leave the steer where it is. That needs no answer from the server.
        let same =
            self.composer.taking.as_ref().is_some_and(|taking| {
                taking.draft == key && self.box_key() == key && text.trim() == taking.text.trim()
            });
        if same {
            self.end_take();
            return;
        }
        if !self.connected {
            self.say("Not connected to the server, so nothing was sent. Your text is still here.");
            return;
        }
        let request = self.conversation.open_request().cloned();
        if let Some(request) = request.as_ref().filter(|request| request.kind == "user_input") {
            self.answer(&key, request, text.trim());
            return;
        }
        // With the strip of a steer on the box, Enter takes that one back before a new message goes.
        if self.taking_matches(&key) {
            if !text.trim().is_empty() {
                self.drop_taken_steer(Some(text));
            }
            return;
        }
        // With the strip of a waiting message on the box, Enter is for that one, also when an agent asks.
        if let Some(Editing { run, .. }) = self.stored.editing.get(&key).cloned() {
            let saves = |asked: &Asked| matches!(&asked.topic, Topic::Edited { thread, .. } if *thread == key);
            if !text.trim().is_empty() && !self.topics.values().any(saves) {
                let mut command = json!({
                    "type": "queued-run.edit", "commandId": new_id(), "threadId": key, "runId": run, "text": text,
                });
                let named = Unsent { records: self.stored.named_in(&text), ..Unsent::default() };
                if let Some(context) = named.context() {
                    command["context"] = context;
                }
                self.ask("orchestration.dispatchCommand", command, Topic::Edited { thread: key, run, text });
            }
            return;
        }
        // With nothing to send, the other way is for the message that waits.
        if other && text.trim().is_empty() && !self.has_files() {
            self.send_first_waiting();
            return;
        }
        if let Some(request) = request {
            if !text.trim().is_empty() {
                self.stored.drafts.remove(&key);
                let records = self.stored.named_in(&text);
                // An answer takes no records, so what a comment says goes along in words.
                let mut feedback = text.trim().to_owned();
                for (_, record) in &records {
                    if let (Some(label), Some(words)) = (record["label"].as_str(), record["text"].as_str()) {
                        feedback.push_str(&format!("\n\n{label}: {words}"));
                    }
                }
                let mut command = respond(&key, &request.id);
                command["decision"] = "decline".into();
                command["feedback"] = feedback.into();
                let unsent = Unsent { text, records, ..Unsent::default() };
                self.ask("orchestration.dispatchCommand", command, Topic::Declined { thread: key, unsent });
            }
            return;
        }
        let outside = self.is_outside_open();
        if let Some(command) = text.trim_start().strip_prefix('!').filter(|_| !outside) {
            self.start_command(command.trim());
            return;
        }
        let for_window = crate::side::command_in(&text).is_some_and(|(name, _)| crate::side::is_for_window(name));
        if (!outside || for_window) && self.run_own_command(&text) {
            return;
        }
        let files = match self.files_to_send() {
            Ok(files) => files,
            Err(why) => {
                self.say(why);
                return;
            }
        };
        if text.trim().is_empty() && files.is_empty() {
            return;
        }
        let model = self.chosen_model();
        if model.model.is_empty() {
            self.say("Enable a provider first.");
            return;
        }
        if self.is_launching() {
            return;
        }
        let unsent = self.take_draft(&key, &text);
        self.composer.height = 0.0;
        if outside {
            // The model of the chat can be one that is not offered any more.
            let model = if self.model_entry(&model).is_some() { model } else { self.new_model() };
            let mode = self.chosen_mode();
            return self.continue_outside(unsent, &model, &mode, &files);
        }
        if self.open.is_none() {
            let mode = self.chosen_mode();
            self.launch(unsent, &model, &mode, files);
            return;
        }
        let queues = (self.config.settings["followUpBehavior"] == "queue") != other;
        self.dispatch(key, unsent, files, &model, self.ui_busy() && queues);
    }

    /// Sends a message to a thread. `files` is what it says about those of `unsent`.
    pub fn dispatch(
        &mut self,
        thread: String,
        unsent: Unsent,
        files: Vec<Value>,
        model: &ModelSelection,
        queued: bool,
    ) {
        // The message must not run with the access that is being taken away.
        let held = Held { unsent, files, model: model.clone(), queued, kind: Kind::Message };
        let Some(Held { unsent, files, .. }) = self.composer.hold(&thread, held) else { return };
        if !queued && self.open.as_deref() == Some(&*thread) {
            self.timeline.place = None;
            self.show_whole();
        }
        let text = match &unsent.reply {
            Some(record) => crate::replies::with_reference(record, &unsent.text),
            None => unsent.text.clone(),
        };
        let mut command = json!({
            "type": "message.dispatch", "threadId": thread, "createdBy": "user", "creationSource": "web",
            "messageId": new_id(), "text": text, "attachments": files, "modelSelection": model,
            "commandId": new_id(),
        });
        if queued {
            command["dispatchMode"] = json!({ "type": "queue_after_active" });
            command["explicitQueue"] = true.into();
        } else {
            command["dispatchMode"] = json!({ "type": "start_immediately" });
            command["deliveryIntent"] = "auto".into();
        }
        if let Some(context) = unsent.context() {
            command["context"] = context;
        }
        // The first message of a copy names it. The server knows whether it is the first.
        let title = title_from(&unsent.text);
        if !title.is_empty() {
            command["titleSeed"] = title.into();
        }
        self.log_message(model);
        let topic = Topic::Sent { draft: thread, unsent, launch: false, stays: true };
        self.ask("orchestration.dispatchCommand", command, topic);
    }

    /// Sends the output of a command to the page it was started on.
    pub fn send_text_to(&mut self, draft: &str, text: String) {
        let unsent = Unsent { text, ..Unsent::default() };
        let model = match self.shell.threads.get(draft) {
            Some(thread) => self.composer.models.get(draft).cloned().unwrap_or_else(|| thread.model_selection.clone()),
            None if self.open.is_none() && self.draft_key() == draft && !self.is_launching() => {
                let (model, mode) = (self.chosen_model(), self.chosen_mode());
                self.launch(unsent, &model, &mode, Vec::new());
                return;
            }
            // The page for the new thread was left, so the output waits there.
            None => {
                self.put_back(draft, unsent);
                return;
            }
        };
        let queued = self.config.settings["followUpBehavior"] == "queue"
            && self.shell.threads.get(draft).is_some_and(Thread::is_running);
        self.dispatch(draft.to_owned(), unsent, Vec::new(), &model, queued);
    }

    fn log_message(&mut self, model: &ModelSelection) {
        let account = self.config.account_name(&model.instance_id);
        self.log(json!({ "type": "message", "model": model.model, "account": account }));
    }

    fn launch(&mut self, mut unsent: Unsent, model: &ModelSelection, mode: &str, files: Vec<Value>) {
        let draft = self.draft_key();
        let Some(project) = self.project_id() else { return self.put_back(&draft, unsent) };
        let thread = self.next_threads.remove(&project).unwrap_or_else(new_id);
        let message_id = new_id();
        let title = title_from(&unsent.text);
        unsent.worktree = self.composer.worktrees.get(&draft).cloned();
        let mut payload = json!({
            "commandId": new_id(), "creationSource": "web", "threadId": thread, "projectId": project,
            "title": title, "generateTitle": true, "modelSelection": model, "runtimeMode": mode,
            "interactionMode": "default", "workspaceStrategy": self.workspace_strategy(),
            "initialMessage": { "messageId": message_id, "text": unsent.text, "attachments": files },
        });
        if let Some(context) = unsent.context() {
            payload["initialMessage"]["context"] = context;
        }
        let stays = self.composer.stays;
        if !stays {
            unsent.model = self.composer.models.remove(&draft);
            unsent.mode = self.composer.modes.remove(&draft);
            let optimistic = Thread {
                id: thread.clone(),
                project_id: project,
                title,
                provider_instance_id: model.instance_id.clone(),
                model_selection: model.clone(),
                runtime_mode: mode.to_owned(),
                status: "starting".into(),
                ..Thread::default()
            };
            self.conversation = Conversation::launching(optimistic, message_id, unsent.text.clone(), files, self.now);
            self.composer.launching = Some(Launching { draft: draft.clone(), thread, stop: false });
            self.timeline.replace(crate::timeline::Timeline::default());
            self.timeline.launch_entrance();
            self.composer.height = 0.0;
            self.composer.moves = true;
            self.ctx.request_repaint();
        }
        self.log_message(model);
        let topic = Topic::Sent { draft, unsent, launch: true, stays };
        self.ask("orchestration.launchThread", payload, topic);
    }

    /// The text and files of a message that did not arrive come back into the box.
    pub fn message_sent(
        &mut self,
        draft: &str,
        unsent: Unsent,
        launch: bool,
        stays: bool,
        outcome: Result<Value, String>,
    ) {
        let launched = launch.then(|| self.composer.launching.take_if(|it| it.draft == draft)).flatten();
        match outcome {
            Ok(answer) => {
                self.forget_files(&unsent.files);
                // The person may be somewhere else by now, and stays there.
                let waits = launch && !stays && self.draft_key() == draft;
                if let Some(thread) = answer["threadId"].as_str().filter(|_| waits) {
                    // What was typed meanwhile is for the thread that comes to the screen now.
                    self.move_draft(draft, thread);
                    self.finish_launch(thread, launched.is_some(), &answer);
                    if launched.is_some_and(|it| it.stop) {
                        self.stop();
                    }
                }
            }
            Err(problem) => {
                if launched.is_some() {
                    self.conversation = Conversation::default();
                    self.timeline.replace(crate::timeline::Timeline::default());
                    self.composer.moves = true;
                    self.ctx.request_repaint();
                }
                self.put_back(draft, unsent);
                let what = if launch { "The thread did not start" } else { "The message was not sent" };
                self.say(format!("{what}. {problem}"));
            }
        }
    }

    pub fn stop(&mut self) {
        let Some(thread) = self.open.clone() else {
            if self.is_launching()
                && let Some(launching) = self.composer.launching.as_mut()
            {
                launching.stop = true;
            }
            return;
        };
        self.command("The reply could not be stopped", json!({ "type": "thread.stop", "threadId": thread }));
    }

    pub fn decide(&mut self, request: &str, decision: &str) {
        let Some(thread) = self.open.clone() else { return };
        self.decide_for(&thread, request, decision);
    }

    /// The same for a thread that does not have to be open.
    pub fn decide_for(&mut self, thread: &str, request: &str, decision: &str) {
        let mut command = respond(thread, request);
        command["decision"] = decision.into();
        self.command("The answer did not reach the agent", command);
    }

    fn questions(&self, request: &Request) -> Vec<Value> {
        let own = request.more.get("questions").and_then(Value::as_array).cloned();
        own.unwrap_or_else(|| {
            let entry = self.conversation.items.iter().rev().find(|item| item.request_id.as_ref() == Some(&request.id));
            entry.and_then(|item| item.more.get("questions")?.as_array().cloned()).unwrap_or_default()
        })
    }

    /// Answers the question on screen, and sends all answers after the last one.
    fn answer(&mut self, draft: &str, request: &Request, text: &str) {
        let Some(thread) = self.open.clone() else { return };
        let questions = self.questions(request);
        let key = answer_key(draft, &request.id);
        let state = self.stored.answers.entry(key.clone()).or_default();
        let Some(question) = questions.get(state.question).filter(|_| !state.sent) else { return };
        let id = text_of(&question["id"]);
        if !text.is_empty() {
            state.picked.insert(id.clone(), BTreeSet::from([text.to_owned()]));
            self.stored.drafts.remove(&key);
        }
        if state.picked.get(&id).is_none_or(BTreeSet::is_empty) {
            return;
        }
        if state.question + 1 < questions.len() {
            state.question += 1;
            return;
        }
        let mut answers = serde_json::Map::new();
        for question in &questions {
            let id = text_of(&question["id"]);
            let picked = state.picked.get(&id).cloned().unwrap_or_default();
            let answer = if question["multiSelect"] == true {
                json!(picked)
            } else {
                json!(picked.first().cloned().unwrap_or_default())
            };
            answers.insert(id, answer);
        }
        state.sent = true;
        let mut command = respond(&thread, &request.id);
        command["answers"] = answers.into();
        let topic = Topic::Answered { thread: draft.to_owned(), request: request.id.clone() };
        self.ask("orchestration.dispatchCommand", command, topic);
    }

    /// What was picked stays until the agent has it.
    pub fn hear_answered(&mut self, thread: String, request: String, outcome: Result<Value, String>) {
        let key = answer_key(&thread, &request);
        if let Err(problem) = outcome {
            if let Some(state) = self.stored.answers.get_mut(&key) {
                state.sent = false;
            }
            self.say(format!("The answer did not reach the agent. {problem}"));
        } else {
            self.stored.answers.remove(&key);
        }
    }

    /// Only a question that the agent asked in a message of its own can be left without an answer.
    fn can_dismiss(&self, request: &Request) -> bool {
        let mut entries = self.conversation.items.iter().rev();
        let entry = entries.find(|item| item.request_id.as_ref() == Some(&request.id));
        let capability = request.more.get("responseCapability");
        capability.is_some_and(|it| it["type"] == "message")
            || entry.is_some_and(|item| item.field("responseMode") == "message")
    }

    /// The question above the box, with its options. Gives its height.
    fn question_panel(&mut self, ui: &mut Ui, frame: Rect, most_top: f32, request: &Request, settles: bool) -> f32 {
        let questions = self.questions(request);
        let key = answer_key(&self.draft_key(), &request.id);
        let state = self.stored.answers.entry(key.clone()).or_default();
        let place = state.question.min(questions.len().saturating_sub(1));
        state.question = place;
        let Some(question) = questions.get(place).cloned() else { return 0.0 };
        let is_small = state.small == Some(place);
        let options = question["options"].as_array().cloned().unwrap_or_default();
        let painter = ui.painter().clone();
        let width = frame.width() - 46.0;
        let words = body(theme::text()).wrap(&painter, question["question"].as_str().unwrap_or_default(), width - 44.0);
        let lines = words.rows.len() as f32 * 22.75;
        let whole = 41.5 + lines + 12.0 + options.len() as f32 * 50.0 + 2.0;
        // What does not fit over the box scrolls.
        // In a very low window it lies over the heading too.
        let room = frame.top() - most_top;
        let room = if room < SMALL_QUESTION + 60.0 { room + crate::app::HEADER } else { room };
        let full = whole.min(room.max(SMALL_QUESTION));
        let height = if is_small { SMALL_QUESTION } else { full };
        // It opens and closes out of the box, which lies over its lower part.
        let id = ui.scope_id().with(("question panel", &request.id));
        let height = crate::motion::ahead_from(ui.ctx(), id, 0.0, height, crate::motion::FOLD, settles);
        let panel = Rect::from_min_size(pos2(frame.left() + 23.0, frame.top() - height), vec2(width, height + 20.0));
        theme::fill(&painter, panel, 16.0, theme::panel());
        theme::outline(&painter, panel, 16.0, tint(theme::text(), 0.06));
        let left = panel.left() + 25.0;
        // The whole line opens and closes the question.
        let line = panel.with_max_y(panel.top() + SMALL_QUESTION);
        let line = ui.interact(line, ui.scope_id().with("question line"), Sense::click());
        let mut right = panel.right() - 19.0;
        if self.can_dismiss(request) {
            let cross = square(right - 24.0, panel.top() + 9.0, 24.0);
            let cross = icon_control(ui, cross, "Dismiss the question", icons::X, 14.0, theme::muted());
            if cross.hint("Dismiss question without answering").clicked() {
                let dismiss =
                    json!({ "type": "thread.user-input.dismiss", "threadId": self.open, "requestId": request.id });
                self.command("The question was not dismissed", dismiss);
            }
            right -= 24.0;
        }
        let color = crate::motion::near(ui, &line, theme::muted(), theme::text());
        let turned = if is_small { 3.0 } else { 1.0 };
        let turned = crate::motion::toward(ui.ctx(), line.id.with("arrow"), turned, crate::motion::FOLD);
        crate::motion::chevron(&painter, pos2(right - 12.0, panel.top() + 21.0), 14.0, color, turned);
        right -= 24.0;
        if questions.len() > 1 {
            let count = xs(theme::muted()).lay(&painter, &format!("{}/{}", place + 1, questions.len()), 60.0);
            right -= count.size().x + 4.0;
            painter.galley(pos2(right, panel.top() + 13.0), count, theme::muted());
        }
        let head = question["header"].as_str().unwrap_or("Question");
        let after = left + xs(theme::muted()).within(&painter, pos2(left, panel.top() + 13.0), head, width / 2.0);
        let few = id.with(("in few words", place));
        crate::motion::passing(ui, few, (is_small, settles), (crate::motion::FOLD, 0.0), |ui, _| {
            let painter = ui.painter().clone();
            let dot = after + 6.0 + xs(theme::muted()).at(&painter, pos2(after + 6.0, panel.top() + 13.0), "·") + 6.0;
            let words = question["question"].as_str().unwrap_or_default();
            xs(tint(theme::text(), 0.7)).within(
                &painter,
                pos2(dot, panel.top() + 13.0),
                words,
                (right - dot - 8.0).max(20.0),
            );
        });
        let about = if is_small { "Show the question and its options" } else { "Hide the question and its options" };
        if line.on_hover_cursor(egui::CursorIcon::PointingHand).hint(about).clicked() {
            self.stored.answers.entry(key.clone()).or_default().small = (!is_small).then_some(place);
        }
        // It goes down with the upper edge of the panel.
        let body = id.with(("in full", place));
        let motion = (crate::motion::FOLD, if is_small { full - SMALL_QUESTION } else { 0.0 });
        crate::motion::passing(ui, body, (!is_small, settles), motion, |ui, _| {
            let list =
                Rect::from_min_max(pos2(panel.left(), panel.top() + 40.0), pos2(panel.right() - 1.0, frame.top()));
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
            let all = egui::ScrollArea::vertical().id_salt(("options", &request.id, place)).auto_shrink(false);
            let all = all.scroll_source(if whole > full {
                egui::scroll_area::ScrollSource::ALL
            } else {
                egui::scroll_area::ScrollSource::NONE
            });
            all.show(&mut inside, |ui| {
                let corner = ui.max_rect().min;
                let up = corner.y - 40.0;
                ui.allocate_rect(Rect::from_min_size(corner, vec2(width - 12.0, whole - 42.0)), Sense::hover());
                let painter = ui.painter().clone();
                theme::label(ui, pos2(left, up + 41.0), words, theme::text());
                let id = text_of(&question["id"]);
                let many = question["multiSelect"] == true;
                // In a narrow side chat the names of the options need the place of their keys.
                let has_keys = width >= 260.0;
                let room = width - if has_keys { 140.0 } else { 74.0 };
                for (place, option) in options.iter().enumerate() {
                    let label = text_of(&option["label"]);
                    let top = up + 41.5 + lines + 12.0 + place as f32 * 50.0;
                    let row = Rect::from_min_size(pos2(left - 8.0, top - 5.0), vec2(width - 34.0, 46.0));
                    let response = ui.interact(row, ui.scope_id().with(("option", place)), Sense::click());
                    let near = crate::motion::lit(ui, &response, response.hovered());
                    theme::fill(&painter, row, 8.0, tint(theme::text(), 0.05 * near));
                    let answers = self.stored.answers.get(&key);
                    let chosen =
                        answers.and_then(|it| it.picked.get(&id)).is_some_and(|picked| picked.contains(&label));
                    // Own words count instead of an option.
                    let chosen = chosen && self.stored.draft(&key).trim().is_empty();
                    let dot = pos2(left + 8.0, top + 10.0);
                    painter.circle(dot, 7.5, theme::control_rest(), egui::Stroke::new(1.0, tint(theme::text(), 0.55)));
                    if chosen {
                        painter.circle_filled(dot, 7.5, theme::primary());
                        painter.circle_filled(dot, 3.0, theme::text());
                    }
                    let color = tint(theme::text(), if chosen { 1.0 } else { 0.7 + 0.3 * near });
                    let title = sm(color).weight(500.0).fit(ui, pos2(left + 26.0, top), &label, room);
                    let about = option["description"].as_str().unwrap_or_default();
                    let text = xs(theme::muted()).size(11.0, 16.0);
                    let response = response | title | text.fit(ui, pos2(left + 26.0, top + 22.0), about, room);
                    if place < 9 && has_keys {
                        crate::bar::keys(
                            &painter,
                            panel.right() - 19.0,
                            top + 10.0,
                            60.0,
                            &crate::keys::here(&format!("Alt+{}", place + 1)),
                            near > 0.5 || chosen,
                        );
                    }
                    let number = [
                        Key::Num1,
                        Key::Num2,
                        Key::Num3,
                        Key::Num4,
                        Key::Num5,
                        Key::Num6,
                        Key::Num7,
                        Key::Num8,
                        Key::Num9,
                    ];
                    let by_key = number.get(place).is_some_and(|key| {
                        ui.input_mut(|input| !input.modifiers.shift && take_shortcut(input, Modifiers::ALT, *key))
                    });
                    let hint = if has_keys && place < 9 {
                        format!("{label} ({})", crate::keys::here(&format!("Alt+{}", place + 1)))
                    } else {
                        label.clone()
                    };
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(hint).clicked() || by_key {
                        let answers = self.stored.answers.entry(key.clone()).or_default();
                        let picked = answers.picked.entry(id.clone()).or_default();
                        if !many {
                            picked.clear();
                        }
                        if !picked.remove(&label) {
                            picked.insert(label);
                        }
                        self.composer.focus = true;
                        // An option counts instead of own words, which may be meant for later.
                        if let Some(words) = self.stored.drafts.remove(&key) {
                            self.stored.put_text(&self.draft_key(), &words);
                        }
                        if !many {
                            // One answer is all there is to choose, so the next question comes, or the agent gets it.
                            self.answer(&self.draft_key(), request, "");
                        }
                    }
                }
            });
        });
        height
    }

    /// The card of an agent that asks whether it may do something. Gives its height.
    pub fn approval_card(&mut self, ui: &mut Ui, corner: egui::Pos2, width: f32, draw: bool) -> f32 {
        let request = self.conversation.open_request().filter(|request| request.kind != "user_input").cloned();
        let Some(request) = request else { return 0.0 };
        let painter = ui.painter().clone();
        let entry = self.conversation.items.iter().rev().find(|item| item.request_id.as_ref() == Some(&request.id));
        let prompt = entry.map(|item| item.field("prompt").to_owned()).unwrap_or_default();
        let look = sm(theme::text()).size(12.0, 20.0).mono();
        let words = if request.kind == "command" {
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = width - 48.0;
            crate::highlight::command_into(&mut job, &prompt, look);
            painter.layout_job(job)
        } else {
            look.wrap(&painter, &prompt, width - 48.0)
        };
        let box_height = words.rows.len().max(1) as f32 * 20.0 + 18.0;
        let height = 43.0 + box_height + 51.0;
        if !draw {
            return height;
        }
        let card = Rect::from_min_size(corner, vec2(width, height));
        theme::fill(&painter, card, 12.0, theme::panel());
        icons::SHIELD.at(&painter, corner + vec2(13.0, 15.0), 16.0, theme::warning());
        let title = match request.kind.as_str() {
            "command" => "Command approval",
            "file-read" => "File read approval",
            "file-change" | "apply-patch" => "File change approval",
            "mcp-elicitation" => "App access approval",
            _ => "App permission approval",
        };
        sm(theme::text()).weight(500.0).label(ui, corner + vec2(37.0, 13.0), title);
        let inner = Rect::from_min_size(corner + vec2(13.0, 43.0), vec2(width - 26.0, box_height));
        theme::fill(&painter, inner, 8.0, theme::control_rest());
        crate::markdown::text(ui, inner.min + vec2(11.0, 9.0), &words, &[], ui.scope_id().with("prompt"));
        let line = card.bottom() - 41.0;
        let more = Rect::from_min_size(pos2(card.right() - 41.0, line), vec2(28.0, 28.0));
        let menu = button(ui, more, "", "More approval options", false);
        icons::ELLIPSIS.draw(&painter, more.center(), 16.0, theme::muted());
        let accept = Rect::from_min_size(pos2(more.left() - 84.58, line), vec2(76.58, 28.0));
        let decline = Rect::from_min_size(pos2(accept.left() - 78.11, line), vec2(70.11, 28.0));
        if button(ui, accept, "Approve", "Approve", true).keys(self, "Approve", "thread.approve").clicked() {
            self.decide(&request.id, "accept");
        }
        if button(ui, decline, "Decline", "Decline", false).keys(self, "Decline", "thread.decline").clicked() {
            self.decide(&request.id, "decline");
        }
        egui::Popup::menu(&menu).show(|ui| {
            ui.set_width(210.0);
            if crate::bar::menu_item(ui, Some(icons::CHECK), "Always allow this session").clicked() {
                self.decide(&request.id, "acceptForSession");
            }
            if crate::bar::menu_item(ui, Some(icons::X), "Cancel").clicked() {
                self.decide(&request.id, "cancel");
            }
        });
        height
    }

    /// The model name and effort label for the button in the message box.
    fn model_button_parts(&self, choice: &ModelSelection) -> (String, String) {
        let name = self.model_name(choice);
        if let Some(effort) = self.effort_name(choice) {
            return (short(&name).to_owned(), effort);
        }
        let (base, effort) = split_trailing_effort(&name);
        (short(base).to_owned(), effort.unwrap_or_default().to_owned())
    }

    /// How wide the button of the model is when nothing of it is cut.
    fn model_width(&self, ui: &Ui) -> f32 {
        let choice = self.chosen_model();
        let (name, effort) = self.model_button_parts(&choice);
        let wide = |words: &str| sm(theme::text()).weight(500.0).lay(ui.painter(), words, 260.0).size().x;
        let look = crate::look::current();
        let bars = if look.effort_bars {
            bars_width(self.effort_levels(&choice).map_or(0, |(_, levels, _)| levels.len()))
        } else {
            0.0
        };
        let toggles = self.toggles(&choice).iter().filter(|(.., on)| *on).count() as f32 * 18.0;
        let ring = if look.context_ring { self.context_width() } else { 0.0 };
        if look.effort_bars {
            40.0 + wide(&name) + bars + toggles + ring
        } else {
            let words = sm(theme::muted()).weight(500.0).lay(ui.painter(), &effort, 120.0).size().x;
            31.0 + wide(&name) + 4.0 + words + toggles + 9.0 + ring
        }
    }

    /// The options of a model that are on or off: the id, the name and whether it is on.
    fn toggles(&self, choice: &ModelSelection) -> Vec<(String, String, bool)> {
        let options = self.model_entry(choice).and_then(|model| model["capabilities"]["optionDescriptors"].as_array());
        let set = |id: &Value| {
            let set = choice.options.as_ref().and_then(Value::as_array).into_iter().flatten();
            set.clone().find(|one| one["id"] == *id).and_then(|one| one["value"].as_bool())
        };
        let options = options.into_iter().flatten().filter(|option| option["type"] == "boolean");
        let on = |option: &Value| set(&option["id"]).unwrap_or(option["currentValue"] == true);
        options.map(|option| (text_of(&option["id"]), text_of(&option["label"]), on(option))).collect()
    }

    fn model_button(&mut self, ui: &mut Ui, right: f32, line: f32, room: f32) -> f32 {
        let choice = self.chosen_model();
        let (name, effort) = self.model_button_parts(&choice);
        let painter = ui.painter().clone();
        let ultra = |id: &str, on: bool| id == "ultracode" && on;
        let look = crate::look::current();
        // Off, the effort is the word beside the name, as the button was. On, a bar for each level.
        let plain = !look.effort_bars;
        let effort_at = self.effort_levels(&choice).map(|(_, levels, at)| (levels.len(), at));
        let bars = if plain { 0.0 } else { bars_width(effort_at.map_or(0, |(levels, _)| levels)) };
        let wanted = sm(theme::text()).weight(500.0).lay(&painter, &name, 260.0).size().x.min(70.0);
        let effort_words = if plain {
            let words = sm(theme::muted()).weight(500.0).lay(&painter, &effort, 120.0);
            if room - 44.0 - words.size().x >= wanted { words } else { sm(theme::muted()).lay(&painter, "", 0.0) }
        } else {
            sm(theme::muted()).lay(&painter, "", 0.0)
        };
        let ultracode = self.toggles(&choice).iter().any(|(id, _, on)| ultra(id, *on));
        let more = if ultracode { 18.0 } else { 0.0 };
        let ring = if look.context_ring { self.context_width() } else { 0.0 };
        let words = effort_words.size().x;
        let space = if plain {
            (room - 44.0 - more - words - ring).clamp(0.0, 260.0)
        } else {
            (room - 40.0 - more - bars - ring).clamp(0.0, 260.0)
        };
        let label = if choice.model.is_empty() { "No agent found" } else { &name };
        let name = sm(theme::text()).weight(500.0).lay(&painter, label, space);
        let bars_left = 31.0 + name.size().x + 7.0;
        let width = if plain {
            31.0 + name.size().x + 4.0 + words + more + 9.0 + ring
        } else {
            40.0 + name.size().x + bars + more + ring
        };
        let rect = Rect::from_min_size(pos2(right - width, line), vec2(width, 28.0));
        let response = ui.interact(rect, ui.scope_id().with("model"), Sense::click());
        // With full access the choice of it is only there.
        let mode = self.composer.opens == Some("mode") && (self.open.is_some() || self.chosen_mode() == "full-access");
        if mode {
            self.composer.opens = None;
        }
        // The key for the effort opens the list with the slider in hand.
        let effort_key = self.composer.opens == Some("effort");
        if effort_key {
            self.composer.opens = None;
            self.composer.takes_effort = effort_at.is_some();
        }
        let effort_key = effort_key && effort_at.is_some();
        let size_key = self.composer.opens == Some("context");
        if size_key {
            self.composer.opens = None;
            self.log_command("composer.context", None);
        }
        let is_open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
        if std::mem::take(&mut self.composer.show_models) || mode || effort_key || size_key {
            self.composer.picks_mode = mode;
            self.composer.picks_size = size_key;
            if is_open && !mode && !effort_key && !size_key {
                egui::Popup::close_all(ui.ctx());
            } else {
                self.open_popup(&response);
            }
        }
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
        self.composer.picks_mode &= open;
        self.composer.picks_size &= open;
        let near = crate::motion::lit(ui, &response, response.hovered() || open);
        theme::fill(&painter, rect, 8.0, tint(theme::composer_hover(), near));
        let driver = self.driver_of(&choice.instance_id).unwrap_or_default();
        provider_logo(&painter, pos2(rect.left() + 17.0, line + 14.0), &driver);
        let after = name.size().x;
        painter.galley(rect.min + vec2(31.0, 4.0), name, theme::text());
        if plain {
            painter.galley(rect.min + vec2(35.0 + after, 4.0), effort_words, theme::muted());
        } else if let Some((levels, at)) = effort_at {
            let lit = crate::motion::toward(ui.ctx(), response.id.with("bars"), at as f32, crate::motion::EFFORT);
            for level in 0..levels {
                let high = 4.0 + 8.0 * (level as f32 + 1.0) / levels as f32;
                let left = rect.left() + bars_left + level as f32 * BAR.1;
                let bar = Rect::from_min_max(pos2(left, line + 20.0 - high), pos2(left + BAR.0, line + 20.0));
                let part = (lit - level as f32 + 1.0).clamp(0.0, 1.0);
                let color = crate::motion::blend(tint(theme::text(), 0.24), theme::text(), part);
                theme::fill(&painter, bar, 1.5, color);
            }
        }
        if ultracode {
            let at = pos2(rect.right() - ring - 15.0, line + 14.0);
            icons::WORKFLOW.draw(&painter, at, 12.0, theme::muted());
        }
        if look.context_ring {
            self.context_ring(ui, rect.right() - 5.0, line);
        }
        egui::Popup::menu(&response)
            .align(egui::RectAlign::TOP_END)
            .gap(4.0)
            .frame(theme::frame(12))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.model_picker(ui, &choice));
        let mut hint = if effort.is_empty() {
            "Choose the model".to_owned()
        } else {
            format!("Choose the model and the effort ({effort})")
        };
        if let Some(context) = self.context_hint() {
            hint = format!("{hint}\n{context}");
        }
        self.peek.record(rect, "composer.effort");
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).keys(self, &hint, "modelPicker.toggle").clicked() {
            self.log_command("modelPicker.toggle", None);
        }
        rect.left()
    }

    pub fn provider_mark(&self, painter: &egui::Painter, center: egui::Pos2, size: f32, instance: &str, dim: bool) {
        let driver = self.config.provider(instance).and_then(|provider| provider["driver"].as_str()).unwrap_or("");
        let (icon, color) = brand(driver).unwrap_or((icons::BOT, theme::muted()));
        icon.brand_or_icon(painter, center, size, if dim { tint(color, 0.6) } else { color });
        if let Some(color) = self.account_color(instance) {
            crate::accounts::account_dot(painter, center, size, color);
        }
    }

    /// The logo beside a model name, in the agent's own color.
    pub fn quiet_mark(&self, painter: &egui::Painter, center: egui::Pos2, size: f32, instance: &str) {
        self.provider_mark(painter, center, size, instance, false);
    }

    fn choose_option(&mut self, choice: &ModelSelection, option: &Value, value: impl Into<Value>) {
        let mut options = choice.options.as_ref().and_then(Value::as_array).cloned().unwrap_or_default();
        // One of the two sizes of a model takes the place of an own one.
        let other = |one: &Value| option["id"] == "contextWindow" && one["id"] == "contextLimit";
        options.retain(|one| one["id"] != option["id"] && !other(one));
        options.push(json!({ "id": option["id"], "value": value.into() }));
        let model = self.canonical_model(choice);
        self.choose(ModelSelection { model, options: Some(options.into()), ..choice.clone() });
    }

    fn effort_levels(&self, choice: &ModelSelection) -> Option<(&Value, Vec<&Value>, usize)> {
        let option = self.effort_option(choice)?;
        let injected = option["promptInjectedValues"].as_array();
        let levels: Vec<_> = option["options"]
            .as_array()?
            .iter()
            .filter(|one| one["id"].is_string() && !injected.is_some_and(|ids| ids.contains(&one["id"])))
            .collect();
        if levels.len() < 2 {
            return None;
        }
        let chosen = Self::chosen_option(choice, option);
        let value = chosen.as_deref().or_else(|| option["currentValue"].as_str());
        let at = levels.iter().position(|one| one["id"].as_str() == value).unwrap_or(0);
        Some((option, levels, at))
    }

    pub fn has_effort(&self) -> bool {
        self.effort_levels(&self.chosen_model()).is_some()
    }

    pub fn step_effort(&mut self, up: bool) -> bool {
        let choice = self.chosen_model();
        let Some((option, levels, at)) = self.effort_levels(&choice) else { return false };
        let next = if up { (at + 1).min(levels.len() - 1) } else { at.saturating_sub(1) };
        if next != at {
            self.choose_option(&choice, &option.clone(), levels[next]["id"].clone());
        }
        true
    }

    /// The effort of the chosen model at the end of its list, in a line above `foot`.
    pub fn effort_in_picker(&mut self, ui: &mut Ui, area: Rect, foot: f32) {
        let choice = self.chosen_model();
        let take = std::mem::take(&mut self.composer.takes_effort);
        let Some((option, levels, at)) = self.effort_levels(&choice) else { return };
        let line = Rect::from_min_max(pos2(area.left(), foot - EFFORT_LINE), pos2(area.right(), foot));
        ui.painter().hline(line.x_range(), line.top(), egui::Stroke::new(1.0, theme::border()));
        let next = effort_slider(ui, line, &levels, at, take);
        if next != at {
            self.choose_option(&choice, &option.clone(), levels[next]["id"].clone());
        }
    }

    /// Opens the menu of this button if a key asked for it.
    pub fn open_menu(&mut self, response: &Response, name: &str) {
        if self.composer.opens == Some(name) {
            self.composer.opens = None;
            self.open_popup(response);
        }
    }

    /// The keyboard begins at this line of the menu if it is the chosen one.
    pub fn mark_chosen(&mut self, line: &Response, chosen: bool) {
        if chosen && std::mem::take(&mut self.composer.marks) {
            line.request_focus();
        }
    }

    /// Opens a menu by a key. The next key is for the menu, so the message box loses the keyboard at once.
    fn open_popup(&mut self, response: &Response) {
        self.composer.marks = true;
        egui::Popup::open_id(&response.ctx, egui::Popup::default_response_id(response));
        response.ctx.memory_mut(egui::Memory::stop_text_input);
        response.ctx.request_repaint();
    }

    pub fn choose(&mut self, choice: ModelSelection) {
        self.composer.models.insert(self.draft_key(), choice);
    }

    /// Which models need a newer program of their agent, above `bottom` between `left` and `right`. Gives where
    /// the list ends.
    pub fn newer_models(&mut self, ui: &mut Ui, all: bool, wanted: &str, left: f32, right: f32, bottom: f32) -> f32 {
        let enabled = self.config.providers.iter().filter(|provider| provider["enabled"] == true);
        let mut top = bottom;
        if !all {
            return top;
        }
        // Accounts with the same program say the same.
        let notices: BTreeSet<String> = enabled.filter_map(|provider| newer_notice(provider, wanted)).collect();
        for notice in notices {
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = right - left;
            job.append(&format!("{notice} "), 0.0, xs(theme::muted()).size(12.0, 17.0).format());
            job.append("Provider settings", 0.0, xs(theme::text()).size(12.0, 17.0).weight(500.0).format());
            let words = ui.painter().layout_job(job);
            top -= words.size().y + 15.0;
            ui.painter().hline(left..=right, top, egui::Stroke::new(1.0, theme::border()));
            let at = pos2(left, top + 8.0);
            let spot = Rect::from_min_size(at, words.size());
            let response = ui.interact(spot, ui.scope_id().with(("newer", &notice)), Sense::click());
            let letters = notice.chars().count();
            let on_link =
                response.hover_pos().is_some_and(|to| usize::from(words.cursor_from_pos(to - at).index) > letters);
            ui.painter().galley(at, words, theme::muted());
            if on_link {
                ui.set_cursor_icon(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    self.open_sheet(crate::pages::Sheet::Settings);
                    ui.close();
                }
            }
        }
        top
    }

    /// The access at the end of the list of models. Only one popup can be open, so the choice is a part of
    /// this one.
    pub fn mode_in_picker(&mut self, ui: &mut Ui, area: Rect, foot: f32) {
        // The arrow says that the choice opens above.
        let arrow = pos2(area.right() - 27.0, foot + 23.0);
        let response = self.mode_face(ui, area.right() - 34.0, foot + 9.0, xs(theme::muted()), 14.0, true);
        icons::CHEVRON_UP.draw(ui.painter(), arrow, 12.0, tint(theme::muted(), 0.7));
        let on_arrow =
            ui.interact(square(arrow.x - 10.0, foot + 9.0, 28.0), ui.scope_id().with("arrow"), Sense::click());
        if response.clicked() || on_arrow.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.composer.picks_mode = !self.composer.picks_mode;
            self.composer.picks_size = false;
        }
        if !self.composer.picks_mode {
            return;
        }
        let panel = Rect::from_min_size(pos2(area.right() - 12.0 - 298.0, foot + 5.0 - 132.0), vec2(298.0, 132.0));
        theme::float(ui.painter(), panel, 12.0);
        // What lies below takes no clicks here.
        ui.interact(panel, ui.scope_id().with("modes"), Sense::click());
        xs(theme::muted()).weight(500.0).at(ui.painter(), panel.min + vec2(13.0, 11.0), "Permissions");
        let row = Rect::from_min_size(panel.min + vec2(13.0, 33.0), vec2(272.0, 28.0));
        theme::fill(ui.painter(), row, 8.0, theme::popup_control());
        let mode = self.chosen_mode();
        let mut shown = MODES.iter().find(|(id, ..)| *id == mode).unwrap_or(&MODES[3]);
        for (place, kind) in MODES.iter().enumerate() {
            let (id, name, _, icon) = kind;
            let at = row.min + vec2(2.0 + place as f32 * 67.0, 2.0);
            let part = Rect::from_min_size(at, vec2(67.0, 24.0));
            let response = ui.interact(part, ui.scope_id().with(("mode", place)), Sense::click());
            let response = menu_line(ui, response);
            let chosen = *id == mode;
            self.mark_chosen(&response, chosen);
            if chosen {
                theme::fill(ui.painter(), part, 6.0, theme::popup_active());
            }
            if response.has_focus() {
                theme::outline(ui.painter(), part, 6.0, theme::primary());
            }
            let color = if chosen || response.hovered() { theme::text() } else { theme::muted() };
            icon.draw(ui.painter(), part.center(), 14.0, color);
            if response.hovered() {
                shown = kind;
            }
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(*name).clicked() {
                self.change_mode(id);
                self.composer.picks_mode = false;
            }
        }
        sm(theme::text()).at(ui.painter(), panel.min + vec2(13.0, 67.0), shown.1);
        let about = xs(theme::muted()).wrap(ui.painter(), shown.2, 272.0);
        ui.painter().galley(panel.min + vec2(13.0, 89.0), about, theme::muted());
    }

    /// The options of the model that are on or off, at the left end of the list of models.
    pub fn toggles_in_picker(&mut self, ui: &mut Ui, choice: &ModelSelection, corner: egui::Pos2) {
        let mut left = corner.x;
        for (id, label, on) in self.toggles(choice) {
            let words = xs(theme::muted()).lay(ui.painter(), &label, 160.0);
            let rect = Rect::from_min_size(pos2(left, corner.y), vec2(words.size().x + 36.0, 28.0));
            let response = ui.interact(rect, ui.scope_id().with(("toggle", &id)), Sense::click());
            theme::fill(ui.painter(), rect, 8.0, theme::popup_control());
            theme::row(ui.painter(), rect.shrink(2.0), 6.0, on);
            let color = if on || response.hovered() { theme::text() } else { theme::muted() };
            let icon = if id == "ultracode" { icons::WORKFLOW } else { icons::ZAP };
            icon.at(ui.painter(), rect.min + vec2(10.0, 8.0), 12.0, if on { theme::popup_row_icon() } else { color });
            xs(color).at(ui.painter(), rect.min + vec2(26.0, 6.0), &label);
            left = rect.right() + 6.0;
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.choose_option(choice, &json!({ "id": id }), !on);
            }
        }
    }

    /// How much the agent may do without asking.
    fn mode_button(&mut self, ui: &mut Ui, right: f32, line: f32, look: Type, icon_size: f32, named: bool) -> f32 {
        let response = self.mode_face(ui, right, line, look, icon_size, named);
        self.open_menu(&response, "mode");
        if response.clicked() {
            self.log_command("composer.mode", None);
        }
        egui::Popup::menu(&response).align(egui::RectAlign::TOP_END).show(|ui| {
            ui.set_width(330.0);
            self.mode_rows(ui);
        });
        response.rect.left() - 8.0
    }

    fn mode_width(&self, ui: &Ui, look: Type, icon_size: f32) -> f32 {
        let mode = self.chosen_mode();
        let name = MODES.iter().find(|(id, ..)| *id == mode).unwrap_or(&MODES[3]).1;
        look.lay(ui.painter(), name, 200.0).size().x + icon_size + 6.0 + 16.0
    }

    /// The button with the access that counts now.
    fn mode_face(&self, ui: &Ui, right: f32, line: f32, look: Type, icon_size: f32, named: bool) -> Response {
        let mode = self.chosen_mode();
        let (_, name, about, icon) = MODES.iter().find(|(id, ..)| *id == mode).copied().unwrap_or(MODES[3]);
        let painter = ui.painter().clone();
        let words = look.lay(&painter, if named { name } else { "" }, 200.0);
        let width = if named { self.mode_width(ui, look, icon_size) } else { icon_size + 16.0 };
        let rect = Rect::from_min_size(pos2(right - width, line), vec2(width, 28.0));
        let response = ui.interact(rect, ui.scope_id().with("mode"), Sense::click());
        let near = crate::motion::lit(ui, &response, response.hovered());
        theme::fill(&painter, rect, 8.0, tint(theme::composer_hover(), near));
        icon.draw(&painter, pos2(rect.left() + 8.0 + icon_size / 2.0, line + 14.0), icon_size, look.color);
        let at = pos2(rect.left() + 14.0 + icon_size, line + 14.0 - words.size().y / 2.0);
        painter.galley(at, words, look.color);
        response.on_hover_cursor(egui::CursorIcon::PointingHand).keys(self, about, "composer.mode")
    }

    /// The four kinds of access. Gives whether one was chosen.
    fn mode_rows(&mut self, ui: &mut Ui) -> bool {
        let mode = self.chosen_mode();
        let mut chosen = false;
        for (id, name, about, icon) in MODES {
            let (row, response) = ui.allocate_exact_size(vec2(330.0, 48.0), Sense::click());
            let response = menu_line(ui, response);
            crate::keyboard::named(ui, &response, name);
            self.mark_chosen(&response, id == mode);
            let lit = id == mode || response.hovered();
            theme::row(ui.painter(), row, 8.0, lit);
            icon.at(ui.painter(), row.min + vec2(8.0, 8.0), 16.0, theme::row_icon(lit));
            sm(theme::text()).at(ui.painter(), row.min + vec2(32.0, 5.0), name);
            xs(theme::row_small(lit)).within(ui.painter(), row.min + vec2(32.0, 26.0), about, 270.0);
            if id == mode {
                icons::CHECK.at(ui.painter(), pos2(row.right() - 22.0, row.top() + 9.0), 14.0, theme::popup_row_icon());
            }
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.change_mode(id);
                chosen = true;
            }
        }
        chosen
    }

    /// Another access counts for a thread once the server has it. Until then its messages wait.
    pub fn change_mode(&mut self, mode: &str) {
        let key = self.draft_key();
        self.composer.modes.insert(key.clone(), mode.to_owned());
        if self.open.is_some() {
            let command = json!({
                "type": "thread.runtime-mode.set", "commandId": new_id(), "threadId": key, "runtimeMode": mode,
            });
            self.composer.changing.entry(key.clone()).or_default().0 += 1;
            let topic = Topic::Access { thread: key, mode: mode.to_owned() };
            self.ask("orchestration.dispatchCommand", command, topic);
        }
    }

    pub fn hear_access(&mut self, thread: &str, mode: &str, outcome: Result<Value, String>) {
        // The person chose another one meanwhile, whose answer is still to come.
        if let Some((left, _)) = self.composer.changing.get_mut(thread).filter(|(left, _)| *left > 1) {
            *left -= 1;
            return;
        }
        let waits = self.composer.changing.remove(thread).map(|(_, waits)| waits).unwrap_or_default();
        self.composer.modes.remove(thread);
        match outcome {
            Ok(_) => {
                if let Some(known) = self.shell.threads.get_mut(thread) {
                    mode.clone_into(&mut known.runtime_mode);
                }
                for Held { unsent, files, model, queued, kind } in waits {
                    match kind {
                        Kind::Message => self.dispatch(thread.to_owned(), unsent, files, &model, queued),
                        Kind::Side(floats) => self.ask_for_side(thread, unsent, files, model, floats),
                        Kind::GoOn(run, queue) => self.ask_to_go_on(thread, &run, queue, &model),
                    }
                }
            }
            Err(problem) => {
                let more = if waits.is_empty() { "" } else { " Your message was not sent and is in the box again." };
                for held in waits {
                    self.put_back(thread, held.unsent);
                }
                self.say(format!("The access was not changed. {problem}{more}"));
            }
        }
    }

    /// What stands around the box on the page for a new thread.
    fn draft_page(&mut self, ui: &mut Ui, area: Rect, frame: Rect) {
        let Some(project) = self.project_id() else { return };
        let painter = ui.painter().clone();
        let old = crate::look::current().old_chrome;
        let big = if old {
            if area.width() < 560.0 { sm(theme::text()).size(22.0, 28.0) } else { sm(theme::text()).size(30.0, 36.0) }
        } else {
            let big = match area.width() {
                wide if wide < 480.0 => sm(theme::text()).size(23.0, 29.0),
                wide if wide < 720.0 => sm(theme::text()).size(27.0, 34.0),
                _ => sm(theme::text()).size(34.0, 41.0),
            };
            Type { title: true, ..big.weight(850.0) }
        };
        let center = area.center().x;
        // Where the window is too low, there is only the box with what stands below it.
        let fits = |height: f32| frame.top() - height >= area.top() + 4.0;
        let tight = |look: Type| egui::TextFormat { extra_letter_spacing: look.size * -0.025, ..look.format() };
        if self.is_laptop(&project) {
            let look = tight(big);
            let mut job = egui::text::LayoutJob::single_section("What should we work on?".into(), look);
            job.wrap.max_width = area.width() - 40.0;
            let words = painter.layout_job(job);
            if !fits(85.0) {
                return self.around_box(ui, frame, &project);
            }
            let line = frame.top() - 85.0;
            if !old {
                crate::mascot::greet(ui, pos2(center, line), area.top() + self.note_height);
            }
            painter.galley(pos2(center - words.size().x / 2.0, line), words, theme::text());
            let mut home = sm(theme::text());
            home.weight = 500.0;
            let home = if old { home } else { sm(theme::text()).weight(500.0) };
            let below = home.lay(&painter, crate::bar::HOME, 200.0);
            painter.galley(pos2(center - below.size().x / 2.0, line + 46.0), below, theme::text());
        } else {
            let mut job = egui::text::LayoutJob::default();
            job.append("What should we build in ", 0.0, tight(big));
            let mut named = big;
            named.weight = 500.0;
            let named = if old { tight(named) } else { egui::TextFormat { color: theme::focus_line(), ..tight(big) } };
            job.append(&self.project_name(&project), 0.0, named);
            job.append("?", 0.0, tight(big));
            job.wrap.max_width = area.width() - 40.0;
            job.halign = egui::Align::Center;
            let words = painter.layout_job(job);
            if !fits(49.0 + words.size().y) {
                return self.around_box(ui, frame, &project);
            }
            let line = frame.top() - 49.0 - words.size().y;
            if !old {
                crate::mascot::greet(ui, pos2(center, line), area.top() + self.note_height);
            }
            let height = words.size().y;
            painter.galley(pos2(center, line), words, theme::text());
            let mut home = sm(theme::muted());
            home.weight = 500.0;
            let home = if old { home } else { sm(theme::muted()).weight(500.0) };
            let below = home.lay(&painter, "or use Home", 200.0);
            let at = pos2(center - below.size().x / 2.0, line + height + 10.0);
            let hit = Rect::from_min_size(at, below.size()).expand2(vec2(8.0, 3.0));
            let response = ui.interact(hit, ui.scope_id().with("laptop"), Sense::click());
            if response.hovered() {
                theme::fill(&painter, hit, 6.0, theme::control_rest());
                painter.galley_with_override_text_color(at, below, theme::text());
            } else {
                painter.galley(at, below, theme::muted());
            }
            crate::keyboard::named(ui, &response, "or use Home");
            crate::keyboard::ring(&painter, &response, 6.0);
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .keys(self, "New thread in Home", "chat.newWithoutProject")
                .clicked()
            {
                self.show_project(None);
            }
        }
        self.around_box(ui, frame, &project);
    }

    /// The folder and the branch for a new thread, below the box, and the access when it is not the full one.
    fn around_box(&mut self, ui: &mut Ui, frame: Rect, project: &str) {
        let mut right = frame.right() - 8.0;
        if crate::look::current().old_chrome || self.chosen_mode() != "full-access" {
            right = self.mode_button(ui, right, frame.bottom() + 6.0, xs(theme::muted()), 12.0, true);
        }
        if !self.is_laptop(project) {
            self.workspace_choice(ui, frame.left() + 8.0, frame.bottom() + 8.0, right + 4.0);
        }
    }

    /// The messages that wait for their turn, at the end of the conversation.
    pub fn queue(&mut self, ui: &mut Ui, corner: egui::Pos2, width: f32, draw: bool) -> f32 {
        let queued: Vec<(String, Option<String>)> =
            self.conversation.queued().iter().map(|run| (run.id.clone(), run.user_message_id.clone())).collect();
        let row_height = 84.0;
        let height = queued.len() as f32 * row_height;
        if !draw || queued.is_empty() {
            return height;
        }
        let settles = self.settles();
        let ids: Vec<String> = queued.iter().map(|(run, _)| run.clone()).collect();
        for (place, (run, message)) in queued.iter().enumerate() {
            let text = message.as_ref().and_then(|id| self.conversation.messages.get(id)).cloned().unwrap_or_default();
            // The others move up when one is sent or taken out.
            let id = ui.scope_id().with(("waiting", run));
            let goal = place as f32 * row_height;
            let top = corner.y + crate::motion::ahead(ui.ctx(), id, goal, crate::motion::FOLD, settles);
            crate::motion::passing(ui, id, (true, settles), (crate::motion::COLORS, 4.0), |ui, down| {
                // They are not sent yet, so they stand back until the pointer is over them.
                let row = Rect::from_min_size(pos2(corner.x, top + down), vec2(width, row_height));
                let near = ui.rect_contains_pointer(row);
                let near =
                    crate::motion::toward(ui.ctx(), id.with("near"), f32::from(u8::from(near)), crate::motion::COLORS);
                ui.multiply_opacity(0.5 + 0.5 * near);
                let painter = ui.painter().clone();
                let top = top + down;
                let right = corner.x + width;
                let words = sm(theme::muted()).lay(&painter, &text, width * 0.8 - 26.0);
                let size = vec2(words.size().x + 26.0, 38.0);
                let bubble = Rect::from_min_size(pos2(right - size.x, top), size);
                theme::dashed(&painter, bubble, 16.0, tint(theme::muted(), 0.4));
                painter.galley(bubble.min + vec2(13.0, 9.0), words, theme::muted());
                let line = top + 45.0;
                let thread = self.open.clone();
                let is_last = place + 1 == queued.len();
                let remove = icon_control(
                    ui,
                    square(right - 28.0, line, 24.0),
                    &format!("Remove {run}"),
                    icons::X,
                    14.0,
                    theme::muted(),
                );
                let remove = if is_last {
                    remove.keys(self, "Remove waiting message", "thread.cancelQueuedMessage")
                } else {
                    remove.hint("Remove waiting message")
                };
                if remove.clicked() {
                    if is_last {
                        self.log_command("thread.cancelQueuedMessage", None);
                    }
                    let command = json!({ "type": "queued-run.cancel", "threadId": thread, "runId": run });
                    self.command("The message was not removed", command);
                }
                let edit = icon_control(
                    ui,
                    square(right - 54.0, line, 24.0),
                    &format!("Edit {run}"),
                    icons::PENCIL,
                    14.0,
                    theme::muted(),
                );
                let edit = if is_last && !self.has_text() {
                    edit.keys(self, "Edit waiting message with an empty message box", "thread.editQueuedMessage")
                } else {
                    edit.hint("Edit waiting message")
                };
                if edit.clicked() {
                    if is_last {
                        self.log_command("thread.editQueuedMessage", None);
                    }
                    self.edit_waiting(run);
                }
                let wide = 88.86;
                let send = Rect::from_min_size(pos2(right - 56.0 - wide, line - 3.0), vec2(wide, 30.0));
                if place == 0 && !self.is_side {
                    self.peek.record(send, "thread.steerQueuedMessage");
                }
                let response = ui.interact(send, ui.scope_id().with(("now", run)), Sense::click());
                theme::fill(
                    &painter,
                    send,
                    8.0,
                    crate::motion::near(ui, &response, Color32::TRANSPARENT, theme::hover()),
                );
                icons::ARROW_UP.at(&painter, pos2(send.left() + 6.0, send.center().y - 7.0), 14.0, theme::muted());
                xs(theme::muted()).weight(500.0).at(
                    &painter,
                    pos2(send.left() + 24.0, send.center().y - 8.0),
                    "Send now",
                );
                let hint = if place == 0 {
                    let keys = self.shortcuts.label("thread.steerQueuedMessage");
                    let hint = crate::shortcuts::key_hint("Send waiting message now", &keys);
                    format!("{hint}\n{} also works in an empty message box", crate::keys::here("Ctrl+Enter"))
                } else {
                    "Send waiting message now".to_owned()
                };
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(hint).clicked() {
                    if place == 0 {
                        self.log_command("thread.steerQueuedMessage", None);
                    }
                    self.send_waiting(run);
                }
                // Alone it has no place to go to, and else the arrows come with the mouse.
                let row = Rect::from_min_max(pos2(corner.x, top), pos2(right, top + row_height - 8.0));
                if queued.len() < 2 || !ui.rect_contains_pointer(row) {
                    return;
                }
                for (up, icon, x) in
                    [(false, icons::CHEVRON_DOWN, send.left() - 26.0), (true, icons::CHEVRON_UP, send.left() - 50.0)]
                {
                    let last = if up { place == 0 } else { place + 1 == queued.len() };
                    let name = format!("{} {run}", if up { "Move up" } else { "Move down" });
                    let color = if last { tint(theme::muted(), 0.4) } else { theme::muted() };
                    if icon_button(ui, square(x, line, 24.0), &name, icon, 14.0, color).clicked() && !last {
                        let before = if up { ids.get(place - 1) } else { ids.get(place + 2) };
                        let command = json!({ "type": "queued-run.reorder", "threadId": thread, "runId": run, "beforeRunId": before });
                        self.command("The order was not changed", command);
                    }
                }
            });
        }
        height
    }
}

/// The first words of a message, until the thread gets a better title.
fn title_from(text: &str) -> String {
    let words: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
    words.trim_end().to_owned()
}

fn respond(thread: &str, request: &str) -> Value {
    json!({ "type": "runtime-request.respond", "commandId": new_id(), "threadId": thread, "requestId": request })
}

/// Takes Enter without Shift out of what was typed, and gives the other keys that were held with it.
/// It asks the event itself: when the window is slow, Shift can be up again before the frame is drawn.
pub fn take_enter(input: &mut egui::InputState) -> Option<Modifiers> {
    let held = |event: &egui::Event| match event {
        egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if !modifiers.shift => Some(*modifiers),
        _ => None,
    };
    let first = input.events.iter().find_map(held)?;
    input.events.retain(|event| held(event).is_none());
    Some(first)
}

/// Takes a key out of what was typed, with the letter that some systems send beside it.
pub fn take_events(input: &mut egui::InputState, key: Key) {
    input.events.retain(|event| match event {
        egui::Event::Key { key: other, pressed: true, .. } => *other != key,
        egui::Event::Copy => key != Key::C,
        egui::Event::Cut => key != Key::X,
        event => !matches!(event, egui::Event::Text(_)),
    });
}

/// Takes a shortcut out of what was typed, with the letter that some systems send beside it.
pub fn take_shortcut(input: &mut egui::InputState, modifiers: Modifiers, key: Key) -> bool {
    let taken = input.consume_key(modifiers, key);
    if taken {
        input.events.retain(|event| !matches!(event, egui::Event::Text(_)));
    }
    taken
}

/// What a person must do to use the newest models of an agent, as the web app says it.
fn newer_notice(provider: &Value, wanted: &str) -> Option<String> {
    let fits =
        |model: &&Value| ["name", "slug"].iter().any(|part| text_of(&model[*part]).to_lowercase().contains(wanted));
    let models: Vec<&Value> = provider["updateRequiredModels"].as_array()?.iter().filter(fits).collect();
    let version = |text: &str| -> Vec<u64> {
        text.trim_start_matches('v').split(['.', '-']).map_while(|part| part.parse().ok()).collect()
    };
    let needed = models.iter().filter_map(|model| model["minVersion"].as_str()).max_by_key(|text| version(text))?;
    let names: Vec<String> = models.iter().map(|model| text_of(&model["name"])).collect();
    let names = match names.as_slice() {
        [first, last] => format!("{first} and {last}"),
        [rest @ .., last] if !rest.is_empty() => format!("{}, and {last}", rest.join(", ")),
        names => names.concat(),
    };
    let agent = match provider["driver"].as_str() {
        Some("claudeAgent") => "Claude Code",
        Some("codex") => "the Codex CLI",
        Some("antigravity") => "Google Antigravity CLI",
        Some(driver) if slop_factory_server::agents::of(driver).is_some() => crate::order::name_of(driver),
        _ => provider["displayName"].as_str().unwrap_or("the agent"),
    };
    let needed = needed.trim_start_matches('v');
    let latest = provider["versionAdvisory"]["latestVersion"].as_str().map(|text| text.trim_start_matches('v'));
    if let Some(latest) = latest.filter(|latest| version(latest) < version(needed)) {
        return Some(format!(
            "Using {names} requires {agent} v{needed} or newer, but the newest this install can update to is v{latest}. \
             Install {agent} another way or wait for a newer release."
        ));
    }
    Some(format!("Update {agent} to v{needed} or newer to use {names}."))
}

/// What the round button at the end of the box does.
#[derive(Clone, Copy, PartialEq)]
enum Round {
    Send,
    Stop,
    /// Goes on with what ended too early.
    GoOn,
}

/// "arrow-up" of Lucide at 20, with lines of 2.4 as in the web app. The font has thinner ones, and hinting
/// makes their round ends sharp.
fn soft_arrow(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    const HALF: f32 = 1.0;
    let part = 20.0 / 24.0;
    let [left, tip, right, foot] =
        [(-7.0, 0.0), (0.0, -7.0), (7.0, 0.0), (0.0, 7.0)].map(|(x, y)| center + vec2(x, y) * part);
    for end in [left, right, foot] {
        painter.line_segment([tip, end], egui::Stroke::new(HALF * 2.0, color));
    }
    for end in [left, tip, right, foot] {
        painter.circle_filled(end, HALF, color);
    }
}

/// "play" of Lucide at 16, filled and with its line of 2 around it: each corner is a part of a circle.
pub fn soft_triangle(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    const STEPS: usize = 8;
    let part = 16.0 / 24.0;
    let corners = [(-5.0, -7.0, 180.0_f32), (7.0, 0.0, 300.0), (-5.0, 7.0, 60.0)];
    let points = corners.iter().flat_map(|&(x, y, from)| {
        let middle = center + vec2(x, y) * part;
        (0..=STEPS).map(move |step| {
            let angle = (from + 120.0 * step as f32 / STEPS as f32).to_radians();
            middle + egui::Vec2::angled(angle) * 3.0 * part
        })
    });
    painter.add(egui::Shape::convex_polygon(points.collect(), color, egui::Stroke::NONE));
}

/// The key stays while its sign goes over into another one. Gives whether it was clicked.
fn round_button(ui: &Ui, rect: Rect, what: Round, on: bool, settles: bool, stop_hint: &str) -> bool {
    use crate::motion;
    let (name, about) = match what {
        Round::Send => ("send", "Send message (Enter)"),
        Round::Stop => ("stop", stop_hint),
        Round::GoOn => ("go on", "Resume (Enter)"),
    };
    let response = ui.interact(rect, ui.scope_id().with(name), Sense::click());
    let id = ui.scope_id().with("round button");
    let old = crate::look::current().old_chrome;
    let goal = if on {
        1.0
    } else if old {
        0.5
    } else {
        0.0
    };
    let shown = motion::ahead(ui.ctx(), id.with("on"), goal, motion::COLORS, settles);
    let since = motion::mark(ui);
    if old {
        ui.painter().circle_filled(rect.center(), rect.width() / 2.0, theme::primary().gamma_multiply(shown));
    } else {
        let fill = motion::blend(theme::control_rest(), theme::primary(), shown);
        crate::key::key(ui, &response, rect, 12.0, fill);
    }
    let (painter, at) = (ui.painter(), rect.center());
    for (sign, name) in [(Round::Send, "arrow"), (Round::Stop, "square"), (Round::GoOn, "triangle")] {
        let goal = f32::from(u8::from(what == sign));
        let part = motion::ahead(ui.ctx(), id.with(name), goal, motion::COLORS, settles);
        let ink = if old { Color32::WHITE } else { motion::blend(theme::icon(), theme::on_primary(), shown) };
        let color = tint(ink, part * if old { shown } else { 1.0 });
        match sign {
            _ if part == 0.0 => {}
            Round::Send => soft_arrow(painter, at, color),
            Round::Stop => theme::fill(painter, Rect::from_center_size(at, vec2(11.0, 11.0)), 2.0, color),
            Round::GoOn => soft_triangle(painter, at, color),
        }
    }
    if on {
        motion::press(ui, &response, since);
    }
    crate::reader::name(&response, about);
    if !on {
        return false;
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    response.hint(about).clicked()
}

fn stop_button(ui: &Ui, rect: Rect, hint: &str) -> bool {
    let response = ui.interact(rect, ui.scope_id().with("stop"), Sense::click());
    let since = crate::motion::mark(ui);
    crate::key::main(ui, &response, rect, 9.0);
    theme::fill(ui.painter(), Rect::from_center_size(rect.center(), vec2(11.0, 11.0)), 2.0, theme::on_primary());
    crate::motion::press(ui, &response, since);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(hint).clicked()
}

/// A button with words: in the color of the theme for the main one, gray for the others.
pub fn button(ui: &Ui, rect: Rect, text: &str, name: &str, main: bool) -> Response {
    let since = crate::motion::mark(ui);
    let response = ui.interact(rect, ui.scope_id().with(("button", name)), Sense::click());
    let painter = ui.painter();
    let color = if main {
        crate::key::main(ui, &response, rect, 9.0);
        theme::on_primary()
    } else {
        crate::key::plain(ui, &response, rect, 9.0);
        theme::text()
    };
    let words = sm(color).weight(600.0).lay(painter, text, rect.width());
    painter.galley(rect.center() - words.size() / 2.0, words, color);
    crate::motion::press(ui, &response, since);
    let hint = if text.is_empty() { name } else { text };
    response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(hint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_grows_softly_and_letters_count_meanwhile() {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let projection = json!({ "thread": { "id": "a", "projectId": "p", "lineage": {} } });
        let snapshot = json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection });
        assert!(app.conversation.apply(snapshot).is_ok());
        // The room of a tip would hide a part of the motion. It has a test of its own.
        app.toggle_tips();
        let draw = |app: &mut App, time: f64, events: Vec<egui::Event>| {
            let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0));
            let input = egui::RawInput { screen_rect: Some(area), time: Some(time), events, ..Default::default() };
            app.ctx.clone().run_ui(input, |ui| app.room = app.composer(ui, area)).textures_delta.clear();
        };
        app.composer.focus = true;
        for step in 0..5 {
            draw(&mut app, f64::from(step) * 0.2, vec![]);
        }
        let low = app.room;
        app.stored.set_draft("a", "one\ntwo\nthree\nfour\nfive".into());
        draw(&mut app, 1.0, vec![]);
        draw(&mut app, 1.016, vec![]);
        let half = app.room;
        assert!(half > low + 5.0, "{low} {half}");
        draw(&mut app, 1.032, vec![egui::Event::Text("!".into())]);
        assert!(app.stored.draft("a").ends_with("five!"), "{:?}", app.stored.draft("a"));
        for step in 0..5 {
            draw(&mut app, 1.3 + f64::from(step) * 0.1, vec![]);
        }
        let high = app.room;
        assert!(high > half + 1.0, "{half} {high}");
        // What stands on the box comes out from behind it, and goes back.
        app.stored.replies.insert("a".into(), json!({ "label": "Words", "itemId": "x" }));
        let mut rooms = Vec::new();
        for time in [2.0, 2.05, 2.3, 2.4] {
            draw(&mut app, time, vec![]);
            rooms.push(app.room - high);
        }
        assert!(rooms[1] > 4.0 && rooms[1] < 32.0 && rooms[3] == crate::replies::STRIP, "{rooms:?}");
        app.stored.replies.remove("a");
        draw(&mut app, 3.0, vec![]);
        draw(&mut app, 3.05, vec![]);
        assert!(app.room > high + 2.0 && app.room < high + 32.0);
        draw(&mut app, 3.3, vec![]);
        draw(&mut app, 3.4, vec![]);
        assert_eq!(app.room, high);
        // The page for a new thread: the box goes to its middle, and then its upper edge stays while it grows.
        app.stored.set_draft("a", String::new());
        (app.open, app.composer.moves) = (None, true);
        let key = app.draft_key();
        let mut rooms = Vec::new();
        for (time, text) in
            [(4.0, ""), (4.09, ""), (4.4, ""), (4.5, ""), (4.6, "1\n2\n3\n4\n5"), (4.62, ""), (4.65, ""), (5.0, "")]
        {
            if !text.is_empty() {
                app.stored.set_draft(&key, text.into());
            }
            draw(&mut app, time, vec![]);
            rooms.push(app.room);
        }
        assert!(rooms[1] > low + 20.0 && rooms[1] < rooms[3] - 20.0, "{low} {rooms:?}");
        assert!(rooms[3..].iter().all(|room| (room - rooms[3]).abs() < 0.1), "{rooms:?}");
    }

    #[test]
    fn shift_counts_as_it_was_when_enter_was_pressed() {
        let press = |modifiers| egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        // Shift is already up again: `modifiers` of the whole frame says nothing.
        let mut input = egui::InputState::default();
        input.events = vec![press(Modifiers::SHIFT)];
        assert_eq!(take_enter(&mut input), None);
        assert_eq!(input.events.len(), 1);
        input.events.push(press(Modifiers::COMMAND));
        assert_eq!(take_enter(&mut input), Some(Modifiers::COMMAND));
        assert_eq!(input.events.len(), 1);
    }

    #[test]
    fn newer_models_say_what_they_need() {
        let model = |name: &str, version: &str| json!({ "name": name, "slug": name, "minVersion": version });
        let mut provider = json!({ "driver": "claudeAgent", "updateRequiredModels": [] });
        assert_eq!(newer_notice(&provider, ""), None);
        provider["updateRequiredModels"] =
            json!([model("One", "2.1.9"), model("Two", "2.1.10"), model("Three", "2.0")]);
        let all = "Update Claude Code to v2.1.10 or newer to use One, Two, and Three.";
        assert_eq!(newer_notice(&provider, "").as_deref(), Some(all));
        provider["versionAdvisory"] = json!({ "latestVersion": "2.1.9" });
        assert!(newer_notice(&provider, "one").unwrap().starts_with("Update Claude Code to v2.1.9 or"));
        assert!(newer_notice(&provider, "two").unwrap().contains("can update to is v2.1.9. Install"));
    }

    #[test]
    fn models_are_named_as_in_the_web_app() {
        assert_eq!(short("Claude Sonnet 5.6"), "Sonnet 5.6");
        assert_eq!(short("GPT-6 Luna"), "6 Luna");
    }

    #[test]
    fn the_usual_value_counts_until_another_is_chosen() {
        let option = json!({ "id": "effort", "options": [{ "id": "low" }, { "id": "medium", "isDefault": true }] });
        let mut choice = ModelSelection::default();
        assert_eq!(App::chosen_option(&choice, &option).as_deref(), Some("medium"));
        choice.options = Some(json!([{ "id": "effort", "value": "low" }]));
        assert_eq!(App::chosen_option(&choice, &option).as_deref(), Some("low"));
        choice.options = Some(json!([{ "id": "effort", "value": "max" }]));
        assert_eq!(App::chosen_option(&choice, &option).as_deref(), Some("medium"));
    }

    #[test]
    fn gemini_effort_splits_and_resolves_legacy_aliases() {
        assert_eq!(split_trailing_effort("Gemini Neon (High)"), ("Gemini Neon", Some("High")));
        assert_eq!(split_trailing_effort("Gemini Neon (XHigh)"), ("Gemini Neon", Some("Extra High")));
        assert_eq!(split_trailing_effort("Orchestrator (Neon)"), ("Orchestrator (Neon)", None));

        let (mut app, _wire) = crate::app::fake::window();
        app.config.providers = vec![json!({
            "instanceId": "antigravity",
            "driver": "antigravity",
            "enabled": true,
            "models": [
                {
                    "slug": "gemini-4-neon",
                    "name": "Gemini Neon",
                    "aliases": ["gemini-4-neon-high", "gemini-4-neon-low", "gemini-4-neon-xhigh"],
                    "capabilities": {
                        "optionDescriptors": [{
                            "id": "effort",
                            "label": "Reasoning",
                            "type": "select",
                            "options": [
                                { "id": "low", "label": "Low" },
                                { "id": "high", "label": "High", "isDefault": true },
                                { "id": "xhigh", "label": "Extra High" }
                            ]
                        }]
                    }
                },
                { "slug": "gemini-legacy", "name": "Gemini Legacy (High)", "capabilities": null }
            ]
        })];

        let grouped =
            ModelSelection { instance_id: "antigravity".into(), model: "gemini-4-neon".into(), options: None };
        assert_eq!(app.model_button_parts(&grouped), ("Gemini Neon".into(), "High".into()));

        let legacy_low =
            ModelSelection { instance_id: "antigravity".into(), model: "gemini-4-neon-low".into(), options: None };
        assert_eq!(app.canonical_model(&legacy_low), "gemini-4-neon");
        assert_eq!(app.model_button_parts(&legacy_low), ("Gemini Neon".into(), "Low".into()));

        let legacy_xhigh =
            ModelSelection { instance_id: "antigravity".into(), model: "gemini-4-neon-xhigh".into(), options: None };
        assert_eq!(app.model_button_parts(&legacy_xhigh), ("Gemini Neon".into(), "Extra High".into()));

        let ungrouped =
            ModelSelection { instance_id: "antigravity".into(), model: "gemini-legacy".into(), options: None };
        assert_eq!(app.model_button_parts(&ungrouped), ("Gemini Legacy".into(), "High".into()));
    }

    #[test]
    fn first_message_starts_moving_to_bottom_and_shows_message_before_server_answers() {
        let (mut app, mut wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        app.toggle_tips();
        app.show_draft();
        let draw = |app: &mut App, time: f64, events: Vec<egui::Event>| {
            let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0));
            let input = egui::RawInput { screen_rect: Some(area), time: Some(time), events, ..Default::default() };
            app.ctx.clone().run_ui(input, |ui| app.room = app.composer(ui, area)).textures_delta.clear();
        };
        let key = app.draft_key();
        let mut choice = app.new_model();
        choice.model = "selected-for-first-message".into();
        app.composer.models.insert(key.clone(), choice.clone());
        app.composer.focus = true;
        app.stored.set_draft(&key, "hello from first chat".into());
        for step in 0..5 {
            draw(&mut app, f64::from(step) * 0.2, vec![]);
        }
        let middle = app.room;
        let enter = egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        // Enter clears the draft and enters optimistic launch state immediately.
        draw(&mut app, 1.0, vec![enter]);
        let (id, sent) = wire.asked("orchestration.launchThread");
        assert!(app.is_launching());
        assert_eq!(app.stored.draft(&key), "");
        assert_eq!(app.conversation.items.len(), 1);
        assert_eq!(app.conversation.items[0].text, "hello from first chat");
        assert!(app.ui_busy());
        // On the very next frame, before the server replies, the box is already gliding down toward the bottom.
        draw(&mut app, 1.016, vec![]);
        assert_eq!(sent["modelSelection"], json!(choice));
        assert_eq!(app.chosen_model(), choice);
        let moving = app.room;
        assert!(moving < middle - 30.0, "box should move right after Enter: {middle} {moving}");
        // Server confirms with a projection: handoff keeps the open thread ready and continues gliding smoothly.
        let thread = sent["threadId"].as_str().unwrap().to_owned();
        let msg = sent["initialMessage"]["messageId"].clone();
        let projection = json!({
            "thread": { "id": thread, "projectId": "p", "title": "hello from first chat", "lineage": {}, "modelSelection": choice },
            "runs": [{ "id": "r1", "ordinal": 1, "status": "running", "userMessageId": msg }],
            "turnItems": [{
                "id": "item1", "runId": "r1", "ordinal": 1, "status": "completed",
                "type": "user_message", "messageId": msg, "text": "hello from first chat"
            }]
        });
        app.finish(id, Ok(json!({ "threadId": thread, "sequence": 2, "projection": projection })));
        assert!(!app.is_launching());
        assert_eq!(app.open.as_deref(), Some(thread.as_str()));
        assert_eq!(app.chosen_model(), choice);
        assert!(!app.settles());
        assert!(app.conversation.loaded);
        assert_eq!(app.conversation.items[0].id, "item1");
        draw(&mut app, 1.06, vec![]);
        assert!(app.room < moving, "glide should continue after confirmation: {moving} {}", app.room);
        for step in 0..4 {
            draw(&mut app, 1.4 + f64::from(step) * 0.1, vec![]);
        }
        let bottom = app.room;
        assert!(bottom < middle - 200.0, "box should settle at the bottom: {middle} {bottom}");

        // If launching fails, the draft comes back and the box glides back up to the middle.
        app.show_thread("a");
        app.show_draft();
        for step in 0..4 {
            draw(&mut app, 2.0 + f64::from(step) * 0.2, vec![]);
        }
        let key = app.draft_key();
        app.stored.set_draft(&key, "try again".into());
        app.send(false);
        let (id, _) = wire.asked("orchestration.launchThread");
        assert!(app.is_launching());
        draw(&mut app, 3.0, vec![]);
        assert!(app.room < middle - 20.0);
        app.finish(id, Err("No.".into()));
        assert!(!app.is_launching());
        assert_eq!(app.stored.draft(&key), "try again");
        for step in 0..5 {
            draw(&mut app, 3.5 + f64::from(step) * 0.1, vec![]);
        }
        assert!((app.room - middle).abs() < 1.0, "box should return to middle: {} {middle}", app.room);
    }
}
