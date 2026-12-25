//! The built web app (`apps/web/dist`), served from the same address as the server itself, so that
//! the page needs no other origin and signs in with the cookie.

use crate::assets::serve::{self, set};
use crate::media;
use axum::body::Body;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use std::path::{Component, Path, PathBuf};

/// The file for an address, or `None` when the address leaves the folder.
fn file(folder: &Path, address: &str) -> Option<PathBuf> {
    let path = serve::decode(address.trim_start_matches('/'))?;
    // On Windows `C:x` and `a:stream` are paths with a meaning of their own.
    if path.contains([':', '\\', '\0']) {
        return None;
    }
    let path = Path::new(&path);
    path.components()
        .all(|part| matches!(part, Component::Normal(_)))
        .then(|| folder.join(path))
}

/// Reads a file that is really in the folder, and not behind a link that leads out of it.
async fn read_inside(folder: &Path, path: &Path) -> std::io::Result<Vec<u8>> {
    let (folder, path) = (
        tokio::fs::canonicalize(folder).await?,
        tokio::fs::canonicalize(path).await?,
    );
    if !path.starts_with(folder) {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    tokio::fs::read(path).await
}

pub async fn page(folder: &Path, method: &Method, address: &str, headers: &HeaderMap) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let Some(path) = file(folder, address) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // Every address without a file is a page of the app, which reads the address itself.
    let named = path.extension().is_some();
    let (name, content) = match read_inside(folder, &path).await {
        Ok(content) => (address, content),
        Err(_) if !named => match tokio::fs::read(folder.join("index.html")).await {
            Ok(content) => ("index.html", content),
            Err(_) => return StatusCode::NOT_FOUND.into_response(),
        },
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };
    let kind = match Path::new(name).extension().and_then(|end| end.to_str()) {
        Some("webmanifest") => "application/manifest+json",
        Some("wasm") => "application/wasm",
        Some("html") => "text/html; charset=utf-8",
        _ => media::served_type(name),
    };
    let tag = format!("\"{}\"", crate::assets::hex(&crate::hash(&content)[..16]));
    let mut response = if serve::has(headers, &tag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else if method == Method::HEAD {
        Body::empty().into_response()
    } else {
        content.into_response()
    };
    let out = response.headers_mut();
    set(out, header::CONTENT_TYPE, kind);
    set(out, header::ETAG, &tag);
    set(out, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(
        out,
        header::CONTENT_SECURITY_POLICY,
        "frame-ancestors 'none'",
    );
    // Vite puts a hash in the name of everything in `assets`, so those files never change.
    let fixed = address.starts_with("/assets/");
    let cache = if fixed {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    set(out, header::CACHE_CONTROL, cache);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pages_and_files_but_nothing_outside() {
        let folder = std::env::temp_dir().join(format!("slop-web-{}", crate::time::uuid()));
        std::fs::create_dir_all(folder.join("assets")).unwrap();
        std::fs::write(folder.join("index.html"), "app").unwrap();
        std::fs::write(folder.join("assets/a-1.js"), "code").unwrap();
        let none = HeaderMap::new();
        let get = async |address: &str| page(&folder, &Method::GET, address, &none).await;
        for (address, status, kind) in [
            ("/", 200, "text/html; charset=utf-8"),
            ("/env/thread", 200, "text/html; charset=utf-8"),
            ("/assets/a-1.js", 200, "text/javascript"),
        ] {
            let answer = get(address).await;
            assert_eq!(answer.status(), status, "{address}");
            assert_eq!(answer.headers()[header::CONTENT_TYPE], kind);
        }
        for address in ["/assets/b.js", "/../x", "/%2e%2e/x", "/C:/x", "/a%5c..%5cx"] {
            assert_eq!(get(address).await.status(), 404, "{address}");
        }
        #[cfg(unix)]
        {
            let outside = folder.with_extension("outside");
            std::fs::create_dir_all(&outside).unwrap();
            std::fs::write(outside.join("secret.txt"), "secret").unwrap();
            std::os::unix::fs::symlink(&outside, folder.join("link")).unwrap();
            assert_eq!(get("/link/secret.txt").await.status(), 404);
            std::fs::remove_dir_all(outside).unwrap();
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
