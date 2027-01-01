//! The page with the MCP servers, which give every agent more tools, and the window that adds or changes one. The
//! server keeps them (`rust/src/mcp_servers.rs`) and never gives their keys to a window.

use crate::app::{App, Topic};
use crate::bar::icon_button;
use crate::composer::take_shortcut;
use crate::keyboard::field_id;
use crate::reader::Hint;
use crate::signin::{Look, line_field, wide_button};
use crate::theme::{self, icons, sm, xs};
use eframe::egui::{self, Key, Modifiers, Rect, Ui, pos2, vec2};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const ROW: f32 = 66.0;
const WIDE: f32 = 560.0;
const KINDS: [&str; 3] = ["Command", "Address", "JSON"];

/// What asking a server for its tools gave.
#[derive(Clone, Debug, PartialEq)]
enum Check {
    Asking,
    Works(Vec<String>),
    Fails(String),
}

/// A server that is being added or changed.
#[derive(Default)]
struct Form {
    /// Its name until now.
    before: String,
    name: String,
    /// The place in `KINDS`.
    kind: usize,
    command: String,
    url: String,
    json: String,
    /// A name, a value, and whether the value that is stored stays.
    values: Vec<(String, String, bool)>,
    problem: Option<String>,
    saving: bool,
    fresh: bool,
}

#[derive(Default)]
pub struct ToolServers {
    list: Option<Result<Vec<Value>, String>>,
    asked: bool,
    checks: BTreeMap<String, Check>,
    form: Option<Form>,
}

impl ToolServers {
    pub fn is_open(&self) -> bool {
        self.form.is_some()
    }
}

/// The words of a command line. Quotes keep words together, and a backslash is only before a quote more than a letter,
/// because the paths of Windows are full of them.
fn words(line: &str) -> Vec<String> {
    let (mut all, mut word, mut quote): (Vec<String>, Option<String>, _) = (Vec::new(), None, None);
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '\\' if letters.peek() == Some(&'"') => word.get_or_insert_default().extend(letters.next()),
            _ if quote == Some(letter) => quote = None,
            '"' | '\'' if quote.is_none() => {
                quote = Some(letter);
                word.get_or_insert_default();
            }
            _ if letter.is_whitespace() && quote.is_none() => all.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    all.extend(word);
    all
}

fn command_line(server: &Value) -> String {
    let args = server["args"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let quoted = |word: &str| {
        let plain = !word.is_empty() && !word.contains(|letter: char| letter.is_whitespace() || "\"'".contains(letter));
        if plain { word.to_owned() } else { format!("\"{}\"", word.replace('"', "\\\"")) }
    };
    server["command"].as_str().into_iter().chain(args).map(quoted).collect::<Vec<_>>().join(" ")
}

/// The servers in the JSON that their makers give for other programs, as `mcp.save` takes them.
fn servers_in(text: &str) -> Result<Vec<Value>, String> {
    let text = text.trim().trim_end_matches(',');
    // Some pages show only the inside.
    let whole = serde_json::from_str::<Value>(text).or_else(|_| serde_json::from_str(&format!("{{{text}}}")));
    let whole = whole.map_err(|error| format!("This is no JSON: {error}"))?;
    let named = ["mcpServers", "servers", "mcp"].into_iter().find_map(|name| whole[name].as_object());
    let all = named.or(whole.as_object()).ok_or("There is no MCP in it.")?;
    let is_server = |server: &Value| server["command"].is_string() || server["url"].is_string();
    if is_server(&whole) {
        return Err("The name is missing: { \"name\": { … } }".into());
    }
    let server = |(name, server): (&String, &Value)| {
        let name: String = name
            .chars()
            .map(|letter| if letter.is_ascii_alphanumeric() || letter == '_' { letter } else { '-' })
            .collect();
        let values: Map<String, Value> = ["env", "headers"]
            .into_iter()
            .filter_map(|field| server[field].as_object())
            .flatten()
            .map(|(key, value)| (key.clone(), value.as_str().map_or_else(|| value.to_string(), str::to_owned).into()))
            .collect();
        json!({
            "name": name, "command": server["command"], "args": server["args"], "url": server["url"], "values": values,
        })
    };
    let all: Vec<_> = all.iter().filter(|(_, it)| is_server(it)).map(server).collect();
    if all.is_empty() { Err("There is no MCP in it.".into()) } else { Ok(all) }
}

impl Form {
    fn of(server: &Value) -> Self {
        let name = server["name"].as_str().unwrap_or_default().to_owned();
        let url = server["url"].as_str().unwrap_or_default().to_owned();
        let values = server["values"].as_array().into_iter().flatten().filter_map(Value::as_str);
        Form {
            before: name.clone(),
            name,
            kind: usize::from(!url.is_empty()),
            command: command_line(server),
            url,
            values: values.map(|key| (key.to_owned(), String::new(), true)).collect(),
            fresh: true,
            ..Form::default()
        }
    }

    /// What has to be saved.
    fn payloads(&self) -> Result<Vec<Value>, String> {
        if self.kind == 2 {
            return servers_in(&self.json);
        }
        let mut values = Map::new();
        for (key, value, stays) in &self.values {
            if !key.trim().is_empty() {
                let stays = *stays && value.is_empty();
                values.insert(key.trim().to_owned(), if stays { Value::Null } else { value.as_str().into() });
            }
        }
        let mut payload = json!({ "before": self.before, "name": self.name.trim(), "values": values });
        if self.kind == 0 {
            let mut words = words(&self.command).into_iter();
            payload["command"] = words.next().unwrap_or_default().into();
            payload["args"] = words.collect();
        } else {
            payload["url"] = self.url.trim().into();
        }
        Ok(vec![payload])
    }

    fn can_save(&self) -> bool {
        let filled = |text: &str| !text.trim().is_empty();
        !self.saving
            && match self.kind {
                0 => filled(&self.name) && filled(&self.command),
                1 => filled(&self.name) && filled(&self.url),
                _ => filled(&self.json),
            }
    }
}

impl App {
    pub fn load_tool_servers(&mut self) {
        self.tool_servers.asked = true;
        self.ask("mcp.list", json!({}), Topic::ToolServers(None));
    }

    /// `saved` names those that were just saved.
    pub fn hear_tool_servers(&mut self, saved: Option<Vec<String>>, outcome: Result<Value, String>) {
        let list = outcome.map(|mut answer| match answer["servers"].take() {
            Value::Array(list) => list,
            _ => Vec::new(),
        });
        let Some(saved) = saved else {
            // One that could not be turned off stays as it was on the screen.
            if let (Err(problem), Some(Ok(_))) = (&list, &self.tool_servers.list) {
                self.say(problem.clone());
            } else {
                self.tool_servers.list = Some(list);
            }
            return;
        };
        match list {
            Ok(list) => {
                self.tool_servers.list = Some(Ok(list));
                self.tool_servers.form = None;
                for name in saved {
                    self.check_tool_server(&name);
                }
            }
            Err(problem) => {
                if let Some(form) = &mut self.tool_servers.form {
                    (form.problem, form.saving) = (Some(problem), false);
                }
            }
        }
    }

    fn check_tool_server(&mut self, name: &str) {
        self.tool_servers.checks.insert(name.to_owned(), Check::Asking);
        self.ask("mcp.check", json!({ "name": name }), Topic::ToolServerChecked(name.to_owned()));
    }

    pub fn hear_tool_check(&mut self, name: String, outcome: Result<Value, String>) {
        let check = match outcome {
            Ok(answer) => {
                let tools = answer["tools"].as_array().into_iter().flatten();
                Check::Works(tools.filter_map(|tool| tool.as_str().map(str::to_owned)).collect())
            }
            Err(problem) => Check::Fails(problem),
        };
        self.tool_servers.checks.insert(name, check);
    }

    pub fn remove_tool_server(&mut self, name: &str) {
        self.tool_servers.checks.remove(name);
        self.ask("mcp.remove", json!({ "name": name }), Topic::ToolServers(None));
    }

    fn save_tool_server(&mut self) {
        let Some(form) = &mut self.tool_servers.form else { return };
        let payloads = match form.payloads() {
            Ok(payloads) => payloads,
            Err(problem) => return form.problem = Some(problem),
        };
        (form.saving, form.problem) = (true, None);
        let last = payloads.len() - 1;
        let names: Vec<_> = payloads.iter().filter_map(|it| it["name"].as_str().map(str::to_owned)).collect();
        for (place, payload) in payloads.into_iter().enumerate() {
            // Several come from one piece of JSON. The answer to the last one has them all.
            let saved = if place == last { names.clone() } else { Vec::new() };
            let topic = if place == last { Some(saved) } else { None };
            self.ask("mcp.save", payload, Topic::ToolServers(topic));
        }
    }

    /// The page in the settings. Gives where it ends.
    pub fn tool_servers_page(&mut self, ui: &mut Ui, left: f32, width: f32, top: f32) -> f32 {
        if !self.tool_servers.asked {
            self.load_tool_servers();
        }
        let painter = ui.painter().clone();
        let mut opens = None;
        let line = "All agents can use the MCPs you add here.";
        sm(theme::muted()).fit(ui, pos2(left, top + 4.0), line, width - 130.0);
        if wide_button(ui, left + width, top, "Add MCP", "add a server", Look::Main, true).0 {
            opens = Some(Form { fresh: true, ..Form::default() });
        }
        let top = top + 44.0;
        let bottom = match self.tool_servers.list.clone() {
            None => top,
            Some(Err(problem)) => {
                sm(theme::error_text()).fit(ui, pos2(left, top), &problem, width);
                top + 40.0
            }
            Some(Ok(list)) if list.is_empty() && !self.claude_tools.is_empty() => top,
            Some(Ok(list)) if list.is_empty() => {
                let area = Rect::from_min_size(pos2(left, top), vec2(width, 320.0));
                let title = "No MCP yet";
                crate::mascot::state(
                    ui,
                    area,
                    crate::mascot::Scene::Idea,
                    title,
                    "Connect a database, a browser, your notes…",
                );
                area.bottom()
            }
            Some(Ok(list)) => {
                let card = Rect::from_min_size(pos2(left, top), vec2(width, ROW * list.len() as f32));
                theme::fill(&painter, card, 12.0, theme::popup_card());
                for (place, server) in list.iter().enumerate() {
                    let row = Rect::from_min_size(pos2(left, top + ROW * place as f32), vec2(width, ROW));
                    if place > 0 {
                        theme::rule(&painter, row.left() + 16.0, row.right() - 16.0, row.top(), theme::border());
                    }
                    if self.tool_server_row(ui, row, server) {
                        opens = Some(Form::of(server));
                    }
                }
                card.bottom()
            }
        };
        if let Some(form) = opens {
            self.tool_servers.form = Some(form);
        }
        self.claude_tools_part(ui, left, width, bottom + 24.0)
    }

    /// Gives whether it shall be changed.
    fn tool_server_row(&mut self, ui: &mut Ui, row: Rect, server: &Value) -> bool {
        let name = server["name"].as_str().unwrap_or_default();
        let on = server["on"] == true;
        let painter = ui.painter().clone();
        let ink = if on { theme::text() } else { theme::muted() };
        let sign = if server["url"] == "" { icons::TERMINAL } else { icons::GLOBE };
        sign.at(&painter, row.min + vec2(17.0, 14.0), 16.0, theme::muted());
        let room = row.width() - 46.0 - 170.0;
        let title = sm(ink).weight(600.0).fit(ui, row.min + vec2(46.0, 12.0), name, room * 0.5);
        let what =
            server["url"].as_str().filter(|url| !url.is_empty()).map_or_else(|| command_line(server), str::to_owned);
        xs(theme::muted()).mono().fit(ui, row.min + vec2(46.0, 37.0), &what, room);

        let (words, color, hint) = match self.tool_servers.checks.get(name) {
            _ if !on => (String::new(), theme::muted(), String::new()),
            None => (String::new(), theme::muted(), String::new()),
            Some(Check::Asking) => ("Looking…".into(), theme::muted(), String::new()),
            Some(Check::Works(tools)) => {
                let count = tools.len();
                (format!("{count} tool{}", if count == 1 { "" } else { "s" }), theme::muted(), tools.join("\n"))
            }
            Some(Check::Fails(problem)) => (problem.clone(), theme::error_text(), problem.clone()),
        };
        if !words.is_empty() {
            let at = pos2(title.rect.right() + 12.0, row.top() + 14.0);
            let state = xs(color).fit(ui, at, &words, (row.right() - 176.0 - at.x).max(40.0));
            if !hint.is_empty() {
                state.hint(hint);
            }
        }

        let middle = row.center().y;
        let control = |x: f32| Rect::from_center_size(pos2(row.right() - x, middle), vec2(28.0, 28.0));
        let named = |what: &str| format!("{what} {name}");
        if crate::pages::switch(ui, pos2(row.right() - 46.0, middle - 9.0), &named("Use"), on).clicked() {
            self.ask("mcp.turn", json!({ "name": name, "on": !on }), Topic::ToolServers(None));
        }
        let bin = icon_button(ui, control(70.0), &named("Remove"), icons::TRASH_2, 15.0, theme::muted());
        if bin.clicked() {
            self.question = Some(crate::actions::Question::RemoveToolServer(name.to_owned()));
        }
        let again = icon_button(ui, control(130.0), &named("Try"), icons::REFRESH_CW, 15.0, theme::muted());
        if again.clicked() && on {
            self.check_tool_server(name);
        }
        icon_button(ui, control(100.0), &named("Change"), icons::PENCIL, 15.0, theme::muted()).clicked()
    }

    pub fn tool_server_window(&mut self, ui: &mut Ui) {
        if self.sheet.is_none() {
            self.tool_servers.form = None;
        }
        // It is put back at the end, unless it is closed.
        let Some(mut form) = self.tool_servers.form.take() else { return };
        let busy = egui::Popup::is_any_open(ui.ctx()) || self.question.is_some();
        let mut close = !busy && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        let mut saves = false;
        crate::pages::to_front(ui.ctx(), "tool server");
        let modal = egui::Modal::new(egui::Id::unique("tool server")).frame(theme::frame(16));
        let shown = modal.backdrop_color(crate::palette::scrim()).show(ui.ctx(), |ui| {
            let wide = WIDE.min(ui.ctx().content_rect().width() - 40.0);
            let body = if form.kind == 2 { 212.0 } else { 154.0 + 36.0 * form.values.len() as f32 };
            crate::room::dialog(ui, vec2(wide, 132.0 + body + 84.0), |ui, rect| {
                let (left, right) = (rect.left() + 24.0, rect.right() - 24.0);
                let title = if form.before.is_empty() { "Add MCP" } else { "Change MCP" };
                sm(theme::text()).size(20.0, 26.0).weight(600.0).label(ui, pos2(left, rect.top() + 22.0), title);
                let cross = Rect::from_min_size(pos2(rect.right() - 40.0, rect.top() + 10.0), vec2(28.0, 28.0));
                close |= icon_button(ui, cross, "Close", icons::X, 16.0, theme::muted()).clicked();
                let mut y = rect.top() + 68.0;
                let kinds = if form.before.is_empty() { &KINDS[..] } else { &KINDS[..2] };
                let end = left + crate::pages::segments_width(ui, kinds);
                if let Some(kind) = crate::pages::segments(ui, end, y, kinds, form.kind, &[]) {
                    (form.kind, form.problem, form.fresh) = (kind, None, true);
                }
                y += 46.0;
                let line = |ui: &mut Ui, y: f32, label: &str, text: &mut String, usual: &str| {
                    xs(theme::muted()).weight(500.0).label(ui, pos2(left, y), label);
                    let place = Rect::from_min_size(pos2(left, y + 20.0), vec2(right - left, 30.0));
                    line_field(ui, place, field_id(ui, label), text, usual, false)
                };
                let first = if form.kind == 2 {
                    xs(theme::muted()).weight(500.0).label(ui, pos2(left, y), "From its page");
                    let place = Rect::from_min_size(pos2(left, y + 20.0), vec2(right - left, 180.0));
                    theme::fill(ui.painter(), place, 8.0, theme::popup_field());
                    let inner = place.shrink2(vec2(10.0, 8.0));
                    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                    let edit = egui::ScrollArea::vertical().id_salt("json").auto_shrink(false);
                    let edit = edit.show(&mut inside, |ui| ui.add_sized(inner.size(), egui_edit(&mut form.json, ui)));
                    theme::focus(ui.painter(), place, 8.0, edit.inner.has_focus());
                    y += 212.0;
                    edit.inner
                } else {
                    let name = line(ui, y, "Name", &mut form.name, "database");
                    y += 60.0;
                    if form.kind == 0 {
                        line(ui, y, "Command", &mut form.command, "npx -y @modelcontextprotocol/server-memory");
                    } else {
                        line(ui, y, "Address", &mut form.url, "https://example.com/mcp");
                    }
                    y += 62.0;
                    y = values(ui, pos2(left, y), right - left, &mut form);
                    name
                };
                if std::mem::take(&mut form.fresh) {
                    first.request_focus();
                }
                if let Some(problem) = &form.problem {
                    xs(theme::error_text()).fit(ui, pos2(left, y), problem, right - left);
                }
                let foot = rect.bottom() - 48.0;
                let words = if form.saving { "Saving…" } else { "Save" };
                let (clicked, end) =
                    wide_button(ui, right, foot, words, "save the server", Look::Main, form.can_save());
                let enter =
                    form.kind != 2 && !busy && ui.input_mut(|it| take_shortcut(it, Modifiers::NONE, Key::Enter));
                saves = clicked || (enter && form.can_save());
                close |= wide_button(ui, end - 8.0, foot, "Cancel", "cancel the server", Look::Quiet, true).0;
            });
        });
        close |= shown.backdrop_response.clicked() && !busy && form.command.is_empty() && form.json.is_empty();
        if !close {
            self.tool_servers.form = Some(form);
            if saves {
                self.save_tool_server();
            }
        }
    }
}

fn egui_edit<'a>(text: &'a mut String, ui: &Ui) -> egui::TextEdit<'a> {
    let look = sm(theme::text()).size(13.0, 20.0).mono();
    egui::TextEdit::multiline(text)
        .id(field_id(ui, "server json"))
        .font(look.format().font_id)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .hint_text("{ \"mcpServers\": { … } }")
}

/// The keys of a server. One that is stored is not shown, and stays unless something is written.
fn values(ui: &mut Ui, at: egui::Pos2, width: f32, form: &mut Form) -> f32 {
    let mut y = at.y;
    let (what, usual) = if form.kind == 0 { ("Add variable", "API_KEY") } else { ("Add header", "Authorization") };
    let mut gone = None;
    for (place, (key, value, stays)) in form.values.iter_mut().enumerate() {
        let wide = width - 34.0;
        let one = Rect::from_min_size(pos2(at.x, y), vec2(wide * 0.42, 28.0));
        let two = Rect::from_min_max(pos2(one.right() + 8.0, y), pos2(at.x + wide, y + 28.0));
        let id = field_id(ui, "server value").with(place);
        if *stays {
            sm(theme::text()).size(13.0, 20.0).mono().fit(ui, one.min + vec2(2.0, 4.0), key, one.width());
        } else {
            line_field(ui, one, id.with("name"), key, usual, false);
        }
        line_field(ui, two, id.with("value"), value, if *stays { "Stored" } else { "Value" }, true);
        let cross = Rect::from_min_size(pos2(at.x + width - 26.0, y + 1.0), vec2(26.0, 26.0));
        if icon_button(ui, cross, &format!("Remove value {place}"), icons::X, 14.0, theme::muted()).clicked() {
            gone = Some(place);
        }
        y += 36.0;
    }
    if let Some(place) = gone {
        form.values.remove(place);
    }
    let words = sm(theme::text()).weight(500.0).lay(ui.painter(), what, 200.0).size().x + 22.0;
    if wide_button(ui, at.x + words, y, what, "add a value", Look::Outline, true).0 {
        form.values.push(Default::default());
    }
    y + 32.0
}

#[cfg(test)]
impl App {
    /// For the pictures: some servers, and the window when `adds` is true.
    pub fn show_tool_servers(&mut self, adds: bool) {
        let one = |name: &str, on: bool, command: &str, args: &[&str], url: &str, values: &[&str]| json!({ "name": name, "on": on, "command": command, "args": args, "url": url, "values": values });
        let list = vec![
            one("database", true, "npx", &["-y", "@example/postgres-mcp"], "", &["DATABASE_URL"]),
            one("notes", true, "", &[], "https://notes.example.com/mcp", &["Authorization"]),
            one("playwright", false, "npx", &["-y", "@example/browser"], "", &[]),
        ];
        let checks = [
            ("database", Check::Works(vec!["query".into(), "tables".into()])),
            ("notes", Check::Fails("It wants a sign-in. Put its key in a header.".into())),
        ];
        self.tool_servers.checks = checks.map(|(name, check)| (name.to_owned(), check)).into();
        self.tool_servers.form = adds.then(|| Form { fresh: false, ..Form::of(&list[0]) });
        (self.tool_servers.list, self.tool_servers.asked) = (Some(Ok(list)), true);
        self.open_part(crate::pages::Part::Tools);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;

    #[test]
    fn a_command_line_comes_apart_and_together() {
        let line = r#"npx -y "a tool" --root C:\Users\me 'it is' "" "say \"hi\"""#;
        let parts = words(line);
        assert_eq!(parts, ["npx", "-y", "a tool", "--root", r"C:\Users\me", "it is", "", "say \"hi\""]);
        let server = json!({ "command": parts[0], "args": parts[1..] });
        assert_eq!(words(&command_line(&server)), parts);
    }

    #[test]
    fn the_json_of_other_programs_is_understood() {
        let whole = r#"{ "mcpServers": {
            "my files": { "command": "npx", "args": ["-y", "files"], "env": { "PORT": 5, "KEY": "a" } },
            "web": { "type": "http", "url": "https://b/mcp", "headers": { "Authorization": "c" } } } }"#;
        let all = servers_in(whole).unwrap();
        assert_eq!((all.len(), &all[0]["name"], &all[0]["values"]["PORT"]), (2, &json!("my-files"), &json!("5")));
        assert_eq!((&all[1]["url"], &all[1]["values"]["Authorization"]), (&json!("https://b/mcp"), &json!("c")));
        // Only the inside, with the comma of the list that it came from.
        assert_eq!(servers_in(r#""web": { "url": "https://b/mcp" },"#).unwrap()[0]["name"], "web");
        for text in ["", "npx files", "{}", r#"{ "command": "npx" }"#, r#"{ "a": { "b": 1 } }"#] {
            assert!(servers_in(text).is_err(), "{text}");
        }
    }

    #[test]
    fn one_is_added_tried_and_changed() {
        let (mut app, mut wire) = fake::window();
        app.load_tool_servers();
        app.finish(wire.asked("mcp.list").0, Ok(json!({ "servers": [] })));
        let form = Form { name: "files".into(), command: "npx files".into(), ..Form::default() };
        assert!(form.can_save() && !Form::default().can_save());
        app.tool_servers.form = Some(form);
        app.save_tool_server();
        let (id, payload) = wire.asked("mcp.save");
        assert_eq!((&payload["command"], &payload["args"]), (&json!("npx"), &json!(["files"])));
        app.finish(id, Err("No.".into()));
        assert_eq!(app.tool_servers.form.as_ref().unwrap().problem.as_deref(), Some("No."));

        app.save_tool_server();
        let server =
            json!({ "name": "files", "on": true, "command": "npx", "args": ["files"], "url": "", "values": ["KEY"] });
        app.finish(wire.asked("mcp.save").0, Ok(json!({ "servers": [server] })));
        assert!(!app.tool_servers.is_open());
        assert_eq!(app.tool_servers.checks["files"], Check::Asking);
        app.finish(wire.asked("mcp.check").0, Ok(json!({ "tools": ["read"] })));
        assert_eq!(app.tool_servers.checks["files"], Check::Works(vec!["read".into()]));

        // What is stored stays, unless something is written.
        let mut form = Form::of(&app.tool_servers.list.as_ref().unwrap().as_ref().unwrap()[0]);
        assert_eq!(form.payloads().unwrap()[0]["values"], json!({ "KEY": null }));
        form.values[0].1 = "new".into();
        assert_eq!(form.payloads().unwrap()[0]["values"], json!({ "KEY": "new" }));
    }
}
