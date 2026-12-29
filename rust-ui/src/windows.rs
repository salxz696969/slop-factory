//! Several windows in one program. Each has its own project tabs and its own connection; the server
//! inside, the fonts and the pictures are there once.

use crate::app::App;
use crate::composer::take_shortcut;
use crate::notices::Notices;
use crate::stored::Stored;
use crate::tab_drag::{ActiveCrossDrag, PendingDrop, TabTransfer};
use crate::theme::{self, MUTED, TEXT, icons, sm, tint, xs};
use eframe::egui::{self, Key, Modifiers, Rect, Sense, Ui, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

struct Extra {
    id: ViewportId,
    number: u64,
    builder: ViewportBuilder,
    app: Arc<Mutex<App>>,
}

/// What draws this window again when something is ready on another thread. The other windows rest.
pub fn waker(ctx: &egui::Context) -> impl Fn() + Send + 'static {
    let (ctx, window) = (ctx.clone(), ctx.viewport_id());
    move || ctx.request_repaint_of(window)
}

/// The same after a dialog of Windows. Its window comes to the front, also when another one was used meanwhile.
#[cfg(windows)]
pub fn answered(ctx: &egui::Context) -> impl Fn() + Send + 'static {
    let (ctx, window) = (ctx.clone(), ctx.viewport_id());
    move || ctx.send_viewport_cmd_to(window, ViewportCommand::Focus)
}

/// Windows that were closed in so short a time were closed as one, so they come back together.
const TOGETHER: i64 = 120_000;

/// Floating borderless preview window that tracks the cursor while dragging a tab outside any tab bar.
fn drag_preview_id() -> ViewportId {
    ViewportId::from_hash_of("tab-drag-preview")
}

/// All windows. The first one is that of the program; it lives as long as any of them.
pub struct Windows {
    pub control: crate::control::Control,
    main: App,
    extras: Vec<Extra>,
    /// How many were opened, so that no name is used again.
    count: u64,
    /// What closed windows showed, and when they were closed.
    closed: Vec<(i64, Stored)>,
    /// The windows of the last time are open again.
    restored: bool,
    quitting: bool,
    preview_open: bool,
    noted: i64,
    notices: Notices,
}

impl Windows {
    pub fn new(main: App) -> Self {
        if let Err(problem) = crate::webview::tray::show("Slop Factory", waker(&main.ctx)) {
            eprintln!("The tray icon was not shown: {problem}");
        }
        let notices = Notices::default();
        Windows {
            control: crate::control::Control::default(),
            main,
            extras: Vec::new(),
            count: 0,
            closed: Vec::new(),
            restored: false,
            quitting: false,
            preview_open: false,
            noted: 0,
            notices,
        }
    }

    fn open(&mut self, ctx: &egui::Context, mut app: App, near: Option<Rect>) {
        self.count += 1;
        let id = ViewportId::from_hash_of(("window", self.count));
        app.cross_drag = self.main.cross_drag.clone();
        app.draws_in(id);
        let last = app.stored.window;
        let size = last.map(|(size, _)| size.into()).or(near.map(|near| near.size())).unwrap_or(vec2(1200.0, 800.0));
        let mut builder = ViewportBuilder::default()
            .with_icon(crate::icon())
            .with_title("Slop Factory")
            .with_inner_size(size)
            .with_maximized(last.is_some_and(|(_, full)| full))
            .with_min_inner_size(crate::zoom::SMALLEST);
        if let Some(pos) = app.stored.window_pos {
            builder = builder.with_position(pos);
        } else if let Some(near) = near {
            builder = builder.with_position(near.min + vec2(32.0, 32.0));
        }
        self.extras.push(Extra { id, number: self.count, builder, app: Arc::new(Mutex::new(app)) });
        ctx.request_repaint();
    }

    /// Closing the first window must not end the others, so it takes over what the newest one shows.
    fn close_main(&mut self, ctx: &egui::Context) {
        let Some(extra) = self.extras.pop() else { return };
        self.main.cross_drag.lock().unwrap_or_else(PoisonError::into_inner).remove_window(extra.id);
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        let place = ctx.input_for(extra.id, |input| input.viewport().outer_rect.zip(input.viewport().inner_rect));
        let mut other = extra.app.lock().unwrap_or_else(PoisonError::into_inner);
        self.main.change_places(&mut other);
        self.main.draws_in(ViewportId::ROOT);
        other.leave();
        // What was typed in a closed window and not sent is still there in the first one.
        self.main.adopt(&mut other);
        self.closed.push((self.main.now, other.stored.as_other()));
        if let Some((outer, inner)) = place {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(outer.min));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(inner.size()));
        }
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }
}

impl Windows {
    /// Opens the windows of the last time, once the first one is signed in.
    fn restore(&mut self, ctx: &egui::Context) {
        if self.restored || !self.main.connected {
            return;
        }
        self.restored = true;
        let files = std::iter::once(&self.main.stored).chain(&self.main.stored.others);
        let mut named: Vec<_> = files.flat_map(Stored::named_files).collect();
        named.extend(self.main.attachments.kept().into_values().flatten().map(|file| file.path));
        crate::attach::delete_forgotten(&self.main.stored.folder, &named);
        let mut near = ctx.input(|input| input.viewport().outer_rect);
        for mut stored in std::mem::take(&mut self.main.stored.others) {
            stored.sessions.clone_from(&self.main.stored.sessions);
            stored.started = true;
            stored.folder.clone_from(&self.main.stored.folder);
            let mut app = App::with(ctx, stored, self.main.address.clone());
            app.tips.shared = self.main.tips.shared.clone();
            app.update = self.main.update.share();
            self.open(ctx, app, near);
            near = near.map(|near| near.translate(vec2(32.0, 32.0)));
        }
    }

    /// Notes which windows are open, for the next start.
    fn note(&mut self) {
        if !self.restored {
            return;
        }
        let now = self.main.now;
        self.closed.retain(|(at, _)| now - at < TOGETHER);
        let open =
            self.extras.iter().map(|extra| extra.app.lock().unwrap_or_else(PoisonError::into_inner).stored.as_other());
        self.main.stored.others = open.chain(self.closed.iter().map(|(_, stored)| stored.clone())).collect();
        self.noted = now;
    }

    /// Tells the person about threads while the app is not in front, and opens the one whose notification was clicked.
    pub fn notify(&mut self, ctx: &egui::Context) {
        let mut in_app = self.main.is_in_front(ViewportId::ROOT);
        let mut seen: Vec<String> = self.main.thread_in_front(ViewportId::ROOT).into_iter().collect();
        for extra in &self.extras {
            let app = extra.app.lock().unwrap_or_else(PoisonError::into_inner);
            in_app |= app.is_in_front(extra.id);
            seen.extend(app.thread_in_front(extra.id));
        }
        self.notices.follow(&self.main.shell, in_app, &seen, ctx);
        while let Some(thread) = self.notices.clicked() {
            self.show_clicked(ctx, &thread);
        }
    }

    /// Handles clicks on the Windows tray icon, also while the window is minimized.
    fn follow_tray(&mut self, ctx: &egui::Context) {
        for action in crate::webview::tray::take() {
            match action {
                crate::webview::tray::Action::Open => {
                    if let Some(window) = self.main.browser.window() {
                        crate::webview::notices::bring_to_front(window);
                    } else {
                        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
                    }
                    ctx.request_repaint_of(ViewportId::ROOT);
                }
                crate::webview::tray::Action::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
                }
            }
        }
    }

    #[cfg(all(test, not(windows)))]
    pub fn first(&mut self) -> &mut App {
        &mut self.main
    }

    /// The window that shows the thread comes to the front, or else one with a tab of its project.
    fn show_clicked(&mut self, ctx: &egui::Context, thread: &str) {
        let Some(project) = self.main.shell.threads.get(thread).map(|thread| thread.project_id.clone()) else { return };
        let fits = |app: &App| match app.open.as_deref() == Some(thread) && !app.choosing {
            true => 2,
            false => i32::from(app.stored.has_project(&project)),
        };
        let mut best = (fits(&self.main), None);
        for extra in &self.extras {
            let other = fits(&extra.app.lock().unwrap_or_else(PoisonError::into_inner));
            if other > best.0 {
                best = (other, Some(extra));
            }
        }
        match best.1 {
            Some(extra) => {
                extra.app.lock().unwrap_or_else(PoisonError::into_inner).come_with(ctx, extra.id, thread);
            }
            None => self.main.come_with(ctx, ViewportId::ROOT, thread),
        }
    }
    fn extract_from(&mut self, source: ViewportId, tab_id: &str, copy: bool) -> Option<TabTransfer> {
        if source == ViewportId::ROOT {
            return self.main.extract_tab(tab_id, copy);
        }
        let extra = self.extras.iter().find(|extra| extra.id == source)?;
        extra.app.lock().unwrap_or_else(PoisonError::into_inner).extract_tab(tab_id, copy)
    }

    fn apply_to(&mut self, target: ViewportId, transfer: TabTransfer, insert_at: Option<usize>) -> bool {
        if target == ViewportId::ROOT {
            self.main.apply_tab_transfer(transfer, insert_at);
            return true;
        }
        if let Some(extra) = self.extras.iter().find(|extra| extra.id == target) {
            extra.app.lock().unwrap_or_else(PoisonError::into_inner).apply_tab_transfer(transfer, insert_at);
            return true;
        }
        false
    }

    /// Executes a completed cross-window tab drop (detach into a new window or merge into another window).
    fn finish_cross_drag(&mut self, ctx: &egui::Context) {
        let pending = self.main.cross_drag.lock().unwrap_or_else(PoisonError::into_inner).pending.take();
        let Some(pending) = pending else { return };
        match pending {
            PendingDrop::Detach { source, tab_id, copy, pos_points } => {
                let Some(transfer) = self.extract_from(source, &tab_id, copy) else { return };
                let mut app = self.main.beside(None);
                app.choosing = false;
                app.stored.window_pos = Some([pos_points.x.round(), pos_points.y.round()]);
                app.apply_tab_transfer(transfer, Some(0));
                let near = ctx.input_for(source, |input| input.viewport().outer_rect);
                self.open(ctx, app, near);
                ctx.request_repaint_of(source);
            }
            PendingDrop::Merge { source, target, tab_id, insert_at, copy } => {
                if source == target {
                    return;
                }
                let Some(transfer) = self.extract_from(source, &tab_id, copy) else { return };
                if self.apply_to(target, transfer, Some(insert_at)) {
                    ctx.send_viewport_cmd_to(target, ViewportCommand::Focus);
                    ctx.request_repaint_of(target);
                    ctx.request_repaint_of(source);
                }
            }
        }
    }

    fn reopen_closed_window(&mut self, ctx: &egui::Context, near: Option<Rect>) {
        let Some((_, mut stored)) = self.closed.pop() else { return };
        stored.sessions.clone_from(&self.main.stored.sessions);
        stored.started = true;
        stored.folder.clone_from(&self.main.stored.folder);
        let mut app = App::with(ctx, stored, self.main.address.clone());
        app.is_guest = true;
        app.tips.shared = self.main.tips.shared.clone();
        app.update = self.main.update.share();
        self.open(ctx, app, near);
    }

    /// Shows a live floating miniature window following the cursor while a tab is dragged outside any tab strip.
    /// Automatically hides when the tab snaps into another window's tab bar or when the drag ends.
    fn show_drag_preview(&mut self, ctx: &egui::Context) {
        let active = self.main.cross_drag.lock().unwrap_or_else(PoisonError::into_inner).active.clone();
        let id = drag_preview_id();
        let Some(drag) = active.filter(|drag| drag.target.is_none()) else {
            if std::mem::replace(&mut self.preview_open, false) {
                ctx.send_viewport_cmd_to(id, ViewportCommand::Close);
            }
            return;
        };
        let pos = pos2((drag.screen_points.x - drag.grab_x - 76.0).max(0.0), (drag.screen_points.y - 22.0).max(0.0));
        let size = vec2(380.0, 240.0);
        let builder = ViewportBuilder::default()
            .with_decorations(false)
            .with_always_on_top()
            .with_mouse_passthrough(true)
            .with_taskbar(false)
            .with_active(false)
            .with_resizable(false)
            .with_inner_size(size)
            .with_position(pos);
        if self.preview_open {
            ctx.send_viewport_cmd_to(id, ViewportCommand::OuterPosition(pos));
        }
        self.preview_open = true;
        let preview = drag.clone();
        ctx.show_viewport_deferred(id, builder, move |ui, _| {
            paint_tear_off_preview(ui, &preview);
        });
    }
}

fn paint_tear_off_preview(ui: &Ui, drag: &ActiveCrossDrag) {
    let area = ui.max_rect();
    let p = ui.painter();
    let shades = crate::bar::Shades::of(drag.color);
    // Window body
    theme::fill(p, area, 10.0, theme::CANVAS);
    // Project-colored top tab strip
    let strip = area.with_max_y(area.top() + 42.0);
    theme::fill(p, strip, 0.0, shades.strip);
    theme::rule(p, strip.left(), strip.right(), strip.bottom() - 1.0, shades.strip_line);
    // Home tab stub
    let home = Rect::from_min_size(pos2(area.left() + 14.0, area.top() + 7.0), vec2(58.0, 28.0));
    xs(MUTED).weight(500.0).at(p, home.min + vec2(10.0, 6.0), "Home");
    // Dragged tab highlighted directly under the cursor
    let tab_w = drag.tab_width.clamp(96.0, 210.0);
    let tab = Rect::from_min_size(pos2(area.left() + 76.0, area.top() + 7.0), vec2(tab_w, 28.0));
    theme::fill(p, tab, 8.0, shades.strip_front);
    p.circle_filled(pos2(tab.left() + 18.0, tab.center().y), 6.0, drag.color);
    sm(TEXT).weight(600.0).within(p, pos2(tab.left() + 30.0, tab.top() + 4.0), &drag.label, tab_w - 40.0);
    // Secondary band
    let band = Rect::from_min_size(pos2(area.left(), strip.bottom()), vec2(area.width(), 28.0));
    theme::fill(p, band, 0.0, shades.band);
    theme::rule(p, band.left(), band.right(), band.bottom() - 1.0, shades.band_line);
    // Miniature sidebar + composer skeleton so it reads as a real window
    let side = Rect::from_min_max(pos2(area.left(), band.bottom()), pos2(area.left() + 92.0, area.bottom()));
    theme::fill(p, side, 0.0, theme::SIDEBAR);
    theme::rule(p, side.right(), side.right(), side.top(), theme::BORDER);
    for row in 0..3 {
        let top = side.top() + 12.0 + row as f32 * 34.0;
        let card = Rect::from_min_size(pos2(side.left() + 10.0, top), vec2(72.0, 24.0));
        theme::fill(p, card, 6.0, tint(TEXT, 0.06));
    }
    let composer =
        Rect::from_min_size(pos2(side.right() + 20.0, area.bottom() - 62.0), vec2(area.width() - 132.0, 42.0));
    theme::fill(p, composer, 10.0, theme::COMPOSER);
    // Subtle action badge in bottom-right corner
    let badge_text = if drag.copy { "+ Copy to new window" } else { "New window" };
    let badge = xs(theme::INFO_TEXT).weight(600.0).lay(p, badge_text, 180.0);
    let badge_pos = pos2(area.right() - badge.size().x - 14.0, band.center().y - badge.size().y / 2.0);
    p.galley(badge_pos, badge, theme::INFO_TEXT);
    // Crisp window outline
    theme::outline(p, area.shrink(0.5), 10.0, tint(drag.color, 0.55));
}

impl eframe::App for Windows {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.control.input(ctx, raw, || {
            std::iter::once((0, ViewportId::ROOT))
                .chain(self.extras.iter().map(|extra| (extra.number, extra.id)))
                .collect()
        });
    }

    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let is_hidden = |id| ctx.input_for(id, |input| input.viewport().visible()) == Some(false);
        self.main.listen_hidden();
        self.main.expire_cli();
        self.main.follow_update();
        // Agents go on using their pages while a window is hidden and nothing is drawn.
        if is_hidden(ViewportId::ROOT) {
            self.main.serve_agents(ctx);
        }
        for extra in &self.extras {
            // Those that can be seen are drawn when they have news, and listen then.
            let mut app = extra.app.lock().unwrap_or_else(PoisonError::into_inner);
            app.expire_cli();
            if is_hidden(extra.id) {
                app.listen_hidden();
                app.serve_agents(ctx);
            } else if app.browser.has_pages() {
                // News of any web page wakes only the first window.
                ctx.request_repaint_of(extra.id);
            }
        }
        self.notify(ctx);
        self.follow_tray(ctx);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        // Nobody would hear a click on them any more.
        crate::webview::notices::clear();
        crate::webview::tray::clear();
        for extra in &self.extras {
            extra.app.lock().unwrap_or_else(PoisonError::into_inner).leave();
        }
        let end = Instant::now() + Duration::from_millis(500);
        for extra in &self.extras {
            extra.app.lock().unwrap_or_else(PoisonError::into_inner).end_log(end);
        }
        crate::safe::close(&self.main.stored.folder);
        // After the last answers, so that it holds what did not arrive.
        self.note();
        self.main.leave();
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.control.draw.handle(&mut self.main, ui);
        // For an update or Quit from the tray all windows close, and the next start opens them again.
        let closes =
            !self.quitting && !self.main.update.is_closing() && ctx.input(|input| input.viewport().close_requested());
        if !self.extras.is_empty() && closes {
            self.close_main(&ctx);
        }
        self.restore(&ctx);
        if self.main.now - self.noted > 1_000 {
            self.note();
        }
        self.main.has_closed_windows = !self.closed.is_empty();
        self.main.window(ui);
        let mut reopen_window = std::mem::take(&mut self.main.wants_reopen_window);
        let new = std::mem::take(&mut self.main.wanted_windows);
        let mut wanted: Vec<_> = new.into_iter().map(|project| self.main.beside(project)).collect();
        for _ in 0..self.control.take_new_windows() {
            let mut app = self.main.beside(None);
            app.choosing = false;
            wanted.push(app);
        }
        let mut near = ctx.input(|input| input.viewport().outer_rect);
        let has_closed_windows = !self.closed.is_empty();
        self.extras.retain(|extra| {
            let mut app = extra.app.lock().unwrap_or_else(PoisonError::into_inner);
            app.has_closed_windows = has_closed_windows;
            if std::mem::take(&mut app.wants_reopen_window) {
                reopen_window = true;
            }
            let new = std::mem::take(&mut app.wanted_windows);
            if !new.is_empty() {
                near = ctx.input_for(extra.id, |input| input.viewport().outer_rect);
                wanted.extend(new.into_iter().map(|project| app.beside(project)));
            }
            if app.closed {
                self.main.cross_drag.lock().unwrap_or_else(PoisonError::into_inner).remove_window(extra.id);
                app.leave();
                // What was typed there and not sent is still there in the first one.
                self.main.adopt(&mut app);
                self.closed.push((self.main.now, app.stored.as_other()));
                return false;
            }
            true
        });
        self.finish_cross_drag(&ctx);
        if reopen_window {
            self.reopen_closed_window(&ctx, near);
        }
        self.show_drag_preview(&ctx);
        for app in wanted {
            self.open(&ctx, app, near);
        }
        for extra in &self.extras {
            let app = extra.app.clone();
            let control = self.control.draw.clone();
            ctx.show_viewport_deferred(extra.id, extra.builder.clone(), move |ui, _| {
                let mut app = app.lock().unwrap_or_else(PoisonError::into_inner);
                app.expire_cli();
                control.handle(&mut app, ui);
                if ui.input(|input| input.viewport().close_requested()) {
                    app.closed = true;
                }
                app.window(ui);
                if app.closed || !app.wanted_windows.is_empty() {
                    ui.ctx().request_repaint_of(ViewportId::ROOT);
                }
            });
        }
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        crate::webview::tray::clear();
    }
}

impl App {
    /// Opens another window, for this project or for one that is chosen there.
    pub fn open_window(&mut self, project: Option<String>) {
        self.wanted_windows.push(project);
        self.ctx.request_repaint();
    }

    /// The state of a new window next to this one.
    fn beside(&self, project: Option<String>) -> App {
        let stored = self.stored.for_another(project.clone());
        let mut app = App::with(&self.ctx, stored, self.address.clone());
        app.choosing = project.is_none();
        app.is_guest = true;
        app.tips.shared = self.tips.shared.clone();
        app.update = self.update.share();
        app.cross_drag = self.cross_drag.clone();
        app
    }

    /// The page of a new window or new tab: the project it is for.
    /// Any non-archived project can be opened, even if it is already open in another tab.
    pub fn choose_project(&mut self, ui: &mut Ui, area: Rect) {
        let laptop = self.laptop.clone();
        let projects =
            self.shell.projects.iter().filter(|it| it.archived_at.is_none() && Some(&it.id) != laptop.as_ref());
        let choices: Vec<(String, String)> = projects.map(|it| (it.id.clone(), it.title.clone())).collect();
        let painter = ui.painter().clone();
        let hint: &[&str] = if choices.is_empty() {
            &["No projects yet. Add one below,", "or press Esc to go back."]
        } else {
            &["Press Esc to go back."]
        };
        let height = 100.0 + hint.len() as f32 * 20.0 + choices.len() as f32 * 42.0 + 36.0;
        let wide = (area.width() - 40.0).min(384.0);
        let left = area.center().x - wide / 2.0;
        let mut top = (area.center().y - height / 2.0).max(area.top() + 24.0);
        let mut middle = |look: theme::Type, words: &str, down: f32| {
            let words = look.lay(&painter, words, area.width() - 40.0);
            painter.galley(pos2(area.center().x - words.size().x / 2.0, top), words, look.color);
            top += down;
        };
        let title = sm(TEXT).size(30.0, 36.0).weight(600.0);
        middle(title, "Which project", 36.0);
        middle(title, "is this tab for?", 40.0);
        for words in hint {
            middle(sm(MUTED), words, 20.0);
        }
        top += 24.0;
        let list = Rect::from_min_max(pos2(left, top), pos2(left + wide, area.bottom() - 16.0));
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
        let mut chosen = None;
        let mut add = false;
        egui::ScrollArea::vertical().id_salt("choose").auto_shrink(false).show(&mut inside, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // The ring around the line with the keyboard is a little larger than the line.
            ui.set_clip_rect(ui.clip_rect().expand(4.0));
            let mut first = None;
            for (id, title) in &choices {
                let (space, response) = ui.allocate_exact_size(vec2(wide, 42.0), Sense::click());
                let row = space.with_max_y(space.bottom() - 6.0);
                theme::fill(ui.painter(), row, 8.0, theme::control(ui.painter(), response.hovered()));
                crate::keyboard::ring(ui.painter(), &response, 8.0);
                self.project_icon(ui, crate::bar::square(row.left() + 12.0, row.top() + 8.0, 20.0), id);
                sm(TEXT).weight(500.0).within(ui.painter(), row.min + vec2(40.0, 8.0), title, wide - 54.0);
                first.get_or_insert(response.id);
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    chosen = Some(id.clone());
                }
            }
            let (space, response) = ui.allocate_exact_size(vec2(131.5, 36.0), Sense::click());
            let row = space.with_min_y(space.top() + 8.0);
            if response.hovered() {
                theme::fill(ui.painter(), row, 8.0, theme::HOVER);
            }
            crate::keyboard::ring(ui.painter(), &response, 8.0);
            icons::FOLDER_PLUS.at(ui.painter(), row.min + vec2(8.0, 6.0), 16.0, TEXT);
            sm(TEXT).weight(500.0).at(ui.painter(), row.min + vec2(28.0, 4.0), "New project…");
            // The keyboard begins at the first line, and the arrows go on from there.
            if ui.memory(|memory| memory.focused()).is_none() {
                ui.memory_mut(|memory| memory.request_focus(first.unwrap_or(response.id)));
            }
            add = response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        });
        if ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape)) {
            self.choosing = false;
        }
        if add {
            self.choosing = false;
            self.open_add_project();
        }
        if let Some(id) = chosen {
            self.open_new_project_tab(id, None, None);
        }
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use crate::app::fake;
    use crate::webview::tray::{Action, shown, trigger};

    #[test]
    fn tray_shows_with_windows_and_clears_on_drop() {
        let (app, _wire) = fake::window();
        let ctx = app.ctx.clone();
        let mut windows = Windows::new(app);
        assert_eq!(shown().as_deref(), Some("Slop Factory"));
        trigger(Action::Open);
        windows.follow_tray(&ctx);
        assert!(!windows.quitting);
        trigger(Action::Quit);
        windows.follow_tray(&ctx);
        assert!(windows.quitting);
        drop(windows);
        assert_eq!(shown(), None);
    }
}
