//! The browser beside a thread: its tabs, what they do and where their pages belong. The pages themselves
//! are in `slop_factory_webview`, and `browser_view.rs` draws what is around them.

use crate::addresses;
use crate::app::{App, new_id};
use crate::covers;
use crate::log::Area;
use crate::viewers::View;
use crate::webview::{self, Action, Chord, Event, Nav, PageId, Place, Profile, Setup, State, Window, rules::Closed};
use eframe::egui::{self, Key, Modifiers, Rect, TextureHandle, Ui};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};

/// The steps of the zoom, as in Chromium.
pub const ZOOM: [f64; 17] = [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];
/// The profile of a page that leaves nothing behind.
pub const INCOGNITO: &str = "incognito";
pub const DEFAULT: &str = "default";
const MOST_VISITS: usize = 50;
const MOST_PROJECTS: usize = 20;
const MOST_PROFILES: usize = 24;
/// So long after the last thing that an agent did, the keyboard is not taken for that of a person.
pub const AGENT_HOLDS: i64 = 1_500;

/// A page that was visited, for the start page of the browser.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Visit {
    pub url: String,
    pub title: String,
    pub at: i64,
}

/// A saved bookmark, shown on the start page and toggled with the star in the address bar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
}

/// What is known of a tab at the next start.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptTab {
    pub url: String,
    pub title: String,
    pub profile: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub tabs: BTreeMap<String, KeptTab>,
    /// The open tabs of the browser, in order.
    pub order: Vec<String>,
    /// Which of those tabs is in front.
    pub active: usize,
    /// Whether the browser is on the screen.
    pub open: bool,
    /// The visited pages of each project, the last one first.
    pub visits: BTreeMap<String, Vec<Visit>>,
    /// Saved bookmarks, newest first.
    pub bookmarks: Vec<Bookmark>,
    /// The person's own profiles: id and name.
    pub profiles: Vec<(String, String)>,
}

impl Kept {
    /// What a new window knows from the start.
    pub fn for_another(&self) -> Kept {
        Kept { tabs: BTreeMap::new(), order: Vec::new(), active: 0, open: false, ..self.clone() }
    }

    /// Takes over what a window knew that closes.
    pub fn adopt(&mut self, other: &mut Kept) {
        for (project, visits) in std::mem::take(&mut other.visits) {
            let own = self.visits.entry(project).or_default();
            for visit in visits {
                match own.iter_mut().find(|known| known.url == visit.url) {
                    Some(known) if known.at < visit.at => *known = visit,
                    Some(_) => {}
                    None => own.push(visit),
                }
            }
            own.sort_by_key(|visit| std::cmp::Reverse(visit.at));
            own.truncate(MOST_VISITS);
        }
        for bookmark in std::mem::take(&mut other.bookmarks) {
            if !self.bookmarks.iter().any(|known| known.url == bookmark.url) {
                self.bookmarks.push(bookmark);
            }
        }
        for profile in std::mem::take(&mut other.profiles) {
            if !self.profiles.iter().any(|(id, _)| *id == profile.0) {
                self.profiles.push(profile);
            }
        }
    }
}

/// A file that a page wants to save.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub number: u64,
    pub name: String,
    pub from: String,
    /// A question about the camera, the microphone, the place or the clipboard, by that name, instead of a file.
    pub permission: Option<String>,
}

#[derive(Default)]
pub struct Tab {
    pub page: Option<PageId>,
    /// Empty as long as the tab shows the start page.
    pub url: String,
    pub title: String,
    pub loading: bool,
    /// When loading began, for the line that grows.
    pub since: f64,
    /// The name Chromium has for what went wrong.
    pub failed: Option<String>,
    /// Why there can be no page at all.
    pub gone: Option<String>,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub zoom: f64,
    /// When the zoom changed last, because it is shown for a moment.
    pub zoomed: f64,
    pub muted: bool,
    pub audible: bool,
    pub profile: String,
    pub icon: Option<TextureHandle>,
    /// Stands in for the page while a dialog dims it.
    pub picture: Option<TextureHandle>,
    picture_asked: bool,
    pub wanted: VecDeque<Wanted>,
    /// The tab whose page opened this one.
    opener: Option<String>,
    /// The thread that this tab belongs to on the server, if any.
    pub thread: Option<String>,
    /// More is told about what went wrong.
    pub details: bool,
    /// What the server calls this tab, once it knows it.
    pub server: Option<String>,
    /// The server was asked to take it on.
    pub offered: bool,
    /// The question of an agent that is answered as soon as the server knows the tab.
    pub opened_for: Option<u64>,
    /// An agent works with the page, so it is there also while nobody sees it.
    pub by_agent: bool,
    /// When an agent did something in the page last.
    pub agent_at: i64,
    /// The account of the agent that uses the page, as the server names it.
    pub agent_name: Option<String>,
    /// Where the page was last. Hidden pages keep their size.
    place: webview::Area,
    /// How much larger than usual it was drawn there, in thousandths.
    grown: u32,
}

/// Stands in for the page while two fingers make the window larger or smaller. A page lays itself out again for each
/// size in its own time, so it would lag behind the window, and many sites would take it for a narrow one meanwhile.
#[derive(Default)]
struct Still {
    tab: String,
    /// The site that the pictures are from.
    url: String,
    /// Pictures of the page, with the share of it that each one shows. A magnified page is seen only in part, so the
    /// picture of all of it is kept below that of the part.
    pieces: Vec<(Rect, TextureHandle)>,
    /// Until when they are shown, while they are.
    until: Option<f64>,
    /// The window was drawn with them, so the page above them can go.
    drawn: bool,
    /// The tab came to the screen while the size changed. What the screen shows there may be another page.
    late: bool,
    /// The page had the keyboard or was about to get it. A page that is not seen cannot have it.
    had_keyboard: bool,
}

/// What happens to the page on the screen while the size of the window's content changes.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    /// It is seen in its place.
    Live,
    /// Its picture was taken, but is not on the screen yet, so the page stays where it is.
    Taken,
    /// Its picture is seen. The page itself stays as it was.
    Waits,
    /// Its picture is seen, while the page gets its new size once.
    Settles,
}

/// How long a page has to draw itself in a new size, in seconds.
const SETTLES: f64 = 0.3;

impl Tab {
    fn new(url: &str, profile: &str) -> Self {
        // The size of a page that nobody has seen yet.
        let place = webview::Area { x: 0, y: 0, width: 1280, height: 800 };
        Tab { url: url.into(), profile: profile.into(), zoom: 1.0, zoomed: f64::MIN, place, ..Tab::default() }
    }

    pub fn name(&self) -> String {
        match self.title.trim() {
            "" => addresses::host(&self.url).filter(|host| !host.is_empty()).unwrap_or_else(|| "Browser".into()),
            title => title.to_owned(),
        }
    }

    /// A page is there and shows something that menus can act on.
    pub fn is_live(&self) -> bool {
        self.page.is_some() && self.failed.is_none()
    }

    fn take(&mut self, state: State, now: f64) {
        let loads = state.nav == Nav::Loading;
        if loads && !self.loading {
            self.since = now;
        }
        self.failed = match state.nav {
            Nav::Failed(reason) => Some(reason),
            _ => None,
        };
        if self.zoom != state.zoom {
            (self.zoom, self.zoomed) = (state.zoom, now);
        }
        // The page before the first one has no address that anybody typed.
        if !(state.url.is_empty() || state.url == "about:blank" && self.opener.is_none()) {
            self.url = state.url;
        }
        (self.title, self.loading) = (state.title, loads);
        (self.can_go_back, self.can_go_forward) = (state.can_go_back, state.can_go_forward);
        (self.muted, self.audible) = (state.muted, state.audible);
    }
}

#[derive(Default)]
pub struct FindWords {
    pub tab: String,
    pub text: String,
    pub fresh: bool,
    /// The page had the keyboard before, so it gets it back when the field closes.
    from_page: bool,
    /// The match on the screen and how many there are.
    pub found: Option<(i32, i32)>,
}

/// All of the browser that belongs to one window.
pub struct Browser {
    /// Tells the windows of this program apart.
    pub number: u64,
    /// The thread of each tab that the server knows, also when the thread is gone here.
    pub threads: HashMap<String, String>,
    pub tabs: HashMap<String, Tab>,
    /// The tabs of the browser, in order. They stay across threads and projects.
    pub order: Vec<String>,
    /// Which tab in `order` is in front.
    pub active_tab: usize,
    /// Whether the browser panel is open.
    pub open: bool,
    /// The browser takes the whole width of the window beside the thread list.
    pub full: bool,
    /// A page shows a video in full screen: whether the chat was hidden and the list away before.
    pub before_full_screen: Option<(bool, bool)>,
    /// Threads that ask the person for the screen of the laptop. The first one is shown.
    pub screen_asks: Vec<crate::screen_card::Ask>,
    /// The question stands over a message box in this picture.
    pub asked_in_box: bool,
    /// The thread that uses the screen now.
    pub screen_holder: Option<crate::screen_card::Holder>,
    /// Closed tabs, the last one at the end, for reopening.
    pub closed: Vec<KeptTab>,
    /// The window of the system, as soon as it was drawn once. It stays when windows change places.
    pub window: Arc<AtomicIsize>,
    /// The tab on the screen and the place for its page, in the picture that is being made.
    pub shown: Option<(String, Rect)>,
    pub find: Option<FindWords>,
    /// What is typed in the address field, while it has the keyboard.
    pub typed: Option<String>,
    /// The address field gets the keyboard in the next picture.
    pub to_address: bool,
    /// The page gets the keyboard as soon as it is there.
    to_page: Option<String>,
    /// A page has the keyboard, so egui does not know that somebody is at work.
    pub active: bool,
    /// The page that saw Right Ctrl go down, until release or loss of focus.
    pub page_ctrl: Option<PageId>,
    /// A key of this picture was pressed in a page, which has lost the keyboard to the app because of it.
    key_from_page: bool,
    /// How many keys of this picture came from pages.
    page_keys: usize,
    /// The thread, page and view that were on the screen in the last picture.
    front: Option<(Option<String>, Option<String>, Option<View>)>,
    /// The site that the activity log knows of last.
    last_site: Option<String>,
    still: Still,
}

impl Default for Browser {
    fn default() -> Self {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        Browser {
            number: COUNT.fetch_add(1, Ordering::Relaxed),
            threads: HashMap::new(),
            tabs: HashMap::new(),
            order: Vec::new(),
            active_tab: 0,
            open: false,
            full: false,
            before_full_screen: None,
            screen_asks: Vec::new(),
            asked_in_box: false,
            screen_holder: None,
            closed: Vec::new(),
            window: Arc::default(),
            shown: None,
            find: None,
            typed: None,
            to_address: false,
            to_page: None,
            active: false,
            page_ctrl: None,
            key_from_page: false,
            page_keys: 0,
            front: None,
            last_site: None,
            still: Still::default(),
        }
    }
}

impl Browser {
    pub fn window(&self) -> Option<Window> {
        let window = self.window.load(Ordering::Relaxed);
        (window != 0).then_some(Window(window))
    }

    pub fn page(&self, tab: &str) -> Option<PageId> {
        self.tabs.get(tab)?.page
    }

    pub fn has_keyboard(&self) -> bool {
        self.tabs.values().filter_map(|tab| tab.page).any(webview::has_keyboard)
    }

    /// Neither a page nor the address field gets the keyboard that it was about to get.
    pub fn keep_out(&mut self) {
        (self.to_page, self.to_address, self.typed) = (None, false, None);
        self.still.had_keyboard = false;
        if let Some(find) = &mut self.find {
            find.fresh = false;
            find.from_page = false;
        }
    }

    fn act(&self, tab: &str, action: Action) {
        if let Some(page) = self.page(tab) {
            webview::act(page, action);
        }
    }

    fn close(&mut self, tab: &str) {
        if let Some(page) = self.tabs.remove(tab).and_then(|tab| tab.page) {
            webview::close(page);
        }
        self.find.take_if(|find| find.tab == tab);
    }

    /// The tab that the server calls this.
    pub fn of_server(&self, server: &str) -> Option<String> {
        self.tabs.iter().find(|(_, tab)| tab.server.as_deref() == Some(server)).map(|(id, _)| id.clone())
    }

    pub fn has_pages(&self) -> bool {
        !self.tabs.is_empty()
    }

    pub fn close_all(&mut self) {
        let tabs: Vec<String> = self.tabs.keys().cloned().collect();
        tabs.iter().for_each(|tab| self.close(tab));
    }

    /// Draws the pictures that stand in for the page of this tab, while they do.
    pub fn draw_still(&self, painter: &egui::Painter, tab: &str, area: Rect) {
        if self.still.tab != tab || self.still.until.is_none() || self.still.pieces.is_empty() {
            return;
        }
        crate::theme::fill(painter, area, 0.0, crate::theme::panel());
        let whole = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        for (share, picture) in &self.still.pieces {
            let at = |share: egui::Pos2| area.min + share.to_vec2() * area.size();
            let place = Rect::from_min_max(at(share.min), at(share.max));
            painter.image(picture.id(), place, whole, egui::Color32::WHITE);
        }
    }

    fn step(&mut self, ctx: &egui::Context, id: &str, window: Window) -> Step {
        let time = ctx.input(|input| input.time);
        let moves = crate::lens::moves(ctx);
        if self.still.tab != id {
            self.still = Still { tab: id.to_owned(), late: moves, ..Still::default() };
        }
        if let Some(until) = self.still.until {
            if ctx.input(|input| input.pointer.any_pressed()) {
                self.still.had_keyboard = false;
            }
            if self.to_page.take_if(|wanted| wanted == id).is_some() {
                self.still.had_keyboard = true;
            }
            if !std::mem::replace(&mut self.still.drawn, true) {
                self.still.until = Some(time + SETTLES);
                ctx.request_repaint();
                return Step::Taken;
            }
            if moves {
                self.still.until = Some(time + SETTLES);
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                return Step::Waits;
            }
            if time < until {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - time));
                return Step::Settles;
            }
            self.still.until = None;
            // Unless the person writes somewhere else by now.
            if std::mem::take(&mut self.still.had_keyboard) && ctx.memory(|memory| memory.focused().is_none()) {
                self.to_page = Some(id.to_owned());
            }
            return Step::Live;
        }
        if !moves {
            self.still.late = false;
            if crate::lens::sight(ctx).grown == 1.0 {
                self.still.pieces.clear();
            }
            return Step::Live;
        }
        if self.still.late {
            return Step::Live;
        }
        let Some((tab, page)) = self.tabs.get(id).and_then(|tab| Some((tab, tab.page?))) else { return Step::Live };
        let all = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        if let Some(picture) = &tab.picture {
            // Behind a dialog there is a picture already, but it goes with the dialog.
            self.still.pieces = vec![(all, picture.clone())];
        } else {
            let whole = tab.place;
            let Some((seen, dots)) = webview::look(window, whole) else { return Step::Live };
            let share = |x: i32, y: i32| {
                egui::pos2((x - whole.x) as f32 / whole.width as f32, (y - whole.y) as f32 / whole.height as f32)
            };
            let share = Rect::from_min_max(share(seen.x, seen.y), share(seen.right(), seen.bottom()));
            let picture = egui::ColorImage::from_rgba_unmultiplied([seen.width as usize, seen.height as usize], &dots);
            let picture = ctx.load_texture(format!("still {id}"), picture, egui::TextureOptions::LINEAR);
            // The whole of another site would stand around the part of this one.
            let keeps = seen != whole && self.still.url == tab.url;
            self.still.pieces.truncate(usize::from(keeps));
            self.still.pieces.push((share, picture));
        }
        self.still.url.clone_from(&tab.url);
        self.still.had_keyboard = webview::has_keyboard(page) || self.to_page.take_if(|wanted| wanted == id).is_some();
        self.still.until = Some(time + SETTLES);
        self.still.drawn = false;
        ctx.request_repaint();
        Step::Taken
    }

    /// Finds out which window of the system this one is. That is only known while it is drawn.
    pub fn find_window(&self, ui: &Ui) {
        if self.window().is_some() {
            return;
        }
        let (window, wake) = (self.window.clone(), crate::windows::waker(ui.ctx()));
        let callback = eframe::egui_glow::CallbackFn::new(move |_, _| {
            if let Some(found) = webview::window_being_drawn() {
                window.store(found.0, Ordering::Relaxed);
                wake();
            }
        });
        let corner = Rect::from_min_size(ui.max_rect().min, egui::vec2(1.0, 1.0));
        ui.painter().add(egui::PaintCallback { rect: corner, callback: Arc::new(callback) });
    }
}

/// The keys that belong to the app also while a page has the keyboard, by their commands. A page gets all
/// others, such as Ctrl+P.
pub(crate) const OVER_PAGE: [&str; 49] = [
    crate::commands::FOCUS_PAGE,
    "idea.write",
    "layout.chat",
    "layout.files",
    "layout.chatWider",
    "layout.chatNarrower",
    "layout.terminalTaller",
    "layout.terminalShorter",
    "diff.toggle",
    "repo.toggle",
    "side.toggle",
    "thread.first.done",
    "thread.first.input",
    "thread.first.working",
    "thread.first.archive",
    "tab.new",
    "settings.open",
    "threadSearch.focus",
    "preview.back",
    "preview.forward",
    "preview.refresh",
    "preview.hardReload",
    "preview.zoomIn",
    "preview.zoomOut",
    "preview.resetZoom",
    crate::floating::COMMAND,
    crate::to_box::COMMAND,
    "sidebar.toggle",
    "rightPanel.toggle",
    "rightPanel.toggleMaximized",
    "rightPanel.close",
    "view.reopenClosed",
    "terminal.toggle",
    "preview.toggle",
    "preview.focusUrl",
    "preview.find",
    "preview.newTab",
    "preview.nextTab",
    "preview.previousTab",
    "thread.copyReference",
    "thread.next",
    "thread.previous",
    "thread.settle",
    "chat.new",
    "chat.newWithoutProject",
    "window.new",
    "project.folder",
    "project.close",
    "commandPalette.toggle",
];

/// What WebView2 would do by itself, whatever the keys of the app are: larger, smaller, as before, and loading again.
/// Without a command they do nothing.
const OF_WEBVIEW: [Chord; 7] = {
    const fn with_ctrl(key: u32, shift: bool) -> Chord {
        Chord { key, ctrl: true, alt: false, shift }
    }
    [
        with_ctrl(0xbb, false),
        with_ctrl(0xbb, true),
        with_ctrl(0x6b, false),
        with_ctrl(0xbd, false),
        with_ctrl(0x6d, false),
        with_ctrl(0x30, false),
        with_ctrl(0x52, false),
    ]
};

/// The keys that egui names, with the numbers Windows has for them.
const KEYS: [(Key, u32); 39] = [
    (Key::Space, 0x20),
    (Key::PageUp, 0x21),
    (Key::PageDown, 0x22),
    (Key::End, 0x23),
    (Key::Home, 0x24),
    (Key::Insert, 0x2d),
    (Key::Delete, 0x2e),
    (Key::Backspace, 0x08),
    (Key::Semicolon, 0xba),
    (Key::Slash, 0xbf),
    (Key::Backtick, 0xc0),
    (Key::Backslash, 0xdc),
    (Key::Quote, 0xde),
    (Key::F1, 0x70),
    (Key::F2, 0x71),
    (Key::F3, 0x72),
    (Key::F5, 0x74),
    (Key::F6, 0x75),
    (Key::F7, 0x76),
    (Key::F8, 0x77),
    (Key::F9, 0x78),
    (Key::F11, 0x7a),
    (Key::F12, 0x7b),
    (Key::ArrowLeft, 0x25),
    (Key::ArrowUp, 0x26),
    (Key::ArrowRight, 0x27),
    (Key::ArrowDown, 0x28),
    (Key::Tab, 0x09),
    (Key::Enter, 0x0d),
    (Key::Escape, 0x1b),
    (Key::Equals, 0xbb),
    (Key::Plus, 0xbb),
    (Key::Plus, 0x6b),
    (Key::Minus, 0xbd),
    (Key::Minus, 0x6d),
    (Key::Comma, 0xbc),
    (Key::Period, 0xbe),
    (Key::OpenBracket, 0xdb),
    (Key::CloseBracket, 0xdd),
];

/// The number of a key on the keyboard, for a letter, a digit or one of `KEYS`.
fn numbers(key: Key) -> Vec<u32> {
    let name = key.name();
    match name.as_bytes() {
        [sign] if sign.is_ascii_alphanumeric() => vec![u32::from(*sign)],
        _ => KEYS.iter().filter(|(known, _)| *known == key).map(|(_, number)| *number).collect(),
    }
}

pub(crate) fn key_of(chord: Chord) -> Option<Key> {
    let letter = char::from_u32(chord.key).filter(|sign| sign.is_ascii_uppercase() || sign.is_ascii_digit());
    let name = |sign: char| Key::from_name(sign.encode_utf8(&mut [0; 4]));
    // Ctrl and + is Ctrl and Shift and = on many keyboards.
    let plus = chord.key == 0xbb && chord.shift;
    let known =
        || KEYS.iter().find(|(key, number)| *number == chord.key && (*key == Key::Plus) == (plus || chord.key == 0x6b));
    letter.and_then(name).or_else(|| known().map(|(key, _)| *key))
}

pub(crate) fn modifiers_of(chord: Chord) -> Modifiers {
    let Chord { ctrl, alt, shift, .. } = chord;
    Modifiers { ctrl, alt, shift, command: ctrl, mac_cmd: false }
}

pub(crate) fn chords(key: Key, modifiers: Modifiers) -> impl Iterator<Item = Chord> {
    let Modifiers { ctrl, alt, shift, .. } = modifiers;
    // The plus shares its key with the equals sign, and Shift tells them apart.
    let shift = move |number| shift || (key == Key::Plus && number == 0xbb);
    numbers(key).into_iter().map(move |key| Chord { key, ctrl, alt, shift: shift(key) })
}

/// Keys after which the page still has the keyboard: they only change what is around it, or how large it is.
fn stays_in_page(chord: Chord, command: Option<&str>) -> bool {
    const AROUND: [&str; 14] = [
        "sidebar.toggle",
        "rightPanel.toggleMaximized",
        "layout.chatWider",
        "layout.chatNarrower",
        "layout.terminalTaller",
        "layout.terminalShorter",
        "preview.zoomIn",
        "preview.zoomOut",
        "preview.resetZoom",
        "preview.refresh",
        "preview.hardReload",
        "preview.back",
        "preview.forward",
        "thread.copyReference",
    ];
    command.map_or(OF_WEBVIEW.contains(&chord), |command| AROUND.contains(&command))
}

impl App {
    /// Tells the pages which keys are those of this window. They change with `keybindings.json`.
    fn share_keys(&self) {
        let mut keys: HashSet<Chord> = OF_WEBVIEW.into_iter().collect();
        for (key, modifiers) in self.shortcuts.keys_of(&OVER_PAGE) {
            keys.extend(chords(key, modifiers));
        }
        let leaves = |chord: &Chord| {
            let command = key_of(*chord).and_then(|key| self.command_in_page(key, modifiers_of(*chord)));
            !stays_in_page(*chord, command.as_deref())
        };
        webview::want_keys(keys.into_iter().map(|chord| (chord, leaves(&chord))));
    }

    /// The person chose other keys, which the pages that are there must know at once.
    pub fn share_changed_keys(&self) {
        if self.browser.has_pages() {
            self.share_keys();
        }
    }

    fn command_in_page(&self, key: Key, modifiers: Modifiers) -> Option<String> {
        self.shortcuts.command_of(key, modifiers, &["previewFocus", "rightPanelOpen"])
    }

    pub(crate) fn set_up_pages(&self) {
        let ctx = self.ctx.clone();
        let mut closed: Vec<Closed> = Closed::at(&self.address).into_iter().collect();
        closed.extend(crate::status::port().map(Closed::here));
        webview::configure(Setup {
            folder: self.stored.folder.join("browser"),
            closed,
            wake: Box::new(move || ctx.request_repaint_of(egui::ViewportId::ROOT)),
        });
    }

    /// Whether the browser panel is shown on the screen.
    pub fn browser_shown(&self) -> bool {
        self.browser.open && !self.browser.order.is_empty()
    }

    /// The tab of the browser that is in front, if one is.
    pub fn front_page(&self) -> Option<&str> {
        self.browser_shown().then(|| self.browser.order.get(self.browser.active_tab).map(String::as_str)).flatten()
    }

    /// The keyboard belongs to the browser: to its page, or to what is around that.
    pub fn is_in_browser(&self) -> bool {
        self.front_page().is_some() && (self.area == Area::Browser || self.browser.has_keyboard())
    }

    /// Opens a tab for this address, or one with the start page.
    pub fn open_page_tab(&mut self, url: &str, profile: &str) -> String {
        let tab = self.new_page_tab(url, profile);
        self.show_page_tab(&tab, None);
        tab
    }

    /// A tab that is not in the tab strip yet.
    pub fn new_page_tab(&mut self, url: &str, profile: &str) -> String {
        let tab = format!("page-{}", new_id());
        let mut entry = Tab::new(url, profile);
        entry.thread = self.open.clone();
        self.browser.tabs.insert(tab.clone(), entry);
        tab
    }

    /// Shows a new tab, after the tab that opened it or at the end.
    fn show_page_tab(&mut self, tab: &str, after: Option<&str>) {
        let place = after.and_then(|after| self.browser.order.iter().position(|it| it == after));
        let place = place.map_or(self.browser.order.len(), |place| place + 1);
        self.browser.order.insert(place, tab.to_owned());
        self.browser.active_tab = place;
        self.browser.open = true;
        self.viewers.full = false;
        self.area = Area::Browser;
        self.browser.to_address = self.browser.tabs.get(tab).is_some_and(|tab| tab.url.is_empty());
    }

    /// Switches to one of the open tabs of the browser.
    pub fn select_browser_tab(&mut self, place: usize) {
        if place >= self.browser.order.len() {
            return;
        }
        self.browser.active_tab = place;
        self.browser.open = true;
        self.viewers.full = false;
        self.area = Area::Browser;
        if let Some(id) = self.browser.order.get(place).cloned() {
            self.browser.to_address = self.browser.tabs.get(&id).is_some_and(|tab| tab.url.is_empty());
        }
    }

    /// Shows the browser with its existing tabs, or opens a new start page tab if none are open.
    pub fn show_browser(&mut self) {
        if self.browser.order.is_empty() {
            self.open_page_tab("", DEFAULT);
            return;
        }
        self.browser.open = true;
        self.viewers.full = false;
        self.browser.active_tab = self.browser.active_tab.min(self.browser.order.len().saturating_sub(1));
        if let Some(tab) = self.browser.order.get(self.browser.active_tab).cloned() {
            self.focus_browser(&tab);
        }
    }

    /// Hides the browser panel while keeping its tabs alive for the next time.
    pub fn hide_browser(&mut self) {
        self.browser.open = false;
        self.browser.full = false;
        self.browser.keep_out();
        self.take_keyboard_back();
        if self.area == Area::Browser {
            self.area = Area::Chat;
        }
        self.composer.focus = true;
    }

    /// Closes one tab of the browser, remembering it for reopening unless it is incognito.
    pub fn close_browser_tab(&mut self, place: usize) {
        if place >= self.browser.order.len() {
            return;
        }
        let id = self.browser.order.remove(place);
        if let Some(tab) = self.browser.tabs.get(&id).filter(|tab| tab.profile != INCOGNITO) {
            self.browser.closed.push(KeptTab {
                url: tab.url.clone(),
                title: tab.title.clone(),
                profile: tab.profile.clone(),
            });
        }
        self.withdraw_tab(&id);
        self.browser.close(&id);
        if self.browser.active_tab >= place {
            self.browser.active_tab = self.browser.active_tab.saturating_sub(1);
        }
        self.browser.active_tab = self.browser.active_tab.min(self.browser.order.len().saturating_sub(1));
        if self.browser.order.is_empty() {
            self.browser.open = false;
            self.browser.full = false;
            self.take_keyboard_back();
            if self.area == Area::Browser {
                self.area = Area::Chat;
            }
            self.composer.focus = true;
        }
    }

    /// Reopens the browser tab that was closed last.
    pub fn reopen_closed_browser(&mut self) -> bool {
        let Some(kept) = self.browser.closed.pop() else { return false };
        let profile = if kept.profile.is_empty() { DEFAULT } else { &kept.profile };
        let id = self.open_page_tab(&kept.url, profile);
        if let Some(tab) = self.browser.tabs.get_mut(&id) {
            tab.title = kept.title;
        }
        true
    }

    /// The key of the browser: goes to it, or hides it when the person is in it already.
    pub fn toggle_browser(&mut self) {
        if let Some(tab) = self.front_page().map(str::to_owned) {
            if self.is_in_browser() {
                self.hide_browser();
            } else {
                self.focus_browser(&tab);
            }
            return;
        }
        self.show_browser();
    }

    /// The address bar and Find belong to the browser but are drawn by the app, outside WebView2.
    pub fn browser_focus_returns_to_chat(&self) -> bool {
        if self.browser.key_from_page || self.browser.has_keyboard() {
            return true;
        }
        let chat = self.message_box();
        self.browser_shown() && self.area == Area::Browser && !self.ctx.memory(|memory| memory.has_focus(chat))
    }

    pub fn move_into_or_out_of_page(&mut self, ctx: &egui::Context) {
        if self.browser_focus_returns_to_chat() {
            self.go_to_box(ctx);
            return;
        }
        match self.front_page().map(str::to_owned) {
            Some(tab) => self.focus_browser(&tab),
            None => self.show_browser(),
        }
    }

    /// Gives the keyboard to the page, or to the address field when there is none.
    fn focus_browser(&mut self, tab: &str) {
        self.area = Area::Browser;
        match self.browser.tabs.get(tab).is_some_and(Tab::is_live) {
            true => self.browser.to_page = Some(tab.to_owned()),
            false => self.browser.to_address = true,
        }
    }

    /// Takes the tabs of the last start back. The pages load when they are shown.
    pub fn bring_page_tabs(&mut self) {
        if self.browser.order.is_empty() && !self.stored.browser.order.is_empty() {
            self.browser.order = self.stored.browser.order.clone();
            self.browser.active_tab = self.stored.browser.active.min(self.browser.order.len().saturating_sub(1));
            self.browser.open = self.stored.browser.open;
        }
        for id in &self.browser.order {
            if !self.browser.tabs.contains_key(id) {
                let kept = self.stored.browser.tabs.get(id).cloned().unwrap_or_default();
                let profile = if kept.profile.is_empty() { DEFAULT } else { &kept.profile };
                let mut tab = Tab::new(&kept.url, profile);
                tab.title = kept.title;
                self.browser.tabs.insert(id.clone(), tab);
            }
        }
    }

    /// Closes the pages of tabs that are gone, and notes the others for the next start.
    pub fn keep_page_tabs(&mut self) {
        let named: HashSet<&String> = self.browser.order.iter().collect();
        let gone: Vec<String> = self.browser.tabs.keys().filter(|tab| !named.contains(tab)).cloned().collect();
        for tab in &gone {
            self.withdraw_tab(tab);
            self.browser.close(tab);
        }
        for (id, tab) in &self.browser.tabs {
            // Nothing of a page without traces is written down.
            let kept = match &*tab.profile {
                INCOGNITO => KeptTab { profile: INCOGNITO.into(), ..KeptTab::default() },
                profile => KeptTab { url: tab.url.clone(), title: tab.title.clone(), profile: profile.into() },
            };
            if self.stored.browser.tabs.get(id) != Some(&kept) {
                self.stored.browser.tabs.insert(id.clone(), kept);
            }
        }
        self.stored.browser.order.clone_from(&self.browser.order);
        self.stored.browser.active = self.browser.active_tab;
        self.stored.browser.open = self.browser.open && !self.browser.order.is_empty();
        self.stored.browser.tabs.retain(|tab, _| self.browser.tabs.contains_key(tab));
    }

    /// Takes what the pages have to say. Keys of the app that were pressed in a page become keys of this
    /// window, so that all that listens to keys hears them.
    pub fn hear_pages(&mut self, ui: &egui::Context) {
        self.browser.shown = None;
        self.browser.active = false;
        self.browser.key_from_page = false;
        self.browser.page_keys = 0;
        if (self.browser.has_pages() || self.files_page.has_page())
            && let Some(window) = self.browser.window()
        {
            webview::check_keyboard(window);
            self.status.keyboard(webview::who_has_keyboard(window));
        }
        let pages: Vec<(String, PageId)> =
            self.browser.tabs.iter().filter_map(|(id, tab)| Some((id.clone(), tab.page?))).collect();
        for (tab, page) in pages {
            for event in webview::news(page) {
                self.hear_page(ui, &tab, event);
            }
        }
        self.browser.page_ctrl = self.browser.page_ctrl.filter(|page| webview::has_person(*page));
        if self.browser.has_keyboard() {
            self.browser.active = true;
        }
    }

    fn hear_page(&mut self, ui: &egui::Context, id: &str, event: Event) {
        let now = ui.input(|input| input.time);
        let disturbs = event == Event::FocusAlone && self.page_disturbs(ui);
        let clicked = event == Event::Focus;
        if let Event::Picture(picture) = &event
            && let Some(page) = self.browser.page(id)
            && self.takes_picture(page, picture)
        {
            return;
        }
        let Some(tab) = self.browser.tabs.get_mut(id) else { return };
        match event {
            Event::State(state) => {
                let before = (tab.url.clone(), tab.title.clone());
                tab.take(state, now);
                let host = addresses::site(&tab.url);
                let new_site = host.as_ref().filter(|host| self.last_site(id, host)).cloned();
                let Some(tab) = self.browser.tabs.get(id) else { return };
                if let Some(host) = new_site.filter(|_| !tab.loading && tab.profile != INCOGNITO) {
                    self.browser.last_site = Some(host.clone());
                    self.log(serde_json::json!({ "type": "site", "host": host }));
                }
                let Some(tab) = self.browser.tabs.get(id) else { return };
                let visited = !tab.loading && tab.failed.is_none() && tab.profile != INCOGNITO;
                let (url, title) = (tab.url.clone(), tab.title.clone());
                if visited && (url.clone(), title.clone()) != before {
                    self.note_title(&url, &title);
                }
                self.report_tab(id);
            }
            Event::Answer { number, outcome } => self.answer_question(number, outcome.map(crate::page_host::json_of)),
            // A click of an agent takes the keyboard, and the person did not ask for that.
            Event::Focus | Event::FocusAlone if self.now - tab.agent_at < AGENT_HOLDS => self.take_keyboard_back(),
            Event::FocusAlone if disturbs => self.take_keyboard_back(),
            Event::Focus | Event::FocusAlone => {
                self.leave_field();
                self.to_box.holds = false;
                self.share_keys();
                self.area = Area::Browser;
                // A click into the page closes what is open over it, as a click anywhere does.
                egui::Popup::close_all(ui);
                ui.memory_mut(|memory| memory.stop_text_input());
                self.browser.typed = None;
                if let Some(find) = self.browser.find.as_mut().filter(|find| clicked && find.tab == id) {
                    find.from_page = true;
                }
            }
            Event::RightCtrl(held) => self.browser.page_ctrl = tab.page.filter(|_| held),
            Event::Key { chord, repeat } => {
                let Some(key) = key_of(chord) else { return };
                let modifiers = modifiers_of(chord);
                self.area = Area::Browser;
                let command = self.command_in_page(key, modifiers);
                if !stays_in_page(chord, command.as_deref())
                    && let Some(window) = self.browser.window()
                {
                    webview::take_keyboard(window);
                    self.browser.key_from_page = true;
                }
                let physical_key = Some(key);
                // What the window heard itself was typed after the page lost the keyboard.
                let at = self.browser.page_keys;
                self.browser.page_keys += 1;
                ui.input_mut(|input| {
                    let event = egui::Event::Key { key, physical_key, pressed: true, repeat, modifiers };
                    input.events.insert(at.min(input.events.len()), event);
                });
            }
            Event::Opened { page, url } => {
                let (profile, thread, new) = (tab.profile.clone(), tab.thread.clone(), format!("page-{}", new_id()));
                let (by_agent, agent_at, agent_name) = (tab.by_agent, tab.agent_at, tab.agent_name.clone());
                // It is empty when the page that asked writes into the new one itself.
                let url = if url.is_empty() { "about:blank" } else { &url };
                let opened = Tab {
                    page: Some(page),
                    opener: Some(id.into()),
                    thread,
                    by_agent,
                    agent_at,
                    agent_name,
                    ..Tab::new(url, &profile)
                };
                self.browser.tabs.insert(new.clone(), opened);
                if self.browser.order.iter().any(|known| known == id) {
                    self.show_page_tab(&new, Some(id));
                    if !by_agent {
                        self.browser.to_page = Some(new);
                    }
                }
                if by_agent {
                    self.offer_tabs();
                }
            }
            // Only pages of the app itself talk with it, and those are no tabs.
            Event::Said(_) => {}
            Event::Icon(icon) => {
                let picture = icon.and_then(|icon| crate::pictures::decode(&icon).ok());
                tab.icon =
                    picture.map(|picture| ui.load_texture(format!("icon {id}"), picture, egui::TextureOptions::LINEAR));
            }
            Event::Found { place, count } => {
                if let Some(find) = self.browser.find.as_mut().filter(|find| find.tab == id) {
                    find.found = Some((place, count));
                }
            }
            Event::Picture(picture) => {
                // The dialog may be closed again by now.
                if tab.picture_asked
                    && let Ok(picture) = crate::pictures::decode(&picture)
                {
                    let name = format!("page {id}");
                    tab.picture = Some(ui.load_texture(name, picture, egui::TextureOptions::LINEAR));
                }
            }
            Event::Download { number, name, from } => {
                tab.wanted.push_back(Wanted { number, name, from, permission: None });
            }
            Event::Permission { number, kind, from } => {
                tab.wanted.push_back(Wanted { number, name: String::new(), from, permission: Some(kind) });
            }
            Event::FullScreen(on) => self.page_full_screen(on),
            Event::Closed => {
                let opener = tab.opener.clone();
                if let Some(place) = self.browser.order.iter().position(|known| known == id) {
                    self.close_browser_tab(place);
                    // Back to the page that waits for what was done here.
                    if let Some(place) = opener.and_then(|op| self.browser.order.iter().position(|it| *it == op)) {
                        self.browser.active_tab = place;
                    }
                }
            }
            Event::Gone(reason) => {
                (tab.page, tab.loading, tab.gone) = (None, false, Some(reason));
                (tab.audible, tab.picture, tab.picture_asked, tab.failed) = (false, None, false, None);
                tab.wanted.clear();
            }
        }
    }

    /// Whether the site is another one than the last that was noted, in the tab in front.
    fn last_site(&self, id: &str, host: &str) -> bool {
        self.front_page() == Some(id) && self.browser.last_site.as_deref() != Some(host)
    }

    /// Goes to an address in a tab, and makes its page if there is none.
    pub fn go_to_page(&mut self, id: &str, url: String) {
        let Some(tab) = self.browser.tabs.get_mut(id) else { return };
        (tab.failed, tab.gone, tab.details) = (None, None, false);
        tab.url.clone_from(&url);
        tab.title.clear();
        let remembers = tab.profile != INCOGNITO;
        match tab.page {
            Some(page) => webview::act(page, Action::Navigate(url.clone())),
            None => tab.icon = None,
        }
        self.browser.to_page = Some(id.to_owned());
        if remembers {
            self.note_visit(&url);
        }
    }

    pub fn act_on_page(&mut self, id: &str, action: Action) {
        let Some(tab) = self.browser.tabs.get_mut(id) else { return };
        if tab.page.is_none() && matches!(action, Action::Reload | Action::HardReload) {
            // Without a page, loading again means making one.
            tab.gone = None;
            return;
        }
        let action = match action {
            // What could not load has no page that could load again.
            Action::Reload | Action::HardReload if tab.failed.is_some() => Action::Navigate(tab.url.clone()),
            action => action,
        };
        if matches!(action, Action::Find(_) | Action::FindNext { .. }) {
            self.keyboard.searched_at = crate::clock::now();
        }
        self.browser.act(id, action);
    }

    fn zoom_page(&mut self, id: &str, step: i32) {
        let now = self.browser.tabs.get(id).map_or(1.0, |tab| tab.zoom);
        let next = match step {
            0 => Some(1.0),
            1.. => ZOOM.into_iter().find(|level| *level > now + 0.001),
            _ => ZOOM.into_iter().rev().find(|level| *level < now - 0.001),
        };
        if let Some(next) = next {
            // Another key can arrive before WebView2 reports the new factor.
            if let Some(tab) = self.browser.tabs.get_mut(id) {
                tab.zoom = next;
                tab.zoomed = self.ctx.input(|input| input.time);
            }
            self.browser.act(id, Action::Zoom(next));
        }
    }

    /// The commands that begin with `preview.`. Gives whether there was something to do.
    pub fn page_command(&mut self, command: &str) -> bool {
        let Some(tab) = self.front_page().map(str::to_owned) else { return false };
        match command {
            "preview.back" => self.act_on_page(&tab, Action::Back),
            "preview.forward" => self.act_on_page(&tab, Action::Forward),
            "preview.refresh" => self.act_on_page(&tab, Action::Reload),
            "preview.hardReload" => self.act_on_page(&tab, Action::HardReload),
            "preview.focusUrl" => {
                self.take_keyboard_back();
                self.browser.to_address = true;
            }
            "preview.newTab" => {
                let profile = self.browser.tabs.get(&tab).map_or(DEFAULT.to_owned(), |it| it.profile.clone());
                let new = self.open_page_tab("", &profile);
                self.focus_browser(&new);
                self.take_keyboard_back();
                self.browser.to_address = true;
            }
            "preview.nextTab" => self.next_page_tab(true),
            "preview.previousTab" => self.next_page_tab(false),
            "preview.print" => self.act_on_page(&tab, Action::Print),
            "preview.devTools" => self.act_on_page(&tab, Action::DevTools),
            "preview.openOutside" => {
                let ctx = self.ctx.clone();
                self.open_page_outside(&ctx, &tab);
            }
            "preview.zoomIn" => self.zoom_page(&tab, 1),
            "preview.zoomOut" => self.zoom_page(&tab, -1),
            "preview.resetZoom" => self.zoom_page(&tab, 0),
            "preview.find" => {
                if !self.browser.tabs.get(&tab).is_some_and(Tab::is_live) {
                    self.say("Find on page isn't available for this page");
                    return true;
                }
                let from_page = self.browser.has_keyboard() || self.browser.key_from_page;
                self.take_keyboard_back();
                self.browser.find.take_if(|find| find.tab != tab);
                let find = self.browser.find.get_or_insert_default();
                find.from_page |= from_page;
                find.tab = tab;
                find.fresh = true;
            }
            _ => return false,
        }
        true
    }

    pub fn close_page_find(&mut self) {
        if let Some(find) = self.browser.find.take() {
            self.browser.act(&find.tab, Action::Find(String::new()));
            self.keyboard.searched_at = 0;
            match find.from_page {
                true => self.browser.to_page = Some(find.tab),
                false => self.take_keyboard_back(),
            }
        }
    }

    /// Whether a key of the app was just pressed in a page, so that the window gets the keyboard only now.
    pub fn key_came_from_page(&self) -> bool {
        self.browser.key_from_page
    }

    /// With another thread, page or view on the screen the keyboard is the app's, until something else asks for it.
    fn keyboard_follows_front(&mut self) {
        let view = self.viewers.tabs.get(self.viewers.active).filter(|_| self.viewers.shown()).cloned();
        let front = Some((self.open.clone(), self.front_page().map(str::to_owned), view));
        if (self.browser.has_pages() || self.files_page.has_page()) && self.browser.front != front {
            self.take_keyboard_back();
        }
        self.browser.front = front;
    }

    pub fn take_keyboard_back(&self) {
        if let Some(window) = self.browser.window() {
            webview::take_keyboard(window);
        }
    }

    pub fn answer_download(&mut self, id: &str, allowed: bool) {
        let Some(wanted) = self.browser.tabs.get_mut(id).and_then(|tab| tab.wanted.pop_front()) else { return };
        let number = wanted.number;
        let action = match wanted.permission {
            Some(_) => Action::Permission { number, allowed },
            None => Action::Download { number, allowed },
        };
        self.browser.act(id, action);
    }

    /// A video in full screen gets the whole window, as in Chrome: the chat and the thread list go away until it ends.
    fn page_full_screen(&mut self, on: bool) {
        match (on, self.browser.before_full_screen.take()) {
            (true, before) => {
                let before = before.unwrap_or((self.viewers.full, self.stored.sidebar_hidden));
                self.browser.before_full_screen = Some(before);
                (self.viewers.full, self.stored.sidebar_hidden) = (true, true);
            }
            (false, Some((full, hidden))) => (self.viewers.full, self.stored.sidebar_hidden) = (full, hidden),
            (false, None) => {}
        }
    }

    /// Opens the page in front in the person's own browser, as Chrome's "Open in" does.
    pub fn open_page_outside(&mut self, ctx: &egui::Context, id: &str) {
        match self.browser.tabs.get(id).map(|tab| tab.url.clone()).filter(|url| !url.is_empty()) {
            Some(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
            None => self.say("This tab has no page to open"),
        }
    }

    /// Goes to the tab right or left of the one in front, around the ends, as Ctrl+PageDown does in Chrome.
    fn next_page_tab(&mut self, forward: bool) {
        let count = self.browser.order.len();
        if count > 1 {
            let at = self.browser.active_tab;
            self.select_browser_tab(if forward { (at + 1) % count } else { (at + count - 1) % count });
        }
    }

    pub fn is_own_server(&self, url: &str) -> bool {
        let closed: Vec<Closed> =
            Closed::at(&self.address).into_iter().chain(crate::status::port().map(Closed::here)).collect();
        webview::rules::is_closed(url, &closed)
    }

    /// Clears what the pages of a profile kept, closes them and forgets the profile.
    pub fn remove_profile(&mut self, id: &str, profile: &str) {
        self.act_on_page(id, Action::ClearCookies);
        self.act_on_page(id, Action::ClearCache);
        self.stored.browser.profiles.retain(|(known, _)| known != profile);
        self.say("The profile is removed. Its open tabs stay until you close them.");
    }

    /// Default, the one without traces, and the person's own: id and name.
    pub fn browser_profiles(&self) -> Vec<(String, String)> {
        let built_in = [(DEFAULT, "Default"), (INCOGNITO, "Incognito")];
        let built_in = built_in.map(|(id, name)| (id.to_owned(), name.to_owned()));
        built_in.into_iter().chain(self.stored.browser.profiles.iter().cloned()).collect()
    }

    /// Opens a tab with a profile of its own that is new.
    pub fn open_in_new_profile(&mut self) {
        if self.stored.browser.profiles.len() >= MOST_PROFILES {
            self.say("There are too many browser profiles.");
            return;
        }
        let taken = |name: &String| self.stored.browser.profiles.iter().any(|(_, known)| known == name);
        let Some(name) = (1..).map(|number| format!("Profile {number}")).find(|name| !taken(name)) else { return };
        let id = new_id();
        self.stored.browser.profiles.push((id.clone(), name));
        self.open_page_tab("", &id);
    }

    fn note_visit(&mut self, url: &str) {
        let (Some(project), Some(url)) = (self.project_id(), addresses::for_history(url)) else { return };
        let now = self.now;
        let visits = self.stored.browser.visits.entry(project).or_default();
        let old = visits.iter().position(|visit| visit.url == url).map(|place| visits.remove(place));
        visits.insert(0, Visit { url, title: old.map(|old| old.title).unwrap_or_default(), at: now });
        visits.truncate(MOST_VISITS);
        while self.stored.browser.visits.len() > MOST_PROJECTS {
            let last = |visits: &Vec<Visit>| visits.first().map_or(0, |visit| visit.at);
            let oldest = self.stored.browser.visits.iter().min_by_key(|(_, visits)| last(visits));
            let Some(oldest) = oldest.map(|(project, _)| project.clone()) else { break };
            self.stored.browser.visits.remove(&oldest);
        }
    }

    /// A page that is on the list gets the title it has now.
    fn note_title(&mut self, url: &str, title: &str) {
        let (Some(project), Some(url)) = (self.project_id(), addresses::for_history(url)) else { return };
        let visits = self.stored.browser.visits.get_mut(&project);
        if let Some(visit) = visits.and_then(|visits| visits.iter_mut().find(|visit| visit.url == url)) {
            visit.title = title.chars().take(512).collect();
        }
    }

    pub fn visits(&self) -> Vec<Visit> {
        let project = self.project_id().unwrap_or_default();
        self.stored
            .browser
            .visits
            .get(&project)
            .map(|visits| visits.iter().take(8).cloned().collect())
            .unwrap_or_default()
    }

    pub fn forget_visit(&mut self, url: &str) {
        if let Some(visits) = self.project_id().and_then(|project| self.stored.browser.visits.get_mut(&project)) {
            visits.retain(|visit| visit.url != url);
        }
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        let Some(url) = addresses::for_history(url) else { return false };
        self.stored.browser.bookmarks.iter().any(|bookmark| bookmark.url == url)
    }

    pub fn toggle_bookmark(&mut self, url: &str, title: &str) {
        let Some(url) = addresses::for_history(url) else { return };
        let bookmarks = &mut self.stored.browser.bookmarks;
        if let Some(place) = bookmarks.iter().position(|bookmark| bookmark.url == url) {
            bookmarks.remove(place);
        } else {
            let title = title.chars().take(512).collect();
            bookmarks.insert(0, Bookmark { url, title });
        }
    }

    pub fn bookmarks(&self) -> Vec<Bookmark> {
        self.stored.browser.bookmarks.clone()
    }

    pub fn forget_bookmark(&mut self, url: &str) {
        self.stored.browser.bookmarks.retain(|bookmark| bookmark.url != url);
    }

    /// Puts each page where its tab is, at the end of a picture, when all that lies over it is drawn.
    /// Gives the place of the page that is on the screen.
    pub fn place_pages(&mut self, ui: &Ui) -> Option<Rect> {
        if self.is_nested() {
            return None;
        }
        self.browser.find_window(ui);
        self.keyboard_follows_front();
        let shown = self.browser.shown.take();
        let window = self.browser.window()?;
        let mut on_screen = None;
        if let Some((id, _)) = &shown {
            self.make_page(id, window);
        }
        self.make_agent_pages();
        let step = match &shown {
            Some((id, _)) => self.browser.step(ui.ctx(), id, window),
            None => {
                self.browser.still = Still::default();
                Step::Live
            }
        };
        let sight = crate::lens::sight(ui.ctx());
        let mut focus = None;
        for (id, tab) in &mut self.browser.tabs {
            let Some(page) = tab.page else { continue };
            let place =
                shown.as_ref().filter(|(shown, _)| shown == id && tab.failed.is_none()).map(|(_, place)| *place);
            let Some(area) = place.filter(|area| area.width() >= 1.0 && area.height() >= 1.0) else {
                (tab.picture, tab.picture_asked) = (None, false);
                webview::place(page, window, Place { area: tab.place, ..Place::default() });
                continue;
            };
            on_screen = Some(area);
            if step == Step::Taken {
                continue;
            }
            let mut covers = covers::find(ui.ctx(), area);
            if !covers.dimmed {
                (tab.picture, tab.picture_asked) = (None, false);
            } else if !std::mem::replace(&mut tab.picture_asked, true) {
                webview::act(page, Action::Picture);
            }
            if step == Step::Waits {
                let (area, grown) = (tab.place, tab.grown);
                webview::place(page, window, Place { area, shown: true, covered: true, holes: Vec::new(), grown });
                continue;
            }
            let covered = tab.picture.is_some() || step == Step::Settles;
            covers.holes.iter_mut().for_each(|(hole, _)| *hole = hole.translate(-sight.corner));
            let holes = if covered { Vec::new() } else { covers::holes(&covers, sight.dots) };
            let area = covers::in_pixels(area.translate(-sight.corner), sight.dots);
            let grown = (sight.grown * 1000.0).round() as u32;
            (tab.place, tab.grown) = (area, grown);
            let place = Place { area, shown: true, covered, holes, grown };
            if !covered {
                self.placed.push((page, place.clone()));
            }
            webview::place(page, window, place);
            if self.browser.to_page.take_if(|wanted| wanted == id).is_some() && !covers.dimmed {
                focus = Some(page);
            }
        }
        if let Some(page) = focus {
            webview::act(page, Action::Focus);
        }
        if shown.is_some() {
            self.browser.to_page = None;
        }
        on_screen
    }

    /// Pages for agents are there without being seen.
    pub fn make_agent_pages(&mut self) {
        let Some(window) = self.browser.window() else { return };
        let wanted = |tab: &Tab| tab.by_agent && tab.page.is_none();
        let ids: Vec<String> =
            self.browser.tabs.iter().filter(|(_, tab)| wanted(tab)).map(|(id, _)| id.clone()).collect();
        for id in ids {
            self.make_page(&id, window);
        }
    }

    /// Makes the page of a tab when it is shown for the first time.
    fn make_page(&mut self, id: &str, window: Window) {
        let ready = |tab: &&Tab| tab.page.is_none() && tab.gone.is_none() && !tab.url.is_empty();
        if self.browser.tabs.get(id).filter(ready).is_none() {
            return;
        }
        self.set_up_pages();
        self.share_keys();
        let Some(tab) = self.browser.tabs.get_mut(id) else { return };
        let profile = Profile { name: tab.profile.clone(), private: tab.profile == INCOGNITO };
        tab.page = Some(webview::open(window, &tab.url, profile, tab.zoom));
        (tab.failed, tab.loading) = (None, true);
    }

    /// All pages of this window go away.
    pub fn hide_pages(&self) {
        if let Some(window) = self.browser.window() {
            let pages = self.browser.tabs.values().filter_map(|tab| tab.page);
            pages.for_each(|page| webview::hide(page, window));
            self.files_page.hide(window);
        }
    }
}

// The pages of these tests are those of the stand-in, which takes the place of WebView2 elsewhere.
#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use crate::app::fake;
    use crate::webview::{Hole, count, gets_keys, page, press, say, steal};
    use eframe::egui::{RawInput, pos2, vec2};

    /// A window whose pages are pretended, with thread `a` on the screen.
    fn window() -> (App, fake::Wire) {
        webview::pretend();
        let (app, wire) = fake::window();
        crate::theme::install(&app.ctx);
        (app, wire)
    }

    fn draw_with(app: &mut App, scale: f32, events: Vec<egui::Event>) {
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)));
        ctx.set_zoom_factor(scale);
        let mut output = ctx.run_ui(RawInput { screen_rect, events, ..RawInput::default() }, |ui| app.window(ui));
        output.textures_delta.clear();
        // The callback that finds the window out runs only while a real window is drawn.
        app.browser.window.store(1, Ordering::Relaxed);
    }

    /// Three pictures: what a page says or a menu does is on the screen after them.
    fn draw(app: &mut App) {
        (0..3).for_each(|_| draw_with(app, 1.0, Vec::new()));
    }

    fn key(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }
    }

    fn front(app: &App) -> (String, PageId) {
        let tab = app.front_page().expect("a tab of the browser is in front").to_owned();
        let page = app.browser.page(&tab).expect("its page is there");
        (tab, page)
    }

    #[test]
    fn a_page_is_made_when_it_is_shown_and_nothing_stays_of_the_last_one() {
        let (mut app, _wire) = window();
        app.toggle_view(View::Browser);
        draw(&mut app);
        assert_eq!(count(), 0, "the start page needs no web view");
        let tab = app.front_page().unwrap().to_owned();
        app.open_typed(&tab, "example.com");
        draw(&mut app);
        let (tab, id) = front(&app);
        let place = page(id).unwrap().place;
        assert!(place.shown && !place.covered && place.holes.is_empty());
        assert!(place.area.x as f32 >= app.left_room() + 280.0 && place.area.right() <= 1400, "{place:?}");
        assert_eq!(app.page_name(&tab), "Stand-in for example.com");
        assert_eq!(app.visits()[0].url, "https://example.com/");
        app.close_browser_tab(0);
        draw(&mut app);
        assert_eq!((count(), app.browser.tabs.len()), (0, 0));
        assert!(!app.browser_shown());
    }

    #[test]
    fn a_page_stays_in_its_place() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let (_, id) = front(&app);
        let before = page(id).unwrap().place.area;
        // The text size of Windows.
        (0..3).for_each(|_| draw_with(&mut app, 1.2, Vec::new()));
        let larger = page(id).unwrap().place.area;
        assert_eq!(larger.y, (before.y as f32 * 1.2).round() as i32);
        draw(&mut app);
        // A wider chat, then switching threads and projects keeps the browser open and persistent.
        draw_with(&mut app, 1.0, vec![key(Key::ArrowLeft, Modifiers::CTRL | Modifiers::ALT)]);
        draw(&mut app);
        assert_eq!(page(id).unwrap().place.area.width, before.width - 40);
        app.show_thread("b");
        draw(&mut app);
        assert!(page(id).unwrap().place.shown);
        assert_eq!(front(&app).1, id, "it stays persistent across threads");
        app.show_project(Some("q".into()));
        draw(&mut app);
        assert!(page(id).unwrap().place.shown);
        assert_eq!(front(&app).1, id, "it stays persistent across projects");
        app.hide_browser();
        draw(&mut app);
        assert!(!page(id).unwrap().place.shown);
        app.show_browser();
        draw(&mut app);
        assert!(page(id).unwrap().place.shown);
        assert_eq!(front(&app).1, id, "it is the same page, which was not loaded again");
        app.browser.window.store(7, Ordering::Relaxed);
        app.place_after_test(id);
        assert_eq!(page(id).unwrap().window, Window(7));
    }

    fn wheel(lines: f32) -> egui::Event {
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, lines),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::COMMAND | Modifiers::CTRL,
            source: egui::MouseWheelSource::Unknown,
        }
    }

    #[test]
    fn the_browser_and_the_files_take_turns_in_the_side_panel() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let (_, id) = front(&app);
        let alone = page(id).unwrap().place.area;
        assert_eq!(alone.right(), 1398);
        assert!(app.viewers.tabs.is_empty());
        app.open_view(View::Files);
        draw(&mut app);
        assert!(app.viewers.shown() && !app.browser_shown());
        app.show_browser();
        draw(&mut app);
        assert!(app.browser_shown() && !app.viewers.shown());
        assert_eq!((app.browser.order.len(), app.viewers.tabs.len()), (1, 1), "both keep what is open in them");
        assert_eq!(page(id).unwrap().place.area.width, alone.width);
        // The panel comes back with what was in it last.
        app.toggle_panel();
        draw(&mut app);
        assert!(!app.browser_shown() && !app.viewers.shown());
        app.toggle_panel();
        draw(&mut app);
        assert!(app.browser_shown() && !app.viewers.shown());
    }

    #[test]
    fn a_picture_stands_in_for_the_page_while_the_window_is_magnified() {
        let (mut app, _wire) = window();
        crate::lens::begin(&app.ctx);
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let (_, id) = front(&app);
        let before = page(id).unwrap().place;
        let chat = egui::Event::PointerMoved(pos2(1300.0, 400.0));
        draw_with(&mut app, 1.0, vec![chat, wheel(3.0)]);
        assert_eq!(page(id).unwrap().place, before, "the picture is taken");
        draw_with(&mut app, 1.0, vec![wheel(0.1)]);
        assert_eq!(page(id).unwrap().place, before, "the window with the picture is not on the screen yet");
        for _ in 0..3 {
            draw_with(&mut app, 1.0, vec![wheel(0.1)]);
            assert_eq!(page(id).unwrap().place, Place { covered: true, ..before.clone() });
        }
        (0..90).for_each(|_| draw_with(&mut app, 1.0, Vec::new()));
        let place = page(id).unwrap().place;
        assert!(!place.covered && place.grown > 1900 && place.area.width > before.area.width * 19 / 10, "{place:?}");
        assert!(!app.browser.still.pieces.is_empty(), "the whole page is needed on the way back");
        draw_with(&mut app, 1.0, vec![wheel(-9.0)]);
        (0..90).for_each(|_| draw_with(&mut app, 1.0, Vec::new()));
        assert_eq!(page(id).unwrap().place, before);
        assert!(app.browser.still.pieces.is_empty());
        // At its end the zoom changes nothing, so the page stays on the screen.
        draw_with(&mut app, 1.0, vec![wheel(-3.0)]);
        draw_with(&mut app, 1.0, Vec::new());
        assert_eq!(page(id).unwrap().place, before);
    }

    #[test]
    fn a_dialog_that_closes_while_the_size_changes_leaves_its_picture() {
        let (mut app, _wire) = window();
        crate::lens::begin(&app.ctx);
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let (tab, id) = front(&app);
        app.open_palette();
        draw(&mut app);
        let picture = app.ctx.load_texture("page", egui::ColorImage::example(), egui::TextureOptions::LINEAR);
        app.browser.tabs.get_mut(&tab).unwrap().picture = Some(picture.clone());
        let chat = egui::Event::PointerMoved(pos2(1300.0, 400.0));
        draw_with(&mut app, 1.0, vec![chat, wheel(3.0)]);
        draw_with(&mut app, 1.0, vec![key(Key::Escape, Modifiers::NONE), wheel(0.1)]);
        for _ in 0..6 {
            draw_with(&mut app, 1.0, vec![wheel(0.1)]);
        }
        assert!(page(id).unwrap().place.covered && app.browser.tabs[&tab].picture.is_none());
        assert_eq!(app.browser.still.pieces.last().unwrap().1.id(), picture.id());
        (0..90).for_each(|_| draw_with(&mut app, 1.0, Vec::new()));
        assert!(!page(id).unwrap().place.covered);
    }

    #[test]
    fn a_tab_that_opens_while_the_size_changes_is_no_picture_of_the_one_before() {
        let (mut app, _wire) = window();
        crate::lens::begin(&app.ctx);
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let chat = egui::Event::PointerMoved(pos2(1300.0, 400.0));
        draw_with(&mut app, 1.0, vec![chat, wheel(3.0)]);
        app.open_page_tab("https://example.org/", DEFAULT);
        for _ in 0..5 {
            draw_with(&mut app, 1.0, vec![wheel(0.1)]);
            assert!(app.browser.still.pieces.is_empty());
        }
        let (_, id) = front(&app);
        let place = page(id).unwrap().place;
        assert!(place.shown && !place.covered);
    }

    #[test]
    fn right_ctrl_in_the_page_shows_shortcuts_without_taking_focus() {
        let (mut app, _wire, id) = in_page();
        let draw_at = |app: &mut App, time| {
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)));
            let input = RawInput { time: Some(time), screen_rect, focused: false, ..Default::default() };
            app.ctx.clone().run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        say(id, Event::RightCtrl(true));
        draw_at(&mut app, 1.0);
        assert!(!app.reveals_keys());
        draw_at(&mut app, 1.25);
        assert!(app.reveals_keys() && gets_keys(id));
        say(id, Event::RightCtrl(false));
        draw_at(&mut app, 1.3);
        assert!(!app.reveals_keys() && gets_keys(id));
    }

    #[test]
    fn f6_alternates_between_a_new_tabs_address_bar_and_chat() {
        let (mut app, _wire) = window();
        draw(&mut app);
        let chat = app.message_box();
        for _ in 0..2 {
            draw_with(&mut app, 1.0, vec![key(Key::F6, Modifiers::NONE)]);
            draw(&mut app);
            assert!(app.browser.typed.is_some() && app.browser_focus_returns_to_chat());
            draw_with(&mut app, 1.0, vec![key(Key::F6, Modifiers::NONE)]);
            draw(&mut app);
            assert!(app.ctx.memory(|memory| memory.has_focus(chat)));
            assert!(app.browser_shown() && !app.browser_focus_returns_to_chat());
        }
        assert_eq!(app.browser.order.len(), 1);
    }

    #[test]
    fn f6_moves_the_keyboard_into_the_page_and_back_out() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let (tab, id) = front(&app);
        let message_box = app.message_box();
        app.ctx.memory_mut(|memory| memory.request_focus(message_box));
        draw(&mut app);
        assert!(!gets_keys(id));
        draw_with(&mut app, 1.0, vec![key(Key::F6, Modifiers::NONE)]);
        draw(&mut app);
        assert!(gets_keys(id), "{tab}");
        // In the page the key comes through the page, and the message box gets the keyboard.
        assert!(press(id, Chord { key: 0x75, ..Chord::default() }));
        (0..6).for_each(|_| draw(&mut app));
        assert!(!gets_keys(id));
        assert!(app.ctx.memory(|memory| memory.has_focus(message_box)));
    }

    #[test]
    fn the_page_has_the_keyboard_again_after_the_size_changed() {
        let (mut app, _wire) = window();
        crate::lens::begin(&app.ctx);
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let (tab, id) = front(&app);
        let zoom = |app: &mut App, lines: f32| {
            let chat = egui::Event::PointerMoved(pos2(1300.0, 400.0));
            draw_with(app, 1.0, vec![chat, wheel(lines)]);
            (0..4).for_each(|_| draw_with(app, 1.0, Vec::new()));
            assert!(page(id).unwrap().place.covered);
        };
        app.ctx.memory_mut(|memory| memory.stop_text_input());
        say(id, Event::Focus);
        draw(&mut app);
        assert!(gets_keys(id));
        zoom(&mut app, 3.0);
        (0..90).for_each(|_| draw_with(&mut app, 1.0, Vec::new()));
        assert!(gets_keys(id), "it had it before");
        webview::take_keyboard(Window(1));
        draw(&mut app);
        assert!(!gets_keys(id));
        zoom(&mut app, -9.0);
        app.browser.to_page = Some(tab);
        draw(&mut app);
        assert!(!gets_keys(id), "nobody can write in a page that is not seen");
        (0..90).for_each(|_| draw_with(&mut app, 1.0, Vec::new()));
        assert!(gets_keys(id), "it was about to get it");
    }

    #[test]
    fn closing_the_browser_hides_the_page_and_the_same_key_brings_it_back() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let (_, id) = front(&app);
        say(id, Event::Focus);
        draw(&mut app);
        let toggle = Chord { key: u32::from(b'J'), ctrl: true, alt: false, shift: true };
        assert!(press(id, toggle));
        draw(&mut app);
        assert!(!app.browser_shown() && !webview::has_keyboard(id));
        assert!(!page(id).unwrap().place.shown);
        draw_with(&mut app, 1.0, vec![key(Key::J, Modifiers::CTRL | Modifiers::SHIFT)]);
        draw(&mut app);
        assert!(page(id).unwrap().place.shown);
    }

    #[test]
    fn keys_go_where_they_belong() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let (_, id) = front(&app);
        say(id, Event::Focus);
        draw(&mut app);
        let chord = |key: u8, ctrl, alt, shift| Chord { key: key.into(), ctrl, alt, shift };
        for theirs in [
            chord(b'P', true, false, false),
            chord(b'C', true, false, false),
            chord(b'K', true, false, false),
            chord(b'5', false, true, false),
            chord(b'N', false, true, false),
            chord(b'J', false, false, false),
            chord(0x26, true, false, false),
        ] {
            assert!(!press(id, theirs), "{theirs:?}");
        }
        for ours in [
            chord(b'J', true, false, false),
            chord(b'N', false, true, true),
            chord(b'0', false, true, false),
            chord(b'1', false, true, false),
            chord(b'4', false, true, true),
            chord(0x27, true, true, false),
            // The app does these itself, because they can be changed, and an equals sign alone does nothing.
            chord(0x25, false, true, false),
            chord(0x27, false, true, false),
            chord(b'R', true, false, false),
            chord(0xbb, true, false, true),
            chord(0xbb, true, false, false),
            chord(b'P', true, false, true),
            chord(b'S', true, false, true),
            chord(b'W', true, false, false),
            chord(0x09, true, false, false),
        ] {
            assert!(webview_wants(id, ours), "{ours:?}");
        }
        assert!(!gets_keys(id), "most of them take the keyboard at once");
        say(id, Event::Focus);
        webview::news(id);
        // Making the chat wider can be repeated: the page keeps the keyboard.
        assert!(press(id, chord(0x25, true, true, false)));
        draw(&mut app);
        assert!(webview::has_keyboard(id) && app.stored.chat_width == Some(app.usual_chat + 40.0));
        assert!(press(id, chord(b'L', true, false, false)));
        draw(&mut app);
        assert!(!webview::has_keyboard(id) && app.browser.typed.is_some());
    }

    fn webview_wants(id: PageId, chord: Chord) -> bool {
        press(id, chord)
    }

    #[test]
    fn a_menu_has_a_hole_and_a_dialog_gets_a_picture() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let (tab, id) = front(&app);
        app.say("Something went wrong");
        draw(&mut app);
        app.notice = None;
        draw(&mut app);
        assert_eq!(page(id).unwrap().place.holes, []);
        app.open_palette();
        draw(&mut app);
        let place = page(id).unwrap().place;
        assert!(place.shown && !place.covered && place.holes.len() == 1, "{place:?}");
        assert!(matches!(place.holes[0], Hole { radius: 12, .. }));
        assert_eq!(page(id).unwrap().asked.iter().filter(|it| **it == Action::Picture).count(), 1);
        let mut png = Vec::new();
        let picture = image::DynamicImage::new_rgb8(8, 8);
        picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        say(id, Event::Picture(png));
        draw(&mut app);
        assert!(page(id).unwrap().place.covered && app.browser.tabs[&tab].picture.is_some());
        draw_with(&mut app, 1.0, vec![key(Key::Escape, Modifiers::NONE)]);
        draw(&mut app);
        assert!(!page(id).unwrap().place.covered && app.browser.tabs[&tab].picture.is_none());
    }

    fn click(app: &mut App, at: egui::Pos2) {
        draw_with(app, 1.0, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            let event = egui::Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
            draw_with(app, 1.0, vec![event]);
        }
    }

    #[test]
    fn clicking_outside_the_browser_leaves_it_open_without_focus() {
        let (mut app, _wire, id) = in_page();
        // The list, the strip at the left, the heading and the chat.
        for at in [pos2(200.0, 600.0), pos2(40.0, 600.0), pos2(600.0, 8.0), pos2(600.0, 400.0)] {
            assert!(gets_keys(id) && app.browser_header_lit(&app.ctx));
            click(&mut app, at);
            draw(&mut app);
            assert!(app.browser_shown() && !gets_keys(id) && !app.is_in_browser(), "{at:?}");
            assert!(!app.browser_focus_returns_to_chat());
            say(id, Event::Focus);
            draw(&mut app);
        }
        assert!(app.page_command("preview.focusUrl"));
        draw(&mut app);
        assert!(app.browser.typed.is_some());
        click(&mut app, pos2(200.0, 600.0));
        draw(&mut app);
        assert!(app.browser.typed.is_none() && !app.is_in_browser());
        let area = page(id).unwrap().place.area;
        click(&mut app, pos2(area.x as f32 + 300.0, area.y as f32 - 26.0));
        assert!(app.is_in_browser());
    }

    #[test]
    fn closing_find_after_clicking_away_does_not_refocus_the_page() {
        let (mut app, _wire, id) = in_page();
        assert!(app.page_command("preview.find"));
        draw(&mut app);
        click(&mut app, pos2(80.0, 600.0));
        draw_with(&mut app, 1.0, vec![key(Key::Escape, Modifiers::NONE)]);
        draw(&mut app);
        assert!(app.browser.find.is_none() && !gets_keys(id) && !app.is_in_browser());
    }

    #[test]
    fn the_menu_of_the_page_is_seen_at_once() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let (_, id) = front(&app);
        let area = page(id).unwrap().place.area;
        let button = pos2(area.right() as f32 - 20.0, area.y as f32 - 26.0);
        click(&mut app, button);
        assert!(egui::Popup::is_any_open(&app.ctx));
        draw_with(&mut app, 1.0, Vec::new());
        let holes = page(id).unwrap().place.holes;
        assert_eq!(holes.len(), 1, "in the picture after the click: {holes:?}");
        assert!(holes[0].area.width > 200 && holes[0].area.height > 150 && holes[0].radius == 12, "{holes:?}");
        // A click into the page closes the menu.
        say(id, Event::Focus);
        draw(&mut app);
        assert_eq!(page(id).unwrap().place.holes, []);
    }

    /// Writes letter by letter, as Windows tells it, while the page answers and takes the keyboard.
    fn write(app: &mut App, id: PageId, text: &str) {
        for sign in text.chars() {
            let letter = Key::from_name(&sign.to_uppercase().to_string()).unwrap();
            draw_with(app, 1.0, vec![key(letter, Modifiers::NONE), egui::Event::Text(sign.into())]);
            say(id, Event::Found { place: 1, count: 1000 });
            say(id, Event::FocusAlone);
            let mut state = page(id).unwrap().state;
            (state.title, state.audible) = (format!("Title {sign}"), !state.audible);
            say(id, Event::State(state));
            app.say(format!("Something happened after {sign}"));
            draw(app);
            assert!(!webview::has_keyboard(id), "after {sign}");
        }
    }

    /// A window with a page that the person clicked into.
    fn in_page() -> (App, fake::Wire, PageId) {
        let (mut app, wire) = window();
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let (_, id) = front(&app);
        say(id, Event::Focus);
        draw(&mut app);
        (app, wire, id)
    }

    #[test]
    fn consecutive_zoom_keys_step_from_the_last_requested_level() {
        let (mut app, _wire, _) = in_page();
        let (tab, _) = front(&app);
        for (step, expected) in [(1, 1.1), (1, 1.25), (1, 1.5), (-1, 1.25), (0, 1.0)] {
            app.zoom_page(&tab, step);
            assert_eq!(app.browser.tabs[&tab].zoom, expected);
        }
        draw(&mut app);
        assert_eq!(app.browser.tabs[&tab].zoom, 1.0);
    }

    #[test]
    fn repeating_a_browser_command_selects_the_current_text() {
        let (mut app, _wire, id) = in_page();
        for command in ["preview.focusUrl", "preview.find"] {
            for text in ["Cars", "Bikes"] {
                assert!(app.page_command(command));
                draw(&mut app);
                write(&mut app, id, text);
            }
            if command == "preview.focusUrl" {
                assert_eq!(app.browser.typed.as_deref(), Some("Bikes"));
            } else {
                assert_eq!(app.browser.find.as_ref().unwrap().text, "Bikes");
            }
        }
    }

    #[test]
    fn words_to_find_stay_in_their_field_while_the_page_answers() {
        let (mut app, mut wire, id) = in_page();
        assert!(press(id, Chord { key: b'F'.into(), ctrl: true, alt: false, shift: false }));
        draw(&mut app);
        write(&mut app, id, "Cars");
        let words = |app: &App| app.browser.find.as_ref().map(|find| find.text.clone());
        assert_eq!((words(&app).as_deref(), app.stored.draft("a")), (Some("Cars"), ""));
        // Enter goes to the next match, and the field keeps the keyboard.
        draw_with(&mut app, 1.0, vec![key(Key::Enter, Modifiers::NONE)]);
        draw(&mut app);
        assert_eq!(page(id).unwrap().asked.last(), Some(&Action::FindNext { back: false }));
        write(&mut app, id, "x");
        assert_eq!(words(&app).as_deref(), Some("Carsx"));
        // A click on the number or an arrow in the bar leaves the keyboard in the field too.
        let bar = page(id).unwrap().place.holes[0].area;
        for from_right in [106, 57] {
            click(&mut app, pos2((bar.right() - from_right) as f32, (bar.y + 18) as f32));
            draw(&mut app);
            write(&mut app, id, "y");
        }
        assert_eq!((words(&app).as_deref(), app.stored.draft("a")), (Some("Carsxyy"), ""));
        // After Escape the page has it again, although the search just ended.
        draw_with(&mut app, 1.0, vec![key(Key::Escape, Modifiers::NONE)]);
        draw(&mut app);
        assert!(app.browser.find.is_none() && webview::has_keyboard(id));
        assert!(!wire.has_asked("orchestration.dispatchCommand", "message.dispatch"));
    }

    /// Escape after a search, and then the page takes the keyboard without a word, as on the laptop.
    fn after_a_search() -> (App, fake::Wire, PageId) {
        let (mut app, wire, id) = in_page();
        app.shell.threads.values_mut().for_each(|thread| thread.latest_run_id = Some("r".into()));
        assert!(press(id, Chord { key: b'F'.into(), ctrl: true, alt: false, shift: false }));
        draw(&mut app);
        write(&mut app, id, "Cars");
        draw_with(&mut app, 1.0, vec![key(Key::Enter, Modifiers::NONE)]);
        draw_with(&mut app, 1.0, vec![key(Key::Escape, Modifiers::NONE)]);
        draw(&mut app);
        assert!(app.browser.find.is_none() && gets_keys(id), "it had the keyboard before the search");
        steal(id);
        (app, wire, id)
    }

    #[test]
    fn the_keyboard_comes_back_after_a_search_in_a_page() {
        let (mut app, _wire, id) = after_a_search();
        draw(&mut app);
        assert!(webview::has_keyboard(id), "the app sees who has it");
        app.show_thread("b");
        draw(&mut app);
        assert!(!gets_keys(id) && !webview::has_keyboard(id), "another thread");

        let (mut app, _wire, id) = after_a_search();
        app.open_view(View::Files);
        draw(&mut app);
        assert!(!gets_keys(id), "another tab");

        let (mut app, _wire, id) = after_a_search();
        app.hide_browser();
        draw(&mut app);
        assert!(!gets_keys(id), "the browser is closed");
    }

    #[test]
    fn a_search_from_the_menu_ends_in_the_window() {
        let (mut app, _wire, id) = in_page();
        app.take_keyboard_back();
        draw(&mut app);
        assert!(app.page_command("preview.find"));
        draw(&mut app);
        steal(id);
        draw_with(&mut app, 1.0, vec![key(Key::Escape, Modifiers::NONE)]);
        draw(&mut app);
        assert!(app.browser.find.is_none() && !gets_keys(id));
    }

    #[test]
    fn the_list_of_threads_opens_from_a_page() {
        let (mut app, _wire, id) = after_a_search();
        app.show_thread("b");
        app.show_thread("a");
        draw(&mut app);
        steal(id);
        let look = |app: &mut App, focused, modifiers| {
            let ctx = app.ctx.clone();
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)));
            let events = vec![egui::Event::ModifiersChanged(modifiers)];
            let input = RawInput { screen_rect, focused, events, ..RawInput::default() };
            ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        assert!(press(id, Chord { key: 0x09, ctrl: true, alt: false, shift: false }));
        // The window gets the keyboard, and with it what is held, only after this picture.
        look(&mut app, false, Modifiers::CTRL);
        assert!(app.switcher.is_some() && !gets_keys(id));
        look(&mut app, false, Modifiers::CTRL);
        look(&mut app, true, Modifiers::CTRL);
        assert!(app.switcher.is_some() && app.open.as_deref() == Some("a"));
        look(&mut app, true, Modifiers::NONE);
        assert_eq!((app.open.as_deref(), app.switcher.is_some()), (Some("b"), false));
    }

    #[test]
    fn every_field_keeps_what_is_written_in_it() {
        type Field = (&'static str, fn(&mut App), fn(&App) -> String);
        let fields: [Field; 10] = [
            (
                "address",
                |app| assert!(app.page_command("preview.focusUrl")),
                |app| app.browser.typed.clone().unwrap_or_default(),
            ),
            (
                "find in the thread",
                |app| app.open_find(),
                |app| app.find.as_ref().map(|find| find.text.clone()).unwrap_or_default(),
            ),
            ("search", |app| app.open_search(), |app| app.search.text.clone()),
            ("palette", |app| app.open_palette(), |app| app.palette.text.clone()),
            (
                "words in files",
                |app| app.open_contents(false),
                |app| app.palette.contents.as_ref().map(|contents| contents.text().to_owned()).unwrap_or_default(),
            ),
            ("idea", |app| app.open_idea_box(), |app| app.idea.text.clone()),
            ("folder", |app| app.open_add_project(), |app| app.new_project.as_ref().unwrap().text.clone()),
            (
                "name of a thread",
                |app| app.rename_open(),
                |app| app.renaming.as_ref().map(|renaming| renaming.text.clone()).unwrap_or_default(),
            ),
            ("models", |app| app.composer.show_models = true, |app| app.composer.search.clone()),
            (
                "files",
                |app| {
                    app.stored.sidebar_hidden = false;
                    app.open_view(View::Files);
                    app.viewers.find_file = true;
                },
                |app| app.viewers.search.clone(),
            ),
        ];
        for (name, open, look) in fields {
            let (mut app, _wire, id) = in_page();
            app.shell.threads.get_mut("a").unwrap().latest_run_id = Some("r".into());
            app.take_keyboard_back();
            open(&mut app);
            draw(&mut app);
            write(&mut app, id, "Cars");
            assert_eq!((look(&app).as_str(), app.stored.draft("a")), ("Cars", ""), "{name}");
        }
    }

    /// The main chat with "wo|rd" in its box, where the bar is the cursor, and a page beside it.
    fn with_draft() -> (App, fake::Wire, PageId) {
        let (mut app, wire, id) = in_page();
        for thread in app.shell.threads.values_mut() {
            thread.latest_run_id = Some("r".into());
        }
        app.take_keyboard_back();
        app.go_to_box(&app.ctx.clone());
        draw(&mut app);
        write(&mut app, id, "word");
        for _ in 0..2 {
            draw_with(&mut app, 1.0, vec![key(Key::ArrowLeft, Modifiers::NONE)]);
        }
        (app, wire, id)
    }

    /// The key with the letter that some systems send beside it, and more letters before the next picture.
    fn chat_key_and(words: &str) -> Vec<egui::Event> {
        let mut events = vec![key(Key::C, Modifiers::ALT), egui::Event::Text("c".into())];
        events.extend(words.chars().map(|sign| egui::Event::Text(sign.into())));
        events
    }

    const CHAT: Chord = Chord { key: b'C' as u32, ctrl: false, alt: true, shift: false };

    #[test]
    fn one_key_goes_back_to_the_main_chat_from_everywhere() {
        type Open = fn(&mut App);
        let places: [(&str, Open); 29] = [
            ("the box itself", |_| {}),
            ("address", |app| assert!(app.page_command("preview.focusUrl"))),
            ("find in a page", |app| assert!(app.page_command("preview.find"))),
            ("find in the thread", |app| app.open_find()),
            ("search", |app| app.open_search()),
            ("name of a thread", |app| app.rename_open()),
            ("palette", |app| app.open_palette()),
            ("projects", |app| app.open_projects()),
            ("words in files", |app| app.open_contents(false)),
            ("file by its name", |app| app.open_file_picker()),
            ("idea", |app| app.open_idea_box()),
            ("folder", |app| app.open_add_project()),
            ("icon", |app| app.open_icon_picker("p")),
            ("models", |app| app.composer.show_models = true),
            ("menu", |app| app.composer.opens = Some("mode")),
            ("settings", |app| app.open_sheet(crate::pages::Sheet::Settings)),
            ("new account", |app| {
                app.open_sheet(crate::pages::Sheet::Settings);
                app.open_new_account();
            }),
            ("usage", |app| app.open_sheet(crate::pages::Sheet::Usage)),
            ("activity", |app| app.open_sheet(crate::pages::Sheet::Activity)),
            ("updates", |app| app.open_sheet(crate::pages::Sheet::Upstream)),
            ("picture", |app| app.enlarged = Some(("x".into(), false))),
            ("files", |app| {
                app.open_view(View::Files);
                app.viewers.find_file = true;
            }),
            ("file", |app| {
                app.open_view(View::File("a.rs".into()));
                app.refresh_edit("a.rs", Some("let a = 1;"));
            }),
            ("changes", |app| app.open_view(View::Changes)),
            ("side chat", |app| app.open_view(View::Side("b".into()))),
            ("terminal", |app| app.toggle_terminals()),
            ("maximized views", |app| {
                app.open_view(View::Files);
                app.viewers.full = true;
            }),
            ("maximized browser", |app| app.browser.full = true),
            ("new tab", |app| app.choosing = true),
        ];
        for (name, open) in places {
            let (mut app, mut wire, _) = with_draft();
            let views = |app: &App| (app.viewers.tabs.len(), app.browser.order.len());
            open(&mut app);
            draw(&mut app);
            // Where the editor, the changes, the side chat and a terminal are.
            let deep = ["file", "changes", "side chat", "terminal"].contains(&name);
            if deep {
                let at = match name {
                    "terminal" => pos2(700.0, 780.0),
                    "side chat" => pos2(1100.0, 840.0),
                    _ => pos2(1250.0, 400.0),
                };
                click(&mut app, at);
                draw(&mut app);
                let elsewhere = app.ctx.memory(|memory| !memory.has_focus(app.message_box()));
                assert!(elsewhere, "{name} has the keyboard");
            }
            let before = (views(&app), app.terminals.shown);
            draw_with(&mut app, 1.0, chat_key_and("xyz"));
            draw(&mut app);
            assert_eq!(app.stored.draft("a"), "woxyzrd", "{name}");
            draw(&mut app);
            assert!(app.ctx.memory(|memory| memory.has_focus(app.message_box())), "{name}");
            draw_with(&mut app, 1.0, vec![egui::Event::Text("!".into())]);
            assert_eq!(app.stored.draft("a"), "woxyz!rd", "{name}");
            assert_eq!((views(&app), app.terminals.shown), before, "{name}: what is open stays open");
            assert!(!app.is_covered(&app.ctx) && !app.viewers.full && !app.browser.full && !app.choosing, "{name}");
            for kind in ["message.dispatch", "thread.stop"] {
                assert!(!wire.has_asked("orchestration.dispatchCommand", kind), "{name}");
            }
        }
    }

    #[test]
    fn the_key_works_in_a_page_that_has_the_keyboard_and_keeps_it_away() {
        let (mut app, _wire, id) = with_draft();
        say(id, Event::Focus);
        draw(&mut app);
        assert!(gets_keys(id));
        assert!(press(id, CHAT));
        // Before the next picture: the letters go to the window at once, and stand behind the key.
        assert!(!gets_keys(id));
        draw_with(&mut app, 1.0, "xyz".chars().map(|sign| egui::Event::Text(sign.into())).collect());
        draw(&mut app);
        assert_eq!(app.stored.draft("a"), "woxyzrd");
        // The page takes the keyboard by itself, at once and long after the last letter.
        for typed_before in [0, 60_000] {
            app.keyboard.typed_at -= typed_before;
            say(id, Event::FocusAlone);
            draw(&mut app);
            assert!(!gets_keys(id));
        }
        steal(id);
        draw(&mut app);
        assert!(!gets_keys(id));
        draw_with(&mut app, 1.0, vec![egui::Event::Text("!".into())]);
        assert_eq!(app.stored.draft("a"), "woxyz!rd");
        // A click into it still works.
        say(id, Event::Focus);
        draw(&mut app);
        assert!(gets_keys(id));
    }

    #[test]
    fn what_was_typed_before_the_key_stays_where_it_was_typed() {
        let (mut app, _wire, _) = with_draft();
        app.open_idea_box();
        draw(&mut app);
        let mut events = vec![egui::Event::Text("i".into()), egui::Event::Text("d".into())];
        events.extend(chat_key_and("xy"));
        draw_with(&mut app, 1.0, events);
        draw_with(&mut app, 1.0, vec![egui::Event::Text("z".into())]);
        draw(&mut app);
        assert_eq!((app.idea.text.as_str(), app.stored.draft("a")), ("id", "woxyzrd"));
    }

    #[test]
    fn a_question_that_needs_a_yes_or_no_stays_and_gets_no_answer() {
        let (mut app, mut wire, _) = with_draft();
        app.question = Some(crate::actions::Question::DeleteThread { id: "b".into(), title: "b".into() });
        draw(&mut app);
        draw_with(&mut app, 1.0, chat_key_and(""));
        draw(&mut app);
        assert!(app.question.is_some() && app.stored.draft("a") == "word");
        assert!(!wire.has_asked("orchestration.dispatchCommand", "thread.delete"));
    }

    #[test]
    fn the_key_can_be_another_one() {
        let (mut app, _wire, id) = with_draft();
        let shortcut = serde_json::json!({ "key": "j", "altKey": true });
        app.shortcuts.learn(&serde_json::json!([{ "command": "chat.focus", "shortcut": shortcut }]));
        say(id, Event::Focus);
        draw(&mut app);
        assert!(!press(id, CHAT) && press(id, Chord { key: b'J'.into(), ..CHAT }));
        draw(&mut app);
        assert!(!gets_keys(id));
    }

    #[test]
    fn a_name_can_be_changed_while_the_list_shows_what_was_searched() {
        let (mut app, _wire) = window();
        app.open_search();
        draw(&mut app);
        app.rename_open();
        (0..2).for_each(|_| draw(&mut app));
        assert!(app.renaming.is_none(), "the list never has a row for a thread without a run");
        app.shell.threads.get_mut("a").unwrap().latest_run_id = Some("r".into());
        app.open_search();
        app.search.text = "nothing like it".into();
        draw(&mut app);
        app.rename_open();
        (0..2).for_each(|_| draw(&mut app));
        assert!(app.renaming.as_ref().is_some_and(|renaming| renaming.started) && !app.search.open);
    }

    #[test]
    fn a_click_into_the_page_still_gives_it_the_keyboard() {
        let (mut app, _wire, id) = in_page();
        app.page_command("preview.find");
        draw(&mut app);
        write(&mut app, id, "Ca");
        say(id, Event::Focus);
        draw(&mut app);
        assert!(webview::has_keyboard(id) && app.ctx.memory(|memory| memory.focused()).is_none());
        // Without a search or words that are written, a page is believed: a finger is no button of the mouse.
        app.take_keyboard_back();
        (app.keyboard.searched_at, app.keyboard.typed_at) = (0, 0);
        say(id, Event::FocusAlone);
        draw(&mut app);
        assert!(webview::has_keyboard(id));
    }

    #[test]
    fn a_page_can_open_another_and_close_it() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://example.com/", "work");
        app.open_view(View::Files);
        draw(&mut app);
        let (tab, id) = front(&app);
        let other = webview::open(Window(1), "https://sign-in.example/", page(id).unwrap().profile, 1.0);
        say(id, Event::Opened { page: other, url: String::new() });
        draw(&mut app);
        assert_eq!(front(&app).1, other);
        assert_eq!(app.browser.active_tab, 1, "it is beside the tab that opened it");
        assert_eq!(app.browser.tabs[app.front_page().unwrap()].profile, "work");
        say(other, Event::Closed);
        draw(&mut app);
        assert_eq!((front(&app).0, count()), (tab, 1));
    }

    #[test]
    fn the_browser_does_not_open_the_app_itself() {
        let (mut app, _wire) = window();
        app.address = "http://127.0.0.1:14073".into();
        let tab = app.open_page_tab("", DEFAULT);
        app.open_typed(&tab, "localhost:14073/threads");
        draw(&mut app);
        assert_eq!(count(), 0);
        app.open_typed(&tab, "file:///etc/passwd");
        draw(&mut app);
        assert_eq!(count(), 0);
        app.open_typed(&tab, "localhost:5173");
        draw(&mut app);
        assert_eq!(count(), 1);
    }

    #[test]
    fn a_file_is_saved_only_after_a_yes() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let (tab, id) = front(&app);
        let height = page(id).unwrap().place.area.height;
        for number in [4, 5] {
            say(id, Event::Download { number, name: "a.pdf".into(), from: "https://example.com/a".into() });
        }
        draw(&mut app);
        assert!(page(id).unwrap().place.area.height < height, "the question is above the page and not under it");
        app.answer_download(&tab, false);
        app.answer_download(&tab, true);
        let asked = page(id).unwrap().asked;
        let answers: Vec<_> = asked.iter().filter(|it| matches!(it, Action::Download { .. })).collect();
        assert_eq!(
            answers,
            [&Action::Download { number: 4, allowed: false }, &Action::Download { number: 5, allowed: true }]
        );
    }

    #[test]
    fn a_page_asks_before_the_camera_and_hears_the_answer() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://meet.example.com/", DEFAULT);
        draw(&mut app);
        let (tab, id) = front(&app);
        let (kind, from) = ("camera".to_owned(), "https://meet.example.com/".to_owned());
        say(id, Event::Permission { number: 7, kind, from });
        draw(&mut app);
        let wanted = app.browser.tabs[&tab].wanted.front().cloned().unwrap();
        assert_eq!(wanted.permission.as_deref(), Some("camera"));
        app.answer_download(&tab, true);
        let asked = page(id).unwrap().asked;
        assert!(asked.contains(&Action::Permission { number: 7, allowed: true }));
        assert!(!asked.iter().any(|it| matches!(it, Action::Download { .. })));
    }

    #[test]
    fn a_video_in_full_screen_takes_the_window_and_gives_it_back() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://video.example.com/", DEFAULT);
        draw(&mut app);
        let (_, id) = front(&app);
        let before = (app.viewers.full, app.stored.sidebar_hidden);
        say(id, Event::FullScreen(true));
        draw(&mut app);
        assert!(app.viewers.full && app.stored.sidebar_hidden);
        say(id, Event::FullScreen(false));
        draw(&mut app);
        assert_eq!((app.viewers.full, app.stored.sidebar_hidden), before);
    }

    #[test]
    fn chrome_keys_open_and_go_through_tabs() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        assert!(app.page_command("preview.newTab"));
        assert_eq!(app.browser.order.len(), 2);
        assert_eq!(app.browser.active_tab, 1);
        assert!(app.page_command("preview.nextTab"));
        assert_eq!(app.browser.active_tab, 0);
        assert!(app.page_command("preview.previousTab"));
        assert_eq!(app.browser.active_tab, 1);
        let new = &app.browser.order[1];
        assert!(app.browser.tabs[new].url.is_empty(), "a new tab shows the start page");
    }

    #[test]
    fn print_and_developer_tools_reach_the_page() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        let (_, id) = front(&app);
        assert!(app.page_command("preview.print"));
        assert!(app.page_command("preview.devTools"));
        let asked = page(id).unwrap().asked;
        assert!(asked.contains(&Action::Print) && asked.contains(&Action::DevTools));
    }

    #[test]
    fn what_cannot_load_says_so_and_can_be_tried_again() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://nowhere.invalid/", DEFAULT);
        draw(&mut app);
        let (tab, id) = front(&app);
        assert!(app.browser.tabs[&tab].failed.is_some() && !page(id).unwrap().place.shown);
        app.act_on_page(&tab, Action::Reload);
        assert_eq!(page(id).unwrap().asked, [Action::Navigate("https://nowhere.invalid/".into())]);
        webview::close(id);
        say(id, Event::Gone("The browser stopped".into()));
        draw(&mut app);
        assert_eq!(count(), 0, "it does not start again by itself");
        app.act_on_page(&tab, Action::Reload);
        draw(&mut app);
        assert_eq!(count(), 1);
    }

    #[test]
    fn tabs_come_back_without_those_that_leave_no_traces() {
        let (mut app, _wire) = window();
        app.open_page_tab("https://example.com/", DEFAULT);
        draw(&mut app);
        app.open_page_tab("https://secret.example/", INCOGNITO);
        draw(&mut app);
        app.show_thread("b");
        draw(&mut app);
        let stored = serde_json::to_string(&app.stored).unwrap();
        assert!(stored.contains("https://example.com/") && !stored.contains("secret.example"));
        assert_eq!(app.visits().len(), 0, "only what the person typed or chose is on the list");
        app.browser.close_all();
        app.browser.order.clear();
        app.bring_page_tabs();
        let names: Vec<_> = app.browser.order.iter().map(|id| app.page_name(id)).collect();
        assert_eq!(names, ["Stand-in for example.com", "Browser"]);
    }

    #[test]
    fn keys_of_windows_become_keys_of_the_app_and_back() {
        for (key, modifiers) in crate::shortcuts::Shortcuts::default().keys_of(&OVER_PAGE) {
            let all: Vec<Chord> = chords(key, modifiers).collect();
            assert!(!all.is_empty(), "{key:?} has no number");
            for chord in all {
                // Most keyboards write the plus with Shift.
                let shift = modifiers.shift || (chord.key == 0xbb && key == Key::Plus);
                assert_eq!(
                    (key_of(chord), modifiers_of(chord)),
                    (Some(key), Modifiers { shift, ..modifiers }),
                    "{chord:?}"
                );
            }
        }
        let chord = |key, shift| Chord { key, ctrl: true, alt: false, shift };
        assert_eq!(key_of(chord(0xbb, false)), Some(Key::Equals));
        assert_eq!(key_of(chord(0xbb, true)), Some(Key::Plus));
        assert_eq!(key_of(chord(0x6b, false)), Some(Key::Plus));
    }

    impl App {
        /// Places a page again without looking for its place.
        fn place_after_test(&mut self, id: PageId) {
            let place = page(id).unwrap().place;
            webview::place(id, self.browser.window().unwrap(), place);
        }
    }
}
