//! Deliver the desktop's thread events even when the phone has suspended the page.
use crate::{App, db::Failure, home, registry::Registry, rpc, time};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::{
    aead, agreement, hkdf,
    rand::SystemRandom,
    signature::{self, EcdsaKeyPair, KeyPair},
};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::sync::mpsc;

static QUEUE: OnceLock<mpsc::Sender<Notice>> = OnceLock::new();

struct Notice {
    project: String,
    data: serde_json::Value,
    counts: Arc<HashMap<String, usize>>,
}

pub fn notify_phone(
    id: &str,
    project: &str,
    title: &str,
    message: &str,
    counts: Arc<HashMap<String, usize>>,
) {
    if let Some(queue) = QUEUE.get() {
        let title: String = title.chars().take(120).collect();
        let data = json!({"threadId": id, "title": title, "body": message});
        let _ = queue.try_send(Notice {
            project: project.to_owned(),
            data,
            counts,
        });
    }
}

pub fn notify_phone_usage(
    tag: &str,
    title: &str,
    message: &str,
    counts: Arc<HashMap<String, usize>>,
) {
    if let Some(queue) = QUEUE.get() {
        let title: String = title.chars().take(120).collect();
        let data = json!({"tag": tag, "open": "usage", "title": title, "body": message});
        let _ = queue.try_send(Notice {
            project: String::new(),
            data,
            counts,
        });
    }
}

impl Notice {
    fn for_phone(&self, muted: &HashSet<String>) -> Option<String> {
        if muted.contains(&self.project) {
            return None;
        }
        let count: usize = self
            .counts
            .iter()
            .filter(|(id, _)| !muted.contains(*id))
            .map(|(_, n)| *n)
            .sum();
        let mut data = self.data.clone();
        data["count"] = count.into();
        Some(data.to_string())
    }
}

fn signing_key(folder: &Path) -> Result<EcdsaKeyPair, Failure> {
    let path = folder.join("secrets/phone-push.pk8");
    let algorithm = &signature::ECDSA_P256_SHA256_FIXED_SIGNING;
    let rng = SystemRandom::new();
    if !path.exists() {
        let key = EcdsaKeyPair::generate_pkcs8(algorithm, &rng)?;
        if let Err(error) = home::write_new(&path, key.as_ref())
            && !path.exists()
        {
            return Err(error);
        }
    }
    Ok(EcdsaKeyPair::from_pkcs8(
        algorithm,
        &std::fs::read(path)?,
        &rng,
    )?)
}

#[derive(Deserialize)]
struct Subscription {
    endpoint: String,
    keys: Keys,
    #[serde(default, rename = "mutedProjectIds")]
    muted: HashSet<String>,
}

#[derive(Deserialize)]
struct Keys {
    p256dh: String,
    auth: String,
}

impl Subscription {
    // Never POST to a caller-supplied host, port or redirect.
    fn audience(&self) -> Option<&str> {
        let (origin, path) = self.endpoint.strip_prefix("https://")?.split_once('/')?;
        let valid = matches!(
            origin,
            "web.push.apple.com" | "fcm.googleapis.com" | "updates.push.services.mozilla.com"
        );
        (valid && !path.is_empty() && self.endpoint.len() < 4096)
            .then_some(&self.endpoint[..8 + origin.len()])
    }

    fn valid(&self) -> bool {
        self.audience().is_some()
            && B64.decode(&self.keys.auth).is_ok_and(|v| v.len() == 16)
            && B64
                .decode(&self.keys.p256dh)
                .is_ok_and(|v| v.len() == 65 && v[0] == 4)
    }
}

const TABLE: &str = "CREATE TABLE IF NOT EXISTS slop_phone_push (
    session_id TEXT PRIMARY KEY, endpoint TEXT UNIQUE NOT NULL, subscription TEXT NOT NULL
)";

const ACTIVE: &str =
    "SELECT p.subscription FROM slop_phone_push p JOIN auth_sessions s USING(session_id)
    WHERE s.revoked_at IS NULL AND julianday(s.expires_at) > julianday('now')
    AND EXISTS (SELECT 1 FROM json_each(s.scopes) WHERE value = 'orchestration:read')
    AND EXISTS (SELECT 1 FROM json_each(s.scopes) WHERE value = 'orchestration:operate')";

pub fn register(registry: &mut Registry) {
    registry.method("slop.phoneAlerts", "orchestration:operate", |call| async move {
        let folder = call.app.identity.data_dir.clone();
        let key = tokio::task::spawn_blocking(move || signing_key(&folder)).await??;
        let session = call.session.id.clone();
        let (muted, devices) = call.app.db.write(move |db| {
            db.execute_batch(TABLE)?;
            let sql = "SELECT json_extract(subscription, '$.mutedProjectIds') FROM slop_phone_push WHERE session_id=?1";
            let muted = db.query_row(sql, [session], |r| r.get::<_, Option<String>>(0)).optional()?;
            let devices: i64 = db.query_row(&format!("SELECT count(*) FROM ({ACTIVE})"), [], |r| r.get(0))?;
            Ok((muted, devices))
        }).await?;
        let enabled = muted.is_some();
        let muted: Vec<String> = serde_json::from_str(&muted.flatten().unwrap_or_else(|| "[]".into()))?;
        let status = json!({"publicKey": B64.encode(key.public_key()), "enabled": enabled, "devices": devices, "mutedProjectIds": muted});
        Ok(Ok(status.to_string()))
    });
    registry.method_with_scopes("slop.setPhoneAlerts", |_| vec!["orchestration:read", "orchestration:operate"], |call| async move {
        let session = call.session.id.clone();
        let Some(value) = call.payload.get("subscription") else {
            return Ok(Err(rpc::defect("Missing phone subscription.")));
        };
        let new = if value.is_null() {
            None
        } else {
            let Ok(sub) = serde_json::from_value::<Subscription>(value.clone()) else {
                return Ok(Err(rpc::defect("Invalid phone subscription.")));
            };
            if !sub.valid() || value.to_string().len() > 8192 {
                return Ok(Err(rpc::defect("This browser's push service is not supported.")));
            }
            Some((sub.endpoint, value.to_string()))
        };
        let enabled = new.is_some();
        call.app.db.write(move |db| {
            db.execute_batch(TABLE)?;
            db.execute("DELETE FROM slop_phone_push WHERE session_id=?1 OR session_id NOT IN (
                SELECT session_id FROM auth_sessions WHERE revoked_at IS NULL AND julianday(expires_at)>julianday('now')
            )", [&session])?;
            if let Some((endpoint, data)) = new {
                let sql = "INSERT OR REPLACE INTO slop_phone_push(session_id,endpoint,subscription) VALUES (?1,?2,?3)";
                db.execute(sql, [session,endpoint,data])?;
            }
            Ok(())
        }).await?;
        Ok(Ok(json!({"enabled": enabled}).to_string()))
    });
}

pub fn listen(app: &App) {
    let (send, mut receive) = mpsc::channel(64);
    if QUEUE.set(send).is_err() {
        return;
    }
    let app = app.clone();
    tokio::spawn(async move {
        while let Some(data) = receive.recv().await {
            if deliver(&app, data).await.is_err() {
                eprintln!("Could not deliver a phone notification.");
            }
        }
    });
}

async fn deliver(app: &App, notice: Notice) -> Result<(), Failure> {
    let subscriptions = app
        .db
        .read(|db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='slop_phone_push')",
                [],
                |r| r.get(0),
            )?;
            if !exists {
                return Ok(Vec::new());
            }
            let mut query = db.prepare_cached(ACTIVE)?;
            Ok(query
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    for raw in subscriptions {
        let sub: Subscription = serde_json::from_str(&raw)?;
        let folder = app.identity.data_dir.clone();
        let Some(body) = notice.for_phone(&sub.muted) else {
            continue;
        };
        let status = tokio::task::spawn_blocking(move || send(&folder, &sub, &body)).await?;
        match status {
            Ok(404 | 410) => {
                app.db
                    .write(move |db| {
                        db.execute("DELETE FROM slop_phone_push WHERE subscription=?1", [raw])?;
                        Ok(())
                    })
                    .await?;
            }
            Ok(200..=299) => {}
            Ok(code) => eprintln!("Phone push service returned {code}."),
            Err(_) => eprintln!("Could not reach the phone push service."),
        }
    }
    Ok(())
}

fn send(folder: &Path, sub: &Subscription, data: &str) -> Result<u16, Failure> {
    let audience = sub.audience().ok_or("Unknown push service")?;
    let key = signing_key(folder)?;
    let claims = json!({"aud": audience, "exp": time::now_ms()/1000 + 3600,
        "sub": "https://github.com/salxz696969/slop-factory"});
    let token = format!(
        "{}.{}",
        B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#),
        B64.encode(claims.to_string())
    );
    let signature = key.sign(&SystemRandom::new(), token.as_bytes())?;
    let auth = format!(
        "vapid t={token}.{}, k={}",
        B64.encode(signature),
        B64.encode(key.public_key())
    );
    let body = encrypt(&sub.keys, data.as_bytes())?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .into();
    let response = agent
        .post(sub.endpoint.as_str())
        .header("Authorization", auth)
        .header("TTL", "300")
        .header("Urgency", "high")
        .header("Content-Encoding", "aes128gcm")
        .header("Content-Type", "application/octet-stream")
        .send(&body[..])?;
    Ok(response.status().as_u16())
}

// RFC 8291 uses a fresh key for each message, separate from the persistent VAPID signing key.
fn encrypt(keys: &Keys, text: &[u8]) -> Result<Vec<u8>, Failure> {
    let ua = B64.decode(&keys.p256dh)?;
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, &ua);
    let private =
        agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &SystemRandom::new())?;
    let public = private.compute_public_key()?;
    let info = [b"WebPush: info\0".as_slice(), &ua, public.as_ref()].concat();
    let auth = hkdf::Salt::new(hkdf::HKDF_SHA256, &B64.decode(&keys.auth)?);
    let shared = agreement::agree_ephemeral(private, &peer, |secret| auth.extract(secret))?;
    record(&shared, &info, &time::random::<16>(), public.as_ref(), text)
}

fn record(
    shared: &hkdf::Prk,
    info: &[u8],
    salt: &[u8],
    public: &[u8],
    text: &[u8],
) -> Result<Vec<u8>, Failure> {
    if text.len() > 3993 {
        return Err("Notification too long".into());
    }
    let mut ikm = [0; 32];
    shared.expand(&[info], hkdf::HKDF_SHA256)?.fill(&mut ikm)?;
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(&ikm);
    let key = aead::UnboundKey::from(
        prk.expand(&[b"Content-Encoding: aes128gcm\0"], &aead::AES_128_GCM)?,
    );
    struct NonceLength;
    impl hkdf::KeyType for NonceLength {
        fn len(&self) -> usize {
            aead::NONCE_LEN
        }
    }
    let mut nonce = [0; aead::NONCE_LEN];
    prk.expand(&[b"Content-Encoding: nonce\0"], NonceLength)?
        .fill(&mut nonce)?;
    let nonce = aead::Nonce::assume_unique_for_key(nonce);
    let mut ciphertext = text.to_vec();
    ciphertext.push(2);
    aead::LessSafeKey::new(key).seal_in_place_append_tag(
        nonce,
        aead::Aad::empty(),
        &mut ciphertext,
    )?;
    Ok([salt, &4096u32.to_be_bytes(), &[65], public, &ciphertext].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_projects_are_on_and_only_the_muting_phone_skips_a_project() {
        let legacy: Subscription = serde_json::from_value(json!({
            "endpoint": "", "keys": { "auth": "", "p256dh": "" }
        }))
        .unwrap();
        let mut notice = Notice {
            project: "new".into(),
            data: json!({}),
            counts: Arc::new(HashMap::from([("new".into(), 2), ("quiet".into(), 3)])),
        };
        let muted = HashSet::from(["quiet".to_owned()]);
        assert_eq!(notice.for_phone(&muted).as_deref(), Some(r#"{"count":2}"#));
        notice.project = "quiet".into();
        assert!(notice.for_phone(&muted).is_none());
        assert_eq!(
            notice.for_phone(&legacy.muted).as_deref(),
            Some(r#"{"count":5}"#)
        );
    }

    #[test]
    fn only_browser_push_services() {
        let mut sub = Subscription {
            endpoint: "https://web.push.apple.com/Q".into(),
            muted: HashSet::new(),
            keys: Keys {
                auth: String::new(),
                p256dh: String::new(),
            },
        };
        assert_eq!(sub.audience(), Some("https://web.push.apple.com"));
        for bad in [
            "http://web.push.apple.com/Q",
            "https://web.push.apple.com:8000/Q",
            "https://web.push.apple.com@localhost/Q",
            "https://web.push.apple.com.example/Q",
        ] {
            sub.endpoint = bad.into();
            assert_eq!(sub.audience(), None);
        }
    }

    #[test]
    fn rfc_8291_appendix_a() {
        let bytes = |text: &str| B64.decode(text).unwrap();
        let auth = hkdf::Salt::new(hkdf::HKDF_SHA256, &bytes("BTBZMqHH6r4Tts7J_aSIgg"));
        let shared = auth.extract(&bytes("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs"));
        let info = bytes(
            "V2ViUHVzaDogaW5mbwAEJXGyvs3942BVGq8e0PTNNmwRzr5VX4m8t7GGpTM5FzFo7OLr4BhZe9MEebhuPI-OztV3ylkYfpJGmQ22ggCLDgT-M_SrDepxkU21WCP3O1SUj0EwbZIHMtu5pZpTKGSCIA5Zent7wmC6HCJ5mFgJkuk5cwAvMBKiiujwa7t45ewP",
        );
        let result = record(
            &shared,
            &info,
            &bytes("DGv6ra1nlYgDCS1FRnbzlw"),
            &info[79..],
            b"When I grow up, I want to be a watermelon",
        )
        .unwrap();
        assert_eq!(
            B64.encode(&result[86..]),
            "8pfeW0KbunFT06SuDKoJH9Ql87S1QUrdirN6GcG7sFz1y1sqLgVi1VhjVkHsUoEsbI_0LpXMuGvnzQ"
        );
    }
}
