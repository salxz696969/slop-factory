//! The size of the context window: the ring in the button of the model, and the line in its menu that changes the size.
//! What a model recommends and can do comes from the server (`rust/src/core/context_size.rs`).

use crate::app::App;
use crate::bar::menu_choice;
use crate::keyboard::{field_id, light, named};
use crate::model::ModelSelection;
use crate::peek::Keyed;
use crate::theme::{self, icons, sm, tint, xs};
use eframe::egui::{self, Key, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

/// The option of a model selection with the person's own size.
const LIMIT: &str = "contextLimit";
/// The option of some models of Claude that come in two sizes.
const KIND: &str = "contextWindow";
/// How wide the ring in the button of the model is, with the space before it.
const RING: f32 = 30.0;
const MENU: f32 = 292.0;
/// How high the line of the context is in the list of models.
const LINE: f32 = 46.0;

/// What the server says about a model, in tokens.
#[derive(Clone, Debug, Default, PartialEq)]
struct Sizes {
    recommended: i64,
    /// What the person set for the whole account.
    own: Option<i64>,
    offered: Vec<i64>,
    least: i64,
    most: i64,
}

impl Sizes {
    fn read(value: &Value) -> Option<Self> {
        Some(Sizes {
            recommended: value["recommended"].as_i64()?,
            own: value["own"].as_i64(),
            offered: value["offered"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect(),
            least: value["least"].as_i64()?,
            most: value["most"].as_i64()?,
        })
    }

    fn has(&self, size: i64) -> bool {
        (self.least..=self.most).contains(&size)
    }

    fn usual(&self) -> i64 {
        self.own.unwrap_or(self.recommended)
    }
}

/// A number of tokens as in "400k" or "1M".
fn short(tokens: i64) -> String {
    match tokens {
        ..1_000 => tokens.to_string(),
        1_000..999_500 => format!("{}k", (tokens + 500) / 1_000),
        _ => {
            let whole = format!("{:.2}", tokens as f64 / 1e6);
            format!("{}M", whole.trim_end_matches('0').trim_end_matches('.'))
        }
    }
}

/// What the person typed: "300k", "0.5M", "300,000". A small number alone means thousands, as in Claude Code.
fn typed(text: &str) -> Option<i64> {
    let text: String = text.to_lowercase().chars().filter(|letter| !letter.is_whitespace() && *letter != '_').collect();
    let (number, times) = match text.strip_suffix(['k', 'm']) {
        Some(number) if text.ends_with('k') => (number.replace(',', "."), 1e3),
        Some(number) => (number.replace(',', "."), 1e6),
        None => (text.replace([',', '.'], ""), 1.0),
    };
    if !number.starts_with(|first: char| first.is_ascii_digit()) {
        return None;
    }
    let number: f64 = number.parse().ok()?;
    let times = if times == 1.0 && number <= 1_000.0 { 1e3 } else { times };
    let tokens = (number * times).round();
    (tokens > 0.0 && tokens < 1e12).then_some(tokens as i64)
}

fn option<'a>(choice: &'a ModelSelection, id: &str) -> Option<&'a str> {
    let options = choice.options.as_ref()?.as_array()?;
    options.iter().find(|option| option["id"] == id)?["value"].as_str()
}

fn without(choice: &ModelSelection, ids: &[&str]) -> Vec<Value> {
    let mut options = choice.options.as_ref().and_then(Value::as_array).cloned().unwrap_or_default();
    options.retain(|option| ids.iter().all(|id| option["id"] != *id));
    options
}

fn with(choice: &ModelSelection, options: Vec<Value>) -> ModelSelection {
    ModelSelection { options: (!options.is_empty()).then(|| options.into()), ..choice.clone() }
}

/// The choice for another thread: an own size belongs to the thread it was set in.
pub fn without_own_size(choice: &ModelSelection) -> ModelSelection {
    with(choice, without(choice, &[LIMIT]))
}

impl App {
    fn context_sizes(&self, choice: &ModelSelection) -> Option<Sizes> {
        Sizes::read(&self.model_entry(choice)?["contextSizes"])
    }

    /// The size that counts for the next message, or what the agent said last about a model that nobody knows.
    fn context_size(&self) -> Option<i64> {
        let choice = self.chosen_model();
        let Some(sizes) = self.context_sizes(&choice) else {
            return self.conversation.usage.filter(|_| self.open.is_some()).map(|(_, most)| most);
        };
        let limit = option(&choice, LIMIT).and_then(|limit| limit.parse().ok()).filter(|limit| sizes.has(*limit));
        let kind = || option(&choice, KIND).and_then(typed).filter(|size| sizes.offered.contains(size));
        Some(limit.or_else(kind).unwrap_or(sizes.usual()))
    }

    /// How many tokens the conversation holds.
    fn context_used(&self) -> Option<i64> {
        self.conversation.usage.filter(|_| self.open.is_some()).map(|(used, _)| used)
    }

    /// The choice with another size, or without one, so that the usual size counts.
    fn sized(&self, choice: &ModelSelection, size: Option<i64>) -> ModelSelection {
        let mut options = without(choice, &[LIMIT, KIND]);
        if let Some(size) = size {
            // A kind that the model comes in is a choice of the web app and the phone too.
            let kinds = self.choices(choice).into_iter().find(|option| option["id"] == KIND);
            let kinds = kinds.and_then(|kinds| kinds["options"].as_array()).into_iter().flatten();
            let kind = kinds.filter_map(|kind| kind["id"].as_str()).find(|id| typed(id) == Some(size));
            options.push(match kind {
                Some(kind) => json!({ "id": KIND, "value": kind }),
                None => json!({ "id": LIMIT, "value": size.to_string() }),
            });
        }
        with(choice, options)
    }

    /// The options that go along to another model. An own size only goes to one of the same maker that can do it.
    pub fn options_for(&self, from: &ModelSelection, instance: &str, slug: &str) -> Option<Value> {
        let to = ModelSelection { instance_id: instance.to_owned(), model: slug.to_owned(), options: None };
        let maker = |instance: &str| self.config.provider(instance).map(|provider| provider["driver"].clone());
        let limit = option(from, LIMIT).and_then(|limit| limit.parse().ok());
        let fits = limit.is_none_or(|limit| self.context_sizes(&to).is_some_and(|sizes| sizes.has(limit)));
        if fits && maker(&from.instance_id) == maker(instance) {
            return from.options.clone();
        }
        with(from, without(from, &[LIMIT])).options
    }

    fn choose_size(&mut self, size: Option<i64>) {
        let choice = self.sized(&self.chosen_model(), size);
        self.choose(choice);
    }

    /// How much of the context the conversation takes, from 0 to 1.
    fn context_share(&self) -> Option<f32> {
        let (used, size) = (self.context_used()?, self.context_size()?);
        Some((used as f32 / size.max(1) as f32).min(1.0))
    }

    /// The part of it as on the button of the model.
    fn context_percent(&self) -> Option<String> {
        Some(format!("{:.0}%", (self.context_share()? * 100.0).ceil()))
    }

    /// How wide the ring in the button of the model is. A new chat has none.
    pub fn context_width(&self) -> f32 {
        if self.context_share().is_some() { RING } else { 0.0 }
    }

    /// The ring at the end of the button of the model, with the number in it.
    pub fn context_ring(&self, ui: &Ui, right: f32, line: f32) {
        let Some(share) = self.context_share() else { return };
        let center = pos2(right - 11.0, line + 14.0);
        self.ring(ui, center, 10.0, share);
        let number = format!("{:.0}", (share * 100.0).ceil());
        let size = if number.len() > 2 { 8.0 } else { 9.5 };
        let number = xs(theme::text()).size(size, size + 2.0).weight(600.0).lay(ui.painter(), &number, 20.0);
        ui.painter().galley(center - number.size() / 2.0, number, theme::text());
    }

    fn ring(&self, ui: &Ui, center: egui::Pos2, radius: f32, share: f32) {
        ui.painter().circle_stroke(center, radius, egui::Stroke::new(1.6, tint(theme::muted(), 0.35)));
        // Each thread has a ring of its own, which only moves when that thread grows.
        let id = ui.scope_id().with(("context ring", self.draft_key()));
        let share = crate::motion::toward(ui.ctx(), id, share, crate::motion::SLOWER);
        if share > 0.0 {
            let arc = (0..=24)
                .map(|step| step as f32 / 24.0 * share * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2)
                .map(|angle| center + egui::Vec2::angled(angle) * radius);
            ui.painter().line(arc.collect(), egui::Stroke::new(1.6, theme::success()));
        }
    }

    /// What the button of the model says about the context when the mouse is on it.
    pub fn context_hint(&self) -> Option<String> {
        let (used, size) = (self.context_used()?, self.context_size()?);
        let mut hint = format!("Context: {} of {} tokens used", spaced(used), spaced(size));
        if let Some(thread) = self.open_thread()
            && thread.model_selection == self.chosen_model()
            && let Some(detail) = crate::cache_warning::detail(thread)
        {
            hint.push('\n');
            hint.push_str(&detail);
        }
        Some(hint)
    }

    /// How high the line of the context in the list of models is.
    pub fn context_line(&self) -> f32 {
        if self.context_size().is_some() { LINE } else { 0.0 }
    }

    /// The context in the list of models, in a line above `foot`: how much is used, and its size, which opens
    /// the other sizes above it.
    pub fn context_in_picker(&mut self, ui: &mut Ui, area: Rect, foot: f32) {
        let Some(size) = self.context_size() else { return };
        let painter = ui.painter().clone();
        let line = Rect::from_min_max(pos2(area.left(), foot - LINE), pos2(area.right(), foot));
        painter.hline(line.x_range(), line.top(), egui::Stroke::new(1.0, theme::border()));
        let middle = line.center().y;
        self.ring(ui, pos2(line.left() + 21.0, middle), 6.5, self.context_share().unwrap_or(0.0));
        let named = sm(theme::muted()).weight(500.0);
        let end = line.left() + 34.0 + named.at(&painter, pos2(line.left() + 34.0, middle - 10.0), "Context");

        let label = match (self.context_used(), self.context_percent()) {
            (Some(used), Some(percent)) => format!("{percent} · {} of {}", short(used), short(size)),
            _ => short(size),
        };
        let label = sm(theme::text()).weight(600.0).lay(&painter, &label, 190.0);
        let chip = Rect::from_min_max(
            pos2(line.right() - 42.0 - label.size().x, middle - 14.0),
            pos2(line.right() - 8.0, middle + 14.0),
        );
        let response = light(ui, ui.interact(chip, ui.scope_id().with("context sizes"), Sense::click()));
        named_size(ui, &response, size);
        let near = crate::motion::lit(ui, &response, response.hovered() || self.composer.picks_size);
        theme::fill(&painter, chip, 8.0, tint(theme::popup_control(), near));
        painter.galley(pos2(chip.left() + 8.0, middle - label.size().y / 2.0), label, theme::text());
        icons::CHEVRON_UP.draw(&painter, pos2(chip.right() - 14.0, middle), 12.0, tint(theme::muted(), 0.7));
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.composer.picks_size = !self.composer.picks_size;
            self.composer.picks_mode = false;
            self.log_command("composer.context", None);
        }
        if self.can_compact() && chip.left() - end > 96.0 {
            let button = Rect::from_min_size(pos2(chip.left() - 84.0, middle - 13.0), vec2(76.0, 26.0));
            let response = crate::composer::button(ui, button, "Compact", "compact", false);
            if response.keys(self, "Summarize the chat so far", "composer.compact").clicked() {
                self.log_command("composer.compact", None);
                self.compact();
                ui.close();
            }
        }
        if !self.composer.picks_size {
            self.composer.own_size.clear();
            return;
        }
        // As high as its lines, which the picture before this one knows.
        let id = ui.scope_id().with("sizes");
        let high = ui.data(|data| data.get_temp::<f32>(id));
        let bottom = line.top() + 4.0;
        let panel = Rect::from_min_max(
            pos2(line.right() - 12.0 - MENU - 12.0, bottom - high.unwrap_or(160.0) - 12.0),
            pos2(line.right() - 12.0, bottom),
        );
        theme::float(&painter, panel, 12.0);
        // What lies below takes no clicks here.
        ui.interact(panel, id.with("panel"), Sense::click());
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(panel.shrink(6.0)));
        inside.spacing_mut().item_spacing.y = 0.0;
        self.context_sizes_list(&mut inside, size);
        let now = inside.min_rect().height();
        if high != Some(now) {
            ui.data_mut(|data| data.insert_temp(id, now));
            ui.ctx().request_discard("the list of sizes has another height");
        }
    }

    fn context_sizes_list(&mut self, ui: &mut Ui, size: i64) {
        ui.set_width(MENU);
        let choice = self.chosen_model();
        let Some(sizes) = self.context_sizes(&choice) else {
            return note(ui, "The sizes of this model are not known, so its agent decides.", theme::muted());
        };
        let mut rows = Vec::new();
        if let Some(own) = sizes.own {
            rows.push(("Set for this account", own, None));
        }
        let explicit = sizes.own.is_some().then_some(sizes.recommended);
        rows.push(("Recommended", sizes.recommended, explicit));
        for offered in &sizes.offered {
            if rows.iter().all(|(_, size, _)| size != offered) {
                let name = if *offered == sizes.most { "Largest" } else { "Smaller" };
                rows.push((name, *offered, Some(*offered)));
            }
        }
        let is_own = rows.iter().all(|(_, row, _)| *row != size);
        let mut chosen = None;
        for (name, row, value) in rows {
            let line = size_row(ui, name, row, row == size);
            self.mark_chosen(&line, row == size);
            if line.clicked() {
                chosen = Some(value);
            }
        }
        if let Some(own) = self.own_size_row(ui, &sizes, is_own.then_some(size)) {
            chosen = Some(Some(own));
        }
        let wanted = typed(&self.composer.own_size);
        match wanted {
            None if !self.composer.own_size.trim().is_empty() => {
                note(ui, "Write a number of tokens, such as 300k.", theme::error_text());
            }
            Some(wanted) if !sizes.has(wanted) => {
                let (least, most) = (short(sizes.least), short(sizes.most));
                note(ui, &format!("This model takes between {least} and {most} tokens."), theme::error_text());
            }
            _ => {}
        }
        if let Some(size) = chosen {
            self.choose_size(size);
            self.composer.picks_size = false;
        }
    }

    /// Whether the open thread holds something that its agent can summarize.
    pub fn can_compact(&self) -> bool {
        let Some(thread) = self.open_thread() else { return false };
        let provider = self.config.provider(&thread.model_selection.instance_id);
        let mut commands = provider.and_then(|it| it["slashCommands"].as_array()).into_iter().flatten();
        self.context_used().is_some_and(|used| used > 0) && commands.any(|command| command["name"] == "compact")
    }

    /// Has the agent summarize the conversation so far, after its turn when it is at work.
    pub fn compact(&mut self) -> bool {
        let Some(thread) = self.open.clone().filter(|_| self.can_compact()) else { return false };
        self.send_text_to(&thread, "/compact".into());
        true
    }

    /// The field for an own number. Gives the number when it is taken.
    fn own_size_row(&mut self, ui: &mut Ui, sizes: &Sizes, now: Option<i64>) -> Option<i64> {
        let (row, _) = ui.allocate_exact_size(vec2(MENU, 34.0), Sense::hover());
        sm(theme::text()).at(ui.painter(), row.min + vec2(32.0, 7.0), "Own size");
        if now.is_some() {
            icons::CHECK.at(ui.painter(), row.min + vec2(10.0, 10.0), 14.0, theme::text());
        }
        let button = Rect::from_min_size(pos2(row.right() - 48.0, row.top() + 4.0), vec2(42.0, 26.0));
        let field =
            Rect::from_min_max(pos2(row.left() + 148.0, button.top()), pos2(button.left() - 6.0, button.bottom()));
        theme::fill(ui.painter(), field, 6.0, theme::popup_field());
        let id = field_id(ui, "context size");
        let edit = egui::TextEdit::singleline(&mut self.composer.own_size)
            .id(id)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .char_limit(20)
            .font(sm(theme::text()).format().font_id);
        let edit = ui.put(field.shrink2(vec2(8.0, 3.0)), edit);
        named(ui, &edit, "Own size in tokens");
        theme::focus(ui.painter(), field, 6.0, edit.has_focus());
        if self.composer.own_size.is_empty() {
            let hint = now.map_or_else(|| "300k".to_owned(), short);
            sm(tint(theme::muted(), 0.8)).at(ui.painter(), field.min + vec2(8.0, 3.0), &hint);
        }
        let size = typed(&self.composer.own_size).filter(|size| sizes.has(*size));
        let shown = crate::motion::shows(ui.ctx(), id.with("use"), size.is_some(), crate::motion::COLORS);
        let sense = if size.is_some() { Sense::click() } else { Sense::hover() };
        let response = light(ui, ui.interact(button, id.with("button"), sense));
        named(ui, &response, "Use this size");
        theme::fill(ui.painter(), button, 6.0, crate::motion::blend(theme::popup_control(), theme::primary(), shown));
        let words = sm(tint(theme::text(), 0.5 + shown / 2.0)).lay(ui.painter(), "Use", 40.0);
        ui.painter().galley(button.center() - words.size() / 2.0, words, theme::text());
        let enter = edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        if enter && size.is_none() {
            edit.request_focus();
        }
        size.filter(|_| enter || response.clicked())
    }
}

fn named_size(ui: &Ui, response: &Response, size: i64) {
    named(ui, response, &format!("Context window: {} tokens", spaced(size)));
}

/// A line with a size at its end.
fn size_row(ui: &mut Ui, name: &str, size: i64, chosen: bool) -> Response {
    let line = menu_choice(ui, chosen.then_some(icons::CHECK), name, chosen);
    named(ui, &line, &format!("{name}, {} tokens", spaced(size)));
    let words = sm(theme::row_small(chosen || line.hovered())).lay(ui.painter(), &short(size), 80.0);
    ui.painter().galley(pos2(line.rect.right() - 8.0 - words.size().x, line.rect.top() + 5.0), words, theme::muted());
    line
}

fn note(ui: &mut Ui, text: &str, color: egui::Color32) {
    let words = xs(color).wrap(ui.painter(), text, MENU - 16.0);
    let (rect, _) = ui.allocate_exact_size(vec2(MENU, words.size().y + 12.0), Sense::hover());
    theme::label(ui, rect.min + vec2(8.0, 6.0), words, color);
}

/// A number with commas, as in "36,214".
fn spaced(number: i64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn a_chat_with_something_in_it_can_be_compacted() {
        let (mut app, mut wire) = sized();
        app.show_draft();
        assert!(!app.can_compact() && !app.compact(), "a new chat holds nothing");
        app.go_to_thread("a");
        app.config.providers[0]["slashCommands"] = json!([{ "name": "compact" }]);
        let instance = app.config.providers[0]["instanceId"].as_str().unwrap().to_owned();
        app.shell.threads.get_mut("a").unwrap().model_selection.instance_id = instance;
        app.conversation.usage = None;
        assert!(!app.compact(), "nothing is known to be in it");
        app.conversation.usage = Some((50_000, 200_000));
        assert!(app.compact());
        let (_, sent) = wire.asked("orchestration.dispatchCommand");
        assert!(sent.to_string().contains("/compact"), "{sent}");
    }
    use crate::app::fake::window;
    use eframe::egui::{Event, Modifiers, PointerButton, RawInput, Shape};

    pub const SIZE: egui::Vec2 = vec2(1400.0, 900.0);

    /// A window whose accounts have models with sizes, as the server describes them.
    fn sized() -> (App, crate::app::fake::Wire) {
        let (mut app, wire) = window();
        let sizes = |recommended: i64, offered: Value, most: i64| json!({ "recommended": recommended, "offered": offered, "least": 100_000, "most": most });
        let kinds = json!([{ "id": KIND, "label": "Context Window", "type": "select",
            "options": [{ "id": "200k", "label": "200k", "isDefault": true }, { "id": "1m", "label": "1M" }] }]);
        app.config.providers = vec![
            json!({ "instanceId": "i", "driver": "claudeAgent", "enabled": true, "models": [
                { "slug": "m", "name": "M", "contextSizes": sizes(400_000, json!([1_000_000]), 1_000_000) },
                { "slug": "two", "name": "Two", "capabilities": { "optionDescriptors": kinds },
                  "contextSizes": sizes(200_000, json!([200_000, 1_000_000]), 1_000_000) },
                { "slug": "small", "name": "Small", "contextSizes": sizes(200_000, json!([200_000]), 200_000) },
                { "slug": "own", "name": "Unknown" },
            ] }),
            json!({ "instanceId": "x", "driver": "codex", "enabled": true, "models": [
                { "slug": "c", "name": "C", "contextSizes": sizes(272_000, json!([872_000]), 872_000) },
            ] }),
        ];
        (app, wire)
    }

    fn take(app: &mut App, instance: &str, slug: &str) {
        let options = app.options_for(&app.chosen_model(), instance, slug);
        app.choose(ModelSelection { instance_id: instance.into(), model: slug.into(), options });
    }

    /// Draws the window and gives what was painted.
    pub fn draw(app: &mut App, size: egui::Vec2, events: Vec<Event>) -> Vec<Shape> {
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, size));
        let mut output = ctx.run_ui(RawInput { screen_rect, events, ..RawInput::default() }, |ui| app.window(ui));
        output.textures_delta.clear();
        let mut all: Vec<Shape> = output.shapes.into_iter().map(|clipped| clipped.shape).collect();
        while let Some(place) = all.iter().position(|shape| matches!(shape, Shape::Vec(_))) {
            if let Shape::Vec(inner) = all.swap_remove(place) {
                all.extend(inner);
            }
        }
        all
    }

    pub fn place_of(shapes: &[Shape], words: &str) -> Option<egui::Pos2> {
        shapes.iter().find_map(|shape| match shape {
            Shape::Text(text) if text.galley.text() == words => Some(text.visual_bounding_rect().center()),
            _ => None,
        })
    }

    pub fn click(app: &mut App, pos: egui::Pos2) {
        let press =
            |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for events in [vec![Event::PointerMoved(pos)], vec![press(true)], vec![press(false)], Vec::new()] {
            draw(app, SIZE, events);
        }
    }

    #[test]
    fn numbers_are_read_as_a_person_writes_them() {
        let all = [
            ("300k", 300_000),
            ("0.5M", 500_000),
            ("1,2m", 1_200_000),
            ("300,000", 300_000),
            ("300 000", 300_000),
            ("300.000", 300_000),
            ("250", 250_000),
        ];
        for (text, tokens) in all {
            assert_eq!(typed(text), Some(tokens), "{text}");
        }
        for text in ["", "k", "-5k", "many", "nan", "inf", "0", "1e99m", "3x"] {
            assert_eq!(typed(text), None, "{text}");
        }
        let shown = [(950, "950"), (36_214, "36k"), (272_000, "272k"), (999_600, "1M"), (1_050_000, "1.05M")];
        for (tokens, text) in shown {
            assert_eq!(short(tokens), text);
        }
        assert_eq!((spaced(1_000_000), spaced(272)), ("1,000,000".into(), "272".into()));
    }

    #[test]
    fn the_chosen_size_is_sent_with_the_message_of_its_thread() {
        let (mut app, mut wire) = sized();
        assert_eq!(app.context_size(), Some(400_000));
        app.choose_size(Some(250_000));
        assert_eq!(app.context_size(), Some(250_000));
        app.stored.set_draft("a", "words".into());
        app.send(false);
        let (_, sent) = wire.command();
        assert_eq!(sent["modelSelection"]["options"], json!([{ "id": LIMIT, "value": "250000" }]));
        app.go_to_thread("b");
        assert_eq!(app.context_size(), Some(400_000));
        app.go_to_thread("a");
        app.choose_size(None);
        assert_eq!((app.context_size(), app.chosen_model().options), (Some(400_000), None));
    }

    #[test]
    fn a_new_thread_starts_with_the_usual_size() {
        let (mut app, _wire) = sized();
        let thread = app.shell.threads.get_mut("a").unwrap();
        thread.created_at = Some(5);
        thread.model_selection.options =
            Some(json!([{ "id": "effort", "value": "high" }, { "id": LIMIT, "value": "250000" }]));
        assert_eq!(app.new_model().options, Some(json!([{ "id": "effort", "value": "high" }])));
        // Also when it begins beside the thread with that size.
        app.show_draft();
        assert_eq!(app.context_size(), Some(400_000));
    }

    #[test]
    fn another_model_keeps_only_a_size_that_it_can_do() {
        let (mut app, _wire) = sized();
        app.choose_size(Some(300_000));
        take(&mut app, "i", "two");
        assert_eq!(app.context_size(), Some(300_000));
        // One of its own two sizes is the choice that the web app knows.
        app.choose_size(Some(1_000_000));
        assert_eq!(app.chosen_model().options, Some(json!([{ "id": KIND, "value": "1m" }])));
        app.choose_size(Some(300_000));
        take(&mut app, "i", "small");
        assert_eq!((app.context_size(), app.chosen_model().options), (Some(200_000), None));
        take(&mut app, "i", "m");
        app.choose_size(Some(300_000));
        take(&mut app, "x", "c");
        assert_eq!((app.context_size(), app.chosen_model().options), (Some(272_000), None));
    }

    #[test]
    fn a_model_that_nobody_knows_shows_what_its_agent_said() {
        let (mut app, _wire) = sized();
        take(&mut app, "i", "own");
        assert_eq!((app.context_size(), app.context_percent()), (None, None));
        app.conversation.usage = Some((50_000, 200_000));
        assert_eq!(app.context_percent().unwrap(), "25%");
    }

    #[test]
    fn an_own_size_is_typed_in_the_menu_and_refused_when_the_model_cannot_do_it() {
        let (mut app, _wire) = sized();
        // The key opens the list of models with the sizes over it.
        app.composer.opens = Some("context");
        draw(&mut app, SIZE, Vec::new());
        let shapes = draw(&mut app, SIZE, Vec::new());
        click(&mut app, place_of(&shapes, "300k").expect("the field is in the menu"));
        let press =
            |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        draw(&mut app, SIZE, vec![Event::Text("50k".into())]);
        let shapes = draw(&mut app, SIZE, vec![press(Key::Enter)]);
        assert!(place_of(&shapes, "This model takes between 100k and 1M tokens.").is_some());
        draw(&mut app, SIZE, Vec::new());
        assert_eq!((app.context_size(), app.chosen_model().options), (Some(400_000), None));
        for _ in 0..3 {
            draw(&mut app, SIZE, vec![press(Key::Backspace)]);
        }
        draw(&mut app, SIZE, vec![Event::Text("250k".into())]);
        draw(&mut app, SIZE, vec![press(Key::Enter)]);
        draw(&mut app, SIZE, Vec::new());
        assert_eq!(app.context_size(), Some(250_000));
        // The sizes are gone, and the list of models is still there.
        assert!(!app.composer.picks_size && egui::Popup::is_any_open(&app.ctx));
        // Nothing of it went to the message box.
        assert_eq!(app.stored.draft("a"), "");
        let shapes = draw(&mut app, SIZE, Vec::new());
        click(&mut app, place_of(&shapes, "250k").unwrap());
        let shapes = draw(&mut app, SIZE, Vec::new());
        click(&mut app, place_of(&shapes, "Largest").unwrap());
        assert_eq!(app.context_size(), Some(1_000_000));
    }

    #[test]
    fn the_ring_stays_in_a_narrow_box() {
        let (mut app, _wire) = sized();
        app.conversation.usage = Some((50_000, 200_000));
        for wide in [1400.0, 1000.0, 800.0, 640.0, 520.0] {
            draw(&mut app, vec2(wide, 600.0), Vec::new());
            let shapes = draw(&mut app, vec2(wide, 600.0), Vec::new());
            let ring = shapes.iter().find_map(|shape| match shape {
                Shape::Circle(circle) if circle.radius == 10.0 => Some(circle.center),
                _ => None,
            });
            let ring = ring.unwrap_or_else(|| panic!("no ring at {wide}"));
            assert!(ring.x > 7.0 && ring.x < wide - 7.0, "{wide}: {ring:?}");
        }
    }
}
