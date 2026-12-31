//! What the window asks of a page and what it hears about it.

use std::cell::{Cell, RefCell};

/// A page, by a number that no other page gets, so that late news about a closed one is recognized.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PageId(u64);

impl PageId {
    pub(crate) fn new() -> Self {
        thread_local! {
            static LAST: Cell<u64> = const { Cell::new(0) };
        }
        LAST.set(LAST.get() + 1);
        PageId(LAST.get())
    }
}

/// A window of the system, by its handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Window(pub isize);

/// In pixels of the screen, from the corner of the window's content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    pub fn right(&self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.height
    }

    pub fn holds(&self, other: &Area) -> bool {
        self.x <= other.x && self.y <= other.y && self.right() >= other.right() && self.bottom() >= other.bottom()
    }
}

/// A part of the page through which the window behind it is seen, with the radius of its corners.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hole {
    pub area: Area,
    pub radius: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub area: Area,
    /// Whether the tab of the page is the one that shows. The others stop drawing.
    pub shown: bool,
    /// A picture stands in for the page. It keeps running, so that it is back at once.
    pub covered: bool,
    /// Where the window has something that lies over the page, such as a menu.
    pub holes: Vec<Hole>,
    /// How much larger than usual the page is drawn, in thousandths. It keeps its lines and everything in them.
    pub grown: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    /// Pages with the same name share their data.
    pub name: String,
    /// Nothing is kept after the last page with it.
    pub private: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Navigate(String),
    Back,
    Forward,
    Reload,
    /// Loads everything again, also what is kept from the last time.
    HardReload,
    Stop,
    Zoom(f64),
    Mute(bool),
    /// The page gets the keyboard.
    Focus,
    ClearCookies,
    ClearCache,
    /// Looks for words, or ends that when there are none.
    Find(String),
    FindNext {
        back: bool,
    },
    /// Asks for a picture of what the page shows.
    Picture,
    /// The answer to `Event::Download`.
    Download {
        number: u64,
        allowed: bool,
    },
    /// Opens the tools for developers of the page in a window of their own, as F12 does in Chrome.
    DevTools,
    /// Shows the print dialog of the page, as Ctrl+P does in Chrome.
    Print,
    /// The answer to `Event::Permission`. A yes is kept for the site in the profile, as in Chrome.
    Permission {
        number: u64,
        allowed: bool,
    },
    /// Runs a script in a page of the app itself, see `open_own`. Other pages do nothing with it.
    Run(String),
    /// A command of the protocol for developers, with its parameters as JSON. Its answer has the same number.
    Protocol {
        number: u64,
        method: String,
        parameters: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Nav {
    Loading,
    Done,
    /// The name Chromium has for the reason.
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub url: String,
    pub title: String,
    pub nav: Nav,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub zoom: f64,
    pub muted: bool,
    pub audible: bool,
}

/// A key by the number Windows has for it, with those that are held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Chord {
    pub key: u32,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    State(State),
    /// The page took the keyboard after a click or because the app wanted it, so menus of the app close.
    Focus,
    /// The page took the keyboard, and nobody is known to have wanted that. Looking for words does it.
    FocusAlone,
    /// Right Ctrl alone went down in a page, or the hold ended.
    RightCtrl(bool),
    /// A key of the app that was pressed in the page.
    Key {
        chord: Chord,
        repeat: bool,
    },
    /// The page opened another one, which is there already.
    Opened {
        page: PageId,
        url: String,
    },
    /// The icon of the page as a PNG, or none.
    Icon(Option<Vec<u8>>),
    /// The place of the match on the screen, counted from 1, and how many there are.
    Found {
        place: i32,
        count: i32,
    },
    /// A PNG of what the page shows.
    Picture(Vec<u8>),
    /// The page wants to save a file. Nothing is written before the answer.
    Download {
        number: u64,
        name: String,
        from: String,
    },
    /// The page wants the camera, the microphone, the place or the clipboard. It waits for the answer.
    Permission {
        number: u64,
        /// One of `camera`, `microphone`, `location` or `clipboard`.
        kind: String,
        /// The site that asks.
        from: String,
    },
    /// A video or another part of the page went to full screen, or came back.
    FullScreen(bool),
    /// The answer to `Action::Protocol` as JSON, or why there is none.
    Answer {
        number: u64,
        outcome: Result<String, String>,
    },
    /// What a page of the app itself has to say, see `open_own`.
    Said(String),
    /// The page closed itself, as sign-in windows do.
    Closed,
    /// The page cannot be there, or is not there any more.
    Gone(String),
}

type Wake = Box<dyn Fn()>;

thread_local! {
    static NEWS: RefCell<Vec<(PageId, Event)>> = const { RefCell::new(Vec::new()) };
    static WAKE: RefCell<Option<Wake>> = const { RefCell::new(None) };
}

pub(crate) fn wake_with(wake: Wake) {
    WAKE.set(Some(wake));
}

pub(crate) fn tell(page: PageId, event: Event) {
    NEWS.with_borrow_mut(|news| {
        // Only the last state counts, and a page can report many in a moment.
        if matches!(event, Event::State(_)) {
            news.retain(|(known, old)| *known != page || !matches!(old, Event::State(_)));
        }
        news.push((page, event));
    });
    WAKE.with_borrow(|wake| wake.iter().for_each(|wake| wake()));
}

/// What was heard of a page since the last question, in order.
pub fn news(page: PageId) -> Vec<Event> {
    NEWS.with_borrow_mut(|news| news.extract_if(.., |(known, _)| *known == page).map(|(_, event)| event).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn news_come_in_order_and_only_the_last_state_counts() {
        let (one, other) = (PageId::new(), PageId::new());
        assert_ne!(one, other);
        let state = |title: &str| {
            Event::State(State {
                url: "https://example.com/".into(),
                title: title.into(),
                nav: Nav::Loading,
                can_go_back: false,
                can_go_forward: false,
                zoom: 1.0,
                muted: false,
                audible: false,
            })
        };
        tell(one, state("a"));
        tell(other, state("other"));
        tell(one, Event::Focus);
        tell(one, state("b"));
        assert_eq!(news(one), [Event::Focus, state("b")]);
        assert_eq!(news(one), []);
        assert_eq!(news(other), [state("other")]);
    }

    #[test]
    fn an_area_holds_what_lies_in_it() {
        let area = |x, y, width, height| Area { x, y, width, height };
        assert!(area(0, 0, 10, 10).holds(&area(2, 2, 8, 8)));
        assert!(!area(0, 0, 10, 10).holds(&area(2, 2, 9, 8)));
    }
}
