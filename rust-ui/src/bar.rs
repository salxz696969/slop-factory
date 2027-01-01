//! What the bars of the window share: their buttons, their grounds, and the open projects.

use crate::app::{App, HEADER};
use crate::model::Project;
use crate::peek::Keyed;
use crate::reader::Hint;
use crate::theme::{self, Icon, icons, mix, sm, tint, xs};
use eframe::egui::{self, Color32, Rect, Response, Sense, Ui, Vec2, pos2, vec2};

/// The tab for work that belongs to no project.
pub const HOME: &str = "Home";

/// How wide plain shortcut keys are, as the menus show them.
pub fn keys_width(p: &egui::Painter, keys: &str) -> f32 {
    if keys.is_empty() { 0.0 } else { xs(theme::keys()).lay(p, keys, f32::INFINITY).size().x }
}

/// Keys at the right end of what they do. Gives the room they took with the gap before them, or 0.
pub fn keys(p: &egui::Painter, right: f32, y: f32, room: f32, keys: &str, lit: bool) -> f32 {
    let width = keys_width(p, keys);
    if width == 0.0 || width > room {
        return 0.0;
    }
    let color = if theme::pops(p) {
        theme::row_small(lit)
    } else if lit {
        theme::keys_lit()
    } else {
        theme::keys()
    };
    let words = xs(color).lay(p, keys, width);
    p.galley(pos2(right - width, y - words.size().y / 2.0), words, color);
    width + 12.0
}

impl App {
    /// One clickable row with an icon, a name and optional per-key caps on the right.
    pub fn action_row(&mut self, ui: &Ui, rect: Rect, icon: Icon, name: &str, command: &'static str, with_caps: bool) {
        let response = ui.interact(rect, ui.scope_id().with(("shortcut", command)), Sense::click());
        let p = ui.painter();
        let near = response.hovered();
        if near {
            theme::fill(p, rect, 8.0, theme::hover());
        }
        let icon_color = if near { theme::text() } else { theme::icon() };
        let text_color = if near { theme::text() } else { tint(theme::text(), 0.85) };
        icon.draw(p, pos2(rect.left() + 18.0, rect.center().y), 16.0, icon_color);
        let label_left = rect.left() + 36.0;
        let label = sm(text_color).weight(500.0).lay(p, name, (rect.width() - 46.0).max(20.0));
        let label_keys = if with_caps && rect.width() >= 220.0 { self.shortcuts.label(command) } else { String::new() };
        let mut cap_widths = Vec::new();
        let caps_total = if with_caps && !label_keys.is_empty() {
            let parts = crate::keys::caps(&label_keys);
            if parts.is_empty() {
                0.0
            } else {
                let mut total = 0.0;
                for (i, part) in parts.into_iter().enumerate() {
                    let w = (xs(theme::muted()).weight(500.0).lay(p, part, 80.0).size().x + 8.0).max(20.0);
                    if i > 0 {
                        total += 4.0;
                    }
                    total += w;
                    cap_widths.push((part, w));
                }
                if label.size().x + 12.0 + total + 46.0 <= rect.width() { total } else { 0.0 }
            }
        } else {
            0.0
        };
        let label_room = if caps_total > 0.0 {
            (rect.width() - 46.0 - caps_total - 12.0).max(20.0)
        } else {
            (rect.width() - 46.0).max(20.0)
        };
        let label = sm(text_color).weight(500.0).lay(p, name, label_room);
        p.galley(pos2(label_left, rect.center().y - label.size().y / 2.0), label, text_color);
        if caps_total > 0.0 {
            let mut right = rect.right() - 10.0;
            for (part, w) in cap_widths.into_iter().rev() {
                crate::palette::key_cap(ui, pos2(right - w, rect.center().y - 10.0), part, theme::muted());
                right -= w + 4.0;
            }
        }
        crate::keyboard::ring(p, &response, 6.0);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).keys(self, name, command).clicked()
            && self.run_command(ui, command)
        {
            self.log_command(command, None);
        }
    }
}

/// A square button without a frame, as `ghost` in the web app.
pub fn icon_button(ui: &Ui, rect: Rect, name: &str, icon: Icon, size: f32, color: Color32) -> Response {
    icon_control(ui, rect, name, icon, size, color).hint(name)
}

/// An icon control whose caller supplies a tooltip.
pub fn icon_control(ui: &Ui, rect: Rect, name: &str, icon: Icon, size: f32, color: Color32) -> Response {
    let since = crate::motion::mark(ui);
    let response = ui.interact(rect, ui.scope_id().with(("icon", name)), Sense::click());
    let near = crate::motion::lit(ui, &response, response.hovered());
    if near > 0.0 {
        theme::fill(ui.painter(), rect, 8.0, theme::hover().gamma_multiply(near));
    }
    let ink = if color == theme::on_primary() { color } else { crate::motion::blend(color, theme::text(), near) };
    icon.draw(ui.painter(), rect.center(), size, ink);
    crate::motion::press(ui, &response, since);
    let (enabled, name) = (ui.is_enabled(), name.to_owned());
    response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The cross at the right end of a tab, dimmer than its words until the mouse is on it. A click on it is
/// none on the tab, because it is laid over the tab.
pub fn tab_cross(ui: &Ui, tab: Rect, id: impl egui::AsIdSalt, name: &str, color: Color32) -> Response {
    let rect = square(tab.right() - 20.0, tab.center().y - 8.0, 16.0);
    let response = ui.interact(rect, ui.scope_id().with(("cross", id)), Sense::click());
    let near = response.hovered() || response.has_focus();
    if response.hovered() {
        theme::fill(ui.painter(), rect, 4.0, theme::hover());
    }
    icons::X.draw(ui.painter(), rect.center(), 12.0, if near { color } else { tint(color, 0.6) });
    let (enabled, name) = (ui.is_enabled(), name.to_owned());
    response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn square(left: f32, top: f32, size: f32) -> Rect {
    Rect::from_min_size(pos2(left, top), Vec2::splat(size))
}

/// The tab in front, and a button of the bar that is on: the color of the bar, only lighter.
pub fn front_fill(color: Color32) -> Color32 {
    // The words on it, also under the mouse, and its dim cross.
    let reads = |ground: &Color32| {
        theme::contrast(theme::text(), ground.blend(theme::hover())) >= theme::FOR_WORDS + 0.05
            && theme::contrast(ground.blend(tint(theme::text(), 0.6)), *ground) >= theme::FOR_ICONS + 0.05
    };
    let mut fills = (0..=9).rev().map(|step| mix(color, 0.05 * step as f32, theme::canvas()));
    fills.find(reads).unwrap_or_else(theme::canvas)
}

/// The grounds of the bars. `App::shades` gives them, so that they always agree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shades {
    /// The strips at the left.
    pub strip: Color32,
    /// The heading and its line.
    pub band: Color32,
    pub band_line: Color32,
    /// The open tab of the heading of a view, in the color of the project, and a button there that is on.
    pub front: Color32,
    pub on: Color32,
}

impl Shades {
    /// Home and a new tab have no color.
    pub fn gray() -> Self {
        Shades {
            strip: theme::ground(),
            band: theme::canvas(),
            band_line: theme::border(),
            front: theme::control_rest(),
            on: theme::control_rest(),
        }
    }

    pub fn of(color: Color32) -> Self {
        if !crate::look::current().project_bars {
            return Shades { front: front_fill(color), ..Shades::gray() };
        }
        // The strip, the band and the open tab, mixed into the page as they were.
        let page = theme::canvas();
        Shades {
            strip: mix(color, 0.24, page),
            band: mix(color, 0.16, page),
            band_line: mix(color, 0.35, page),
            front: mix(color, 0.45, page),
            on: mix(color, 0.32, page),
        }
    }

    /// The second bar, at the top of `area`.
    pub fn paint_band(&self, painter: &egui::Painter, area: Rect) {
        let band = area.with_max_y(area.top() + HEADER);
        crate::scene::page(painter, band);
        theme::rule(painter, band.left(), band.right(), band.bottom() - 1.0, self.band_line);
    }

    /// The old bar under the project tabs. Home is the flat gray. A project keeps its mixed band.
    pub fn paint_old_band(&self, painter: &egui::Painter, area: Rect) {
        let (fill, line) = if crate::look::is_dark() && self.band == theme::canvas() {
            (theme::rgb(0x222226), theme::rgb(0x38383d))
        } else {
            (self.band, self.band_line)
        };
        let band = area.with_max_y(area.top() + HEADER);
        theme::fill(painter, band, 0.0, fill);
        theme::rule(painter, band.left(), band.right(), band.bottom() - 1.0, line);
    }
}

/// The color and the two letters a project without an icon gets from its name.
pub fn identity(project: &Project) -> (Color32, String) {
    let seed = project.title.trim().to_lowercase();
    let seed = if seed.is_empty() { "project" } else { &seed };
    let colors = theme::PROJECT_COLORS;
    let place = seed.chars().fold(0usize, |sum, letter| (sum * 31 + letter as usize) % colors.len());
    let chosen = project.project_icon.as_ref().and_then(|icon| icon["color"].as_str());
    let color = chosen.and_then(|name| colors.iter().find(|(known, ..)| *known == name)).unwrap_or(&colors[place]);
    (theme::seen(color.1), monogram(&project.title))
}

pub fn monogram(name: &str) -> String {
    let words: Vec<Vec<char>> = name
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| word.chars().collect())
        .collect();
    let Some(first) = words.first() else { return "PR".into() };
    let digit = first[1..].iter().find(|letter| letter.is_numeric());
    let last = if words.len() > 1 { &words[words.len() - 1][0] } else { &first[first.len() - 1] };
    [first[0], *digit.unwrap_or(last)].iter().flat_map(|letter| letter.to_uppercase().take(1)).collect()
}

impl App {
    pub fn is_laptop(&self, project: &str) -> bool {
        self.laptop.as_deref() == Some(project)
    }

    pub fn project_name(&self, project: &str) -> String {
        if self.is_laptop(project) {
            return HOME.into();
        }
        self.shell.project(project).map(|project| project.title.clone()).unwrap_or_default()
    }

    /// Display label for a project tab, numbering duplicates of the same project: `Foo`, `Foo (2)`, `Foo (3)`.
    pub fn tab_label(&self, tab_id: &str) -> String {
        let Some(index) = self.stored.tabs.iter().position(|tab| tab.id == tab_id) else {
            return String::new();
        };
        let project = &self.stored.tabs[index].project;
        let base = self.project_name(project);
        let earlier = self.stored.tabs[..index].iter().filter(|tab| &tab.project == project).count();
        if earlier == 0 { base } else { format!("{base} ({})", earlier + 1) }
    }

    /// The grounds of all bars, by the project in front.
    pub fn shades(&self) -> Shades {
        let project = self.stored.active_project().and_then(|id| self.shell.project(id));
        project.map_or(Shades::gray(), |project| Shades::of(self.project_color(project)))
    }

    /// Closes a specific project tab by its tab id and remembers it for Ctrl+Shift+T.
    pub fn close_tab_by_id(&mut self, tab_id: &str) {
        if let Some(tab) = self
            .stored
            .tab(tab_id)
            .filter(|tab| self.stored.tabs.iter().filter(|it| it.project == tab.project).count() == 1)
        {
            self.put_project_away(&tab.project.clone());
        }
        let Some(place) = self.stored.tabs.iter().position(|tab| tab.id == tab_id) else { return };
        let mut removed = self.stored.tabs.remove(place);
        if self.stored.active.as_deref() == Some(tab_id) {
            removed.thread.clone_from(&self.open);
            let next =
                self.stored.tabs.get(place.min(self.stored.tabs.len().saturating_sub(1))).map(|tab| tab.id.clone());
            // The window for another project stays.
            let choosing = self.choosing;
            self.show_tab(next);
            self.choosing = choosing;
        }
        self.closed_tabs.push((place, removed));
        if self.closed_tabs.len() > 20 {
            self.closed_tabs.remove(0);
        }
    }

    /// Closes a tab matching `project_or_id` (by tab id first, then by project id).
    #[cfg(test)]
    pub fn close_tab(&mut self, project_or_id: &str) {
        if let Some(id) = self
            .stored
            .tabs
            .iter()
            .find(|tab| tab.id == project_or_id)
            .or_else(|| self.stored.tabs.iter().find(|tab| tab.project == project_or_id))
            .map(|tab| tab.id.clone())
        {
            self.close_tab_by_id(&id);
        }
    }

    /// Closes all tabs belonging to `project` (used when a project is removed).
    pub fn close_all_tabs_of_project(&mut self, project: &str) {
        let ids: Vec<String> =
            self.stored.tabs.iter().filter(|tab| tab.project == project).map(|tab| tab.id.clone()).collect();
        for id in ids {
            self.close_tab_by_id(&id);
        }
        self.closed_tabs.retain(|(_, tab)| tab.project != project);
    }

    /// Reopens the most recently closed project tab in this window.
    pub fn reopen_closed_tab(&mut self) -> bool {
        while let Some((place, mut tab)) = self.closed_tabs.pop() {
            if self.shell.project(&tab.project).is_none() {
                continue;
            }
            if self.stored.tab(&tab.id).is_some() {
                tab.id = crate::app::new_id();
            }
            let id = tab.id.clone();
            let at = place.min(self.stored.tabs.len());
            self.stored.tabs.insert(at, tab);
            self.show_tab(Some(id));
            return true;
        }
        false
    }

    pub fn close_other_tabs(&mut self, tab_id: &str) {
        let keep = self
            .stored
            .tabs
            .iter()
            .find(|tab| tab.id == tab_id)
            .or_else(|| self.stored.tabs.iter().find(|tab| tab.project == tab_id))
            .map(|tab| tab.id.clone());
        let Some(keep) = keep else { return };
        self.stored.tabs.retain(|tab| tab.id == keep);
        self.show_tab(Some(keep));
    }

    /// Asks which project to open.
    pub fn new_tab(&mut self) {
        self.choosing = true;
    }
}

pub fn menu_label(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    xs(theme::muted()).weight(500.0).within(ui.painter(), rect.min + vec2(8.0, 6.0), text, rect.width() - 16.0);
}

/// One line of a menu. Without an icon its place stays empty for a picture.
pub fn menu_item(ui: &mut Ui, icon: Option<Icon>, text: &str) -> Response {
    menu_choice(ui, icon, text, false)
}

/// The same for one of several of which one is chosen.
pub fn menu_choice(ui: &mut Ui, icon: Option<Icon>, text: &str, chosen: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let response = crate::keyboard::line(ui, response);
    crate::keyboard::named(ui, &response, text);
    let lit = chosen || response.hovered();
    menu_words(ui, rect, icon, text, lit);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(text)
}

/// What stands in a line of a menu.
pub fn menu_words(ui: &Ui, rect: Rect, icon: Option<Icon>, text: &str, lit: bool) {
    theme::row(ui.painter(), rect, 8.0, lit);
    if let Some(icon) = icon {
        icon.at(ui.painter(), rect.min + vec2(8.0, 7.0), 16.0, theme::row_icon(lit));
    }
    sm(theme::text()).within(ui.painter(), rect.min + vec2(32.0, 5.0), text, rect.width() - 40.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Key, Modifiers};

    fn named(title: &str) -> Project {
        Project { title: title.into(), ..Project::default() }
    }

    #[test]
    fn the_window_behind_plus_goes_to_a_project_or_away() {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let ctx = app.ctx.clone();
        let draw = |app: &mut App, key: Option<(Key, Modifiers)>| {
            let event = |(key, modifiers)| egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers,
            };
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0)));
            let input =
                egui::RawInput { screen_rect, events: key.map(event).into_iter().collect(), ..Default::default() };
            ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        app.close_tab("q");
        draw(&mut app, None);
        draw(&mut app, Some((Key::T, Modifiers::CTRL)));
        assert!(app.choosing && app.new_project.is_none());
        draw(&mut app, None);
        draw(&mut app, Some((Key::Escape, Modifiers::NONE)));
        assert_eq!((app.choosing, app.open.as_deref()), (false, Some("a")), "Escape goes back to the thread");
        draw(&mut app, Some((Key::T, Modifiers::CTRL)));
        draw(&mut app, None);
        draw(&mut app, None);
        // The first project has the keyboard.
        draw(&mut app, Some((Key::Enter, Modifiers::NONE)));
        assert_eq!((app.choosing, app.stored.active_project()), (false, Some("p")));
        assert_eq!(app.stored.tab_projects(), ["p"], "it was open");
        let first_id = app.stored.tabs[0].id.clone();
        app.close_other_tabs(&first_id);
        assert_eq!(
            (app.stored.tab_projects().as_slice(), app.stored.active_project()),
            (["p".to_owned()].as_slice(), Some("p"))
        );
    }

    #[test]
    fn duplicate_project_tabs_are_numbered_and_keep_independent_drafts() {
        let (mut app, _wire) = crate::app::fake::window();
        app.stored.set_draft(&app.draft_key(), "draft in tab 1".into());
        let dup_id = app.duplicate_tab("p").unwrap();
        assert_eq!(app.tab_label("p"), "p");
        assert_eq!(app.tab_label(&dup_id), "p (2)");
        assert_eq!(app.stored.draft(&app.draft_key()), "");
        app.stored.set_draft(&app.draft_key(), "draft in tab 2".into());
        app.show_tab(Some("p".into()));
        assert_eq!(app.stored.draft(&app.draft_key()), "draft in tab 1");
        app.show_tab(Some(dup_id.clone()));
        assert_eq!(app.stored.draft(&app.draft_key()), "draft in tab 2");
        // Closing tab 1 promotes tab 2 to the unnumbered label and Ctrl+Shift+T reopens tab 1.
        app.close_tab_by_id("p");
        assert_eq!(app.tab_label(&dup_id), "p");
        assert!(app.reopen_closed_tab());
        assert_eq!(app.tab_label("p"), "p");
        assert_eq!(app.tab_label(&dup_id), "p (2)");
    }

    #[test]
    fn words_and_icons_can_be_read_on_every_bar_and_each_bar_stands_apart() {
        use crate::look::{Choice, Look, Mode, THEMES, wear};
        use theme::{self, FOR_ICONS, FOR_WORDS, contrast, readable};
        for (theme, mode) in THEMES.iter().flat_map(|theme| [(theme, Mode::Dark), (theme, Mode::Light)]) {
            wear(Look::of(&Choice { theme: theme.id.into(), mode, ..Choice::default() }, true));
            let colors = theme::PROJECT_COLORS.map(|(name, color, _)| (name, Shades::of(color)));
            for (name, shades) in colors.into_iter().chain([("no project", Shades::gray())]) {
                let near = |ground: Color32| ground.blend(theme::hover());
                let mut pairs = vec![
                    (theme::text(), shades.front),
                    (theme::text(), near(shades.front)),
                    (theme::text(), shades.on),
                ];
                pairs.push((readable(theme::muted(), shades.on, FOR_WORDS), shades.on));
                for ground in [shades.band, near(shades.band)] {
                    pairs.extend([theme::text(), theme::muted(), theme::error_text()].map(|color| (color, ground)));
                }
                for (color, ground) in pairs {
                    let found = contrast(color, ground);
                    assert!(found >= FOR_WORDS, "{name}: words {color:?} on {ground:?}: {found}");
                }
                let dim = |ground: Color32| ground.blend(tint(theme::text(), 0.6));
                let mut signs = vec![(dim(shades.front), shades.front), (dim(shades.band), shades.band)];
                signs.push((shades.on.blend(tint(theme::text(), 0.8)), shades.on));
                signs.push((readable(theme::icon(), shades.on, FOR_ICONS), shades.on));
                for ground in [shades.band, near(shades.band)] {
                    signs.extend([theme::icon(), theme::success(), theme::warning_text()].map(|color| (color, ground)));
                    signs.extend([0.0, 50.0, 100.0].map(|used| (crate::limits::color(used), ground)));
                    signs.push((readable(theme::error(), near(shades.band), FOR_ICONS), ground));
                }
                for (color, ground) in signs {
                    let found = contrast(color, ground);
                    assert!(found >= FOR_ICONS, "{name}: a sign {color:?} on {ground:?}: {found}");
                }
                for (one, other) in [(shades.strip, shades.band), (shades.band.blend(shades.band_line), shades.band)] {
                    let found = contrast(one, other);
                    // Home and the page of Your colors are #08080b and #0a0a0d, closer than later themes.
                    let old_pair = theme.id == "yours" && mode == Mode::Dark && one == shades.strip;
                    assert!(
                        found > 1.02 || (old_pair && found > 1.0),
                        "{} {mode:?} {name}: {one:?} beside {other:?}: {found}",
                        theme.id
                    );
                }
            }
        }
    }

    /// The filled places of a picture of the window, without the round corners.
    fn fills(app: &mut App, size: Vec2) -> Vec<(Rect, Color32)> {
        let ctx = app.ctx.clone();
        let mut found = Vec::new();
        for step in 0..6 {
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, size));
            let time = Some(ctx.input(|input| input.time) + if step == 0 { 1.0 } else { 0.3 });
            let mut output =
                ctx.run_ui(egui::RawInput { screen_rect, time, ..Default::default() }, |ui| app.window(ui));
            output.textures_delta.clear();
            found.clear();
            let mut left: Vec<egui::Shape> = output.shapes.into_iter().map(|it| it.shape).collect();
            while let Some(shape) = left.pop() {
                match shape {
                    egui::Shape::Rect(shape) => found.push((shape.rect, shape.fill)),
                    egui::Shape::Vec(more) => left.extend(more),
                    _ => {}
                }
            }
        }
        found
    }

    #[test]
    fn the_open_view_has_the_color_of_the_open_project() {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let size = vec2(1200.0, 800.0);
        app.open_view(crate::viewers::View::File("a.rs".into()));
        for project in [Some("p"), Some("q"), None] {
            if project == Some("q") {
                app.show_project(Some("q".into()));
                app.open_view(crate::viewers::View::File("a.rs".into()));
            } else if project.is_none() {
                app.show_project(None);
            }
            let shades = app.shades();
            let fills = fills(&mut app, size);
            let band = Rect::from_min_max(pos2(app.left_room(), 0.0), pos2(size.x, HEADER + crate::viewers::TABS));
            let Some(project) = project else {
                assert_eq!(shades, Shades::gray());
                continue;
            };
            let color = front_fill(app.project_color(app.shell.project(project).unwrap()));
            let within = |place: Rect| {
                fills
                    .iter()
                    .filter(|(it, fill)| place.contains_rect(*it) && *fill == color && it.height() > 20.0)
                    .count()
            };
            assert_eq!(within(band), 1, "the open file");
        }
    }

    #[test]
    fn a_project_gets_the_letters_and_color_of_the_web_app() {
        assert_eq!(identity(&named("demo-app")), (theme::rgb(0xa684ff), "DA".into()));
        assert_eq!(identity(&named("notes")), (theme::rgb(0xff6467), "NS".into()));
        assert_eq!(monogram("web2 app"), "W2");
        assert_eq!(monogram("--"), "PR");
    }
}
