//! What a call needs, as `RpcAuthorization.ts` decides it: a permission per method, and for some
//! methods more of them depending on what the call asks for.

use crate::auth::Session;
use crate::rpc::failed;
use serde_json::{Value, json};

/// The permission each method needs, copied from `RPC_REQUIRED_SCOPES` in `RpcAuthorization.ts`.
/// `bench/permissions.mjs` compares the two. Methods that this server lacks are listed as well.
pub const METHODS: &[(&str, &[&str])] = &[
    ("access:read", &["peerLinks.list", "subscribeAuthAccess"]),
    (
        "access:write",
        &[
            "guestShare.create",
            "peerLinks.answerRequest",
            "peerLinks.link",
            "peerLinks.pairClient",
            "peerLinks.pairLink",
            "peerLinks.unlink",
        ],
    ),
    (
        "diagnostics:read",
        &[
            "server.getProcessDiagnostics",
            "server.getProcessResourceHistory",
            "server.getResourceTelemetryHistory",
            "server.getTraceDiagnostics",
            "server.getUsageSummary",
            "server.refreshUsageRates",
            "server.retryResourceTelemetry",
            "subscribeResourceTelemetry",
        ],
    ),
    (
        "environment:maintain",
        &[
            "server.commitDesktopUpdate",
            "server.reclaimDatabaseSpace",
            "server.signalProcess",
            "server.updateServer",
            "server.updateServerWithProgress",
        ],
    ),
    (
        "filesystem:read",
        &[
            "filesystem.browse",
            "filesystem.getMetadata",
            "projects.listEntries",
            "projects.listIgnoredFiles",
            "projects.readFile",
            "projects.searchContents",
            "projects.searchEntries",
            "review.getBranchCommits",
            "review.getDiffFileContents",
            "review.getDiffPreview",
            "workflows.getDefinition",
            "workspace.layoutCommands",
            "workspace.listFolders",
            "workspace.scanFolders",
            "workspace.taskFolder",
        ],
    ),
    ("filesystem:write", &["projects.writeFile"]),
    (
        "orchestration:operate",
        &[
            "agentFeedback.answerRequest",
            "agentSessions.import",
            "assets.persistChatAttachments",
            "attachments.createUploadUrl",
            "attachments.delete",
            "device.action",
            "device.close",
            "device.open",
            "device.shutdown",
            "homeWidgets.applyEdits",
            "homeWidgets.delete",
            "mcpApps.callTool",
            "mcpApps.updateModelContext",
            "orchestration.dispatchCommand",
            "orchestration.forceStopThread",
            "orchestration.launchThread",
            "orchestration.stopWorkflow",
            "projects.createFromThread",
            "projects.createNew",
            "projects.ensureScratch",
            "projects.mutate",
            "provider.uploadFeedback",
            "pullRequests.generateReviewGuide",
            "scheduledTasks.delete",
            "scheduledTasks.getWebhookDelivery",
            "scheduledTasks.listWebhookDeliveries",
            "scheduledTasks.rotateWebhookToken",
            "scheduledTasks.runNow",
            "scheduledTasks.setEnabled",
            "scheduledTasks.upsert",
            "secrets.answerRequest",
            "secrets.storePasted",
            "server.deleteAcpRegistrySession",
            "server.importAcpRegistrySession",
            "server.prepareTriage",
            "shell.openInEditor",
            "threadHandoff.adopt",
            "threadHandoff.cancel",
            "threadHandoff.start",
            "threads.moveWorkspace",
            "workflows.answer",
            "workflows.cancel",
            "workflows.resume",
            "worktreeSetup.cancel",
        ],
    ),
    (
        "orchestration:read",
        &[
            "agentSessions.scan",
            "assets.createUrl",
            "device.detail",
            "device.list",
            "git.resolvePullRequest",
            "homeWidgets.subscribe",
            "issueTrackers.list",
            "issues.candidates",
            "issues.comments",
            "issues.detail",
            "issues.linkedThreads",
            "issues.list",
            "issues.summaries",
            "issues.templates",
            "mcpApps.readResource",
            "mcpApps.toolInfo",
            "mcpGateway.serverIcons",
            "mcpGateway.servers",
            "orchestration.getArchivedShellSnapshot",
            "orchestration.getFullThreadDiff",
            "orchestration.getNativeChildWork",
            "orchestration.getOlderSettledThreads",
            "orchestration.getThreadFamily",
            "orchestration.getThreadLinkMetadata",
            "orchestration.getThreadProjection",
            "orchestration.getThreadTitles",
            "orchestration.getTurnDiff",
            "orchestration.getTurnItem",
            "orchestration.getWorkflowScript",
            "orchestration.getWorktreeThreadIds",
            "orchestration.searchThread",
            "orchestration.searchThreadStream",
            "orchestration.searchThreads",
            "orchestration.subscribeCommandOutput",
            "orchestration.subscribePromptSuggestion",
            "orchestration.subscribeShell",
            "orchestration.subscribeThread",
            "peerLinks.names",
            "peerLinks.subscribeThread",
            "peerLinks.threadHistoryPage",
            "peerLinks.threadItem",
            "preview.list",
            "provider.install.subscribe",
            "pullRequests.activity",
            "pullRequests.artifacts",
            "pullRequests.changeBreakdown",
            "pullRequests.checks",
            "pullRequests.detail",
            "pullRequests.diffFileContents",
            "pullRequests.filesViewed",
            "pullRequests.filterOptions",
            "pullRequests.invalidate",
            "pullRequests.labelCandidates",
            "pullRequests.linkedThreads",
            "pullRequests.list",
            "pullRequests.listStats",
            "pullRequests.preview",
            "pullRequests.reportState",
            "pullRequests.reviewGuide",
            "pullRequests.reviewerCandidates",
            "pullRequests.routing",
            "pullRequests.routingIdentity",
            "pullRequests.stack",
            "pullRequests.subscribeLinkedThreadRefreshes",
            "pullRequests.subscribeRefreshes",
            "pullRequests.summary",
            "pullRequests.threadComments",
            "scheduledTasks.subscribe",
            "server.discoverSourceControl",
            "server.getConfig",
            "server.getDatabaseStorage",
            "server.getHostResources",
            "server.getNpmRelease",
            "server.getProviderRuntimeModeLimits",
            "server.getSettings",
            "server.getStorageCleanupReport",
            "server.listAcpRegistryProviders",
            "server.listAcpRegistrySessions",
            "server.probe",
            "server.refreshProviders",
            "server.reportClientActivity",
            "server.reportClientError",
            "server.searchAcpRegistry",
            "sourceControl.appAccess",
            "sourceControl.lookupRepository",
            "sourceControl.publishHost",
            "sourceControl.starred",
            "subscribeDeviceState",
            "subscribeDiscoveredLocalServers",
            "subscribeHtmlPreviewTheme",
            "subscribePreviewEvents",
            "subscribeProjectClones",
            "subscribeServerConfig",
            "subscribeServerLifecycle",
            "subscribeVcsBranch",
            "subscribeVcsStatus",
            "subscribeWorktreeSetup",
            "threadHandoff.options",
            "tools.list",
            "vcs.listRefs",
            "vcs.refreshBranch",
            "vcs.refreshStatus",
            "workflows.about",
            "workflows.counts",
            "workflows.get",
            "workflows.subscribe",
        ],
    ),
    (
        "preview:operate",
        &[
            "preview.adjust",
            "preview.clearProfile",
            "preview.close",
            "preview.open",
            "preview.reportProfiles",
            "preview.reportStatus",
            "preview.resize",
        ],
    ),
    (
        "providers:manage",
        &[
            "mcpGateway.signIn.complete",
            "mcpGateway.signIn.start",
            "mcpGateway.signOut",
            "provider.auth.cancel",
            "provider.auth.complete",
            "provider.auth.logout",
            "provider.auth.removeMethod",
            "provider.auth.respond",
            "provider.auth.start",
            "provider.auth.subscribe",
            "provider.chatgpt.handoff.subscribe",
            "provider.chatgpt.import-profile",
            "provider.chatgpt.reconnect-profile",
            "provider.consumeResetCredit",
            "provider.install.cancel",
            "provider.install.remove",
            "provider.install.start",
            "provider.mcpSignIn.complete",
            "provider.mcpSignIn.start",
            "server.acceptAcpRegistryUrlAuth",
            "server.disableAcpRegistryProvider",
            "server.logoutAcpRegistry",
            "server.prepareAcpRegistryAgent",
            "server.setAcpRegistryProvider",
            "server.uninstallAcpRegistryManagedBinary",
            "server.updateProvider",
            "tools.agentMcpServers",
        ],
    ),
    ("relay:read", &["cloud.getRelayClientStatus"]),
    ("relay:write", &["cloud.installRelayClient"]),
    (
        "settings:write",
        &[
            "device.configure",
            "device.easAccount",
            "device.simlockIdentity",
            "device.testHost",
            "issueTrackers.bindProject",
            "issueTrackers.connect",
            "server.checkOtlpEndpoint",
            "server.checkSecretSource",
            "server.listTextGeneratorModels",
            "server.removeKeybinding",
            "server.runStorageCleanup",
            "server.setTelemetryTier",
            "server.updateSettings",
            "server.upsertKeybinding",
            "sourceControl.signInCancel",
            "sourceControl.signInStart",
            "sourceControl.signInWait",
        ],
    ),
    (
        "source-control:write",
        &[
            "git.preparePullRequestThread",
            "git.runStackedAction",
            "issues.comment",
            "issues.create",
            "issues.react",
            "issues.setState",
            "issues.update",
            "projectClone.cancel",
            "projectClone.retry",
            "projectClone.start",
            "pullRequests.comment",
            "pullRequests.replyToThread",
            "pullRequests.requestReviewers",
            "pullRequests.runAction",
            "pullRequests.setFilesViewed",
            "pullRequests.setLabels",
            "pullRequests.setReaction",
            "pullRequests.setThreadResolution",
            "pullRequests.submitReview",
            "pullRequests.update",
            "pullRequests.updateComment",
            "sourceControl.cloneRepository",
            "sourceControl.publishRepository",
            "sourceControl.star",
            "vcs.createRef",
            "vcs.createWorktree",
            "vcs.init",
            "vcs.pull",
            "vcs.removeWorktree",
            "vcs.switchRef",
            "workspace.addTaskFolderRepository",
        ],
    ),
    (
        "terminal:operate",
        &[
            "preview.stopLocalServer",
            "terminal.attach",
            "terminal.clear",
            "terminal.close",
            "terminal.open",
            "terminal.resize",
            "terminal.write",
            "workflows.deleteDefinition",
            "workflows.saveDefinition",
            "workspace.approveLayoutCommands",
        ],
    ),
    (
        "terminal:read",
        &["subscribeTerminalMetadata", "terminal.observe"],
    ),
];

pub fn of_method(method: &str) -> Option<&'static str> {
    METHODS
        .iter()
        .find(|(_, methods)| methods.contains(&method))
        .map(|(scope, _)| *scope)
}

/// Every permission a call needs. `None` means the method has no rule, so nobody may call it.
pub fn of_call(method: &str, payload: &Value) -> Option<Vec<&'static str>> {
    let mut scopes = vec![of_method(method)?];
    let for_thread = payload.get("threadId").is_some_and(|id| !id.is_null());
    match method {
        "git.preparePullRequestThread" if for_thread && payload["mode"] == "worktree" => {
            scopes.push("orchestration:operate");
        }
        "git.runStackedAction"
            if for_thread
                && matches!(
                    payload["action"].as_str(),
                    Some("create_pr" | "commit_push_pr")
                ) =>
        {
            scopes.push("orchestration:read");
        }
        // A reference makes the server read a secret that the caller names.
        "secrets.answerRequest" if payload["answer"]["type"] == "reference" => {
            scopes.push("providers:manage");
        }
        "secrets.storePasted" if payload.get("reference").is_some() => {
            scopes.push("providers:manage");
        }
        "server.checkSecretSource" => scopes.push("providers:manage"),
        _ => {}
    }
    Some(scopes)
}

/// The older permission that clients from before the finer ones know.
fn legacy(scope: &str) -> &str {
    match scope {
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
    }
}

/// `Err` with the answer the original gives when a permission is missing.
pub fn check(session: &Session, method: &str, payload: &Value) -> Result<(), Value> {
    let Some(scopes) = of_call(method, payload) else {
        return Err(json!({ "_tag": "Die", "defect": {
            "name": "Error",
            "message": format!("RPC method {method} has no declared authorization scope."),
        } }));
    };
    match scopes.into_iter().find(|scope| !session.allows(scope)) {
        None => Ok(()),
        Some(scope) => Err(failed(json!({
            "_tag": "EnvironmentAuthorizationError",
            "message": format!("The authenticated token is missing required scope: {scope}."),
            "requiredScope": legacy(scope),
            "requiredPermission": scope,
        }))),
    }
}

/// The same refusal for an HTTP route.
pub fn refusal(scope: &str) -> Value {
    json!({
        "_tag": "EnvironmentScopeRequiredError",
        "code": "insufficient_scope",
        "requiredScope": legacy(scope),
        "requiredPermission": scope,
        "traceId": "",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(scopes: &[&str]) -> Session {
        Session {
            id: "s".into(),
            method: "bearer-access-token".into(),
            scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
            expires_at: String::new(),
            cookie_name: None,
        }
    }

    #[test]
    fn refuses_what_a_session_may_not_do() {
        let reader = session(&["orchestration:read"]);
        assert!(check(&reader, "vcs.listRefs", &json!({})).is_ok());
        for method in ["vcs.pull", "vcs.createRef", "git.runStackedAction"] {
            let refused = check(&reader, method, &json!({})).unwrap_err();
            assert_eq!(
                refused["error"]["requiredPermission"],
                "source-control:write"
            );
            assert_eq!(refused["error"]["requiredScope"], "orchestration:operate");
        }
        assert!(check(&session(&[]), "orchestration.searchThreads", &json!({})).is_err());
        assert!(check(&reader, "made.up", &json!({})).is_err());
    }

    #[test]
    fn a_call_can_need_more_than_its_method() {
        let writer = session(&["source-control:write"]);
        let action = |payload| check(&writer, "git.runStackedAction", &payload).is_ok();
        assert!(action(json!({ "action": "commit", "threadId": "t" })));
        assert!(action(json!({ "action": "create_pr" })));
        assert!(!action(json!({ "action": "create_pr", "threadId": "t" })));
        assert!(!action(
            json!({ "action": "commit_push_pr", "threadId": "t" })
        ));
        let agent = session(&["orchestration:operate"]);
        let answer = |kind| {
            let payload = json!({ "answer": { "type": kind } });
            check(&agent, "secrets.answerRequest", &payload).is_ok()
        };
        assert!(answer("values"));
        assert!(!answer("reference"));
    }

    #[test]
    fn every_method_is_listed_once() {
        let mut all: Vec<_> = METHODS.iter().flat_map(|(_, methods)| *methods).collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!((all.len(), count), (283, 283));
    }
}
