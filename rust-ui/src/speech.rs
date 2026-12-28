//! Windows synthesizes each reply into a seekable in-memory stream. Only the pipes carry text.
use crate::bar::{icon_button, menu_choice};
use crate::theme::{self, MUTED, PRIMARY, TEXT, icons, sm, xs};
use eframe::egui::{self, Pos2, Rect, Sense, Ui, pos2, vec2};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

struct Player {
    id: String,
    child: Child,
    commands: Sender<String>,
    times: Receiver<(i64, i64)>,
    position: i64,
    duration: i64,
    paused: bool,
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Player {
    fn send(&self, command: String) {
        let _ = self.commands.send(command);
    }

    fn seek(&mut self, position: i64) {
        self.position = position.clamp(0, self.duration);
        self.send(format!("seek {}", self.position));
    }
}

#[derive(Default)]
pub struct Speech {
    player: Option<Player>,
    speed: Option<u16>,
    pub selection: Option<(Pos2, String, String)>,
}

impl Speech {
    pub fn playing(&self, id: &str) -> bool {
        self.player.as_ref().is_some_and(|player| player.id == id)
    }

    pub fn toggle(&mut self, id: &str, text: &str) -> std::io::Result<()> {
        if self.playing(id) {
            self.player = None;
            return Ok(());
        }
        self.start(id, text)
    }

    fn start(&mut self, id: &str, text: &str) -> std::io::Result<()> {
        let words = text.replace("**", "").replace('`', "");
        self.launch(id, "speech", &words)
    }

    pub fn audio(&mut self, path: &str) -> std::io::Result<()> {
        self.launch(path, "file", path)
    }

    fn launch(&mut self, id: &str, kind: &'static str, value: &str) -> std::io::Result<()> {
        self.player = None;
        let mut command = Command::new("powershell.exe");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", include_str!("speech.ps1")])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut pipe = child.stdin.take().expect("piped input");
        let lines = BufReader::new(child.stdout.take().expect("piped output"));
        let words = serde_json::to_string(value)?;
        let (commands, input) = mpsc::channel::<String>();
        let (output, times) = mpsc::channel();
        std::thread::spawn(move || {
            if writeln!(pipe, "{kind}\n{words}\ntime").is_err() {
                return;
            }
            for line in lines.lines().map_while(Result::ok) {
                let Some((at, end)) = line.split_once(' ') else { break };
                let (Ok(at), Ok(end)) = (at.parse::<i64>(), end.parse::<i64>()) else { break };
                if output.send((at, end)).is_err() || at >= end {
                    break;
                }
                let action = match input.recv_timeout(Duration::from_millis(200)) {
                    Ok(action) => action,
                    Err(RecvTimeoutError::Timeout) => "time".into(),
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                if writeln!(pipe, "{action}").is_err() {
                    break;
                }
            }
        });
        let speed = if kind == "file" { 100 } else { self.speed.unwrap_or(100) };
        self.speed = Some(speed);
        let player = Player { id: id.into(), child, commands, times, position: 0, duration: 0, paused: false };
        player.send(format!("rate {speed}"));
        self.player = Some(player);
        Ok(())
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        let Some(player) = &mut self.player else { return true };
        for (at, end) in player.times.try_iter() {
            if player.duration == 0 && !player.paused {
                player.send("play".into());
            }
            player.position = at;
            player.duration = end;
        }
        let ended = player.duration > 0 && player.position >= player.duration;
        if ended || !matches!(player.child.try_wait(), Ok(None)) {
            self.player = None;
            return ended;
        }
        ctx.request_repaint_after(Duration::from_millis(200));
        true
    }
}

fn stamp(ms: i64) -> String {
    format!("{}:{:02}", ms / 60_000, ms / 1000 % 60)
}

fn rate(speed: u16) -> String {
    format!("{}×", f32::from(speed) / 100.0)
}

fn control(ui: &Ui, rect: Rect, name: &str) -> egui::Response {
    let response = ui.interact(rect, ui.scope_id().with(name), Sense::click());
    crate::keyboard::named(ui, &response, name);
    if response.hovered() {
        theme::fill(ui.painter(), rect, 8.0, theme::CONTROL_HOVER);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(name)
}

// Google Material Icons, recolored for the popup. See assets/material-icons-LICENSE.txt.
fn symbol(painter: &egui::Painter, center: Pos2, size: f32, svg: &'static str) {
    crate::file_icons::draw_svg(painter, center - egui::Vec2::splat(size / 2.0), size, "0 0 24 24", svg);
}

pub fn stop_button(ui: &Ui, rect: Rect) -> egui::Response {
    let hit = control(ui, rect, "Stop reading");
    symbol(ui.painter(), rect.center(), 20.0, include_str!("../assets/stop_circle.svg"));
    hit
}

fn skip(ui: &Ui, center: Pos2, forward: bool) -> bool {
    let (name, icon) = if forward {
        ("Forward 5 seconds", include_str!("../assets/forward_5.svg"))
    } else {
        ("Back 5 seconds", include_str!("../assets/replay_5.svg"))
    };
    let response = control(ui, Rect::from_center_size(center, vec2(34.0, 34.0)), name);
    symbol(ui.painter(), center, 26.0, icon);
    response.clicked()
}

impl Speech {
    pub fn read_here(&mut self, ui: &Ui) -> std::io::Result<()> {
        let Some((at, _, _)) = &self.selection else { return Ok(()) };
        let popup = egui::Area::new(egui::Id::unique("read selection")).order(egui::Order::Foreground);
        let response = popup.fixed_pos(*at - vec2(60.0, 48.0)).show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(136.0, 32.0), Sense::hover());
            crate::composer::button(ui, rect, "Read from here", "Read from here", false)
        });
        if response.inner.clicked() {
            if let Some((_, id, text)) = self.selection.take() {
                self.start(&id, &text)?;
            }
        } else if response.inner.clicked_elsewhere()
            || ui.input(|input| input.key_pressed(egui::Key::Escape) || input.smooth_scroll_delta != egui::Vec2::ZERO)
        {
            self.selection = None;
        }
        Ok(())
    }

    pub fn bar(&mut self, ui: &Ui, area: Rect) {
        if self.player.is_none() {
            return;
        }
        let (left, column) = crate::timeline::column(area);
        let width = column.min(380.0);
        let corner = pos2(left + (column - width) / 2.0, area.top() + 10.0);
        let size = vec2(width, 80.0);
        egui::Area::new(ui.scope_id().with("audio player"))
            .order(egui::Order::Middle)
            .fixed_pos(corner)
            .default_size(size)
            .movable(false)
            .show(ui.ctx(), |ui| {
                let (panel, _) = ui.allocate_exact_size(size, Sense::hover());
                self.controls(ui, panel);
            });
    }

    fn controls(&mut self, ui: &mut Ui, panel: Rect) {
        let Some(player) = &mut self.player else { return };
        let width = panel.width();
        let center = panel.center();
        let painter = ui.painter().clone();
        theme::float(&painter, panel, 16.0);
        let at = center + vec2(0.0, 12.0);
        let progress_at = center - vec2(0.0, 21.0);
        let compact = width < 260.0;
        let inset = if compact { 24.0 } else { 38.0 };
        let size = if compact { 44.0 } else { 56.0 };
        let speed = Rect::from_center_size(pos2(panel.left() + inset, at.y), vec2(size, 32.0));
        let response = control(ui, speed, "Playback speed");
        let font = if compact { xs(TEXT) } else { sm(TEXT) };
        let label = font.weight(600.0).lay(&painter, &rate(self.speed.unwrap_or(100)), size);
        painter.galley(speed.center() - label.size() / 2.0, label, TEXT);
        egui::Popup::menu(&response).show(|ui| {
            ui.set_width(110.0);
            for value in [50, 75, 100, 125, 150, 175, 200, 250, 300] {
                if menu_choice(ui, None, &rate(value), self.speed.unwrap_or(100) == value).clicked() {
                    self.speed = Some(value);
                    player.send(format!("rate {value}"));
                    ui.close();
                }
            }
        });
        let play = Rect::from_center_size(at, vec2(36.0, 36.0));
        let name = if player.paused { "Resume reading" } else { "Pause reading" };
        let hit = ui.interact(play, ui.scope_id().with("pause speech"), Sense::click());
        crate::keyboard::named(ui, &hit, name);
        if hit.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(name).clicked() {
            player.paused = !player.paused;
            player.send(if player.paused { "pause" } else { "play" }.into());
        }
        painter.circle_filled(at, 18.0, TEXT);
        if player.paused {
            icons::PLAY.draw(&painter, at, 21.0, theme::POPUP);
        } else {
            symbol(&painter, at, 24.0, include_str!("../assets/pause.svg"));
        }
        let gap = vec2((width * 0.17).max(36.0), 0.0);
        if skip(ui, at - gap, false) {
            player.seek(player.position - 5000);
        }
        if skip(ui, at + gap, true) {
            player.seek(player.position + 5000);
        }
        let inset = if compact { 20.0 } else { 28.0 };
        let close = Rect::from_center_size(pos2(panel.right() - inset, at.y), vec2(32.0, 32.0));
        if icon_button(ui, close, "Stop reading", icons::X, 18.0, MUTED).clicked() {
            self.player = None;
            return;
        }
        if player.duration == 0 {
            let label = xs(MUTED).lay(&painter, "Preparing audio...", 200.0);
            painter.galley(progress_at - label.size() / 2.0, label, MUTED);
            return;
        }
        let track = Rect::from_center_size(progress_at, vec2(width - 118.0, 4.0));
        let hit = ui.interact(track.expand(7.0), ui.scope_id().with("seek speech"), Sense::click_and_drag());
        if (hit.clicked() || hit.dragged())
            && let Some(point) = hit.interact_pointer_pos()
        {
            let fraction = (point.x - track.left()) / track.width();
            player.seek((fraction * player.duration as f32) as i64);
        }
        theme::fill(&painter, track, 2.0, theme::CONTROL_HOVER);
        let progress = player.position as f32 / player.duration.max(1) as f32;
        let end = track.left() + progress * track.width();
        theme::fill(&painter, track.with_max_x(end), 2.0, PRIMARY);
        painter.circle_filled(pos2(end, track.center().y), 5.0, PRIMARY);
        let duration = stamp(player.duration);
        for (x, text) in [(panel.left() + 30.0, stamp(player.position)), (panel.right() - 30.0, duration)] {
            let label = xs(MUTED).lay(&painter, &text, 54.0);
            painter.galley(pos2(x, track.center().y) - label.size() / 2.0, label, MUTED);
        }
    }
}
