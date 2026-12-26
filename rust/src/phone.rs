//! The sign-in of the T3 Code phone app. It trades the code of a pairing link for a token that it
//! sends with every request, and takes a ticket for its socket, which cannot send the token.
//! The server still listens on this computer only: Tailscale brings the phone here.

use crate::assets::serve;
use crate::auth::Newcomer;
use crate::registry::{Http, Registry};
use crate::{broken, clients, json_response, refused, sign_in, unauthorized};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::MethodFilter;
use serde_json::json;
use std::collections::HashMap;

const EXCHANGE: &str = "urn:ietf:params:oauth:grant-type:token-exchange";
const ACCESS_TOKEN: &str = "urn:ietf:params:oauth:token-type:access_token";
const PAIRING_CODE: &str = "urn:t3:params:oauth:token-type:environment-bootstrap";
const SESSION_LIFE_SECONDS: i64 = crate::auth::SESSION_LIFE_MS / 1000;

pub fn register(registry: &mut Registry) {
    let post = MethodFilter::POST;
    registry.route(post, "/oauth/token", None, token);
    // Older apps ask without the use. The app falls back to that for tickets this server lacks.
    registry.route(post, "/api/auth/websocket-ticket", None, ticket);
    registry.route(post, "/api/auth/websocket-ticket/rpc", None, ticket);
}

/// The fields of a form, or nothing if one of them cannot be read or is there twice.
fn fields(body: &str) -> Option<HashMap<String, String>> {
    let mut fields = HashMap::new();
    for pair in body.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=')?;
        let read = |text: &str| serve::decode(&text.replace('+', " "));
        if fields.insert(read(name)?, read(value)?).is_some() {
            return None;
        }
    }
    Some(fields)
}

/// The pairing code of a request this server can answer in full. It refuses a renewal, fewer
/// rights than the link has and a token that is bound to a key, instead of giving something else.
fn code(fields: &HashMap<String, String>) -> Option<&str> {
    let is = |name: &str, value: &str| fields.get(name).is_some_and(|given| given == value);
    let known = is("grant_type", EXCHANGE)
        && is("subject_token_type", PAIRING_CODE)
        && is("requested_token_type", ACCESS_TOKEN)
        && !fields.contains_key("scope");
    let code = fields.get("subject_token")?.trim();
    (known && !code.is_empty()).then_some(code)
}

fn not_stored(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn token(http: Http) -> Response {
    let (app, headers) = (http.app, http.request.headers().clone());
    let body = axum::body::to_bytes(http.request.into_body(), 16 * 1024).await;
    let body = body
        .ok()
        .and_then(|body| String::from_utf8(body.into()).ok());
    let fields = body.as_deref().and_then(fields).unwrap_or_default();
    let code = code(&fields).filter(|_| !headers.contains_key("dpop"));
    let Some(code) = code else {
        return refused(
            StatusCode::BAD_REQUEST,
            "EnvironmentRequestInvalidError",
            "invalid_request",
            "invalid_request",
        );
    };
    let said = |name: &str| {
        let text = fields.get(name)?.trim();
        (!text.is_empty()).then(|| text.chars().take(100).collect::<String>())
    };
    let phone = Newcomer::phone(
        said("client_label"),
        said("client_device_type"),
        said("client_os"),
    );
    let session = match app.auth.pair(&app.db, &headers, code, phone).await {
        Ok(Some(session)) => session,
        Ok(None) => return unauthorized(),
        Err(error) => return broken(error),
    };
    app.shared::<clients::Clients>().tell();
    let answer = json!({
        "access_token": session.token,
        "issued_token_type": ACCESS_TOKEN,
        "token_type": "Bearer",
        "expires_in": SESSION_LIFE_SECONDS,
        "scope": session.scopes.join(" "),
    });
    not_stored(json_response(StatusCode::OK, answer.to_string()))
}

async fn ticket(http: Http) -> Response {
    let session = match sign_in(&http.app, http.request.headers()).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    match http.app.auth.ticket(&session) {
        Ok((ticket, expires_at)) => {
            let answer = json!({ "ticket": ticket, "expiresAt": expires_at });
            not_stored(json_response(StatusCode::OK, answer.to_string()))
        }
        Err(error) => broken(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_the_exchange_of_a_pairing_code() {
        let form = |kind: &str, more: &str| {
            let kind = kind.replace(':', "%3A");
            let grant = EXCHANGE.replace(':', "%3A");
            let wanted = ACCESS_TOKEN.replace(':', "%3A");
            format!(
                "grant_type={grant}&subject_token=ABCD+EFGH&subject_token_type={kind}&requested_token_type={wanted}{more}"
            )
        };
        let read = |body: String| {
            let fields = fields(&body)?;
            code(&fields).map(str::to_owned)
        };
        let label = "&client_label=My%20phone";
        assert_eq!(read(form(PAIRING_CODE, label)).unwrap(), "ABCD EFGH");
        let all = fields(&form(PAIRING_CODE, label)).unwrap();
        assert_eq!(all["client_label"], "My phone");
        assert_eq!(read(form(ACCESS_TOKEN, "")), None);
        assert_eq!(read(form(PAIRING_CODE, "&scope=terminal%3Aread")), None);
        assert_eq!(read(form(PAIRING_CODE, "&subject_token=OTHER")), None);
        assert_eq!(read(form(PAIRING_CODE, "&client_os=%zz")), None);
        assert_eq!(read(String::new()), None);
    }
}
