//! A command that the person ran with `!`, drawn as a small terminal and not as the message it is for the agent.

use crate::app::App;
use crate::highlight;
use crate::theme::{self, Type, sm, tint, xs};
use eframe::egui::{self, Color32, Galley, Rect, Sense, Ui, pos2, text::LayoutJob, vec2};
use std::sync::Arc;

const LINE: f32 = 19.5;
/// The output scrolls when it is higher.
const MOST: f32 = 384.0;
/// So many lines of the command show at first.
const FEW: usize = 4;

/// What was run, how it ended and what it said.
#[derive(Debug, PartialEq)]
pub struct Shell<'a> {
    pub command: &'a str,
    pub output: &'a str,
    /// None when it took too long.
    pub code: Option<i64>,
}

/// The signs at the beginning that open a block of code.
fn fence(text: &str) -> Option<&str> {
    let end = text.find(|sign| sign != '`').unwrap_or(text.len());
    (end >= 3).then(|| &text[..end])
}

/// Reads the message that `menu.rs` and the web app make of a command.
pub fn read(text: &str) -> Option<Shell<'_>> {
    let rest = text.trim().strip_prefix("I ran this command:\n\n")?;
    let mark = fence(rest)?;
    let (command, rest) = rest[mark.len()..].strip_prefix("sh\n")?.split_once(&format!("\n{mark}\n\n"))?;
    let (end, output) = match rest.split_once(". Output:\n\n") {
        Some((end, rest)) => {
            let mark = fence(rest)?;
            let inside = rest[mark.len()..].strip_prefix("text\n")?;
            (end, inside.strip_suffix(mark)?.strip_suffix('\n')?)
        }
        None => (rest.strip_suffix(" without output.")?, ""),
    };
    let code = match end.strip_prefix("It failed with exit code ") {
        Some(code) => Some(code.parse().ok()?),
        None if end == "It finished" => Some(0),
        None => end.starts_with("It was stopped after ").then_some(None)?,
    };
    Some(Shell { command, output: output.trim_start_matches('\n'), code })
}

fn look(color: Color32) -> Type {
    sm(color).size(13.0, LINE).mono()
}

/// The command with its colors, the end of a command that went wrong, and the output.
struct Laid {
    command: Arc<Galley>,
    /// The command has more lines than those that show.
    cut: bool,
    status: Option<Arc<Galley>>,
    output: Option<Arc<Galley>>,
}

impl Laid {
    fn new(ui: &Ui, shell: &Shell, width: f32, opened: bool) -> Self {
        let painter = ui.painter();
        let status = match shell.code {
            Some(0) => None,
            Some(code) => Some(format!("Exit {code}")),
            None => Some("Timed out".to_owned()),
        };
        let status = status.map(|words| sm(theme::error_text()).size(13.0, LINE).lay(painter, &words, 200.0));
        let mut job = LayoutJob::default();
        job.wrap.max_width = width - 42.0 - status.as_ref().map_or(0.0, |words| words.size().x + 8.0);
        for (range, color, slanted) in highlight::colors(shell.command, "sh") {
            let mut format = look(color).format();
            format.italics = slanted;
            job.append(&shell.command[range], 0.0, format);
        }
        let mut command = painter.layout_job(job.clone());
        let cut = command.rows.len() > FEW;
        if cut && !opened {
            job.wrap.max_rows = FEW;
            command = painter.layout_job(job);
        }
        let output = (!shell.output.is_empty()).then(|| look(theme::text()).wrap(painter, shell.output, width - 26.0));
        Laid { command, cut, status, output }
    }

    fn head(&self) -> f32 {
        self.command.rows.len().max(1) as f32 * LINE + 13.0 + if self.cut { 20.0 } else { 0.0 }
    }

    fn output_height(&self) -> f32 {
        self.output.as_ref().map_or(0.0, |output| (output.rows.len() as f32 * LINE).min(MOST))
    }

    fn height(&self) -> f32 {
        self.head() + if self.output.is_some() { self.output_height() + 14.0 } else { 1.0 }
    }
}

impl App {
    /// How high the terminal of this message is, if it is one.
    pub fn shell_height(&self, ui: &Ui, item: usize, width: f32) -> Option<f32> {
        let entry = &self.conversation.items[item];
        let opened = self.timeline.opened.contains(&entry.id);
        Some(Laid::new(ui, &read(&entry.text)?, width, opened).height())
    }

    /// Draws it and gives its lower end with what the button for copying takes.
    pub fn shell_block(&mut self, ui: &mut Ui, item: usize, rect: Rect) -> Option<(f32, String)> {
        let entry = &self.conversation.items[item];
        let id = entry.id.clone();
        let opened = self.timeline.opened.contains(&id);
        let shell = read(&entry.text)?;
        let laid = Laid::new(ui, &shell, rect.width(), opened);
        let copied = if shell.output.is_empty() { shell.command } else { shell.output }.to_owned();
        let block = rect.with_max_y(rect.top() + laid.height());
        let painter = ui.painter().clone();
        theme::fill(&painter, block, 8.0, theme::code());
        let head = block.with_max_y(block.top() + laid.head());
        let mut round = egui::CornerRadius { nw: 8, ne: 8, ..egui::CornerRadius::ZERO };
        if laid.output.is_none() {
            round = egui::CornerRadius::same(8);
        }
        painter.rect_filled(head, round, tint(theme::text(), 0.05));
        look(theme::muted()).at(&painter, head.min + vec2(13.0, 6.5), "$");
        crate::markdown::text(ui, head.min + vec2(28.8, 6.5), &laid.command, &[], ui.scope_id().with(("shell", &id)));
        if let Some(status) = &laid.status {
            painter.galley(
                pos2(head.right() - 13.0 - status.size().x, head.top() + 6.5),
                status.clone(),
                theme::error_text(),
            );
        }
        if laid.cut {
            let at = pos2(head.left() + 28.8, head.bottom() - 24.0);
            let words =
                xs(theme::muted()).weight(500.0).lay(&painter, if opened { "Show less" } else { "Show more" }, 100.0);
            let more =
                ui.interact(Rect::from_min_size(at, words.size()), ui.scope_id().with(("more", &id)), Sense::click());
            painter.galley(at, words, theme::muted());
            if more.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.toggle(&id);
            }
        }
        if let Some(output) = &laid.output {
            painter.hline(block.x_range(), head.bottom(), egui::Stroke::new(1.0, theme::border()));
            let place = Rect::from_min_size(
                pos2(block.left() + 13.0, head.bottom() + 6.5),
                vec2(block.width() - 26.0, laid.output_height()),
            );
            let words = ui.scope_id().with(("said", &id));
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(place));
            egui::ScrollArea::vertical().id_salt(("output", &id)).auto_shrink(false).show(&mut inside, |ui| {
                let high = output.rows.len() as f32 * LINE;
                let (space, _) = ui.allocate_exact_size(vec2(place.width() - 1.0, high), Sense::hover());
                crate::markdown::text(ui, space.min, output, &[], words);
            });
        }
        Some((block.bottom(), copied))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_a_command_did() {
        let shell = |command, output, code| Some(Shell { command, output, code });
        let text = "I ran this command:\n\n```sh\nls\n```\n\nIt failed with exit code -2. Output:\n\n````text\n\na ``` b\nc\n````";
        assert_eq!(read(text), shell("ls", "a ``` b\nc", Some(-2)));
        let quiet = "I ran this command:\n\n```sh\na\nb\n```\n\nIt finished without output.";
        assert_eq!(read(quiet), shell("a\nb", "", Some(0)));
        let late = "I ran this command:\n\n```sh\na\n```\n\nIt was stopped after 10 minutes without output.";
        assert_eq!(read(late), shell("a", "", None));
        for text in ["I ran this command:", "I ran this command:\n\n```sh\na\n```\n\nIt finished.", "`", "ran\n\n```sh"]
        {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
