//! Compares folders as `packages/shared/src/path.ts` does: Windows paths without regard to case
//! or the kind of slash, all others exactly.

use std::path::Path;

fn is_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes.get(2), None | Some(b'/' | b'\\'))
}

fn is_unc(path: &str) -> bool {
    path.starts_with(r"\\")
}

/// A folder's name for comparing: without space around it or slashes at its end.
pub fn comparable(path: &str) -> String {
    let path = path.trim();
    let windows = is_drive(path) || is_unc(path);
    let slashes: &[char] = if windows { &['/', '\\'] } else { &['/'] };
    let mut short = path.trim_end_matches(slashes);
    // The root of a drive or of the file system keeps its slash.
    if short.is_empty() || (is_drive(path) && short.len() == 2 && path.len() > 2) {
        short = &path[..(short.len() + 1).min(path.len())];
    }
    if windows {
        short.replace('/', r"\").to_lowercase()
    } else {
        short.to_owned()
    }
}

pub fn same_or_inside(root: &str, target: &str) -> bool {
    let (root, target) = (comparable(root), comparable(target));
    let separator = if is_drive(&root) || is_unc(&root) {
        '\\'
    } else {
        '/'
    };
    target == root
        || target
            .strip_prefix(&root)
            .is_some_and(|rest| root.ends_with(separator) || rest.starts_with(separator))
}

/// The path without symbolic links, or the path itself when it cannot be read. A network path
/// stays as it is, because touching it from Windows signs in to its host.
pub fn real(path: &str) -> String {
    let network = path.len() >= 2
        && path
            .bytes()
            .take(2)
            .all(|byte| matches!(byte, b'/' | b'\\'));
    if network {
        return path.to_owned();
    }
    let Ok(real) = Path::new(path).canonicalize() else {
        return path.to_owned();
    };
    let real = real.to_string_lossy();
    real.strip_prefix(r"\\?\").unwrap_or(&real).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_windows_and_other_paths() {
        assert!(same_or_inside(r"C:\Code\App", "c:/code/app/src/"));
        assert!(same_or_inside(r"C:\", r"c:\code"));
        assert!(!same_or_inside(r"C:\Code\App", r"C:\Code\Apple"));
        assert!(same_or_inside("/code/app/", "/code/app"));
        assert!(same_or_inside("/", "/code"));
        assert!(!same_or_inside("/code/app", "/Code/app"));
        assert!(!same_or_inside("/code/app", "/code/apple"));
    }
}
