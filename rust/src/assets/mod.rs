//! Pictures, PDFs and other files for the app, through addresses that this server signs. An
//! address names one file and holds for an hour. A signed-in window asks for it over the
//! WebSocket, where the permission is checked; the browser then loads it without one.

mod icon;
mod pages;
pub mod serve;

use crate::App;
use crate::db::Failure;
use crate::media;
use crate::paths::{self, inside, is_internal, is_network, real};
use crate::registry::{Call, Http, Outcome, Registry};
use crate::rpc::failed;
use crate::time::now_ms;
use axum::response::Response;
use axum::routing::MethodFilter;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{File, Metadata};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PREFIX: &str = "/api/assets/";
const HOLDS_FOR: i64 = 60 * 60 * 1000;
const HALF_HOUR: i64 = 30 * 60 * 1000;
const HEADER_BYTES: u64 = 256 * 1024;
const MAX_IMAGE_TEXT: usize = (10 * 1024 * 1024_usize).div_ceil(3) * 4;

/// Signs addresses, with the same key file as the original.
pub struct Signer(Vec<u8>);

impl Signer {
    pub fn load(data_dir: &Path) -> Result<Self, Failure> {
        let path = data_dir
            .join("secrets")
            .join("asset-access-signing-key.bin");
        if !path.exists() {
            std::fs::create_dir_all(data_dir.join("secrets"))?;
            crate::home::write_new(&path, &crate::time::random::<32>())?;
        }
        let key = std::fs::read(&path)?;
        if key.len() != 32 {
            return Err("The key for file addresses does not have the expected length.".into());
        }
        Ok(Signer(key))
    }

    fn mac(&self, text: &str) -> Hmac<Sha256> {
        let mut mac = Hmac::new_from_slice(&self.0).expect("any length of key works");
        mac.update(text.as_bytes());
        mac
    }

    pub fn sign(&self, claims: &impl Serialize) -> Result<String, Failure> {
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims)?);
        let tag = URL_SAFE_NO_PAD.encode(self.mac(&payload).finalize().into_bytes());
        Ok(format!("{payload}.{tag}"))
    }

    /// The signed claims, when the signature is right and the time is not over.
    pub fn open<T: for<'a> Deserialize<'a>>(&self, token: &str) -> Option<T> {
        let (payload, tag) = token.split_once('.')?;
        let tag = URL_SAFE_NO_PAD.decode(tag).ok()?;
        self.mac(payload).verify_slice(&tag).ok()?;
        let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
        let good = claims["version"] == 1 && claims["expiresAt"].as_i64()? > now_ms();
        good.then(|| serde_json::from_value(claims).ok())?
    }
}

/// What an address stands for. The names are those of the original, so either server reads both.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
enum Claim {
    /// A page of a project, with the files beside and below it that it loads.
    WorkspaceFile {
        workspace_root: String,
        base_relative_path: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        entry_file_name: Option<String>,
    },
    WorkspaceFileExact {
        workspace_root: String,
        relative_path: String,
    },
    MediaFileExact {
        file_path: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        download: Option<bool>,
        device: String,
        inode: String,
    },
    Attachment {
        attachment_id: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        download: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        file_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        mime_type: Option<String>,
    },
    ProjectFavicon {
        workspace_root: String,
        relative_path: Option<String>,
    },
    ProjectFaviconExternal {
        file_path: String,
    },
    ToolOutputImage {
        thread_id: String,
        item_id: String,
        index: usize,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Claims {
    version: u8,
    #[serde(flatten)]
    claim: Claim,
    expires_at: i64,
}

/// An address, with what the app wants to know before it loads.
struct Granted {
    claim: Claim,
    name: String,
    size: Option<(u32, u32)>,
    revision: Option<String>,
    source: Option<String>,
}

impl Granted {
    fn new(claim: Claim, name: String) -> Self {
        Granted {
            claim,
            name,
            size: None,
            revision: None,
            source: None,
        }
    }
}

/// An open file that is surely the one that was meant, and not one that took its place.
pub struct Opened {
    pub file: File,
    pub info: Metadata,
    id: (String, String),
}

impl Opened {
    /// Needs a real path, and refuses when the path now leads to something else.
    pub fn new(path: &Path, id: Option<(&str, &str)>) -> Option<Self> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use nix::libc::{O_NOFOLLOW, O_NONBLOCK};
            // Not through a link, and not waiting for ever on a pipe.
            std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, O_NOFOLLOW | O_NONBLOCK);
        }
        if !std::fs::symlink_metadata(path).ok()?.is_file() {
            return None;
        }
        let file = options.open(path).ok()?;
        let info = file.metadata().ok()?;
        let found = identity(&file, &info)?;
        let same = id.is_none_or(|(device, inode)| found.0 == device && found.1 == inode);
        (info.is_file() && same && real(path)? == path).then_some(Opened {
            file,
            info,
            id: found,
        })
    }

    /// Changes when the file is edited or replaced.
    fn revision(&self) -> String {
        let time = |time: std::io::Result<std::time::SystemTime>| {
            let since = time
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok());
            since.map_or(0, |since| since.as_nanos())
        };
        #[cfg(unix)]
        let changed = {
            use std::os::unix::fs::MetadataExt;
            i128::from(self.info.ctime()) * 1_000_000_000 + i128::from(self.info.ctime_nsec())
        };
        #[cfg(not(unix))]
        let changed = time(self.info.created());
        let (device, inode) = &self.id;
        let size = self.info.len();
        format!(
            "{device}:{inode}:{size}:{}:{changed}",
            time(self.info.modified())
        )
    }

    fn picture_size(&self) -> Option<(u32, u32)> {
        let mut start = Vec::new();
        (&self.file)
            .take(HEADER_BYTES)
            .read_to_end(&mut start)
            .ok()?;
        media::dimensions(&start)
    }
}

#[cfg(unix)]
fn identity(_: &File, info: &Metadata) -> Option<(String, String)> {
    use std::os::unix::fs::MetadataExt;
    Some((info.dev().to_string(), info.ino().to_string()))
}

#[cfg(windows)]
fn identity(file: &File, _: &Metadata) -> Option<(String, String)> {
    let info = winapi_util::file::information(file).ok()?;
    let (device, inode) = (info.volume_serial_number(), info.file_index());
    Some((device.to_string(), inode.to_string()))
}

fn error(tag: &str, resource: &Value, more: Value) -> Value {
    let mut error = json!({ "_tag": tag, "resource": resource });
    if let (Some(error), Value::Object(more)) = (error.as_object_mut(), more) {
        error.extend(more);
    }
    failed(error)
}

fn cause(message: &str) -> Value {
    json!({ "cause": { "name": "Error", "message": message } })
}

pub fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub fn register(registry: &mut Registry, data_dir: &Path) -> Result<(), Failure> {
    registry.share(Arc::new(Signer::load(data_dir)?));
    registry.share(Arc::new(pages::Pages::default()));
    let scopes = |payload: &Value| vec![scope_of(&payload["resource"])];
    registry.method_with_scopes("assets.createUrl", scopes, create_url);
    registry.route(MethodFilter::GET, "/api/assets/{*path}", None, load);
    Ok(())
}

/// The kind as it was sent: `scope_of` and `create_url` must decide on the same text.
fn kind_of(resource: &Value) -> &str {
    resource["_tag"].as_str().unwrap_or_default()
}

fn scope_of(resource: &Value) -> &'static str {
    let file = matches!(kind_of(resource), "workspace-file" | "draft-workspace-file");
    if file || resource["app"]["_tag"] == "app-path" {
        "filesystem:read"
    } else {
        "orchestration:read"
    }
}

/// The project of a thread or a folder: where it is, and the picture chosen for it.
struct Place {
    root: String,
    icon: Option<String>,
}

async fn place_of_thread(app: &App, thread: String) -> Result<Option<Place>, Failure> {
    app.db
        .read(move |connection| {
            let found = connection
                .prepare_cached(
                    "SELECT coalesce(json_extract(t.payload_json, '$.worktreePath'), p.workspace_root)
                     FROM orchestration_v2_projection_threads t
                     JOIN projection_projects p ON p.project_id = t.project_id
                     WHERE t.thread_id = ?1 AND p.deleted_at IS NULL",
                )?
                .query_row([thread], |row| Ok(Place { root: row.get(0)?, icon: None }))
                .optional()?;
            Ok(found)
        })
        .await
}

async fn place_of_project(app: &App, root: String) -> Result<Option<Place>, Failure> {
    app.db
        .read(move |connection| {
            let found = connection
                .prepare_cached(
                    "SELECT workspace_root, favicon_path FROM projection_projects
                     WHERE workspace_root = ?1 AND deleted_at IS NULL",
                )?
                .query_row([root], |row| {
                    Ok(Place {
                        root: row.get(0)?,
                        icon: row.get(1)?,
                    })
                })
                .optional()?;
            Ok(found)
        })
        .await
}

async fn create_url(call: Call) -> Outcome {
    let (app, resource) = (call.app, call.payload["resource"].clone());
    let field = |name: &str| {
        resource[name]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let kind = kind_of(&resource).to_owned();
    let nowhere = || error("AssetWorkspaceContextNotFoundError", &resource, Value::Null);
    let too_long = ["path", "cwd"]
        .iter()
        .any(|name| field(name).encode_utf16().count() > 4096);
    if too_long || field("path").contains('\0') || field("cwd").contains('\0') {
        return Err("the file's path is not valid".into());
    }
    let place = match kind.as_str() {
        "workspace-file" | "media-file" => {
            let place = place_of_thread(&app, field("threadId")).await?;
            // A file named in full needs no project.
            let whole = kind == "media-file"
                && !is_network(&field("path"))
                && paths::from_client(&field("path")).is_absolute();
            match place {
                Some(place) => place,
                None if whole => Place {
                    root: String::new(),
                    icon: None,
                },
                None => return Ok(Err(nowhere())),
            }
        }
        "draft-workspace-file" => {
            let root = field("cwd");
            // The folder is only what the client says, so one on another computer must be known.
            if is_network(&root) && place_of_project(&app, root.clone()).await?.is_none() {
                return Ok(Err(nowhere()));
            }
            Place { root, icon: None }
        }
        "project-favicon" => match place_of_project(&app, field("cwd")).await? {
            Some(place) => place,
            None => return Ok(Err(nowhere())),
        },
        _ => Place {
            root: String::new(),
            icon: None,
        },
    };
    let picture = if kind == "tool-output-image" {
        let index = resource["index"].as_u64().unwrap_or(u64::MAX) as usize;
        tool_picture(&app, field("threadId"), field("itemId"), index).await?
    } else {
        None
    };
    let signer = app.shared::<Signer>();
    let pages = app.shared::<pages::Pages>();
    let data_dir = app.identity.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let grant = Grant {
            data_dir: &data_dir,
            resource: &resource,
            root: &place.root,
            pages: &pages,
        };
        let granted = match grant.any(&kind, place.icon.as_deref(), picture) {
            Ok(granted) => granted,
            Err(error) => return Ok(Err(error)),
        };
        let mut expires_at = now_ms() + HOLDS_FOR;
        // These keep one address for half an hour, so that the browser can keep the file.
        match &granted.claim {
            Claim::ProjectFavicon { .. } | Claim::ProjectFaviconExternal { .. } => {
                expires_at = (now_ms() / HALF_HOUR + 2) * HALF_HOUR;
            }
            Claim::Attachment {
                mime_type: Some(kind),
                ..
            } if kind == "text/html" => {
                expires_at = (expires_at + HALF_HOUR - 1) / HALF_HOUR * HALF_HOUR;
            }
            _ => {}
        }
        let token = signer.sign(&Claims {
            version: 1,
            claim: granted.claim,
            expires_at,
        })?;
        let mut answer = json!({
            "relativeUrl": format!("{PREFIX}{token}/{}", serve::encode(&granted.name)),
            "expiresAt": expires_at,
        });
        if let Some((width, height)) = granted.size {
            answer["imageDimensions"] = json!({ "width": width, "height": height });
        }
        for (name, value) in [
            ("sourcePath", granted.source),
            ("fileRevision", granted.revision),
        ] {
            if let Some(value) = value {
                answer[name] = value.into();
            }
        }
        Ok(Ok(answer.to_string()))
    })
    .await?
}

/// Decides whether a file may be shown, and under which conditions.
struct Grant<'a> {
    data_dir: &'a Path,
    resource: &'a Value,
    root: &'a str,
    pages: &'a pages::Pages,
}

impl Grant<'_> {
    fn error(&self, tag: &str, more: Value) -> Value {
        error(tag, self.resource, more)
    }

    fn missing(&self) -> Value {
        self.error("AssetWorkspaceAssetNotFoundError", Value::Null)
    }

    /// The project's folder, or why it cannot be used.
    fn folder(&self) -> Result<PathBuf, Value> {
        let folder = paths::tidy(&paths::from_client(self.root));
        match std::fs::metadata(&folder) {
            Ok(info) if info.is_dir() && folder.is_absolute() => Ok(folder),
            _ => Err(self.error(
                "AssetWorkspaceRootNormalizationError",
                cause("The project's folder does not exist."),
            )),
        }
    }

    fn any(
        &self,
        kind: &str,
        icon: Option<&str>,
        picture: Option<(String, Vec<u8>)>,
    ) -> Result<Granted, Value> {
        let field = |name: &str| self.resource[name].as_str().unwrap_or_default().trim();
        match kind {
            "workspace-file" => self.project_file(&self.folder()?, field("path")),
            "media-file" | "draft-workspace-file" => {
                let path = paths::from_client(field("path"));
                if path.is_absolute() {
                    self.whole_path(field("path"), &path)
                } else if kind == "media-file" {
                    let path = self.folder()?.join(path);
                    self.whole_path(&text(&path), &path)
                } else {
                    self.project_file(&self.folder()?, field("path"))
                }
            }
            "attachment" => self.attachment(field("attachmentId")),
            "project-favicon" => self.icon(icon),
            "tool-output-image" => {
                let (kind, bytes) = picture.ok_or_else(|| self.missing())?;
                let index = self.resource["index"].as_u64().unwrap_or_default() as usize;
                let claim = Claim::ToolOutputImage {
                    thread_id: field("threadId").to_owned(),
                    item_id: field("itemId").to_owned(),
                    index,
                };
                let ending = kind.trim_start_matches("image/");
                let mut granted = Granted::new(claim, format!("image-{}.{ending}", index + 1));
                granted.size = media::dimensions(&bytes);
                Ok(granted)
            }
            _ => Err(crate::rpc::defect("The Rust server does not do this yet.")),
        }
    }

    /// One file named in full. As in the original, that can be any file this user can read, except
    /// the server's own.
    fn whole_path(&self, asked: &str, path: &Path) -> Result<Granted, Value> {
        let path = paths::tidy(path);
        let missing = || {
            self.error(
                "AssetWorkspaceAssetNotFoundError",
                json!({ "checkedPath": asked }),
            )
        };
        if is_network(asked)
            && (self.root.is_empty() || !path.starts_with(paths::tidy(Path::new(self.root))))
        {
            return Err(missing());
        }
        let file = real(&path)
            .filter(|file| !is_internal(self.data_dir, file))
            .ok_or_else(missing)?;
        self.exact(&file)
            .map_err(|error| error.unwrap_or_else(missing))
    }

    /// `Err(None)` when the file is not there.
    fn exact(&self, file: &Path) -> Result<Granted, Option<Value>> {
        let download = self.resource["disposition"] == "attachment";
        let name = name_of(file);
        if !download && media::preview_type(&name).is_none() {
            return Err(Some(
                self.error("AssetPreviewTypeValidationError", Value::Null),
            ));
        }
        let opened = Opened::new(file, None).ok_or(None)?;
        let claim = Claim::MediaFileExact {
            file_path: text(file),
            download: download.then_some(true),
            device: opened.id.0.clone(),
            inode: opened.id.1.clone(),
        };
        let mut granted = Granted::new(claim, name);
        granted.revision = Some(opened.revision());
        granted.size = opened.picture_size();
        Ok(granted)
    }

    fn project_file(&self, root: &Path, asked: &str) -> Result<Granted, Value> {
        let outside = || {
            self.error(
                "AssetWorkspacePathValidationError",
                cause("The path must be inside the project."),
            )
        };
        let relative = match paths::from_client(asked) {
            path if path.is_absolute() => {
                let path = paths::tidy(&path);
                text(path.strip_prefix(root).map_err(|_| outside())?)
            }
            _ => asked.to_owned(),
        };
        let named = paths::below(root, &relative).ok_or_else(outside)?;
        let relative = text(named.strip_prefix(root).map_err(|_| outside())?).replace('\\', "/");
        let wrong_type = || self.error("AssetPreviewTypeValidationError", Value::Null);
        let draft = self.resource["_tag"] == "draft-workspace-file"
            && (self.resource["disposition"] == "attachment"
                || media::preview_type(&relative).is_some_and(media::is_sound_or_video));
        if !draft && !media::is_preview_entry(&relative) {
            return Err(wrong_type());
        }
        let allowed = |file: &PathBuf| file.is_file() && !is_internal(self.data_dir, file);
        let Some(file) = inside(root, &relative).filter(allowed) else {
            // A link out of the project is shown as one file named in full would be.
            let linked = real(&named).filter(allowed).ok_or_else(|| self.missing())?;
            return self
                .exact(&linked)
                .map_err(|error| error.unwrap_or_else(|| self.missing()));
        };
        if draft {
            return self
                .exact(&file)
                .map_err(|error| error.unwrap_or_else(|| self.missing()));
        }
        // The type is that of the file a link leads to.
        if !media::is_preview_entry(&text(&file)) {
            return Err(wrong_type());
        }
        let workspace_root = text(&real(root).ok_or_else(|| self.missing())?);
        let name = name_of(Path::new(&relative));
        let size = Opened::new(&file, None).and_then(|opened| opened.picture_size());
        if !matches!(paths::ending(&relative).as_str(), ".html" | ".htm") {
            let claim = Claim::WorkspaceFileExact {
                workspace_root,
                relative_path: relative,
            };
            let mut granted = Granted::new(claim, name);
            granted.size = size;
            return Ok(granted);
        }
        let base = match relative.rsplit_once('/') {
            Some((folder, _)) => folder.to_owned(),
            None => ".".to_owned(),
        };
        let revision = self.pages.revision(&workspace_root, &relative);
        let claim = Claim::WorkspaceFile {
            workspace_root,
            base_relative_path: base,
            entry_file_name: Some(name.clone()),
        };
        let mut granted = Granted::new(claim, name);
        granted.revision = revision;
        Ok(granted)
    }

    fn attachment(&self, id: &str) -> Result<Granted, Value> {
        let folder = self.data_dir.join("attachments");
        let path = crate::attachments::find(&folder, id)
            .ok_or_else(|| self.error("AssetAttachmentNotFoundError", Value::Null))?;
        let given = |name: &str| self.resource[name].as_str().map(str::to_owned);
        let ending = crate::attachments::parse(id).and_then(|id| id.ending);
        let kind = given("mimeType").unwrap_or_default();
        let kind = kind.split(';').next().unwrap_or_default().trim();
        let is_video = kind.len() > 6
            && kind
                .get(..6)
                .is_some_and(|start| start.eq_ignore_ascii_case("video/"))
            && serve::is_type(kind);
        let shown = ending
            .as_ref()
            .filter(|_| self.resource["disposition"] == "inline")
            .and_then(|ending| media::preview_type(&format!("a.{ending}")));
        let download = ending.is_some() && !is_video && shown.is_none();
        // What the client calls it counts only where it cannot turn the file into a page.
        let mime_type = match shown {
            Some(kind) => Some(kind.to_owned()),
            None if is_video => Some(kind.to_owned()),
            None if download => given("mimeType"),
            None => None,
        };
        let claim = Claim::Attachment {
            attachment_id: id.to_owned(),
            download: download.then_some(true),
            file_name: given("fileName"),
            mime_type,
        };
        let name = given("fileName").unwrap_or_else(|| name_of(&path));
        let mut granted = Granted::new(claim, name);
        if ending.is_none() {
            granted.size = real(&path)
                .and_then(|path| Opened::new(&path, None))
                .and_then(|opened| opened.picture_size());
        }
        Ok(granted)
    }

    fn icon(&self, chosen: Option<&str>) -> Result<Granted, Value> {
        let root = self.folder()?;
        let workspace_root = text(&real(&root).ok_or_else(|| self.missing())?);
        let Some(found) = icon::find(&root, chosen) else {
            let claim = Claim::ProjectFavicon {
                workspace_root,
                relative_path: None,
            };
            // The app knows this name and draws its own picture.
            return Ok(Granted::new(claim, "project-favicon-missing".into()));
        };
        let gone = || self.error("AssetProjectFaviconNotFoundError", Value::Null);
        let own = real(&found.path).filter(|path| !is_internal(self.data_dir, path));
        let path = own.ok_or_else(gone)?;
        if !media::is_image(&text(&path)) {
            return Err(self.error("AssetPreviewTypeValidationError", Value::Null));
        }
        let bytes = std::fs::read(&path).map_err(|_| gone())?;
        let hash = hex(&Sha256::digest(bytes));
        let source = found.relative.clone().unwrap_or_else(|| text(&found.path));
        let claim = match found.relative {
            Some(relative) => Claim::ProjectFavicon {
                workspace_root,
                relative_path: Some(relative),
            },
            None => Claim::ProjectFaviconExternal {
                file_path: text(&path),
            },
        };
        let name = format!("v{hash}-{}", name_of(&found.path));
        let mut granted = Granted::new(claim, name);
        granted.source = Some(source);
        Ok(granted)
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A picture that a tool gave back, from the stored record. Only plain pictures, never SVG.
async fn tool_picture(
    app: &App,
    thread: String,
    item: String,
    index: usize,
) -> Result<Option<(String, Vec<u8>)>, Failure> {
    let item = app
        .db
        .read(move |connection| crate::thread::turn_item(connection, &thread, &item))
        .await?;
    let Some(item) = item else {
        return Ok(None);
    };
    let item: Value = serde_json::from_str(&item)?;
    if item["type"] != "dynamic_tool" {
        return Ok(None);
    }
    Ok(pictures(&item["output"]).into_iter().nth(index))
}

/// How many pictures `pictures` finds in what a tool gave back, without decoding them.
pub fn count_pictures(output: &str) -> usize {
    if !output.contains("\"image/") {
        return 0;
    }
    serde_json::from_str(output).map_or(0, |output| picture_texts(&output).len())
}

fn pictures(output: &Value) -> Vec<(String, Vec<u8>)> {
    let decode = |(kind, data): (String, Option<&str>)| {
        let bytes =
            data.and_then(|data| base64::engine::general_purpose::STANDARD.decode(data).ok());
        (kind, bytes.unwrap_or_default())
    };
    picture_texts(output).into_iter().map(decode).collect()
}

/// The kind of each picture and its Base64 text. One that is too large still counts for the numbers of the others.
fn picture_texts(output: &Value) -> Vec<(String, Option<&str>)> {
    let blocks = match (output, &output["content"]) {
        (Value::Array(blocks), _) | (_, Value::Array(blocks)) => blocks.as_slice(),
        _ => std::slice::from_ref(output),
    };
    fn read(block: &Value) -> Option<(String, Option<&str>)> {
        let (source, file) = (&block["source"], &block["file"]);
        let (kind, data) = if source.is_object() {
            (source["type"] == "base64").then_some(())?;
            (&source["media_type"], &source["data"])
        } else if file.is_object() {
            // What Claude Code says about a picture that it read.
            (&file["type"], &file["base64"])
        } else {
            (&block["mimeType"], &block["data"])
        };
        let kind = kind.as_str()?.to_lowercase();
        let plain = ["image/gif", "image/jpeg", "image/png", "image/webp"];
        (block["type"] == "image" && plain.contains(&kind.as_str())).then_some(())?;
        let data = data.as_str().filter(|data| data.len() <= MAX_IMAGE_TEXT);
        Some((kind, data))
    }
    let found = blocks.iter().filter_map(read).take(8);
    found.collect()
}

async fn load(http: Http) -> Response {
    let path = http.request.uri().path().to_owned();
    let headers = http.request.headers().clone();
    let app = http.app;
    let found = async {
        let (token, name) = path.strip_prefix(PREFIX)?.split_once('/')?;
        let claims: Claims = app.shared::<Signer>().open(token)?;
        if let Claim::ToolOutputImage {
            thread_id,
            item_id,
            index,
        } = claims.claim
        {
            let picture = tool_picture(&app, thread_id, item_id, index).await.ok()??;
            return (!picture.1.is_empty()).then(|| serve::bytes(picture.0, picture.1, &headers));
        }
        let (name, pages) = (serve::decode(name)?, app.shared::<pages::Pages>());
        let data_dir = app.identity.data_dir.clone();
        tokio::task::spawn_blocking(move || {
            let file = resolve(&data_dir, &pages, claims.claim, &name)?;
            Some(serve::file(file, &headers))
        })
        .await
        .ok()?
    };
    found.await.unwrap_or_else(serve::not_found)
}

/// Checks everything again: a link can lead elsewhere since the address was made.
fn resolve(
    data_dir: &Path,
    pages: &pages::Pages,
    claim: Claim,
    asked: &str,
) -> Option<serve::Asset> {
    let allowed = |path: &PathBuf| path.is_file() && !is_internal(data_dir, path);
    let plain = |path: PathBuf, kind: Option<&str>| {
        let opened = Opened::new(&path, None)?;
        Some(serve::Asset::new(path, opened, kind.map(str::to_owned)))
    };
    match claim {
        Claim::Attachment {
            attachment_id,
            download,
            file_name,
            mime_type,
        } => {
            let path = crate::attachments::find(&data_dir.join("attachments"), &attachment_id)?;
            let mut asset = plain(real(&path)?, None)?;
            asset.kind = mime_type;
            asset.download = download == Some(true);
            asset.name = file_name;
            Some(asset)
        }
        Claim::ProjectFavicon {
            workspace_root,
            relative_path,
        } => {
            let path = inside(Path::new(&workspace_root), &relative_path?).filter(allowed)?;
            media::is_image(&text(&path)).then(|| plain(path, None))?
        }
        Claim::ProjectFaviconExternal { file_path } => {
            let path = real(Path::new(&file_path)).filter(allowed)?;
            let same = text(&path) == file_path && media::is_image(&file_path);
            same.then(|| plain(path, None))?
        }
        Claim::MediaFileExact {
            file_path,
            download,
            device,
            inode,
        } => {
            let path = real(Path::new(&file_path)).filter(allowed)?;
            if text(&path) != file_path || asked != name_of(&path) {
                return None;
            }
            let opened = Opened::new(&path, Some((&device, &inode)))?;
            let download = download == Some(true);
            let kind = if download {
                "application/octet-stream"
            } else {
                media::preview_type(asked)?
            };
            let mut asset = serve::Asset::new(path, opened, Some(kind.to_owned()));
            asset.download = download;
            asset.name = download.then(|| asked.to_owned());
            Some(asset)
        }
        Claim::WorkspaceFileExact {
            workspace_root,
            relative_path,
        } => {
            if asked != name_of(Path::new(&relative_path)) {
                return None;
            }
            let path = inside(Path::new(&workspace_root), &relative_path).filter(allowed)?;
            media::is_preview_entry(&text(&path)).then(|| plain(path, None))?
        }
        Claim::WorkspaceFile {
            workspace_root,
            base_relative_path,
            entry_file_name,
        } => {
            if !pages::may_load(asked) {
                return None;
            }
            let root = Path::new(&workspace_root);
            let base = if base_relative_path == "." {
                String::new()
            } else {
                format!("{base_relative_path}/")
            };
            if let Some(entry) = &entry_file_name {
                pages.asked(
                    &workspace_root,
                    &format!("{base}{entry}"),
                    &format!("{base}{asked}"),
                );
            }
            let path = inside(root, &format!("{base}{asked}")).filter(allowed)?;
            // Only the page itself may be a link to elsewhere in the project.
            let folder = real(&root.join(&base))?;
            let below = match path.strip_prefix(&folder) {
                Ok(below) => below,
                Err(_) if entry_file_name.as_deref() == Some(asked) => {
                    path.strip_prefix(real(root)?).ok()?
                }
                Err(_) => return None,
            };
            if !pages::may_load(&text(below)) {
                return None;
            }
            let mut asset = plain(path, None)?;
            asset.page = true;
            Some(asset)
        }
        Claim::ToolOutputImage { .. } => None,
    }
}

#[cfg(test)]
mod tests;
