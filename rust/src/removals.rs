//! Removals of worktrees that this server began. Each is written down in the data folder before
//! the folder gets another name, so that the next start can go on with one that was cut short.
//! Only what is written here is ever given its name back or deleted, never a folder that just has
//! such a name.

use crate::activity;
use crate::db::Failure;
use crate::home;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// One removal at a time, or the second would take the first for one that was cut short.
static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn alone() -> tokio::sync::MutexGuard<'static, ()> {
    BUSY.lock().await
}

pub struct Removal {
    record: PathBuf,
    /// The worktree, and its name while it is removed.
    folder: PathBuf,
    aside: PathBuf,
    /// Its records in the repository, and what its file `.git` says about them.
    records: PathBuf,
    link: String,
    forgotten: bool,
}

/// What earlier removals left.
pub struct Left {
    /// Worktrees that could not get their name back.
    pub stuck: Vec<PathBuf>,
    /// Git forgot these, so their files have to go.
    pub files: Vec<Removal>,
}

impl Removal {
    /// Writes down that a worktree goes away. The caller checked that it is one of the project.
    pub fn begin(data_dir: &Path, folder: &Path, records: &Path) -> Result<Self, Failure> {
        let link = std::fs::read_to_string(folder.join(".git"))?;
        let id = crate::time::uuid();
        let mut aside = folder.as_os_str().to_owned();
        aside.push(format!(".removing-{}", &id[..8]));
        let place = data_dir.join(home::REMOVALS);
        std::fs::create_dir_all(&place)?;
        let removal = Removal {
            record: place.join(format!("{id}.json")),
            folder: folder.to_owned(),
            aside: aside.into(),
            records: records.to_owned(),
            link,
            forgotten: false,
        };
        removal.write()?;
        Ok(removal)
    }

    fn write(&self) -> Result<(), Failure> {
        let path = |path: &Path| path.to_str().map(str::to_owned).ok_or("a name is no text");
        let record = json!({
            "folder": path(&self.folder)?, "aside": path(&self.aside)?, "records": path(&self.records)?,
            "link": self.link, "forgotten": self.forgotten,
        });
        Ok(activity::replace(
            &self.record,
            record.to_string().as_bytes(),
        )?)
    }

    fn read(record: PathBuf) -> Option<Self> {
        let text = std::fs::read_to_string(&record).ok()?;
        let known: Value = serde_json::from_str(&text).ok()?;
        let path = |name: &str| {
            let path = Path::new(known[name].as_str()?);
            path.is_absolute().then(|| path.to_owned())
        };
        Some(Removal {
            folder: path("folder")?,
            aside: path("aside")?,
            records: path("records")?,
            link: known["link"].as_str()?.to_owned(),
            forgotten: known["forgotten"] == true,
            record,
        })
    }

    /// Gives the folder its other name. When that does not work, nothing began.
    pub fn put_aside(&self) -> std::io::Result<()> {
        let moved = std::fs::rename(&self.folder, &self.aside);
        if moved.is_err() {
            self.close();
        }
        moved
    }

    pub fn put_back(&self) -> std::io::Result<()> {
        std::fs::rename(&self.aside, &self.folder)?;
        self.close();
        Ok(())
    }

    /// Git has no records of it any more. From here on it can only go away.
    pub fn is_forgotten(&mut self) {
        self.forgotten = true;
        if let Err(error) = self.write() {
            eprintln!("a removal could not be written down: {error}");
        }
    }

    /// Deletes the files. `.git` goes last, because it says whose folder this is.
    pub fn delete(&self) -> std::io::Result<()> {
        for entry in std::fs::read_dir(&self.aside)? {
            let entry = entry?;
            if entry.file_name() == ".git" {
                continue;
            }
            let (path, kind) = (entry.path(), entry.file_type()?);
            if kind.is_dir() {
                std::fs::remove_dir_all(path)?;
            } else if let Err(error) = std::fs::remove_file(&path) {
                // Windows removes a link to a folder like a folder.
                if !kind.is_symlink() || std::fs::remove_dir(path).is_err() {
                    return Err(error);
                }
            }
        }
        std::fs::remove_file(self.aside.join(".git"))?;
        std::fs::remove_dir(&self.aside)?;
        self.close();
        Ok(())
    }

    fn close(&self) {
        if let Err(error) = std::fs::remove_file(&self.record) {
            eprintln!("the record of a removal is still there: {error}");
        }
    }

    /// Whether the folder with the other name is still the one that was checked.
    fn is_ours(&self) -> bool {
        std::fs::read_to_string(self.aside.join(".git")).is_ok_and(|link| link == self.link)
    }
}

/// Looks at the removals that were cut short. A worktree that Git still knows gets its name back.
/// The caller is `alone`.
pub fn take_up(data_dir: &Path) -> Left {
    let (mut stuck, mut files) = (Vec::new(), Vec::new());
    let records = std::fs::read_dir(data_dir.join(home::REMOVALS));
    for entry in records.into_iter().flatten().flatten() {
        let Some(removal) = Removal::read(entry.path()) else {
            continue;
        };
        if !removal.aside.symlink_metadata().is_ok_and(|it| it.is_dir()) {
            // It ended, or it never got its other name. Without the drive nobody knows.
            if removal.aside.parent().is_some_and(Path::is_dir) {
                removal.close();
            }
        } else if !removal.is_ours() {
            // Only the empty folder was left, or it is something else by now, which stays.
            let _ = std::fs::remove_dir(&removal.aside);
            removal.close();
        } else if removal.forgotten {
            files.push(removal);
        } else if removal.records.is_dir() {
            if removal.folder.exists() {
                eprintln!("A worktree that was being removed is still there under another name.");
            } else if let Err(error) = removal.put_back() {
                eprintln!("A worktree could not get its name back: {error}");
                stuck.push(removal.folder);
            }
        } else if removal.records.ancestors().nth(2).is_some_and(Path::is_dir) {
            files.push(removal);
        }
    }
    Left { stuck, files }
}

/// At the start: names come back before anyone can ask for the folders, and files that Git forgot
/// go away in the background.
pub async fn go_on(data_dir: &Path) -> Result<(), Failure> {
    let alone = alone().await;
    let data_dir = data_dir.to_owned();
    let left = tokio::task::spawn_blocking(move || take_up(&data_dir)).await?;
    if !left.files.is_empty() {
        tokio::task::spawn_blocking(move || {
            let _alone = alone;
            for removal in left.files {
                if let Err(error) = removal.delete() {
                    eprintln!("Files of a removed worktree are still there: {error}");
                }
            }
        });
    }
    Ok(())
}
