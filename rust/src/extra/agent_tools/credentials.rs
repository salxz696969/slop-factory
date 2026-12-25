//! The keys that agents get for this server's tools. One belongs to one thread and one agent
//! process, lives only in memory, and stops working after a day without use.

use crate::time::{random, uuid};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

const IDLE_LIMIT: Duration = Duration::from_secs(24 * 60 * 60);

/// Whom a key belongs to. Every tool decides with this what the agent may see and do.
#[derive(Debug, PartialEq)]
pub struct Caller {
    pub thread_id: String,
    pub provider_instance_id: String,
    /// Names this agent process, and separates its requests from those of others.
    pub session_id: String,
    pub subagent: bool,
    /// Whether the agent may use the in-app browser.
    pub browser: bool,
}

pub struct Issued {
    pub session_id: String,
    /// The value for the agent's `Authorization` header. It must never be logged.
    pub authorization: String,
}

#[derive(Clone, Copy)]
struct Seen {
    at: Instant,
    clock: SystemTime,
}

impl Seen {
    fn now() -> Self {
        Seen {
            at: Instant::now(),
            clock: SystemTime::now(),
        }
    }

    /// The longer of two readings: setting the clock back cannot extend a key, and the time that
    /// the computer slept counts too.
    fn idle(self) -> Duration {
        let clock = SystemTime::now().duration_since(self.clock);
        self.at.elapsed().max(clock.unwrap_or_default())
    }
}

struct Key {
    caller: Arc<Caller>,
    seen: Seen,
    /// Set when a request comes too late. Only the server itself can make the key good again.
    expired: bool,
}

/// Only a hash of each key is kept.
#[derive(Default)]
pub struct Credentials {
    keys: Mutex<HashMap<[u8; 32], Key>>,
}

fn hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

impl Credentials {
    fn keys(&self) -> MutexGuard<'_, HashMap<[u8; 32], Key>> {
        self.keys.lock().unwrap_or_else(|held| held.into_inner())
    }

    pub fn issue(
        &self,
        thread_id: &str,
        instance_id: &str,
        subagent: bool,
        browser: bool,
    ) -> Issued {
        let token = URL_SAFE_NO_PAD.encode(random::<32>());
        let session_id = uuid();
        let caller = Arc::new(Caller {
            thread_id: thread_id.to_owned(),
            provider_instance_id: instance_id.to_owned(),
            session_id: session_id.clone(),
            subagent,
            browser,
        });
        let key = Key {
            caller,
            seen: Seen::now(),
            expired: false,
        };
        self.keys().insert(hash(&token), key);
        Issued {
            session_id,
            authorization: format!("Bearer {token}"),
        }
    }

    pub fn resolve(&self, token: &str) -> Option<Arc<Caller>> {
        let mut keys = self.keys();
        let key = keys.get_mut(&hash(token))?;
        key.expired |= key.seen.idle() > IDLE_LIMIT;
        if key.expired {
            return None;
        }
        key.seen = Seen::now();
        Some(key.caller.clone())
    }

    /// A turn of the thread runs, so its agent may go on using the key it has.
    pub fn touch(&self, thread_id: &str) {
        for key in self.keys().values_mut() {
            if key.caller.thread_id == thread_id {
                key.seen = Seen::now();
                key.expired = false;
            }
        }
    }

    pub fn revoke_session(&self, session_id: &str) {
        self.keys()
            .retain(|_, key| key.caller.session_id != session_id);
    }

    pub fn revoke_thread(&self, thread_id: &str) {
        self.keys()
            .retain(|_, key| key.caller.thread_id != thread_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(issued: &Issued) -> &str {
        issued.authorization.strip_prefix("Bearer ").unwrap()
    }

    #[test]
    fn a_key_works_only_until_it_is_taken_back() {
        let credentials = Credentials::default();
        let first = credentials.issue("t", "claude", false, true);
        let second = credentials.issue("t", "claude", false, true);
        let other = credentials.issue("u", "claude", true, false);
        assert_eq!(credentials.resolve(token(&first)).unwrap().thread_id, "t");
        assert_eq!(credentials.resolve(""), None);
        assert_eq!(credentials.resolve(&token(&first)[1..]), None);
        credentials.revoke_session(&first.session_id);
        assert_eq!(credentials.resolve(token(&first)), None);
        assert!(credentials.resolve(token(&second)).is_some());
        credentials.revoke_thread("t");
        assert_eq!(credentials.resolve(token(&second)), None);
        assert!(credentials.resolve(token(&other)).unwrap().subagent);
    }

    #[test]
    fn an_idle_key_stops_and_only_the_server_wakes_it() {
        let credentials = Credentials::default();
        let issued = credentials.issue("t", "claude", false, true);
        for key in credentials.keys().values_mut() {
            key.seen.clock -= IDLE_LIMIT + Duration::from_secs(1);
        }
        assert_eq!(credentials.resolve(token(&issued)), None);
        for key in credentials.keys().values_mut() {
            key.seen = Seen::now();
        }
        assert_eq!(credentials.resolve(token(&issued)), None);
        credentials.touch("other");
        assert_eq!(credentials.resolve(token(&issued)), None);
        credentials.touch("t");
        assert!(credentials.resolve(token(&issued)).is_some());
    }
}
