//! Public app files. Thread data and actions still go through the authenticated server.

use crate::registry::{Http, Registry};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::MethodFilter;
use std::collections::BTreeMap;
use std::sync::Mutex;

const PAGE: &[u8] = include_bytes!("../phone/index.html");
const GEMINI: &str = concat!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-14 -14 324 326">"#,
    include_str!("../../rust-ui/assets/gemini-body.svg"),
    "</svg>",
);
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' blob:; media-src 'self' blob:; font-src 'self'; connect-src 'self'; manifest-src 'self'; \
    base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

type Update = Box<dyn Fn(bool) -> serde_json::Value + Send + Sync>;
static UPDATE: std::sync::OnceLock<Update> = std::sync::OnceLock::new();
static BAR_COLORS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

static LOOK: Mutex<serde_json::Value> = Mutex::new(serde_json::Value::Null);

/// The phone wears what is chosen in the window.
pub fn provide_look(look: serde_json::Value) {
    *LOOK.lock().unwrap() = look;
}

/// Picture and emoji bar colors are window preferences, absent from the project snapshot.
pub fn provide_bar_colors(colors: &BTreeMap<String, String>) {
    BAR_COLORS.lock().unwrap().clone_from(colors);
}

pub fn provide_update(update: impl Fn(bool) -> serde_json::Value + Send + Sync + 'static) {
    let _ = UPDATE.set(Box::new(update));
}

pub fn register(registry: &mut Registry) {
    registry.method("slop.barColors", "orchestration:read", |_| async move {
        Ok(Ok(serde_json::to_string(&*BAR_COLORS.lock().unwrap())?))
    });
    registry.method("slop.look", "orchestration:read", |_| async move {
        Ok(Ok(LOOK.lock().unwrap().to_string()))
    });
    registry.method("slop.update", "orchestration:operate", |call| async move {
        let Some(update) = UPDATE.get() else {
            return Ok(Ok(serde_json::json!({"available": false}).to_string()));
        };
        Ok(Ok(update(call.payload["start"] == true).to_string()))
    });
    for path in ["/", "/pair", "/sw.js", "/phone/{file}"] {
        registry.route(MethodFilter::GET, path, None, serve);
    }
}

async fn serve(http: Http) -> Response {
    let (kind, bytes): (&str, &[u8]) = match http.request.uri().path() {
        "/" | "/pair" => ("text/html; charset=utf-8", PAGE),
        "/sw.js" => ("text/javascript", include_bytes!("../phone/sw.js")),
        "/phone/gemini.svg" => ("image/svg+xml", GEMINI.as_bytes()),
        "/phone/app.js" => ("text/javascript", include_bytes!("../phone/app.js")),
        "/phone/dialog.js" => ("text/javascript", include_bytes!("../phone/dialog.js")),
        "/phone/gestures.js" => ("text/javascript", include_bytes!("../phone/gestures.js")),
        "/phone/icons.js" => ("text/javascript", include_bytes!("../phone/icons.js")),
        "/phone/model.js" => ("text/javascript", include_bytes!("../phone/model.js")),
        "/phone/look.js" => ("text/javascript", include_bytes!("../phone/look.js")),
        "/phone/sloppy.js" => ("text/javascript", include_bytes!("../phone/sloppy.js")),
        "/phone/net.js" => ("text/javascript", include_bytes!("../phone/net.js")),
        "/phone/writing.js" => ("text/javascript", include_bytes!("../phone/writing.js")),
        "/phone/words.js" => ("text/javascript", include_bytes!("../phone/words.js")),
        "/phone/style.css" => ("text/css", include_bytes!("../phone/style.css")),
        "/phone/app.webmanifest" => (
            "application/manifest+json",
            include_bytes!("../phone/app.webmanifest"),
        ),
        "/phone/inter.ttf" => (
            "font/ttf",
            include_bytes!("../../rust-ui/assets/inter-latin.ttf"),
        ),
        "/phone/brands.ttf" => (
            "font/ttf",
            include_bytes!("../../rust-ui/assets/brands.ttf"),
        ),
        "/phone/lucide.ttf" => (
            "font/ttf",
            include_bytes!("../../rust-ui/assets/lucide.ttf"),
        ),
        "/phone/lucide-names.txt" => (
            "text/plain; charset=utf-8",
            include_bytes!("../../rust-ui/assets/lucide-names.txt"),
        ),
        "/phone/icon-180.png" => (
            "image/png",
            include_bytes!("../../assets/prod/slop-black-web-apple-touch-180.png"),
        ),
        "/phone/icon-192.png" => (
            "image/png",
            include_bytes!("../../assets/prod/slop-black-web-icon-192x192.png"),
        ),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "no-cache"),
            (header::CONTENT_SECURITY_POLICY, POLICY),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        bytes,
    )
        .into_response()
}
