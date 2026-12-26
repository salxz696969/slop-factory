use crate::app::App;
use crate::client;
use crate::clock;
use crate::pages::Sheet;
use crate::palette::sheet_frame;
use eframe::egui::{self, Color32, Rect, Sense, Ui, vec2};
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
        &json!({ "label": "iPhone", "scopes": ["orchestration:read", "orchestration:operate"] }),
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
        let mut retry = false;
        let shown = egui::Modal::new(egui::Id::unique("connect iphone")).frame(sheet_frame(16)).show(ui, |ui| {
            ui.set_width(294.0);
            ui.heading("Connect iPhone");
            ui.add_space(8.0);
            match state {
                PhoneLink::Looking(_) => {
                    ui.spinner();
                    ui.label("Checking Tailscale…");
                }
                PhoneLink::Ready(scan) if scan.expires > clock::now() => {
                    ui.label("Connect your iPhone to Tailscale, then scan with its camera.");
                    ui.add_space(8.0);
                    draw_qr(ui, &scan.code);
                    ui.label("Works once and expires five minutes after creation.");
                    ui.ctx().request_repaint_after(Duration::from_millis((scan.expires - clock::now()).max(0) as u64));
                }
                PhoneLink::Ready(_) => {
                    ui.label("This code expired.");
                    retry = ui.button("New QR code").on_hover_text("New QR code").clicked();
                }
                PhoneLink::Failed(problem) => {
                    ui.label(problem.as_str());
                    retry = ui.button("Try again").on_hover_text("Try again").clicked();
                }
            }
            ui.add_space(8.0);
            ui.button("Close").on_hover_text("Close").clicked()
        });
        if shown.inner || shown.should_close() {
            self.machine.phone = None;
        } else if retry {
            self.connect_iphone();
        }
    }
}

fn draw_qr(ui: &mut Ui, code: &QrCode) {
    let width = code.width();
    let pixels_per_point = ui.ctx().pixels_per_point();
    let module = (280.0 * pixels_per_point / (width + 8) as f32).floor().max(1.0) / pixels_per_point;
    let size = (width + 8) as f32 * module;
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let round = |value: f32| (value * pixels_per_point).round() / pixels_per_point;
    let origin = egui::pos2(round(rect.left()), round(rect.top()));
    ui.painter().rect_filled(Rect::from_min_size(origin, rect.size()), 0.0, Color32::WHITE);
    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == Color::Dark {
                let corner = origin + vec2((x + 4) as f32 * module, (y + 4) as f32 * module);
                ui.painter().rect_filled(Rect::from_min_size(corner, vec2(module, module)), 0.0, Color32::BLACK);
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
}
