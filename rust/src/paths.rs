//! Paths that a client names: how they are read, and what may never be shown through them.

use std::path::{Component, Path, PathBuf};

/// A path on another computer. Windows signs in to that computer as soon as it looks there, so
/// such a path is refused before anything touches it.
pub fn is_network(path: &str) -> bool {
    let start = path.as_bytes();
    start.len() > 1 && start[..2].iter().all(|byte| matches!(byte, b'/' | b'\\'))
}

/// `~` and, on Windows, `/c/folder` as Git Bash writes it.
pub fn from_client(path: &str) -> PathBuf {
    if let Some(home) = std::env::home_dir() {
        if path == "~" {
            return home;
        }
        if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
            // Not `join`: what follows could be a whole path, also on another computer, and would
            // take the place of the home folder.
            let mut whole = home.into_os_string();
            whole.push(std::path::MAIN_SEPARATOR_STR);
            whole.push(rest);
            return whole.into();
        }
    }
    if cfg!(windows) {
        return bash_drive(path).into();
    }
    path.into()
}

fn bash_drive(path: &str) -> String {
    match path.as_bytes() {
        [b'/', drive, rest @ ..]
            if drive.is_ascii_alphabetic() && matches!(rest.first(), None | Some(b'/')) =>
        {
            let rest = path[2..].trim_start_matches('/');
            format!("{}:/{rest}", char::from(drive.to_ascii_uppercase()))
        }
        _ => path.to_owned(),
    }
}

/// Without `.` and `..`, and without looking at the disk.
pub fn tidy(path: &Path) -> PathBuf {
    let mut tidy = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                // A folder's root has no parent, so `..` there stays where it is.
                if matches!(tidy.components().next_back(), Some(Component::Normal(_))) {
                    tidy.pop();
                } else if tidy.components().next().is_none() {
                    tidy.push("..");
                }
            }
            other => tidy.push(other),
        }
    }
    tidy
}

/// The path as people and other programs write it: Windows marks a real path with `\\?\`, which
/// Git and most programs do not take.
pub fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(without_mark) {
        Some(plain) => plain.into(),
        None => path,
    }
}

fn without_mark(path: &str) -> Option<String> {
    let rest = path.strip_prefix(r"\\?\")?;
    if let Some(share) = rest.strip_prefix(r"UNC\") {
        return Some(format!(r"\\{share}"));
    }
    (rest.as_bytes().get(1) == Some(&b':')).then(|| rest.to_owned())
}

/// The file or folder itself, after links, in the case the disk has.
pub fn real(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok().map(plain)
}

/// The real place of a folder. When it is gone, the real place of what is left of its path.
pub fn place(folder: &Path) -> Option<PathBuf> {
    let folder = tidy(folder);
    // To look there would sign in on another computer, and nobody knows who else uses it.
    if is_network(&folder.to_string_lossy()) {
        return None;
    }
    let mut rest = Vec::new();
    let mut known = folder.as_path();
    loop {
        if let Some(real) = real(known) {
            return Some(rest.iter().rev().fold(real, |path, name| path.join(name)));
        }
        rest.push(known.file_name()?.to_owned());
        known = known.parent()?;
    }
}

/// A path below a folder, by its name alone. Links are checked by `inside`.
pub fn below(root: &Path, relative: &str) -> Option<PathBuf> {
    let relative = Path::new(relative);
    if relative.has_root() || relative.is_absolute() || relative.components().next().is_none() {
        return None;
    }
    // `C:name` on Windows is relative to another folder.
    if relative
        .components()
        .any(|part| matches!(part, Component::Prefix(_)))
    {
        return None;
    }
    let relative = tidy(relative);
    let outside = relative
        .components()
        .next()
        .is_none_or(|part| part == Component::ParentDir);
    (!outside).then(|| root.join(relative))
}

/// The real path of something in a folder, also after links are followed.
pub fn inside(root: &Path, relative: &str) -> Option<PathBuf> {
    let named = below(root, relative)?;
    let (root, found) = (real(root)?, real(&named)?);
    (found != root && found.starts_with(&root)).then_some(found)
}

/// The server's own files, which no client gets: the keys and the database. Needs a real path.
pub fn is_internal(data_dir: &Path, path: &Path) -> bool {
    let data = real(data_dir).unwrap_or_else(|| data_dir.to_owned());
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let secrets = data.join("secrets");
    path.starts_with(&secrets)
        // The folder can be a link to elsewhere.
        || real(&secrets).is_some_and(|secrets| path.starts_with(secrets))
        || (path.parent() == Some(data.as_path()) && name.to_lowercase().contains(".sqlite"))
        || path.starts_with("/dev/fd")
        || path.starts_with("/proc")
}

/// The ending of a file name in small letters, with its dot.
pub fn ending(name: &str) -> String {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match file.rfind('.') {
        Some(dot) => file[dot..].to_lowercase(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_paths_of_windows() {
        assert_eq!(without_mark(r"\\?\D:\a\b").as_deref(), Some(r"D:\a\b"));
        assert_eq!(without_mark(r"\\?\UNC\pc\a").as_deref(), Some(r"\\pc\a"));
        assert_eq!(without_mark(r"\\?\Volume{1}\a"), None);
        assert_eq!(without_mark(r"D:\a"), None);
        assert_eq!(bash_drive("/d/Coding/a b"), "D:/Coding/a b");
        assert_eq!(bash_drive("/d"), "D:/");
        assert_eq!(bash_drive("/dev/x"), "/dev/x");
        assert!(is_network(r"\\pc\share") && is_network("//pc/share") && !is_network("/pc"));
    }

    #[test]
    fn a_name_after_the_home_sign_stays_in_the_home_folder() {
        let home = std::env::home_dir().unwrap();
        for named in ["~/a", "~//a", r"~\/a", r"~/\\server\share\a", "~/C:/a"] {
            let path = from_client(named);
            assert!(path.starts_with(&home), "{named}");
            assert!(!is_network(&path.to_string_lossy()), "{named}");
        }
        assert_eq!(from_client("~"), home);
    }

    #[test]
    fn a_name_cannot_leave_its_folder() {
        let root = Path::new("/project");
        assert_eq!(below(root, "a/./b/../c"), Some("/project/a/c".into()));
        for outside in ["..", "../a", "a/../../b", "/etc/passwd", "", ".", "a/.."] {
            assert_eq!(below(root, outside), None, "{outside}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_name_cannot_leave_its_folder_on_windows() {
        let root = Path::new(r"C:\project");
        for outside in [
            r"C:\x",
            "C:x",
            r"\x",
            r"..\x",
            r"a\..\..\x",
            r"\\pc\x",
            r"\\?\C:\x",
        ] {
            assert_eq!(below(root, outside), None, "{outside}");
        }
        assert_eq!(below(root, "a/b"), Some(r"C:\project\a\b".into()));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_cannot_lead_out() {
        let base = std::env::temp_dir().join(crate::time::uuid());
        std::fs::create_dir_all(base.join("project/data/secrets")).unwrap();
        std::fs::write(base.join("out"), "o").unwrap();
        std::fs::write(base.join("project/in"), "i").unwrap();
        std::fs::write(base.join("project/data/secrets/key"), "k").unwrap();
        std::fs::write(base.join("project/data/statev2.sqlite-wal"), "k").unwrap();
        let link = |to: &str, name: &str| {
            std::os::unix::fs::symlink(base.join(to), base.join("project").join(name)).unwrap();
        };
        link("out", "leads-out");
        link("project/in", "stays");
        link("", "up");
        link("project/data/secrets/key", "key");
        let project = base.join("project");
        assert_eq!(inside(&project, "stays"), real(&project.join("in")));
        assert_eq!(inside(&project, "leads-out"), None);
        assert_eq!(inside(&project, "up/out"), None);
        let data = project.join("data");
        for kept in ["key", "data/secrets/key", "data/statev2.sqlite-wal"] {
            assert!(
                is_internal(&data, &inside(&project, kept).unwrap()),
                "{kept}"
            );
        }
        assert!(!is_internal(&data, &inside(&project, "in").unwrap()));
        // The keys stay closed when their folder is a link to elsewhere.
        std::fs::rename(data.join("secrets"), base.join("kept")).unwrap();
        link("kept", "data/secrets");
        let key = real(&base.join("kept/key")).unwrap();
        assert!(is_internal(&data, &key));
        assert!(!is_internal(&data, &real(&base.join("out")).unwrap()));
        std::fs::remove_dir_all(&base).unwrap();
    }
}
