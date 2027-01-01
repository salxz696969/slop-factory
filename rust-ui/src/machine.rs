//! The machine at the end of the settings: its version, who is signed in, and links to let others in.

use crate::app::{App, Topic};
use crate::bar::icon_button;
use crate::clock;
use crate::composer::{button, take_shortcut};
use crate::keyboard::field_id;
use crate::log::Answer;
use crate::pages::Sheet;
use crate::palette::sheet_frame;
use crate::theme::{self, icons, rgb, sm, tint, xs};
use eframe::egui::{self, Color32, Key, Modifiers, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;

/// What a client may do: the name for the server, the words for a person, and whether a new link has it.
const RIGHTS: [(&str, &str, &str); 17] = [
    ("orchestration:read", "View environment", "Read threads, status, checkpoints, and configuration."),
    ("orchestration:operate", "Operate tasks", "Start, update, and stop tasks."),
    ("settings:write", "Change environment settings", "Edit environment preferences and keybindings."),
    ("providers:manage", "Manage providers", "Configure, install, sign in to, and update providers and usage sources."),
    ("environment:maintain", "Maintain environment", "Update the server and control environment processes."),
    ("preview:operate", "Control previews", "Open browser previews and host browser automation."),
    ("diagnostics:read", "View diagnostics and usage", "Read process diagnostics, resource history, and usage totals."),
    ("terminal:read", "View terminals", "Read existing terminal output and status."),
    ("terminal:operate", "Use terminals", "Create terminals and send input to running shells."),
    (
        "source-control:write",
        "Change source control",
        "Commit, push, manage branches and repositories, and change pull requests.",
    ),
    ("filesystem:read", "Read files", "Browse host files, search workspaces, and inspect local changes."),
    ("filesystem:write", "Write files", "Edit workspace files and save plans to disk."),
    ("access:read", "View access", "Inspect pairing links and authorized clients."),
    ("access:write", "Manage access", "Issue and revoke credentials for other clients."),
    ("relay:read", "View relay", "Inspect managed relay connectivity."),
    ("relay:write", "Manage relay", "Update relay preferences or unlink the relay."),
    (
        "relay:configure",
        "Configure relay (admin)",
        "Set up or replace the relay, including its trusted pairing credential issuer.",
    ),
];
const READ_ONLY: [&str; 4] = ["orchestration:read", "diagnostics:read", "terminal:read", "filesystem:read"];

/// All but the last right, as the web app gives them to a new client.
fn standard() -> Vec<&'static str> {
    RIGHTS.iter().map(|(name, ..)| *name).filter(|name| *name != "relay:configure").collect()
}

/// A link that is being made.
pub struct NewLink {
    label: String,
    rights: Vec<&'static str>,
    sent: bool,
    fresh: bool,
}

#[derive(Default)]
pub struct Machine {
    clients: Vec<Value>,
    links: Vec<Value>,
    known: bool,
    /// The list was asked for and did not come, so it is not asked for again until the page opens again.
    refused: bool,
    closed: bool,
    pub link: Option<NewLink>,
    pub phone: Option<crate::phone_link::PhoneLink>,
    /// The codes of the links that were made here. The server never says them again.
    codes: HashMap<String, String>,
    copied: Option<String>,
}

impl Machine {
    /// The window for a new link is open.
    pub fn makes_link(&self) -> bool {
        self.link.is_some() || self.phone.is_some()
    }

    /// A new connection may tell what the old one did not.
    pub fn start_over(&mut self) {
        self.refused = false;
    }

    pub fn hear(&mut self, event: &Value) {
        let payload = &event["payload"];
        let list = |name: &str| payload[name].as_array().cloned().unwrap_or_default();
        let put = |all: &mut Vec<Value>, key: &str| {
            all.retain(|one| one[key] != payload[key]);
            all.insert(0, payload.clone());
        };
        match event["type"].as_str() {
            Some("snapshot") => {
                (self.clients, self.links) = (list("clientSessions"), list("pairingLinks"));
                self.known = true;
            }
            Some("clientUpserted") => put(&mut self.clients, "sessionId"),
            Some("clientRemoved") => self.clients.retain(|one| one["sessionId"] != payload["sessionId"]),
            Some("pairingLinkUpserted") => put(&mut self.links, "id"),
            Some("pairingLinkRemoved") => self.links.retain(|one| one["id"] != payload["id"]),
            _ => {}
        }
        // This window stands first, then whoever is here now.
        self.clients.sort_by_key(|one| (one["current"] != true, one["connected"] != true));
    }
}

fn count_of(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

/// How much a client or a link may do. Older servers have only the short list.
fn rights_of(one: &Value) -> usize {
    one["permissions"].as_array().or_else(|| one["scopes"].as_array()).map_or(0, Vec::len)
}

/// The name of a client, and what is known of its device.
fn about_client(client: &Value) -> (String, String) {
    let part = |name: &str| client["client"][name].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
    let kind = match client["client"]["deviceType"].as_str() {
        Some("desktop") => Some("Desktop"),
        Some("mobile") => Some("Mobile"),
        Some("tablet") => Some("Tablet"),
        Some("bot") => Some("Bot"),
        _ => None,
    };
    let device = [part("os"), part("browser")].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let subject = client["subject"].as_str().unwrap_or_default().to_owned();
    let name = part("label").unwrap_or(if device.is_empty() { subject } else { device });
    let rights = rights_of(client);
    let parts = [kind.map(str::to_owned), part("os"), part("browser"), part("ipAddress")];
    let mut parts: Vec<String> = parts.into_iter().flatten().collect();
    parts.push(count_of(rights, "scope"));
    (name, parts.join(" · "))
}

/// A small button, as `xs` in the web app. Gives where it begins.
fn small(ui: &Ui, right: f32, middle: f32, words: &str, name: &str, look: (Color32, Color32)) -> (Response, f32) {
    let painter = ui.painter();
    let (color, fill) = look;
    let words = xs(color).weight(500.0).lay(painter, words, 200.0);
    let size = vec2(words.size().x + 14.0, 24.0);
    let rect = Rect::from_min_size(pos2(right - size.x, middle - 12.0), size);
    let response = ui.interact(rect, ui.scope_id().with(("small", name)), Sense::click());
    let since = crate::motion::mark(ui);
    crate::key::key(ui, &response, rect, 7.0, fill);
    painter.galley(rect.min + vec2(7.0, 4.0), words, color);
    crate::motion::press(ui, &response, since);
    (response.on_hover_cursor(egui::CursorIcon::PointingHand), rect.left())
}

fn quiet() -> Color32 {
    theme::popup_control()
}

impl App {
    /// Follows who is signed in while the settings are open.
    pub fn follow_access(&mut self) {
        let follows = self.topics.values().any(|asked| matches!(asked.topic, Topic::Clients));
        if self.sheet != Some(Sheet::Settings) {
            if follows {
                self.stop_topics(|topic| matches!(topic, Topic::Clients));
            }
            self.machine.refused = false;
            return;
        }
        if !follows && !self.machine.refused && self.connected {
            // An answer that ends the list comes back as `access_ended`.
            self.ask("subscribeAuthAccess", json!({}), Topic::Clients);
        }
    }

    pub fn access_ended(&mut self) {
        (self.machine.refused, self.machine.known) = (true, false);
    }

    fn post_access(&self, path: &'static str, body: Value, answer: fn(Result<Value, String>) -> Option<Answer>) {
        let _ = self.post_to(path, body, answer);
    }

    /// A line of a card with a title, words below it, and room for something at its right.
    fn line(&self, ui: &Ui, card: Rect, top: f32, title: &str, about: &str) -> f32 {
        let painter = ui.painter();
        sm(theme::text()).weight(500.0).label(ui, pos2(card.left() + 17.0, top + 12.0), title);
        let words = xs(theme::muted()).size(12.0, 18.0).wrap(painter, about, card.width() - 190.0);
        let height = 48.0 + words.size().y;
        theme::label(ui, pos2(card.left() + 17.0, top + 35.0), words, theme::muted());
        top + height
    }

    /// The machine and its clients. Gives where they end.
    pub fn machine_page(&mut self, ui: &mut Ui, left: f32, width: f32, top: f32) -> f32 {
        let painter = ui.painter().clone();
        icons::SERVER.at(&painter, pos2(left + 16.0, top + 4.0), 16.0, theme::text());
        let machine = if self.config.machine.is_empty() { "This machine" } else { &self.config.machine };
        sm(theme::text()).size(16.0, 24.0).weight(600.0).label(ui, pos2(left + 40.0, top), machine);
        let card = Rect::from_min_size(pos2(left, top + 36.0), vec2(width, 0.0));
        let frame = painter.add(egui::Shape::Noop);
        let set = |place: egui::layers::ShapeIdx, card: Rect| {
            painter.set(place, egui::epaint::RectShape::filled(card, 12.0, theme::popup_card()));
        };
        let version = [self.config.version.clone(), format!("{}/", self.address)];
        let version = version.into_iter().filter(|part| part.len() > 1).collect::<Vec<_>>().join(" · ");
        let y = self.line(ui, card, card.top(), "Version", &version);
        theme::rule(&painter, card.left(), card.right(), y, theme::border());
        let words = if self.is_own_machine() {
            "Connect a phone on your Tailscale network."
        } else {
            "Other machines can connect to this server, too."
        };
        let bottom = self.line(ui, card, y, "Network access", words);
        if self.is_own_machine()
            && small(
                ui,
                card.right() - 16.0,
                y + 22.0,
                "Connect iPhone",
                "connect iphone",
                (theme::on_primary(), theme::primary()),
            )
            .0
            .clicked()
        {
            self.connect_iphone();
        }
        let y = bottom;
        set(frame, card.with_max_y(y));

        let card = Rect::from_min_size(pos2(left, y + 32.0), vec2(width, 0.0));
        let frame = painter.add(egui::Shape::Noop);
        let bottom = self.clients(ui, card);
        set(frame, card.with_max_y(bottom));
        bottom
    }

    /// Whether the server listens only on the computer that this window is on.
    pub fn is_own_machine(&self) -> bool {
        ["http://127.0.0.1", "http://localhost", "http://[::1]"].iter().any(|start| self.address.starts_with(start))
    }

    fn clients(&mut self, ui: &mut Ui, card: Rect) -> f32 {
        let painter = ui.painter().clone();
        let right = card.right() - 16.0;
        let middle = card.top() + 22.0;
        let now = self.now;
        self.machine.links.retain(|link| link["expiresAt"].as_str().and_then(clock::parse).is_none_or(|at| at > now));
        let danger = (theme::error_text(), quiet());
        let (create, end) =
            small(ui, right, middle, "+ Create link", "create", (theme::on_primary(), theme::primary()));
        if create.clicked() {
            let rights = standard();
            self.machine.link = Some(NewLink { label: String::new(), rights, sent: false, fresh: true });
        }
        let others = self.machine.clients.iter().any(|client| client["current"] != true);
        if others && small(ui, end - 8.0, middle, "Revoke others", "revoke others", danger).0.clicked() {
            self.post_access("/api/auth/clients/revoke-others", json!({}), |outcome| Some(Answer::Revoked(outcome)));
        }
        let head = Rect::from_min_size(card.min, vec2(card.width() - 240.0, 44.0));
        let toggle = ui.interact(head, ui.scope_id().with("authorized clients"), Sense::click());
        let open = f32::from(u8::from(!self.machine.closed));
        let open = crate::motion::toward(ui.ctx(), toggle.id.with("arrow"), open, crate::motion::COLORS);
        crate::motion::chevron(&painter, pos2(card.left() + 24.0, middle), 14.0, theme::muted(), open);
        let title = pos2(card.left() + 41.0, middle - 10.0);
        let heading = sm(theme::text()).weight(500.0).label(ui, title, "Authorized clients");
        let mut count = vec![count_of(self.machine.clients.len(), "client")];
        if !self.machine.links.is_empty() {
            count.push(count_of(self.machine.links.len(), "pairing link"));
        }
        let count = if self.machine.known { count.join(" · ") } else { String::new() };
        let count = xs(theme::muted()).label(ui, title + vec2(heading.rect.width() + 8.0, 2.0), &count);
        let toggle = toggle | heading | count;
        if toggle.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.machine.closed = !self.machine.closed;
        }
        let mut y = card.top() + 44.0;
        if self.machine.closed {
            return y;
        }
        theme::rule(&painter, card.left(), card.right(), y, theme::border());
        if !self.machine.known {
            let at = pos2(card.left() + 17.0, y + 14.0);
            match self.machine.refused {
                true => drop(xs(theme::muted()).label(ui, at, "The clients could not be read.")),
                false => crate::light::loading_at(ui, at, xs(theme::muted()), "Loading…"),
            }
            return y + 44.0;
        }
        let row = |y: f32, dot: Color32, name: &str, about: &str| {
            painter.circle_filled(pos2(card.left() + 21.0, y + 22.0), 4.0, dot);
            let wide =
                sm(theme::text()).weight(500.0).fit(ui, pos2(card.left() + 34.0, y + 12.0), name, 420.0).rect.width();
            xs(theme::muted()).fit(ui, pos2(card.left() + 17.0, y + 36.0), about, card.width() - 220.0);
            card.left() + 34.0 + wide
        };
        for link in self.machine.links.clone() {
            let id = link["id"].as_str().unwrap_or_default().to_owned();
            let left = link["expiresAt"].as_str().and_then(clock::parse).map_or(0, |at| (at - self.now) / 1000);
            let rights = count_of(rights_of(&link), "scope");
            let about = format!("Expires in {}m {}s · {rights}", left / 60, left % 60);
            row(y, theme::muted(), link["label"].as_str().unwrap_or("Pairing link"), &about);
            let code = self.machine.codes.get(&id).cloned();
            let words = match code {
                Some(_) => "Copy the token and pair from another client using this backend's reachable host.",
                None => "Create a new link to share from this client.",
            };
            xs(theme::muted()).size(11.0, 16.0).label(ui, pos2(card.left() + 17.0, y + 56.0), words);
            let (revoke, end) = small(ui, right, y + 42.0, "Revoke", &format!("revoke {id}"), danger);
            if revoke.clicked() {
                let body = json!({ "id": id });
                self.post_access("/api/auth/pairing-links/revoke", body, |outcome| Some(Answer::Revoked(outcome)));
            }
            if let Some(code) = code {
                let copied = self.machine.copied.as_ref() == Some(&id);
                let words = if copied { "Copied" } else { "Copy code" };
                if small(ui, end - 8.0, y + 42.0, words, &format!("copy {id}"), (theme::text(), quiet())).0.clicked() {
                    ui.copy_text(code);
                    self.machine.copied = Some(id);
                }
            }
            // The time runs.
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
            y += 84.0;
        }
        for client in self.machine.clients.clone() {
            let (name, about) = about_client(&client);
            let dot = if client["connected"] == true { theme::info_text() } else { tint(theme::muted(), 0.3) };
            let end = row(y, dot, &name, &about);
            if client["current"] == true {
                let words = xs(theme::muted()).size(10.0, 14.0).lay(&painter, "This device", 90.0);
                let mark = Rect::from_min_size(pos2(end + 6.0, y + 13.0), words.size() + vec2(8.0, 4.0));
                theme::fill(&painter, mark, 6.0, theme::popup_control());
                theme::label(ui, mark.min + vec2(4.0, 2.0), words, theme::muted());
            } else {
                let id = client["sessionId"].as_str().unwrap_or_default().to_owned();
                if small(ui, right, y + 32.0, "Revoke", &format!("revoke {id}"), danger).0.clicked() {
                    let body = json!({ "sessionId": id });
                    self.post_access("/api/auth/clients/revoke", body, |outcome| Some(Answer::Revoked(outcome)));
                }
            }
            y += 64.0;
        }
        y
    }

    pub fn hear_link(&mut self, outcome: Result<Value, String>) {
        let made = outcome.and_then(|answer| {
            let part = |name: &str| answer[name].as_str().map(str::to_owned);
            part("id").zip(part("credential")).ok_or_else(|| "The server refused it.".to_owned())
        });
        match made {
            Ok((id, code)) => {
                self.machine.codes.insert(id, code);
                self.machine.link = None;
            }
            Err(problem) => {
                if let Some(link) = &mut self.machine.link {
                    link.sent = false;
                }
                self.say(format!("The pairing link was not made. {problem}"));
            }
        }
    }

    /// The window that asks what a new client may do.
    pub fn link_window(&mut self, ui: &mut Ui) {
        if self.sheet != Some(Sheet::Settings) {
            self.machine.link = None;
        }
        let Some(link) = &mut self.machine.link else { return };
        let mut close = ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        let mut create = ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Enter));
        let height = (ui.ctx().content_rect().height() - 40.0).clamp(400.0, 864.0);
        crate::pages::to_front(ui.ctx(), "pairing link");
        let modal = egui::Modal::new(egui::Id::unique("pairing link")).frame(sheet_frame(16));
        let shown = modal.backdrop_color(crate::palette::scrim()).show(ui.ctx(), |ui| {
            let wide = crate::room::width(ui.ctx(), 446.0);
            crate::room::dialog(ui, vec2(wide, height), |ui, rect| {
            let painter = ui.painter().clone();
            let left = rect.left() + 24.0;
            let wide = rect.width() - 48.0;
            sm(theme::text()).size(20.0, 26.0).weight(600.0).label(ui, pos2(left, rect.top() + 24.0), "Create pairing link");
            let about =
                "Generate a one-time link that another device can use to pair with this backend as an authorized client.";
            let about = sm(theme::muted()).wrap(&painter, about, wide);
            theme::label(ui, pos2(left, rect.top() + 60.0), about, theme::muted());
            let cross = Rect::from_min_size(pos2(rect.right() - 40.0, rect.top() + 10.0), vec2(28.0, 28.0));
            close |= icon_button(ui, cross, "Close", icons::X, 16.0, theme::muted()).clicked();
            xs(theme::text()).weight(500.0).label(ui, pos2(left, rect.top() + 116.0), "Client label (optional)");
            let field = Rect::from_min_size(pos2(left, rect.top() + 138.0), vec2(wide, 32.0));
            theme::fill(&painter, field, 8.0, theme::popup_field());
            let edit = egui::TextEdit::singleline(&mut link.label).id(field_id(ui, "client label"));
            let edit = edit.frame(egui::Frame::NONE).margin(egui::Margin::ZERO).font(sm(theme::text()).format().font_id);
            let edit = ui.put(field.shrink2(vec2(12.0, 6.0)), edit);
            if link.label.is_empty() {
                sm(theme::muted()).at(&painter, field.min + vec2(12.0, 6.0), "e.g. Living room iPad");
            }
            theme::focus(&painter, field, 8.0, edit.has_focus());
            if std::mem::take(&mut link.fresh) {
                edit.request_focus();
            }
            let top = rect.top() + 184.0;
            xs(theme::text()).weight(500.0).label(ui, pos2(left, top), "Permissions");
            xs(theme::muted()).label(ui, pos2(left, top + 16.0), "Limit what the paired client can do.");
            let (all, end) = small(ui, left + wide, top + 16.0, "Standard", "standard", (theme::text(), quiet()));
            if all.clicked() {
                link.rights = standard();
            }
            if small(ui, end - 6.0, top + 16.0, "Read only", "read only", (theme::text(), quiet())).0.clicked() {
                link.rights = READ_ONLY.to_vec();
            }
            let list = Rect::from_min_max(pos2(left, top + 44.0), pos2(left + wide, rect.bottom() - 64.0));
            theme::fill(&painter, list, 8.0, theme::popup_card());
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list.shrink(1.0)));
            egui::ScrollArea::vertical().id_salt("rights").auto_shrink(false).show(&mut inside, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (name, title, about) in RIGHTS {
                    let about = xs(theme::muted()).wrap(ui.painter(), about, wide - 60.0);
                    let warns = name == "terminal:operate" && link.rights.contains(&name);
                    let warning = "Terminal commands can read or change files within the server account's permissions.";
                    let warning = warns.then(|| xs(theme::warning()).wrap(ui.painter(), warning, wide - 60.0));
                    let more = warning.as_ref().map_or(0.0, |words| words.size().y);
                    let size = vec2(wide - 10.0, 38.0 + about.size().y + more);
                    let (row, response) = ui.allocate_exact_size(size, Sense::click());
                    let on = link.rights.contains(&name);
                    let mark = Rect::from_min_size(row.min + vec2(12.0, 12.0), vec2(16.0, 16.0));
                    theme::fill(ui.painter(), mark, 4.0, if on { theme::primary() } else { theme::cross() });
                    if on {
                        icons::CHECK.draw(ui.painter(), mark.center(), 12.0, theme::text());
                    }
                    let title = xs(theme::text()).weight(500.0).label(ui, row.min + vec2(40.0, 11.0), title);
                    let below = row.min + vec2(40.0, 27.0);
                    let next = below + vec2(0.0, about.size().y);
                    let mut response = response | title | theme::label(ui, below, about, theme::muted());
                    if let Some(warning) = warning {
                        response |= theme::label(ui, next, warning, theme::warning());
                    }
                    theme::rule(ui.painter(), row.left(), row.right(), row.bottom() - 1.0, theme::border());
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        toggle_right(&mut link.rights, name);
                    }
                }
            });
            let line = rect.bottom() - 48.0;
            let yes = Rect::from_min_size(pos2(rect.right() - 24.0 - 96.0, line), vec2(96.0, 32.0));
            let no = Rect::from_min_size(pos2(yes.left() - 78.0, line), vec2(70.0, 32.0));
            create |= button(ui, yes, "Create link", "Create the link", true).clicked();
            close |= button(ui, no, "Cancel", "Cancel the link", false).clicked();
            });
        });
        close |= shown.backdrop_response.clicked();
        if create && !link.sent && !link.rights.is_empty() {
            link.sent = true;
            let mut body = json!({ "scopes": link.rights });
            if !link.label.trim().is_empty() {
                body["label"] = link.label.trim().into();
            }
            self.post_access("/api/auth/pairing-token", body, |outcome| Some(Answer::Link(outcome)));
        } else if close {
            self.machine.link = None;
        }
    }
}

/// Whoever uses terminals can see them too.
fn toggle_right(rights: &mut Vec<&'static str>, name: &'static str) {
    if rights.contains(&name) {
        rights.retain(|one| *one != name && (name != "terminal:read" || *one != "terminal:operate"));
        return;
    }
    rights.push(name);
    if name == "terminal:operate" && !rights.contains(&"terminal:read") {
        rights.push("terminal:read");
    }
}

/// The color of an account: a field of its shades, a line of all colors, and the number of the color.
/// Gives the color when it was chosen.
pub fn color_field(ui: &mut Ui, id: egui::Id, now: Color32) -> Option<Color32> {
    use egui::ecolor::HsvaGamma as Hsva;
    let known: Option<Hsva> = ui.data(|data| data.get_temp(id));
    let mut color = known.unwrap_or_else(|| Hsva::from(now));
    let before = color;
    let (plane, response) = ui.allocate_exact_size(vec2(224.0, 144.0), Sense::click_and_drag());
    if let Some(at) = response.interact_pointer_pos() {
        color.s = ((at.x - plane.left()) / plane.width()).clamp(0.0, 1.0);
        color.v = 1.0 - ((at.y - plane.top()) / plane.height()).clamp(0.0, 1.0);
    }
    let of = |h: f32, s: f32, v: f32| Color32::from(Hsva { h, s, v, a: 1.0 });
    let mut shape = egui::Mesh::default();
    const STEPS: u32 = 12;
    for row in 0..=STEPS {
        for column in 0..=STEPS {
            let (x, y) = (column as f32 / STEPS as f32, row as f32 / STEPS as f32);
            shape.colored_vertex(plane.min + vec2(x * plane.width(), y * plane.height()), of(color.h, x, 1.0 - y));
            if row < STEPS && column < STEPS {
                let at = row * (STEPS + 1) + column;
                shape.add_triangle(at, at + 1, at + STEPS + 1);
                shape.add_triangle(at + 1, at + STEPS + 1, at + STEPS + 2);
            }
        }
    }
    ui.painter().add(shape);
    let ring = egui::Stroke::new(2.0, Color32::WHITE);
    let at = plane.min + vec2(color.s * plane.width(), (1.0 - color.v) * plane.height());
    ui.painter().circle(at, 5.0, of(color.h, color.s, color.v), ring);
    ui.add_space(12.0);
    let (space, response) = ui.allocate_exact_size(vec2(224.0, 16.0), Sense::click_and_drag());
    let line = space.shrink2(vec2(12.0, 3.0));
    if let Some(at) = response.interact_pointer_pos() {
        color.h = ((at.x - line.left()) / line.width()).clamp(0.0, 1.0);
    }
    let mut shape = egui::Mesh::default();
    for step in 0..=24u32 {
        let part = step as f32 / 24.0;
        let x = line.left() + part * line.width();
        shape.colored_vertex(pos2(x, line.top()), of(part, 1.0, 1.0));
        shape.colored_vertex(pos2(x, line.bottom()), of(part, 1.0, 1.0));
        if step < 24 {
            shape.add_triangle(step * 2, step * 2 + 1, step * 2 + 2);
            shape.add_triangle(step * 2 + 1, step * 2 + 2, step * 2 + 3);
        }
    }
    ui.painter().add(shape);
    let at = pos2(line.left() + color.h * line.width(), line.center().y);
    ui.painter().circle(at, 7.0, of(color.h, 1.0, 1.0), ring);
    ui.add_space(8.0);
    if color != before {
        ui.data_mut(|data| data.insert_temp(id, color));
    }
    let chosen = of(color.h, color.s, color.v);
    let (space, _) = ui.allocate_exact_size(vec2(224.0, 28.0), Sense::hover());
    let field = space.shrink2(vec2(12.0, 0.0));
    theme::fill(ui.painter(), field, 8.0, theme::popup_field());
    let typed = id.with("typed");
    let mut text = ui.data(|data| data.get_temp::<String>(typed)).unwrap_or_else(|| name_of(chosen));
    if color != before {
        text = name_of(chosen);
    }
    let look = xs(theme::text()).mono().format().font_id;
    let edit = egui::TextEdit::singleline(&mut text).frame(egui::Frame::NONE).margin(egui::Margin::ZERO).font(look);
    if ui.put(field.shrink2(vec2(10.0, 6.0)), edit.id(id.with("number"))).changed()
        && let Some(typed) = color_of(&text)
    {
        ui.data_mut(|data| data.insert_temp(id, Hsva::from(typed)));
    }
    ui.data_mut(|data| data.insert_temp(typed, text));
    ui.add_space(8.0);
    let (space, _) = ui.allocate_exact_size(vec2(224.0, 28.0), Sense::hover());
    let done = button(ui, space.shrink2(vec2(12.0, 0.0)), "Use color", "Use this color", true).clicked();
    ui.add_space(8.0);
    done.then_some(chosen)
}

/// `#2563eb` for a color, as the settings keep it.
pub fn name_of(color: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b())
}

pub fn color_of(name: &str) -> Option<Color32> {
    let digits = name.trim().strip_prefix('#').filter(|digits| digits.len() == 6)?;
    digits.bytes().all(|digit| digit.is_ascii_hexdigit()).then_some(())?;
    u32::from_str_radix(digits, 16).ok().map(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clients_and_links_follow_the_server() {
        let mut machine = Machine::default();
        let client = |id: &str, current: bool| json!({ "sessionId": id, "current": current, "connected": true });
        let say = |machine: &mut Machine, kind: &str, payload: Value| {
            machine.hear(&json!({ "type": kind, "payload": payload }));
        };
        let list = json!({ "clientSessions": [client("a", false), client("b", true)], "pairingLinks": [] });
        say(&mut machine, "snapshot", list);
        say(&mut machine, "clientUpserted", client("c", false));
        say(&mut machine, "pairingLinkUpserted", json!({ "id": "l" }));
        say(&mut machine, "clientRemoved", json!({ "sessionId": "a" }));
        let ids: Vec<_> = machine.clients.iter().map(|one| one["sessionId"].as_str().unwrap()).collect();
        assert_eq!((ids, machine.links.len()), (vec!["b", "c"], 1));
        say(&mut machine, "pairingLinkRemoved", json!({ "id": "l" }));
        assert!(machine.links.is_empty());
    }

    #[test]
    fn a_client_is_named_by_its_device() {
        let device = json!({ "deviceType": "desktop", "os": "Linux", "browser": "Chrome", "ipAddress": "127.0.0.1" });
        let client = json!({ "subject": "one-time-token", "scopes": ["a", "b"], "client": device });
        assert_eq!(
            about_client(&client),
            ("Linux · Chrome".into(), "Desktop · Linux · Chrome · 127.0.0.1 · 2 scopes".into())
        );
        let client = json!({ "subject": "phone", "scopes": ["a"], "client": {} });
        assert_eq!(about_client(&client), ("phone".into(), "1 scope".into()));
    }

    #[test]
    fn rights_and_colors() {
        let mut rights = vec!["terminal:operate", "terminal:read", "access:read"];
        toggle_right(&mut rights, "terminal:read");
        assert_eq!(rights, ["access:read"]);
        toggle_right(&mut rights, "terminal:operate");
        assert_eq!(rights, ["access:read", "terminal:operate", "terminal:read"]);
        assert_eq!(color_of("#2563eb").map(name_of).as_deref(), Some("#2563eb"));
        assert_eq!((color_of("2563eb"), color_of("#25é3e"), color_of("#+563eb")), (None, None, None));
        assert!(!standard().contains(&"relay:configure") && READ_ONLY.iter().all(|one| standard().contains(one)));
    }

    #[test]
    fn a_list_of_clients_that_is_refused_is_not_asked_for_again() {
        let (mut app, mut wire) = crate::app::fake::window();
        app.sheet = Some(Sheet::Settings);
        app.follow_access();
        let (id, _) = wire.asked("subscribeAuthAccess");
        app.finish(id, Err("No.".into()));
        app.follow_access();
        assert!(app.machine.refused && app.topics.values().all(|asked| !matches!(asked.topic, Topic::Clients)));
        app.sheet = None;
        app.follow_access();
        app.sheet = Some(Sheet::Settings);
        app.follow_access();
        wire.asked("subscribeAuthAccess");
    }
}
