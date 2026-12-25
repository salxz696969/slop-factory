//! Keys that somebody pastes into the message box. The message names a file with the key, which
//! only this person can read and which goes after a day. As in `SecretRequests.ts`.

use crate::App;
use crate::config::ConfigParts;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::time;
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

const KEPT: Duration = Duration::from_hours(24);
const LONGEST: usize = 4096;

pub fn register(registry: &mut Registry, config: &mut ConfigParts) {
    config.add(|_, _, config| config["pastedSecretFiles"] = json!(true));
    registry.lasting("secrets.storePasted", "orchestration:operate", store);
}

fn folder(app: &App) -> PathBuf {
    app.identity.data_dir.join("secrets").join("files")
}

async fn store(call: Call) -> Outcome {
    let value = call.text("value").trim().to_owned();
    if value.is_empty() || value.encode_utf16().count() > LONGEST {
        return Err("a secret has 1 to 4096 characters".into());
    }
    let folder = folder(&call.app);
    let written = tokio::task::spawn_blocking(move || write(&folder, &value)).await?;
    // The reason can name the folder, but never the value.
    Ok(written
        .map(|file| json!({ "file": file }).to_string())
        .map_err(|error| {
            eprintln!("a pasted secret was not kept: {error}");
            failed(json!({ "_tag": "SecretRequestError", "reason": "store_failed" }))
        }))
}

fn write(folder: &Path, value: &str) -> std::io::Result<PathBuf> {
    let mut builder = std::fs::DirBuilder::new();
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    builder.recursive(true).create(folder)?;
    let name = crate::assets::hex(&time::random::<16>());
    let file = folder.join(&name);
    let partial = folder.join(format!("{name}.partial"));
    options.write(true).create_new(true);
    options.open(&partial)?.write_all(value.as_bytes())?;
    std::fs::rename(partial, &file)?;
    Ok(file)
}

/// Removes the files that are older than a day, at the start and every hour.
pub async fn sweep(app: App) {
    loop {
        let folder = folder(&app);
        let _ = tokio::task::spawn_blocking(move || remove_old(&folder)).await;
        tokio::time::sleep(Duration::from_hours(1)).await;
    }
}

fn remove_old(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let id = name.strip_suffix(".partial").unwrap_or(&name);
        let is_ours = id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        let changed = entry.metadata().and_then(|about| about.modified());
        let is_old = changed.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > KEPT));
        if is_ours && is_old && std::fs::remove_file(entry.path()).is_err() {
            eprintln!("an old secret file could not be removed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    #[test]
    fn a_secret_goes_after_a_day_and_other_files_stay() {
        let folder = std::env::temp_dir().join(crate::assets::hex(&time::random::<8>()));
        let [new, old] = ["new", "old"].map(|value| write(&folder, value).unwrap());
        let other = folder.join("notes.txt");
        std::fs::write(&other, "x").unwrap();
        for file in [&old, &other] {
            let file = std::fs::File::options().write(true).open(file).unwrap();
            let day_before = SystemTime::now() - KEPT - Duration::from_secs(5);
            file.set_modified(day_before).unwrap();
        }
        remove_old(&folder);
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "new");
        assert!(!old.exists() && other.exists());
        #[cfg(unix)]
        {
            let mode = std::fs::metadata(&new).unwrap().permissions();
            let mode = std::os::unix::fs::PermissionsExt::mode(&mode);
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
