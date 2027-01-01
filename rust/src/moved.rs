//! Folders that a person moved or renamed. An agent keeps its conversations by the path of their folder, and a project
//! knows its folder by the path too, so without this both would be lost. On a Mac and on Windows a folder that was seen
//! before is found again by its number on the disk. Everywhere a person can say where it is now.

use crate::App;
use crate::core::{moves, projects};
use crate::db::Failure;
use crate::registry::Registry;
use crate::rpc::failed;
use crate::time;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

const FILE: &str = "folders.json";
const LOOK: Duration = Duration::from_secs(10);

/// What stays the same when a folder moves: its number on the disk, and when it was made. The number alone may belong
/// to another folder later.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Mark {
    disk: u64,
    number: u64,
    made: u64,
}

impl Mark {
    #[cfg(unix)]
    fn of(folder: &Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        let about = std::fs::metadata(folder)
            .ok()
            .filter(std::fs::Metadata::is_dir)?;
        let made = about
            .created()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?;
        Some(Mark {
            disk: about.dev(),
            number: about.ino(),
            made: u64::try_from(made.as_millis()).ok()?,
        })
    }

    #[cfg(windows)]
    fn of(folder: &Path) -> Option<Self> {
        let folder = winapi_util::Handle::from_path_any(folder).ok()?;
        let about = winapi_util::file::information(&folder).ok()?;
        let is_folder = about.file_attributes() & 0x10 != 0;
        is_folder.then_some(Mark {
            disk: about.volume_serial_number(),
            number: about.file_index(),
            made: about.creation_time()?,
        })
    }

    /// Where the folder is now that was at `_old`. One in the trash is not moved but deleted.
    #[cfg(target_os = "macos")]
    fn find(self, _old: &Path) -> Option<PathBuf> {
        let door = format!("/.vol/{}/{}", self.disk, self.number);
        if Mark::of(Path::new(&door)) != Some(self) {
            return None;
        }
        let mut ask = std::process::Command::new("/bin/pwd");
        let said = ask
            .arg("-P")
            .env_remove("PWD")
            .current_dir(door)
            .output()
            .ok()?;
        let folder = PathBuf::from(String::from_utf8(said.stdout).ok()?.trim_end_matches('\n'));
        let thrown_away = folder
            .iter()
            .any(|part| part == ".Trash" || part == ".Trashes");
        (!thrown_away && Mark::of(&folder) == Some(self)).then_some(folder)
    }

    #[cfg(windows)]
    fn find(self, old: &Path) -> Option<PathBuf> {
        let disk = old.ancestors().last()?;
        let folder = crate::paths::plain(slop_factory_counters::folder_with(self.number, disk)?);
        let thrown_away = folder
            .iter()
            .any(|part| part.eq_ignore_ascii_case("$Recycle.Bin"));
        (!thrown_away && Mark::of(&folder) == Some(self)).then_some(folder)
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    fn find(self, _old: &Path) -> Option<PathBuf> {
        None
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    marks: BTreeMap<String, Mark>,
    /// Folders that are gone, and where they were found.
    found: BTreeMap<String, String>,
    /// What a person said. It counts also when there is a folder at the old place.
    said: BTreeMap<String, String>,
}

impl Known {
    /// Where this folder is now. What is not at the new place any more is at the nearest folder above it.
    fn place(&self, folder: &str) -> String {
        let mut place = folder.to_owned();
        for _ in 0..8 {
            let said = beneath(&self.said, &place);
            let next = said.or_else(|| {
                let gone = !Path::new(&place).is_dir();
                gone.then(|| beneath(&self.found, &place)).flatten()
            });
            match next.filter(|next| *next != place) {
                Some(next) => place = next,
                None => break,
            }
        }
        place
    }
}

/// The new path of a folder that is one of these or lies in one.
fn beneath(moved: &BTreeMap<String, String>, folder: &str) -> Option<String> {
    let fits = |(old, new): (&String, &String)| {
        let rest = Path::new(folder).strip_prefix(old).ok()?.to_owned();
        // A folder that went into itself, such as `web` to `web/old`, would go on for ever.
        (!Path::new(folder).starts_with(new) || !Path::new(new).starts_with(old))
            .then(|| (old.len(), new.clone(), rest))
    };
    let (_, new, rest) = moved
        .iter()
        .filter_map(fits)
        .max_by_key(|(length, ..)| *length)?;
    let new = PathBuf::from(new);
    let whole = if rest.as_os_str().is_empty() {
        new.clone()
    } else {
        new.join(rest)
    };
    let there = whole
        .ancestors()
        .take_while(|at| at.starts_with(&new))
        .find(|at| at.is_dir());
    Some(there.unwrap_or(&whole).to_string_lossy().into_owned())
}

pub struct Moved {
    file: PathBuf,
    known: Mutex<Known>,
}

impl Moved {
    pub fn open(data_dir: &Path) -> Self {
        let file = data_dir.join(FILE);
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        Moved {
            file,
            known: Mutex::new(serde_json::from_str(&text).unwrap_or_default()),
        }
    }

    fn change(&self, change: impl FnOnce(&mut Known)) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let before = known.clone();
        change(&mut known);
        if *known == before {
            return;
        }
        let next = self.file.with_extension("json.next");
        let text = serde_json::to_string_pretty(&*known).unwrap_or_default();
        if let Err(error) =
            std::fs::write(&next, text).and_then(|()| std::fs::rename(&next, &self.file))
        {
            eprintln!("the places of the folders were not kept: {error}");
        }
    }

    /// Where a folder is now that was at this path before.
    pub fn place(&self, folder: &str) -> String {
        self.known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .place(folder)
    }

    /// Remembers these folders, and looks for those that are gone.
    pub fn look(&self, folders: &BTreeSet<String>) {
        let known = self
            .known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let (mut marks, mut found) = (Vec::new(), Vec::new());
        for folder in folders {
            match (Mark::of(Path::new(folder)), known.marks.get(folder)) {
                (Some(mark), _) => marks.push((folder.clone(), mark)),
                (None, Some(mark)) if !Path::new(&known.place(folder)).is_dir() => {
                    found.extend(
                        mark.find(Path::new(folder))
                            .map(|now| (folder.clone(), now.to_string_lossy().into_owned())),
                    );
                }
                _ => {}
            }
        }
        self.change(|known| {
            for (folder, mark) in marks {
                // It is back, or there is a new one.
                known.found.remove(&folder);
                known.marks.insert(folder, mark);
            }
            known.found.extend(found);
        });
    }

    fn say(&self, from: &str, to: Option<&str>) {
        self.change(|known| {
            known.said.remove(from);
            if let Some(to) = to.filter(|to| *to != from) {
                // Moving it back takes the earlier word back.
                known.said.remove(to);
                known.said.insert(from.to_owned(), to.to_owned());
            }
        });
    }
}

pub fn register(registry: &mut Registry, data_dir: &Path) {
    registry.share(Arc::new(Moved::open(data_dir)));
    registry.lasting("folders.move", "filesystem:write", |call| async move {
        let refuse = |message: String| {
            Ok(Err(failed(json!({ "_tag": "ProjectMutationError", "commandId": "folders.move", "message": message }))))
        };
        let whole = |name: &str| {
            let asked = crate::paths::from_client(&call.text(name));
            let path = crate::paths::tidy(&std::path::absolute(&asked).unwrap_or(asked));
            crate::paths::plain(path).to_string_lossy().into_owned()
        };
        if call.text("from").is_empty() {
            return refuse("Name the old folder.".into());
        }
        let (from, to) = (whole("from"), (!call.text("to").is_empty()).then(|| whole("to")));
        if let Some(to) = to.as_ref().filter(|to| !Path::new(to).is_dir()) {
            return refuse(format!("The folder {to} does not exist."));
        }
        // The project goes first: when another one has the new folder, nothing changes.
        if let Some(to) = &to
            && let Some(project) = project_at(&call.app, &from).await?
            && let Err((_, message)) = go_to(&call.app, &project, to).await?
        {
            return refuse(message);
        }
        call.app.shared::<Moved>().say(&from, to.as_deref());
        threads_follow(&call.app).await?;
        Ok(Ok(json!({ "from": from, "to": to }).to_string()))
    });
}

async fn all_projects(app: &App) -> Result<Vec<(String, String)>, Failure> {
    let scratch = app.identity.scratch.to_string();
    app.db
        .read(move |tx| {
            let mut statement = tx.prepare_cached(
                "SELECT project_id, workspace_root FROM projection_projects WHERE deleted_at IS NULL AND workspace_root <> ?1",
            )?;
            let rows = statement.query_map([scratch], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await
}

async fn project_at(app: &App, folder: &str) -> Result<Option<String>, Failure> {
    let all = all_projects(app).await?;
    Ok(all
        .into_iter()
        .find(|(_, root)| root == folder)
        .map(|(id, _)| id))
}

type Went = Result<serde_json::Value, (&'static str, String)>;

async fn go_to(app: &App, project: &str, folder: &str) -> Result<Went, Failure> {
    let input = json!({
        "type": "project.update", "commandId": time::uuid(), "projectId": project, "workspaceRoot": folder,
    });
    projects::change(app, input).await
}

/// Threads with a folder of their own go along with it. One that works now goes the next time.
async fn threads_follow(app: &App) -> Result<(), Failure> {
    let threads: Vec<(String, String, String)> = app
        .db
        .read(|tx| {
            let mut statement = tx.prepare_cached(
                "SELECT thread_id, project_id, json_extract(payload_json, '$.worktreePath')
                 FROM orchestration_v2_projection_threads
                 WHERE deleted_at IS NULL AND json_extract(payload_json, '$.worktreePath') IS NOT NULL
                   AND json_extract(payload_json, '$.archivedAt') IS NULL",
            )?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await?;
    let moved = app.shared::<Moved>();
    for (thread, project, folder) in threads {
        let place = if Path::new(&folder).is_dir() {
            continue;
        } else {
            moved.place(&folder)
        };
        if place != folder && Path::new(&place).is_dir() {
            moves::follow(app, &thread, &project, &folder, &place).await?;
        }
    }
    Ok(())
}

async fn sweep(app: &App, refused: &mut BTreeSet<String>) -> Result<(), Failure> {
    let projects = all_projects(app).await?;
    let mut folders: BTreeSet<String> = projects.iter().map(|(_, root)| root.clone()).collect();
    folders.extend(crate::outside::folders(app));
    let moved = app.shared::<Moved>();
    let looks = moved.clone();
    tokio::task::spawn_blocking(move || looks.look(&folders)).await?;
    for (project, root) in projects {
        let place = if Path::new(&root).is_dir() {
            continue;
        } else {
            moved.place(&root)
        };
        if place != root
            && Path::new(&place).is_dir()
            && !refused.contains(&root)
            && let Err((_, message)) = go_to(app, &project, &place).await?
        {
            eprintln!("a project did not go along with its folder: {message}");
            refused.insert(root);
        }
    }
    threads_follow(app).await
}

pub async fn follow(app: App) {
    let mut refused = BTreeSet::new();
    loop {
        if let Err(error) = sweep(&app, &mut refused).await {
            eprintln!("the folders could not be looked at: {error}");
        }
        tokio::time::sleep(LOOK).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    fn room() -> PathBuf {
        let room = std::env::temp_dir().join(time::uuid());
        std::fs::create_dir_all(&room).unwrap();
        crate::paths::plain(std::fs::canonicalize(room).unwrap())
    }

    #[test]
    fn a_person_says_where_a_folder_went() {
        let room = room();
        let (old, new) = (room.join("old"), room.join("new"));
        std::fs::create_dir_all(new.join("api")).unwrap();
        std::fs::create_dir_all(&old).unwrap();
        let moved = Moved::open(&room);
        assert_eq!(moved.place(&text(&old)), text(&old));
        moved.say(&text(&old), Some(&text(&new)));
        let place = |path: &str| moved.place(&text(&old.join(path)));
        // Also when something is left at the old place, and for what is not there any more.
        assert_eq!(moved.place(&text(&old)), text(&new));
        assert_eq!(
            (place("api"), place("api/gone"), place("web")),
            (text(&new.join("api")), text(&new.join("api")), text(&new))
        );
        assert_eq!(
            moved.place(&text(&room.join("older"))),
            text(&room.join("older"))
        );
        // It is kept, and taking it back or moving it back ends it.
        assert_eq!(Moved::open(&room).place(&text(&old)), text(&new));
        moved.say(&text(&new), Some(&text(&old)));
        assert_eq!(moved.place(&text(&new)), text(&old));
        moved.say(&text(&new), None);
        assert_eq!(moved.place(&text(&new)), text(&new));
        // Into itself.
        moved.say(&text(&room), Some(&text(&new)));
        assert_eq!(moved.place(&text(&new)), text(&new));
        std::fs::remove_dir_all(room).unwrap();
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_folder_that_was_seen_is_found_again() {
        let room = room();
        let (old, new) = (room.join("old"), room.join("deep").join("new name"));
        std::fs::create_dir_all(old.join("api")).unwrap();
        std::fs::create_dir_all(room.join("deep")).unwrap();
        let moved = Moved::open(&room);
        let all = BTreeSet::from([text(&old)]);
        moved.look(&all);
        std::fs::rename(&old, &new).unwrap();
        assert_eq!(moved.place(&text(&old)), text(&old), "nobody looked yet");
        moved.look(&all);
        assert_eq!(moved.place(&text(&old)), text(&new));
        assert_eq!(moved.place(&text(&old.join("api"))), text(&new.join("api")));
        // One in the trash is not moved.
        let trash = room.join(if cfg!(windows) {
            "$Recycle.Bin"
        } else {
            ".Trash"
        });
        std::fs::create_dir_all(&trash).unwrap();
        std::fs::rename(&new, trash.join("new")).unwrap();
        moved.look(&all);
        assert!(!Path::new(&moved.place(&text(&old))).starts_with(&trash));
        // A new folder at the old place is itself.
        std::fs::create_dir_all(&old).unwrap();
        moved.look(&all);
        assert_eq!(moved.place(&text(&old)), text(&old));
        std::fs::remove_dir_all(room).unwrap();
    }
}
