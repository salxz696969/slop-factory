//! The looks of the window. A theme is five colors for the dark and five for the light side; all other colors are
//! worked out from them here, so that words can be read in every one. `theme.rs` has what draws with them.

use crate::theme::{FOR_ICONS, contrast, luminance, mix, readable, rgb, tint};
use eframe::egui::Color32;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

macro_rules! tokens {
    ($($(#[$about:meta])* $name:ident)*) => {
        /// The colors of the window, by what they are for.
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Palette {
            pub dark: bool,
            $($(#[$about])* pub $name: Color32,)*
        }

        /// Each color as it is now.
        pub mod tokens {
            use super::*;
            $($(#[$about])* pub fn $name() -> Color32 { now(|look| look.palette.$name) })*
        }
    };
}

tokens! {
    /// Behind the cards of the window: the thread list, the strips above and below.
    ground
    /// The page one reads.
    canvas
    surface
    text
    muted
    icon
    /// Keys beside what they do, as the menus have them: the color of words that takes the color of its ground.
    keys
    keys_lit
    /// A thin line between parts. It is see-through, so it shows on every ground.
    border
    /// Of all grounds that quiet words stand on, the one where they are the hardest to read.
    hardest
    /// Lies over what is below it, for the same reason.
    hover
    focus_line
    /// The color of the theme: main buttons, what is chosen, what is new.
    primary
    primary_hover
    /// Words and icons on `primary`.
    on_primary
    /// The other color of the theme: the hat of the mascot, small highlights.
    second
    /// The body of the mascot: as bright on a light window as on a dark one.
    slime
    /// The ground of a box for words that stands alone.
    typing
    /// Meters that are nearly full. Nothing is read on them, so they are bright on every window.
    meter_warning
    meter_error
    /// The dark line around keys.
    ink
    message
    composer
    composer_hover
    /// Cards in a conversation and the strip on the message box. What floats is `popup`.
    panel
    /// Code in the message box.
    code_in_box
    /// What one reads: code, commands with their output, a comment on a changed line. Close to the page.
    code
    /// The field in the box of a comment.
    field
    /// The line between a terminal and its list or its buttons.
    edge
    /// Buttons and fields in the window itself.
    control_rest
    control_hover
    /// The chosen part of a control, and a switch that is off.
    active
    /// The cross on a photo, which can be white or black.
    cross
    cross_hover
    success
    warning
    warning_text
    info
    info_text
    /// Only Archive is gray.
    gray
    error
    error_text
    link
    /// The links in a conversation, a color for each place they lead to. `links::look_of` chooses.
    link_web
    link_here
    link_file
    link_picture
    link_mail
    link_thread
    /// Everything that floats over the window: menus, lists, dialogs, sheets, notices, hints and hover cards.
    popup
    popup_line
    /// A card in a sheet, one small step from the sheet.
    popup_card
    popup_field
    /// Buttons, dropdowns and key labels.
    popup_control
    popup_control_hover
    popup_active
    /// The row under the mouse, chosen with the keyboard or chosen in a list.
    popup_row
    popup_row_icon
    popup_row_small
    /// The floating chat: a chat and no menu, so it is close to the page.
    floating
    floating_line
}

/// What a theme brings for one side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Side {
    pub ground: Color32,
    pub paper: Color32,
    pub ink: Color32,
    pub accent: Color32,
    pub second: Color32,
    pub slime: Color32,
}

const fn side(ground: u32, paper: u32, ink: u32, accent: u32, second: u32) -> Side {
    Side {
        ground: rgb(ground),
        paper: rgb(paper),
        ink: rgb(ink),
        accent: rgb(accent),
        second: rgb(second),
        slime: rgb(accent),
    }
}

pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: Side,
    pub light: Side,
}

/// The first one is what everyone starts with.
pub const THEMES: [Theme; 9] = [
    Theme {
        id: "slime",
        name: "Slime",
        dark: side(0x0a1020, 0x111a2e, 0xf4f8ff, 0xb6f03c, 0xffc14a),
        light: side(0xe4edda, 0xfcfef8, 0x10203c, 0x3c8200, 0xffb224),
    },
    Theme {
        id: "orbit",
        name: "Orbit",
        dark: side(0x060a13, 0x0e1524, 0xf5f9ff, 0x3d9bff, 0xffc14a),
        light: side(0xe6edf8, 0xffffff, 0x10203c, 0x0068d6, 0xffb224),
    },
    Theme {
        id: "dawn",
        name: "Dawn",
        dark: side(0x140e0a, 0x1f1712, 0xfff5ea, 0xff7a3d, 0xffc247),
        light: side(0xfae6cf, 0xfffaf4, 0x241a14, 0xc93c06, 0xf6a51c),
    },
    Theme {
        id: "grape",
        name: "Grape",
        dark: side(0x100a1d, 0x1a122e, 0xf8f4ff, 0xb394ff, 0xff8ad8),
        light: side(0xeae1fb, 0xfdfbff, 0x251a3d, 0x6d35dd, 0xe2529d),
    },
    Theme {
        id: "gum",
        name: "Bubblegum",
        dark: side(0x190b14, 0x261320, 0xfff3f9, 0xff72b2, 0xffd166),
        light: side(0xfcdfec, 0xfffafc, 0x3a1529, 0xc41d62, 0xf4a51c),
    },
    Theme {
        id: "lagoon",
        name: "Lagoon",
        dark: side(0x041416, 0x0a2023, 0xeefcfb, 0x2fdcc8, 0xff9a76),
        light: side(0xd5efec, 0xf9fffe, 0x0c2c30, 0x007a6f, 0xe9693f),
    },
    Theme {
        id: "paper",
        name: "Paper",
        dark: side(0x151310, 0x1f1c18, 0xf6f1e6, 0xeb9a6c, 0x8fc7b2),
        light: side(0xebe4d4, 0xfbf8f0, 0x26221b, 0xa8481f, 0x4f8f79),
    },
    Theme {
        id: "mono",
        name: "Monochrome",
        dark: side(0x000000, 0x0f0f0f, 0xffffff, 0xf2f2f2, 0x9b9b9b),
        light: side(0xe6e6e6, 0xffffff, 0x0a0a0a, 0x141414, 0x6d6d6d),
    },
    Theme {
        id: "blackout",
        name: "Blackout",
        dark: side(0x050507, 0x0a0a0d, 0xffffff, 0x2f97ff, 0xe0af68),
        light: side(0xeaeaef, 0xffffff, 0x101014, 0x0066cc, 0xb9771a),
    },
];

/// Colors a person can choose instead of the one of the theme: for the dark and the light side.
pub const ACCENTS: [(&str, Color32, Color32); 8] = [
    ("Lime", rgb(0xb6f03c), rgb(0x3c8200)),
    ("Blue", rgb(0x3d9bff), rgb(0x0068d6)),
    ("Violet", rgb(0xb394ff), rgb(0x6d35dd)),
    ("Pink", rgb(0xff72b2), rgb(0xc41d62)),
    ("Red", rgb(0xff7b72), rgb(0xc62828)),
    ("Orange", rgb(0xff7a3d), rgb(0xc93c06)),
    ("Yellow", rgb(0xffce3a), rgb(0x8a6200)),
    ("Teal", rgb(0x2fdcc8), rgb(0x007a6f)),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Dark,
    Light,
    /// As the computer has it.
    System,
}

/// How buttons are built.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Keys {
    /// A cap in its case, that goes down when it is pressed.
    #[default]
    Caps,
    Low,
    Flat,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Corners {
    Sharp,
    #[default]
    Round,
    Soft,
}

/// What the person chose under "Look".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub theme: String,
    #[serde(deserialize_with = "or_usual")]
    pub mode: Mode,
    /// The name of one of `ACCENTS`, or nothing for the color of the theme.
    pub accent: Option<String>,
    #[serde(deserialize_with = "or_usual")]
    pub keys: Keys,
    #[serde(deserialize_with = "or_usual")]
    pub corners: Corners,
    /// The bars wear the color of the project in front.
    pub project_bars: bool,
    pub mascot: bool,
}

/// A word that a later version wrote and this one does not know must not cost the person their tabs and drafts.
fn or_usual<'de, D: serde::Deserializer<'de>, T: Default + serde::de::DeserializeOwned>(
    from: D,
) -> Result<T, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

impl Default for Choice {
    fn default() -> Self {
        Choice {
            theme: THEMES[0].id.into(),
            mode: Mode::Dark,
            accent: None,
            keys: Keys::Caps,
            corners: Corners::Round,
            project_bars: false,
            mascot: true,
        }
    }
}

impl Choice {
    /// Another theme and maybe another color. The rest stays, because it is about how the person works.
    pub fn shuffled(&self, seed: u64) -> Self {
        let others: Vec<&Theme> = THEMES.iter().filter(|theme| theme.id != self.theme).collect();
        let color = (seed / 7) as usize % (ACCENTS.len() * 2);
        Choice {
            theme: others[seed as usize % others.len()].id.into(),
            accent: ACCENTS.get(color).map(|(name, ..)| (*name).to_owned()),
            ..self.clone()
        }
    }

    pub fn theme(&self) -> &'static Theme {
        THEMES.iter().find(|theme| theme.id == self.theme).unwrap_or(&THEMES[0])
    }

    pub fn is_dark(&self, system: bool) -> bool {
        match self.mode {
            Mode::Dark => true,
            Mode::Light => false,
            Mode::System => system,
        }
    }

    pub fn palette(&self, dark: bool) -> Palette {
        let theme = self.theme();
        let mut side = if dark { theme.dark } else { theme.light };
        if let Some((_, for_dark, for_light)) =
            self.accent.as_ref().and_then(|name| ACCENTS.iter().find(|(known, ..)| known == name))
        {
            side.accent = if dark { *for_dark } else { *for_light };
            side.slime = *for_dark;
        } else {
            side.slime = theme.dark.accent;
        }
        Palette::of(side, dark)
    }
}

/// The look for the phone page, which mixes the colors that lie between these by itself.
pub fn for_phone(choice: &Choice) -> serde_json::Value {
    let side = |dark: bool| {
        let colors = choice.palette(dark);
        let named = [
            ("ground", colors.ground),
            ("paper", colors.canvas),
            ("t1", colors.text),
            ("t2", colors.muted),
            ("accent", colors.primary),
            ("on", colors.on_primary),
            ("focus", colors.focus_line),
            ("second", colors.second),
            ("slime", colors.slime),
            ("bubble", colors.message),
            ("sheet", colors.popup),
            ("composer", colors.composer),
            ("done", colors.success),
            ("input", colors.warning_text),
            ("info", colors.info_text),
            ("danger", colors.error_text),
            ("link", colors.link_web),
            ("link-here", colors.link_here),
            ("link-file", colors.link_file),
            ("link-mail", colors.link_mail),
            ("link-thread", colors.link_thread),
            ("u-warn", colors.meter_warning),
            ("u-crit", colors.meter_error),
        ];
        named
            .into_iter()
            .map(|(name, color)| {
                (name.to_owned(), format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b()).into())
            })
            .collect::<serde_json::Map<String, serde_json::Value>>()
    };
    serde_json::json!({
        "mode": choice.mode, "keys": choice.keys, "corners": choice.corners, "mascot": choice.mascot,
        "dark": side(true), "light": side(false),
    })
}

impl Palette {
    pub fn of(side: Side, dark: bool) -> Self {
        let Side { ground, paper, ink, accent, second, slime } = side;
        // A step from the page towards the words.
        let step = |part: f32| mix(ink, part, paper);
        let pick = |on_dark: f32, on_light: f32| if dark { on_dark } else { on_light };
        let either = |on_dark: u32, on_light: u32| rgb(if dark { on_dark } else { on_light });
        let popup = if dark { step(0.05) } else { paper };
        let control = step(pick(0.15, 0.085));
        let popup_control = step(pick(0.17, 0.09));
        let popup_control_hover = step(pick(0.23, 0.14));
        let panel = step(pick(0.09, 0.05));
        // A bright color covers less than a deep one, so that words stay as clear on it as on a gray button.
        let reach = luminance(step(pick(0.24, 0.16)));
        let covers = |below: Color32, most: f32| {
            let fits = |part: &f32| {
                let light = luminance(mix(accent, *part, below));
                if dark { light <= reach } else { light >= reach }
            };
            (0..=22).rev().map(|step| most * step as f32 / 22.0).find(fits).unwrap_or(0.0)
        };
        let lit = covers(popup_control, pick(0.3, 0.2)).max(0.07);
        let row = |part: f32| popup_control.blend(tint(accent, part));
        let mut hard = vec![popup_control_hover, step(pick(0.18, 0.12)), row(lit), popup.blend(tint(accent, lit))];
        hard.push(mix(rgb(0xfdc700), 0.18, paper));
        hard.sort_by(|one, other| luminance(*one).total_cmp(&luminance(*other)));
        let hardest = if dark { hard[hard.len() - 1] } else { hard[0] };
        let clear = |color: Color32| readable(color, hardest, 4.6);
        // Dark words on a bright color, light ones on a deep color.
        let night = mix(rgb(0x050d22), 0.8, if dark { ground } else { ink });
        let on = |color: Color32| {
            if contrast(night, color) >= contrast(Color32::WHITE, color) { night } else { Color32::WHITE }
        };
        let message = mix(accent, covers(paper, pick(0.34, 0.24)).max(0.08), paper);
        let blue = clear(either(0x6bb0ff, 0x0a5fd0));
        // Links stand on the page, in messages and on names of files, which have a gray of their own.
        let code_ground = message.blend(tint(ink, 0.1));
        let linked = |color: Color32| readable(clear(color), code_ground, 4.6);
        Palette {
            dark,
            ground,
            canvas: paper,
            surface: ground,
            text: ink,
            hardest,
            muted: clear(step(pick(0.7, 0.68))),
            icon: readable(step(0.6), hard[0], FOR_ICONS),
            keys: tint(ink, pick(0.5, 0.62)),
            keys_lit: tint(ink, pick(0.75, 0.8)),
            border: tint(ink, pick(0.1, 0.13)),
            hover: tint(ink, pick(0.08, 0.06)),
            focus_line: readable(accent, paper, FOR_ICONS),
            primary: accent,
            primary_hover: mix(accent, 0.86, if dark { Color32::WHITE } else { Color32::BLACK }),
            on_primary: on(accent),
            second,
            slime,
            ink: if dark { mix(ground, 0.45, Color32::BLACK) } else { mix(ink, 0.92, paper) },
            message,
            composer: if dark { step(0.075) } else { paper },
            composer_hover: step(pick(0.18, 0.12)),
            panel,
            code_in_box: step(pick(0.13, 0.07)),
            code: step(pick(0.04, 0.035)),
            field: step(pick(0.08, 0.04)),
            typing: if dark { control } else { step(0.02) },
            meter_warning: either(0xffc233, 0xf09a00),
            meter_error: either(0xff6b6b, 0xe03c3c),
            edge: tint(ink, 0.14),
            control_rest: control,
            control_hover: step(pick(0.2, 0.12)),
            active: step(pick(0.27, 0.19)),
            cross: either(0x4d5262, 0xffffff),
            cross_hover: either(0x656b7e, 0xe6eaf2),
            success: readable(either(0x2fd68c, 0x0c8a55), paper, 4.55),
            warning: clear(either(0xe9b45c, 0x8a5a00)),
            warning_text: clear(either(0xffc233, 0x8a5a00)),
            info: rgb(0x2b7fff),
            info_text: blue,
            gray: clear(step(0.6)),
            error: rgb(0xd83a3a),
            error_text: clear(either(0xff8f8f, 0xbb2222)),
            link: linked(blue),
            link_web: linked(either(0x5cabff, 0x0a5fd0)),
            link_here: linked(either(0x4ade80, 0x0a7a3a)),
            link_file: linked(either(0xffb454, 0x945300)),
            link_picture: linked(either(0xff8ad8, 0xb01f80)),
            link_mail: linked(either(0xc4a1ff, 0x6b35c9)),
            link_thread: linked(either(0x52dfd7, 0x007a78)),
            popup,
            popup_line: tint(ink, pick(0.14, 0.16)),
            popup_card: step(pick(0.09, 0.04)),
            popup_field: step(pick(0.12, 0.065)),
            popup_control,
            popup_control_hover,
            popup_active: step(pick(0.28, 0.2)),
            popup_row: tint(accent, lit),
            popup_row_icon: clear(accent),
            popup_row_small: clear(mix(accent, 0.35, ink)),
            floating: step(pick(0.02, 0.012)),
            floating_line: tint(ink, pick(0.16, 0.18)),
        }
    }
}

/// How the window looks at this moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub palette: Palette,
    pub keys: Keys,
    pub corners: Corners,
    pub project_bars: bool,
    pub mascot: bool,
}

impl Look {
    pub fn of(choice: &Choice, system_dark: bool) -> Self {
        Look {
            palette: choice.palette(choice.is_dark(system_dark)),
            keys: choice.keys,
            corners: choice.corners,
            project_bars: choice.project_bars,
            mascot: choice.mascot,
        }
    }
}

// The window is drawn on one thread, but words are also laid out on others. A test has a look of its own, since tests
// run beside each other.
#[cfg(not(test))]
static NOW: std::sync::RwLock<Option<Look>> = std::sync::RwLock::new(None);
#[cfg(test)]
thread_local!(static NOW: std::cell::Cell<Option<Look>> = const { std::cell::Cell::new(None) });

#[cfg(not(test))]
static CHANGES: AtomicU64 = AtomicU64::new(0);
#[cfg(not(test))]
static LAID: AtomicU64 = AtomicU64::new(0);
#[cfg(test)]
thread_local! {
    static CHANGES: AtomicU64 = const { AtomicU64::new(0) };
    static LAID: AtomicU64 = const { AtomicU64::new(0) };
}

#[cfg(not(test))]
fn count(of: &AtomicU64, more: u64) -> u64 {
    of.fetch_add(more, Ordering::Relaxed)
}

#[cfg(test)]
fn count(of: &'static std::thread::LocalKey<AtomicU64>, more: u64) -> u64 {
    of.with(|count| count.fetch_add(more, Ordering::Relaxed))
}

fn usual() -> &'static Look {
    static USUAL: std::sync::LazyLock<Look> = std::sync::LazyLock::new(|| Look::of(&Choice::default(), true));
    &USUAL
}

#[cfg(not(test))]
fn now<T>(read: impl FnOnce(&Look) -> T) -> T {
    let look = NOW.read().unwrap_or_else(std::sync::PoisonError::into_inner);
    read(look.as_ref().unwrap_or_else(|| usual()))
}

#[cfg(test)]
fn now<T>(read: impl FnOnce(&Look) -> T) -> T {
    read(&NOW.get().unwrap_or(*usual()))
}

pub fn current() -> Look {
    now(|look| *look)
}

pub fn is_dark() -> bool {
    now(|look| look.palette.dark)
}

/// Changes the look of all windows. Says whether it is another one than before.
pub fn wear(look: Look) -> bool {
    if current() == look {
        return false;
    }
    #[cfg(not(test))]
    {
        *NOW.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(look);
    }
    #[cfg(test)]
    NOW.set(Some(look));
    count(&CHANGES, 1);
    true
}

#[cfg(not(test))]
static CHOSEN: std::sync::RwLock<Option<Choice>> = std::sync::RwLock::new(None);
#[cfg(test)]
thread_local!(static CHOSEN: std::cell::RefCell<Option<Choice>> = const { std::cell::RefCell::new(None) });

/// The choice that all windows share, once the first of them has said what it remembers.
pub fn chosen() -> Option<Choice> {
    #[cfg(not(test))]
    return CHOSEN.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    #[cfg(test)]
    return CHOSEN.with(|choice| choice.borrow().clone());
}

pub fn choose(choice: Choice) {
    #[cfg(not(test))]
    {
        *CHOSEN.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(choice);
    }
    #[cfg(test)]
    CHOSEN.with(|chosen| *chosen.borrow_mut() = Some(choice));
}

/// Another number after each change of the look.
pub fn worn() -> u64 {
    count(&CHANGES, 0)
}

/// Another number when words that are kept laid out have the wrong colors or old letters. What keeps some compares it.
pub fn changes() -> u64 {
    count(&CHANGES, 0) + count(&LAID, 0)
}

/// egui draws its letters anew one picture after the look changed, and nothing may show the old ones then.
pub fn letters_changed() {
    count(&LAID, 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Before the phone has heard from the window it looks as the window does at first.
    #[test]
    fn the_phone_begins_with_the_usual_look() {
        let page = include_str!("../../rust/phone/style.css");
        let look = for_phone(&Choice::default());
        for (name, color) in look["dark"].as_object().unwrap() {
            let line = format!("--{name}: {};", color.as_str().unwrap());
            assert!(page.contains(&line), "{look:#}");
        }
    }
}
