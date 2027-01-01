//! Colors, fonts and icons, the same as in `apps/web/src/slopDarkTheme.ts` and `index.css`.

use crate::look::{Corners, Face, Letters};
use eframe::egui::emath::GuiRounding as _;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Galley, Painter, Pos2, Rect,
    Stroke, Ui, Vec2,
    epaint::text::{FontTweak, HintingTarget, VariationCoords},
    pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
};
use std::sync::Arc;

/// The colors of the look the person chose. `look.rs` works them out.
pub use crate::look::tokens::*;

/// A color of a link on the ground of a message of the person.
pub fn on_message(link: Color32) -> Color32 {
    readable(link, message(), FOR_WORDS)
}

pub const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The color, see-through as far as `alpha` says.
pub fn tint(color: Color32, alpha: f32) -> Color32 {
    if !color.is_opaque() {
        return color.gamma_multiply(alpha);
    }
    let [red, green, blue, _] = color.to_array();
    Color32::from_rgba_unmultiplied(red, green, blue, (alpha * 255.0).round() as u8)
}

/// Whether this draws into a popup. The floating chat is none: its layer is below the popups.
pub fn pops(painter: &Painter) -> bool {
    matches!(painter.layer_id().order, egui::Order::Foreground | egui::Order::Tooltip)
}

/// A button without a color of its own, at rest and under the mouse.
pub fn controls(painter: &Painter) -> (Color32, Color32) {
    if pops(painter) { (popup_control(), popup_control_hover()) } else { (control_rest(), control_hover()) }
}

/// The ground of a row in a popup while it is lit.
pub fn row(painter: &Painter, rect: Rect, radius: f32, lit: bool) {
    if lit {
        fill(painter, rect, radius, popup_row());
    }
}

/// The color of an icon in such a row.
pub fn row_icon(lit: bool) -> Color32 {
    if lit { popup_row_icon() } else { muted() }
}

/// The color of keys and small words in such a row.
pub fn row_small(lit: bool) -> Color32 {
    if lit { popup_row_small() } else { muted() }
}

/// `part` of one color with the rest of another, as `color-mix` in CSS.
pub fn mix(color: Color32, part: f32, rest: Color32) -> Color32 {
    let channel = |a: u8, b: u8| (f32::from(a) * part + f32::from(b) * (1.0 - part)).round() as u8;
    Color32::from_rgb(channel(color.r(), rest.r()), channel(color.g(), rest.g()), channel(color.b(), rest.b()))
}

/// How well a color can be read on another, as WCAG counts it.
pub fn contrast(color: Color32, below: Color32) -> f32 {
    let (one, other) = (luminance(color) + 0.05, luminance(below) + 0.05);
    one.max(other) / one.min(other)
}

/// What a word and an icon need.
pub const FOR_WORDS: f32 = 4.5;
pub const FOR_ICONS: f32 = 3.0;

/// How bright a color is for the eye, 0 to 1.
pub fn luminance(color: Color32) -> f32 {
    let part = |channel: u8| {
        let share = f32::from(channel) / 255.0;
        if share <= 0.04045 { share / 12.92 } else { ((share + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * part(color.r()) + 0.7152 * part(color.g()) + 0.0722 * part(color.b())
}

/// The color, or one closer to white or to black when it could not be read on this ground.
pub fn readable(color: Color32, below: Color32, least: f32) -> Color32 {
    let end = if luminance(below) < 0.18 { Color32::WHITE } else { Color32::BLACK };
    let clearer = (0..=20).map(|step| mix(end, step as f32 / 20.0, color));
    clearer.into_iter().find(|color| contrast(*color, below) >= least).unwrap_or(end)
}

/// The color of a project or a picture as it is seen on this window: deeper on a light one.
pub fn seen(color: Color32) -> Color32 {
    if crate::look::is_dark() { color } else { readable(color, canvas(), 3.4) }
}

/// The colors a project can have, in the order that picks one from its name.
pub const PROJECT_COLORS: [(&str, Color32, Color32); 18] = [
    ("gray", rgb(0x99a1af), rgb(0x6a7282)),
    ("red", rgb(0xff6467), rgb(0xfb2c36)),
    ("orange", rgb(0xff8904), rgb(0xff6900)),
    ("amber", rgb(0xffb900), rgb(0xfe9a00)),
    ("yellow", rgb(0xfdc700), rgb(0xf0b100)),
    ("lime", rgb(0x9ae600), rgb(0x7ccf00)),
    ("green", rgb(0x05df72), rgb(0x00c950)),
    ("emerald", rgb(0x00d492), rgb(0x00bc7d)),
    ("teal", rgb(0x00d5be), rgb(0x00bba7)),
    ("cyan", rgb(0x00d3f2), rgb(0x00b8db)),
    ("sky", rgb(0x00bcff), rgb(0x00a6f4)),
    ("blue", rgb(0x51a2ff), rgb(0x2b7fff)),
    ("indigo", rgb(0x7c86ff), rgb(0x615fff)),
    ("violet", rgb(0xa684ff), rgb(0x8e51ff)),
    ("purple", rgb(0xc27aff), rgb(0xad46ff)),
    ("fuchsia", rgb(0xed6aff), rgb(0xe12afb)),
    ("pink", rgb(0xfb64b6), rgb(0xf6339a)),
    ("rose", rgb(0xff637e), rgb(0xff2056)),
];

/// How big code is among other words, as a part of their size: in the chat and in the message box.
pub const CODE_IN_CHAT: f32 = 0.85;
pub const CODE_IN_DRAFT: f32 = 0.92;

/// The fonts of code that stands among other words, see [`Type::code`].
fn code_family(part: f32, bold: bool) -> FontFamily {
    FontFamily::Name(format!("code {part}{}", if bold { " bold" } else { "" }).into())
}

pub fn install(ctx: &egui::Context) {
    letter(ctx);
    crate::copied::install(ctx);
    crate::select::install(ctx);

    // `zoom.rs` has these keys, with the steps of Chrome.
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
    dress(ctx);
}

/// Gives egui the letters of the theme.
pub fn letter(ctx: &egui::Context) {
    let letters = crate::look::current().letters;
    let known = egui::Id::unique("letters of the theme");
    if ctx.data(|data| data.get_temp::<Letters>(known)) == Some(letters) {
        return;
    }
    ctx.data_mut(|data| data.insert_temp(known, letters));
    let mut fonts = FontDefinitions::empty();
    let mut add = |name: &str, data: FontData| {
        fonts.font_data.insert(name.into(), Arc::new(data));
    };
    add("inter", FontData::from_static(include_bytes!("../assets/inter-latin.ttf")));
    add("inter-ext", FontData::from_static(include_bytes!("../assets/inter-latin-ext.ttf")));
    add("inter-vietnamese", FontData::from_static(include_bytes!("../assets/inter-vietnamese.ttf")));
    add("inter-greek", FontData::from_static(include_bytes!("../assets/inter-greek.ttf")));
    add("inter-cyrillic", FontData::from_static(include_bytes!("../assets/inter-cyrillic.ttf")));
    add("inter-italic", FontData::from_static(include_bytes!("../assets/inter-italic.ttf")));
    // Icons are pictures in the web app, without the colored edges of ClearType (`patched/epaint/src/lcd.rs`).
    let icon = FontTweak { hinting_target: HintingTarget::Mono, ..FontTweak::default() };
    add("brands", FontData::from_static(include_bytes!("../assets/brands.ttf")).tweak(icon.clone()));
    add("lucide", FontData::from_static(include_bytes!("../assets/lucide.ttf")).tweak(icon));
    // All letters of a family stand on the line of its first font. This one has the measures of Inter and no letters,
    // so code stands on the same line as the words around it, as in a browser.
    for part in [CODE_IN_CHAT, CODE_IN_DRAFT] {
        let line = FontData::from_static(include_bytes!("../assets/inter-line.ttf"));
        // A hair more than 1, because a size a hair too small is rounded to another pixel than the words.
        let scale = 1.000_001 / part;
        add(&format!("line {part}"), line.tweak(FontTweak { scale, ..FontTweak::default() }));
    }
    // Letters of the theme. They have other measures than Inter, so its line comes first here too.
    add("line", FontData::from_static(include_bytes!("../assets/inter-line.ttf")));
    let mut face = |face: Face| -> Option<String> {
        let (name, data, scale) = face_data(face)?;
        add(name, data.tweak(FontTweak { scale, ..FontTweak::default() }));
        Some(name.to_owned())
    };
    let (title, words) = (face(letters.title), face(letters.words));
    add("plex", FontData::from_static(include_bytes!("../assets/fonts/ibm-plex-mono.ttf")));
    add("plex-bold", FontData::from_static(include_bytes!("../assets/fonts/ibm-plex-mono-bold.ttf")));
    let mut mono = vec!["plex".to_owned()];
    if let Some(data) = system_mono(false) {
        add("mono", FontData::from_owned(data));
        mono.push("mono".to_owned());
    }
    let mut mono_bold = vec!["plex-bold".to_owned()];
    if let Some(data) = system_mono(true) {
        add("mono-bold", FontData::from_owned(data));
        mono_bold.push("mono-bold".to_owned());
    }
    let mut sans =
        ["inter", "inter-ext", "inter-vietnamese", "inter-greek", "inter-cyrillic"].map(str::to_owned).to_vec();
    // Only the letters of the Mac have its signs for Command, Option and Shift.
    if crate::keys::MAC
        && let Ok(data) = std::fs::read("/System/Library/Fonts/SFNS.ttf")
    {
        add("signs", FontData::from_owned(data));
        sans.push("signs".to_owned());
    }
    mono.extend(sans.iter().cloned());
    mono_bold.extend(mono.iter().cloned());
    for part in [CODE_IN_CHAT, CODE_IN_DRAFT] {
        for (bold, letters) in [(false, &mono), (true, &mono_bold)] {
            let line = std::iter::once(format!("line {part}"));
            fonts.families.insert(code_family(part, bold), line.chain(letters.iter().cloned()).collect());
        }
    }
    fonts.families.insert(FontFamily::Name("mono-bold".into()), mono_bold);
    let with = |face: Option<String>| -> Vec<String> {
        let line = face.is_some().then(|| "line".to_owned());
        line.into_iter().chain(face).chain(sans.iter().cloned()).collect()
    };
    fonts.families.insert(FontFamily::Proportional, with(words));
    fonts.families.insert(FontFamily::Name("title".into()), with(title));
    fonts.families.insert(FontFamily::Monospace, mono);
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["lucide".into()]);
    fonts.families.insert(FontFamily::Name("brands".into()), vec!["brands".into()]);
    let italic = std::iter::once("inter-italic".to_owned()).chain(sans);
    fonts.families.insert(FontFamily::Name("italic".into()), italic.collect());
    ctx.set_fonts(fonts);
    crate::emoji::install(ctx);
}

/// The file of some letters, and how much larger they are drawn to be as large as Inter for the eye.
fn face_data(face: Face) -> Option<(&'static str, FontData, f32)> {
    macro_rules! file {
        ($name:literal, $scale:literal) => {
            Some(($name, FontData::from_static(include_bytes!(concat!("../assets/fonts/", $name, ".ttf"))), $scale))
        };
    }
    match face {
        Face::Inter => None,
        // Each computer has other ones, and a test must find the same everywhere.
        Face::System if cfg!(test) && std::env::var_os("SHOTS").is_none() => None,
        Face::System => {
            let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
            let files = [
                "/System/Library/Fonts/SFNS.ttf".into(),
                format!("{windows}\\Fonts\\SegUIVar.ttf"),
                format!("{windows}\\Fonts\\segoeui.ttf"),
            ];
            let data = files.iter().find_map(|path| std::fs::read(path).ok())?;
            Some(("system", FontData::from_owned(data), 1.02))
        }
        Face::Cormorant => file!("cormorant-garamond", 1.22),
        Face::SpaceGrotesk => file!("space-grotesk", 1.0),
        Face::Geist => file!("geist", 1.0),
        Face::Sofia => file!("sofia-sans", 1.06),
        Face::Figtree => file!("figtree", 1.02),
        Face::Anton => file!("anton", 0.92),
        Face::JetBrains => file!("jetbrains-mono", 0.92),
        Face::Plex => file!("ibm-plex-mono", 0.94),
        Face::Archivo => file!("archivo", 1.0),
    }
}

/// Gives the look to what egui draws by itself. Again after each change of it.
pub fn dress(ctx: &egui::Context) {
    let dark = crate::look::is_dark();
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|style| {
        let visuals = &mut style.visuals;
        *visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        visuals.panel_fill = canvas();
        visuals.window_fill = popup();
        visuals.window_stroke = Stroke::new(1.0, popup_line());
        visuals.popup_shadow = shadow();
        visuals.window_corner_radius = CornerRadius::same(14);
        visuals.menu_corner_radius = CornerRadius::same(8);
        style.spacing.menu_margin = egui::Margin::symmetric(10, 7);
        // Scroll bars have nothing behind them, because they also stand on gray.
        visuals.extreme_bg_color = Color32::TRANSPARENT;
        visuals.override_text_color = Some(text());
        visuals.hyperlink_color = link();
        visuals.selection.bg_fill = tint(primary(), 0.45);
        visuals.selection.stroke = Stroke::new(1.0, text());
        visuals.text_cursor.stroke = Stroke::new(1.0, text());
        // The closest to how Chrome draws light letters on the owner's Windows, see `specimen.rs`. Dark letters
        // would get too heavy with it.
        visuals.text_options.color_transfer_function = if dark {
            egui::epaint::FontColorTransferFunction::TwoCoverageMinusCoverageSq
        } else {
            egui::epaint::FontColorTransferFunction::Off
        };
        style.spacing.item_spacing = Vec2::ZERO;
        style.interaction.selectable_labels = true;
        // The scroll bars of the web app: 6 wide, always there, and brighter under the mouse.
        style.spacing.scroll = egui::style::ScrollStyle {
            bar_width: 6.0,
            floating_width: 6.0,
            bar_inner_margin: 0.0,
            bar_outer_margin: 0.0,
            foreground_color: false,
            dormant_handle_opacity: 1.0,
            active_handle_opacity: 1.0,
            interact_handle_opacity: 1.0,
            ..egui::style::ScrollStyle::floating()
        };
        let widgets = &mut style.visuals.widgets;
        for (widget, light) in
            [(&mut widgets.inactive, 0.36), (&mut widgets.hovered, 0.45), (&mut widgets.active, 0.45)]
        {
            widget.bg_fill = tint(text(), light);
            widget.corner_radius = CornerRadius::same(3);
        }
        // Lists end where they end. The bounce would also pull the text away when older messages are added.
        style.spacing.scroll.kinetic.rubber_band = false;
        // egui must not fade what `motion.rs` moves.
        style.animation_time = 0.0;
    });
}

/// The fixed-width font of the computer: Consolas on Windows, as the web app takes there.
fn system_mono(bold: bool) -> Option<Vec<u8>> {
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let (consolas, liberation, dejavu) = match bold {
        false => ("consola", "Regular", ""),
        true => ("consolab", "Bold", "-Bold"),
    };
    [
        format!("{windows}\\Fonts\\{consolas}.ttf"),
        "/System/Library/Fonts/Menlo.ttc".into(),
        format!("/usr/share/fonts/truetype/liberation/LiberationMono-{liberation}.ttf"),
        format!("/usr/share/fonts/truetype/dejavu/DejaVuSansMono{dejavu}.ttf"),
    ]
    .iter()
    .find_map(|path| std::fs::read(path).ok())
}

/// How a piece of text looks: size, height of its line, weight and color.
#[derive(Clone, Copy)]
pub struct Type {
    pub size: f32,
    pub line: f32,
    pub weight: f32,
    pub color: Color32,
    pub mono: bool,
    /// In the letters that the theme has for titles.
    pub title: bool,
}

/// The sizes the web app uses: `sm` for most text and `xs` for details.
pub const fn sm(color: Color32) -> Type {
    Type { size: 14.0, line: 20.0, weight: 400.0, color, mono: false, title: false }
}

pub const fn xs(color: Color32) -> Type {
    Type { size: 12.0, line: 16.0, weight: 400.0, color, mono: false, title: false }
}

/// The name of a page, a dialog or a card.
pub const fn title(color: Color32) -> Type {
    Type { size: 17.0, line: 24.0, weight: 800.0, color, mono: false, title: true }
}

/// The large words of a page that has nothing else to show.
pub const fn hero(color: Color32) -> Type {
    Type { size: 28.0, line: 34.0, weight: 880.0, color, mono: false, title: true }
}

/// The text of a conversation.
pub const fn body(color: Color32) -> Type {
    Type { size: 14.0, line: 22.75, weight: 400.0, color, mono: false, title: false }
}

impl Type {
    /// Names and headings stand out: what the web app has at 500 and 600 is heavier here.
    pub const fn weight(mut self, weight: f32) -> Self {
        self.weight = if weight == 500.0 {
            580.0
        } else if weight == 600.0 {
            730.0
        } else {
            weight
        };
        self
    }

    pub const fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub const fn size(mut self, size: f32, line: f32) -> Self {
        self.size = size;
        self.line = line;
        self
    }

    pub fn format(self) -> TextFormat {
        let family = match (self.mono, self.weight > 600.0) {
            (false, _) if self.title => FontFamily::Name("title".into()),
            (false, _) => FontFamily::Proportional,
            (true, false) => FontFamily::Monospace,
            (true, true) => FontFamily::Name("mono-bold".into()),
        };
        TextFormat {
            font_id: FontId::new(self.size, family),
            line_height: Some(self.line),
            color: self.color,
            // The letters of a Mac are cut for the size they are read at.
            coords: VariationCoords::new([(b"wght", self.weight), (b"opsz", self.size.clamp(17.0, 28.0))]),
            ..TextFormat::default()
        }
    }

    /// The words as they are written: titles are in capitals in some themes.
    fn written(self, text: &str) -> String {
        if self.title && crate::look::current().letters.capitals { text.to_uppercase() } else { text.to_owned() }
    }

    /// Code among words of this look, on the same line as they are.
    pub fn code(self, part: f32) -> TextFormat {
        let font_id = FontId::new(self.size * part, code_family(part, self.weight > 600.0));
        TextFormat { font_id, ..self.format() }
    }

    /// One line, cut off with dots where it gets wider than `width`.
    pub fn lay(self, painter: &Painter, text: &str, width: f32) -> Arc<Galley> {
        let line = self.written(text.lines().next().unwrap_or_default());
        let mut job = LayoutJob::single_section(line, self.format());
        job.wrap =
            TextWrapping { max_width: width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
        painter.layout_job(job)
    }

    /// Several lines that wrap at `width`.
    pub fn wrap(self, painter: &Painter, text: &str, width: f32) -> Arc<Galley> {
        let mut job = LayoutJob::single_section(self.written(text), self.format());
        job.wrap.max_width = width;
        painter.layout_job(job)
    }

    /// Writes one line with its top left corner at `at`, and gives the width it took.
    pub fn at(self, painter: &Painter, at: Pos2, text: &str) -> f32 {
        self.within(painter, at, text, f32::INFINITY)
    }

    pub fn within(self, painter: &Painter, at: Pos2, text: &str, width: f32) -> f32 {
        let galley = self.lay(painter, text, width);
        let width = galley.size().x;
        painter.galley(at, galley, self.color);
        width
    }

    pub fn label(self, ui: &Ui, at: Pos2, text: &str) -> egui::Response {
        self.fit(ui, at, text, f32::INFINITY)
    }

    pub fn fit(self, ui: &Ui, at: Pos2, text: &str, width: f32) -> egui::Response {
        label(ui, at, self.lay(ui.painter(), text, width), self.color)
    }

    pub fn selectable(self, ui: &Ui, at: Pos2, text: &str, width: f32, id: egui::Id) -> f32 {
        let galley = self.lay(ui.painter(), text, width);
        let used = galley.size().x;
        selectable(ui, at, galley, self.color, id);
        used
    }
}

/// Fixed-layout labels keep their identity relative to the scroll content as it moves.
pub fn label(ui: &Ui, at: Pos2, galley: Arc<Galley>, color: Color32) -> egui::Response {
    let offset = at - ui.max_rect().min;
    let id = ui.scope_id().with(("label", offset.x.round() as i32, offset.y.round() as i32));
    selectable(ui, at, galley, color, id)
}

/// Paints read-only text with egui's shared drag selection and clipboard support.
pub fn selectable(ui: &Ui, at: Pos2, galley: Arc<Galley>, color: Color32, id: egui::Id) -> egui::Response {
    // Words around a middle reach to both sides of `at`.
    let rect = galley.rect.translate(at.to_vec2());
    let response = ui.interact(rect, id, egui::Sense::click_and_drag());
    if rect.is_positive() && ui.is_rect_visible(rect) {
        crate::reader::words(&response, galley.text());
        egui::text_selection::LabelSelectionState::label_text_selection(ui, &response, at, galley, color, Stroke::NONE);
    }
    response
}

/// The icons of Lucide that the screens use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Icon(pub char);

macro_rules! icons {
    ($($name:ident $code:literal)*) => { $(pub const $name: Icon = Icon($code);)* };
}

pub mod icons {
    use super::Icon;
    icons! {
        CIRCLE_STOP '\u{e083}'
        TRIANGLE_ALERT '\u{e193}'
        CIRCLE_CHECK '\u{e226}'
        CALENDAR_CLOCK '\u{e304}'
        INFO '\u{e0f9}'
        UNDO_2 '\u{e2a1}'
        MESSAGE_SQUARE '\u{e117}'
        MAXIMIZE_2 '\u{e113}'
        CHEVRONS_UP_DOWN '\u{e211}'
        PLAY '\u{e13c}'
        CHEVRONS_DOWN_UP '\u{e228}'
        LINK '\u{e102}'
        TEXT_SEARCH '\u{e5ad}'
        MESSAGE_SQUARE_DASHED '\u{e40b}'
        CHECK '\u{e06c}'
        ARCHIVE '\u{e041}'
        LAPTOP '\u{e1cd}'
        LOADER '\u{e109}'
        SQUARE_PEN '\u{e172}'
        SEARCH '\u{e151}'
        CHEVRON_DOWN '\u{e06d}'
        CHEVRON_RIGHT '\u{e06f}'
        CHEVRON_UP '\u{e070}'
        PLUS '\u{e13d}'
        X '\u{e1b2}'
        SETTINGS '\u{e154}'
        CHART_NO_AXES_COLUMN '\u{e068}'
        ACTIVITY '\u{e038}'
        PANEL_LEFT_CLOSE '\u{e21c}'
        PANEL_LEFT_OPEN '\u{e21d}'
        MESSAGE_CIRCLE_QUESTION_MARK '\u{e568}'
        CIRCLE_ALERT '\u{e077}'
        SHIELD '\u{e158}'
        LOCK '\u{e10b}'
        TERMINAL '\u{e181}'
        SQUARE '\u{e167}'
        SQUARE_SPLIT_HORIZONTAL '\u{e3b6}'
        SQUARE_SPLIT_VERTICAL '\u{e3b7}'
        SQUARE_TERMINAL '\u{e20a}'
        PUZZLE '\u{e29c}'
        HAMMER '\u{e0ec}'
        WRENCH '\u{e1b1}'
        CLOCK '\u{e087}'
        LIST_TODO '\u{e4c3}'
        PENCIL '\u{e1f9}'
        COPY '\u{e09e}'
        GIT_FORK '\u{e28d}'
        MIC '\u{e118}'
        PAPERCLIP '\u{e12d}'
        FOLDER_TREE '\u{e33c}'
        TEXT_WRAP '\u{e248}'
        PILCROW '\u{e3a3}'
        CHEVRONS_RIGHT '\u{e073}'
        ARROW_RIGHT '\u{e049}'
        ARROW_UP '\u{e04a}'
        ELLIPSIS '\u{e0b6}'
        MEMORY_STICK '\u{e445}'
        CPU '\u{e0a9}'
        GPU '\u{e66a}'
        WIFI '\u{e1ae}'
        WIFI_OFF '\u{e1af}'
        ETHERNET_PORT '\u{e620}'
        HARD_DRIVE '\u{e0ed}'
        FOLD_VERTICAL '\u{e43c}'
        COG '\u{e30b}'
        FOLDER '\u{e0d7}'
        FOLDER_CODE '\u{e5fb}'
        FOLDER_PLUS '\u{e0d9}'
        FOLDER_OPEN '\u{e247}'
        SERVER '\u{e153}'
        WORKFLOW '\u{e425}'
        GAUGE '\u{e1bf}'
        GRIP_VERTICAL '\u{e0eb}'
        MESSAGE_SQUARE_PLUS '\u{e40c}'
        GIT_BRANCH '\u{e0e2}'
        FILE '\u{e0c0}'
        FILE_TEXT '\u{e0cc}'
        FILE_DIFF '\u{e317}'
        IMAGE '\u{e0f6}'
        TRASH_2 '\u{e18e}'
        PIN '\u{e259}'
        MESSAGE_CIRCLE '\u{e116}'
        GLOBE '\u{e0e8}'
        BOT '\u{e1bb}'
        EYE '\u{e0ba}'
        REFRESH_CW '\u{e145}'
        LIGHTBULB '\u{e1c2}'
        SHIELD_CHECK '\u{e1ff}'
        SHIELD_OFF '\u{e15a}'
        PANEL_RIGHT '\u{e431}'
        PICTURE_IN_PICTURE_2 '\u{e3af}'
        REDO_2 '\u{e2a0}'
        ZAP '\u{e1b4}'
        CIRCLE_DASHED '\u{e4b0}'
        REPLY '\u{e22a}'
        STAR '\u{e176}'
        FACTORY '\u{e29f}'
        SAVE '\u{e14d}'
        ROWS_2 '\u{e439}'
        COLUMNS_2 '\u{e098}'
        MESSAGES_SQUARE '\u{e40d}'
        APP_WINDOW '\u{e426}'
        MAIL_OPEN '\u{e363}'
        ARROW_LEFT '\u{e048}'
        ELLIPSIS_VERTICAL '\u{e0b7}'
        EXTERNAL_LINK '\u{e0b9}'
        MINUS '\u{e11c}'
        ROTATE_CCW '\u{e148}'
        ROTATE_CW '\u{e149}'
        HISTORY '\u{e1f5}'
        CORNER_LEFT_UP '\u{e0a4}'
        CODE_XML '\u{e206}'
        FILE_SEARCH '\u{e0cb}'
        HASH '\u{e0ef}'
        KEYBOARD '\u{e284}'
        PALETTE '\u{e1dd}'
        SUN '\u{e178}'
        MOON '\u{e11e}'
        MONITOR '\u{e11d}'
        SHUFFLE '\u{e15e}'
        COINS '\u{e097}'
        MINIMIZE_2 '\u{e11b}'
        FOLDER_GIT_2 '\u{e40a}'
        DOWNLOAD '\u{e0b2}'
        VOLUME_2 '\u{e1ab}'
        VOLUME_X '\u{e1ac}'
        GIT_PULL_REQUEST '\u{e0e5}'
        GIT_PULL_REQUEST_DRAFT '\u{e35b}'
        GIT_PULL_REQUEST_CLOSED '\u{e35a}'
        GIT_MERGE '\u{e0e4}'
        CIRCLE_DOT '\u{e345}'
        SQUARE_KANBAN '\u{e170}'
        BOOK_MARKED '\u{e3f1}'
        BOOK_OPEN '\u{e05f}'
        GIT_COMMIT '\u{e0e3}'
        CIRCLE_PLAY '\u{e080}'
    }
}

/// The marks of the other agents, in white: the driver, the part of the drawing that is seen, and the drawing.
const MARKS: [(&str, &str, &str); 14] = [
    ("auggie", "0 0 16 16", include_str!("../assets/agents/auggie.svg")),
    ("cline", "-2 0 96 96", include_str!("../assets/agents/cline.svg")),
    ("copilot", "0 0 16 16", include_str!("../assets/agents/copilot.svg")),
    ("droid", "0 0 900 900", include_str!("../assets/agents/droid.svg")),
    ("gemini", "0 0 24 24", include_str!("../assets/agents/gemini.svg")),
    ("goose", "0 0 24 24", include_str!("../assets/agents/goose.svg")),
    ("grok", "0 0 16 16", include_str!("../assets/agents/grok.svg")),
    ("junie", "0 0 40 40", include_str!("../assets/agents/junie.svg")),
    ("kilo", "0 0 40 40", include_str!("../assets/agents/kilo.svg")),
    ("kimi", "0 0 24 24", include_str!("../assets/agents/kimi.svg")),
    ("kiro", "0 0 32 32", include_str!("../assets/agents/kiro.svg")),
    ("opencode", "0 0 16 16", include_str!("../assets/agents/opencode.svg")),
    ("qwen", "0 -0.69 141.38 141.38", include_str!("../assets/agents/qwen.svg")),
    ("vibe", "0 0 28 28", include_str!("../assets/agents/vibe.svg")),
];
/// The first of them as an icon. The others follow in the same order.
const FIRST_MARK: u32 = 0xe010;

/// The mark of an agent that is no letter of a font.
pub fn agent_mark(driver: &str) -> Option<Icon> {
    let place = MARKS.iter().position(|(name, ..)| *name == driver)?;
    char::from_u32(FIRST_MARK + u32::try_from(place).ok()?).map(Icon)
}

/// A company's own colored file. A black-and-white mark stays in `MARKS`.
fn official_svg(driver: &str) -> Option<&'static str> {
    Some(match driver {
        "antigravity" => include_str!("../assets/official/antigravity.svg"),
        "gemini" => include_str!("../assets/official/gemini.svg"),
        "junie" => include_str!("../assets/official/junie.svg"),
        "kiro" => include_str!("../assets/official/kiro.svg"),
        "kimi" => include_str!("../assets/official/kimi.svg"),
        "opencode" => include_str!("../assets/official/opencode.svg"),
        "vibe" => include_str!("../assets/official/vibe.svg"),
        _ => return None,
    })
}

fn marked_driver(icon: Icon) -> Option<&'static str> {
    if icon.0 == '\u{e003}' {
        return Some("antigravity");
    }
    let place = (icon.0 as u32).checked_sub(FIRST_MARK)?;
    MARKS.get(place as usize).map(|(name, ..)| *name)
}

impl Icon {
    /// Draws an icon that is a picture of its own. Gives whether it is one.
    fn draw_mark(self, painter: &Painter, center: Pos2, size: f32, color: Color32) -> bool {
        let place = (self.0 as u32).checked_sub(FIRST_MARK).and_then(|place| MARKS.get(place as usize));
        if let Some((_, frame, body)) = place {
            crate::file_icons::draw_svg_tinted(painter, center - Vec2::splat(size / 2.0), size, (frame, body), color);
        }
        place.is_some()
    }

    /// The file carries its own colors. `color` only fades it.
    fn draw_official(self, painter: &Painter, center: Pos2, size: f32, color: Color32) -> bool {
        let Some(svg) = marked_driver(self).and_then(official_svg) else { return false };
        let at = center - Vec2::splat(size / 2.0);
        let tint = Color32::from_white_alpha(color.a());
        crate::file_icons::draw_svg_document(painter, at, size, svg, tint)
    }

    pub fn draw(self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        if self.draw_official(painter, center, size, color) || self.draw_mark(painter, center, size, color) {
            return;
        }
        let font = FontId::new(size, FontFamily::Name("icons".into()));
        let galley = painter.layout_no_wrap(self.0.to_string(), font, color);
        let at = Align2::CENTER_CENTER.anchor_size(center, galley.size()).min;
        painter.galley(at, galley, color);
    }

    /// The marks of companies are in a font of their own.
    pub fn brand_or_icon(self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        if self.draw_official(painter, center, size, color) {
            return;
        }
        if !matches!(self.0, '\u{e000}'..='\u{e004}') || color == muted() {
            return self.draw(painter, center, size, color);
        }
        let font = FontId::new(size, FontFamily::Name("brands".into()));
        let galley = painter.layout_no_wrap(self.0.to_string(), font, color);
        painter.galley(center - galley.size() / 2.0, galley, color);
    }

    /// With the corner of its box at `at`, as the web app places it.
    pub fn at(self, painter: &Painter, at: Pos2, size: f32, color: Color32) {
        self.draw(painter, at + Vec2::splat(size / 2.0), size, color);
    }

    /// Where the middle of an icon must be given, so that its picture is in the middle of `center`. The line of the font is
    /// rounded to pixels, which puts the picture up to two of them too high, most of all at 150 percent.
    pub fn settled(painter: &Painter, center: Pos2, size: f32) -> Pos2 {
        // This one is as high above the middle of its box as below it, and all of them stand on the same line.
        let even = icons::CHEVRON_RIGHT.0.to_string();
        let galley = painter.layout_no_wrap(even, FontId::new(size, FontFamily::Name("icons".into())), text());
        let top = (center.y - galley.mesh_bounds.center().y).round_to_pixels(painter.pixels_per_point());
        egui::pos2(center.x, top + galley.size().y / 2.0)
    }
}

/// The corners as the person likes them. What is round stays round.
pub fn bend(rect: Rect, radius: f32) -> f32 {
    let half = rect.width().min(rect.height()) / 2.0;
    if radius <= 0.0 || radius >= half - 0.5 {
        return radius.max(0.0);
    }
    match crate::look::current().corners {
        Corners::Square => 0.0,
        Corners::Sharp => (radius * 0.35).min(4.0),
        Corners::Round | Corners::Theme => radius,
        Corners::Soft => (radius * 1.7).min(half),
    }
}

pub fn fill(painter: &Painter, rect: Rect, radius: f32, color: Color32) {
    painter.rect_filled(rect, CornerRadius::same(bend(rect, radius) as u8), color);
}

/// Sets a gray thing apart from the gray below it.
pub fn shadow() -> egui::Shadow {
    let color = if crate::look::is_dark() { tint(Color32::BLACK, 0.5) } else { tint(ink(), 0.2) };
    egui::Shadow { offset: [0, 8], blur: 28, spread: 0, color }
}

pub fn float(painter: &Painter, rect: Rect, radius: f32) {
    float_in(painter, rect, radius, popup(), popup_line());
}

/// The same with another gray or another line.
pub fn float_in(painter: &Painter, rect: Rect, radius: f32, color: Color32, line: Color32) {
    painter.add(shadow().as_shape(rect, bend(rect, radius) as u8));
    fill(painter, rect, radius, color);
    outline(painter, rect, radius, line);
}

/// The frame of a menu, a dialog or a sheet.
pub fn frame(radius: u8) -> egui::Frame {
    egui::Frame::NONE.fill(popup()).stroke(Stroke::new(1.0, popup_line())).corner_radius(radius).shadow(shadow())
}

/// The line around a field in a popup while the keyboard is in it.
pub fn focus(painter: &Painter, rect: Rect, radius: f32, has_focus: bool) {
    if has_focus {
        outline_of(painter, rect, radius, 1.5, primary());
    }
}

/// A border inside the edge, as in CSS.
///
/// In one of the quiet colors, and while Glass is on, it is the lit edge of glass.
pub fn outline(painter: &Painter, rect: Rect, radius: f32, color: Color32) {
    if crate::look::current().glass && radius > 0.0 && [popup_line(), border(), edge()].contains(&color) {
        return crate::glass::edge(painter, rect, radius);
    }
    outline_of(painter, rect, radius, 1.0, color);
}

pub fn outline_of(painter: &Painter, rect: Rect, radius: f32, width: f32, color: Color32) {
    painter.rect_stroke(
        rect,
        CornerRadius::same(bend(rect, radius) as u8),
        Stroke::new(width, color),
        egui::StrokeKind::Inside,
    );
}

/// The same with a line in short pieces, for what is not sent yet.
pub fn dashed(painter: &Painter, rect: Rect, radius: f32, color: Color32) {
    let rect = rect.shrink(0.5);
    let mut points = Vec::new();
    let corners = [
        (rect.right_top() + egui::vec2(-radius, radius), -0.25),
        (rect.right_bottom() + egui::vec2(-radius, -radius), 0.0),
        (rect.left_bottom() + egui::vec2(radius, -radius), 0.25),
        (rect.left_top() + egui::vec2(radius, radius), 0.5),
    ];
    for (middle, from) in corners {
        points.extend((0..=8).map(|step| {
            let angle = (from + step as f32 / 32.0) * std::f32::consts::TAU;
            middle + radius * egui::Vec2::angled(angle)
        }));
    }
    points.extend(points.first().copied());
    painter.extend(egui::Shape::dashed_line(&points, egui::Stroke::new(1.0, color), 3.0, 3.0));
}

/// The part of a line across, one pixel high.
pub fn rule(painter: &Painter, left: f32, right: f32, top: f32, color: Color32) {
    painter.rect_filled(Rect::from_min_max(pos2(left, top), pos2(right, top + 1.0)), 0.0, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only the logo test draws these. The window uses the white agent mark.
    const GEMINI_FRAME: &str = "-14 -14 324 326";
    const GEMINI_COLOR_SVG: &str = include_str!("../assets/gemini-body.svg");
    const GEMINI_MONO_SVG: &str = r##"<path fill="#fff" d="M141.201 4.886c2.282-6.17 11.042-6.071 13.184.148l5.985 17.37a184.004 184.004 0 0 0 111.257 113.049l19.304 6.997c6.143 2.227 6.156 10.91.02 13.155l-19.35 7.082a184.001 184.001 0 0 0-109.495 109.385l-7.573 20.629c-2.241 6.105-10.869 6.121-13.133.025l-7.908-21.296a184 184 0 0 0-109.02-108.658l-19.698-7.239c-6.102-2.243-6.118-10.867-.025-13.132l20.083-7.467A183.998 183.998 0 0 0 133.291 26.28l7.91-21.394Z"/>"##;

    #[test]
    fn colors_mix_as_in_css() {
        // The bar of a violet project, measured in the web app.
        assert_eq!(mix(rgb(0xa684ff), 0.24, rgb(0x0a0a0d)), rgb(0x2f2747));
        assert_eq!(mix(rgb(0xa684ff), 0.45, rgb(0x0a0a0d)), rgb(0x50417a));
        assert_eq!(tint(text(), 0.5).a(), 128);
    }

    /// Each theme, dark and light.
    fn every_look(mut look_at: impl FnMut(&str)) {
        use crate::look::{Choice, Look, Mode, THEMES};
        for theme in &THEMES {
            for mode in [Mode::Dark, Mode::Light] {
                crate::look::wear(Look::of(&Choice { theme: theme.id.into(), mode, ..Choice::default() }, true));
                look_at(&format!("{} {mode:?}", theme.name));
            }
        }
    }

    #[test]
    fn text_can_be_read_in_every_look() {
        let mut bad = Vec::new();
        every_look(|look| {
            for (text, below) in pairs() {
                let found = contrast(text, below);
                if found < 4.5 {
                    bad.push(format!("{look}: {text:?} on {below:?}: {found}"));
                }
            }
        });
        assert!(bad.is_empty(), "{} pairs, such as {:#?}", bad.len(), &bad[..bad.len().min(12)]);
    }

    /// Words and what is below them.
    fn pairs() -> Vec<(Color32, Color32)> {
        let over = |below: Color32| below.blend(hover());
        let mut pairs = Vec::new();
        // The window itself.
        for below in [panel(), over(panel()), control_rest(), control_hover()] {
            pairs.extend([text(), muted()].map(|text| (text, below)));
        }
        for below in [panel(), over(panel()), control_rest()] {
            pairs.extend([error_text(), info_text(), warning(), warning_text()].map(|text| (text, below)));
        }
        for below in [canvas(), over(canvas()), floating(), over(floating()), code(), over(code()), code_in_box()] {
            pairs.extend(
                [text(), muted(), link(), error_text(), info_text(), warning(), warning_text()]
                    .map(|text| (text, below)),
            );
            pairs.extend(crate::highlight::all().into_iter().map(|text| (text, below)));
        }
        let links = [link_web(), link_here(), link_file(), link_picture(), link_mail(), link_thread()];
        // The card at a link is a popup, and names of files stand on the light gray of code.
        for below in [canvas(), over(canvas()), floating(), over(floating()), popup()] {
            pairs.extend(links.map(|text| (text, below)));
        }
        let in_code = |below: Color32| below.blend(tint(text(), 0.1));
        pairs.extend([canvas(), floating()].map(|below| (link_file(), in_code(below))));
        pairs.push((on_message(link_file()), in_code(message())));
        // A message in a side chat has no ground of its own.
        for below in [message(), canvas(), floating()] {
            pairs.extend(links.map(|text| (on_message(text), below)));
        }
        pairs.push((on_message(muted()), message()));
        pairs.extend([text(), muted(), error_text(), warning_text()].map(|text| (text, field())));
        pairs.extend([active(), cross(), cross_hover()].map(|below| (text(), below)));
        pairs.extend(PROJECT_COLORS.map(|(_, color, _)| (text(), crate::bar::front_fill(color))));
        pairs.extend(crate::highlight::all().into_iter().map(|text| (text, panel())));
        // What floats over it.
        for below in [popup(), over(popup()), popup_card(), over(popup_card()), popup_field(), popup_control()] {
            pairs.extend(
                [text(), muted(), error_text(), info_text(), warning(), warning_text()].map(|text| (text, below)),
            );
            pairs.push((popup_row_small(), below));
        }
        for below in [popup(), popup_card(), popup_control()].map(|below| below.blend(popup_row())) {
            let small = [popup_row_icon(), popup_row_small()];
            pairs.extend([text(), warning_text()].into_iter().chain(small).map(|text| (text, below)));
        }
        pairs.extend([popup(), popup_card()].map(|below| (error_text(), below.blend(popup_row()))));
        // Lines of code that were found in the files of the project.
        for below in [popup(), popup().blend(popup_row())] {
            pairs.extend(crate::highlight::all().into_iter().map(|text| (text, below)));
        }
        pairs.push((link(), popup()));
        pairs.extend([text(), muted()].map(|text| (text, popup_control_hover())));
        pairs.push((text(), popup_active()));
        pairs.extend([text(), muted()].map(|text| (text, ground())));
        pairs
    }

    #[test]
    fn what_is_chosen_can_be_told_from_its_ground() {
        every_look(|look| {
            for below in [canvas(), popup()] {
                let found = contrast(focus_line(), below);
                assert!(found >= 2.9, "{look}: {found}");
            }
            // A chosen row shows without its words.
            assert!(contrast(popup().blend(popup_row()), popup()) > 1.12, "{look}");
        });
    }

    #[test]
    fn gemini_logo_renders_in_four_google_colors() {
        let image = crate::file_icons::render_svg(GEMINI_FRAME, GEMINI_COLOR_SVG, 32).unwrap();
        let at = |x: usize, y: usize| image.pixels()[y * image.resolution()[0] + x];
        assert_eq!(at(0, 0).a(), 0, "transparent outside the sparkle");
        let (center, top, left, bottom, right) = (at(16, 16), at(16, 5), at(5, 16), at(16, 27), at(27, 16));
        assert!(center.a() == 255 && center.b() > center.r() && center.b() > center.g(), "blue core: {center:?}");
        assert!(top.a() > 200 && top.r() > top.b() && top.r() > top.g(), "red top: {top:?}");
        assert!(left.a() > 200 && left.r() > left.b() && left.g() > left.b(), "yellow left: {left:?}");
        assert!(bottom.a() > 200 && bottom.g() > bottom.r() && bottom.g() > bottom.b(), "green bottom: {bottom:?}");
        assert!(right.a() > 200 && right.b() > right.r() && right.b() > right.g(), "blue right: {right:?}");
        let mono = crate::file_icons::render_svg(GEMINI_FRAME, GEMINI_MONO_SVG, 32).unwrap();
        assert_eq!((mono.pixels()[0].a(), mono.pixels()[16 * mono.resolution()[0] + 16]), (0, Color32::WHITE));
    }

    #[test]
    fn every_agent_has_a_mark_that_is_seen() {
        for (name, frame, body) in MARKS {
            let image = crate::file_icons::render_svg(frame, body, 32).unwrap();
            let seen = image.pixels().iter().filter(|pixel| pixel.a() > 128).count();
            assert!((100..900).contains(&seen), "{name}: {seen}");
            assert!(image.pixels().iter().all(|pixel| pixel.a() < 250 || *pixel == Color32::WHITE), "{name} is white");
        }
        for agent in slop_factory_server::agents::ALL.iter().filter(|agent| agent.driver != "acp") {
            assert!(crate::composer::brand(agent.driver).is_some(), "{}", agent.driver);
        }
    }
}
