use crate::app::App;
use crate::bar::icon_button;
use crate::client;
use crate::clock;
use crate::composer::{button, take_shortcut};
use crate::pages::Sheet;
use crate::palette::sheet_frame;
use crate::theme::{self, icons, sm};
use eframe::egui::{self, Color32, Key, Modifiers, Rect, Ui, pos2, vec2};
use qrcode::{Color, QrCode};
use serde_json::{Value, json};
use std::process::{Command, Output};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;
use url::Url;

pub enum PhoneLink {
    Looking(Receiver<Result<Scan, String>>),
    Ready(Scan),
    Failed(String),
}

pub struct Scan {
    code: QrCode,
    expires: i64,
}

const NO_ROUTE: &str = "Tailscale Serve needs a private HTTPS route for this Slop Factory server.";

fn serve_status() -> std::io::Result<Output> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Some(program_files) = std::env::var_os("ProgramFiles") {
            let path = std::path::Path::new(&program_files).join("Tailscale/tailscale.exe");
            if path.is_file() {
                return Command::new(path).creation_flags(0x0800_0000).args(["serve", "status", "--json"]).output();
            }
        }
        Command::new("tailscale.exe").creation_flags(0x0800_0000).args(["serve", "status", "--json"]).output()
    }
    // The app from the store of a Mac puts nothing on the path.
    #[cfg(target_os = "macos")]
    {
        let app = std::path::Path::new("/Applications/Tailscale.app/Contents/MacOS/Tailscale");
        if app.is_file() {
            return Command::new(app).env("TAILSCALE_BE_CLI", "1").args(["serve", "status", "--json"]).output();
        }
    }
    #[cfg(not(windows))]
    Command::new("tailscale").args(["serve", "status", "--json"]).output()
}

fn private_routes(status: &Value, port: u16) -> Vec<Url> {
    let mut routes = Vec::new();
    let Some(hosts) = status["Web"].as_object() else { return routes };
    for (host, site) in hosts {
        if status["AllowFunnel"][host] == true {
            continue;
        }
        let Some(target) = site["Handlers"]["/"]["Proxy"].as_str().and_then(|text| Url::parse(text).ok()) else {
            continue;
        };
        if target.scheme() != "http"
            || !matches!(target.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
            || target.port_or_known_default() != Some(port)
            || target.path() != "/"
            || target.query().is_some()
        {
            continue;
        }
        let Ok(url) = Url::parse(&format!("https://{host}/pair")) else { continue };
        if url.host_str().is_some_and(|name| name.ends_with(".ts.net"))
            && url.username().is_empty()
            && url.password().is_none()
            && url.path() == "/pair"
            && url.query().is_none()
            && url.fragment().is_none()
        {
            routes.push(url);
        }
    }
    routes
}

fn make_scan(address: &str, cookie: &str) -> Result<Scan, String> {
    let port = Url::parse(address)
        .ok()
        .and_then(|url| url.port_or_known_default())
        .ok_or("Slop Factory could not read its local address.")?;
    let output = serve_status().map_err(|_| "Install Tailscale on this laptop to connect your iPhone.")?;
    if !output.status.success() {
        return Err("Open Tailscale on this laptop and check that it is connected.".into());
    }
    let status: Value = serde_json::from_slice(&output.stdout).map_err(|_| NO_ROUTE)?;
    let agent: ureq::Agent =
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).max_redirects(0).build().into();
    let mut url = private_routes(&status, port)
        .into_iter()
        .find(|url| {
            agent.get(url.as_str()).call().ok().is_some_and(|mut response| {
                response
                    .body_mut()
                    .with_config()
                    .limit(64 * 1024)
                    .read_to_string()
                    .is_ok_and(|body| body.contains("/phone/app.webmanifest"))
            })
        })
        .ok_or(NO_ROUTE)?;
    let answer = client::post(
        address,
        cookie,
        "/api/auth/pairing-token",
        &json!({ "label": "iPhone", "scopes": ["orchestration:read", "orchestration:operate", "filesystem:read"] }),
    )
    .map_err(|_| "Slop Factory could not create a pairing link.")?;
    let credential = answer["credential"].as_str().ok_or("The pairing link did not include a code.")?;
    let expires =
        answer["expiresAt"].as_str().and_then(clock::parse).ok_or("The pairing link did not include an expiry.")?;
    url.set_fragment(Some(&format!("token={credential}")));
    let code = QrCode::new(url.as_str().as_bytes()).map_err(|_| "The pairing link could not fit in a QR code.")?;
    Ok(Scan { code, expires })
}

impl App {
    pub fn connect_iphone(&mut self) {
        let Some(cookie) = self.stored.sessions.get(&self.address).cloned() else {
            self.machine.phone = Some(PhoneLink::Failed("Wait for Slop Factory to connect, then try again.".into()));
            return;
        };
        let (send, receive) = mpsc::channel();
        let address = self.address.clone();
        let wake = crate::windows::waker(&self.ctx);
        std::thread::spawn(move || {
            let _ = send.send(make_scan(&address, &cookie));
            wake();
        });
        self.machine.phone = Some(PhoneLink::Looking(receive));
    }

    pub fn phone_window(&mut self, ui: &mut Ui) {
        if self.sheet != Some(Sheet::Settings) {
            self.machine.phone = None;
        }
        let Some(state) = &mut self.machine.phone else { return };
        if let PhoneLink::Looking(receive) = state {
            match receive.try_recv() {
                Ok(Ok(scan)) => *state = PhoneLink::Ready(scan),
                Ok(Err(problem)) => *state = PhoneLink::Failed(problem),
                Err(mpsc::TryRecvError::Disconnected) => {
                    *state = PhoneLink::Failed("Slop Factory could not check the connection.".into());
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let mut close = ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        let mut retry = false;
        let now = clock::now();
        crate::pages::to_front(ui.ctx(), "connect iphone");
        let modal = egui::Modal::new(egui::Id::unique("connect iphone")).frame(sheet_frame(16));
        let shown = modal.backdrop_color(crate::palette::scrim()).show(ui.ctx(), |ui| {
            let wide = crate::room::width(ui.ctx(), 360.0);
            let side = wide - 48.0;
            let painter = ui.painter().clone();
            let about = "Connect your iPhone to Tailscale, then scan the code with its camera.";
            let about = sm(theme::muted()).wrap(&painter, about, side);
            let top = 60.0 + about.size().y + 20.0;
            // What went wrong, and the words of the button that helps.
            let problem = match state {
                PhoneLink::Failed(problem) => Some((problem.as_str(), "Try again")),
                PhoneLink::Ready(scan) if scan.expires <= now => Some(("This code expired.", "New QR code")),
                _ => None,
            };
            let problem = problem.map(|(words, again)| {
                let mut job = egui::text::LayoutJob::single_section(words.to_owned(), sm(theme::text()).format());
                job.wrap.max_width = side - 48.0;
                job.halign = egui::Align::Center;
                (painter.layout_job(job), again)
            });
            let high = problem.as_ref().map_or(side + 36.0, |(words, _)| words.size().y + 136.0);
            crate::room::dialog(ui, vec2(wide, top + high + 24.0), |ui, rect| {
                let painter = ui.painter().clone();
                let left = rect.left() + 24.0;
                sm(theme::text()).size(20.0, 26.0).weight(600.0).label(
                    ui,
                    pos2(left, rect.top() + 24.0),
                    "Connect iPhone",
                );
                theme::label(ui, pos2(left, rect.top() + 60.0), about, theme::muted());
                let cross = Rect::from_min_size(pos2(rect.right() - 40.0, rect.top() + 10.0), vec2(28.0, 28.0));
                close |= icon_button(ui, cross, "Close", icons::X, 16.0, theme::muted()).clicked();
                let card = Rect::from_min_size(pos2(left, rect.top() + top), vec2(side, side));
                if let Some((words, again)) = problem {
                    let card = card.with_max_y(card.top() + high);
                    theme::fill(&painter, card, 12.0, theme::popup_card());
                    let middle = card.center().x;
                    icons::CIRCLE_ALERT.draw(&painter, pos2(middle, card.top() + 34.0), 20.0, theme::warning());
                    painter.galley(pos2(middle, card.top() + 56.0), words, theme::text());
                    let place = Rect::from_center_size(pos2(middle, card.bottom() - 40.0), vec2(120.0, 32.0));
                    retry = button(ui, place, again, again, true).clicked();
                    return;
                }
                let below = pos2(left, card.bottom() + 16.0);
                if let PhoneLink::Ready(scan) = state {
                    draw_qr(ui, card, &scan.code);
                    let words = format!("Works once. Expires in {}.", time_left(scan.expires - now));
                    sm(theme::muted()).label(ui, below, &words);
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                } else {
                    theme::fill(&painter, card, 12.0, theme::popup_card());
                    let place = Rect::from_center_size(card.center(), vec2(24.0, 24.0));
                    ui.put(place, egui::Spinner::new().size(24.0).color(theme::muted()));
                    sm(theme::muted()).label(ui, below, "Checking Tailscale…");
                }
            });
        });
        close |= shown.backdrop_response.clicked();
        if close {
            self.machine.phone = None;
        } else if retry {
            self.connect_iphone();
        }
    }
}

/// Minutes and seconds, such as 4:07. A second that has begun still counts.
fn time_left(milliseconds: i64) -> String {
    let seconds = (milliseconds.max(0) + 999) / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The code in the middle of a white card. Each module covers whole pixels, and at least four stay free around the code,
/// which cameras need.
fn draw_qr(ui: &Ui, card: Rect, code: &QrCode) {
    let painter = ui.painter();
    theme::fill(painter, card, 12.0, Color32::WHITE);
    let width = code.width();
    let pixels_per_point = ui.ctx().pixels_per_point();
    let module = (card.width() * pixels_per_point / (width + 8) as f32).floor().max(1.0) / pixels_per_point;
    let round = |value: f32| (value * pixels_per_point).round() / pixels_per_point;
    let start = card.center() - vec2(1.0, 1.0) * (width as f32 * module / 2.0);
    let origin = pos2(round(start.x), round(start.y));
    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == Color::Dark {
                let corner = origin + vec2(x as f32 * module, y as f32 * module);
                painter.rect_filled(Rect::from_min_size(corner, vec2(module, module)), 0.0, Color32::BLACK);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_only_private_https_routes_to_this_server() {
        let status = json!({
            "Web": {
                "laptop.example.ts.net:8443": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:14093"}}},
                "laptop.example.ts.net:443": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:5733"}}},
                "laptop.example.ts.net:10000": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:14093"}}}
            },
            "AllowFunnel": {"laptop.example.ts.net:10000": true}
        });
        let routes = private_routes(&status, 14093);
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].as_str(), "https://laptop.example.ts.net:8443/pair");
    }

    #[test]
    fn the_time_left_counts_down_to_zero() {
        assert_eq!([300_000, 299_001, 67_000, 1, -5].map(time_left), ["5:00", "5:00", "1:07", "0:01", "0:00"]);
    }

    #[test]
    fn escape_closes_the_code_and_leaves_the_settings_open() {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        app.sheet = Some(Sheet::Settings);
        let draw = |app: &mut App, events: Vec<egui::Event>| {
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 800.0)));
            let input = egui::RawInput { screen_rect, events, ..Default::default() };
            app.ctx.clone().run_ui(input, |ui| app.sheet_window(ui)).textures_delta.clear();
        };
        let escape = |pressed| egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let scan = |expires| Scan { code: QrCode::new(b"https://a.ts.net/pair").unwrap(), expires };
        let (_send, receive) = mpsc::channel();
        for phone in [
            PhoneLink::Looking(receive),
            PhoneLink::Ready(scan(clock::now() + 60_000)),
            PhoneLink::Ready(scan(0)),
            PhoneLink::Failed(NO_ROUTE.into()),
        ] {
            app.machine.phone = Some(phone);
            draw(&mut app, vec![]);
            draw(&mut app, vec![]);
            assert!(app.machine.phone.is_some());
            draw(&mut app, vec![escape(true)]);
            draw(&mut app, vec![escape(false)]);
            assert!(app.machine.phone.is_none() && app.sheet == Some(Sheet::Settings));
        }
    }
}
