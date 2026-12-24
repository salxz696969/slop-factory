//! Files that go with a message. The browser uploads one first, to an address signed for exactly
//! that file; sending the message then copies it to the thread.

use crate::assets::Signer;
use crate::media;
use crate::registry::{Call, Http, Outcome, Registry};
use crate::rpc::failed;
use crate::time::{now_ms, uuid};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::MethodFilter;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, PoisonError};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const PREFIX: &str = "/api/attachments/upload/";
const PENDING: &str = "pending";
const MAX_IMAGE: u64 = 10 * 1024 * 1024;
const MAX_IMAGES: u64 = 80 * 1024 * 1024;
const MAX_COUNT: usize = 100;
/// More than this is stored as this size beside the real one, which older clients can read.
pub const USUAL_MAX_FILE: u64 = 50 * 1024 * 1024;
/// What a large upload leaves free, for the database and everything else on the disk.
const STAYS_FREE: u64 = 1024 * 1024 * 1024;
pub const MAX_FILE: u64 = 2 * 1024 * 1024 * 1024;
const UPLOAD_TIME: i64 = 10 * 60_000;
const SWEEP_EVERY: i64 = 15 * 60_000;
const KEEP_PENDING: Duration = Duration::from_secs(24 * 60 * 60);
const KEEP_PART: Duration = Duration::from_secs(60 * 60);
const IMAGES: [(&str, &str); 4] = [
    ("image/gif", ".gif"),
    ("image/jpeg", ".jpg"),
    ("image/png", ".png"),
    ("image/webp", ".webp"),
];
/// The endings a picture can be stored with. Its id does not say which.
const PICTURE_ENDINGS: [&str; 13] = [
    ".avif", ".bmp", ".gif", ".heic", ".heif", ".ico", ".jpeg", ".jpg", ".png", ".svg", ".tiff",
    ".webp", ".bin",
];

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Upload {
    version: u8,
    kind: String,
    #[serde(rename = "type")]
    sort: String,
    attachment_id: String,
    name: String,
    mime_type: String,
    size_bytes: u64,
    expires_at: i64,
}

/// `<thread>-<uuid>`, and for a file its ending too.
pub struct Id {
    thread: String,
    pub ending: Option<String>,
}

/// Only letters, digits, `_` and `-`, so an id can never name another folder.
pub fn parse(id: &str) -> Option<Id> {
    let parts: Vec<&str> = id.split('-').collect();
    let word = |part: &&str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    };
    if !parts.iter().all(word) {
        return None;
    }
    let is_uuid = |parts: &[&str]| {
        let hex = |part: &&str| part.bytes().all(|byte| byte.is_ascii_hexdigit());
        parts.iter().map(|part| part.len()).eq([8, 4, 4, 4, 12]) && parts.iter().all(hex)
    };
    let count = parts.len();
    let thread = |end: usize| parts[..end].join("-").to_lowercase();
    if count >= 6 && is_uuid(&parts[count - 5..]) {
        return Some(Id {
            thread: thread(count - 5),
            ending: None,
        });
    }
    let ending = parts[count - 1];
    let good = count >= 7
        && is_uuid(&parts[count - 6..count - 1])
        && ending.len() <= 10
        && !ending.contains('_');
    good.then(|| Id {
        thread: thread(count - 6),
        ending: Some(ending.to_lowercase()),
    })
}

/// The stored file of an id.
pub fn find(folder: &Path, id: &str) -> Option<PathBuf> {
    let there = |path: PathBuf| {
        // A link was not put there by this server.
        let info = std::fs::symlink_metadata(&path).ok()?;
        info.is_file().then_some(path)
    };
    match parse(id)?.ending {
        Some(ending) => there(folder.join(format!("{id}.{ending}"))),
        None => PICTURE_ENDINGS
            .iter()
            .find_map(|ending| there(folder.join(format!("{id}{ending}")))),
    }
}

/// The ending a file is stored with. `.part` is for uploads that are not complete.
fn file_ending(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let ending = match name.rfind('.') {
        Some(at) if at > 0 => name[at..].to_lowercase(),
        _ => String::new(),
    };
    let good = (2..=11).contains(&ending.len())
        && ending[1..].bytes().all(|byte| byte.is_ascii_alphanumeric())
        && ending != ".part";
    if good { ending } else { ".bin".into() }
}

fn stored_name(sort: &str, id: &str, name: &str, mime_type: &str) -> String {
    let ending = if sort == "file" {
        file_ending(name)
    } else {
        let kind = mime_type.to_lowercase();
        let known = IMAGES.iter().find(|(known, _)| *known == kind);
        let own = crate::paths::ending(name);
        match known {
            Some((_, ending)) => (*ending).to_owned(),
            None if PICTURE_ENDINGS.contains(&own.as_str()) => own,
            None => ".bin".into(),
        }
    };
    format!("{id}{ending}")
}

fn is_svg(name: &str, mime_type: &str) -> bool {
    let kind = mime_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let unknown = matches!(
        kind.as_str(),
        "" | "application/octet-stream" | "binary/octet-stream" | "application/unknown"
    );
    kind == "image/svg+xml" || (unknown && name.to_lowercase().ends_with(".svg"))
}

/// An SVG without its ending would later open as something else.
fn with_ending(sort: &str, name: &str, mime_type: &str) -> String {
    if sort == "file" && is_svg(name, mime_type) && !name.to_lowercase().ends_with(".svg") {
        format!("{name}.svg")
    } else {
        name.to_owned()
    }
}

pub fn register(registry: &mut Registry) {
    let operate = "orchestration:operate";
    registry.method("attachments.createUploadUrl", operate, create);
    registry.method("attachments.delete", operate, |call| async move {
        let (folder, id) = (folder(&call.app), call.text("attachmentId"));
        // Only what was not sent yet. The rest belongs to a message.
        if parse(&id).is_some_and(|id| id.thread == PENDING)
            && let Some(path) = find(&folder, &id)
        {
            release(&[path]);
        }
        Ok(Ok("null".into()))
    });
    registry.route(
        MethodFilter::POST,
        "/api/attachments/upload/{*token}",
        None,
        store,
    );
}

fn folder(app: &crate::App) -> PathBuf {
    app.identity.data_dir.join("attachments")
}

async fn create(call: Call) -> Outcome {
    let sort = call.payload["type"].as_str().unwrap_or("image").to_owned();
    let (name, mime_type) = (call.text("name"), call.text("mimeType"));
    let (name, mime_type) = (name.trim(), mime_type.trim());
    let size = call.payload["sizeBytes"].as_u64().unwrap_or(0);
    let short = |text: &str, most: usize| !text.is_empty() && text.encode_utf16().count() <= most;
    let allowed = match sort.as_str() {
        "image" => size <= MAX_IMAGE && IMAGES.iter().any(|(kind, _)| *kind == mime_type),
        "file" => size <= MAX_FILE,
        _ => false,
    };
    if !allowed || size == 0 || !short(name, 255) || !short(mime_type, 100) {
        return Err("the file is too large or of the wrong type".into());
    }
    sweep_sometimes(folder(&call.app));
    let name = with_ending(&sort, name, mime_type);
    let ending = if sort == "file" {
        file_ending(&name).replace('.', "-")
    } else {
        String::new()
    };
    let attachment_id = format!("{PENDING}-{}{ending}", uuid());
    let expires_at = now_ms() + UPLOAD_TIME;
    let token = call.app.shared::<Signer>().sign(&Upload {
        version: 1,
        kind: "attachment-upload".into(),
        sort,
        attachment_id: attachment_id.clone(),
        name,
        mime_type: mime_type.to_owned(),
        size_bytes: size,
        expires_at,
    });
    match token {
        Ok(token) => Ok(Ok(json!({
            "attachmentId": attachment_id,
            "relativeUrl": format!("{PREFIX}{token}"),
            "expiresAt": expires_at,
        })
        .to_string())),
        Err(error) => Ok(Err(failed(json!({
            "_tag": "AttachmentUploadSigningKeyError",
            "cause": { "name": "Error", "message": error.to_string() },
        })))),
    }
}

/// Deletes uploads that were never sent, at most every 15 minutes.
fn sweep_sometimes(folder: PathBuf) {
    static LAST: AtomicI64 = AtomicI64::new(0);
    let now = now_ms();
    if now - LAST.load(Ordering::Relaxed) < SWEEP_EVERY {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    tokio::task::spawn_blocking(move || sweep(&folder, KEEP_PENDING, KEEP_PART));
}

fn sweep(folder: &Path, pending: Duration, part: Duration) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_part = name.ends_with(".part");
        let id = name.split('.').next().unwrap_or_default();
        if !is_part && parse(id).is_none_or(|id| id.thread != PENDING) {
            continue;
        }
        let age = entry
            .metadata()
            .and_then(|info| info.modified())
            .ok()
            .and_then(|time| time.elapsed().ok());
        if age.is_some_and(|age| age > if is_part { part } else { pending }) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Removes an upload that is not complete, however the request ends.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The room that large uploads hold now, and all that was ever held.
#[derive(Default)]
struct Held {
    now: u64,
    ever: u64,
}
type Space = std::sync::Mutex<Held>;
static SPACE: LazyLock<Arc<Space>> = LazyLock::new(Arc::default);

/// Room on the disk for one large upload, until this is dropped.
struct Room {
    space: Arc<Space>,
    bytes: u64,
}

impl Room {
    /// Twice the size, because sending copies the upload into its thread. `free` looks how much
    /// the disk has: what others take meanwhile may be missing from its answer, so that counts too.
    async fn hold(space: &Arc<Space>, size: u64, free: impl Future<Output = u64>) -> Option<Self> {
        let held = || space.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes = size.saturating_mul(2);
        let before = {
            let held = held();
            (held.now, held.ever)
        };
        let free = free.await;
        let mut held = held();
        let taken = before.0 + (held.ever - before.1);
        if free < STAYS_FREE.saturating_add(taken).saturating_add(bytes) {
            return None;
        }
        held.now += bytes;
        held.ever += bytes;
        Some(Room {
            space: space.clone(),
            bytes,
        })
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let mut held = self.space.lock().unwrap_or_else(PoisonError::into_inner);
        held.now -= self.bytes;
    }
}

/// A disk that does not say how much it has must not stop uploads.
async fn free_space(folder: PathBuf) -> u64 {
    let look = tokio::task::spawn_blocking(move || fs4::available_space(folder));
    look.await.ok().and_then(Result::ok).unwrap_or(u64::MAX)
}

async fn store(http: Http) -> Response {
    let path = http.request.uri().path();
    let upload = path
        .strip_prefix(PREFIX)
        .and_then(|token| http.app.shared::<Signer>().open::<Upload>(token))
        .filter(|upload| {
            upload.kind == "attachment-upload" && parse(&upload.attachment_id).is_some()
        });
    let Some(upload) = upload else {
        return (StatusCode::NOT_FOUND, "Not Found").into_response();
    };
    let length = http.request.headers().get(header::CONTENT_LENGTH);
    let length = length.map(|length| {
        length
            .to_str()
            .ok()
            .and_then(|text| text.parse::<u64>().ok())
    });
    if length.is_some_and(|length| length != Some(upload.size_bytes)) {
        let text = "Content-Length must match the upload size.";
        return (StatusCode::BAD_REQUEST, text).into_response();
    }
    let folder = folder(&http.app);
    let name = stored_name(
        &upload.sort,
        &upload.attachment_id,
        &upload.name,
        &upload.mime_type,
    );
    // Made first, so that a new folder has a disk to ask.
    if let Err(error) = tokio::fs::create_dir_all(&folder).await {
        return not_stored(&error);
    }
    let size = upload.size_bytes;
    let mut room = None;
    if size > USUAL_MAX_FILE {
        room = Room::hold(&SPACE, size, free_space(folder.clone())).await;
        if room.is_none() {
            let text = "Not enough disk space for this file.";
            return (StatusCode::INSUFFICIENT_STORAGE, text).into_response();
        }
    }
    let part = Part(folder.join(format!("{name}.{}.part", uuid())));
    let mut body = http.request.into_body().into_data_stream();
    let receive = async {
        let mut file = tokio::fs::File::create_new(&part.0).await?;
        let mut received = 0;
        while let Some(Ok(bytes)) = body.next().await {
            received += bytes.len() as u64;
            if received > upload.size_bytes {
                break;
            }
            file.write_all(&bytes).await?;
        }
        file.flush().await?;
        Ok::<_, std::io::Error>(received)
    };
    match receive.await {
        Ok(received) if received == upload.size_bytes => {}
        Ok(received) => {
            let text = format!("Body was {received} bytes, expected {}.", upload.size_bytes);
            return (StatusCode::BAD_REQUEST, text).into_response();
        }
        Err(error) => return not_stored(&error),
    }
    let stored = folder.join(name);
    let publish = move || {
        let _room = room;
        match publish(&part.0, &stored) {
            Ok(true) => StatusCode::NO_CONTENT.into_response(),
            Ok(false) => (StatusCode::CONFLICT, "Attachment already uploaded.").into_response(),
            Err(error) => not_stored(&error),
        }
    };
    tokio::task::spawn_blocking(publish)
        .await
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn not_stored(error: &std::io::Error) -> Response {
    eprintln!("An upload was not stored: {error}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Failed to persist upload.",
    )
        .into_response()
}

/// Gives a complete upload its name. A file that has the name stays as it is; `false` means that
/// it is another one.
fn publish(part: &Path, stored: &Path) -> std::io::Result<bool> {
    use std::io::ErrorKind::AlreadyExists;
    let linked = match std::fs::hard_link(part, stored) {
        // Some drives have no links.
        Err(error) if error.kind() != AlreadyExists => std::fs::File::create_new(stored)
            .and_then(|mut new| std::io::copy(&mut std::fs::File::open(part)?, &mut new))
            .map(drop),
        result => result,
    };
    match linked {
        Err(error) if error.kind() == AlreadyExists => same_content(part, stored),
        result => result.map(|()| true),
    }
}

fn same_content(one: &Path, other: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    let (mut one, mut other) = (std::fs::File::open(one)?, std::fs::File::open(other)?);
    if one.metadata()?.len() != other.metadata()?.len() {
        return Ok(false);
    }
    let (mut left, mut right) = (vec![0; 64 * 1024], vec![0; 64 * 1024]);
    loop {
        let count = one.read(&mut left)?;
        if count == 0 {
            return Ok(true);
        }
        other.read_exact(&mut right[..count])?;
        if left[..count] != right[..count] {
            return Ok(false);
        }
    }
}

/// A thread's name as it stands in the ids of its files.
fn thread_part(thread: &str) -> Option<String> {
    let mut part = String::new();
    for character in thread.trim().to_lowercase().chars() {
        let good = character.is_ascii_alphanumeric() || character == '_';
        if good {
            part.push(character);
        } else if !part.ends_with('-') {
            part.push('-');
        }
    }
    let trimmed = part.trim_matches(['-', '_']);
    let cut = &trimmed[..trimmed.len().min(80)];
    let cut = cut.trim_end_matches(['-', '_']);
    match cut {
        "" => None,
        PENDING => Some("_pending".into()),
        cut => Some(cut.to_owned()),
    }
}

/// Files that a message took over: the attachments as the thread stores them, and the copies made.
#[derive(Debug, Default)]
pub struct Claimed {
    pub attachments: Vec<Value>,
    pub files: Vec<PathBuf>,
}

/// The records in a message name an upload by its id, which is another one after `claim`.
pub fn follow_ids(message: &mut Value, before: &[Value], after: &[Value]) {
    for record in message["context"]["records"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        let place = before
            .iter()
            .position(|known| !known["id"].is_null() && known["id"] == record["attachmentId"]);
        if let Some(now) = place.and_then(|place| after.get(place)) {
            record["attachmentId"] = now["id"].clone();
        }
    }
}

/// Copies the uploads of a message to its thread, before the message is stored. The uploads stay,
/// so that sending again works when storing fails; then call `release` with the copies.
/// It reads and writes files, so call it outside a database transaction. `Err` is for the person.
#[allow(
    dead_code,
    reason = "for sending messages, which is written on the other branch"
)]
pub fn claim(data_dir: &Path, thread: &str, attachments: &[Value]) -> Result<Claimed, String> {
    if attachments.len() > MAX_COUNT {
        return Err(format!(
            "You can attach up to {MAX_COUNT} files per message or question response."
        ));
    }
    let text = |attachment: &Value, name: &str| {
        attachment[name]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let size = |attachment: &Value| {
        let full = attachment["fullSizeBytes"].as_u64();
        full.or(attachment["sizeBytes"].as_u64()).unwrap_or(0)
    };
    let is_picture = |attachment: &&Value| {
        let kind = text(attachment, "mimeType").to_lowercase();
        attachment["type"] == "image" || IMAGES.iter().any(|(known, _)| *known == kind)
    };
    if attachments.iter().filter(is_picture).map(size).sum::<u64>() > MAX_IMAGES {
        return Err("Images can total up to 80 MiB per message or question response. Use smaller images or send fewer at once.".into());
    }
    let mut ids: Vec<_> = attachments.iter().map(|one| text(one, "id")).collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.len() != attachments.len() {
        return Err("Duplicate attachment ids are not allowed.".into());
    }
    let folder = data_dir.join("attachments");
    let mut claimed = Claimed::default();
    for attachment in attachments {
        let (id, name) = (text(attachment, "id"), text(attachment, "name"));
        let one = claim_one(&folder, thread, attachment, &id, &name, size(attachment));
        match one {
            Ok((attachment, file)) => {
                claimed.attachments.push(attachment);
                claimed.files.extend(file);
            }
            Err(reason) => {
                release(&claimed.files);
                return Err(format!("Attachment '{name}' cannot be sent: {reason}."));
            }
        }
    }
    Ok(claimed)
}

fn claim_one(
    folder: &Path,
    thread: &str,
    attachment: &Value,
    id: &str,
    name: &str,
    size: u64,
) -> Result<(Value, Option<PathBuf>), &'static str> {
    let Some(parsed) = parse(id) else {
        return Err("invalid attachment id");
    };
    if parsed.thread != PENDING {
        return Ok((attachment.clone(), None));
    }
    let thread = thread_part(thread).ok_or("invalid thread id")?;
    let upload = find(folder, id).ok_or("attachment not found (removed or expired)")?;
    let info = std::fs::metadata(&upload).map_err(|_| "attachment not found")?;
    if info.len() != size {
        return Err("stored size does not match");
    }
    let sort = attachment["type"].as_str().unwrap_or_default();
    let mime_type = attachment["mimeType"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let name = with_ending(sort, name, &mime_type);
    let ending = parsed
        .ending
        .map(|ending| format!("-{ending}"))
        .unwrap_or_default();
    let id = format!("{thread}-{}{ending}", uuid());
    let stored = folder.join(stored_name(sort, &id, &name, &mime_type));
    if stored.extension() != upload.extension() {
        return Err("attachment type does not match the upload");
    }
    if std::fs::copy(&upload, &stored).is_err() {
        release(&[stored]);
        return Err("it could not be copied");
    }
    let mut attachment = attachment.clone();
    attachment["id"] = id.into();
    attachment["name"] = name.into();
    attachment["mimeType"] = mime_type.into();
    attachment["sizeBytes"] = size
        .min(if sort == "file" { USUAL_MAX_FILE } else { size })
        .into();
    if let Some(attachment) = attachment.as_object_mut() {
        attachment.remove("fullSizeBytes");
        if sort == "file" && size > USUAL_MAX_FILE {
            attachment.insert("fullSizeBytes".into(), size.into());
        }
    }
    Ok((attachment, Some(stored)))
}

/// Deletes copies that no message came to own, and the text files some of them have.
pub fn release(files: &[PathBuf]) {
    for file in files {
        let _ = std::fs::remove_file(file);
        let mut text = file.clone().into_os_string();
        text.push(".txt");
        let _ = std::fs::remove_file(text);
    }
}

/// Where the file of a stored attachment is, for an agent that reads it.
#[allow(
    dead_code,
    reason = "for sending messages, which is written on the other branch"
)]
pub fn path_of(data_dir: &Path, attachment: &Value) -> Option<PathBuf> {
    find(&data_dir.join("attachments"), attachment["id"].as_str()?)
}

#[allow(
    dead_code,
    reason = "for sending messages, which is written on the other branch"
)]
/// Whether an agent can see the attachment as a picture.
pub fn is_picture(attachment: &Value) -> bool {
    let kind = attachment["mimeType"].as_str().unwrap_or_default();
    attachment["type"] == "image"
        && IMAGES.iter().any(|(known, _)| *known == kind)
        && media::is_image(&stored_name("image", "a", "", kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "0f88e1e7-7365-439f-821b-f7a272771a59";

    #[test]
    fn an_id_names_only_a_file_of_this_folder() {
        let id = |id: &str| parse(id).map(|id| (id.thread, id.ending));
        assert_eq!(
            id(&format!("pending-{UUID}")),
            Some(("pending".into(), None))
        );
        assert_eq!(
            id(&format!("Thread-a_b-{UUID}-PDF")),
            Some(("thread-a_b".into(), Some("pdf".into())))
        );
        for wrong in [
            UUID.to_owned(),
            format!("../{UUID}"),
            format!("a/b-{UUID}"),
            format!("a.b-{UUID}"),
            format!("a-{UUID}-x/../../y"),
            format!("a-{UUID}-elevenchars"),
            format!("a--{UUID}"),
            format!("a-{UUID}\0"),
            String::new(),
        ] {
            assert_eq!(id(&wrong), None, "{wrong}");
        }
        assert_eq!(
            thread_part(" Lab: thread/1 ").as_deref(),
            Some("lab-thread-1")
        );
        assert_eq!(thread_part("pending").as_deref(), Some("_pending"));
        assert_eq!(thread_part("/.."), None);
        assert_eq!(file_ending("a.tar.GZ"), ".gz");
        for plain in ["a", ".env", "a.part", "a.b c", "a.", "x.abcdefghijk"] {
            assert_eq!(file_ending(plain), ".bin", "{plain}");
        }
    }

    #[test]
    fn a_message_takes_copies_and_gives_them_back() {
        let data = std::env::temp_dir().join(uuid());
        let folder = data.join("attachments");
        std::fs::create_dir_all(&folder).unwrap();
        let (picture, file) = (format!("pending-{UUID}"), format!("pending-{UUID}-txt"));
        std::fs::write(folder.join(format!("{picture}.png")), "12345").unwrap();
        std::fs::write(folder.join(format!("{file}.txt")), "123").unwrap();
        let picture = json!({ "type": "image", "id": picture, "name": "a.png", "mimeType": "image/PNG", "sizeBytes": 5 });
        let file = json!({ "type": "file", "id": file, "name": "n.txt", "mimeType": "text/plain", "sizeBytes": 3 });
        let both = [picture.clone(), file.clone()];
        let claimed = claim(&data, "Lab thread", &both).unwrap();
        let first = &claimed.attachments[0];
        assert!(first["id"].as_str().unwrap().starts_with("lab-thread-"));
        assert_eq!(first["mimeType"], "image/png");
        assert!(is_picture(first) && !is_picture(&claimed.attachments[1]));
        assert_eq!(path_of(&data, first).as_ref(), Some(&claimed.files[0]));
        // One that a message has already is left alone.
        let again = claim(&data, "other", std::slice::from_ref(first)).unwrap();
        assert_eq!(
            (again.attachments, again.files.len()),
            (vec![first.clone()], 0)
        );
        release(&claimed.files);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);

        let mut wrong = file.clone();
        wrong["sizeBytes"] = 4.into();
        let mut renamed = picture.clone();
        renamed["mimeType"] = "image/gif".into();
        for (attachments, reason) in [
            (vec![picture.clone(), wrong], "stored size"),
            (vec![renamed], "type does not match"),
            (vec![picture.clone(), picture.clone()], "Duplicate"),
            (
                vec![json!({ "id": format!("pending-{UUID}-zip"), "name": "z" })],
                "not found",
            ),
            (vec![json!({ "id": "../../x", "name": "z" })], "invalid"),
            (vec![picture; 101], "up to 100"),
        ] {
            let error = claim(&data, "t", &attachments).unwrap_err();
            assert!(error.contains(reason), "{error}");
            assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
        }
        sweep(&folder, Duration::ZERO, Duration::ZERO);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[tokio::test]
    async fn large_uploads_leave_room_on_the_disk() {
        const GB: u64 = 1024 * 1024 * 1024;
        let space = Arc::<Space>::default();
        let hold = |size: u64, free: u64| Room::hold(&space, size, async move { free });
        assert!(hold(GB, 3 * GB - 1).await.is_none());
        let first = hold(GB, 3 * GB).await;
        assert!(first.is_some());
        assert!(hold(GB, 5 * GB - 1).await.is_none());
        // Another one that starts while the disk is asked counts as well.
        let during = async {
            assert!(hold(GB, 5 * GB).await.is_some());
            5 * GB
        };
        assert!(Room::hold(&space, GB, during).await.is_none());
        drop(first);
        assert!(hold(GB, 3 * GB).await.is_some());
        assert_eq!(space.lock().unwrap().now, 0);
        assert!(free_space(std::env::temp_dir()).await > 0);
    }

    #[test]
    fn an_upload_never_replaces_another() {
        let folder = std::env::temp_dir().join(uuid());
        std::fs::create_dir(&folder).unwrap();
        let file = |name: &str, text: &str| {
            std::fs::write(folder.join(name), text).unwrap();
            folder.join(name)
        };
        let (one, same, other) = (file("1", "a"), file("2", "a"), file("3", "b"));
        let stored = folder.join("stored");
        assert!(publish(&one, &stored).unwrap());
        assert!(publish(&same, &stored).unwrap());
        assert!(!publish(&other, &stored).unwrap());
        assert_eq!(std::fs::read_to_string(&stored).unwrap(), "a");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
