//! The system synthesizes each reply into a seekable in-memory stream. Only the pipes carry text.
use crate::motion;
use crate::reader::Hint;
use crate::theme::{self, Icon, icons, xs};
use eframe::egui::{self, Painter, Pos2, Rect, Response, Sense, Ui, Vec2, pos2, vec2};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

/// The layer of the player, which `motion.rs` lets come and go.
pub const LAYER: &str = "audio player";

/// What is played to choose a voice.
const SAMPLE: &str = "sample";

struct Player {
    id: String,
    file: bool,
    child: Child,
    commands: Sender<String>,
    times: Receiver<(i64, i64)>,
    position: i64,
    duration: i64,
    paused: bool,
    /// Where the mouse holds the knob.
    held: Option<i64>,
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

/// The program that makes the sound.
#[cfg(target_os = "macos")]
fn player() -> Command {
    let mut command = Command::new("/usr/bin/osascript");
    command.args(["-l", "JavaScript", "-e", include_str!("speech.js")]);
    command
}

#[cfg(not(target_os = "macos"))]
fn player() -> Command {
    let mut command = Command::new("powershell.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", include_str!("speech.ps1")]);
    command
}

/// The voices that the system has, for `voices::SYSTEM`. Asking takes a second or two.
pub fn system_voices() -> Vec<String> {
    #[cfg(target_os = "macos")]
    let answer = Command::new("/usr/bin/say").args(["-v", "?"]).stdin(Stdio::null()).output();
    #[cfg(not(target_os = "macos"))]
    let answer = {
        let ask = |mut child: Child| {
            writeln!(child.stdin.take().expect("piped input"), "voices")?;
            child.wait_with_output()
        };
        player().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().and_then(ask)
    };
    let answer = answer.map(|answer| String::from_utf8_lossy(&answer.stdout).into_owned()).unwrap_or_default();
    if cfg!(target_os = "macos") { mac_voices(&answer) } else { answer.lines().map(|it| it.trim().into()).collect() }
}

/// The English ones of a Mac, without those that are jokes and those that sound the same in every language.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn mac_voices(list: &str) -> Vec<String> {
    const JOKES: [&str; 19] = [
        "Albert",
        "Bad News",
        "Bahh",
        "Bells",
        "Boing",
        "Bubbles",
        "Cellos",
        "Fred",
        "Good News",
        "Jester",
        "Junior",
        "Kathy",
        "Organ",
        "Ralph",
        "Superstar",
        "Trinoids",
        "Whisper",
        "Wobble",
        "Zarvox",
    ];
    let voice = |line: &str| {
        let (name, language) = line.split('#').next()?.trim_end().rsplit_once(' ')?;
        let (name, plain) = (name.trim_end(), !name.contains("(English"));
        (language.starts_with("en_") && plain && !JOKES.contains(&name)).then(|| name.to_owned())
    };
    list.lines().filter_map(voice).collect()
}

#[derive(Default)]
pub struct Speech {
    player: Option<Player>,
    speed: Option<u16>,
    /// One of `voices.rs`, or one of the system.
    pub voice: String,
    pub selection: Option<(Pos2, String, String)>,
}

impl Speech {
    pub fn playing(&self, id: &str) -> bool {
        self.player.as_ref().is_some_and(|player| player.id == id)
    }

    pub fn is_playing(&self) -> bool {
        self.player.is_some()
    }

    /// How many milliseconds of the audio are still to come. Nothing when none plays.
    pub fn left(&self) -> Option<i64> {
        let player = self.player.as_ref()?;
        Some(if player.duration == 0 { i64::MAX } else { player.duration - player.position })
    }

    pub fn stop(&mut self) {
        self.player = None;
    }

    /// Says a line at once, in place of what was being said.
    pub fn say(&mut self, line: &str) -> std::io::Result<()> {
        self.start("line", line)
    }

    /// Lets a voice be heard. The engine may still be starting, and the voice waits for it.
    pub fn sample(&mut self, line: &str) -> std::io::Result<()> {
        self.start(SAMPLE, line)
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
        let mut program = player();
        program.env("SLOP_VOICE", &self.voice);
        if id == SAMPLE {
            program.env("SLOP_VOICE_WAITS", "1");
        }
        let mut child = program.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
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
        let id = id.into();
        let file = kind == "file";
        let player = Player { id, file, child, commands, times, position: 0, duration: 0, paused: false, held: None };
        player.send(format!("rate {speed}"));
        self.player = Some(player);
        Ok(())
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> Result<(), Option<String>> {
        let Some(player) = &mut self.player else { return Ok(()) };
        for (at, end) in player.times.try_iter() {
            if player.duration == 0 && !player.paused {
                player.send("play".into());
            }
            player.position = at;
            player.duration = end;
        }
        let ended = player.duration > 0 && player.position >= player.duration;
        if ended || !matches!(player.child.try_wait(), Ok(None)) {
            let failure = player.file.then(|| player.id.clone());
            self.player = None;
            return if ended { Ok(()) } else { Err(failure) };
        }
        ctx.request_repaint_after(Duration::from_millis(200));
        Ok(())
    }
}

fn stamp(ms: i64) -> String {
    format!("{}:{:02}", ms / 60_000, ms / 1000 % 60)
}

fn rate(speed: u16) -> String {
    format!("{}×", f32::from(speed) / 100.0)
}

/// A button of the player, which draws itself by how far it is lit.
fn control(ui: &Ui, rect: Rect, name: &str, round: f32, draw: impl FnOnce(&Painter, f32)) -> Response {
    let since = motion::mark(ui);
    // Play and pause are one button with two names.
    let id = ui.scope_id().with(("player", if name == "Play" { "Pause" } else { name }));
    let response = ui.interact(rect, id, Sense::click());
    draw(ui.painter(), motion::lit(ui, &response, response.hovered()));
    crate::keyboard::ring(ui.painter(), &response, round);
    motion::press(ui, &response, since);
    let (enabled, label) = (ui.is_enabled(), name.to_owned());
    response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
    response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(name)
}

// Google Material Icons, recolored for the app. See assets/material-icons-LICENSE.txt.
fn symbol(painter: &Painter, center: Pos2, size: f32, svg: &'static str) {
    crate::file_icons::draw_svg(painter, center - Vec2::splat(size / 2.0), size, "0 0 24 24", svg);
}

pub fn stop_button(ui: &Ui, rect: Rect) -> Response {
    control(ui, rect, "Stop reading", 8.0, |painter, near| {
        theme::fill(painter, rect, 8.0, theme::hover().gamma_multiply(near));
        symbol(painter, rect.center(), 16.0, include_str!("../assets/stop_circle.svg"));
    })
}

/// The arrow of Lucide with the seconds inside of it.
fn skip(ui: &Ui, rect: Rect, forward: bool) -> bool {
    let (name, icon) = match forward {
        true => ("Forward 5 seconds", icons::ROTATE_CW),
        false => ("Back 5 seconds", icons::ROTATE_CCW),
    };
    let response = control(ui, rect, name, 8.0, |painter, near| {
        theme::fill(painter, rect, 8.0, theme::hover().gamma_multiply(near));
        let color = motion::blend(theme::muted(), theme::text(), near);
        icon.draw(painter, Icon::settled(painter, rect.center(), 22.0), 22.0, color);
        let seconds = xs(color).size(9.0, 10.0).weight(700.0).lay(painter, "5", 12.0);
        painter.galley(rect.center() - seconds.mesh_bounds.center().to_vec2(), seconds, color);
    });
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

    /// The player floats over the top of the chat, in the middle of the column of the message box.
    pub fn bar(&mut self, ui: &Ui, area: Rect) {
        if self.player.is_none() {
            return;
        }
        let (left, column) = crate::timeline::column(area);
        let size = vec2(column.min(360.0), 84.0);
        egui::Area::new(egui::Id::unique(LAYER))
            .order(egui::Order::Middle)
            .fixed_pos(pos2(left + (column - size.x) / 2.0, area.top() + 10.0))
            .default_size(size)
            .movable(false)
            .show(ui.ctx(), |ui| {
                let (panel, _) = ui.allocate_exact_size(size, Sense::hover());
                self.controls(ui, panel);
            });
    }

    fn controls(&mut self, ui: &mut Ui, panel: Rect) {
        let Some(player) = &mut self.player else { return };
        let painter = ui.painter().clone();
        theme::float(&painter, panel, 12.0);
        player.line(ui, Rect::from_min_size(panel.min + vec2(16.0, 12.0), vec2(panel.width() - 32.0, 16.0)));

        // In a narrow chat all of it is closer together.
        let compact = panel.width() < 260.0;
        let (chip, gap, side) = if compact { (38.0, 32.0, 26.0) } else { (48.0, 48.0, 32.0) };
        let middle = pos2(panel.center().x, panel.top() + 54.0);

        let now = self.speed.unwrap_or(100);
        let speed = Rect::from_min_size(pos2(panel.left() + 16.0, middle.y - 14.0), vec2(chip, 28.0));
        let response = control(ui, speed, "Playback speed", 8.0, |painter, near| {
            let color = motion::blend(theme::muted(), theme::text(), near);
            let words = xs(color).weight(500.0).lay(painter, &rate(now), chip);
            painter.galley(pos2(speed.left(), speed.center().y - words.size().y / 2.0), words, color);
        });
        egui::Popup::menu(&response).frame(crate::title_menu::frame()).gap(4.0).show(|ui| {
            ui.set_width(120.0);
            for value in [50, 75, 100, 125, 150, 175, 200, 250, 300] {
                let detail = if value == 100 { "Normal" } else { "" };
                let line = crate::title_menu::option(ui, &rate(value), detail, now == value);
                if crate::keyboard::line(ui, line).clicked() {
                    self.speed = Some(value);
                    player.send(format!("rate {value}"));
                    ui.close();
                }
            }
        });

        // The round button of the message box, with its triangle.
        let play = Rect::from_center_size(middle, Vec2::splat(36.0));
        let paused = player.paused;
        let response = control(ui, play, if paused { "Play" } else { "Pause" }, 18.0, |painter, near| {
            painter.circle_filled(middle, 18.0, motion::blend(theme::primary(), theme::primary_hover(), near));
            if paused {
                crate::composer::soft_triangle(painter, middle, theme::on_primary());
            } else {
                symbol(painter, middle, 22.0, include_str!("../assets/pause.svg"));
            }
        });
        if response.clicked() {
            player.paused = !paused;
            player.send(if player.paused { "pause" } else { "play" }.into());
        }

        // Until the audio is ready there is nothing to skip.
        if player.duration > 0 {
            for (forward, by) in [(false, -5000), (true, 5000)] {
                let center = middle + vec2(if forward { gap } else { -gap }, 0.0);
                if skip(ui, Rect::from_center_size(center, Vec2::splat(side)), forward) {
                    player.seek(player.position + by);
                }
            }
        }

        // The cross ends about where the time above it ends.
        let close = Rect::from_min_size(pos2(panel.right() - 36.0, middle.y - 14.0), Vec2::splat(28.0));
        let response = control(ui, close, "Close player", 8.0, |painter, near| {
            theme::fill(painter, close, 8.0, theme::hover().gamma_multiply(near));
            let color = motion::blend(theme::muted(), theme::text(), near);
            icons::X.draw(painter, Icon::settled(painter, close.center(), 16.0), 16.0, color);
        });
        if response.clicked() {
            self.player = None;
        }
    }
}

impl Player {
    /// How far it is, between the time that passed and the whole time.
    fn line(&mut self, ui: &Ui, row: Rect) {
        let painter = ui.painter();
        if self.duration == 0 {
            let words = xs(theme::muted()).lay(painter, "Preparing audio\u{2026}", row.width());
            painter.galley(row.center() - words.size() / 2.0, words, theme::muted());
            return;
        }
        let whole = xs(theme::muted()).lay(painter, &stamp(self.duration), 60.0);
        let track = Rect::from_center_size(row.center(), vec2(row.width() - 2.0 * (whole.size().x + 12.0), 4.0));
        let hit = ui.interact(track.expand2(vec2(6.0, 8.0)), ui.scope_id().with("seek"), Sense::click_and_drag());
        let pointed = hit.interact_pointer_pos().map(|point| {
            let part = ((point.x - track.left()) / track.width()).clamp(0.0, 1.0);
            (part * self.duration as f32) as i64
        });
        // The audio jumps once, when the mouse lets go. Until then only the knob moves.
        let held = hit.is_pointer_button_down_on();
        if held {
            self.held = pointed.or(self.held);
        } else if let Some(to) = self.held.take().or(pointed.filter(|_| hit.clicked())) {
            self.seek(to);
        }
        let near = motion::lit(ui, &hit, hit.hovered() || held);
        hit.on_hover_cursor(egui::CursorIcon::PointingHand);

        let at = self.held.unwrap_or(self.position);
        let end = track.left() + at as f32 / self.duration as f32 * track.width();
        let bar = track.expand2(vec2(0.0, near));
        theme::fill(painter, bar, 3.0, theme::popup_active());
        theme::fill(painter, bar.with_max_x(end), 3.0, theme::primary());
        painter.circle_filled(pos2(end, track.center().y), 5.0 + 1.5 * near, theme::primary());
        xs(theme::muted()).at(painter, row.min, &stamp(at));
        painter.galley(pos2(row.right() - whole.size().x, row.top()), whole, theme::muted());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_mac_offers_the_voices_that_are_no_jokes() {
        let list = "Albert              en_US    # Hello! My name is Albert.\n\
            Alice               it_IT    # Ciao! Mi chiamo Alice.\n\
            Ava (Premium)       en_US    # Hello! My name is Ava.\n\
            Bad News            en_US    # Hello! My name is Bad News.\n\
            Daniel              en_GB    # Hello! # My name is Daniel.\n\
            Eddy (English (UK)) en_GB    # Hello! My name is Eddy.\n";
        assert_eq!(super::mac_voices(list), ["Ava (Premium)", "Daniel"]);
    }
}
