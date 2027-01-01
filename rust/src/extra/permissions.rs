//! What a call needs, as `RpcAuthorization.ts` decides it: a permission per method, and for some
//! methods more of them depending on what the call asks for.

use serde_json::Value;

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
            "projects.listCommands",
            "projects.listEntries",
            "projects.listIgnoredFiles",
            "projects.readFile",
            "projects.searchContents",
            "projects.searchEntries",
            "review.getBranchCommits",
            "review.getDiffFileContents",
            "review.getDiffPreview",
            "review.getRepositories",
            "workflows.getDefinition",
            "workspace.layoutCommands",
            "workspace.listFolders",
            "workspace.scanFolders",
            "workspace.taskFolder",
        ],
    ),
    ("filesystem:write", &["projects.writeFile", "folders.move"]),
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
            "review.getThreadEdits",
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

/// Every permission a call needs, given the one its method needs.
pub fn of_call(method: &str, scope: &'static str, payload: &Value) -> Vec<&'static str> {
    if method == "server.updateSettings" {
        return of_settings(payload);
    }
    let mut scopes = vec![scope];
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
    scopes
}

/// As `requiredScopesForServerSettingsPatch` and `requiredScopesForSettingsUpdate`: an account names
/// a program that this computer runs, and a project's script is a command that it runs.
fn of_settings(payload: &Value) -> Vec<&'static str> {
    let patch = &payload["patch"];
    // Starring and ranking models is as much as choosing one for a chat, which the phone may do.
    let only_favorites = patch.as_object().is_some_and(|all| {
        !all.is_empty()
            && all
                .keys()
                .all(|name| name == "favorites" || name == "setModelFavorites")
    });
    if only_favorites && payload["providerInstanceMutation"].is_null() {
        return vec!["orchestration:operate"];
    }
    let entries = |name: &str| patch[name].as_object().into_iter().flatten();
    let asks = |name: &str| patch.get(name).is_some();
    let mut account = !payload["providerInstanceMutation"].is_null();
    let (mut settings, mut access) = (false, false);
    for name in patch
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, _)| name)
    {
        match name.as_str() {
            "requireConnectDeviceApproval" | "enablePreviewTunnel" => access = true,
            "providers"
            | "providerInstances"
            | "usageLimitSources"
            | "textGenerators"
            | "secretProviders"
            | "autoUpdateProviders"
            | "mcpServers" => account = true,
            _ => settings = true,
        }
    }
    account |= asks("removeProjectMcpServer") || names_secret(patch);
    settings |= entries("secretProviders").any(|(_, entry)| entry.is_null());
    account |= entries("projectSettingsOverrides")
        .filter_map(|(_, entry)| entry["mcpServers"].as_object())
        .flatten()
        .any(|(_, server)| server.get("transport").is_some());
    let scripts = asks("defaultProjectScripts")
        || entries("projectScriptOverrides").any(|(_, scripts)| !scripts.is_null())
        || entries("projectSettingsOverrides")
            .any(|(_, entry)| entry.get("defaultProjectScripts").is_some());
    let mut scopes = Vec::new();
    if settings || !(account || access) {
        scopes.push("settings:write");
    }
    if account {
        scopes.push("providers:manage");
    }
    if access {
        scopes.push("access:write");
    }
    if scripts {
        scopes.push("orchestration:operate");
    }
    scopes
}

/// Whether a value anywhere in it is a reference to a password manager.
fn names_secret(value: &Value) -> bool {
    match value {
        Value::Object(fields) => {
            fields.contains_key("provider") && fields.contains_key("reference")
                || fields.values().any(names_secret)
        }
        Value::Array(all) => all.iter().any(names_secret),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_account_needs_more_than_a_setting() {
        let of = |payload| needed("server.updateSettings", payload);
        let (setting, account) = ("settings:write", "providers:manage");
        assert_eq!(
            of(json!({ "patch": { "newWorktreesStartFromOrigin": true } })),
            [setting]
        );
        assert_eq!(of(json!({ "patch": {} })), [setting]);
        let change = json!({ "operation": "update", "instanceId": "codex" });
        assert_eq!(
            of(json!({ "patch": {}, "providerInstanceMutation": change })),
            [account]
        );
        assert_eq!(
            of(json!({ "patch": { "favorites": [] }, "providerInstanceMutation": change })),
            [setting, account]
        );
        assert_eq!(
            of(json!({ "patch": { "providerInstances": {} } })),
            [account]
        );
        assert_eq!(
            of(json!({ "patch": { "enablePreviewTunnel": true } })),
            ["access:write"]
        );
        let scripts = json!({ "p": { "defaultProjectScripts": [] } });
        assert_eq!(
            of(json!({ "patch": { "projectSettingsOverrides": scripts } })),
            [setting, "orchestration:operate"]
        );
    }

    #[test]
    fn the_phone_may_star_and_rank_models() {
        let of = |payload| needed("server.updateSettings", payload);
        let favorites = json!([{ "provider": "codex", "model": "m" }]);
        assert_eq!(
            of(json!({ "patch": { "favorites": favorites } })),
            ["orchestration:operate"]
        );
        let star = json!([{ "provider": "codex", "model": "m", "favorite": true }]);
        assert_eq!(
            of(json!({ "patch": { "setModelFavorites": star } })),
            ["orchestration:operate"]
        );
        assert_eq!(
            of(json!({ "patch": { "favorites": [], "accountPriority": [] } })),
            ["settings:write"]
        );
    }

    fn needed(method: &str, payload: Value) -> Vec<&'static str> {
        of_call(method, of_method(method).unwrap(), &payload)
    }

    #[test]
    fn a_call_can_need_more_than_its_method() {
        let git = |payload| needed("git.runStackedAction", payload);
        let write = "source-control:write";
        assert_eq!(git(json!({ "action": "commit", "threadId": "t" })), [write]);
        assert_eq!(git(json!({ "action": "create_pr" })), [write]);
        for action in ["create_pr", "commit_push_pr"] {
            let asked = json!({ "action": action, "threadId": "t" });
            assert_eq!(git(asked), [write, "orchestration:read"]);
        }
        let answer = |kind| {
            let payload = json!({ "answer": { "type": kind } });
            needed("secrets.answerRequest", payload)
        };
        assert_eq!(answer("values"), ["orchestration:operate"]);
        assert_eq!(
            answer("reference"),
            ["orchestration:operate", "providers:manage"]
        );
        assert_eq!(of_method("made.up"), None);
    }

    #[test]
    fn every_method_is_listed_once() {
        let mut all: Vec<_> = METHODS.iter().flat_map(|(_, methods)| *methods).collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!((all.len(), count), (287, 287));
    }
}
