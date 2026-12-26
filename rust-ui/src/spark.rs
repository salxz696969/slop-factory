//! The colors and the movement of work, in the manner of Claude Code in a terminal: a star that opens and closes beside
//! a word that changes, a light over that word, and signs in a color for each kind of work.

use crate::motion;
use crate::theme::{INFO_TEXT, Icon, TEXT, Type, WARNING_TEXT, icons, rgb, tint};
use eframe::egui::{Color32, Galley, Painter, Pos2, Stroke, Ui, text::LayoutJob, vec2};
use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::Duration;

/// The color of work as a whole, the same for every agent. The owner wants no orange here, as Claude has it.
pub const WORK: Color32 = INFO_TEXT;
/// Code among the words of a reply.
pub const CODE: Color32 = rgb(0xb1b9f9);
const FAILED: Color32 = rgb(0xff6b80);

/// The color of a kind of work, by the icon of its line. Red and amber are left to what failed or stopped.
pub fn color_of(icon: Icon) -> Color32 {
    match icon {
        icons::TERMINAL => rgb(0xa684ff),
        icons::SQUARE_PEN => rgb(0x05df72),
        icons::EYE => INFO_TEXT,
        icons::SEARCH => rgb(0x00d3f2),
        icons::GLOBE => rgb(0xed6aff),
        icons::BOT => rgb(0x9ae600),
        icons::WRENCH => rgb(0xffe45c),
        // Thoughts, replies and several kinds at once.
        _ => CODE,
    }
}

/// The colors that go through the word while an agent thinks with all it has: a rainbow without orange.
const RAINBOW: [Color32; 6] =
    [rgb(0xeb5f57), rgb(0xfac35f), rgb(0x91c882), rgb(0x82aadc), rgb(0x9b82c8), rgb(0xc882b4)];

/// What the agent does, in a word that means nothing. Some come from a factory.
const WORDS: [&str; 40] = [
    "Assembling",
    "Baking",
    "Bolting",
    "Brewing",
    "Buffing",
    "Cogitating",
    "Concocting",
    "Conjuring",
    "Cooking",
    "Crafting",
    "Cranking",
    "Crunching",
    "Doodling",
    "Fermenting",
    "Fiddling",
    "Finagling",
    "Forging",
    "Greasing",
    "Hammering",
    "Hatching",
    "Juggling",
    "Kneading",
    "Marinating",
    "Moseying",
    "Mulling",
    "Noodling",
    "Percolating",
    "Pondering",
    "Puzzling",
    "Riveting",
    "Ruminating",
    "Scheming",
    "Shucking",
    "Simmering",
    "Smelting",
    "Stewing",
    "Tinkering",
    "Welding",
    "Whirring",
    "Wrangling",
];

/// So long one word stays, in seconds.
const WORD_STAYS: i64 = 24;
/// One picture of the star.
const STEP: f64 = 0.12;
/// A sign of something that runs is there for so long, and dim for as long.
const BLINK: f64 = 0.6;

/// The word of a run after so many seconds. Each run begins with another one.
pub fn word(run: &str, seconds: i64) -> &'static str {
    let first = run.bytes().fold(0_usize, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte.into()));
    let turn = usize::try_from(seconds.max(0) / WORD_STAYS).unwrap_or(0);
    // 7 shares no factor with 40, so all words come before one comes again.
    WORDS[(first % WORDS.len() + turn * 7) % WORDS.len()]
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
    if arms == 0 {
        painter.circle_filled(center, radius * 0.24, color);
        return;
    }
    for arm in 0..arms {
        let angle = TAU * (arm as f32 / arms as f32 - 0.25);
        let end = center + vec2(angle.cos(), angle.sin()) * radius * long;
        painter.line_segment([center, end], Stroke::new(thick, color));
        painter.circle_filled(end, thick / 2.0, color);
    }
}

/// The star of work that is over.
pub fn star(painter: &Painter, center: Pos2, color: Color32) {
    draw_star(painter, center, 6.5, 4, color);
}

/// The star of work that goes on. It moves only while someone can see it.
pub fn moving_star(ui: &Ui, center: Pos2, color: Color32) {
    if motion::still(ui.ctx()) {
        return star(ui.painter(), center, color);
    }
    draw_star(ui.painter(), center, 6.5, picture(ui.input(|input| input.time)), color);
    ui.ctx().request_repaint_after(Duration::from_secs_f64(STEP));
}

/// The word beside the star, with the light over it, or in all colors. Gives its width.
pub fn moving_word(ui: &Ui, at: Pos2, look: Type, words: &str, accent: Color32, rainbow: bool) -> f32 {
    let still = motion::still(ui.ctx());
    let time = if still { 0.0 } else { ui.input(|input| input.time) };
    let galley: Arc<Galley> = if rainbow {
        let mut job = LayoutJob::default();
        let shift = (time / STEP) as usize;
        for (place, letter) in words.chars().enumerate() {
            // From the left to the right, one letter with each picture.
            let color = RAINBOW[(place + RAINBOW.len() - shift % RAINBOW.len()) % RAINBOW.len()];
            job.append(letter.encode_utf8(&mut [0; 4]), 0.0, Type { color, ..look }.format());
        }
        ui.painter().layout_job(job)
    } else {
        Type { color: accent, ..look }.lay(ui.painter(), words, f32::INFINITY)
    };
    ui.painter().galley(at, galley.clone(), accent);
    if !still && rainbow {
        ui.ctx().request_repaint_after(Duration::from_secs_f64(STEP));
    } else if !still {
        crate::light::over(ui, at, &galley, TEXT);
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
            End::Failed => FAILED,
            End::Stopped => WARNING_TEXT,
        }
    }

    /// The color of its sign now: what runs blinks.
    pub fn sign(self, ui: &Ui, accent: Color32) -> Color32 {
        let color = self.color(accent);
        if self != End::Runs || motion::still(ui.ctx()) {
            return color;
        }
        let time = ui.input(|input| input.time).rem_euclid(2.0 * BLINK);
        ui.ctx().request_repaint_after(Duration::from_secs_f64(BLINK - time % BLINK));
        if time < BLINK { color } else { tint(color, 0.25) }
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
        let seen: std::collections::HashSet<_> = (0..40).map(|turn| word("r", turn * WORD_STAYS)).collect();
        assert_eq!(seen.len(), WORDS.len());
        assert_eq!(word("r", 0), word("r", WORD_STAYS - 1));
        assert_eq!(word("r", -5), word("r", 0));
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
        assert!(!colors.contains(&FAILED) && !colors.contains(&WARNING_TEXT));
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
