//! Sign-in, checked as `SessionStore.verify` does. This server accepts a part of what the
//! original accepts and never more: whatever needs a check it cannot make is refused.

use crate::db::{Db, Failure};
use axum::http::{HeaderMap, header};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use sha2::Sha256;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const COOKIE_PREFIX: &str = "t3_session";

#[derive(Clone)]
pub struct Auth {
    key: Arc<Vec<u8>>,
    /// Origins of the Vite dev server, which may differ from the host this server sees.
    trusted_origins: Arc<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub id: String,
    pub method: String,
    pub scopes: Vec<String>,
    pub expires_at: String,
    pub cookie_name: Option<String>,
}

impl Session {
    pub fn allows(&self, scope: &str) -> bool {
        self.scopes.iter().any(|held| held == scope)
    }
}

#[derive(Deserialize)]
struct Claims {
    kind: String,
    sid: String,
    sub: String,
    method: String,
    exp: f64,
    jkt: Option<serde_json::Value>,
    rtc: Option<serde_json::Value>,
    plk: Option<serde_json::Value>,
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(f64::MAX, |elapsed| elapsed.as_millis() as f64)
}

impl Auth {
    pub fn load(data_dir: &Path, trusted_origins: Vec<String>) -> Result<Self, Failure> {
        let key = std::fs::read(data_dir.join("secrets/server-signing-key.bin"))?;
        if key.len() != 32 {
            return Err("The signing key does not have the expected length.".into());
        }
        Ok(Self::new(key, trusted_origins))
    }

    fn new(key: Vec<u8>, trusted_origins: Vec<String>) -> Self {
        Auth {
            key: Arc::new(key),
            trusted_origins: Arc::new(trusted_origins),
        }
    }

    fn claims(&self, token: &str) -> Option<Claims> {
        let (payload, signature) = token.split_once('.')?;
        // The decoder rejects padding, stray bits and a second dot, so one tag has one spelling.
        let tag = URL_SAFE_NO_PAD.decode(signature).ok()?;
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).ok()?;
        mac.update(payload.as_bytes());
        mac.verify_slice(&tag).ok()?;
        let claims: Claims = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
        let plain = claims.kind == "session"
            && claims.sub != "mcp-client"
            && claims.jkt.is_none()
            && claims.rtc.is_none()
            && claims.plk.is_none()
            && matches!(
                claims.method.as_str(),
                "browser-session-cookie" | "bearer-access-token"
            );
        (plain && claims.exp > now_ms()).then_some(claims)
    }

    /// A page on another origin can make the browser send the cookie, so the cookie needs this.
    fn origin_allowed(&self, headers: &HeaderMap) -> bool {
        let Some(origin) = headers.get(header::ORIGIN) else {
            return true;
        };
        let Ok(origin) = origin.to_str() else {
            return false;
        };
        if self.trusted_origins.iter().any(|trusted| trusted == origin) {
            return true;
        }
        let host = headers
            .get(header::HOST)
            .and_then(|host| host.to_str().ok());
        let origin_host = origin.split_once("://").map(|(_, host)| host);
        origin_host.is_some() && origin_host == host
    }

    pub async fn session(&self, db: &Db, headers: &HeaderMap) -> Result<Option<Session>, Failure> {
        let bearer = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok());
        let mut candidates: Vec<(Option<String>, String)> = Vec::new();
        if let Some(value) = bearer {
            // An explicit credential that fails never falls back to the cookie.
            candidates.extend(
                value
                    .strip_prefix("Bearer ")
                    .map(|token| (None, token.into())),
            );
        } else if self.origin_allowed(headers) {
            for cookie in headers.get_all(header::COOKIE) {
                for pair in cookie.to_str().unwrap_or_default().split(';') {
                    if let Some((name, value)) = pair.trim().split_once('=')
                        && name.starts_with(COOKIE_PREFIX)
                    {
                        candidates.push((Some(name.into()), value.into()));
                    }
                }
            }
        }
        for (cookie_name, token) in candidates {
            let Some(claims) = self.claims(&token) else {
                continue;
            };
            let expected = if cookie_name.is_some() {
                "browser-session-cookie"
            } else {
                "bearer-access-token"
            };
            if claims.method != expected {
                continue;
            }
            if let Some((scopes, expires_at)) = active_row(db, claims.sid.clone()).await? {
                return Ok(Some(Session {
                    id: claims.sid,
                    method: claims.method,
                    scopes,
                    expires_at,
                    cookie_name,
                }));
            }
        }
        Ok(None)
    }

    /// Whether an open connection's session still holds: it can be revoked at any time.
    pub async fn still_active(&self, db: &Db, session: &Session) -> bool {
        matches!(active_row(db, session.id.clone()).await, Ok(Some((scopes, _))) if scopes == session.scopes)
    }
}

async fn active_row(db: &Db, id: String) -> Result<Option<(Vec<String>, String)>, Failure> {
    db.read(move |connection| {
        let row: Option<(String, String)> = connection
            .prepare_cached(
                "SELECT scopes, expires_at FROM auth_sessions
                 WHERE session_id = ?1 AND revoked_at IS NULL
                   AND julianday(expires_at) > julianday('now')",
            )?
            .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        Ok(match row {
            Some((scopes, expires_at)) => Some((serde_json::from_str(&scopes)?, expires_at)),
            None => None,
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(key: &[u8], claims: &str) -> String {
        let payload = URL_SAFE_NO_PAD.encode(claims);
        let mut mac = Hmac::<Sha256>::new_from_slice(key).unwrap();
        mac.update(payload.as_bytes());
        let tag = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        format!("{payload}.{tag}")
    }

    fn claims(extra: &str, exp: f64) -> String {
        format!(
            r#"{{"v":2,"kind":"session","sid":"s","sub":"owner","scopes":[],"method":"browser-session-cookie","iat":0,"exp":{exp}{extra}}}"#
        )
    }

    #[test]
    fn accepts_only_plain_signed_unexpired_sessions() {
        let auth = Auth::new(vec![7; 32], vec![]);
        let later = now_ms() + 60_000.0;
        let good = token(&[7; 32], &claims("", later));
        assert!(auth.claims(&good).is_some());
        assert!(auth.claims(&format!("{good}.x")).is_none());
        assert!(auth.claims(&format!("{good}=")).is_none());
        assert!(auth.claims(&token(&[8; 32], &claims("", later))).is_none());
        assert!(auth.claims(&token(&[7; 32], &claims("", 1.0))).is_none());
        for refused in [r#","jkt":"k""#, r#","plk":1"#, r#","rtc":"full-access""#] {
            assert!(
                auth.claims(&token(&[7; 32], &claims(refused, later)))
                    .is_none()
            );
        }
        let ticket = claims("", later).replace("\"session\"", "\"websocket\"");
        assert!(auth.claims(&token(&[7; 32], &ticket)).is_none());
        let agent = claims("", later).replace("owner", "mcp-client");
        assert!(auth.claims(&token(&[7; 32], &agent)).is_none());
    }

    #[test]
    fn takes_the_cookie_only_from_its_own_origin() {
        let auth = Auth::new(vec![], vec!["http://127.0.0.1:5733".into()]);
        let allowed = |origin: Option<&'static str>| {
            let mut headers = HeaderMap::new();
            headers.insert(header::HOST, "127.0.0.1:13773".parse().unwrap());
            if let Some(origin) = origin {
                headers.insert(header::ORIGIN, origin.parse().unwrap());
            }
            auth.origin_allowed(&headers)
        };
        assert!(allowed(None));
        assert!(allowed(Some("http://127.0.0.1:13773")));
        assert!(allowed(Some("http://127.0.0.1:5733")));
        assert!(!allowed(Some("http://127.0.0.1:8099")));
        assert!(!allowed(Some("null")));
    }
}
