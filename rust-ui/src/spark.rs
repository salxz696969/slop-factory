//! The colors and the movement of work, in the manner of Claude Code in a terminal: a star that opens and closes beside
//! a word that changes, a light over that word, and lines in a color for each kind of work.

use crate::motion;
use crate::theme::{self, Icon, Type, icons, rgb};
use eframe::egui::{Color32, Painter, Pos2, Stroke, Ui, vec2};
use std::f32::consts::TAU;
use std::time::Duration;

/// The orange of Claude. Only the star and the word of its work have it, never a line of a tool.
pub const CLAUDE: Color32 = rgb(0xd97757);
/// The other agents have no color of their own.
pub fn other() -> Color32 {
    theme::info_text()
}
/// Code among the words of a reply.
pub fn code() -> Color32 {
    let color = rgb(0xb1b9f9);
    if crate::look::is_dark() { color } else { theme::readable(color, theme::hardest(), theme::FOR_WORDS) }
}
fn failed() -> Color32 {
    theme::error_text()
}

/// The color of a kind of work, by the icon of its line. Red and amber are left to what failed or stopped.
pub fn color_of(icon: Icon) -> Color32 {
    match icon {
        icons::TERMINAL => theme::seen(rgb(0xc4a7f5)),
        icons::SQUARE_PEN => theme::seen(rgb(0x9ddb9f)),
        icons::EYE => theme::seen(rgb(0x8fbdf5)),
        icons::SEARCH => theme::seen(rgb(0x7fd6d6)),
        icons::GLOBE => theme::seen(rgb(0xf2a7d3)),
        icons::BOT => theme::seen(rgb(0xc9dc8a)),
        icons::WRENCH => theme::seen(rgb(0xe6d595)),
        // Thoughts, replies and several kinds at once.
        _ => theme::seen(rgb(0xb4b9d6)),
    }
}

/// What the agent does, in a word that means nothing. Some come from Claude Code and some from a factory.
const WORDS: [&str; 60] = [
    "Assembling",
    "Baking",
    "Bolting",
    "Booping",
    "Brewing",
    "Buffing",
    "Cerebrating",
    "Channelling",
    "Churning",
    "Cogitating",
    "Concocting",
    "Conjuring",
    "Cooking",
    "Crafting",
    "Cranking",
    "Crunching",
    "Crystallizing",
    "Deliberating",
    "Distilling",
    "Doodling",
    "Fermenting",
    "Fiddling",
    "Finagling",
    "Forging",
    "Germinating",
    "Greasing",
    "Hammering",
    "Hatching",
    "Hustling",
    "Ideating",
    "Incubating",
    "Juggling",
    "Kneading",
    "Manifesting",
    "Marinating",
    "Meandering",
    "Moseying",
    "Mulling",
    "Noodling",
    "Percolating",
    "Perusing",
    "Pondering",
    "Puttering",
    "Puzzling",
    "Riffing",
    "Riveting",
    "Ruminating",
    "Scheming",
    "Schlepping",
    "Shucking",
    "Simmering",
    "Smelting",
    "Spelunking",
    "Stewing",
    "Sussing",
    "Synthesizing",
    "Tinkering",
    "Transmuting",
    "Welding",
    "Wrangling",
];

/// So long one word stays, in seconds.
const WORD_STAYS: i64 = 8;
/// One picture of the star.
const STEP: f64 = 0.10;

/// The color of the star and the word. It stays the same whatever the agent does.
pub fn accent(driver: &str) -> Color32 {
    if driver == "claudeAgent" { CLAUDE } else { other() }
}

/// The word of a run after so many seconds. Each run begins with another one.
pub fn word(run: &str, seconds: i64) -> &'static str {
    let first = run.bytes().fold(0_usize, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte.into()));
    let turn = usize::try_from(seconds.max(0) / WORD_STAYS).unwrap_or(0);
    // 7 shares no factor with 60, so all words come before one comes again.
    WORDS[(first % WORDS.len() + turn * 7) % WORDS.len()]
}

/// Formats live output tokens in the style of Claude Code (`↓ 420 tokens`, `↓ 1.4k tokens`).
pub fn tokens(count: i64) -> Option<String> {
    if count <= 0 {
        return None;
    }
    let formatted = match count {
        1 => "1 token".to_owned(),
        2..1_000 => format!("{count} tokens"),
        1_000..100_000 => format!("{:.1}k tokens", count as f64 / 1_000.0),
        100_000..1_000_000 => format!("{}k tokens", (count + 500) / 1_000),
        _ => format!("{:.1}M tokens", count as f64 / 1_000_000.0),
    };
    Some(format!("↓ {formatted}"))
}

/// The star of a picture: how many arms, how long they are and how thick.
const STARS: [(usize, f32, f32); 6] =
    [(0, 0.0, 0.0), (4, 0.62, 1.3), (8, 0.78, 1.1), (6, 0.9, 1.4), (6, 1.0, 1.8), (8, 1.0, 1.6)];

/// Which of them shows at this time. They go there and back.
fn picture(time: f64) -> usize {
    let round = 2 * (STARS.len() - 1);
    let step = (time.rem_euclid(STEP * round as f64) / STEP) as usize % round;
    step.min(round - step)
}

fn draw_star(painter: &Painter, center: Pos2, radius: f32, picture: usize, color: Color32) {
    let (arms, long, thick) = STARS[picture];
    let scale = (radius / 6.5).clamp(0.55, 1.5);
    let thick = thick * scale;
    if arms == 0 {
        painter.circle_filled(center, radius * 0.28, color);
        return;
    }
    // Gentle twist across frames so the bloom feels alive, like Claude Code's morphing asterisk.
    let twist = picture as f32 * 0.16;
    for arm in 0..arms {
        let angle = TAU * (arm as f32 / arms as f32 - 0.25) + twist;
        let end = center + vec2(angle.cos(), angle.sin()) * radius * long;
        painter.line_segment([center, end], Stroke::new(thick, color));
        painter.circle_filled(end, thick / 2.0, color);
    }
}

/// The star of work that is over.
pub fn star(painter: &Painter, center: Pos2, color: Color32) {
    draw_star(painter, center, 6.5, 4, color);
}

/// The star of work that goes on, at a chosen radius. It moves only while someone can see it.
pub fn moving_star_sized(ui: &Ui, center: Pos2, radius: f32, color: Color32) {
    let hidden = ui.input(|input| {
        let window = input.viewport();
        window.minimized == Some(true) || window.occluded == Some(true)
    });
    if hidden || motion::still(ui.ctx()) {
        draw_star(ui.painter(), center, radius, 4, color);
        return;
    }
    draw_star(ui.painter(), center, radius, picture(ui.input(|input| input.time)), color);
    ui.ctx().request_repaint_after(Duration::from_secs_f64(STEP));
}

/// The star of work that goes on. It moves only while someone can see it.
pub fn moving_star(ui: &Ui, center: Pos2, color: Color32) {
    moving_star_sized(ui, center, 6.5, color);
}

/// The word beside the star, with the light over it. Gives its width.
pub fn moving_word(ui: &Ui, at: Pos2, look: Type, words: &str) -> f32 {
    moving_word_within(ui, at, look, words, f32::INFINITY)
}

/// Like `moving_word`, clipped to a single line within `max_width`. Gives its width.
pub fn moving_word_within(ui: &Ui, at: Pos2, look: Type, words: &str, max_width: f32) -> f32 {
    let galley = look.lay(ui.painter(), words, max_width);
    ui.painter().galley(at, galley.clone(), look.color);
    if !motion::still(ui.ctx()) {
        crate::light::over(ui, at, &galley, theme::text());
    }
    galley.size().x
}

/// How something that an agent did came out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Runs,
    Done,
    Failed,
    Stopped,
}

impl End {
    pub fn of(status: &str, runs: bool) -> Self {
        match status {
            "failed" => End::Failed,
            "declined" | "interrupted" | "cancelled" | "stopped" => End::Stopped,
            _ if runs => End::Runs,
            _ => End::Done,
        }
    }

    pub fn color(self, accent: Color32) -> Color32 {
        match self {
            End::Runs | End::Done => accent,
            End::Failed => failed(),
            End::Stopped => theme::warning_text(),
        }
    }
}

/// A line of work in pieces, each with whether it stands out: what was done, and in a line for several calls how often.
pub fn pieces(line: &str, counts: bool) -> Vec<(&str, bool)> {
    let first = line.find(" · ").or_else(|| line.find(' ')).unwrap_or(line.len());
    let (head, mut rest) = line.split_at(first);
    let mut pieces = vec![(head, true)];
    while counts && !rest.is_empty() {
        let Some(start) = rest.find(|letter: char| letter.is_ascii_digit()) else { break };
        let (before, number) = rest.split_at(start);
        let end = number.find(|letter: char| !letter.is_ascii_digit()).unwrap_or(number.len());
        let (number, after) = number.split_at(end);
        pieces.extend([(before, false), (number, true)]);
        rest = after;
    }
    pieces.push((rest, false));
    pieces.retain(|(piece, _)| !piece.is_empty());
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_goes_through_all_words() {
        let seen: std::collections::HashSet<_> =
            (0..WORDS.len() as i64).map(|turn| word("r", turn * WORD_STAYS)).collect();
        assert_eq!(seen.len(), WORDS.len());
        assert_eq!(word("r", 0), word("r", WORD_STAYS - 1));
        assert_eq!(word("r", -5), word("r", 0));
    }

    #[test]
    fn tokens_format_like_claude_code() {
        assert_eq!(tokens(0), None);
        assert_eq!(tokens(-10), None);
        assert_eq!(tokens(1).as_deref(), Some("↓ 1 token"));
        assert_eq!(tokens(420).as_deref(), Some("↓ 420 tokens"));
        assert_eq!(tokens(1_420).as_deref(), Some("↓ 1.4k tokens"));
        assert_eq!(tokens(12_600).as_deref(), Some("↓ 12.6k tokens"));
        assert_eq!(tokens(125_400).as_deref(), Some("↓ 125k tokens"));
        assert_eq!(tokens(1_250_000).as_deref(), Some("↓ 1.2M tokens"));
    }

    #[test]
    fn each_kind_of_work_has_a_color_of_its_own() {
        let kinds = [
            icons::TERMINAL,
            icons::SQUARE_PEN,
            icons::EYE,
            icons::SEARCH,
            icons::GLOBE,
            icons::BOT,
            icons::WRENCH,
            icons::HAMMER,
        ];
        let colors: std::collections::HashSet<_> = kinds.into_iter().map(color_of).collect();
        assert_eq!(colors.len(), kinds.len());
        assert!(!colors.contains(&failed()) && !colors.contains(&theme::warning_text()) && !colors.contains(&CLAUDE));
    }

    #[test]
    fn the_star_opens_and_closes() {
        let pictures: Vec<_> = (0..12).map(|step| picture((f64::from(step) + 0.5) * STEP)).collect();
        assert_eq!(pictures, [0, 1, 2, 3, 4, 5, 4, 3, 2, 1, 0, 1]);
    }

    #[test]
    fn what_was_done_and_how_often_stands_out() {
        let bold = |line, counts| -> Vec<&str> {
            pieces(line, counts).into_iter().filter(|(_, bold)| *bold).map(|(piece, _)| piece).collect()
        };
        assert_eq!(bold("Ran 6 commands and read 12 files", true), ["Ran", "6", "12"]);
        assert_eq!(bold("Running · Read 3 files", false), ["Running"]);
        assert_eq!(bold("Edited app/a1.txt", false), ["Edited"]);
        assert_eq!(bold("Command", false), ["Command"]);
        let whole: String =
            pieces("Ran 6 commands and read 12 files", true).into_iter().map(|(piece, _)| piece).collect();
        assert_eq!(whole, "Ran 6 commands and read 12 files");
    }

    #[test]
    fn a_failure_is_red_also_when_it_still_counts_as_running() {
        assert_eq!(End::of("failed", true), End::Failed);
        assert_eq!(End::of("running", true), End::Runs);
        assert_eq!(End::of("completed", false), End::Done);
        assert_eq!(End::of("declined", false), End::Stopped);
    }
}
