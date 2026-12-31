//! The page that shows code in an editor and files that the window cannot draw itself. It has nothing of the person
//! in it: the window gives it the text, or the address of a file that is good for a while.

use crate::registry::{Http, Registry};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::MethodFilter;

/// Each file by its name, packed. In the order of their names.
const FILES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/viewer.rs"));

/// Only what is in this program runs, whatever a file has in it.
const POLICY: &str = "default-src 'none'; script-src 'self'; worker-src 'self'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' blob: data:; media-src 'self' blob:; font-src 'self' blob: data:; connect-src 'self' blob: data:; \
    frame-src 'self' blob: data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

pub fn register(registry: &mut Registry) {
    registry.route(MethodFilter::GET, "/viewer/{*path}", None, serve);
}

async fn serve(http: Http) -> Response {
    let path = http.request.uri().path();
    let name = path.strip_prefix("/viewer/").unwrap_or_default();
    let font: Option<&[u8]> = match name {
        "plex.ttf" => Some(include_bytes!(
            "../../rust-ui/assets/fonts/ibm-plex-mono.ttf"
        )),
        "plex-bold.ttf" => Some(include_bytes!(
            "../../rust-ui/assets/fonts/ibm-plex-mono-bold.ttf"
        )),
        "inter.ttf" => Some(include_bytes!("../../rust-ui/assets/inter-latin.ttf")),
        _ => None,
    };
    let headers = [
        (header::CONTENT_TYPE, kind(name)),
        (header::CACHE_CONTROL, "no-cache"),
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
    ];
    if let Some(font) = font {
        return (headers, font).into_response();
    }
    match FILES.binary_search_by_key(&name, |(known, _)| known) {
        Ok(at) => (headers, [(header::CONTENT_ENCODING, "gzip")], FILES[at].1).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn kind(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "ttf" => "font/ttf",
        _ => "text/plain; charset=utf-8",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_and_its_editor_are_in_the_program() {
        assert!(FILES.is_sorted_by_key(|(name, _)| *name));
        for name in [
            "index.html",
            "page.js",
            "page.css",
            "worker.js",
            "LICENSES.txt",
            "vs/loader.js",
        ] {
            assert!(FILES.iter().any(|(known, _)| *known == name), "{name}");
        }
        assert!(FILES.iter().any(|(name, _)| name.ends_with("codicon.ttf")));
        assert_eq!(
            kind("vs/base/worker/workerMain.js"),
            "text/javascript; charset=utf-8"
        );
    }
}
