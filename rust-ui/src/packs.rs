//! Pictures, keyboard sounds, file icons, and pets. A color does not include them.
//! Each one is downloaded into `.slop-factory-rust-full/packs` and uninstall deletes that folder.
//! The window, its colors, and its switches stay in the program.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

/// Where the files of a pack are fetched from. They already live in the repository.
const RAW: &str = "https://raw.githubusercontent.com/salxz696969/slop-factory/main/rust-ui/assets/";
/// One file, so a wrong answer cannot fill the disk.
const MOST: u64 = 8 * 1024 * 1024;

const WALLPAPERS: &[&str] = &[
    "rain.webp",
    "train.webp",
    "orbit.webp",
    "angkor.webp",
    "aurora.webp",
    "fire.webp",
    "snow.webp",
    "sea.webp",
    "camp.webp",
    "petals.webp",
    "rice.webp",
    "galaxy.webp",
    "city.webp",
    "koi.webp",
    "lantern.webp",
    "balloon.webp",
    "dune.webp",
    "sky00.webp",
    "sky01.webp",
    "sky02.webp",
    "sky03.webp",
    "sky04.webp",
    "sky05.webp",
    "sky06.webp",
    "sky07.webp",
    "sky08.webp",
    "sky09.webp",
    "sky10.webp",
    "sky11.webp",
    "sky12.webp",
    "sky13.webp",
    "sky14.webp",
    "sky15.webp",
    "sky16.webp",
    "sky17.webp",
    "sky18.webp",
    "sky19.webp",
    "sky20.webp",
    "sky21.webp",
    "sky22.webp",
    "sky23.webp",
];

const SOUNDS: &[&str] = &[
    "alpaca.mp3",
    "blackink.mp3",
    "bluealps.mp3",
    "boxnavy.mp3",
    "boxwhite.mp3",
    "buckling.mp3",
    "cream.mp3",
    "gatred.mp3",
    "holypanda.mp3",
    "mxblack.mp3",
    "mxblue.mp3",
    "mxbrown.mp3",
    "mxred.mp3",
    "oreo.mp3",
    "purple.mp3",
    "redink.mp3",
    "topre.mp3",
    "turquoise.mp3",
];

/// One downloadable set of files.
pub struct Pack {
    pub id: &'static str,
    pub name: &'static str,
    /// What it is, in one sentence, for the card on the Appearance page.
    pub about: &'static str,
    files: &'static [&'static str],
}

/// Wallpapers, keyboard sounds, file icons, then pets. The chimes and the window are not here.
pub const PACKS: &[Pack] = &[
    Pack {
        id: "wallpapers",
        name: "Wallpapers",
        about: "Pictures behind the chat. A color does not include one.",
        files: WALLPAPERS,
    },
    Pack {
        id: "sounds",
        name: "Keyboard sounds",
        about: "The sound of a key as it is typed. The two chimes stay with the app.",
        files: SOUNDS,
    },
    Pack {
        id: "icons",
        name: "File icons",
        about: "Colored icons for files and folders. Without them, a file is a plain sheet.",
        files: &["file-icons.txt"],
    },
    Pack {
        id: "pets",
        name: "Pets",
        about: "The animals that walk on the message box, and their hats.",
        files: &["pets.txt"],
    },
];

/// How far a download has come. `size` is the number of files.
#[derive(Clone)]
pub struct Status {
    pub got: u64,
    pub size: u64,
    pub error: Option<String>,
}

static GENERATION: AtomicU64 = AtomicU64::new(0);
static JOBS: LazyLock<Mutex<HashMap<String, Status>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

#[cfg(test)]
thread_local! {
    static FORCED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

fn jobs() -> std::sync::MutexGuard<'static, HashMap<String, Status>> {
    JOBS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Changes when a pack is installed or removed, so pictures already drawn are made again.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

fn bump() {
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

fn root() -> PathBuf {
    #[cfg(test)]
    if let Some(folder) = ROOT.with(|root| root.borrow().clone()) {
        return folder;
    }
    std::env::home_dir()
        .map(|home| home.join(".slop-factory-rust-full").join("packs"))
        .unwrap_or_else(|| PathBuf::from("packs"))
}

#[cfg(test)]
fn source(id: &str, name: &str) -> PathBuf {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
    match id {
        "wallpapers" => assets.join("scenes").join(name),
        "sounds" => assets.join("keys").join(name),
        _ => assets.join(name),
    }
}

pub fn pack(id: &str) -> Option<&'static Pack> {
    PACKS.iter().find(|pack| pack.id == id)
}

/// Whether the files are on disk and the download finished.
pub fn installed(id: &str) -> bool {
    root().join(id).join("ready").is_file()
}

/// The download that is running, or the last one that failed.
pub fn status(id: &str) -> Option<Status> {
    jobs().get(id).cloned()
}

/// Whether any pack is still coming in.
pub fn working() -> bool {
    jobs().values().any(|status| status.error.is_none())
}

/// The bytes of one file in an installed pack. Tests also read the copy that sits beside the source.
pub fn open(id: &str, name: &str) -> Option<Vec<u8>> {
    if installed(id)
        && let Ok(bytes) = std::fs::read(root().join(id).join(name))
    {
        return Some(bytes);
    }
    #[cfg(test)]
    if !FORCED.with(|forced| forced.get())
        && let Ok(bytes) = std::fs::read(source(id, name))
    {
        return Some(bytes);
    }
    None
}

/// The same file as text. Missing is empty.
pub fn text(id: &str, name: &str) -> String {
    open(id, name).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default()
}

fn remote(id: &str, name: &str) -> String {
    let folder = match id {
        "wallpapers" => "scenes/",
        "sounds" => "keys/",
        _ => "",
    };
    format!("{RAW}{folder}{name}")
}

fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(10)));
    config.timeout_global(Some(Duration::from_secs(60))).max_idle_connections(0).build().into()
}

fn commit(partial: &Path, folder: &Path) -> Result<(), String> {
    let failed = || "The pack could not be saved.".to_owned();
    std::fs::write(partial.join("ready"), b"").map_err(|_| failed())?;
    if folder.exists() {
        std::fs::remove_dir_all(folder).map_err(|_| failed())?;
    }
    std::fs::rename(partial, folder).map_err(|_| failed())?;
    bump();
    Ok(())
}

fn fetch(id: &str, files: &'static [&str]) -> Result<(), String> {
    let partial = root().join(format!("{id}.partial"));
    let _ = std::fs::remove_dir_all(&partial);
    std::fs::create_dir_all(&partial).map_err(|_| "The pack could not be saved.".to_owned())?;
    let agent = agent();
    for (number, name) in files.iter().enumerate() {
        let mut response =
            agent.get(&remote(id, name)).call().map_err(|_| format!("{name} could not be downloaded."))?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MOST)
            .read_to_vec()
            .map_err(|_| format!("{name} could not be downloaded."))?;
        if bytes.is_empty() {
            let _ = std::fs::remove_dir_all(&partial);
            return Err(format!("{name} came back empty."));
        }
        std::fs::write(partial.join(name), &bytes).map_err(|_| "The pack could not be saved.".to_owned())?;
        if let Some(status) = jobs().get_mut(id) {
            status.got = number as u64 + 1;
        }
    }
    let saved = commit(&partial, &root().join(id));
    if saved.is_err() {
        let _ = std::fs::remove_dir_all(&partial);
    }
    saved
}

/// Starts the download on another thread. A second one waits until this one ends or fails.
pub fn download(id: &str) {
    let Some(pack) = pack(id) else { return };
    {
        let mut jobs = jobs();
        if jobs.get(id).is_some_and(|status| status.error.is_none()) {
            return;
        }
        jobs.insert(id.to_owned(), Status { got: 0, size: pack.files.len() as u64, error: None });
    }
    let id = id.to_owned();
    let files = pack.files;
    let started = std::thread::Builder::new().name(format!("pack {id}")).spawn({
        let id = id.clone();
        move || match fetch(&id, files) {
            Ok(()) => drop(jobs().remove(&id)),
            Err(error) => {
                if let Some(status) = jobs().get_mut(&id) {
                    status.error = Some(error);
                }
            }
        }
    });
    if started.is_err()
        && let Some(status) = jobs().get_mut(&id)
    {
        status.error = Some("The download could not be started.".into());
    }
}

/// Deletes the folder. A download that is still running is left to finish.
pub fn uninstall(id: &str) -> Result<(), String> {
    if status(id).is_some_and(|status| status.error.is_none()) {
        return Err("It is still downloading.".into());
    }
    let folder = root().join(id);
    if folder.exists() {
        std::fs::remove_dir_all(&folder).map_err(|_| "The pack could not be removed.".to_owned())?;
    }
    let _ = std::fs::remove_dir_all(root().join(format!("{id}.partial")));
    jobs().remove(id);
    bump();
    Ok(())
}

#[cfg(test)]
fn place(id: &str, files: &[(&str, &[u8])]) -> Result<(), String> {
    let partial = root().join(format!("{id}.partial"));
    let _ = std::fs::remove_dir_all(&partial);
    std::fs::create_dir_all(&partial).map_err(|_| "The pack could not be saved.".to_owned())?;
    for (name, bytes) in files {
        std::fs::write(partial.join(name), bytes).map_err(|_| "The pack could not be saved.".to_owned())?;
    }
    commit(&partial, &root().join(id))
}

#[cfg(test)]
fn use_root(folder: PathBuf) {
    FORCED.with(|forced| forced.set(true));
    ROOT.with(|root| *root.borrow_mut() = Some(folder));
}

#[cfg(test)]
fn clear_root() {
    FORCED.with(|forced| forced.set(false));
    ROOT.with(|root| *root.borrow_mut() = None);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Back;
    impl Drop for Back {
        fn drop(&mut self) {
            clear_root();
        }
    }

    #[test]
    fn a_pack_is_there_only_after_its_files_are_saved_and_goes_when_removed() {
        let _back = Back;
        let folder = std::env::temp_dir().join(format!("slop-packs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        use_root(folder.clone());
        assert!(!installed("wallpapers"));
        assert!(open("wallpapers", "rain.webp").is_none());
        place("wallpapers", &[("rain.webp", b"picture")]).unwrap();
        assert!(installed("wallpapers"));
        assert_eq!(open("wallpapers", "rain.webp").unwrap(), b"picture");
        uninstall("wallpapers").unwrap();
        assert!(!installed("wallpapers"));
        assert!(open("wallpapers", "rain.webp").is_none());
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn the_source_pictures_are_what_the_tests_read() {
        assert!(open("wallpapers", "rain.webp").is_some());
        assert!(open("sounds", "cream.mp3").is_some());
        assert!(text("icons", "file-icons.txt").contains("drawing"));
        assert!(text("pets", "pets.txt").contains("= sat|"));
    }
}
