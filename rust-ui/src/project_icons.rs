//! The pictures of projects: an icon, an emoji or letters that the person chose, the icon that the project
//! itself has, or two letters of its name. And the window where the person chooses.

use crate::app::{App, Topic, new_id};
use crate::bar::{icon_button, monogram, square};
use crate::composer::{button, take_shortcut};
use crate::keyboard::field_id;
use crate::model::Project;
use crate::palette::sheet_frame;
use crate::pictures::{Picture, decode, fetch};
use crate::reader::Hint;
use crate::theme::{self, Icon, icons, sm, tint, xs};
use eframe::egui::{self, Color32, ColorImage, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Names and signs of all icons in the font: first those of today, then older names of some of them.
/// Made from `lucide-react`, so that a name chosen in the web app is found here.
const NAMES: &str = include_str!("../assets/lucide-names.txt");
/// Icons of projects are drawn small, so larger pictures need not be kept.
const SIDE: u32 = 64;
const MOST_FOUND: usize = 60;
/// So many icons are loaded side by side.
const AT_ONCE: usize = 4;

const SECTIONS: [(&str, &str); 6] = [
    (
        "Work",
        "briefcase kanban list-todo clipboard-list calendar target flag trophy presentation chart-line chart-pie \
         users message-square mail inbox megaphone handshake",
    ),
    (
        "Code",
        "folder-code code-2 terminal braces bug git-branch git-pull-request git-merge git-commit-horizontal server \
         database cpu bot sparkles workflow blocks puzzle cloud-cog",
    ),
    (
        "Files",
        "folder folder-open folder-git-2 file file-text file-code files archive book-open notebook-pen bookmark \
         image paperclip package",
    ),
    (
        "Status",
        "circle-check circle-alert circle-dot clock hourglass timer eye shield-check lock flame zap star heart pin \
         bell",
    ),
    (
        "Objects",
        "rocket wrench cog lightbulb flask-conical key palette pen-tool camera music gamepad-2 gift coffee \
         shopping-bag brain",
    ),
    ("Places", "globe-2 cloud smartphone monitor layers-3 house map compass plane leaf sun moon"),
];

const EMOJIS: [(&str, &str); 3] = [
    ("Work and tech", "💻 🖥️ ⌨️ 📱 🌐 🤖 🧠 ⚙️ 🛠️ 🧪 🗄️ ☁️ 📦 🔒"),
    ("Ideas and status", "🚀 ✨ ⚡ 🔥 💡 🧩 📊 📚"),
    ("Fun and life", "🎮 🎵 🎬 🖼️ 🛍️ 🦄 🐙 🌱"),
];

/// The icon with this name. The parts of older names can be divided in another way.
pub fn glyph(name: &str) -> Option<Icon> {
    let same = |known: &str| known.bytes().filter(|it| *it != b'-').eq(name.bytes().filter(|it| *it != b'-'));
    let line = NAMES.lines().filter_map(|line| line.split_once(' ')).find(|(known, _)| same(known))?;
    u32::from_str_radix(line.1, 16).ok().and_then(char::from_u32).map(Icon)
}

fn search(words: &str) -> Vec<&'static str> {
    let words = words.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join("-");
    let names = NAMES.lines().take_while(|line| !line.is_empty()).filter_map(|line| line.split_once(' '));
    let mut found: Vec<&str> = names.map(|(name, _)| name).filter(|name| name.contains(&words)).collect();
    // The very name comes first; the others keep the order of the alphabet.
    found.sort_by_key(|name| *name != words);
    found.truncate(MOST_FOUND);
    found
}

/// Letters as they are kept: one or two, large.
fn letters(typed: &str) -> Option<String> {
    let typed = typed.trim().to_uppercase();
    let fits = (1..=2).contains(&typed.chars().count()) && typed.chars().all(char::is_alphanumeric);
    fits.then_some(typed)
}

fn emoji(typed: &str) -> Option<&str> {
    let typed = typed.trim();
    let plain = |letter: char| letter.is_alphabetic() || letter.is_ascii() || letter.is_whitespace();
    let fits = !typed.is_empty() && typed.chars().count() <= 10 && !typed.chars().any(plain);
    fits.then_some(typed)
}

/// What the person chose for a project, if anything. Older versions kept letters with an icon.
fn chosen(project: &Project) -> Option<(&'static str, String)> {
    let icon = project.project_icon.as_ref()?;
    let text = |name: &str| icon[name].as_str().map(str::to_owned);
    match icon["kind"].as_str()? {
        "monogram" => Some(("monogram", text("text")?)),
        "emoji" => Some(("emoji", text("emoji")?)),
        "lucide" => match text("monogramText").or_else(|| text("monogram")) {
            Some(letters) => Some(("monogram", letters)),
            None => Some(("lucide", text("name")?)),
        },
        _ => None,
    }
}

fn color_named(name: &str) -> (Color32, Color32) {
    let known = theme::PROJECT_COLORS.iter().find(|(known, ..)| *known == name);
    known.map_or((theme::muted(), theme::muted()), |(_, light, strong)| (*light, *strong))
}

fn letters_tile(ui: &Ui, rect: Rect, letters: &str, color: Color32) {
    theme::fill(ui.painter(), rect, rect.width() / 4.0, tint(color, 0.14));
    let size = rect.width() * 0.59;
    let letters = sm(color).size(size, size).weight(700.0).mono().lay(ui.painter(), letters, f32::INFINITY);
    ui.painter().galley(rect.center() - letters.size() / 2.0, letters, color);
}

fn draw(ui: &Ui, rect: Rect, kind: &str, what: &str, color: Color32) {
    match kind {
        "lucide" => {
            glyph(what).unwrap_or(icons::FOLDER_CODE).draw(ui.painter(), rect.center(), rect.width(), color);
        }
        "emoji" => {
            let size = rect.height() * 0.8;
            let sign = sm(theme::text()).size(size, size).lay(ui.painter(), what, f32::INFINITY);
            ui.painter().galley(rect.center() - sign.size() / 2.0, sign, theme::text());
        }
        _ => letters_tile(ui, rect, what, color),
    }
}

fn key_of(project: &Project) -> String {
    format!("{}\n{}", project.workspace_root, project.favicon_path.as_deref().unwrap_or_default())
}

/// The icon a project has among its files. It is drawn here and nothing in it runs or loads.
fn load(address: &str) -> Result<ColorImage, String> {
    let bytes = fetch(address)?;
    if let Ok(picture) = decode(&bytes) {
        return Ok(smaller(picture));
    }
    let nothing = "The icon cannot be shown.";
    // Letters in a drawing are not drawn here. The two letters of the name say more than an empty square.
    if bytes.windows(5).any(|part| part == b"<text") {
        return Err(nothing.into());
    }
    let mut resolvers = resvg::usvg::Resolvers::default();
    resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
    let tree = resvg::usvg::Tree::from_data(&bytes, &resvg::usvg::Options::default(), &resolvers);
    let tree = tree.map_err(|_| nothing)?;
    let mut canvas = resvg::tiny_skia::Pixmap::new(SIDE, SIDE).ok_or(nothing)?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let scale = SIDE as f32 / width.max(height);
    let middle = |side: f32| (SIDE as f32 - side * scale) / 2.0;
    let place = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(middle(width), middle(height));
    resvg::render(&tree, place, &mut canvas.as_mut());
    Ok(ColorImage::from_rgba_premultiplied([SIDE as usize; 2], canvas.data()))
}

fn smaller(picture: ColorImage) -> ColorImage {
    let [width, height] = picture.resolution().map(|side| side as u32);
    if width.max(height) <= SIDE * 2 {
        return picture;
    }
    let bytes = picture.pixels().iter().flat_map(|pixel| pixel.to_srgba_unmultiplied()).collect();
    let Some(whole) = image::RgbaImage::from_raw(width, height, bytes) else { return picture };
    let small = image::DynamicImage::from(whole).resize(SIDE, SIDE, image::imageops::FilterType::Triangle);
    let small = small.into_rgba8();
    ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw())
}

impl App {
    /// Asks for the icons that the last picture wanted to show, each once, and forgets those of projects that
    /// are gone or have another icon now.
    pub fn want_project_icons(&mut self) {
        self.favicons.take_loaded(&self.ctx);
        if !self.connected {
            return;
        }
        let missed = std::mem::take(&mut *self.favicons.missed.borrow_mut());
        if missed.is_empty() {
            return;
        }
        let projects: BTreeSet<String> = self.shell.projects.iter().map(key_of).collect();
        self.favicons.keep(|key| projects.contains(key));
        let room = AT_ONCE.saturating_sub(self.favicons.loading());
        let without = self.shell.projects.iter().filter(|it| missed.contains(&key_of(it)));
        let without = without.filter(|it| self.favicons.get(&key_of(it)).is_none()).take(room);
        let wanted: Vec<_> =
            without.map(|it| (key_of(it), it.workspace_root.clone(), it.favicon_path.clone())).collect();
        for (key, folder, path) in wanted {
            self.favicons.expect(&key);
            let mut resource = json!({ "_tag": "project-favicon", "cwd": folder });
            if let Some(path) = path {
                resource["path"] = path.into();
            }
            self.ask("assets.createUrl", json!({ "resource": resource }), Topic::ProjectIcon(key));
        }
    }

    pub fn hear_project_icon(&mut self, key: String, outcome: Result<Value, String>) {
        let relative = outcome.ok().and_then(|answer| answer["relativeUrl"].as_str().map(str::to_owned));
        let end = |url: &str| url.split(['?', '#']).next().is_some_and(|url| url.ends_with("/project-favicon-missing"));
        match relative.filter(|url| !end(url)) {
            Some(relative) => {
                let address = format!("{}{relative}", self.address);
                self.favicons.load_with(&self.ctx, key, move || load(&address));
            }
            None => self.favicons.fail(&key, "This project has no icon.".into()),
        }
    }

    /// The picture of a project, or a laptop for work anywhere on the computer.
    pub fn project_icon(&self, ui: &Ui, rect: Rect, project: &str) {
        self.project_icon_in(ui, rect, project, theme::muted());
    }

    /// Asks for the picture that the project may have among its files.
    fn want_favicon(&self, ctx: &egui::Context, project: &Project) {
        let key = key_of(project);
        if self.connected && self.favicons.get(&key).is_none() {
            self.favicons.missed.borrow_mut().insert(key);
            // When several are on their way, the next one that arrives draws the window again.
            if self.favicons.loading() < AT_ONCE {
                ctx.request_repaint();
            }
        }
    }

    /// The same in a popup, where a project has no color of its own and its icon is as light as the others there.
    pub fn project_icon_in(&self, ui: &Ui, rect: Rect, project: &str, light: Color32) {
        if self.is_laptop(project) {
            icons::LAPTOP.draw(ui.painter(), rect.center(), rect.width(), light);
            return;
        }
        let Some(project) = self.shell.project(project) else { return };
        let color = if theme::pops(ui.painter()) { light } else { crate::bar::identity(project).0 };
        if let Some((kind, what)) = chosen(project) {
            draw(ui, rect, kind, &what, color);
            return;
        }
        let key = key_of(project);
        if let Some(Picture::Ready(texture)) = self.favicons.get(&key) {
            let size = texture.resolution_vec2();
            let place = Rect::from_center_size(rect.center(), size * (rect.width() / size.max_elem()));
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let shape = egui::epaint::RectShape::filled(place, place.width() / 4.0, Color32::WHITE);
            ui.painter().add(shape.with_texture(texture.id(), whole));
        } else {
            self.want_favicon(ui.ctx(), project);
            letters_tile(ui, rect, &monogram(&project.title), color);
        }
    }

    /// The same as a filled tile, for a place where the projects stand by themselves.
    pub fn project_tile(&self, ui: &Ui, rect: Rect, project: &str) {
        let Some(known) = self.shell.project(project) else { return };
        let chosen = chosen(known);
        let has_picture = matches!(self.favicons.get(&key_of(known)), Some(Picture::Ready(_)));
        if chosen.is_none() && has_picture {
            return self.project_icon(ui, rect, project);
        }
        let color = self.project_color(known);
        let radius = rect.width() * 0.27;
        if let Some(("emoji", sign)) = &chosen {
            theme::fill(ui.painter(), rect, radius, tint(color, 0.25));
            return draw(ui, rect.shrink(3.0), "emoji", sign, color);
        }
        theme::fill(ui.painter(), rect, radius, color);
        let ink = if theme::luminance(color) > 0.4 { theme::rgb(0x14161a) } else { Color32::WHITE };
        match &chosen {
            Some(("lucide", name)) => draw(ui, rect.shrink(rect.width() * 0.2), "lucide", name, ink),
            _ => {
                let letters = chosen.map_or_else(|| monogram(&known.title), |(_, letters)| letters);
                let size = rect.width() * 0.46;
                let words = sm(ink).size(size, size + 2.0).weight(700.0).lay(ui.painter(), &letters, rect.width());
                ui.painter().galley(rect.center() - words.size() / 2.0, words, ink);
            }
        }
        if !has_picture {
            self.want_favicon(ui.ctx(), known);
        }
    }

    /// The color of the bar while the tab of this project is open.
    pub fn project_color(&self, project: &Project) -> Color32 {
        // Pictures and emoji have no color of their own, so the window remembers one for them.
        match chosen(project) {
            Some((kind, _)) if kind != "emoji" => crate::bar::identity(project).0,
            _ => match self.stored.bar_colors.get(&project.id) {
                Some(name) => theme::seen(color_named(name).0),
                None => crate::bar::identity(project).0,
            },
        }
    }

    pub fn color_project(&mut self, project: &str, color: &str) {
        let Some(known) = self.shell.project(project) else { return };
        match (chosen(known), known.project_icon.clone()) {
            (Some((kind, _)), Some(mut icon)) if kind != "emoji" => {
                icon["color"] = color.into();
                self.save_project_icon(project, icon, false);
            }
            _ => {
                self.stored.bar_colors.insert(project.to_owned(), color.to_owned());
                slop_factory_server::provide_bar_colors(&self.stored.bar_colors);
            }
        }
    }

    fn save_project_icon(&mut self, project: &str, icon: Value, instead: bool) {
        let mut change = json!({
            "type": "project.update", "commandId": new_id(), "projectId": project, "projectIcon": icon,
        });
        if instead {
            change["faviconPath"] = Value::Null;
        }
        self.ask("projects.mutate", change, Topic::Action("The icon was not changed"));
    }

    pub fn open_icon_picker(&mut self, project: &str) {
        let Some(known) = self.shell.project(project) else { return };
        let (color, automatic) = crate::bar::identity(known);
        let named = theme::PROJECT_COLORS.iter().find(|(_, light, _)| *light == color).map_or("gray", |it| it.0);
        let mut picker = Picker {
            project: project.to_owned(),
            title: known.title.clone(),
            mode: 0,
            name: "folder-code".into(),
            color: named,
            letters: automatic,
            emoji: "💻".into(),
            typed_emoji: String::new(),
            words: String::new(),
        };
        match chosen(known) {
            Some(("lucide", name)) => picker.name = name,
            Some(("emoji", sign)) => (picker.mode, picker.emoji) = (1, sign),
            Some((_, letters)) => (picker.mode, picker.letters) = (2, letters),
            None => {}
        }
        self.icon_picker = Some(picker);
    }

    pub fn icon_window(&mut self, ui: &mut Ui) {
        let Some(mut picker) = self.icon_picker.take() else { return };
        let escape = ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        let enter = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let clears = escape && picker.mode == 0 && !picker.words.is_empty();
        if clears {
            picker.words.clear();
        }
        crate::pages::to_front(ui.ctx(), "project icon");
        let modal = egui::Modal::new(egui::Id::unique("project icon")).frame(sheet_frame(16));
        let shown = modal.backdrop_color(crate::palette::scrim()).show(ui.ctx(), |ui| picker.show(ui, enter));
        match shown.inner {
            Some(true) => {
                if let Some(icon) = picker.icon() {
                    self.save_project_icon(&picker.project.clone(), icon, true);
                }
            }
            Some(false) => {}
            None if (escape && !clears) || shown.backdrop_response.clicked() => {}
            None => {
                self.icon_picker = Some(picker);
                return;
            }
        }
        self.composer.focus = true;
    }
}

/// The open window for choosing, with what is chosen so far.
pub struct Picker {
    project: String,
    title: String,
    /// Icons, emoji or letters.
    mode: usize,
    name: String,
    color: &'static str,
    letters: String,
    emoji: String,
    typed_emoji: String,
    words: String,
}

/// `Folder Code` for `folder-code`.
fn title_of(name: &str) -> String {
    let word = |word: &str| {
        let mut letters = word.chars();
        letters.next().map(|first| first.to_uppercase().chain(letters).collect::<String>()).unwrap_or_default()
    };
    name.split('-').map(word).collect::<Vec<_>>().join(" ")
}

fn field(ui: &mut Ui, rect: Rect, name: &str, text: &mut String, hint: &str, left: f32) -> bool {
    theme::fill(ui.painter(), rect, 8.0, theme::popup_field());
    let edit = egui::TextEdit::singleline(text).frame(egui::Frame::NONE).margin(egui::Margin::ZERO);
    let place = rect.with_min_x(rect.left() + left).shrink2(vec2(0.0, 6.0));
    let edit = ui.put(place, edit.id(field_id(ui, name)).font(sm(theme::text()).format().font_id));
    if text.is_empty() {
        sm(theme::muted()).at(ui.painter(), place.min, hint);
    }
    theme::focus(ui.painter(), rect, 8.0, edit.has_focus());
    edit.changed()
}

/// Squares in rows of at most twelve. Gives the one that was clicked.
fn grid<'a>(ui: &mut Ui, names: &[&'a str], on: &str, paint: impl Fn(&Ui, Rect, &str, bool)) -> Option<&'a str> {
    let mut chosen = None;
    let wide = ui.max_rect().width();
    for row in names.chunks(((wide + 2.4) / 38.36).clamp(1.0, 12.0) as usize) {
        let (space, _) = ui.allocate_exact_size(vec2(wide, 38.0), Sense::hover());
        for (column, name) in row.iter().enumerate() {
            let place = square(space.left() + 2.0 + column as f32 * 38.36, space.top(), 36.0);
            let response = ui.interact(place, ui.scope_id().with(("choice", name)), Sense::click());
            let is_on = *name == on;
            theme::row(ui.painter(), place, 6.0, is_on || response.hovered());
            paint(ui, place, name, is_on || response.hovered());
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                chosen = Some(*name);
            }
        }
    }
    chosen
}

impl Picker {
    fn icon(&self) -> Option<Value> {
        match self.mode {
            0 => Some(json!({ "kind": "lucide", "name": self.name, "color": self.color })),
            1 => Some(json!({ "kind": "emoji", "emoji": emoji(&self.emoji)? })),
            _ => Some(json!({ "kind": "monogram", "text": letters(&self.letters)?, "color": self.color })),
        }
    }

    /// Gives `true` to save and `false` to close.
    fn show(&mut self, ui: &mut Ui, enter: bool) -> Option<bool> {
        let size = vec2(crate::room::width(ui.ctx(), 512.0), 317.0 + self.below());
        crate::room::dialog(ui, size, |ui, rect| self.show_in(ui, rect, enter))
    }

    /// How high the part is that each kind has for itself.
    fn below(&self) -> f32 {
        match self.mode {
            0 => 54.0 + 44.0 + 256.0,
            1 => 224.0 + 12.0 + 22.0 + 32.0,
            _ => 54.0 + 22.0 + 32.0 + 22.0,
        }
    }

    fn show_in(&mut self, ui: &mut Ui, rect: Rect, enter: bool) -> Option<bool> {
        let painter = ui.painter().clone();
        let (left, width) = (rect.left() + 25.0, rect.width() - 50.0);
        let mut y = rect.top() + 25.0;
        sm(theme::text()).size(20.0, 27.5).weight(600.0).at(&painter, pos2(left, y - 1.0), "Choose project icon");
        sm(theme::muted()).at(&painter, pos2(left, y + 35.5), "Choose an icon, emoji, or monogram.");
        let cross = square(rect.right() - 39.0, rect.top() + 11.0, 28.0);
        if icon_button(ui, cross, "Close", icons::X, 16.0, theme::muted()).clicked() {
            return Some(false);
        }
        y += 72.0;
        let card = Rect::from_min_size(pos2(left, y), vec2(width, 70.0));
        theme::fill(&painter, card, 12.0, theme::popup_card());
        let tile = square(left + 13.0, y + 13.0, 44.0);
        theme::fill(&painter, tile, 8.0, theme::popup());
        let color = color_named(self.color).0;
        let (kind, what, about) = match self.mode {
            0 => ("lucide", self.name.clone(), title_of(&self.name)),
            1 if emoji(&self.emoji).is_some() => ("emoji", self.emoji.trim().to_owned(), "Emoji".into()),
            _ => ("monogram", letters(&self.letters).unwrap_or_else(|| monogram(&self.title)), "Monogram".into()),
        };
        let side = if kind == "monogram" { 32.0 } else { 24.0 };
        draw(ui, Rect::from_center_size(tile.center(), vec2(side, side)), kind, &what, color);
        sm(theme::text()).weight(500.0).within(&painter, pos2(left + 69.0, y + 16.5), &self.title, width - 92.0);
        xs(theme::muted()).within(&painter, pos2(left + 69.0, y + 37.0), &about, width - 92.0);
        y += 86.0;

        let bar = Rect::from_min_size(pos2(left, y), vec2(width, 28.0));
        theme::fill(&painter, bar, 8.0, theme::popup_control());
        for (place, name) in ["Icons", "Emoji", "Monogram"].into_iter().enumerate() {
            let part = square(left + 2.0 + place as f32 * (width / 3.0 - 0.7), y + 2.0, 24.0)
                .with_max_x(left + place as f32 * (width / 3.0 - 0.7) + (width / 3.0 - 0.7));
            let response = ui.interact(part, ui.scope_id().with(name), Sense::click());
            let on = self.mode == place;
            if on {
                theme::fill(&painter, part, 6.0, theme::popup_active());
            }
            let color = if on || response.hovered() { theme::text() } else { theme::muted() };
            let words = sm(color).weight(500.0).lay(&painter, name, 150.0);
            painter.galley(part.center() - words.size() / 2.0, words, color);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.mode = place;
            }
        }
        y += 44.0;

        let label = |y: f32, words: &str| {
            xs(theme::muted()).weight(500.0).at(&painter, pos2(left, y), words);
        };
        if self.mode != 1 {
            label(y, "Color");
            for (place, (name, _, strong)) in theme::PROJECT_COLORS.into_iter().enumerate() {
                let step = (width / theme::PROJECT_COLORS.len() as f32).min(24.0);
                let hit = square(left + place as f32 * step, y + 22.0, 24.0);
                let response = ui.interact(hit, ui.scope_id().with(("color", name)), Sense::click());
                painter.circle_filled(hit.center(), 7.0, strong);
                if self.color == name {
                    painter.circle_stroke(hit.center(), 10.0, egui::Stroke::new(2.0, tint(theme::text(), 0.8)));
                }
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(name).clicked() {
                    self.color = name;
                }
            }
            y += 62.0 - 8.0;
        }
        match self.mode {
            0 => {
                let place = Rect::from_min_size(pos2(left, y + 8.0), vec2(width, 32.0));
                field(ui, place, "icons", &mut self.words, "Search all Lucide icons", 32.0);
                icons::SEARCH.at(&painter, place.min + vec2(10.0, 8.0), 16.0, tint(theme::text(), 0.8));
                self.icons(ui, Rect::from_min_size(pos2(left, y + 52.0), vec2(width, 256.0)), color);
            }
            1 => {
                let list = Rect::from_min_size(pos2(left, y), vec2(width, 224.0));
                self.emojis(ui, list);
                label(list.bottom() + 12.0, "Or paste any emoji");
                let place = Rect::from_min_size(pos2(left, list.bottom() + 34.0), vec2(width, 32.0));
                if field(ui, place, "emoji", &mut self.typed_emoji, "Paste an emoji", 12.0) {
                    let typed = self.typed_emoji.trim();
                    self.emoji = if typed.is_empty() { "💻".into() } else { typed.to_owned() };
                }
            }
            _ => {
                label(y + 8.0, "Letters");
                let place = Rect::from_min_size(pos2(left, y + 30.0), vec2(112.0, 32.0));
                field(ui, place, "letters", &mut self.letters, "", 12.0);
                let fits = letters(&self.letters).is_some();
                let color = if fits { theme::muted() } else { theme::error_text() };
                xs(color).at(&painter, pos2(left, y + 68.0), "One or two letters or numbers.");
            }
        }

        let foot = rect.with_min_y(rect.bottom() - 66.0);
        let shape = egui::CornerRadius { nw: 0, ne: 0, sw: 16, se: 16 };
        painter.rect_filled(foot.shrink2(vec2(1.0, 0.0)), shape, tint(theme::text(), 0.02));
        theme::rule(&painter, foot.left(), foot.right(), foot.top(), theme::border());
        let save = Rect::from_min_size(pos2(rect.right() - 114.0, foot.top() + 17.0), vec2(89.0, 32.0));
        let cancel = Rect::from_min_size(pos2(save.left() - 78.0, save.top()), vec2(70.0, 32.0));
        if button(ui, cancel, "Cancel", "Cancel", false).clicked() {
            return Some(false);
        }
        let saves = button(ui, save, "Save icon", "Save icon", true).clicked() || enter;
        (saves && self.icon().is_some()).then_some(true)
    }

    fn icons(&mut self, ui: &mut Ui, list: Rect, color: Color32) {
        let paint = |ui: &Ui, place: Rect, name: &str, lit: bool| {
            let color = if name == self.name { color } else { [theme::muted(), theme::text()][usize::from(lit)] };
            glyph(name).unwrap_or(icons::FOLDER_CODE).draw(ui.painter(), place.center(), 18.0, color);
        };
        let head = |ui: &mut Ui, words: &str| {
            let (space, _) = ui.allocate_exact_size(vec2(ui.max_rect().width(), 24.0), Sense::hover());
            xs(theme::muted()).weight(500.0).at(ui.painter(), space.min + vec2(2.0, 2.0), words);
        };
        let mut chosen = None;
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
        egui::ScrollArea::vertical().id_salt("icons").auto_shrink(false).show(&mut inside, |ui| {
            if !self.words.trim().is_empty() {
                let found = search(&self.words);
                if found.is_empty() {
                    crate::mascot::state_band(ui, 180.0, crate::mascot::Scene::Search, "No icon has this name", "");
                }
                chosen = grid(ui, &found, &self.name, paint);
                return;
            }
            let shown = SECTIONS.iter().any(|(_, names)| names.split(' ').any(|name| name == self.name));
            if !shown {
                head(ui, "Current");
                grid(ui, &[&self.name], &self.name, paint);
                ui.add_space(10.0);
            }
            for (section, names) in SECTIONS {
                head(ui, section);
                let names: Vec<&str> = names.split(' ').collect();
                chosen = grid(ui, &names, &self.name, paint).or(chosen);
                ui.add_space(10.0);
            }
        });
        if let Some(name) = chosen {
            self.name = name.to_owned();
        }
    }

    fn emojis(&mut self, ui: &mut Ui, list: Rect) {
        let mut chosen = None;
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
        egui::ScrollArea::vertical().id_salt("emojis").auto_shrink(false).show(&mut inside, |ui| {
            for (section, signs) in EMOJIS {
                let (space, _) = ui.allocate_exact_size(vec2(ui.max_rect().width(), 24.0), Sense::hover());
                xs(theme::muted()).weight(500.0).at(ui.painter(), space.min + vec2(2.0, 2.0), section);
                let signs: Vec<&str> = signs.split(' ').collect();
                let paint = |ui: &Ui, place: Rect, sign: &str, _: bool| {
                    draw(ui, place.shrink(5.5), "emoji", sign, theme::text());
                };
                chosen = grid(ui, &signs, &self.emoji, paint).or(chosen);
                ui.add_space(10.0);
            }
        });
        if let Some(sign) = chosen {
            self.emoji = sign.to_owned();
            self.typed_emoji.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_found_by_new_and_old_names() {
        assert_eq!(glyph("folder"), Some(icons::FOLDER));
        assert_eq!(glyph("clock"), Some(icons::CLOCK));
        assert_eq!(glyph("code-2"), glyph("code-xml"));
        assert_eq!(glyph("no-such-icon"), None);
        let all = SECTIONS.iter().flat_map(|(_, names)| names.split_whitespace());
        assert_eq!(all.filter(|name| glyph(name).is_none()).collect::<Vec<_>>(), Vec::<&str>::new());
        assert_eq!(search("Folder")[0], "folder");
        assert!(search("git branch").contains(&"git-branch"));
    }

    #[test]
    fn a_choice_is_kept_in_the_form_of_the_web_app() {
        let with = |icon: Value| Project { project_icon: Some(icon), ..Project::default() };
        let old = with(json!({ "kind": "lucide", "name": "folder", "monogramText": "AB", "color": "red" }));
        assert_eq!(chosen(&old), Some(("monogram", "AB".into())));
        assert_eq!(chosen(&with(json!({ "kind": "emoji", "emoji": "🚀" }))), Some(("emoji", "🚀".into())));
        assert_eq!(chosen(&with(json!({ "kind": "new" }))), None);
        assert_eq!((letters(" ab "), letters("abc"), letters("")), (Some("AB".into()), None, None));
        assert_eq!((emoji("🖥️"), emoji("a"), emoji("🚀 x")), (Some("🖥️"), None, None));
    }

    #[test]
    fn a_drawing_loads_nothing_from_elsewhere() {
        let picture = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="5" fill="#ff0000"/><image href="file:///etc/passwd" width="9" height="9"/></svg>"##;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/a.svg", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 1024]);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", picture.len());
            stream.write_all(&[head.as_bytes(), picture].concat()).unwrap();
        });
        let drawn = load(&address).unwrap();
        assert_eq!(drawn.resolution(), [64, 64]);
        assert_eq!(drawn.pixels()[64 * 10 + 5], Color32::from_rgb(255, 0, 0));
        assert_eq!(drawn.pixels()[64 * 50 + 5], Color32::TRANSPARENT);
    }
}
