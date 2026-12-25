//! What the server says about itself. It claims only what it can do, so the app hides the rest.

use crate::App;
use crate::auth::Session;
use crate::db::{Db, Failure, KNOWN_MIGRATION};
use crate::pressure::Pressure;
use crate::registry::{Outcome, Registry};
use crate::rpc::Reply;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, watch};

pub const ORCHESTRATION_PROTOCOL: u64 = 2;

/// The version of Slop Factory that this server stands in for.
pub static VERSION: LazyLock<String> = LazyLock::new(|| {
    let package = include_str!("../../apps/server/package.json");
    let package: Value = serde_json::from_str(package).expect("valid JSON");
    package["version"].as_str().unwrap_or_default().to_owned()
});

#[derive(Clone)]
pub struct Identity {
    pub environment_id: Arc<str>,
    pub runs: Runs,
    pub data_dir: Arc<PathBuf>,
    /// Where projects without a folder of their own live.
    pub scratch: Arc<str>,
    pub port: u16,
    hostname: Arc<str>,
    cookie_name: Arc<str>,
}

impl Identity {
    pub async fn load(db: &Db, data_dir: &Path, port: u16) -> Result<Self, Failure> {
        let environment_id = std::fs::read_to_string(data_dir.join("environment-id"))?;
        let runs = new_run(db).await?;
        let scratch = data_dir.parent().unwrap_or(data_dir).join("scratch");
        Ok(Identity {
            environment_id: environment_id.trim().into(),
            runs,
            data_dir: Arc::new(data_dir.to_owned()),
            scratch: scratch.to_string_lossy().into(),
            port,
            hostname: gethostname::gethostname().to_string_lossy().into(),
            cookie_name: cookie_name(data_dir, port).into(),
        })
    }

    pub fn environment(&self) -> Value {
        json!({
            "environmentId": &*self.environment_id,
            "label": &*self.hostname,
            "platform": {
                "os": match std::env::consts::OS { "macos" => "darwin", other => other },
                "arch": match std::env::consts::ARCH { "x86_64" => "x64", "aarch64" => "arm64", _ => "other" },
            },
            "serverVersion": &*VERSION,
            "orchestrationProtocolVersion": ORCHESTRATION_PROTOCOL,
            "databaseMigration": KNOWN_MIGRATION,
            "capabilities": {
                "repositoryIdentity": false,
                "connectionProbe": true,
                "attachmentUploads": true,
                "fileAttachments": { "maxUploadBytes": crate::attachments::USUAL_MAX_FILE },
                "sideChats": true,
                "vcsBranchStatus": true,
                "inlineMessageContext": true,
                "threadSettlement": true,
                "threadAutoSettlement": true,
                "threadAutoSettlementScope": true,
                "threadAutoSettleOptOut": true,
                "threadRestartContinuation": true,
                "threadTitleRegeneration": true,
                "threadVisitedTracking": true,
                "threadActiveReorder": true,
                "threadForceStop": true,
                "hostPressure": true,
                "threadPinReorder": true,
                "threadPinning": true,
                "threadSnooze": true,
                "threadStop": true,
                "threadWorkspaceMoves": true,
                "commandOutputStreaming": true,
                "projectSettingsOverrides": true,
                "threadPullRequests": true,
                "usagePriceOverrides": true,
                "usageModelAliases": true,
                "projectOrganization": true,
                "threadGroups": true,
                "shellThreadFamilies": true,
                "shellOlderSettled": true,
                "wsAckWindow": 4,
            },
        })
    }

    pub fn hostname(&self) -> &str {
        &self.hostname
    }

    pub fn cookie_name(&self) -> &str {
        &self.cookie_name
    }

    fn auth(&self, session: Option<&Session>) -> Value {
        let cookie = session
            .and_then(|session| session.cookie_name.clone())
            .unwrap_or_else(|| self.cookie_name.to_string());
        json!({
            "policy": "loopback-browser",
            "bootstrapMethods": ["one-time-token"],
            "sessionMethods": ["browser-session-cookie", "bearer-access-token"],
            "sessionCookieName": cookie,
        })
    }

    pub fn session_state(&self, session: Option<&Session>) -> Value {
        let auth = self.auth(session);
        let Some(session) = session else {
            return json!({ "authenticated": false, "auth": auth });
        };
        json!({
            "authenticated": true,
            "auth": auth,
            "scopes": crate::auth::legacy_scopes(&session.scopes),
            "permissions": session.scopes,
            "sessionMethod": session.method,
            "sessionId": session.id,
            "expiresAt": session.expires_at,
        })
    }

    /// The configuration before the modules add theirs. `null` settings mean "the app's defaults".
    fn server_config(&self, session: &Session, now: String) -> Value {
        json!({
                "environment": self.environment(),
                "auth": self.auth(Some(session)),
                "cwd": std::env::current_dir().unwrap_or_default(),
                "hostname": &*self.hostname,
                "homeDirectory": std::env::home_dir().unwrap_or_default(),
                "keybindingsConfigPath": self.data_dir.join("keybindings.json"),
                "keybindings": [],
                "keybindingsOverridesOnly": true,
                "issues": [],
                "providers": [],
                "availableEditors": [],
                "remoteOpenTargets": [],
                "directEndpoints": [],
                "observability": {
                    "logsDirectoryPath": self.data_dir.join("logs"),
                    "localTracingEnabled": false,
                    "otlpTracesEnabled": false,
                    "otlpMetricsEnabled": false,
                    "otlpLogsEnabled": false,
                },
                "shellResumeCompletionMarker": true,
                "shellThreadFamilies": true,
                "shellOlderSettled": true,
                "threadResumeCompletionMarker": true,
                "threadSnapshotPagination": true,
                "threadFind": true,
                "scratchWorkspaceRoot": &*self.scratch,
                "serverTime": now,
        })
    }

    pub fn lifecycle(&self, now: String) -> Value {
        let cwd = std::env::current_dir().unwrap_or_default();
        let name = cwd.file_name().unwrap_or_default().to_string_lossy();
        json!([
            {
                "version": 1, "sequence": 1, "type": "welcome",
                "payload": { "environment": self.environment(), "cwd": cwd, "projectName": name },
            },
            {
                "version": 1, "sequence": 2, "type": "ready",
                "payload": { "at": now, "environment": self.environment() },
            },
        ])
    }
}

/// The parts of the log that each start of a server wrote: the start's id, and where the next one
/// began. A client's place in the log holds only if that part really got so far; after a restored
/// backup it may not have.
#[derive(Clone)]
pub struct Runs(Arc<Vec<(String, i64)>>);

impl Runs {
    pub fn newest(&self) -> &str {
        self.0.last().map_or("", |(id, _)| id)
    }

    pub fn holds(&self, id: Option<&str>, sequence: i64) -> bool {
        let Some(id) = id else {
            return true;
        };
        let run = self.0.iter().position(|(known, _)| known == id);
        run.is_some_and(|run| {
            self.0
                .get(run + 1)
                .is_none_or(|(_, start)| sequence <= *start)
        })
    }
}

/// Writes down this start, as `OrchestrationEventStore.ts` does.
async fn new_run(db: &Db) -> Result<Runs, Failure> {
    let id: String = crate::time::random::<8>()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let name = format!("event-log-run:{id}");
    db.write(move |transaction| {
        transaction.execute(
            "INSERT INTO orchestration_v2_projection_metadata
               (projection_name, schema_version, last_sequence, updated_at)
             SELECT ?1, 1, coalesce((SELECT max(sequence) FROM orchestration_events), 0), ?2",
            [&name, &crate::time::now()],
        )?;
        transaction.execute(
            "DELETE FROM orchestration_v2_projection_metadata WHERE rowid IN (
               SELECT rowid FROM orchestration_v2_projection_metadata
               WHERE projection_name LIKE 'event-log-run:%' ORDER BY rowid DESC LIMIT -1 OFFSET 1000)",
            [],
        )?;
        let mut statement = transaction.prepare(
            "SELECT substr(projection_name, 15), last_sequence
             FROM orchestration_v2_projection_metadata
             WHERE projection_name LIKE 'event-log-run:%' ORDER BY rowid",
        )?;
        let runs = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(Runs(Arc::new(runs)))
    })
    .await
}

/// One name per folder and port, because browsers share cookies between ports.
fn cookie_name(data_dir: &Path, port: u16) -> String {
    let digest = Sha256::digest(data_dir.to_string_lossy().as_bytes());
    let short: String = digest[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("t3_session_{port}_{short}")
}

type Part = Arc<dyn Fn(&App, &Session, &mut Value) + Send + Sync>;

/// What a module adds to the configuration that every window opens with, and how it tells the
/// open windows about a change.
#[derive(Clone)]
pub struct Config {
    parts: Arc<Vec<Part>>,
    changes: broadcast::Sender<Arc<str>>,
}

#[derive(Default)]
pub struct ConfigParts(Vec<Part>);

impl ConfigParts {
    #[allow(dead_code, reason = "for the settings and provider modules")]
    /// `add` fills in or replaces fields of `config`. It runs for each new window, so keep it quick.
    pub fn add(&mut self, add: impl Fn(&App, &Session, &mut Value) + Send + Sync + 'static) {
        self.0.push(Arc::new(add));
    }

    pub fn finish(self) -> Config {
        Config {
            parts: Arc::new(self.0),
            changes: broadcast::Sender::new(64),
        }
    }
}

impl Config {
    #[allow(dead_code, reason = "for the settings and provider modules")]
    /// Sends one event of `ServerConfigStreamEvent`, such as `settingsUpdated`, to every window.
    pub fn send(&self, event: &Value) {
        let _ = self.changes.send(event.to_string().into());
    }

    /// Hears the events that go to every window.
    pub fn listen(&self) -> broadcast::Receiver<Arc<str>> {
        self.changes.subscribe()
    }

    pub fn has_windows(&self) -> bool {
        self.changes.receiver_count() > 0
    }

    fn whole(&self, app: &App, session: &Session, sparse: bool) -> Value {
        let mut config = app.identity.server_config(session, crate::time::now());
        for add in self.parts.iter() {
            add(app, session, &mut config);
        }
        if !sparse {
            crate::preferences::without_sparse(app, &mut config);
        }
        config
    }

    fn snapshot(&self, app: &App, session: &Session, sparse: bool) -> String {
        let config = self.whole(app, session, sparse);
        json!({ "version": 1, "type": "compactSnapshot", "config": config }).to_string()
    }

    async fn follow(&self, app: &App, session: &Session, asked: &Value, reply: &Reply) -> Outcome {
        let sparse = asked["sparseSettings"] == true;
        // An older app does not know this event.
        let mut pressure =
            (asked["hostPressure"] == true).then(|| app.shared::<Pressure>().follow());
        // Listening first, so a change during the snapshot is not lost.
        let mut changes = self.changes.subscribe();
        let mut open = reply.chunk(&self.snapshot(app, session, sparse)).await;
        while open {
            let change = tokio::select! {
                change = changes.recv() => change,
                Some(event) = next(&mut pressure) => Ok(event),
            };
            open = match change {
                Ok(event) => reply.chunk(&event).await,
                Err(RecvError::Lagged(_)) => {
                    reply.chunk(&self.snapshot(app, session, sparse)).await
                }
                Err(RecvError::Closed) => break,
            };
        }
        Ok(Ok("null".to_owned()))
    }
}

/// The next look at the computer, or never for a window that did not ask.
async fn next(pressure: &mut Option<watch::Receiver<Option<Arc<str>>>>) -> Option<Arc<str>> {
    let Some(pressure) = pressure else {
        return std::future::pending().await;
    };
    loop {
        if pressure.changed().await.is_err() {
            return std::future::pending().await;
        }
        let event = pressure.borrow_and_update().clone();
        if event.is_some() {
            return event;
        }
    }
}

pub fn register(registry: &mut Registry, data_dir: &Path) {
    registry.share(Pressure::start(data_dir));
    registry.method(
        "server.getConfig",
        "orchestration:read",
        |call| async move {
            let config = call.app.config.whole(&call.app, &call.session, false);
            Ok(Ok(config.to_string()))
        },
    );
    registry.method(
        "subscribeServerConfig",
        "orchestration:read",
        |call| async move {
            call.app
                .config
                .follow(&call.app, &call.session, &call.payload, &call.reply)
                .await
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_in_the_log_holds_only_where_its_run_got() {
        let runs = Runs(Arc::new(vec![("a".into(), 0), ("b".into(), 10)]));
        assert_eq!(runs.newest(), "b");
        assert!(runs.holds(Some("a"), 10));
        assert!(!runs.holds(Some("a"), 11));
        assert!(runs.holds(Some("b"), 900));
        assert!(!runs.holds(Some("gone"), 1));
        assert!(runs.holds(None, 5));
    }
}
