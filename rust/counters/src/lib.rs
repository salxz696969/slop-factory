//! The counters of Windows that its Task Manager shows. Asking for them costs little, and nothing runs between two questions.

#[cfg(windows)]
mod asked;
#[cfg(windows)]
pub use asked::{Query, cards};

/// A connected network card.
pub struct Card {
    pub id: u64,
    pub is_wifi: bool,
    /// Bytes since the card was there.
    pub received: u64,
    pub sent: u64,
}
