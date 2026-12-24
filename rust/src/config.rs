//! What the server says about itself. It claims only what it can do, so the app hides the rest.

use crate::auth::Session;
use crate::db::{Db, Failure, KNOWN_MIGRATION};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const ORCHESTRATION_PROTOCOL: u64 = 2;
/// The scopes older clients know, which the session answer lists apart.
const LEGACY_SCOPES: [&str; 7] = [
    "orchestration:read",
    "orchestration:operate",
    "terminal:operate",
    "access:read",
    "access:write",
    "relay:read",
    "relay:write",
];

#[derive(Clone)]
pub struct Identity {
    pub environment_id: Arc<str>,
    pub event_log_id: Arc<str>,
    pub data_dir: Arc<PathBuf>,
    /// Where projects without a folder of their own live.
    scratch: Arc<str>,
    hostname: Arc<str>,
    port: u16,
}

impl Identity {
    pub async fn load(db: &Db, data_dir: &Path, port: u16) -> Result<Self, Failure> {
        let environment_id = std::fs::read_to_string(data_dir.join("environment-id"))?;
        // The log's id changes when the original server starts, and it writes that down.
        let event_log_id = db
            .read(|connection| Ok(crate::live::event_log_id(connection)?))
            .await?;
        let scratch = data_dir.parent().unwrap_or(data_dir).join("scratch");
        Ok(Identity {
            environment_id: environment_id.trim().into(),
            event_log_id: event_log_id.into(),
            data_dir: Arc::new(data_dir.to_owned()),
            scratch: scratch.to_string_lossy().into(),
            hostname: gethostname::gethostname().to_string_lossy().into(),
            port,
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
            "serverVersion": env!("CARGO_PKG_VERSION"),
            "orchestrationProtocolVersion": ORCHESTRATION_PROTOCOL,
            "databaseMigration": KNOWN_MIGRATION,
            "capabilities": {
                "repositoryIdentity": false,
                "connectionProbe": true,
                "sideChats": true,
                "vcsBranchStatus": true,
                "inlineMessageContext": true,
                "threadSettlement": true,
                "threadPullRequests": true,
                "projectOrganization": true,
                "threadGroups": true,
                "shellThreadFamilies": true,
                "wsAckWindow": 4,
            },
        })
    }

    fn auth(&self, session: Option<&Session>) -> Value {
        let cookie = session
            .and_then(|session| session.cookie_name.clone())
            .unwrap_or_else(|| format!("t3_session_{}", self.port));
        json!({
            "policy": "loopback-browser",
            "bootstrapMethods": [],
            "sessionMethods": ["browser-session-cookie", "bearer-access-token"],
            "sessionCookieName": cookie,
        })
    }

    pub fn session_state(&self, session: Option<&Session>) -> Value {
        let auth = self.auth(session);
        let Some(session) = session else {
            return json!({ "authenticated": false, "auth": auth });
        };
        let scopes: Vec<_> = session
            .scopes
            .iter()
            .filter(|scope| LEGACY_SCOPES.contains(&scope.as_str()))
            .collect();
        json!({
            "authenticated": true,
            "auth": auth,
            "scopes": scopes,
            "permissions": session.scopes,
            "sessionMethod": session.method,
            "sessionId": session.id,
            "expiresAt": session.expires_at,
        })
    }

    /// The app fills in its own defaults for settings and shortcuts. The owner's settings file is
    /// not read here, because it can hold secrets that the original takes out first.
    pub fn server_config(&self, session: &Session, now: String) -> Value {
        json!({
            "version": 1,
            "type": "compactSnapshot",
            "config": {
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
                "sparseSettings": {},
                "shellResumeCompletionMarker": true,
                "shellThreadFamilies": true,
                "threadResumeCompletionMarker": true,
                "threadSnapshotPagination": true,
                "scratchWorkspaceRoot": &*self.scratch,
                "serverTime": now,
            },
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
