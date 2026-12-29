//! The picture of a project: the one its owner chose, or one that its files have.

use crate::media::is_image;
use crate::paths::{below, is_network};
use std::io::Read;
use std::path::{Path, PathBuf};

const USUAL: [&str; 24] = [
    "favicon.svg",
    "favicon.ico",
    "favicon.png",
    "public/favicon.svg",
    "public/favicon.ico",
    "public/favicon.png",
    "web/public/favicon.svg",
    "web/public/favicon.ico",
    "web/public/favicon.png",
    "app/favicon.ico",
    "app/favicon.png",
    "app/icon.svg",
    "app/icon.png",
    "app/icon.ico",
    "src/favicon.ico",
    "src/favicon.svg",
    "src/app/favicon.ico",
    "src/app/icon.svg",
    "src/app/icon.png",
    "assets/icon.svg",
    "assets/icon.png",
    "assets/logo.svg",
    "assets/logo.png",
    ".idea/icon.svg",
];
const LAST: [&str; 5] = [
    "web/favicon.png",
    "static/favicon.svg",
    "static/favicon.ico",
    "static/favicon.png",
    "src/lib/assets/favicon.svg",
];
const SOURCES: [&str; 8] = [
    "index.html",
    "public/index.html",
    "app/routes/__root.tsx",
    "src/routes/__root.tsx",
    "app/root.tsx",
    "src/root.tsx",
    "src/index.html",
    "web/index.html",
];
const READ: u64 = 128 * 1024;

pub struct Icon {
    pub path: PathBuf,
    /// Its place in the project, or nothing for a picture from elsewhere.
    pub relative: Option<String>,
}

pub fn find(root: &Path, chosen: Option<&str>) -> Option<Icon> {
    let in_project = |relative: &str| {
        let path = below(root, relative)?;
        path.is_file().then(|| Icon {
            path,
            relative: Some(relative.to_owned()),
        })
    };
    if let Some(chosen) = chosen {
        let path = Path::new(chosen);
        if path.is_absolute() && !is_network(chosen) && path.is_file() {
            return Some(Icon {
                path: path.to_owned(),
                relative: None,
            });
        }
        if let Some(icon) = in_project(chosen) {
            return Some(icon);
        }
    }
    let project_file = std::fs::read(root.join("slop.json"))
        .or_else(|_| std::fs::read(root.join("t3.json")))
        .unwrap_or_default();
    let project_file: serde_json::Value = serde_json::from_slice(&project_file).unwrap_or_default();
    if let Some(icon) = project_file["iconPath"].as_str().and_then(in_project) {
        return Some(icon);
    }
    USUAL
        .iter()
        .find_map(|name| in_project(name))
        .or_else(|| {
            SOURCES.iter().find_map(|source| {
                let mut text = Vec::new();
                let file = std::fs::File::open(below(root, source)?).ok()?;
                file.take(READ).read_to_end(&mut text).ok()?;
                let named = named_in(&String::from_utf8_lossy(&text));
                named.iter().find_map(|address| {
                    places(address, source)
                        .iter()
                        .find_map(|place| in_project(place))
                })
            })
        })
        .or_else(|| LAST.iter().find_map(|name| in_project(name)))
        .filter(|icon| is_image(&icon.path.to_string_lossy()))
}

/// The addresses of icons in a page: `<link rel="icon" href="…">`, or the same as an object.
fn named_in(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    for part in source.split("<link").skip(1) {
        let tag = part.split('>').next().unwrap_or_default();
        found.extend(address_in(tag, '='));
    }
    for part in source.split('}') {
        found.extend(address_in(part, ':'));
    }
    found
}

fn address_in(text: &str, sign: char) -> Option<String> {
    let value = |name: &str| {
        text.match_indices(name).find_map(|(at, _)| {
            let before = text[..at].chars().next_back();
            if before.is_some_and(|character| character.is_alphanumeric() || character == '-') {
                return None;
            }
            let rest = text[at + name.len()..].trim_start_matches(['"', '\'']);
            let rest = rest.trim_start().strip_prefix(sign)?.trim_start();
            let quote = rest
                .chars()
                .next()
                .filter(|first| matches!(first, '"' | '\''))?;
            rest[1..].split(quote).next()
        })
    };
    let is_icon = value("rel")?.split_whitespace().any(|word| word == "icon");
    let address = value("href")?.split(['?', '#']).next()?.trim();
    (is_icon && !address.is_empty()).then(|| address.to_owned())
}

fn places(address: &str, source: &str) -> Vec<String> {
    let elsewhere = address.starts_with("//")
        || address
            .split('/')
            .next()
            .is_some_and(|start| start.contains(':'));
    if elsewhere {
        return Vec::new();
    }
    let clean = address.trim_start_matches('/');
    let clean = super::serve::decode(clean).unwrap_or_else(|| clean.to_owned());
    let mut places = vec![format!("public/{clean}"), clean.clone()];
    if let Some((folder, _)) = source.rsplit_once('/')
        && source.ends_with(".html")
    {
        let public = if address.starts_with('/') {
            "public/"
        } else {
            ""
        };
        places.push(format!("{folder}/{public}{clean}"));
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_icon_of_a_page() {
        let page =
            r#"<link rel="stylesheet" href="a.css"><link href='/i.svg?v=1' rel="shortcut icon">"#;
        assert_eq!(named_in(page), ["/i.svg"]);
        let route =
            r#"links: () => [{ rel: "icon", href: "/a%20b.png" }, { rel: "x", href: "/c" }]"#;
        assert_eq!(named_in(route), ["/a%20b.png"]);
        assert_eq!(
            places("/a%20b.png", "src/index.html"),
            ["public/a b.png", "a b.png", "src/public/a b.png"]
        );
        assert!(places("https://example.com/a.png", "index.html").is_empty());
        assert!(places("data:image/png;base64,xx", "index.html").is_empty());
    }
}
