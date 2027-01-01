//! Windows has WebView2 and a Mac has WebKit, so on other systems a page says that it cannot be there. For tests and
//! for looking at the window in the cloud, a stand-in answers like a page does, without loading anything:
//! with `pretend`, or with the environment variable `SLOP_FACTORY_STAND_IN_PAGES`.

use crate::keyboard::{Holder, Next, compare};
use crate::wire::{Action, Chord, Event, Nav, PageId, Place, Profile, State, Window, tell, wake_with};
use crate::{Setup, rules};
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Page {
    pub window: Window,
    pub profile: Profile,
    pub place: Place,
    pub state: State,
    /// What the app asked for, in order.
    pub asked: Vec<Action>,
    visited: Vec<String>,
    /// How many of them lie before the one that shows.
    before: usize,
    /// Words are looked for.
    searches: bool,
}

#[derive(Default)]
struct Host {
    pretends: bool,
    closed: Vec<rules::Closed>,
    pages: HashMap<PageId, Page>,
    /// The page that has the keyboard as far as the app knows, and the one that gets the keys.
    keyboard: Option<PageId>,
    focus: Option<PageId>,
    keys: HashMap<Chord, bool>,
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::default();
}

fn host<T>(look: impl FnOnce(&mut Host) -> T) -> T {
    HOST.with_borrow_mut(look)
}

/// From now on pages of this thread are pretended.
pub fn pretend() {
    host(|host| host.pretends = true);
}

/// Whether the pages of this thread are pretended.
pub fn pretends() -> bool {
    host(|host| host.pretends)
}

/// The page as the app made it, or nothing when it is closed.
pub fn page(id: PageId) -> Option<Page> {
    host(|host| host.pages.get(&id).cloned())
}

/// How many pages are open.
pub fn count() -> usize {
    host(|host| host.pages.len())
}

/// Lets a page do something by itself.
pub fn say(id: PageId, event: Event) {
    if matches!(event, Event::Focus | Event::FocusAlone) {
        host(|host| (host.keyboard, host.focus) = (Some(id), Some(id)));
    }
    tell(id, event);
}

/// Lets a page take the keyboard without telling.
pub fn steal(id: PageId) {
    host(|host| (host.keyboard, host.focus) = (None, Some(id)));
}

/// Whether the keys really go to this page.
pub fn gets_keys(id: PageId) -> bool {
    host(|host| host.focus == Some(id))
}

/// Presses a key while a page has the keyboard. Gives whether it belongs to the app.
pub fn press(id: PageId, chord: Chord) -> bool {
    let leaves = host(|host| host.keys.get(&chord).copied());
    let takes = leaves.is_some();
    if leaves == Some(true) {
        // As in WebView2: what is typed next goes to the window at once.
        host(|host| (host.keyboard, host.focus) = (None, None));
    }
    if takes {
        tell(id, Event::Key { chord, repeat: false });
    }
    takes
}

pub fn configure(setup: Setup) {
    wake_with(setup.wake);
    let pretends = std::env::var_os("SLOP_FACTORY_STAND_IN_PAGES").is_some();
    host(|host| {
        host.closed = setup.closed;
        host.pretends |= pretends;
    });
}

pub fn want_keys(keys: impl IntoIterator<Item = (Chord, bool)>) {
    host(|host| host.keys = keys.into_iter().collect());
}

#[cfg(not(target_os = "macos"))]
pub fn want_own_keys(_: impl IntoIterator<Item = (Chord, bool)>) {}

/// Whether there are pages of the app itself.
#[cfg(not(target_os = "macos"))]
pub fn shows_files() -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub fn edit(_: &str) -> bool {
    false
}

pub fn has_keyboard(id: PageId) -> bool {
    host(|host| host.keyboard == Some(id))
}

pub fn has_person(id: PageId) -> bool {
    has_keyboard(id)
}

pub fn take_keyboard(window: Window) {
    host(|host| {
        let own = |id: &mut PageId| host.pages.get(id).is_none_or(|page| page.window == window);
        host.keyboard.take_if(own);
        host.focus.take_if(own);
    });
}

pub fn keep_keyboard(window: Window) {
    take_keyboard(window);
}

pub fn check_keyboard(window: Window) {
    let next = host(|host| {
        let holder =
            host.focus.and_then(|id| Some((id, host.pages.get(&id)?))).filter(|(_, page)| page.window == window);
        let holder = holder.map(|(id, page)| Holder { page: id, seen: page.place.shown && !page.place.covered });
        compare(host.keyboard, holder)
    });
    match next {
        Next::Nothing => {}
        Next::Take => take_keyboard(window),
        Next::Note(id) => say(id, Event::FocusAlone),
    }
}

pub fn who_has_keyboard(_: Window) -> &'static str {
    host(|host| if host.focus.is_some() { "page" } else { "app" })
}

/// No touchpad here.
pub fn fingers(_: Window) -> crate::Fingers {
    crate::Fingers::default()
}

pub fn window_being_drawn() -> Option<Window> {
    Some(Window(1))
}

pub fn open(window: Window, url: &str, profile: Profile, zoom: f64) -> PageId {
    let id = PageId::new();
    if !host(|host| host.pretends) {
        tell(id, Event::Gone("The browser works on Windows and on a Mac.".into()));
        return id;
    }
    let state = State {
        url: String::new(),
        title: String::new(),
        nav: Nav::Loading,
        can_go_back: false,
        can_go_forward: false,
        zoom,
        muted: false,
        audible: false,
    };
    let page = Page {
        window,
        profile,
        place: Place::default(),
        state,
        asked: Vec::new(),
        visited: Vec::new(),
        before: 0,
        searches: false,
    };
    host(|host| host.pages.insert(id, page));
    go(id, url);
    id
}

/// A page of the app itself, which may reach the servers of the app and talk with the window.
pub fn open_own(window: Window, url: &str) -> PageId {
    let closed = host(|host| std::mem::take(&mut host.closed));
    let id = open(window, url, Profile { name: "own".into(), private: true }, 1.0);
    host(|host| host.closed = closed);
    id
}

fn go(id: PageId, url: &str) {
    let allowed = host(|host| rules::may_open(url, &host.closed));
    host(|host| {
        let Some(page) = host.pages.get_mut(&id).filter(|_| allowed) else { return };
        page.visited.truncate(if page.visited.is_empty() { 0 } else { page.before + 1 });
        page.visited.push(url.to_owned());
        page.before = page.visited.len() - 1;
    });
    show(id);
}

fn show(id: PageId) {
    let state = host(|host| {
        let page = host.pages.get_mut(&id)?;
        page.state.url.clone_from(page.visited.get(page.before)?);
        let name = url::Url::parse(&page.state.url).ok()?.host_str().unwrap_or("nothing").to_owned();
        // Names that end in `.invalid` never lead anywhere.
        page.state.nav =
            if name.ends_with(".invalid") { Nav::Failed("ERR_NAME_NOT_RESOLVED".into()) } else { Nav::Done };
        page.state.title = format!("Stand-in for {name}");
        page.state.can_go_back = page.before > 0;
        page.state.can_go_forward = page.before + 1 < page.visited.len();
        Some(page.state.clone())
    });
    if let Some(state) = state {
        tell(id, Event::State(state));
    }
}

pub fn act(id: PageId, action: Action) {
    let Some(()) = host(|host| host.pages.get_mut(&id).map(|page| page.asked.push(action.clone()))) else { return };
    let change = |change: &dyn Fn(&mut Page)| host(|host| host.pages.get_mut(&id).map(change)).unwrap_or_default();
    match action {
        Action::Navigate(url) => return go(id, &url),
        Action::Back => change(&|page| page.before = page.before.saturating_sub(1)),
        Action::Forward => change(&|page| page.before = (page.before + 1).min(page.visited.len() - 1)),
        Action::Zoom(factor) => change(&|page| page.state.zoom = factor),
        Action::Mute(muted) => change(&|page| page.state.muted = muted),
        Action::Focus => return say(id, Event::Focus),
        Action::Protocol { number, method, .. } => {
            let outcome = Ok(format!(r#"{{"stand-in for":"{method}"}}"#));
            return tell(id, Event::Answer { number, outcome });
        }
        Action::Find(words) => {
            let before = host(|host| {
                host.pages.get_mut(&id).map(|page| std::mem::replace(&mut page.searches, !words.is_empty()))
            });
            // On the laptop the page takes the keyboard when the words change.
            if before == Some(true) {
                say(id, Event::FocusAlone);
            }
            if !words.is_empty() {
                tell(id, Event::Found { place: 1, count: 3 });
            }
            return;
        }
        _ => return,
    }
    show(id);
}

/// What the screen shows of this part of the window: all of it, in gray.
pub fn look(_: Window, area: crate::Area) -> Option<(crate::Area, Vec<u8>)> {
    let count = usize::try_from(area.width).ok()? * usize::try_from(area.height).ok()?;
    (count > 0).then(|| (area, [0x90, 0x90, 0x98, 0xff].repeat(count)))
}

pub(crate) fn area_of(id: PageId) -> Option<crate::Area> {
    page(id).map(|page| page.place.area)
}

pub fn place(id: PageId, window: Window, place: Place) {
    host(|host| {
        let Some(page) = host.pages.get_mut(&id) else { return };
        if !place.shown {
            host.keyboard.take_if(|page| *page == id);
            host.focus.take_if(|page| *page == id);
        }
        (page.window, page.place) = (window, place);
    });
}

pub fn close(id: PageId) {
    host(|host| {
        host.pages.remove(&id);
        host.keyboard.take_if(|page| *page == id);
        host.focus.take_if(|page| *page == id);
    });
    crate::wire::news(id);
}
