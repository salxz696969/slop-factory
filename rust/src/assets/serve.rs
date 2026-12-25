//! Sends a file to the browser, in parts when it asks for parts.

use super::{Opened, hex};
use crate::media;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures_util::stream;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

const MAX_PAGE: u64 = 5 * 1024 * 1024;
/// Tells the app how far a page is scrolled. Made from `packages/shared/src/htmlRender.ts`.
const SCROLL: &[u8] = include_bytes!("scroll.txt");

pub struct Asset {
    path: PathBuf,
    opened: Opened,
    pub kind: Option<String>,
    pub download: bool,
    pub name: Option<String>,
    /// Part of a page of a project, which can change while its address stays.
    pub page: bool,
}

impl Asset {
    pub fn new(path: PathBuf, opened: Opened, kind: Option<String>) -> Self {
        Asset {
            path,
            opened,
            kind,
            download: false,
            name: None,
            page: false,
        }
    }
}

pub fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "Not Found").into_response()
}

/// As JavaScript's `encodeURIComponent`.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out += &format!("%{byte:02X}");
        }
    }
    out
}

pub fn decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        out.push(if byte == b'%' {
            let mut digit = || char::from(bytes.next()?).to_digit(16);
            (digit()? * 16 + digit()?) as u8
        } else {
            byte
        });
    }
    String::from_utf8(out).ok()
}

/// Whether a text is only a type such as `video/mp4`, and nothing that could become a header.
pub fn is_type(text: &str) -> bool {
    let good = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_!#$&^.+-".contains(&byte))
    };
    text.split_once('/')
        .is_some_and(|(kind, name)| good(kind) && good(name))
}

/// XML opens as a page of its own, in which scripts could run.
fn is_xml(kind: &str) -> bool {
    kind.ends_with("/xml") || kind.ends_with("+xml") || kind.contains("/xml-")
}

fn disposition(name: Option<&str>) -> String {
    let Some(name) = name else {
        return "attachment".into();
    };
    let clean: String = name
        .chars()
        .map(|character| {
            if character.is_control() || "\"\\".contains(character) {
                '_'
            } else {
                character
            }
        })
        .collect();
    let characters: Vec<char> = clean.chars().collect();
    let simple: String = characters
        .iter()
        .enumerate()
        .map(|(at, character)| {
            let hex = |at: usize| characters.get(at).is_some_and(char::is_ascii_hexdigit);
            let escape = *character == '%' && hex(at + 1) && hex(at + 2);
            if (' '..='~').contains(character) && !escape {
                *character
            } else {
                '_'
            }
        })
        .collect();
    if simple == clean {
        return format!("attachment; filename=\"{simple}\"");
    }
    let mut full = encode(&clean);
    for sign in ['\'', '(', ')', '*'] {
        full = full.replace(sign, &format!("%{:02X}", sign as u32));
    }
    format!("attachment; filename=\"{simple}\"; filename*=UTF-8''{full}")
}

pub fn set(headers: &mut HeaderMap, name: header::HeaderName, value: &str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        headers.insert(name, value);
    }
}

fn headers_of(asset: &Asset) -> (HeaderMap, String) {
    let mut headers = HeaderMap::new();
    set(&mut headers, header::CACHE_CONTROL, "private, max-age=3600");
    set(&mut headers, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    // The address itself is the permission. A page in its closed frame needs this for its fonts.
    set(&mut headers, header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
    let claimed = asset.kind.as_deref().map(|kind| {
        kind.split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_lowercase()
    });
    let claimed = claimed.filter(|kind| is_type(kind));
    let kind = if asset.download {
        set(
            &mut headers,
            header::CONTENT_DISPOSITION,
            &disposition(asset.name.as_deref()),
        );
        set(
            &mut headers,
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        );
        claimed
            .filter(|kind| kind != "text/html" && !is_xml(kind))
            .unwrap_or_else(|| "application/octet-stream".into())
    } else {
        let own = || media::served_type(&asset.path.to_string_lossy()).to_owned();
        let kind = claimed.unwrap_or_else(own);
        if kind == "text/html" {
            // A closed frame: the page's scripts run, but reach neither the app nor its sign-in.
            let policy = "sandbox allow-scripts allow-forms allow-popups allow-downloads";
            set(&mut headers, header::CONTENT_SECURITY_POLICY, policy);
            "text/html; charset=utf-8".into()
        } else {
            if is_xml(&kind) {
                let policy = "default-src 'none'; style-src 'unsafe-inline'; sandbox";
                set(&mut headers, header::CONTENT_SECURITY_POLICY, policy);
            }
            kind
        }
    };
    set(&mut headers, header::CONTENT_TYPE, &kind);
    (headers, kind)
}

/// Whether the browser already has this version.
pub fn has(request: &HeaderMap, tag: &str) -> bool {
    let bare = tag.trim_start_matches("W/");
    let held = request
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok());
    held.is_some_and(|held| {
        held.trim() == "*"
            || held
                .split(',')
                .any(|held| held.trim().trim_start_matches("W/") == bare)
    })
}

/// The part a request asks for. `Err` when the file does not have it.
fn range(request: &HeaderMap, size: u64) -> Result<Option<(u64, u64)>, ()> {
    // Whether the rest still fits cannot be said here, and the whole file is always right.
    if request.contains_key(header::IF_RANGE) {
        return Ok(None);
    }
    let read = || {
        let text = request.get(header::RANGE)?.to_str().ok()?.trim();
        let (first, last) = text
            .get(..6)
            .filter(|start| start.eq_ignore_ascii_case("bytes="))
            .and_then(|_| text[6..].split_once('-'))?;
        let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        (digits(first) && digits(last)).then_some((first, last))
    };
    let Some((first, last)) = read() else {
        return Ok(None);
    };
    let number = |text: &str| text.parse::<u64>().unwrap_or(u64::MAX);
    match (first, last) {
        ("", "") => Ok(None),
        ("", last) => match number(last) {
            0 => Err(()),
            _ if size == 0 => Err(()),
            last => Ok(Some((size - last.min(size), size - 1))),
        },
        (first, last) => {
            let first = number(first);
            let last = if last.is_empty() {
                u64::MAX
            } else {
                number(last)
            };
            if last < first {
                Ok(None)
            } else if first >= size {
                Err(())
            } else {
                Ok(Some((first, last.min(size - 1))))
            }
        }
    }
}

fn respond(status: StatusCode, headers: HeaderMap, body: Body) -> Response {
    let mut response = (status, body).into_response();
    response.headers_mut().extend(headers);
    response
}

/// Bytes with a tag made from what they are.
fn hashed(mut headers: HeaderMap, bytes: Vec<u8>, prefix: &str, request: &HeaderMap) -> Response {
    // A page goes out whole, because its address and size stay while it changes.
    let whole = headers
        .get(header::CONTENT_TYPE)
        .is_some_and(|kind| kind.as_bytes().starts_with(b"text/html"));
    let tag = format!("W/\"{prefix}-{}\"", &hex(&Sha256::digest(&bytes))[..32]);
    set(&mut headers, header::ETAG, &tag);
    if has(request, &tag) {
        return respond(StatusCode::NOT_MODIFIED, headers, Body::empty());
    }
    if whole {
        return respond(StatusCode::OK, headers, bytes.into());
    }
    set(&mut headers, header::ACCEPT_RANGES, "bytes");
    let size = bytes.len() as u64;
    match range(request, size) {
        Err(()) => {
            set(
                &mut headers,
                header::CONTENT_RANGE,
                &format!("bytes */{size}"),
            );
            respond(StatusCode::RANGE_NOT_SATISFIABLE, headers, Body::empty())
        }
        Ok(Some((first, last))) => {
            set(
                &mut headers,
                header::CONTENT_RANGE,
                &format!("bytes {first}-{last}/{size}"),
            );
            let part = Bytes::from(bytes).slice(first as usize..=last as usize);
            respond(StatusCode::PARTIAL_CONTENT, headers, part.into())
        }
        Ok(None) => respond(StatusCode::OK, headers, bytes.into()),
    }
}

pub fn bytes(kind: String, bytes: Vec<u8>, request: &HeaderMap) -> Response {
    let mut headers = HeaderMap::new();
    set(&mut headers, header::CACHE_CONTROL, "private, max-age=3600");
    set(&mut headers, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(&mut headers, header::CONTENT_TYPE, &kind);
    hashed(headers, bytes, "b", request)
}

pub fn file(mut asset: Asset, request: &HeaderMap) -> Response {
    let (mut headers, kind) = headers_of(&asset);
    let size = asset.opened.info.len();
    let moving = media::is_sound_or_video(&kind);
    if asset.page {
        set(&mut headers, header::CACHE_CONTROL, "private, no-cache");
        if !moving && size <= MAX_PAGE {
            let mut bytes = Vec::with_capacity(size as usize + SCROLL.len());
            let read = (&mut asset.opened.file)
                .take(MAX_PAGE)
                .read_to_end(&mut bytes);
            if read.is_err() {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
            if kind.starts_with("text/html") {
                bytes.extend_from_slice(SCROLL);
            }
            return hashed(headers, bytes, "fp", request);
        }
    } else if moving && asset.kind.is_some() {
        set(&mut headers, header::CACHE_CONTROL, "private, no-store");
    } else {
        let changed = asset.opened.info.modified().ok();
        let changed = changed.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
        if let Some(changed) = changed {
            let tag = format!("W/\"{size:x}-{:x}\"", changed.as_millis());
            set(&mut headers, header::ETAG, &tag);
            if has(request, &tag) {
                return respond(StatusCode::NOT_MODIFIED, headers, Body::empty());
            }
        }
    }
    set(&mut headers, header::ACCEPT_RANGES, "bytes");
    let (status, first, length) = match range(request, size) {
        Err(()) => {
            set(
                &mut headers,
                header::CONTENT_RANGE,
                &format!("bytes */{size}"),
            );
            return respond(StatusCode::RANGE_NOT_SATISFIABLE, headers, Body::empty());
        }
        Ok(Some((first, last))) => {
            set(
                &mut headers,
                header::CONTENT_RANGE,
                &format!("bytes {first}-{last}/{size}"),
            );
            (StatusCode::PARTIAL_CONTENT, first, last - first + 1)
        }
        Ok(None) => (StatusCode::OK, 0, size),
    };
    set(&mut headers, header::CONTENT_LENGTH, &length.to_string());
    let file = tokio::fs::File::from_std(asset.opened.file);
    let parts = stream::unfold(
        (file, Some(first), length),
        async |(mut file, seek, left)| {
            if left == 0 {
                return None;
            }
            let mut part = vec![0; left.min(64 * 1024) as usize];
            let read = async {
                if let Some(first) = seek {
                    file.seek(std::io::SeekFrom::Start(first)).await?;
                }
                file.read(&mut part).await
            };
            match read.await {
                // The file became shorter: end with an error, so nobody takes this for the whole.
                Ok(0) => {
                    let short = std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
                    Some((Err(short), (file, None, 0)))
                }
                Ok(count) => {
                    part.truncate(count);
                    Some((Ok(Bytes::from(part)), (file, None, left - count as u64)))
                }
                Err(error) => Some((Err(error), (file, None, 0))),
            }
        },
    );
    respond(status, headers, Body::from_stream(parts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ranges_as_the_original_does() {
        let part = |text: &str, size| {
            let mut request = HeaderMap::new();
            request.insert(header::RANGE, text.parse().unwrap());
            range(&request, size)
        };
        assert_eq!(part("bytes=0-3", 10), Ok(Some((0, 3))));
        assert_eq!(part("Bytes=4-", 10), Ok(Some((4, 9))));
        assert_eq!(part("bytes=-3", 10), Ok(Some((7, 9))));
        assert_eq!(part("bytes=-30", 10), Ok(Some((0, 9))));
        assert_eq!(part("bytes=2-99999999999999999999", 10), Ok(Some((2, 9))));
        for whole in [
            "bytes=-",
            "bytes=5-2",
            "bytes=0-1,3-4",
            "items=0-1",
            "bytes=+1-2",
        ] {
            assert_eq!(part(whole, 10), Ok(None), "{whole}");
        }
        for wrong in ["bytes=10-", "bytes=-0"] {
            assert_eq!(part(wrong, 10), Err(()), "{wrong}");
        }
        assert_eq!(part("bytes=0-", 0), Err(()));
    }

    #[test]
    fn names_survive_the_header() {
        assert_eq!(disposition(None), "attachment");
        assert_eq!(
            disposition(Some("a b.txt")),
            "attachment; filename=\"a b.txt\""
        );
        assert_eq!(
            disposition(Some("é\"\r\n%41('.txt")),
            "attachment; filename=\"____ 41('.txt\"; filename*=UTF-8''%C3%A9___%2541%28%27.txt"
                .replace(" 41", "_41")
        );
        assert_eq!(decode("a%20b%C3%A9").as_deref(), Some("a bé"));
        assert_eq!(decode("%zz"), None);
        assert_eq!(decode("%C3"), None);
        assert!(is_type("video/mp4") && !is_type("video/mp4\r\nx") && !is_type("video/"));
    }
}
