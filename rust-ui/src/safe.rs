//! No text of an agent, no file and no answer of a server may end the program. Where something is taken
//! apart that comes from outside, it is `tried`, and what fails costs only the part that was being done.

use std::collections::BTreeSet;
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// Runs something, and gives nothing if it failed in a way that would end the program.
pub fn tried<T>(run: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(run)).ok()
}

/// The file with the threads that were opened a moment ago.
const OPENING: &str = "opening";
/// Where the program failed. Only places in its source are in there, and no text of the person.
const PROBLEMS: &str = "problems.txt";
/// A picture that fails fails many times a second.
const MOST: u64 = 50_000;

static OPEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Notes each failure in this folder.
pub fn note_problems(folder: &Path) {
    let file = folder.join(PROBLEMS);
    let _ = std::fs::create_dir_all(folder);
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |problem| {
        usual(problem);
        let small = std::fs::metadata(&file).map_or(true, |file| file.len() < MOST);
        if let (Some(place), true) = (problem.location(), small) {
            let opened = std::fs::OpenOptions::new().append(true).create(true).open(&file);
            let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
            let _ = opened.and_then(|mut file| writeln!(file, "{time} {place}"));
        }
    }));
}

/// A thread comes to the screen, or was there long enough to know that it does no harm.
pub fn note_opening(folder: &Path, thread: &str, done: bool) {
    // Tests have no folder.
    if folder.as_os_str().is_empty() {
        return;
    }
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    let changed = if done { open.remove(thread) } else { open.insert(thread.to_owned()) };
    if changed {
        write(folder, &open);
    }
}

fn write(folder: &Path, open: &BTreeSet<String>) {
    let file = folder.join(OPENING);
    let _ = if open.is_empty() {
        std::fs::remove_file(file)
    } else {
        let lines: Vec<&str> = open.iter().map(String::as_str).collect();
        std::fs::create_dir_all(folder).and_then(|()| std::fs::write(file, lines.join("\n")))
    };
}

/// The person closed the program, so whatever was open does no harm.
pub fn close(folder: &Path) {
    let _ = std::fs::remove_file(folder.join(OPENING));
}

/// The threads that were just opened when the program ended the last time without being closed. They stay
/// closed at the next start, or else it would end again and again.
pub fn harmful(folder: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(folder.join(OPENING)).unwrap_or_default();
    close(folder);
    text.lines().map(str::to_owned).collect()
}

/// Set for a program that was started because the one before it failed.
const AGAIN: &str = "SLOP_FACTORY_FAILED_AT";

/// Starts the program once more with the same options. One that fails again within a minute stays closed.
pub fn start_again() -> bool {
    let now = crate::clock::now();
    let before = std::env::var(AGAIN).ok().and_then(|at| at.parse::<i64>().ok());
    if before.is_some_and(|before| (now - before).abs() < 60_000) {
        return false;
    }
    let Ok(program) = std::env::current_exe() else { return false };
    std::process::Command::new(program).args(std::env::args_os().skip(1)).env(AGAIN, now.to_string()).spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_that_ended_the_program_stays_closed_at_the_next_start() {
        let folder = std::env::temp_dir().join(format!("slop-factory-safe-{}", std::process::id()));
        note_opening(&folder, "good", false);
        note_opening(&folder, "bad", false);
        note_opening(&folder, "good", true);
        assert_eq!(harmful(&folder), ["bad"]);
        assert!(harmful(&folder).is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
