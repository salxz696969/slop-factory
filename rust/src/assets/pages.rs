//! Pages of a project that are shown in the app: which files they may load, and whether any of
//! those changed, so that the app reloads the page only then.

use super::Opened;
use crate::paths::{below, ending, real};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

const LOADED: [&str; 30] = [
    ".htm", ".html", ".pdf", ".avif", ".gif", ".ico", ".jpeg", ".jpg", ".png", ".svg", ".webp",
    ".m4v", ".mp4", ".ogv", ".webm", ".aac", ".flac", ".m4a", ".mp3", ".oga", ".ogg", ".opus",
    ".wav", ".css", ".js", ".mjs", ".otf", ".ttf", ".woff", ".woff2",
];
const MAX_PAGES: usize = 64;
const MAX_FILES: usize = 512;

/// A page's own files. Nothing hidden, and only types that pages use.
pub fn may_load(path: &str) -> bool {
    let known = LOADED.contains(&ending(path).as_str());
    let hidden = path.split(['/', '\\']).any(|part| part.starts_with('.'));
    known && !hidden && !path.contains('\0')
}

struct Page {
    key: (String, String),
    version: u64,
    /// What each file looked like at the last look. Nothing while it is missing.
    files: BTreeMap<String, Option<String>>,
}

pub struct Pages {
    /// Versions of an earlier run must not look like those of this one.
    run: String,
    pages: Mutex<(u64, Vec<Page>)>,
}

impl Default for Pages {
    fn default() -> Self {
        Pages {
            run: crate::time::uuid(),
            pages: Mutex::default(),
        }
    }
}

/// Only names below the project are looked at: any other could lead to another computer.
fn look(root: &str, file: &str) -> Option<String> {
    let path = real(&below(Path::new(root), file)?)?;
    Opened::new(&path, None).map(|opened| opened.revision())
}

impl Pages {
    /// Stays the same until the page or a file it asked for changes.
    pub fn revision(&self, root: &str, entry: &str) -> Option<String> {
        let mut pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        let (newest, pages) = &mut *pages;
        let key = (root.to_owned(), entry.to_owned());
        let mut page = match pages.iter().position(|page| page.key == key) {
            Some(at) => pages.remove(at),
            None => {
                *newest += 1;
                let files = BTreeMap::from([(entry.to_owned(), look(root, entry))]);
                Page {
                    key,
                    version: *newest,
                    files,
                }
            }
        };
        let mut changed = false;
        for (file, last) in &mut page.files {
            let now = look(root, file);
            changed |= *last != now;
            *last = now;
        }
        if changed {
            *newest += 1;
            page.version = *newest;
        }
        let answer =
            (page.files.len() <= MAX_FILES).then(|| format!("{}:{}", self.run, page.version));
        pages.push(page);
        if pages.len() > MAX_PAGES {
            pages.remove(0);
        }
        answer
    }

    /// Remembers that a page asked for a file, whether it is there or not.
    pub fn asked(&self, root: &str, entry: &str, file: &str) {
        if below(Path::new(root), file).is_none() {
            return;
        }
        let mut pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        let page = pages
            .1
            .iter_mut()
            .find(|page| page.key.0 == root && page.key.1 == entry);
        if let Some(page) = page
            && page.files.len() <= MAX_FILES
            && !page.files.contains_key(file)
        {
            page.files.insert(file.to_owned(), look(root, file));
        }
    }
}
