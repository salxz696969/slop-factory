//! What a file is, by its ending and first bytes.

use crate::paths::ending;

const TYPES: [(&str, &str); 55] = [
    (".apng", "image/apng"),
    (".avif", "image/avif"),
    (".bmp", "image/bmp"),
    (".heic", "image/heic"),
    (".heif", "image/heif"),
    (".gif", "image/gif"),
    (".ico", "image/x-icon"),
    (".jfif", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".jpg", "image/jpeg"),
    (".png", "image/png"),
    (".svg", "image/svg+xml"),
    (".tif", "image/tiff"),
    (".tiff", "image/tiff"),
    (".webp", "image/webp"),
    (".avi", "video/x-msvideo"),
    (".m2t", "video/mp2t"),
    (".m2ts", "video/mp2t"),
    (".m4v", "video/mp4"),
    (".mkv", "video/x-matroska"),
    (".mov", "video/quicktime"),
    (".mp4", "video/mp4"),
    (".ogv", "video/ogg"),
    (".webm", "video/webm"),
    (".mp3", "audio/mpeg"),
    (".wav", "audio/wav"),
    (".ogg", "audio/ogg"),
    (".oga", "audio/ogg"),
    (".flac", "audio/flac"),
    (".aac", "audio/aac"),
    (".m4a", "audio/mp4"),
    (".opus", "audio/ogg"),
    (".aiff", "audio/aiff"),
    (".weba", "audio/webm"),
    (".htm", "text/html"),
    (".html", "text/html"),
    (".pdf", "application/pdf"),
    (".ttf", "font/ttf"),
    (".otf", "font/otf"),
    (".woff", "font/woff"),
    (".woff2", "font/woff2"),
    (".zip", "application/zip"),
    (".jar", "application/java-archive"),
    (".tar", "application/x-tar"),
    (".gz", "application/gzip"),
    (".tgz", "application/gzip"),
    (".dmg", "application/x-apple-diskimage"),
    (".sqlite", "application/vnd.sqlite3"),
    (".sqlite3", "application/vnd.sqlite3"),
    (".db", "application/vnd.sqlite3"),
    (".epub", "application/epub+zip"),
    (".rtf", "application/rtf"),
    (".ipynb", "application/x-ipynb+json"),
    // The rest of the office files, in two rows below.
    (".odt", "application/vnd.oasis.opendocument.text"),
    (".odp", "application/vnd.oasis.opendocument.presentation"),
];
const OFFICE: [(&str, &str); 4] = [
    (
        ".docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    (
        ".xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    (
        ".pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    (".ods", "application/vnd.oasis.opendocument.spreadsheet"),
];

/// The type of a file that the app can show, or nothing for code and unknown files.
pub fn preview_type(name: &str) -> Option<&'static str> {
    let ending = ending(name);
    let found = TYPES
        .iter()
        .chain(&OFFICE)
        .find(|(known, _)| *known == ending);
    found.map(|(_, kind)| *kind)
}

/// Whether a project's file opens in the viewer by address. Sound and video have a way of their own.
pub fn is_preview_entry(name: &str) -> bool {
    preview_type(name).is_some_and(|kind| !is_sound_or_video(kind))
}

pub fn is_sound_or_video(kind: &str) -> bool {
    kind.starts_with("audio/") || kind.starts_with("video/")
}

pub fn is_image(name: &str) -> bool {
    preview_type(name).is_some_and(|kind| kind.starts_with("image/"))
}

/// The type a page's own files are sent with.
pub fn served_type(name: &str) -> &'static str {
    preview_type(name).unwrap_or(match ending(name).as_str() {
        ".css" => "text/css",
        ".js" | ".mjs" => "text/javascript",
        ".json" => "application/json",
        ".md" => "text/markdown",
        ".txt" => "text/plain",
        ".xml" => "text/xml",
        _ => "application/octet-stream",
    })
}

/// The type of a file without an ending, from its first bytes: a picture, or a script by the program
/// that its first line names.
pub fn type_of_start(bytes: &[u8]) -> Option<&'static str> {
    let starts: [(&[u8], &str); 8] = [
        (b"\x89PNG\r\n\x1a\n", "image/png"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"GIF87a", "image/gif"),
        (b"GIF89a", "image/gif"),
        (b"PK\x03\x04", "application/zip"),
        (b"PK\x05\x06", "application/zip"),
        (b"%PDF-", "application/pdf"),
        (b"SQLite format 3\0", "application/vnd.sqlite3"),
    ];
    if let Some((_, kind)) = starts.iter().find(|(start, _)| bytes.starts_with(start)) {
        return Some(kind);
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return Some("image/webp");
    }
    let text = String::from_utf8_lossy(bytes);
    let mut words = text.lines().next()?.strip_prefix("#!")?.split_whitespace();
    let mut program = words.next()?.rsplit('/').next()?;
    if program == "env" {
        // `env` starts the first word that is neither an option nor a variable.
        let own = |word: &&str| !word.starts_with('-') && !word.contains('=');
        program = words.find(own)?.rsplit('/').next()?;
    }
    let name = program.trim_end_matches(|sign: char| sign.is_ascii_digit() || sign == '.');
    match name {
        "python" => Some("text/x-python"),
        "node" | "nodejs" => Some("text/javascript"),
        "ruby" => Some("text/x-ruby"),
        "sh" | "bash" | "zsh" | "fish" | "ash" | "dash" | "ksh" | "mksh" => {
            Some("text/x-shellscript")
        }
        _ => None,
    }
}

/// Width and height from the start of a PNG, GIF, WebP or JPEG, as it is shown: a photo can say
/// that it must be turned.
pub fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let found = png(bytes)
        .or_else(|| gif(bytes))
        .or_else(|| webp(bytes))
        .or_else(|| jpeg(bytes));
    found.filter(|(width, height)| *width > 0 && *height > 0)
}

fn number(bytes: &[u8], at: usize, size: usize, little: bool) -> Option<u32> {
    let part = bytes.get(at..at.checked_add(size)?)?;
    let add = |sum: u32, byte: &u8| sum << 8 | u32::from(*byte);
    Some(if little {
        part.iter().rev().fold(0, add)
    } else {
        part.iter().fold(0, add)
    })
}

fn png(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"\x89PNG") || bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let size = (number(bytes, 16, 4, false)?, number(bytes, 20, 4, false)?);
    let mut at = 8;
    while let Some(length) = number(bytes, at, 4, false) {
        let end = at + 12 + length as usize;
        match bytes.get(at + 4..at + 8) {
            Some(b"eXIf") if end <= bytes.len() && is_turned(&bytes[at + 8..end - 4]) => {
                return Some((size.1, size.0));
            }
            Some(b"IDAT" | b"eXIf") | None => break,
            _ => at = end,
        }
    }
    Some(size)
}

fn gif(bytes: &[u8]) -> Option<(u32, u32)> {
    bytes.starts_with(b"GIF8").then_some(())?;
    Some((number(bytes, 6, 2, true)?, number(bytes, 8, 2, true)?))
}

fn webp(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    match bytes.get(12..16)? {
        b"VP8 " => Some((
            number(bytes, 26, 2, true)? & 0x3fff,
            number(bytes, 28, 2, true)? & 0x3fff,
        )),
        b"VP8L" => {
            let packed = number(bytes, 21, 4, true)?;
            Some(((packed & 0x3fff) + 1, (packed >> 14 & 0x3fff) + 1))
        }
        b"VP8X" => Some((
            number(bytes, 24, 3, true)? + 1,
            number(bytes, 27, 3, true)? + 1,
        )),
        _ => None,
    }
}

fn jpeg(bytes: &[u8]) -> Option<(u32, u32)> {
    bytes.starts_with(&[0xff, 0xd8]).then_some(())?;
    let (mut at, mut turned, mut size) = (2, false, None);
    while bytes.len() >= at + 9 && bytes[at] == 0xff {
        let marker = bytes[at + 1];
        match marker {
            0xff => {
                at += 1;
                continue;
            }
            0xd9 | 0xda => break,
            0x01 | 0xd0..=0xd7 => {
                at += 2;
                continue;
            }
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) && size.is_none() => {
                size = number(bytes, at + 7, 2, false).zip(number(bytes, at + 5, 2, false));
            }
            _ => {}
        }
        let end = at + 2 + number(bytes, at + 2, 2, false)? as usize;
        if marker == 0xe1 {
            let part = &bytes[at + 4..end.clamp(at + 4, bytes.len())];
            turned |= part.starts_with(b"Exif") && part.len() >= 14 && is_turned(&part[6..]);
        }
        if end < at + 4 || (turned && size.is_some()) {
            break;
        }
        at = end;
    }
    size.map(|(width, height)| {
        if turned {
            (height, width)
        } else {
            (width, height)
        }
    })
}

/// Whether the camera's notes say that width and height change places.
fn is_turned(notes: &[u8]) -> bool {
    let little = notes.starts_with(b"II");
    if !little && !notes.starts_with(b"MM") {
        return false;
    }
    let read = || {
        let start = number(notes, 4, 4, little)? as usize;
        for entry in 0..number(notes, start, 2, little)? as usize {
            let at = start + 2 + entry * 12;
            if number(notes, at, 2, little)? == 0x0112 {
                return number(notes, at + 8, 2, little);
            }
        }
        None
    };
    matches!(read(), Some(5..=8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_the_viewer_can_open() {
        assert_eq!(preview_type("a/B.PNG"), Some("image/png"));
        assert_eq!(preview_type("a.png/b"), None);
        assert_eq!(preview_type("a.rs"), None);
        assert!(is_preview_entry("x.pdf") && is_preview_entry("x.docx"));
        assert!(!is_preview_entry("x.mp4") && !is_preview_entry("x.ts"));
    }

    #[test]
    fn knows_scripts_by_their_first_line() {
        assert_eq!(
            type_of_start(b"#!/bin/bash\necho"),
            Some("text/x-shellscript")
        );
        let python = b"#!/usr/bin/env -S A=b python3.12 -u\r\nx";
        assert_eq!(type_of_start(python), Some("text/x-python"));
        assert_eq!(type_of_start(b"#!/usr/bin/perl"), None);
        assert_eq!(type_of_start(b"%PDF-1.4"), Some("application/pdf"));
        assert_eq!(type_of_start(b""), None);
    }

    #[test]
    fn reads_the_size_of_pictures() {
        let mut png =
            b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x03\0\0\0\x07\x08\x06\0\0\0cccc".to_vec();
        assert_eq!(dimensions(&png), Some((3, 7)));
        let notes = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0";
        png.extend((notes.len() as u32).to_be_bytes());
        png.extend(b"eXIf");
        png.extend(notes);
        png.extend(b"cccc");
        assert_eq!(dimensions(&png), Some((7, 3)));
        assert_eq!(dimensions(b"GIF89a\x02\x01\x04\0"), Some((258, 4)));
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1, 0, 30];
        jpeg.extend(b"Exif\0\0");
        jpeg.extend(notes);
        jpeg.extend([0xff, 0xc0, 0, 11, 8, 0, 5, 0, 9, 1, 0, 0, 0]);
        assert_eq!(dimensions(&jpeg), Some((5, 9)));
        for broken in [
            &png[..20],
            &jpeg[..7],
            b"",
            b"RIFF1234WEBP",
            b"\xff\xd8\xff\xc0\0\0",
        ] {
            assert_eq!(dimensions(broken), None);
        }
    }
}
