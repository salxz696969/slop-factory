//! The looks of the window. A theme is five colors for the dark and five for the light side, its letters and its
//! corners; all other colors are worked out from them here, so that words can be read in every one. `theme.rs` has what draws with them.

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
    /// The same among what code stands on, which is never a button.
    hardest_code
    /// Lies over what is below it, for the same reason.
    hover
    focus_line
    /// The color of the theme: main buttons, what is chosen, what is new.
    primary
    primary_hover
    /// Words and icons on `primary`.
    on_primary
    /// The other color of the theme, for small highlights.
    second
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
}

const fn side(ground: u32, paper: u32, ink: u32, accent: u32, second: u32) -> Side {
    Side { ground: rgb(ground), paper: rgb(paper), ink: rgb(ink), accent: rgb(accent), second: rgb(second) }
}

/// The letters of a theme. `theme.rs` has their files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// What the computer uses for its own windows.
    System,
    Inter,
    Cormorant,
    SpaceGrotesk,
    Geist,
    Sofia,
    Figtree,
    Anton,
    JetBrains,
    Plex,
    Archivo,
}

/// The letters of titles and of all other words, and whether titles are in capitals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Letters {
    pub title: Face,
    pub words: Face,
    pub capitals: bool,
}

const fn letters(title: Face, words: Face, capitals: bool) -> Letters {
    Letters { title, words, capitals }
}

pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: Side,
    pub light: Side,
    pub letters: Letters,
    /// How its corners are, for a person who leaves them to the theme.
    pub corners: Corners,
}

/// The blue of the logo (`assets/prod/logo.svg`), which the mascot has too.
pub const LOGO: u32 = 0x4c8dff;

/// The first one is what everyone starts with.
pub const THEMES: [Theme; 17] = [
    Theme {
        id: "frosted",
        name: "Frosted Glass",
        // The blue of the logo, deep enough for white words, on glass that leans to violet.
        dark: side(0x0f0f1b, 0x1a1a2b, 0xffffff, 0x2f69ec, LOGO),
        light: side(0xeeeffb, 0xffffff, 0x0b0c1f, 0x2b62e4, 0x2b62e4),
        letters: letters(Face::System, Face::System, false),
        corners: Corners::Round,
    },
    Theme {
        id: "angkor",
        name: "Angkor",
        dark: side(0x17111c, 0x221a29, 0xfdf1e0, 0xf0b24a, 0xf0b24a),
        light: side(0xf1e1cc, 0xfff8ee, 0x2b1a10, 0x8f5200, 0x8f5200),
        letters: letters(Face::Cormorant, Face::Inter, false),
        corners: Corners::Round,
    },
    Theme {
        id: "reading-room",
        name: "Reading Room",
        dark: side(0x181715, 0x1f1e1b, 0xfaf9f5, 0xcc785c, 0xcc785c),
        light: side(0xefe9de, 0xfaf9f5, 0x141413, 0xa9583e, 0xcc785c),
        letters: letters(Face::Cormorant, Face::Inter, false),
        corners: Corners::Round,
    },
    Theme {
        id: "gallery",
        name: "Quiet Gallery",
        dark: side(0x000000, 0x1d1d1f, 0xffffff, 0x0071e3, 0x2997ff),
        light: side(0xf5f5f7, 0xffffff, 0x1d1d1f, 0x0066cc, 0x0066cc),
        letters: letters(Face::System, Face::System, false),
        corners: Corners::Soft,
    },
    Theme {
        id: "open-house",
        name: "Open House",
        dark: side(0x181818, 0x222222, 0xf7f7f7, 0xe00b41, 0xff385c),
        light: side(0xf7f7f7, 0xffffff, 0x222222, 0xe00b41, 0xff385c),
        letters: letters(Face::Inter, Face::Inter, false),
        corners: Corners::Round,
    },
    Theme {
        id: "machined",
        name: "Machined",
        dark: side(0x1a2129, 0x212933, 0xffffff, 0x1c69d4, 0x5a96ea),
        light: side(0xf0f0f0, 0xffffff, 0x262626, 0x1c69d4, 0x1c69d4),
        letters: letters(Face::Inter, Face::Inter, false),
        corners: Corners::Square,
    },
    Theme {
        id: "deep-lab",
        name: "Deep Lab",
        dark: side(0x00211c, 0x002c25, 0xffffff, 0xffffff, 0xff7759),
        light: side(0xeeece7, 0xffffff, 0x000000, 0x17171c, 0xff7759),
        letters: letters(Face::SpaceGrotesk, Face::Inter, false),
        corners: Corners::Soft,
    },
    Theme {
        id: "neon-poster",
        name: "Neon Poster",
        dark: side(0x090909, 0x141414, 0xffffff, 0xffffff, 0x0099ff),
        light: side(0xefefef, 0xffffff, 0x090909, 0x090909, 0x0088e6),
        letters: letters(Face::Geist, Face::Inter, false),
        corners: Corners::Soft,
    },
    Theme {
        id: "orbit",
        name: "Orbit",
        dark: side(0x141413, 0x1f1f1d, 0xf3f0ee, 0xf3f0ee, 0xf37338),
        light: side(0xebe6e1, 0xfcfbfa, 0x141413, 0x141413, 0xcf4500),
        letters: letters(Face::Sofia, Face::Sofia, false),
        corners: Corners::Soft,
    },
    Theme {
        id: "night-session",
        name: "Night Session",
        dark: side(0x121212, 0x1b1b1b, 0xffffff, 0x1ed760, 0x1ed760),
        light: side(0xeeeeee, 0xffffff, 0x121212, 0x1ed760, 0x1db954),
        letters: letters(Face::Figtree, Face::Figtree, false),
        corners: Corners::Soft,
    },
    Theme {
        id: "mono",
        name: "Monochrome",
        dark: side(0x000000, 0x0e0e0e, 0xf2f2f2, 0xf2f2f2, 0xf2f2f2),
        light: side(0xf1f1f1, 0xffffff, 0x000000, 0x000000, 0x000000),
        letters: letters(Face::Anton, Face::Inter, true),
        corners: Corners::Square,
    },
    Theme {
        id: "clay",
        name: "Clay Play",
        dark: side(0x1f1b2a, 0x2a2438, 0xf6f2ff, 0xfdbcb4, 0xffb4a9),
        light: side(0xf1edfb, 0xfffcfa, 0x2e2a3a, 0xfdbcb4, 0xd9796c),
        letters: letters(Face::System, Face::System, false),
        corners: Corners::Soft,
    },
    Theme {
        id: "pop-block",
        name: "Pop Block",
        dark: side(0x121214, 0x1c1c20, 0xf7f7f7, 0xffeb3b, 0xff6b6b),
        light: side(0xfff3c4, 0xfffdf4, 0x111111, 0xffeb3b, 0xff5252),
        letters: letters(Face::System, Face::System, false),
        corners: Corners::Round,
    },
    Theme {
        id: "neon-terminal",
        name: "Neon Terminal",
        dark: side(0x0d0d0d, 0x111511, 0xe6ffe6, 0x33ff66, 0xff3bd4),
        light: side(0xe8ece3, 0xfbfcf9, 0x0d1a0d, 0x0d0d0d, 0xc2189b),
        letters: letters(Face::JetBrains, Face::JetBrains, true),
        corners: Corners::Round,
    },
    Theme {
        id: "heads-up",
        name: "Heads-Up",
        dark: side(0x05090d, 0x081219, 0xe0fbff, 0x22d3ee, 0x00e5ff),
        light: side(0xe3eef3, 0xf8fcfd, 0x06202b, 0x0068c9, 0x007c99),
        letters: letters(Face::Plex, Face::Plex, true),
        corners: Corners::Sharp,
    },
    Theme {
        id: "launch",
        name: "Launch",
        dark: side(0x14100c, 0x1e1813, 0xfff6e8, 0xfff6e8, 0xff7a45),
        light: side(0xfbe9d0, 0xfffdf9, 0x0b0c0d, 0x0b0c0d, 0xff5a1f),
        letters: letters(Face::Archivo, Face::Inter, false),
        corners: Corners::Soft,
    },
    Theme {
        id: "yours",
        name: "Blue Hour",
        // The one dark window from before there was a list of themes. Light is that blue on a light page.
        dark: side(0x08080b, 0x0a0a0d, 0xffffff, 0x0285ff, 0x5f82d8),
        light: side(0xe7e9f0, 0xf7f8fb, 0x12141c, 0x0169cc, 0x5f82d8),
        letters: letters(Face::System, Face::System, false),
        corners: Corners::Round,
    },
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Dark,
    Light,
    /// As the computer has it.
    #[default]
    System,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Corners {
    /// As the theme has them.
    #[default]
    Theme,
    Square,
    Sharp,
    Round,
    Soft,
}

/// How the window is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    /// A strip with the projects, and the agents as in a program for messages.
    #[default]
    Messages,
    /// The projects as tabs at the top, and a short list of threads with their state.
    Studio,
}

/// Where the pet walks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PetPlace {
    /// On the message box.
    #[default]
    Chat,
    /// Below the list of agents.
    Sidebar,
}

/// The version of what is kept of a look. 2 is the list of themes. 3 is the window from before that list.
const MADE: u32 = 3;

/// What the person chose under "Look".
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Choice {
    /// `MADE`, for a later version that reads this.
    pub made: u32,
    pub layout: Layout,
    /// What stands below the list of agents, of `meters::STATS`.
    pub stats: Vec<String>,
    pub theme: String,
    pub mode: Mode,
    pub corners: Corners,
    /// The picture behind the chat, one of `scene::SCENES`, or nothing.
    pub scene: Option<String>,
    /// Whether the strips beside the chat, menus and dialogs are see-through.
    pub glass: bool,
    pub mascot: bool,
    pub pets: bool,
    pub pet_place: PetPlace,
    /// One of the installed pets, or `pets::USUAL` when that pack is in.
    pub pet: String,
    /// It is worn after good work.
    pub hat: String,
    /// One of `sounds::SWITCHES`, or nothing for silent keys.
    pub typing: Option<String>,
    /// Whether one hears that an agent is done, and that one needs the person.
    pub sound_done: bool,
    pub sound_asks: bool,
    /// The strip of project tabs takes the color of the open project.
    pub project_bars: bool,
    /// A bar for each level of effort on the model button. Off, the effort is a word beside the name.
    pub effort_bars: bool,
    /// The ring of how full the thread is, on the model button.
    pub context_ring: bool,
    /// The top bar, heading, thread list, send button and bar under the chat, as they were.
    pub old_chrome: bool,
}

impl<'de> Deserialize<'de> for Choice {
    /// Each part by itself: a word that a later version wrote must not cost the person the rest, or their tabs.
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        fn part<T: serde::de::DeserializeOwned>(kept: &serde_json::Value, name: &str, usual: T) -> T {
            kept.get(name).cloned().and_then(|it| serde_json::from_value(it).ok()).unwrap_or(usual)
        }
        let kept = serde_json::Value::deserialize(from)?;
        let usual = Choice::default();
        let made = part(&kept, "made", 0);
        // A file from before the list of themes keeps only whether the mascot was on.
        if made < 2 {
            return Ok(Choice { mascot: part(&kept, "mascot", true), ..usual });
        }
        // The saved look of that list is the window from before it.
        if made < MADE {
            return Ok(Choice::yours());
        }
        Ok(Choice {
            made: MADE,
            layout: part(&kept, "layout", usual.layout),
            // Before there was a choice, all of it could be off.
            stats: part(&kept, "stats", if part(&kept, "meters", true) { usual.stats } else { Vec::new() }),
            theme: Some(part(&kept, "theme", usual.theme.clone()))
                // A theme that is no longer there.
                .filter(|kept| THEMES.iter().any(|theme| theme.id == kept))
                .unwrap_or(usual.theme),
            mode: part(&kept, "mode", usual.mode),
            corners: part(&kept, "corners", usual.corners),
            scene: part(&kept, "scene", usual.scene),
            glass: part(&kept, "glass", usual.glass),
            mascot: part(&kept, "mascot", usual.mascot),
            pets: part(&kept, "pets", usual.pets),
            pet_place: part(&kept, "pet_place", usual.pet_place),
            pet: Some(part(&kept, "pet", usual.pet))
                .filter(|pet| {
                    let known = crate::pets::list();
                    known.is_empty() || known.iter().any(|(id, _)| id == pet)
                })
                .unwrap_or_else(|| crate::pets::USUAL.into()),
            hat: part(&kept, "hat", usual.hat),
            typing: part(&kept, "typing", usual.typing),
            sound_done: part(&kept, "sound_done", usual.sound_done),
            sound_asks: part(&kept, "sound_asks", usual.sound_asks),
            project_bars: part(&kept, "project_bars", usual.project_bars),
            effort_bars: part(&kept, "effort_bars", usual.effort_bars),
            context_ring: part(&kept, "context_ring", usual.context_ring),
            old_chrome: part(&kept, "old_chrome", usual.old_chrome),
        })
    }
}

impl Default for Choice {
    fn default() -> Self {
        Choice {
            made: MADE,
            layout: Layout::Messages,
            stats: ["five", "week", "ram", "cpu"].map(str::to_owned).into(),
            theme: THEMES[0].id.into(),
            mode: Mode::System,
            corners: Corners::Theme,
            scene: Some("sky".into()),
            glass: true,
            mascot: true,
            pets: true,
            pet_place: PetPlace::Chat,
            pet: crate::pets::USUAL.into(),
            hat: "cap".into(),
            typing: Some("cream".into()),
            sound_done: true,
            sound_asks: true,
            project_bars: false,
            effort_bars: true,
            context_ring: true,
            old_chrome: false,
        }
    }
}

impl Choice {
    /// The window from before the list of themes: one dark page, project tabs in their own color, no picture.
    pub fn yours() -> Self {
        Choice {
            made: MADE,
            layout: Layout::Studio,
            stats: ["ram", "cpu", "gpu", "network", "disk"].map(str::to_owned).into(),
            theme: "yours".into(),
            mode: Mode::Dark,
            corners: Corners::Theme,
            scene: None,
            glass: false,
            mascot: false,
            pets: false,
            pet_place: PetPlace::Chat,
            pet: crate::pets::USUAL.into(),
            hat: String::new(),
            typing: None,
            sound_done: false,
            sound_asks: false,
            project_bars: true,
            effort_bars: false,
            context_ring: false,
            old_chrome: true,
        }
    }

    /// Another theme and another picture. The rest stays, because it is about how the person works.
    pub fn shuffled(&self, seed: u64) -> Self {
        let others: Vec<&Theme> = THEMES.iter().filter(|theme| theme.id != self.theme).collect();
        let scenes = crate::scene::SCENES;
        Choice {
            theme: others[seed as usize % others.len()].id.into(),
            scene: self.scene.as_ref().map(|_| scenes[(seed / 19) as usize % scenes.len()].0.to_owned()),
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
        let mut colors = Palette::of(if dark { theme.dark } else { theme.light }, dark);
        // These are the exact grounds of that window. The rest stays readable on them.
        if theme.id == "yours" && dark {
            colors.on_primary = Color32::WHITE;
            colors.primary_hover = mix(colors.primary, 0.86, Color32::BLACK);
            colors.message = rgb(0x004f99);
            colors.composer = rgb(0x282828);
            colors.composer_hover = rgb(0x414141);
            colors.panel = rgb(0x282828);
            colors.control_rest = rgb(0x363636);
            colors.control_hover = rgb(0x414141);
            colors.code = rgb(0x151518);
            colors.code_in_box = rgb(0x1e1e1e);
            colors.field = rgb(0x232327);
            colors.focus_line = rgb(0x5f82d8);
            colors.icon = rgb(0x8c91aa);
            // A file link stands on a chip that is lighter than the bubble. Chosen again, it stays readable there.
            let chip = colors.message.blend(tint(colors.text, 0.1));
            let on_chip = |color: Color32| readable(color, chip, 4.6);
            colors.link = on_chip(colors.link);
            colors.link_web = on_chip(colors.link_web);
            colors.link_here = on_chip(colors.link_here);
            colors.link_file = on_chip(colors.link_file);
            colors.link_picture = on_chip(colors.link_picture);
            colors.link_mail = on_chip(colors.link_mail);
            colors.link_thread = on_chip(colors.link_thread);
        }
        colors
    }

    /// How the corners are, with those of the theme put in.
    pub fn bend(&self) -> Corners {
        if self.corners == Corners::Theme { self.theme().corners } else { self.corners }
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
    // The page knows no square corners.
    let corners = if choice.bend() == Corners::Square { Corners::Sharp } else { choice.bend() };
    // `old` is the phone from before the separate tiles and glass keys, on with Classic.
    serde_json::json!({
        "mode": choice.mode, "corners": corners, "mascot": choice.mascot, "old": choice.old_chrome,
        "dark": side(true), "light": side(false),
    })
}

impl Palette {
    pub fn of(side: Side, dark: bool) -> Self {
        let Side { ground, paper, ink, accent, second } = side;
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
        // A pale color would not show on a light window.
        let row_color = if !dark && luminance(accent) > 0.5 { second } else { accent };
        let lit = covers(popup_control, pick(0.3, 0.2)).max(0.07);
        let row = |part: f32| popup_control.blend(tint(row_color, part));
        let mut hard = vec![popup_control_hover, step(pick(0.18, 0.12)), row(lit), popup.blend(tint(row_color, lit))];
        if !dark {
            // The words of the list and of the chat stand on a picture.
            hard.extend([ground, paper].map(|it| mix(it, 0.84, crate::scene::WORST_ON_LIGHT)));
        }
        hard.push(mix(rgb(0xfdc700), 0.18, paper));
        hard.sort_by(|one, other| luminance(*one).total_cmp(&luminance(*other)));
        let hardest = if dark { hard[hard.len() - 1] } else { hard[0] };
        // Code stands on blocks, in cards and in chosen rows. On light it can stand on a picture too.
        let mut for_code = vec![control, step(0.13), popup.blend(tint(row_color, lit))];
        if !dark {
            for_code.push(mix(paper, 0.84, crate::scene::WORST_ON_LIGHT));
        }
        for_code.sort_by(|one, other| luminance(*one).total_cmp(&luminance(*other)));
        let hardest_code = if dark { for_code[for_code.len() - 1] } else { for_code[0] };
        let clear = |color: Color32| readable(color, hardest, 4.6);
        // Dark words on a bright color, light ones on a deep color.
        let night = mix(rgb(0x050d22), 0.8, if dark { ground } else { ink });
        let on = |color: Color32| {
            if contrast(night, color) >= contrast(Color32::WHITE, color) { night } else { Color32::WHITE }
        };
        let message = mix(accent, covers(paper, pick(0.92, 0.3)).max(0.08), paper);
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
            hardest_code,
            muted: clear(step(pick(0.7, 0.68))),
            icon: readable(step(0.6), hard[0], FOR_ICONS),
            keys: tint(ink, pick(0.5, 0.62)),
            keys_lit: tint(ink, pick(0.75, 0.8)),
            border: tint(ink, pick(0.1, 0.13)),
            hover: tint(ink, pick(0.08, 0.06)),
            focus_line: readable(accent, popup, FOR_ICONS),
            primary: accent,
            primary_hover: mix(
                accent,
                0.86,
                if on(accent) == Color32::WHITE { Color32::BLACK } else { Color32::WHITE },
            ),
            on_primary: on(accent),
            second,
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
            cross_hover: either(0x5a5f70, 0xe6eaf2),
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
            popup_row: tint(row_color, lit),
            popup_row_icon: clear(row_color),
            popup_row_small: clear(mix(row_color, 0.35, ink)),
            floating: step(pick(0.02, 0.012)),
            floating_line: tint(ink, pick(0.16, 0.18)),
        }
    }
}

/// How the window looks at this moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub palette: Palette,
    pub corners: Corners,
    pub mascot: bool,
    pub letters: Letters,
    pub glass: bool,
    pub project_bars: bool,
    pub effort_bars: bool,
    pub context_ring: bool,
    pub old_chrome: bool,
}

impl Look {
    pub fn of(choice: &Choice, system_dark: bool) -> Self {
        Look {
            palette: choice.palette(choice.is_dark(system_dark)),
            corners: choice.bend(),
            mascot: choice.mascot,
            letters: choice.theme().letters,
            glass: choice.glass,
            project_bars: choice.project_bars,
            effort_bars: choice.effort_bars,
            context_ring: choice.context_ring,
            old_chrome: choice.old_chrome,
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

    #[test]
    fn an_old_look_becomes_the_new_one_and_a_new_one_is_kept() {
        let old = r#"{"theme":"grape","mode":"dark","accent":"Blue","mascot":false}"#;
        let old: Choice = serde_json::from_str(old).unwrap();
        assert_eq!(old, Choice { mascot: false, ..Choice::default() });
        let mine = Choice { theme: "mono".into(), mode: Mode::Light, scene: None, ..Choice::default() };
        let kept = serde_json::to_string(&mine).unwrap();
        assert_eq!(serde_json::from_str::<Choice>(&kept).unwrap(), mine);
        let bare = r#"{"made":2,"meters":false}"#;
        assert_eq!(serde_json::from_str::<Choice>(bare).unwrap(), Choice::yours());
        let colors = Choice::yours().palette(true);
        assert_eq!((colors.message, colors.composer, colors.canvas), (rgb(0x004f99), rgb(0x282828), rgb(0x0a0a0d)));
        assert_eq!(colors.on_primary, Color32::WHITE);
        assert_eq!(for_phone(&Choice::yours())["dark"]["on"].as_str(), Some("#ffffff"));
        assert!(Choice::yours().old_chrome && !Choice::default().old_chrome);
        let meters: Vec<_> = ["ram", "cpu", "gpu", "network", "disk"].map(str::to_owned).into();
        assert_eq!(Choice::yours().stats, meters);
        // A word of a later version costs only that part.
        let later = kept.replace("\"light\"", "\"dusk\"");
        assert_eq!(serde_json::from_str::<Choice>(&later).unwrap(), Choice { mode: Mode::System, ..mine.clone() });
        let gone = kept.replace("\"mono\"", "\"brass-works\"");
        assert_eq!(serde_json::from_str::<Choice>(&gone).unwrap(), Choice { theme: "frosted".into(), ..mine });
    }

    /// Before the phone has heard from the window it looks as the window does at first.
    #[test]
    fn the_phone_begins_with_the_usual_look() {
        let page = include_str!("../../rust/phone/style.css");
        let look = for_phone(&Choice::default());
        for (name, color) in look["dark"].as_object().unwrap() {
            let line = format!("--{name}: {};", color.as_str().unwrap());
            assert!(page.contains(&line), "{look:#}");
        }
        assert_eq!(look["old"].as_bool(), Some(false));
        assert_eq!(for_phone(&Choice::yours())["old"].as_bool(), Some(true));
    }
}
