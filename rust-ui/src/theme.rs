//! Colors, fonts and icons, the same as in `apps/web/src/slopDarkTheme.ts` and `index.css`.

use eframe::egui::emath::GuiRounding as _;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Galley, Painter, Pos2, Rect,
    Stroke, Ui, Vec2,
    epaint::text::{FontTweak, HintingTarget, VariationCoords},
    pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
};
use std::sync::Arc;

pub const CANVAS: Color32 = rgb(0x0a0a0d);
pub const SURFACE: Color32 = rgb(0x08080b);
pub const SIDEBAR: Color32 = rgb(0x08080b);
pub const TEXT: Color32 = rgb(0xffffff);
pub const MUTED: Color32 = rgb(0xa8aec9);
pub const ICON: Color32 = rgb(0x8c91aa);
/// A thin line between parts. It is see-through, so it shows on black and on every gray.
pub const BORDER: Color32 = Color32::from_rgba_premultiplied(22, 22, 22, 22);
/// Lies over what is below it, for the same reason.
pub const HOVER: Color32 = Color32::from_rgba_premultiplied(26, 26, 26, 26);
pub const FOCUS: Color32 = rgb(0x5f82d8);
pub const PRIMARY: Color32 = rgb(0x0285ff);
pub const PRIMARY_HOVER: Color32 = rgb(0x0169cc);
pub const MESSAGE: Color32 = rgb(0x004f99);
pub const COMPOSER: Color32 = rgb(0x282828);
pub const COMPOSER_HOVER: Color32 = rgb(0x414141);
/// Gray things in the window itself: cards in a conversation and the strip on the message box. What floats is `POPUP`.
pub const PANEL: Color32 = COMPOSER;
/// Code in the message box.
pub const CODE_IN_BOX: Color32 = rgb(0x1e1e1e);
/// What one reads: code, commands with their output, a comment on a changed line. Close to the page, without a line.
pub const CODE: Color32 = rgb(0x151518);
/// The field in the box of a comment.
pub const FIELD: Color32 = rgb(0x232327);
/// The line between a terminal and its list or its buttons: white at 13%.
pub const EDGE: Color32 = Color32::from_rgba_premultiplied(33, 33, 33, 33);
/// Buttons and fields in the window itself.
pub const CONTROL: Color32 = rgb(0x363636);
pub const CONTROL_HOVER: Color32 = COMPOSER_HOVER;
/// The chosen part of a control, and a switch that is off.
pub const ACTIVE: Color32 = rgb(0x4d4d4d);
/// The cross on a photo, which can be white or black.
pub const CROSS: Color32 = rgb(0x5a5a5a);
pub const CROSS_HOVER: Color32 = rgb(0x6e6e6e);
pub const SUCCESS: Color32 = rgb(0x00bc7d);
pub const WARNING: Color32 = rgb(0xe0af68);
pub const WARNING_TEXT: Color32 = rgb(0xffb900);
pub const INFO: Color32 = rgb(0x2b7fff);
pub const INFO_TEXT: Color32 = rgb(0x6bb0ff);
/// Only Archive is gray.
pub const GRAY: Color32 = rgb(0xa1a1a1);
pub const ERROR: Color32 = rgb(0xdb4b4b);
pub const ERROR_TEXT: Color32 = rgb(0xff8587);
pub const LINK: Color32 = rgb(0x7aa2f7);
/// The links in a conversation, a color for each place they lead to. `links::look_of` chooses.
pub const LINK_WEB: Color32 = rgb(0x50a2ff);
pub const LINK_HERE: Color32 = rgb(0x4ade80);
pub const LINK_FILE: Color32 = rgb(0xffb454);
pub const LINK_PICTURE: Color32 = rgb(0xff8ad8);
pub const LINK_MAIL: Color32 = rgb(0xc4a1ff);
pub const LINK_THREAD: Color32 = rgb(0x52dfd7);

/// A color of a link on the blue of a message of the person.
pub fn on_message(link: Color32) -> Color32 {
    crate::motion::blend(link, Color32::WHITE, 0.4)
}

/// Everything that floats over the window: menus, lists, dialogs, sheets, notices, hints and hover cards.
pub const POPUP: Color32 = rgb(0x141417);
/// The line around it: white at 12%.
pub const POPUP_LINE: Color32 = Color32::from_rgba_premultiplied(31, 31, 31, 31);
/// A card in a sheet, one small step lighter than the sheet.
pub const POPUP_CARD: Color32 = rgb(0x1c1c20);
pub const POPUP_FIELD: Color32 = rgb(0x282828);
/// Buttons, dropdowns and key labels.
pub const POPUP_CONTROL: Color32 = rgb(0x2e2e31);
pub const POPUP_CONTROL_HOVER: Color32 = rgb(0x3b3b3f);
/// The chosen part of a control, and a switch that is off.
pub const POPUP_ACTIVE: Color32 = rgb(0x4a4a4f);
/// The row under the mouse, chosen with the keyboard or chosen in a list: `PRIMARY` at 22%.
pub const POPUP_ROW: Color32 = Color32::from_rgba_premultiplied(0, 29, 56, 56);
/// The icon, and the keys and small words, in such a row.
pub const POPUP_ROW_ICON: Color32 = INFO_TEXT;
pub const POPUP_ROW_SMALL: Color32 = rgb(0xc4dcf6);
/// The floating chat: a chat and no menu, so it is close to the page.
pub const FLOATING: Color32 = rgb(0x0e0e11);
/// The line around it: white at 14%.
pub const FLOATING_LINE: Color32 = Color32::from_rgba_premultiplied(36, 36, 36, 36);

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
    if pops(painter) { (POPUP_CONTROL, POPUP_CONTROL_HOVER) } else { (CONTROL, CONTROL_HOVER) }
}

pub fn control(painter: &Painter, hovered: bool) -> Color32 {
    let (rest, near) = controls(painter);
    if hovered { near } else { rest }
}

/// The ground of a row in a popup while it is lit.
pub fn row(painter: &Painter, rect: Rect, radius: f32, lit: bool) {
    if lit {
        fill(painter, rect, radius, POPUP_ROW);
    }
}

/// The color of an icon in such a row.
pub fn row_icon(lit: bool) -> Color32 {
    if lit { POPUP_ROW_ICON } else { MUTED }
}

/// The color of keys and small words in such a row.
pub fn row_small(lit: bool) -> Color32 {
    if lit { POPUP_ROW_SMALL } else { MUTED }
}

/// `part` of one color with the rest of another, as `color-mix` in CSS.
pub fn mix(color: Color32, part: f32, rest: Color32) -> Color32 {
    let channel = |a: u8, b: u8| (f32::from(a) * part + f32::from(b) * (1.0 - part)).round() as u8;
    Color32::from_rgb(channel(color.r(), rest.r()), channel(color.g(), rest.g()), channel(color.b(), rest.b()))
}

/// How well a color can be read on another, as WCAG counts it.
pub fn contrast(color: Color32, below: Color32) -> f32 {
    let light = |color: Color32| {
        let part = |channel: u8| {
            let share = f32::from(channel) / 255.0;
            if share <= 0.04045 { share / 12.92 } else { ((share + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(color.r()) + 0.7152 * part(color.g()) + 0.0722 * part(color.b()) + 0.05
    };
    let (one, other) = (light(color), light(below));
    one.max(other) / one.min(other)
}

/// What a word and an icon need.
pub const FOR_WORDS: f32 = 4.5;
pub const FOR_ICONS: f32 = 3.0;

/// The color, or a lighter one when it could not be read on this ground.
pub fn readable(color: Color32, below: Color32, least: f32) -> Color32 {
    let lighter = (0..=20).map(|step| mix(Color32::WHITE, step as f32 / 20.0, color));
    lighter.into_iter().find(|color| contrast(*color, below) >= least).unwrap_or(Color32::WHITE)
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
    let mut mono = Vec::new();
    if let Some(data) = system_mono(false) {
        add("mono", FontData::from_owned(data));
        mono.push("mono".to_owned());
    }
    let mut mono_bold = Vec::new();
    if let Some(data) = system_mono(true) {
        add("mono-bold", FontData::from_owned(data));
        mono_bold.push("mono-bold".to_owned());
    }
    let sans = ["inter", "inter-ext", "inter-vietnamese", "inter-greek", "inter-cyrillic"].map(str::to_owned);
    mono.extend(sans.iter().cloned());
    mono_bold.extend(mono.iter().cloned());
    for part in [CODE_IN_CHAT, CODE_IN_DRAFT] {
        for (bold, letters) in [(false, &mono), (true, &mono_bold)] {
            let line = std::iter::once(format!("line {part}"));
            fonts.families.insert(code_family(part, bold), line.chain(letters.iter().cloned()).collect());
        }
    }
    fonts.families.insert(FontFamily::Name("mono-bold".into()), mono_bold);
    fonts.families.insert(FontFamily::Proportional, sans.to_vec());
    fonts.families.insert(FontFamily::Monospace, mono);
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["lucide".into()]);
    fonts.families.insert(FontFamily::Name("brands".into()), vec!["brands".into()]);
    let italic = std::iter::once("inter-italic".to_owned()).chain(sans);
    fonts.families.insert(FontFamily::Name("italic".into()), italic.collect());
    ctx.set_fonts(fonts);
    crate::emoji::install(ctx);
    crate::copied::install(ctx);

    // `zoom.rs` has these keys, with the steps of Chrome.
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        let visuals = &mut style.visuals;
        *visuals = egui::Visuals::dark();
        visuals.panel_fill = CANVAS;
        visuals.window_fill = POPUP;
        visuals.window_stroke = Stroke::new(1.0, POPUP_LINE);
        visuals.popup_shadow = SHADOW;
        visuals.window_corner_radius = CornerRadius::same(12);
        visuals.menu_corner_radius = CornerRadius::same(8);
        style.spacing.menu_margin = egui::Margin::symmetric(10, 7);
        // Scroll bars have nothing behind them, because they also stand on gray.
        visuals.extreme_bg_color = Color32::TRANSPARENT;
        visuals.override_text_color = Some(TEXT);
        visuals.hyperlink_color = LINK;
        visuals.selection.bg_fill = tint(PRIMARY, 0.45);
        visuals.selection.stroke = Stroke::new(1.0, TEXT);
        visuals.text_cursor.stroke = Stroke::new(1.0, TEXT);
        // The closest to how Chrome draws light letters on the owner's Windows, see `specimen.rs`.
        visuals.text_options.color_transfer_function =
            egui::epaint::FontColorTransferFunction::TwoCoverageMinusCoverageSq;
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
            widget.bg_fill = tint(Color32::WHITE, light);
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
}

/// The sizes the web app uses: `sm` for most text and `xs` for details.
pub const fn sm(color: Color32) -> Type {
    Type { size: 14.0, line: 20.0, weight: 400.0, color, mono: false }
}

pub const fn xs(color: Color32) -> Type {
    Type { size: 12.0, line: 16.0, weight: 400.0, color, mono: false }
}

/// The text of a conversation.
pub const fn body(color: Color32) -> Type {
    Type { size: 14.0, line: 22.75, weight: 400.0, color, mono: false }
}

impl Type {
    pub const fn weight(mut self, weight: f32) -> Self {
        self.weight = weight;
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
            (false, _) => FontFamily::Proportional,
            (true, false) => FontFamily::Monospace,
            (true, true) => FontFamily::Name("mono-bold".into()),
        };
        TextFormat {
            font_id: FontId::new(self.size, family),
            line_height: Some(self.line),
            color: self.color,
            coords: VariationCoords::new([(b"wght", self.weight)]),
            ..TextFormat::default()
        }
    }

    /// Code among words of this look, on the same line as they are.
    pub fn code(self, part: f32) -> TextFormat {
        let font_id = FontId::new(self.size * part, code_family(part, self.weight > 600.0));
        TextFormat { font_id, ..self.format() }
    }

    /// One line, cut off with dots where it gets wider than `width`.
    pub fn lay(self, painter: &Painter, text: &str, width: f32) -> Arc<Galley> {
        let line = text.lines().next().unwrap_or_default();
        let mut job = LayoutJob::single_section(line.to_owned(), self.format());
        job.wrap =
            TextWrapping { max_width: width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
        painter.layout_job(job)
    }

    /// Several lines that wrap at `width`.
    pub fn wrap(self, painter: &Painter, text: &str, width: f32) -> Arc<Galley> {
        let mut job = LayoutJob::single_section(text.to_owned(), self.format());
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
    let rect = Rect::from_min_size(at, galley.size());
    let response = ui.interact(rect, id, egui::Sense::click_and_drag());
    if rect.is_positive() && ui.is_rect_visible(rect) {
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
        FILES '\u{e0cf}'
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
        SHIELD_ALERT '\u{e1fe}'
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
        FOLDER_GIT_2 '\u{e40a}'
        DOWNLOAD '\u{e0b2}'
        VOLUME_2 '\u{e1ab}'
        VOLUME_X '\u{e1ac}'
    }
}

const GEMINI_FRAME: &str = "-14 -14 324 326";
const GEMINI_COLOR_SVG: &str = concat!(
    r##"<defs>"##,
    r##"<mask id="m" maskUnits="userSpaceOnUse" x="-14" y="-14" width="324" height="326">"##,
    r##"<path fill="#fff" d="M141.201 4.886c2.282-6.17 11.042-6.071 13.184.148l5.985 17.37a184.004 184.004 0 0 0 111.257 113.049l19.304 6.997c6.143 2.227 6.156 10.91.02 13.155l-19.35 7.082a184.001 184.001 0 0 0-109.495 109.385l-7.573 20.629c-2.241 6.105-10.869 6.121-13.133.025l-7.908-21.296a184 184 0 0 0-109.02-108.658l-19.698-7.239c-6.102-2.243-6.118-10.867-.025-13.132l20.083-7.467A183.998 183.998 0 0 0 133.291 26.28l7.91-21.394Z"/>"##,
    r##"</mask>"##,
    r##"<radialGradient id="gr" gradientUnits="userSpaceOnUse" cx="110" cy="14" r="126">"##,
    r##"<stop offset="0%" stop-color="#FA4340"/><stop offset="48%" stop-color="#FA4340" stop-opacity="0.82"/><stop offset="100%" stop-color="#FA4340" stop-opacity="0"/>"##,
    r##"</radialGradient>"##,
    r##"<radialGradient id="gy" gradientUnits="userSpaceOnUse" cx="10" cy="149" r="108">"##,
    r##"<stop offset="0%" stop-color="#F6C013"/><stop offset="50%" stop-color="#F6C013" stop-opacity="0.85"/><stop offset="100%" stop-color="#F6C013" stop-opacity="0"/>"##,
    r##"</radialGradient>"##,
    r##"<radialGradient id="gg" gradientUnits="userSpaceOnUse" cx="110" cy="284" r="126">"##,
    r##"<stop offset="0%" stop-color="#14BB69"/><stop offset="48%" stop-color="#14BB69" stop-opacity="0.82"/><stop offset="100%" stop-color="#14BB69" stop-opacity="0"/>"##,
    r##"</radialGradient>"##,
    r##"</defs>"##,
    r##"<g mask="url(#m)">"##,
    r##"<rect x="-14" y="-14" width="324" height="326" fill="#3186FF"/>"##,
    r##"<rect x="-14" y="-14" width="324" height="326" fill="url(#gr)"/>"##,
    r##"<rect x="-14" y="-14" width="324" height="326" fill="url(#gg)"/>"##,
    r##"<rect x="-14" y="-14" width="324" height="326" fill="url(#gy)"/>"##,
    r##"</g>"##,
);
const GEMINI_MONO_SVG: &str = r##"<path fill="#fff" d="M141.201 4.886c2.282-6.17 11.042-6.071 13.184.148l5.985 17.37a184.004 184.004 0 0 0 111.257 113.049l19.304 6.997c6.143 2.227 6.156 10.91.02 13.155l-19.35 7.082a184.001 184.001 0 0 0-109.495 109.385l-7.573 20.629c-2.241 6.105-10.869 6.121-13.133.025l-7.908-21.296a184 184 0 0 0-109.02-108.658l-19.698-7.239c-6.102-2.243-6.118-10.867-.025-13.132l20.083-7.467A183.998 183.998 0 0 0 133.291 26.28l7.91-21.394Z"/>"##;

/// The rounded 4-point Google Gemini sparkle, in Google's four colors (or muted monochrome).
fn draw_gemini(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let at = center - Vec2::splat(size / 2.0);
    let (body, tint) = if color == MUTED {
        (GEMINI_MONO_SVG, color)
    } else {
        (GEMINI_COLOR_SVG, Color32::from_white_alpha(color.a()))
    };
    crate::file_icons::draw_svg_tinted(painter, at, size, (GEMINI_FRAME, body), tint);
}

impl Icon {
    pub fn draw(self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        if self.0 == '\u{e003}' {
            return draw_gemini(painter, center, size, color);
        }
        let font = FontId::new(size, FontFamily::Name("icons".into()));
        let galley = painter.layout_no_wrap(self.0.to_string(), font, color);
        let at = Align2::CENTER_CENTER.anchor_size(center, galley.size()).min;
        painter.galley(at, galley, color);
    }

    /// The marks of companies are in a font of their own.
    pub fn brand_or_icon(self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        if self.0 == '\u{e003}' {
            return draw_gemini(painter, center, size, color);
        }
        if !matches!(self.0, '\u{e000}'..='\u{e004}') || color == MUTED {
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
        let galley = painter.layout_no_wrap(even, FontId::new(size, FontFamily::Name("icons".into())), TEXT);
        let top = (center.y - galley.mesh_bounds.center().y).round_to_pixels(painter.pixels_per_point());
        egui::pos2(center.x, top + galley.size().y / 2.0)
    }
}

pub fn fill(painter: &Painter, rect: Rect, radius: f32, color: Color32) {
    painter.rect_filled(rect, CornerRadius::same(radius as u8), color);
}

/// Sets a gray thing apart from the gray below it.
pub const SHADOW: egui::Shadow =
    egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_rgba_premultiplied(0, 0, 0, 110) };

/// A panel that floats over other things, with a thin light line.
pub fn float(painter: &Painter, rect: Rect, radius: f32) {
    float_in(painter, rect, radius, POPUP, POPUP_LINE);
}

/// The same with another gray or another line.
pub fn float_in(painter: &Painter, rect: Rect, radius: f32, color: Color32, line: Color32) {
    painter.add(SHADOW.as_shape(rect, radius as u8));
    fill(painter, rect, radius, color);
    outline(painter, rect, radius, line);
}

/// The frame of a menu, a dialog or a sheet.
pub fn frame(radius: u8) -> egui::Frame {
    egui::Frame::NONE.fill(POPUP).stroke(Stroke::new(1.0, POPUP_LINE)).corner_radius(radius).shadow(SHADOW)
}

/// The line around a field in a popup while the keyboard is in it.
pub fn focus(painter: &Painter, rect: Rect, radius: f32, has_focus: bool) {
    if has_focus {
        outline_of(painter, rect, radius, 1.5, PRIMARY);
    }
}

/// A border inside the edge, as in CSS.
pub fn outline(painter: &Painter, rect: Rect, radius: f32, color: Color32) {
    outline_of(painter, rect, radius, 1.0, color);
}

pub fn outline_of(painter: &Painter, rect: Rect, radius: f32, width: f32, color: Color32) {
    painter.rect_stroke(rect, CornerRadius::same(radius as u8), Stroke::new(width, color), egui::StrokeKind::Inside);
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

    #[test]
    fn colors_mix_as_in_css() {
        // The bar of a violet project, measured in the web app.
        assert_eq!(mix(rgb(0xa684ff), 0.24, CANVAS), rgb(0x2f2747));
        assert_eq!(mix(rgb(0xa684ff), 0.45, CANVAS), rgb(0x50417a));
        assert_eq!(tint(TEXT, 0.5).a(), 128);
    }

    #[test]
    fn text_can_be_read_on_every_gray() {
        let over = |below: Color32| below.blend(HOVER);
        let mut pairs = Vec::new();
        // The window itself.
        for below in [PANEL, over(PANEL), CONTROL, CONTROL_HOVER] {
            pairs.extend([TEXT, MUTED].map(|text| (text, below)));
        }
        for below in [PANEL, over(PANEL), CONTROL] {
            pairs.extend([ERROR_TEXT, INFO_TEXT, WARNING, WARNING_TEXT].map(|text| (text, below)));
        }
        for below in [CANVAS, over(CANVAS), FLOATING, over(FLOATING), CODE, over(CODE), CODE_IN_BOX] {
            pairs.extend([TEXT, MUTED, LINK, ERROR_TEXT, INFO_TEXT, WARNING, WARNING_TEXT].map(|text| (text, below)));
            pairs.extend(crate::highlight::ALL.map(|text| (text, below)));
        }
        let links = [LINK_WEB, LINK_HERE, LINK_FILE, LINK_PICTURE, LINK_MAIL, LINK_THREAD];
        // The card at a link is a popup, and names of files stand on the light gray of code.
        for below in [CANVAS, over(CANVAS), FLOATING, over(FLOATING), POPUP] {
            pairs.extend(links.map(|text| (text, below)));
        }
        let in_code = |below: Color32| below.blend(tint(TEXT, 0.1));
        pairs.extend([CANVAS, FLOATING].map(|below| (LINK_FILE, in_code(below))));
        pairs.push((on_message(LINK_FILE), in_code(MESSAGE)));
        // A message in a side chat has no ground of its own.
        for below in [MESSAGE, CANVAS, FLOATING] {
            pairs.extend(links.map(|text| (on_message(text), below)));
        }
        pairs.push((on_message(MUTED), MESSAGE));
        pairs.extend([TEXT, MUTED, ERROR_TEXT, WARNING_TEXT].map(|text| (text, FIELD)));
        pairs.extend([ACTIVE, CROSS, CROSS_HOVER].map(|below| (TEXT, below)));
        pairs.extend(PROJECT_COLORS.map(|(_, color, _)| (TEXT, crate::bar::front_fill(color))));
        pairs.extend(crate::highlight::ALL.map(|text| (text, PANEL)));
        // What floats over it.
        for below in [POPUP, over(POPUP), POPUP_CARD, over(POPUP_CARD), POPUP_FIELD, POPUP_CONTROL] {
            pairs.extend([TEXT, MUTED, ERROR_TEXT, INFO_TEXT, WARNING, WARNING_TEXT].map(|text| (text, below)));
            pairs.push((POPUP_ROW_SMALL, below));
        }
        for below in [POPUP, POPUP_CARD, POPUP_CONTROL].map(|below| below.blend(POPUP_ROW)) {
            let small = [POPUP_ROW_ICON, POPUP_ROW_SMALL];
            pairs.extend([TEXT, WARNING_TEXT].into_iter().chain(small).map(|text| (text, below)));
        }
        pairs.extend([POPUP, POPUP_CARD].map(|below| (ERROR_TEXT, below.blend(POPUP_ROW))));
        // Lines of code that were found in the files of the project.
        for below in [POPUP, POPUP.blend(POPUP_ROW)] {
            pairs.extend(crate::highlight::ALL.map(|text| (text, below)));
        }
        pairs.push((LINK, POPUP));
        pairs.extend([TEXT, MUTED].map(|text| (text, POPUP_CONTROL_HOVER)));
        pairs.push((TEXT, POPUP_ACTIVE));
        for (text, below) in pairs {
            let found = contrast(text, below);
            assert!(found >= 4.5, "{text:?} on {below:?}: {found}");
        }
    }

    #[test]
    fn a_lit_row_is_blue_over_every_popup() {
        let [_, _, _, alpha] = POPUP_ROW.to_array();
        assert_eq!(alpha, (0.22f32 * 255.0).round() as u8);
        assert_eq!(POPUP_ROW, tint(PRIMARY, 0.22));
        assert_eq!([POPUP_LINE, FLOATING_LINE], [0.12, 0.14].map(|share| tint(TEXT, share)));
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
}
