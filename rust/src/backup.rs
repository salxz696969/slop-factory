//! All chats, settings and the look of the window in one file, and back again. The keys and passwords of this computer
//! are not in it. What a backup brings is put in place at the next start, before anything reads the old data, which
//! stays beside it.

use crate::db::Failure;
use crate::home;
use crate::registry::Registry;
use crate::rpc::failed;
use crate::time;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

/// The folders in the file, and beside the data while they wait for the next start.
const DATA: &str = "data";
const WINDOW: &str = "window";
const WAITING: &str = "restore-at-start";
/// Of the window only this is kept. The rest belongs to the program that runs.
const LOOK: &str = "window.json";

pub fn register(registry: &mut Registry) {
    let refuse = |error: Failure| {
        let message = error.to_string();
        Ok(Err(failed(
            json!({ "_tag": "BackupError", "message": message }),
        )))
    };
    registry.lasting("backup.save", "filesystem:write", move |call| async move {
        let data = call.app.identity.data_dir.to_path_buf();
        let to = crate::paths::from_client(&call.text("to"));
        let window = window_of(&data, &call.text("window"));
        let file = to.clone();
        match tokio::task::spawn_blocking(move || save(&data, &window, &file)).await? {
            Ok(bytes) => Ok(Ok(json!({ "file": to, "bytes": bytes }).to_string())),
            Err(error) => refuse(error),
        }
    });
    registry.lasting(
        "backup.restore",
        "filesystem:write",
        move |call| async move {
            let data = call.app.identity.data_dir.to_path_buf();
            let from = crate::paths::from_client(&call.text("from"));
            match tokio::task::spawn_blocking(move || unpack(&from, &data)).await? {
                Ok(()) => Ok(Ok(json!({ "atNextStart": true }).to_string())),
                Err(error) => refuse(error),
            }
        },
    );
}

fn window_of(data: &Path, asked: &str) -> PathBuf {
    if asked.is_empty() {
        return data.with_file_name(WINDOW);
    }
    crate::paths::from_client(asked)
}

/// A folder of our own beside the data, which goes away again however this ends.
struct Aside(PathBuf);

impl Aside {
    fn new(data: &Path) -> Result<Self, Failure> {
        let aside = Aside(data.with_file_name(format!("backup-{}", time::uuid())));
        home::make_private(&aside.0)?;
        Ok(aside)
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Writes the file, and gives how large it is. An unfinished one never has the name that was asked for.
fn save(data: &Path, window: &Path, to: &Path) -> Result<u64, Failure> {
    if !to.is_absolute() {
        return Err("Name the whole path of the file.".into());
    }
    if to.exists() {
        return Err(format!("{} is there already.", to.display()).into());
    }
    let aside = Aside::new(data)?;
    let copy = aside.0.join(DATA);
    home::copy_for_backup(data, &copy)?;
    let mut name = to.file_name().unwrap_or_default().to_owned();
    name.push(".part");
    let part = to.with_file_name(name);
    let written = pack(&copy, &window.join(LOOK), &part).and_then(|()| Ok(fs::rename(&part, to)?));
    if let Err(error) = written {
        let _ = fs::remove_file(&part);
        return Err(format!("The backup could not be written: {error}").into());
    }
    Ok(fs::metadata(to)?.len())
}

fn pack(copy: &Path, look: &Path, part: &Path) -> Result<(), Failure> {
    let _ = fs::remove_file(part);
    // Only this user may read it: all chats are in it.
    home::write_new(part, b"")?;
    let file = fs::OpenOptions::new().write(true).open(part)?;
    let mut all = tar::Builder::new(GzEncoder::new(file, Compression::fast()));
    all.follow_symlinks(false);
    all.append_dir_all(DATA, copy)?;
    if look.is_file() {
        all.append_path_with_name(look, format!("{WINDOW}/{LOOK}"))?;
    }
    all.into_inner()?.finish()?.sync_all()?;
    Ok(())
}

/// Reads a backup and lays it beside the data for the next start.
fn unpack(from: &Path, data: &Path) -> Result<(), Failure> {
    let file =
        fs::File::open(from).map_err(|error| format!("The file could not be opened: {error}"))?;
    let aside = Aside::new(data)?;
    let mut all = tar::Archive::new(GzDecoder::new(file));
    all.set_preserve_permissions(false);
    let foreign = "This is not a backup of Slop Factory.";
    for entry in all.entries()? {
        let mut entry = entry.map_err(|_| foreign)?;
        // A link could lead a later file out of the folder, and a backup has none.
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            continue;
        }
        entry
            .unpack_in(&aside.0)
            .map_err(|error| format!("The backup could not be read: {error}"))?;
    }
    let copy = aside.0.join(DATA);
    home::check_copy(&copy)?;
    for name in home::NOT_KEPT {
        let _ = fs::remove_dir_all(copy.join(name));
    }
    let waiting = data.with_file_name(WAITING);
    if waiting.exists() {
        fs::remove_dir_all(&waiting)?;
    }
    fs::rename(&aside.0, &waiting)?;
    Ok(())
}

/// At the start, before anything reads the data: what waits takes its place. Gives where the data from before is now.
pub fn put_in_place(data: &Path, window: &Path) -> Result<Option<PathBuf>, Failure> {
    let waiting = data.with_file_name(WAITING);
    if !waiting.join(DATA).is_dir() {
        return Ok(None);
    }
    let before = data.with_file_name(format!("before-restore-{}", time::now_ms()));
    home::make_private(&before)?;
    if data.exists() {
        // Another program that still uses them keeps them.
        drop(home::lock(data)?);
        fs::rename(data, before.join(DATA))?;
    }
    if let Err(error) = fs::rename(waiting.join(DATA), data) {
        let _ = fs::rename(before.join(DATA), data);
        return Err(error.into());
    }
    let (own, kept) = (before.join(DATA).join("secrets"), data.join("secrets"));
    if own.is_dir() {
        home::copy(&own, &kept)?;
    }
    home::make_private(data)?;
    let (look, new) = (window.join(LOOK), waiting.join(WINDOW).join(LOOK));
    if new.is_file() {
        fs::create_dir_all(window)?;
        if look.exists() {
            fs::rename(&look, before.join(LOOK))?;
        }
        fs::rename(new, look)?;
    }
    let _ = fs::remove_dir_all(waiting);
    Ok(Some(before))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_comes_back_but_the_keys_stay_with_the_computer() {
        let base = std::env::temp_dir().join(time::uuid());
        let (data, window) = (base.join("one/userdata"), base.join("one/window"));
        for folder in [&data, &window] {
            fs::create_dir_all(folder).unwrap();
        }
        home::prepare(&data).unwrap();
        fs::write(data.join("settings.json"), "{\"a\":1}").unwrap();
        fs::write(window.join(LOOK), "{\"theme\":\"glass\"}").unwrap();
        fs::create_dir_all(data.join("attachments")).unwrap();
        fs::write(data.join("attachments/a.png"), "png").unwrap();
        let file = base.join("all.slopbackup");
        assert!(save(&data, &window, &file).unwrap() > 0);
        assert!(save(&data, &window, &file).is_err(), "an old file stays");

        // Another computer, with keys of its own.
        let (other, look) = (base.join("two/userdata"), base.join("two/window"));
        fs::create_dir_all(&other).unwrap();
        home::prepare(&other).unwrap();
        let key = |data: &Path| fs::read(data.join("secrets/server-signing-key.bin")).unwrap();
        let own = key(&other);
        fs::write(other.join("settings.json"), "{\"b\":2}").unwrap();
        assert!(put_in_place(&other, &look).unwrap().is_none());
        unpack(&file, &other).unwrap();
        // Nothing changes before the next start.
        assert_eq!(
            fs::read_to_string(other.join("settings.json")).unwrap(),
            "{\"b\":2}"
        );
        let before = put_in_place(&other, &look).unwrap().unwrap();
        assert_eq!(
            fs::read_to_string(other.join("settings.json")).unwrap(),
            "{\"a\":1}"
        );
        assert_eq!(
            fs::read_to_string(other.join("attachments/a.png")).unwrap(),
            "png"
        );
        assert_eq!(
            fs::read_to_string(look.join(LOOK)).unwrap(),
            "{\"theme\":\"glass\"}"
        );
        assert!(key(&other) == own && key(&data) != own);
        assert_eq!(
            fs::read_to_string(before.join("data/settings.json")).unwrap(),
            "{\"b\":2}"
        );
        assert!(put_in_place(&other, &look).unwrap().is_none());

        fs::write(base.join("no.slopbackup"), "nothing").unwrap();
        assert!(unpack(&base.join("no.slopbackup"), &other).is_err());
        let left: Vec<_> = fs::read_dir(base.join("two")).unwrap().flatten().collect();
        assert_eq!(left.len(), 3, "{left:?}");
        fs::remove_dir_all(base).unwrap();
    }
}
