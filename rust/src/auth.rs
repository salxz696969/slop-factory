//! Sign-in, checked as `SessionStore.verify` does. This server accepts a part of what the
//! original accepts and never more: whatever needs a check it cannot make is refused.

use crate::db::{Db, Failure};
use crate::time;
use axum::http::{HeaderMap, header};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use sha2::Sha256;
use std::path::Path;
use std::sync::Arc;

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

/// Opens one socket for a session, for a phone that cannot send its token with it.
#[derive(Deserialize)]
struct Ticket {
    kind: String,
    sid: String,
    exp: f64,
}

/// What a normal client may do, and what the first one may, as in `packages/contracts`.
pub const CLIENT_SCOPES: [&str; 16] = [
    "orchestration:read",
    "orchestration:operate",
    "settings:write",
    "providers:manage",
    "environment:maintain",
    "preview:operate",
    "diagnostics:read",
    "terminal:read",
    "terminal:operate",
    "source-control:write",
    "filesystem:read",
    "filesystem:write",
    "relay:read",
    "access:read",
    "access:write",
    "relay:write",
];
const OWNER_SCOPE: &str = "relay:configure";
/// No letters or digits that look alike.
const CODE_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const CODE_LENGTH: usize = 12;
const CODE_LIFE_MS: i64 = 5 * 60 * 1000;
pub const SESSION_LIFE_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const TICKET_LIFE_MS: i64 = 5 * 60 * 1000;
const COOKIE: &str = "browser-session-cookie";
const BEARER: &str = "bearer-access-token";

/// The scopes older clients know, which answers list apart from the full `permissions`.
pub fn legacy_scopes(scopes: &[String]) -> Vec<&String> {
    let known = |scope: &str| {
        matches!(
            scope,
            "orchestration:read"
                | "orchestration:operate"
                | "terminal:operate"
                | "access:read"
                | "access:write"
                | "relay:read"
                | "relay:write"
        )
    };
    scopes.iter().filter(|scope| known(scope)).collect()
}

/// A refusal names the old scope that covers the missing one, for clients that know only those.
pub fn scope_required(scope: &str) -> serde_json::Value {
    let old = match scope {
        "filesystem:read" | "diagnostics:read" => "orchestration:read",
        "settings:write"
        | "providers:manage"
        | "environment:maintain"
        | "preview:operate"
        | "source-control:write"
        | "filesystem:write" => "orchestration:operate",
        "terminal:read" => "terminal:operate",
        "relay:configure" => "relay:write",
        other => other,
    };
    serde_json::json!({ "requiredScope": old, "requiredPermission": scope })
}

fn now_ms() -> f64 {
    time::now_ms() as f64
}

pub struct Link {
    pub id: String,
    pub code: String,
    pub expires_at: String,
}

/// A code for one new browser, valid for five minutes. It gives every right the owner has.
pub async fn pairing_code(db: &Db) -> Result<String, Failure> {
    let scopes = CLIENT_SCOPES.iter().chain([&OWNER_SCOPE]);
    let scopes: Vec<String> = scopes.map(|scope| (*scope).to_owned()).collect();
    Ok(link(db, &scopes, "administrative-bootstrap", None)
        .await?
        .code)
}

/// A code for one new client, valid for five minutes, with these rights.
pub async fn link(
    db: &Db,
    scopes: &[String],
    subject: &'static str,
    label: Option<&str>,
) -> Result<Link, Failure> {
    // 32 letters divide 256 evenly, so every letter is as likely as any other.
    let code: String = time::random::<CODE_LENGTH>()
        .iter()
        .map(|byte| char::from(CODE_ALPHABET[usize::from(byte % 32)]))
        .collect();
    let (scopes, label) = (serde_json::to_string(scopes)?, label.map(str::to_owned));
    db.write(move |transaction| {
        let now = time::now_ms();
        let (id, expires_at) = (time::uuid(), time::iso(now + CODE_LIFE_MS));
        transaction.execute(
            "INSERT INTO auth_pairing_links (id, credential, method, scopes, subject, label,
               proof_key_thumbprint, requires_connect_approval, created_at, expires_at)
             VALUES (?1, ?2, 'one-time-token', ?3, ?4, ?5, NULL, 0, ?6, ?7)",
            rusqlite::params![id, code, scopes, subject, label, time::iso(now), expires_at],
        )?;
        Ok(Link {
            id,
            code,
            expires_at,
        })
    })
    .await
}

pub struct NewSession {
    pub token: String,
    pub scopes: Vec<String>,
    pub expires_at: String,
}

/// How a new client signs in, and what it says about itself.
pub struct Newcomer {
    method: &'static str,
    label: Option<String>,
    device: Option<String>,
    os: Option<String>,
}

impl Newcomer {
    /// A browser says nothing. Its name for itself tells the rest.
    pub fn browser() -> Self {
        Newcomer {
            method: COOKIE,
            label: None,
            device: None,
            os: None,
        }
    }

    pub fn phone(label: Option<String>, device: Option<String>, os: Option<String>) -> Self {
        let known = |kind: &String| ["desktop", "mobile", "tablet"].contains(&kind.as_str());
        Newcomer {
            method: BEARER,
            label,
            device: device.filter(known),
            os,
        }
    }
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

    /// What a text says that this server signed.
    fn signed<T: serde::de::DeserializeOwned>(&self, token: &str) -> Option<T> {
        let (payload, signature) = token.split_once('.')?;
        // The decoder rejects padding, stray bits and a second dot, so one tag has one spelling.
        let tag = URL_SAFE_NO_PAD.decode(signature).ok()?;
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).ok()?;
        mac.update(payload.as_bytes());
        mac.verify_slice(&tag).ok()?;
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()
    }

    fn claims(&self, token: &str) -> Option<Claims> {
        let claims: Claims = self.signed(token)?;
        let plain = claims.kind == "session"
            && claims.sub != "mcp-client"
            && claims.jkt.is_none()
            && claims.rtc.is_none()
            && claims.plk.is_none()
            && matches!(claims.method.as_str(), COOKIE | BEARER);
        (plain && claims.exp > now_ms()).then_some(claims)
    }

    /// A ticket for the socket of this session, and until when it is good.
    pub fn ticket(&self, session: &Session) -> Result<(String, String), Failure> {
        let expires = time::now_ms() + TICKET_LIFE_MS;
        let claims = serde_json::json!({ "kind": "websocket", "sid": session.id, "exp": expires });
        Ok((sign(&self.key, &claims.to_string())?, time::iso(expires)))
    }

    fn ticket_session(&self, ticket: &str) -> Option<String> {
        let ticket: Ticket = self.signed(ticket)?;
        (ticket.kind == "websocket" && ticket.exp > now_ms()).then_some(ticket.sid)
    }

    /// The session that a ticket is for, if nobody took it away since.
    pub async fn admitted(&self, db: &Db, ticket: &str) -> Result<Option<Session>, Failure> {
        let Some(id) = self.ticket_session(ticket) else {
            return Ok(None);
        };
        let found = active_row(db, id.clone()).await?;
        Ok(found.map(|(scopes, expires_at)| Session {
            id,
            method: BEARER.to_owned(),
            scopes,
            expires_at,
            cookie_name: None,
        }))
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
                COOKIE
            } else {
                BEARER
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

    /// Trades a pairing code for a session. `None` when the code is unknown, used or too old.
    pub async fn pair(
        &self,
        db: &Db,
        headers: &HeaderMap,
        code: &str,
        newcomer: Newcomer,
    ) -> Result<Option<NewSession>, Failure> {
        if !self.origin_allowed(headers) {
            return Ok(None);
        }
        // People type codes in groups, and in small letters.
        let compact: String = code
            .chars()
            .filter(|letter| !letter.is_whitespace() && *letter != '-')
            .collect::<String>()
            .to_ascii_uppercase();
        let replaced = self.session(db, headers).await?.map(|session| session.id);
        let agent = headers
            .get(header::USER_AGENT)
            .and_then(|agent| agent.to_str().ok())
            .map(str::to_owned);
        let key = self.key.clone();
        db.write(move |transaction| {
            let now = time::now_ms();
            // Only links that need nothing this server cannot check: no device key, no approval.
            let grant: Option<(String, String)> = transaction
                .prepare_cached(
                    "UPDATE auth_pairing_links SET consumed_at = ?1
                     WHERE credential = ?2 AND revoked_at IS NULL AND consumed_at IS NULL
                       AND expires_at > ?1 AND subject NOT LIKE 'mcp-approval:%'
                       AND proof_key_thumbprint IS NULL AND requires_connect_approval = 0
                     RETURNING scopes, subject",
                )?
                .query_row([&time::iso(now), &compact], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .optional()?;
            let Some((scopes, subject)) = grant else {
                return Ok(None);
            };
            let scopes: Vec<String> = serde_json::from_str(&scopes)?;
            let (id, expires) = (time::uuid(), now + SESSION_LIFE_MS);
            let claims = serde_json::json!({
                "v": 1, "kind": "session", "sid": id, "sub": subject, "scopes": scopes,
                "method": newcomer.method, "iat": now, "exp": expires,
            });
            if let Some(replaced) = replaced {
                transaction.execute(
                    "UPDATE auth_sessions SET revoked_at = ?1 WHERE session_id = ?2 AND revoked_at IS NULL",
                    [&time::iso(now), &replaced],
                )?;
            }
            let (device, os, browser) = client(agent.as_deref().unwrap_or_default());
            transaction.execute(
                "INSERT INTO auth_sessions (session_id, subject, scopes, method, client_ip_address,
                   client_user_agent, client_device_type, client_os, client_browser, issued_at, expires_at,
                   client_label)
                 VALUES (?1, ?2, ?3, ?10, '127.0.0.1', ?4, ?5, ?6, ?7, ?8, ?9, ?11)",
                rusqlite::params![
                    id,
                    subject,
                    serde_json::to_string(&scopes)?,
                    agent,
                    newcomer.device.as_deref().unwrap_or(device),
                    newcomer.os.as_deref().or(os),
                    browser,
                    time::iso(now),
                    time::iso(expires),
                    newcomer.method,
                    newcomer.label,
                ],
            )?;
            Ok(Some(NewSession {
                token: sign(&key, &claims.to_string())?,
                scopes,
                expires_at: time::iso(expires),
            }))
        })
        .await
    }

    /// Whether an open connection's session still holds: it can be revoked at any time.
    pub async fn still_active(&self, db: &Db, session: &Session) -> bool {
        matches!(active_row(db, session.id.clone()).await, Ok(Some((scopes, _))) if scopes == session.scopes)
    }
}

fn sign(key: &[u8], claims: &str) -> Result<String, Failure> {
    let payload = URL_SAFE_NO_PAD.encode(claims);
    let mut mac = Hmac::<Sha256>::new_from_slice(key)?;
    mac.update(payload.as_bytes());
    let tag = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    Ok(format!("{payload}.{tag}"))
}

/// The kind of device, the system and the browser, for the list of signed-in devices.
fn client(agent: &str) -> (&'static str, Option<&'static str>, Option<&'static str>) {
    let agent = agent.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| agent.contains(word));
    let device = if agent.is_empty() {
        "unknown"
    } else if has(&["bot", "crawler", "spider", "slurp", "curl", "wget"]) {
        "bot"
    } else if has(&["ipad", "tablet"]) {
        "tablet"
    } else if has(&["iphone", "mobile"]) {
        "mobile"
    } else {
        "desktop"
    };
    let first = |names: &[(&[&str], &'static str)]| {
        names
            .iter()
            .find(|(words, _)| has(words))
            .map(|(_, name)| *name)
    };
    let os = first(&[
        (&["iphone", "ipad", "ipod"], "iOS"),
        (&["android"], "Android"),
        (&["mac os x", "macintosh"], "macOS"),
        (&["windows nt"], "Windows"),
        (&["linux"], "Linux"),
    ]);
    let browser = first(&[
        (&["edg/", "edge/", "edga/", "edgios/"], "Edge"),
        (&["opr/", "opios/"], "Opera"),
        (&["firefox/", "fxios/"], "Firefox"),
        (&["electron/"], "Electron"),
        (&["chrome/", "crios/", "chromium/"], "Chrome"),
        (&["safari/"], "Safari"),
    ]);
    (device, os, browser)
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
        sign(key, claims).unwrap()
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
    fn a_ticket_opens_the_socket_and_nothing_else() {
        let auth = Auth::new(vec![7; 32], vec![]);
        let session = Session {
            id: "s".into(),
            method: BEARER.into(),
            scopes: vec![],
            expires_at: String::new(),
            cookie_name: None,
        };
        let (ticket, _) = auth.ticket(&session).unwrap();
        assert_eq!(auth.ticket_session(&ticket).as_deref(), Some("s"));
        assert!(auth.claims(&ticket).is_none());
        let sign_in = token(&[7; 32], &claims("", now_ms() + 60_000.0));
        assert!(auth.ticket_session(&sign_in).is_none());
        let old = token(&[7; 32], r#"{"kind":"websocket","sid":"s","exp":1}"#);
        assert!(auth.ticket_session(&old).is_none());
        let other = Auth::new(vec![8; 32], vec![]);
        assert!(other.ticket_session(&ticket).is_none());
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
