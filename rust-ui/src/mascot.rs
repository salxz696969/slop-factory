//! Stack, the small factory of the logo, and what a place shows while it has nothing else to show: nothing here
//! yet, nothing found, something went wrong, still loading. All of it is drawn here, in the blue of the logo in every theme.

use crate::look;
use crate::motion;
use crate::theme::{self, mix, rgb, sm, tint};
use eframe::egui::{self, Color32, Id, Painter, Pos2, Rect, Ui, Vec2, pos2, vec2};
use std::time::Duration;

/// What Stack does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scene {
    Hello,
    /// Nothing is here yet.
    Sleep,
    Search,
    Work,
    Oops,
    Offline,
    Done,
    Folder,
    Lock,
    Chart,
    Idea,
}

#[cfg(test)]
pub const ALL: [Scene; 11] = [
    Scene::Hello,
    Scene::Sleep,
    Scene::Search,
    Scene::Work,
    Scene::Oops,
    Scene::Offline,
    Scene::Done,
    Scene::Folder,
    Scene::Lock,
    Scene::Chart,
    Scene::Idea,
];

/// The parts of a picture that lie over each other. What is behind or before the body comes by its place in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    Shadow,
    Back(usize),
    Body,
    Eyes,
    Shut,
    Front(usize),
}

/// How a part moves, in the measures of the drawing. At rest it lies as it was drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Move {
    /// The shoulder or the foot that it turns around.
    around: Vec2,
    /// How far it turns to each side, in degrees.
    turns: f32,
    /// How far it goes to each side.
    goes: Vec2,
    /// Swings in a second.
    pace: f32,
    /// How much later than the others it swings, in swings.
    late: f32,
    /// It comes and goes in light.
    twinkles: bool,
    /// It goes up and fades, over and over.
    rises: bool,
    /// It stands on the ground and does not breathe with the body.
    stands: bool,
}

const REST: Move = Move {
    around: vec2(120.0, 150.0),
    turns: 0.0,
    goes: Vec2::ZERO,
    pace: 0.35,
    late: 0.0,
    twinkles: false,
    rises: false,
    stands: false,
};
const GROUND: Move = Move { stands: true, ..REST };
/// An arm turns in its shoulder, which the body covers, so it never comes off.
const LEFT: Move = Move { around: vec2(80.0, 150.0), turns: 3.0, ..REST };
const RIGHT: Move = Move { around: vec2(162.0, 150.0), turns: 3.0, late: 0.2, ..REST };
const TWINKLE: Move = Move { twinkles: true, pace: 0.8, ..REST };

type Piece = (String, Move);

/// What lies behind the body, the face without its eyes, and what lies before it.
struct Drawn {
    back: Vec<Piece>,
    face: &'static str,
    front: Vec<Piece>,
}

const SIDE: f32 = 240.0;
/// How wide and high the drawings are. They begin 6 to the left.
const WIDE: f32 = 252.0;

/// A small factory, with the outline of the logo: a roof like a saw, the tall chimney and a short pipe beside it. The
/// arms begin behind it, so that they belong to it.
const BODY: &str = r##"<rect x="78" y="184" width="27" height="19" rx="8" fill="{D}" stroke="{K}" stroke-width="7"/><rect x="137" y="184" width="27" height="19" rx="8" fill="{D}" stroke="{K}" stroke-width="7"/>
<path d="M61 184V75L88 94V75L115 94V75L133 87V38H158V84C158 91 166 91 166 84V77C166 66 181 66 181 77V184Q181 192 173 192H69Q61 192 61 184Z" fill="{B}" stroke="{K}" stroke-width="7" stroke-linejoin="round"/>
<path d="M177.500 84V184Q177.500 188.500 173 188.500H69Q64.500 188.500 64.500 184V178C100 182 146 180 160 162C171 147 170 116 177.500 84Z" fill="{D}"/>
<rect x="136.500" y="52" width="18" height="11" fill="{H}"/><rect x="128" y="29" width="35" height="14" rx="6" fill="{S}" stroke="{K}" stroke-width="7"/>
<path d="M69 122V91" fill="none" stroke="{W}" stroke-opacity=".7" stroke-width="6" stroke-linecap="round"/>
<g fill="{H}"><rect x="75" y="163" width="15" height="13" rx="3.500"/><rect x="96" y="163" width="15" height="13" rx="3.500"/><rect x="131" y="163" width="15" height="13" rx="3.500"/></g>"##;

/// Two clouds out of the chimney.
const SMOKE: [&str; 2] = [
    r##"<circle cx="147" cy="16" r="8" fill="{S}" fill-opacity=".9"/>"##,
    r##"<circle cx="158" cy="11" r="6" fill="{S}" fill-opacity=".7"/>"##,
];

const EYES: &str = r##"<ellipse cx="103" cy="118" rx="8" ry="11" fill="{K}"/><ellipse cx="139" cy="118" rx="8" ry="11" fill="{K}"/>
<circle cx="106" cy="113" r="3.2" fill="{W}"/><circle cx="142" cy="113" r="3.2" fill="{W}"/>"##;

const SHUT: &str = r##"<path d="M94 119Q103 126 112 119M130 119Q139 126 148 119" fill="none" stroke="{K}" stroke-width="6" stroke-linecap="round"/>"##;

const CHEEKS: &str = r##"<ellipse cx="89" cy="136" rx="8" ry="5" fill="{R}" fill-opacity=".55"/><ellipse cx="153" cy="136" rx="8" ry="5" fill="{R}" fill-opacity=".55"/>"##;

const SMILE: &str = r##"<path d="M112 134Q121 147 130 134Z" fill="{K}" stroke="{K}" stroke-width="5" stroke-linejoin="round"/><path d="M117 140Q121 136 125 140L121 143Z" fill="{R}"/>"##;

const ARM: &str = r##"fill="{B}" stroke="{K}" stroke-width="7" stroke-linejoin="round""##;

fn arm(path: &str) -> String {
    format!(r##"<path d="{path}" {ARM}/>"##)
}

fn scene(of: Scene) -> Drawn {
    // The arms that hang down a little.
    let left = || (arm("M76 136C58 140 44 150 40 162C37 173 50 178 57 169C62 161 74 158 84 158Z"), LEFT);
    let right = || (arm("M164 136C182 140 196 150 200 162C203 173 190 178 183 169C178 161 166 158 156 158Z"), RIGHT);
    let one = |drawing: &str, moves: Move| (drawing.to_owned(), moves);
    let drawn = |mut back: Vec<Piece>, face: &'static str, front: Vec<Piece>| {
        // It rests while it sleeps and without power.
        if !matches!(of, Scene::Sleep | Scene::Offline) {
            for (cloud, late) in SMOKE.into_iter().zip([0.0, 0.45]) {
                back.push((cloud.into(), Move { rises: true, goes: vec2(6.0, -14.0), pace: 0.3, late, ..REST }));
            }
        }
        Drawn { back, face, front }
    };
    match of {
        Scene::Hello => {
            let waves = Move { turns: 10.0, pace: 1.1, ..RIGHT };
            let lines = Move { around: waves.around, turns: 10.0, late: RIGHT.late, pace: 1.1, ..TWINKLE };
            drawn(
                vec![
                    left(),
                    (arm("M160 140C182 136 196 118 200 98C203 84 220 88 219 102C216 130 196 156 164 162Z"), waves),
                    one(
                        r##"<path d="M222 74L229 64M232 90L243 87M208 72L207 60" stroke="{H}" stroke-width="6" stroke-linecap="round"/>"##,
                        lines,
                    ),
                ],
                SMILE,
                vec![],
            )
        }
        Scene::Sleep => {
            let floats = Move { rises: true, goes: vec2(10.0, -20.0), ..REST };
            drawn(
                vec![
                    left(),
                    right(),
                    one(
                        r##"<path d="M192 78H206L192 94H206" fill="none" stroke="{A}" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/>"##,
                        floats,
                    ),
                    one(
                        r##"<path d="M210 44H231L210 66H231" fill="none" stroke="{A}" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>"##,
                        Move { late: 0.5, ..floats },
                    ),
                ],
                r##"<ellipse cx="121" cy="138" rx="5" ry="6" fill="{K}"/>"##,
                vec![],
            )
        }
        Scene::Search => {
            let looks = Move { around: vec2(162.0, 186.0), turns: 3.5, pace: 0.45, ..REST };
            drawn(
                vec![left()],
                r##"<path d="M106 142Q113 136 120 142" fill="none" stroke="{K}" stroke-width="6" stroke-linecap="round"/>"##,
                vec![one(
                    r##"<path d="M160 146L184 176" stroke="{K}" stroke-width="19" stroke-linecap="round"/><path d="M162 148L183 175" stroke="{H}" stroke-width="8" stroke-linecap="round"/>
<path d="M160 180C172 172 180 166 190 158C200 152 209 163 201 172C194 181 182 187 170 188Z" fill="{B}"/><path d="M178 167C183 164 187 161 190 158C200 152 209 163 201 172C196 178 189 183 181 185" fill="none" stroke="{K}" stroke-width="7" stroke-linecap="round"/>
<circle cx="143" cy="120" r="27" fill="{W}" stroke="{K}" stroke-width="8"/><circle cx="143" cy="120" r="21" fill="{A}" fill-opacity=".28"/>
<ellipse cx="143" cy="121" rx="11" ry="14" fill="{K}"/><circle cx="147" cy="114" r="4.4" fill="{W}"/>
<path d="M126 113C128 106 133 102 138 100" fill="none" stroke="{W}" stroke-width="5" stroke-linecap="round"/>"##,
                    looks,
                )],
            )
        }
        Scene::Work => {
            let hammers = Move { turns: 9.0, pace: 1.3, ..RIGHT };
            let tool = r##"<path d="M206 118L212 66" stroke="{K}" stroke-width="15" stroke-linecap="round"/><path d="M206 116L212 70" stroke="{T}" stroke-width="5" stroke-linecap="round"/>
<path d="M194 70C188 54 198 40 212 40L208 56L218 62L230 52C234 66 224 80 208 78Z" fill="{G}" stroke="{K}" stroke-width="6" stroke-linejoin="round"/>"##;
            drawn(
                vec![
                    left(),
                    (
                        arm("M160 140C180 138 192 126 196 112C200 100 215 105 213 118C209 140 192 158 164 162Z") + tool,
                        hammers,
                    ),
                ],
                SMILE,
                vec![one(
                    r##"<path d="M22 197H218" stroke="{K}" stroke-width="15" stroke-linecap="round"/><path d="M24 196H216" stroke="{G}" stroke-width="5" stroke-linecap="round"/>
<g fill="{W}" stroke="{K}" stroke-width="6" stroke-linejoin="round"><rect x="26" y="166" width="30" height="26" rx="5"/></g><path d="M41 168V178" stroke="{H}" stroke-width="7"/>"##,
                    GROUND,
                )],
            )
        }
        Scene::Oops => drawn(
            vec![
                left(),
                right(),
                one(
                    r##"<path d="M36 100L24 92M34 118H20M196 90L208 80M204 108L219 106" stroke="{R}" stroke-width="6" stroke-linecap="round"/>"##,
                    TWINKLE,
                ),
            ],
            r##"<path d="M94 110L110 126M110 110L94 126M131 110L147 126M147 110L131 126" stroke="{K}" stroke-width="6.5" stroke-linecap="round"/>
<path d="M105 145C109 138 114 138 118 143C122 148 127 148 132 141" fill="none" stroke="{K}" stroke-width="6" stroke-linecap="round"/>"##,
            vec![
                one(
                    r##"<g transform="rotate(24 160 84)"><rect x="140" y="78" width="38" height="15" rx="7.5" fill="{P}" stroke="{K}" stroke-width="5"/><path d="M155 82V89M163 82V89" stroke="{K}" stroke-width="3" stroke-linecap="round"/></g>"##,
                    REST,
                ),
                one(
                    r##"<path d="M170 208L184 180L198 208Z" fill="{H}" stroke="{K}" stroke-width="6" stroke-linejoin="round"/><path d="M184 190V198" stroke="{K}" stroke-width="5" stroke-linecap="round"/><circle cx="184" cy="203.5" r="2.4" fill="{K}"/>"##,
                    GROUND,
                ),
            ],
        ),
        Scene::Offline => {
            let pulls = Move { goes: vec2(-3.0, 0.0), pace: 0.6, ..REST };
            drawn(
                vec![],
                r##"<path d="M112 143Q121 135 130 143" fill="none" stroke="{K}" stroke-width="6" stroke-linecap="round"/>"##,
                vec![
                    one(
                        r##"<path d="M54 172C30 176 14 188 6 204" fill="none" stroke="{K}" stroke-width="13" stroke-linecap="round"/><path d="M54 172C30 176 14 188 6 204" fill="none" stroke="{T}" stroke-width="4.5" stroke-linecap="round"/><path d="M92 160H104M92 174H104" stroke="{K}" stroke-width="7" stroke-linecap="round"/><rect x="62" y="150" width="32" height="34" rx="9" fill="{H}" stroke="{K}" stroke-width="7"/><path d="M58 140C48 150 46 164 56 174C64 181 74 172 68 163C64 157 70 152 78 150Z" fill="{B}" stroke="{K}" stroke-width="6" stroke-linejoin="round"/>"##,
                        pulls,
                    ),
                    one(
                        r##"<path d="M186 172C210 176 226 188 234 204" fill="none" stroke="{K}" stroke-width="13" stroke-linecap="round"/><path d="M186 172C210 176 226 188 234 204" fill="none" stroke="{T}" stroke-width="4.5" stroke-linecap="round"/><rect x="134" y="150" width="40" height="34" rx="9" fill="{H}" stroke="{K}" stroke-width="7"/><path d="M141 160H150M141 174H150" stroke="{K}" stroke-width="6" stroke-linecap="round"/><path d="M182 140C194 150 198 164 188 174C180 181 169 172 174 163C178 157 172 152 164 150Z" fill="{B}" stroke="{K}" stroke-width="6" stroke-linejoin="round"/>"##,
                        Move { goes: vec2(3.0, 0.0), ..pulls },
                    ),
                    one(
                        r##"<path d="M119 152V146M119 188V182M112 167H109M126 167H129" stroke="{R}" stroke-width="5" stroke-linecap="round"/>"##,
                        TWINKLE,
                    ),
                ],
            )
        }
        Scene::Done => {
            let cheers = Move { turns: 8.0, pace: 1.2, ..REST };
            let falls = Move { goes: vec2(0.0, 5.0), pace: 0.7, ..TWINKLE };
            drawn(
                vec![
                    (
                        arm("M80 140C58 136 44 118 40 98C37 84 20 88 21 102C24 130 44 156 76 162Z"),
                        Move { around: LEFT.around, ..cheers },
                    ),
                    (
                        arm("M160 140C182 136 196 118 200 98C203 84 220 88 219 102C216 130 196 156 164 162Z"),
                        Move { around: RIGHT.around, late: 0.5, ..cheers },
                    ),
                    one(
                        r##"<g stroke-width="7" stroke-linecap="round"><path d="M44 58L52 66" stroke="{A}"/><path d="M196 52L188 62" stroke="{R}"/><path d="M66 30L70 40" stroke="{H}"/><path d="M178 24L174 34" stroke="{B}"/></g>"##,
                        falls,
                    ),
                    one(
                        r##"<circle cx="26" cy="66" r="5" fill="{H}"/><circle cx="216" cy="68" r="5" fill="{A}"/><rect x="204" y="34" width="10" height="10" rx="2" transform="rotate(20 209 39)" fill="{P}"/><rect x="28" y="38" width="10" height="10" rx="2" transform="rotate(-18 33 43)" fill="{R}"/>"##,
                        Move { late: 0.5, ..falls },
                    ),
                ],
                SMILE,
                vec![],
            )
        }
        Scene::Folder => {
            let lifts = Move { goes: vec2(0.0, 2.5), pace: 0.4, ..REST };
            drawn(
                vec![],
                SMILE,
                vec![one(
                    r##"<path d="M70 160C70 155 73 152 78 152H98L107 160H164C169 160 172 163 172 168V200C172 205 169 208 164 208H78C73 208 70 205 70 200Z" fill="{H}" stroke="{K}" stroke-width="7" stroke-linejoin="round"/>
<path d="M74 176H168V200C168 202 166 204 164 204H78C76 204 74 202 74 200Z" fill="{W}" fill-opacity=".35"/><path d="M121 180V198M112 189H130" stroke="{K}" stroke-width="6" stroke-linecap="round"/>
<path d="M58 146C46 156 46 172 58 180C68 186 82 186 82 177C82 169 70 170 68 164C67 158 74 154 80 152Z" fill="{B}" stroke="{K}" stroke-width="6" stroke-linejoin="round"/><path d="M182 146C196 156 196 172 184 180C174 186 160 186 160 177C160 169 172 170 174 164C175 158 168 154 162 152Z" fill="{B}" stroke="{K}" stroke-width="6" stroke-linejoin="round"/>"##,
                    lifts,
                )],
            )
        }
        Scene::Lock => {
            let turns = Move { turns: 4.0, pace: 0.6, ..RIGHT };
            drawn(
                vec![left()],
                SMILE,
                vec![one(
                    r##"<path d="M160 138C184 138 196 140 206 146C216 152 210 166 199 162C188 158 178 160 160 164Z" fill="{B}"/><path d="M168 138C186 138 196 140 206 146C216 152 210 166 199 162C188 158 180 160 168 163" fill="none" stroke="{K}" stroke-width="7" stroke-linecap="round"/>
<g transform="rotate(-28 200 120)"><path d="M200 118V176H213M200 160H210" fill="none" stroke="{K}" stroke-width="17" stroke-linejoin="round" stroke-linecap="round"/><path d="M200 118V176H213M200 160H210" fill="none" stroke="{H}" stroke-width="6.5" stroke-linejoin="round" stroke-linecap="round"/>
<circle cx="200" cy="100" r="22" fill="{H}" stroke="{K}" stroke-width="7"/><circle cx="200" cy="96" r="7" fill="{K}"/></g>
<path d="M190 148C198 142 210 146 211 154C212 163 202 167 195 163Z" fill="{B}" stroke="{K}" stroke-width="6" stroke-linejoin="round"/>"##,
                    turns,
                )],
            )
        }
        Scene::Chart => {
            let shows = Move { turns: 2.0, pace: 0.4, ..RIGHT };
            drawn(
                vec![
                    left(),
                    one(
                        r##"<path d="M202 120V204" stroke="{K}" stroke-width="15" stroke-linecap="round"/><path d="M202 122V202" stroke="{T}" stroke-width="5" stroke-linecap="round"/>"##,
                        shows,
                    ),
                ],
                SMILE,
                vec![one(
                    r##"<rect x="166" y="48" width="70" height="62" rx="11" fill="{W}" stroke="{K}" stroke-width="7"/><g stroke-width="10" stroke-linecap="round"><path d="M183 94V88" stroke="{A}"/><path d="M201 94V76" stroke="{H}"/><path d="M219 94V65" stroke="{R}"/></g>
<path d="M156 142C178 138 192 138 202 142C212 148 208 162 197 160C186 158 176 160 156 164Z" fill="{B}"/><path d="M168 140C182 138 194 138 202 142C212 148 208 162 197 160C186 158 178 160 168 162" fill="none" stroke="{K}" stroke-width="7" stroke-linecap="round"/>"##,
                    shows,
                )],
            )
        }
        Scene::Idea => {
            let lifts = Move { turns: 4.0, pace: 0.5, ..RIGHT };
            let bulb = r##"<path d="M202 28C185 28 176 41 177 54C178 65 188 70 190 82H214C216 70 226 65 227 54C228 41 219 28 202 28Z" fill="{H}" stroke="{K}" stroke-width="7" stroke-linejoin="round"/><path d="M188 50C189 44 193 40 198 39" fill="none" stroke="{W}" stroke-width="5" stroke-linecap="round"/><rect x="189" y="82" width="26" height="15" rx="6" fill="{G}" stroke="{K}" stroke-width="6"/>"##;
            let light = Move { around: lifts.around, turns: 4.0, late: RIGHT.late, pace: 0.5, ..TWINKLE };
            drawn(
                vec![
                    left(),
                    (
                        arm("M160 140C180 138 190 126 194 112C198 100 213 105 211 118C207 140 192 158 164 162Z") + bulb,
                        lifts,
                    ),
                    one(
                        r##"<path d="M172 38L165 31M202 18V8M232 38L239 31" stroke="{H}" stroke-width="6" stroke-linecap="round"/>"##,
                        light,
                    ),
                ],
                SMILE,
                vec![],
            )
        }
    }
}

fn drawing(of: Scene, part: Part) -> String {
    let piece = |list: Vec<Piece>, at: usize| list.into_iter().nth(at).map_or(String::new(), |piece| piece.0);
    match part {
        Part::Shadow => r##"<ellipse cx="120" cy="206" rx="78" ry="9" fill="{K}" fill-opacity=".18"/>"##.into(),
        Part::Back(at) => piece(scene(of).back, at),
        Part::Front(at) => piece(scene(of).front, at),
        Part::Body => format!("{BODY}{CHEEKS}{}", scene(of).face),
        // Behind the glass there is a large eye, and the other one looks along.
        Part::Eyes | Part::Shut if of == Scene::Search => {
            r##"<ellipse cx="99" cy="118" rx="7" ry="10" fill="{K}"/><circle cx="102" cy="113" r="3" fill="{W}"/>"##
                .into()
        }
        Part::Eyes | Part::Shut if of == Scene::Oops => String::new(),
        Part::Eyes if of != Scene::Sleep => EYES.into(),
        _ => SHUT.into(),
    }
}

/// The colors by the letter that the drawings have for them.
fn colors() -> [(char, Color32); 11] {
    let blue = rgb(crate::look::LOGO);
    let night = rgb(0x10203c);
    [
        ('B', blue),
        ('D', mix(blue, 0.76, night)),
        ('H', rgb(0xffcf4a)),
        ('K', night),
        ('W', Color32::WHITE),
        ('A', rgb(0xa99bff)),
        ('R', rgb(0xff7b86)),
        ('P', rgb(0xffd9b8)),
        ('T', rgb(0xc9d3e6)),
        ('G', rgb(0x9aa9c4)),
        ('S', mix(blue, 0.5, Color32::WHITE)),
    ]
}

fn image(of: Scene, part: Part, pixels: u32) -> Option<egui::ColorImage> {
    let mut drawing = drawing(of, part);
    for (letter, color) in colors() {
        let hex = format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
        drawing = drawing.replace(&format!("{{{letter}}}"), &hex);
    }
    crate::file_icons::render_svg("-6 0 252 252", &drawing, pixels)
}

/// Where a part is at a moment: how far it turns, how far it goes, and how much of it is seen.
fn moved(moves: Move, time: f64, lively: f32) -> (f32, Vec2, f32) {
    use std::f32::consts::TAU;
    let turn = (time * f64::from(moves.pace) - f64::from(moves.late)).rem_euclid(1.0) as f32;
    if moves.rises {
        let seen = (turn * TAU / 2.0).sin();
        return (0.0, moves.goes * (turn - 0.5) * lively, 1.0 - lively * (1.0 - seen));
    }
    let wave = (turn * TAU).sin() * lively;
    let seen = if moves.twinkles { 1.0 - lively * 0.35 * (1.0 - (turn * TAU * 2.0).cos()) } else { 1.0 };
    (moves.turns.to_radians() * wave, moves.goes * wave, seen)
}

/// How the whole body moves: how much wider and higher it is, how far it leans, and how high it hops.
fn breath(of: Scene, time: f64, lively: f32) -> (Vec2, f32, f32) {
    let wave = |pace: f64| ((time * pace).rem_euclid(1.0) as f32 * std::f32::consts::TAU).sin() * lively;
    let (pace, deep) = if of == Scene::Sleep { (0.28, 0.03) } else { (0.45, 0.016) };
    let deep = deep * wave(pace);
    let leans = if of == Scene::Oops { 1.6 * wave(0.7) } else { 0.0 };
    let hop = match of {
        Scene::Done => 6.0 * wave(0.6).abs(),
        Scene::Work => 2.5 * wave(1.3).abs(),
        _ => 0.0,
    };
    (vec2(1.0 - deep * 0.7, 1.0 + deep), leans.to_radians(), hop)
}

fn texture(ctx: &egui::Context, side: f32, of: Scene, part: Part) -> Option<egui::TextureHandle> {
    let pixels = (side * ctx.pixels_per_point()).round().max(1.0) as u32;
    let id = Id::unique(("mascot", of, part));
    // One picture of each part is kept, in the size and the look of now.
    let now = (pixels, look::worn());
    let known: Option<((u32, u64), Option<egui::TextureHandle>)> = ctx.data(|data| data.get_temp(id));
    known.filter(|(made, _)| *made == now).map(|(_, texture)| texture).unwrap_or_else(|| {
        let made = image(of, part, pixels).map(|image| ctx.load_texture("mascot", image, egui::TextureOptions::LINEAR));
        ctx.data_mut(|data| data.insert_temp(id, (now, made.clone())));
        made
    })
}

/// Lays a part down with each corner where `place` puts that point of the drawing.
fn draw(painter: &Painter, side: f32, of: Scene, part: Part, shown: f32, place: impl Fn(Vec2) -> Pos2) {
    let Some(texture) = texture(painter.ctx(), side, of, part) else { return };
    let mut mesh = egui::Mesh::with_texture(texture.id());
    let color = tint(Color32::WHITE, shown);
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        let pos = place(vec2(x * WIDE - 6.0, y * WIDE));
        mesh.vertices.push(egui::epaint::Vertex { pos, uv: pos2(x, y), color });
    }
    mesh.indices.extend([0, 1, 2, 0, 2, 3]);
    painter.add(mesh);
}

/// Stack moves for so many seconds after coming, and after the mouse or a key moved. Then the window rests, as it
/// draws only when something happens.
const LIVELY: f64 = 8.0;
/// Smaller than this Stack is a mark and not a picture, and holds still.
const MARK: f32 = 70.0;
const BLINK: f64 = 0.12;

/// Whether the eyes are shut now. They shut every few seconds, and at times twice.
fn blinks(time: f64) -> bool {
    let time = time.rem_euclid(7.4);
    [1.4, 4.2, 4.5].into_iter().any(|start| (start..start + BLINK).contains(&time))
}

#[derive(Clone, Copy)]
struct Life {
    since: f64,
    last: f64,
    /// The last time somebody was there.
    stirred: f64,
    /// How much it moves, from 0 to 1.
    lively: f32,
}

impl Life {
    fn new(time: f64) -> Self {
        Life { since: time, last: time, stirred: time, lively: 0.0 }
    }

    /// The next picture, and whether one has to come after it.
    fn step(&mut self, time: f64, somebody: bool) -> bool {
        // It was away for a while, and comes again.
        if time - self.last > 12.0 && !somebody {
            *self = Life::new(time);
        }
        if somebody {
            self.stirred = time;
        }
        let awake = time - self.stirred < LIVELY;
        // The window may have rested since the last picture.
        let passed = (time - self.last).clamp(0.0, 0.05) as f32 / 0.8;
        self.lively = if awake { (self.lively + passed).min(1.0) } else { (self.lively - passed).max(0.0) };
        self.last = time;
        awake || self.lively > 0.0
    }
}

/// Stack with the feet in the middle of the lower edge of a square of `side`.
pub fn paint(ui: &Ui, center: Pos2, side: f32, of: Scene) {
    let ctx = ui.ctx();
    let id = ui.scope_id().with(("mascot", of));
    let shown = motion::shows(ctx, id.with("shown"), true, motion::PAGE);
    let (time, somebody) =
        ui.input(|input| (input.time, input.pointer.is_moving() || !input.events.is_empty() && input.focused));
    let mut life = ui.data(|data| data.get_temp::<Life>(id)).unwrap_or(Life::new(time));
    let moves = side >= MARK && !motion::still(ctx);
    if moves && life.step(time, somebody) {
        ctx.request_repaint_after(Duration::from_millis(33));
    }
    ui.data_mut(|data| data.insert_temp(id, life));
    let (time, lively) =
        (time - life.since, if moves { life.lively * life.lively * (3.0 - 2.0 * life.lively) } else { 0.0 });
    let dots = ctx.pixels_per_point();
    let corner = center - Vec2::splat(side / 2.0) + vec2(0.0, 10.0 * (1.0 - shown));
    let corner = ((corner.to_vec2() * dots).round() / dots).to_pos2();
    let scale = side / WIDE;
    let on_screen = |at: Vec2| corner + (at + vec2(6.0, 0.0)) * scale;
    let (wide, leans, hop) = breath(of, time, lively);
    // Everything that belongs to the body follows it from the feet up.
    let feet = vec2(120.0, 196.0);
    let lean = egui::emath::Rot2::from_angle(leans);
    let body = |at: Vec2| on_screen(feet + lean * ((at - feet) * wide) - vec2(0.0, hop));
    let painter = ui.painter();
    let piece = |part: Part, moves: Move| {
        let (turn, goes, seen) = moved(moves, time, lively);
        let turn = egui::emath::Rot2::from_angle(turn);
        let own = |at: Vec2| moves.around + turn * (at - moves.around) + goes;
        draw(painter, side, of, part, shown * seen, |at| if moves.stands { on_screen(own(at)) } else { body(own(at)) });
    };
    let Drawn { back, front, .. } = scene(of);
    piece(Part::Shadow, GROUND);
    for (at, (_, moves)) in back.iter().enumerate() {
        piece(Part::Back(at), *moves);
    }
    piece(Part::Body, REST);
    piece(if lively > 0.0 && blinks(time) { Part::Shut } else { Part::Eyes }, REST);
    for (at, (_, moves)) in front.iter().enumerate() {
        piece(Part::Front(at), *moves);
    }
}

/// How large Stack can be above words that are `words` high, or nothing where there is no room.
fn side_in(area: Rect, words: f32) -> f32 {
    if !look::current().mascot {
        return 0.0;
    }
    let side = (area.height() - words - 28.0).min(area.width() * 0.6).min(SIDE * 0.72);
    if side < 76.0 { 0.0 } else { side.round() }
}

/// What a place shows in its middle while it has nothing else: Stack, a title and a line about it. Gives where that
/// ends.
pub fn state(ui: &Ui, area: Rect, of: Scene, title: &str, line: &str) -> f32 {
    let painter = ui.painter();
    let wide = (area.width() - 32.0).clamp(80.0, 380.0);
    let small = area.width() < 300.0 || area.height() < 200.0;
    let look = if small {
        sm(theme::text()).weight(700.0)
    } else {
        theme::title(theme::text()).size(20.0, 27.0).weight(820.0)
    };
    let centered = |look: theme::Type, words: &str| {
        let mut job = egui::text::LayoutJob::single_section(words.to_owned(), look.format());
        job.wrap.max_width = wide;
        job.halign = egui::Align::Center;
        painter.layout_job(job)
    };
    let title = centered(look, title);
    // What went wrong can be selected, to look for it elsewhere.
    let wrong = matches!(of, Scene::Oops | Scene::Offline);
    let look = sm(theme::muted());
    let line = (!line.is_empty()).then(|| (centered(look, line), line.to_owned()));
    let words = title.size().y + line.as_ref().map_or(0.0, |(line, _)| line.size().y + 6.0);
    let side = side_in(area, words);
    let mut top = (area.center().y - (side + words) / 2.0).max(area.top() + 4.0);
    if side > 0.0 {
        paint(ui, pos2(area.center().x, top + side / 2.0), side, of);
        // The feet do not reach the lower edge.
        top += side * 0.93;
    }
    let center = area.center().x.round();
    let high = title.size().y;
    painter.galley(pos2(center, top.round()), title, theme::text());
    top += high;
    if let Some((words, text)) = line {
        top += 6.0;
        let size = words.size();
        if wrong {
            theme::selectable(
                ui,
                pos2(center, top.round()),
                words,
                theme::muted(),
                ui.scope_id().with(("state", text)),
            );
        } else {
            painter.galley(pos2(center, top.round()), words, theme::muted());
        }
        top += size.y;
    }
    top
}

/// Stack at work over words in the middle of `area`, once the wait is long enough to be seen. Gives how far the words
/// move down for it, which does not change later.
pub fn waits(ui: &Ui, area: Rect, words: f32) -> f32 {
    let side = side_in(area, words).min(132.0);
    if side <= 0.0 {
        return 0.0;
    }
    let id = ui.scope_id().with("mascot waits");
    let time = ui.input(|input| input.time);
    let (since, _) = ui.data_mut(|data| {
        let (since, last) = data.get_temp::<(f64, f64)>(id).unwrap_or((time, time));
        let now = (if time - last > 1.0 { time } else { since }, time);
        data.insert_temp(id, now);
        now
    });
    if time - since > 0.3 {
        paint(ui, area.center() - vec2(0.0, words / 2.0 + 4.0), side, Scene::Work);
    }
    side / 2.0 + 4.0
}

/// Stack says hello over the first words of a page, whose upper middle is `at`.
pub fn greet(ui: &Ui, at: Pos2, top: f32) {
    let side = (at.y - top - 16.0).min(176.0);
    if look::current().mascot && side >= 84.0 {
        paint(ui, at - vec2(-6.0, side / 2.0 - 8.0), side, Scene::Hello);
    }
}

/// `state` in a band of the layout that is `height` high.
pub fn state_band(ui: &mut Ui, height: f32, of: Scene, title: &str, line: &str) {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
    state(ui, area, of, title, line);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The phone page draws the same Stack, with the colors as CSS variables. `WRITE=1` writes it anew.
    #[test]
    fn the_phone_has_the_same_drawings() {
        let of_the_phone = |drawing: &str| {
            colors().into_iter().fold(drawing.to_owned(), |drawing, (letter, _)| {
                drawing.replace(&format!("{{{letter}}}"), &format!("var(--sl-{})", letter.to_ascii_lowercase()))
            })
        };
        let mut text = String::from(
            "// Stack, the mascot. Written by `the_phone_has_the_same_drawings` in rust-ui/src/mascot.rs.\n",
        );
        for (name, part) in [("BODY", format!("{BODY}{CHEEKS}")), ("EYES", EYES.into()), ("SHUT", SHUT.into())] {
            text += &format!("const {name} = `{}`;\n", of_the_phone(&part));
        }
        text += "// What lies behind the body, the face without its eyes, and what lies before it.\nconst SCENES = {\n";
        for of in ALL {
            let Drawn { back, face, front } = scene(of);
            let all = |list: Vec<Piece>| list.into_iter().map(|piece| piece.0).collect::<String>();
            let (back, front) = (all(back), all(front));
            let eyes = match of {
                Scene::Search => drawing(of, Part::Eyes),
                Scene::Sleep => "SHUT".into(),
                Scene::Oops => String::new(),
                _ => "EYES".into(),
            };
            let eyes =
                if ["EYES", "SHUT"].contains(&eyes.as_str()) { eyes } else { format!("`{}`", of_the_phone(&eyes)) };
            let [back, face, front] = [&back, face, &front].map(of_the_phone);
            text += &format!(
                "  {}: [\n    `{back}`,\n    `{face}`,\n    `{front}`,\n    {eyes},\n  ],\n",
                format!("{of:?}").to_lowercase()
            );
        }
        text += r#"};

/** A picture of Stack, `side` points wide and high. */
export function mascot(scene, side = 132) {
  const [back, face, front, eyes] = SCENES[scene];
  return `<svg class="mascot" width="${side}" height="${side}" viewBox="-6 0 252 252" fill="none" aria-hidden="true"><ellipse cx="120" cy="206" rx="78" ry="9" fill="var(--sl-k)" fill-opacity=".18"/>${back}${BODY}${face}<g class="sl-eyes">${eyes}</g>${front}</svg>`;
}
"#;
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../rust/phone/mascot.js");
        if std::env::var("WRITE").is_ok() {
            std::fs::write(file, &text).unwrap();
        }
        assert!(std::fs::read_to_string(file).unwrap() == text, "run this test once with WRITE=1");
    }

    #[test]
    fn every_scene_can_be_drawn_and_has_no_color_left_out() {
        for of in ALL {
            let Drawn { back, front, .. } = scene(of);
            let mut parts = vec![Part::Shadow, Part::Body, Part::Eyes, Part::Shut];
            parts.extend((0..back.len()).map(Part::Back));
            parts.extend((0..front.len()).map(Part::Front));
            for part in parts {
                let mut left = drawing(of, part);
                for (letter, _) in colors() {
                    left = left.replace(&format!("{{{letter}}}"), "");
                }
                assert!(!left.contains('{'), "{of:?} {part:?}");
                let image = image(of, part, 64).expect("the drawing is a picture");
                assert_eq!(image.resolution(), [64, 64]);
                if part == Part::Body {
                    assert!(image.pixels().iter().filter(|pixel| pixel.a() > 200).count() > 900, "{of:?}");
                }
            }
        }
    }

    #[test]
    fn it_moves_while_somebody_is_there_and_then_rests() {
        let mut life = Life::new(0.0);
        let mut run = |from: u32, to: u32, somebody: bool| {
            (from..to)
                .map(|at| life.step(f64::from(at) / 30.0, somebody))
                .last()
                .unwrap_or(false)
                .then_some(life.lively)
        };
        assert_eq!(run(1, 60, false), Some(1.0));
        assert_eq!(run(60, 300, false), None);
        assert_eq!(run(300, 330, true), Some(1.0));
        // At rest each part lies as it was drawn.
        for of in ALL {
            let Drawn { back, front, .. } = scene(of);
            for (_, moves) in back.into_iter().chain(front) {
                assert_eq!(moved(moves, 3.3, 0.0), (0.0, Vec2::ZERO, 1.0));
            }
            assert_eq!(breath(of, 3.3, 0.0), (vec2(1.0, 1.0), 0.0, 0.0));
        }
    }

    #[test]
    fn a_small_place_has_only_the_words() {
        let area = |high| Rect::from_min_size(Pos2::ZERO, vec2(400.0, high));
        assert_eq!(side_in(area(90.0), 40.0), 0.0);
        assert!(side_in(area(400.0), 40.0) > 150.0);
        look::wear(look::Look { mascot: false, ..look::current() });
        assert_eq!(side_in(area(400.0), 40.0), 0.0);
    }

    /// All scenes on one sheet, in the look that `THEME` and `MODE` name: `SHOTS=folder cargo test mascot_shots`.
    #[test]
    #[ignore = "makes pictures to look at"]
    fn mascot_shots() {
        let ctx = egui::Context::default();
        for mode in [look::Mode::Dark, look::Mode::Light] {
            let theme = std::env::var("THEME").unwrap_or_else(|_| "slime".into());
            let choice = look::Choice { theme, mode, ..look::Choice::default() };
            look::wear(look::Look::of(&choice, true));
            theme::install(&ctx);
            let mut camera = crate::shots::Camera::default();
            let mut sheet = |frames| {
                camera.take(&ctx, vec2(1200.0, 900.0), 1.0, frames, |ui| {
                    ui.painter().rect_filled(ui.max_rect(), 0.0, theme::canvas());
                    for (place, of) in ALL.into_iter().enumerate() {
                        let at = pos2((place % 4) as f32 * 300.0, (place / 4) as f32 * 300.0);
                        let area = Rect::from_min_size(at, Vec2::splat(300.0));
                        state(ui, area.shrink(14.0), of, &format!("{of:?}"), "A line that says what one can do here.");
                    }
                })
            };
            // Two moments of how it moves.
            for (moment, frames) in [(1, 26), (2, 9)] {
                crate::shots::save(&sheet(frames), &format!("mascot-{mode:?}-{moment}"));
            }
        }
    }
}
