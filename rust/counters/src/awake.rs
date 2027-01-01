//! Keeps the computer from going to sleep.

use std::sync::mpsc::{self, Sender};
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};

/// As long as this is there, Windows does not sleep by itself. The screen may still go dark.
pub struct Awake(#[allow(dead_code, reason = "its end is what the thread waits for")] Sender<()>);

impl Awake {
    pub fn new() -> Self {
        let (held, waiting) = mpsc::channel::<()>();
        // Windows keeps the wish for as long as the thread that made it lives.
        std::thread::spawn(move || {
            // SAFETY: it takes and gives plain numbers.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            let _ = waiting.recv();
            // SAFETY: as above.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        });
        Awake(held)
    }
}

impl Default for Awake {
    fn default() -> Self {
        Self::new()
    }
}
