//! The counters of Windows that its Task Manager shows. Asking for them costs little, and nothing runs between two questions.
//! Also where a folder went that was moved, and keeping the computer awake.

#[cfg(windows)]
mod asked;
#[cfg(windows)]
pub use asked::{Query, cards};
#[cfg(windows)]
mod awake;
#[cfg(windows)]
pub use awake::Awake;
#[cfg(windows)]
mod folder;
#[cfg(windows)]
pub use folder::folder_with;

/// A connected network card.
pub struct Card {
    pub id: u64,
    pub is_wifi: bool,
    /// Bytes since the card was there.
    pub received: u64,
    pub sent: u64,
}
