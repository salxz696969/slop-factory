//! Files that web pages of the browser panel send. They grow in a folder of the program, and only a
//! whole one comes to the downloads of the person, as in the Electron version.

use std::fs::{self, OpenOptions};
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// The limit of `apps/server/src/preview/ServerBrowser.ts`.
pub const MOST_BYTES: i64 = 1024 * 1024 * 1024;
/// At the same time, for one tab.
pub const MOST_FILES: usize = 20;

/// Where files grow. What an earlier run left there goes away.
pub fn folder(data: &Path) -> PathBuf {
    data.join("browser-downloads")
}

/// The unfinished file. It keeps a plain ending, because Windows checks files by it.
pub fn part(folder: &Path, number: u64, wanted: &Path) -> PathBuf {
    let ending = wanted
        .extension()
        .and_then(|ending| ending.to_str())
        .filter(|ending| (1..=10).contains(&ending.len()))
        .filter(|ending| ending.bytes().all(|sign| sign.is_ascii_alphanumeric()));
    let name = format!("{}-{number}", std::process::id());
    folder.join(match ending {
        Some(ending) => format!("{name}.{ending}"),
        None => name,
    })
}

/// Moves a finished file to `wanted`, or to a free name beside it, and says where it is.
pub fn keep(part: &Path, wanted: &Path) -> Result<PathBuf> {
    let stem = wanted.file_stem().unwrap_or_default().to_string_lossy();
    let ending = match wanted.extension() {
        Some(ending) => format!(".{}", ending.to_string_lossy()),
        None => String::new(),
    };
    for attempt in 0..100 {
        let target = match attempt {
            0 => wanted.to_owned(),
            _ => wanted.with_file_name(format!("{stem} ({attempt}){ending}")),
        };
        // Takes the name first, so that nothing that is there already is lost.
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
        // Another drive needs a copy.
        let moved = fs::rename(part, &target).or_else(|_| fs::copy(part, &target).map(drop));
        if let Err(error) = moved {
            let _ = fs::remove_file(&target);
            return Err(error);
        }
        let _ = fs::remove_file(part);
        return Ok(target);
    }
    Err(Error::from(ErrorKind::AlreadyExists))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_file_never_replaces_another() {
        let work = std::env::temp_dir().join(format!("slop-downloads-{}", std::process::id()));
        let _ = fs::remove_dir_all(&work);
        fs::create_dir_all(&work).unwrap();
        let wanted = work.join("Report 1.pdf");
        for (number, name) in ["Report 1.pdf", "Report 1 (1).pdf"].iter().enumerate() {
            let part = part(&work, number as u64, &wanted);
            fs::write(&part, name).unwrap();
            assert_eq!(keep(&part, &wanted).unwrap(), work.join(name));
            assert_eq!(fs::read_to_string(work.join(name)).unwrap(), *name);
            assert!(!part.exists());
        }
        // Without the file, nothing empty is left behind.
        assert!(keep(&work.join("gone"), &work.join("b.txt")).is_err());
        assert!(!work.join("b.txt").exists());
        fs::remove_dir_all(work).unwrap();
    }

    #[test]
    fn an_unfinished_file_has_only_a_plain_ending() {
        let ending = |name: &str| {
            let part = part(Path::new("f"), 7, Path::new(name));
            part.extension()
                .map(|end| end.to_string_lossy().into_owned())
        };
        assert_eq!(ending("a.EXE").as_deref(), Some("EXE"));
        for name in ["a", "a.", "a.b c", "a.abcdefghijk", "a.ä"] {
            assert_eq!(ending(name), None, "{name}");
        }
    }
}
