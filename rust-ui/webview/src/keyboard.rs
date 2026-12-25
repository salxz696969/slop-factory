//! Who has the keyboard: what the app noted, against what Windows says. A page can have it without having told,
//! and then the app must not trust its note, or no click ever brings the keyboard back.

use crate::wire::PageId;

/// A page in which Windows has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Holder {
    pub page: PageId,
    /// The person can see the page.
    pub seen: bool,
}

#[derive(Debug, PartialEq)]
pub enum Next {
    Nothing,
    /// The page took the keyboard without a word, so it is noted now and the app hears of it.
    Note(PageId),
    /// Nobody can write in a page that is not seen.
    Take,
}

/// What to do when the note and Windows are compared.
pub fn compare(noted: Option<PageId>, holder: Option<Holder>) -> Next {
    match holder {
        Some(holder) if !holder.seen => Next::Take,
        Some(holder) if noted != Some(holder.page) => Next::Note(holder.page),
        _ => Next::Nothing,
    }
}

/// Whether the window has to ask Windows for the keyboard. Asking for a window that is not the active one would bring
/// it before the one the person works in; it gets the keyboard by itself when they come back. A click makes it active.
#[cfg(any(windows, test))]
pub fn must_ask(has_it: bool, is_active: bool, clicked: bool) -> bool {
    !has_it && (is_active || clicked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_is_believed_and_not_the_note() {
        let (page, other) = (PageId::new(), PageId::new());
        let held = |seen| Some(Holder { page, seen });
        assert_eq!(compare(None, held(true)), Next::Note(page));
        assert_eq!(compare(Some(other), held(true)), Next::Note(page));
        assert_eq!(compare(Some(page), held(true)), Next::Nothing);
        assert_eq!(compare(Some(page), held(false)), Next::Take);
        assert_eq!(compare(None, held(false)), Next::Take);
        assert_eq!(compare(None, None), Next::Nothing);
    }

    #[test]
    fn a_window_behind_another_one_does_not_come_to_the_front() {
        assert!(must_ask(false, true, false) && must_ask(false, false, true));
        assert!(!must_ask(false, false, false) && !must_ask(true, true, true));
    }
}
