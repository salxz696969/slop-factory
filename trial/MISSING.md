# Everything the TypeScript server offers, and who still needs it

Made on 2026-12-24 for the Rust trial. It covers all 283 RPC methods, the HTTP routes and the tools for agents.

**How this list was made.** A script followed every method from `packages/contracts` through `packages/client-runtime` to the files that `apps/web/src/main.tsx` can reach, and I checked the hits against `removedFeatures.ts`, `hiddenFeatures.ts` and the redirect that leaves only one Settings page. "Nothing any more" means that no screen the owner still has leads to it. The phone column looks at `apps/mobile` in the same way. "Without it the app shows" is read from the code, except where the state says it was tried.

**Sessions:** app = `cloud/rust-app`, tools = `cloud/rust-tools`, extra = `cloud/rust-extra`, nobody = not planned, because the owner cannot reach it.

**State** is that of the start of the job unless it says otherwise; [the notes](../rust/EXTRA-NOTES.md) follow the "extra" rows.

## Start, list and threads

| Method                                    | Needed by          | Without it the web app shows                                               | Session | State       |
| ----------------------------------------- | ------------------ | -------------------------------------------------------------------------- | ------- | ----------- |
| `orchestration.dispatchCommand`           | web, agents, phone | The action fails with a message on every button that changes something     | app     | missing     |
| `orchestration.launchThread`              | phone, agents      | Nothing: no screen asks for it; the web app starts a thread with a command | app     | missing     |
| `orchestration.subscribeShell`            | web, phone         | No projects or threads                                                     | app     | done before |
| `orchestration.subscribeThread`           | web, phone         | The thread does not open                                                   | app     | done before |
| `orchestration.getTurnItem`               | web, phone         | An opened tool call has no output                                          | app     | done before |
| `orchestration.subscribeCommandOutput`    | web, phone         | Output of a running command does not appear until it ends                  | app     | missing     |
| `orchestration.forceStopThread`           | web, phone         | The action fails with a message in the thread menu                         | app     | missing     |
| `orchestration.getOlderSettledThreads`    | web, phone         | Older threads are left out of the list and of the Archive                  | extra   | missing     |
| `orchestration.searchThreads`             | web, phone         | The command palette finds threads by title only                            | extra   | missing     |
| `orchestration.searchThread`              | web                | Ctrl+F in a thread finds nothing (used when the stream is not offered)     | extra   | missing     |
| `orchestration.searchThreadStream`        | web                | Ctrl+F in a thread finds nothing                                           | extra   | missing     |
| `orchestration.getArchivedShellSnapshot`  | web, phone         | The list of archived threads stays empty                                   | extra   | missing     |
| `orchestration.getThreadFamily`           | web                | Deleting a thread cannot say which side threads go with it                 | extra   | missing     |
| `orchestration.getThreadTitles`           | web, phone         | A thread named in a chat shows its id or "Thread"                          | extra   | missing     |
| `orchestration.getThreadLinkMetadata`     | web, phone         | A link to a thread has no card                                             | extra   | missing     |
| `orchestration.getWorktreeThreadIds`      | web                | Deleting a thread does not offer to remove its worktree                    | extra   | missing     |
| `orchestration.getThreadProjection`       | agents, older apps | Nothing: no screen asks for it                                             | extra   | missing     |
| `orchestration.getTurnDiff`               | web, phone         | The changes of one turn stay empty                                         | extra   | missing     |
| `orchestration.getFullThreadDiff`         | web, phone         | The changes of the whole thread stay empty                                 | extra   | missing     |
| `orchestration.getWorkflowScript`         | nothing any more   | Nothing: no screen asks for it                                             | extra   | missing     |
| `orchestration.getNativeChildWork`        | web                | The details of a helper agent stay empty                                   | extra   | missing     |
| `orchestration.stopWorkflow`              | web                | The action fails with a message on Stop in a helper agent pane             | extra   | missing     |
| `orchestration.subscribePromptSuggestion` | web, phone         | No suggested next message                                                  | extra   | missing     |

## Projects and files

| Method                              | Needed by        | Without it the web app shows                                                | Session | State       |
| ----------------------------------- | ---------------- | --------------------------------------------------------------------------- | ------- | ----------- |
| `projects.mutate`                   | web, phone       | The action fails with a message when adding, changing or removing a project | app     | missing     |
| `projects.ensureScratch`            | web, phone       | "My laptop" does not open                                                   | app     | missing     |
| `projects.createNew`                | phone            | Nothing: no screen asks for it                                              | app     | done        |
| `projects.createFromThread`         | web              | The action fails with a message in the thread menu                          | extra   | missing     |
| `threads.moveWorkspace`             | web, phone       | The action fails with a message when moving a thread to another folder      | extra   | done        |
| `projects.listEntries`              | web, phone       | The file viewer is empty                                                    | tools   | done before |
| `projects.readFile`                 | web, phone       | A file does not open                                                        | tools   | done before |
| `projects.searchEntries`            | web, phone       | Typing @ in the message box finds no files                                  | tools   | missing     |
| `projects.searchContents`           | nothing any more | No screen that is left opens this search                                    | tools   | missing     |
| `projects.listIgnoredFiles`         | nothing any more | Only in the dialog that adds a project to another computer                  | nobody  | missing     |
| `projects.writeFile`                | web, phone       | An edited file is not saved                                                 | tools   | missing     |
| `shell.openInEditor`                | web              | The action fails with a message on "Open in"                                | tools   | missing     |
| `filesystem.browse`                 | web, phone       | The folder picker for a new project is empty                                | tools   | missing     |
| `filesystem.getMetadata`            | web, phone       | File links in a chat are not checked, so they stay plain text               | tools   | missing     |
| `workspace.listFolders`             | web              | The review panel does not offer the repositories inside a folder            | tools   | missing     |
| `workspace.taskFolder`              | web              | The review panel does not offer the repositories of a task folder           | tools   | missing     |
| `workspace.layoutCommands`          | web              | No question about the set-up commands of a project                          | tools   | missing     |
| `workspace.approveLayoutCommands`   | web              | The action fails with a message                                             | tools   | missing     |
| `workspace.scanFolders`             | phone            | Nothing: no screen asks for it                                              | tools   | missing     |
| `workspace.addTaskFolderRepository` | phone            | Nothing: no screen asks for it                                              | tools   | missing     |
| `assets.createUrl`                  | web, phone       | Images in the chat and project icons do not load                            | tools   | missing     |
| `assets.persistChatAttachments`     | web, phone       | A pasted image cannot be sent (older way)                                   | tools   | missing     |
| `attachments.createUploadUrl`       | web, phone       | A file cannot be attached                                                   | tools   | missing     |
| `attachments.delete`                | web, phone       | A removed attachment stays on disk                                          | tools   | missing     |

## Git

| Method                         | Needed by  | Without it the web app shows                                                  | Session | State                                |
| ------------------------------ | ---------- | ----------------------------------------------------------------------------- | ------- | ------------------------------------ |
| `vcs.listRefs`                 | web, phone | The branch picker is empty                                                    | extra   | missing                              |
| `vcs.createRef`                | web, phone | The action fails with a message on "Create branch"                            | extra   | missing                              |
| `vcs.switchRef`                | web, phone | The action fails with a message when another branch is picked                 | extra   | missing                              |
| `vcs.pull`                     | web, phone | The action fails with a message on Pull                                       | extra   | missing                              |
| `vcs.init`                     | web, phone | The action fails with a message on "Initialize Git"                           | extra   | missing                              |
| `vcs.refreshStatus`            | web, phone | The status is up to 3 seconds old                                             | extra   | missing                              |
| `vcs.refreshBranch`            | web, phone | The branch name is up to 3 seconds old                                        | extra   | missing                              |
| `vcs.createWorktree`           | phone      | Nothing: no screen asks for it; a new thread makes its worktree on the server | extra   | missing                              |
| `vcs.removeWorktree`           | web, phone | The action fails with a message after a thread is deleted                     | extra   | missing                              |
| `git.runStackedAction`         | web, phone | The action fails with a message on Commit, Push and Create PR                 | extra   | missing                              |
| `git.resolvePullRequest`       | web, phone | A pasted pull request link does not open                                      | extra   | missing                              |
| `git.preparePullRequestThread` | web, phone | The action fails with a message when a thread is started from a pull request  | extra   | missing                              |
| `subscribeVcsStatus`           | web, phone | No git buttons                                                                | extra   | done before, without the remote part |
| `subscribeVcsBranch`           | web, phone | No branch name                                                                | extra   | done before, read once               |
| `subscribeWorktreeSetup`       | web, phone | No progress while a worktree is made                                          | extra   | missing                              |
| `worktreeSetup.cancel`         | web, phone | The action fails with a message                                               | extra   | missing                              |
| `review.getBranchCommits`      | web, phone | The review panel is empty                                                     | tools   | done before                          |
| `review.getDiffPreview`        | web, phone | The review panel is empty                                                     | tools   | done before                          |
| `review.getDiffFileContents`   | web, phone | Unchanged lines cannot be unfolded                                            | tools   | done before                          |

## Terminal and in-app browser

| Method                            | Needed by          | Without it the web app shows                 | Session | State               |
| --------------------------------- | ------------------ | -------------------------------------------- | ------- | ------------------- |
| `terminal.open`                   | web, phone         | The terminal does not work                   | tools   | missing             |
| `terminal.attach`                 | web, phone         | The terminal does not work                   | tools   | missing             |
| `terminal.observe`                | web, phone         | The terminal does not work                   | tools   | missing             |
| `terminal.write`                  | web, phone         | The terminal does not work                   | tools   | missing             |
| `terminal.resize`                 | web, phone         | The terminal does not work                   | tools   | missing             |
| `terminal.clear`                  | web, phone         | The terminal does not work                   | tools   | missing             |
| `terminal.close`                  | web, phone         | The terminal does not work                   | tools   | missing             |
| `subscribeTerminalMetadata`       | web, phone         | No running terminals are listed              | tools   | answers "none"      |
| `preview.open`                    | web, agents, phone | The action fails with a message on a link    | tools   | missing             |
| `preview.resize`                  | web, phone         | The in-app browser does not work             | tools   | missing             |
| `preview.adjust`                  | web, phone         | The in-app browser does not work             | tools   | missing             |
| `preview.close`                   | web, phone         | The in-app browser does not work             | tools   | missing             |
| `preview.reportStatus`            | web, phone         | The in-app browser does not work             | tools   | missing             |
| `preview.list`                    | web, phone         | No open pages after a reload                 | tools   | answers "none"      |
| `preview.reportProfiles`          | web                | Nothing visible                              | tools   | accepts and forgets |
| `preview.clearProfile`            | nothing any more   | Only on a hidden Settings page               | nobody  | missing             |
| `preview.stopLocalServer`         | nothing any more   | Nothing: no screen asks for it               | nobody  | missing             |
| `subscribePreviewEvents`          | web, phone         | The browser does not follow the server       | tools   | stays silent        |
| `subscribeHtmlPreviewTheme`       | web, phone         | HTML in a chat is not themed                 | tools   | answers "yes"       |
| `subscribeDiscoveredLocalServers` | web                | Local servers are not offered in the browser | tools   | missing             |

## Settings, accounts and server state

| Method                                | Needed by        | Without it the web app shows                                                     | Session | State                         |
| ------------------------------------- | ---------------- | -------------------------------------------------------------------------------- | ------- | ----------------------------- |
| `subscribeServerConfig`               | web, phone       | The app does not start                                                           | app     | done before, without settings |
| `subscribeServerLifecycle`            | web, phone       | The app does not start                                                           | app     | done before                   |
| `server.probe`                        | web, phone       | The app says it is reconnecting                                                  | app     | done before                   |
| `server.getConfig`                    | web, phone       | Checks of the connection fail                                                    | app     | missing                       |
| `server.getSettings`                  | agents           | Nothing: no screen asks for it                                                   | tools   | missing                       |
| `server.updateSettings`               | web, phone       | A changed setting is not kept                                                    | tools   | missing                       |
| `server.refreshProviders`             | web, phone       | The model list is not refreshed                                                  | app     | answers "none"                |
| `server.getProviderRuntimeModeLimits` | web, phone       | Nothing visible                                                                  | app     | answers "none"                |
| `server.getHostResources`             | nothing any more | Only for sharing work between computers, which is off                            | nobody  | done before                   |
| `server.reportClientActivity`         | web, phone       | Nothing visible                                                                  | app     | accepts and forgets           |
| `server.reportClientError`            | web, phone       | Nothing visible; errors of the app are not written down                          | extra   | missing                       |
| `server.setTelemetryTier`             | web              | Nothing visible: the app only ever turns telemetry off, and this server has none | extra   | missing                       |
| `server.checkSecretSource`            | web              | A secret reference in an account cannot be tested                                | tools   | missing                       |
| `server.upsertKeybinding`             | nothing any more | The shortcuts page is hidden; the file itself still counts                       | tools   | missing                       |
| `server.removeKeybinding`             | nothing any more | The shortcuts page is hidden                                                     | tools   | missing                       |
| `subscribeAuthAccess`                 | web, phone       | Paired devices are not listed in Settings                                        | app     | stays silent                  |
| `provider.auth.start`                 | web, phone       | Signing in and out in Settings                                                   | tools   | done                          |
| `provider.auth.complete`              | web, phone       | Signing in and out in Settings                                                   | tools   | done                          |
| `provider.auth.respond`               | web, phone       | Signing in and out in Settings                                                   | tools   | done                          |
| `provider.auth.cancel`                | web, phone       | Signing in and out in Settings                                                   | tools   | done                          |
| `provider.auth.removeMethod`          | web, phone       | Signing in and out in Settings                                                   | tools   | done                          |
| `provider.auth.logout`                | web, phone       | Signing in and out in Settings                                                   | tools   | done                          |
| `provider.auth.subscribe`             | web, phone       | Signing in and out in Settings                                                   | tools   | done                          |
| `provider.install.start`              | web              | An agent program cannot be installed from Settings                               | tools   | missing                       |
| `provider.install.cancel`             | web              | An agent program cannot be installed from Settings                               | tools   | missing                       |
| `provider.install.subscribe`          | web              | An agent program cannot be installed from Settings                               | tools   | missing                       |
| `provider.install.remove`             | web              | An agent program cannot be installed from Settings                               | tools   | missing                       |
| `provider.chatgpt.reconnect-profile`  | web              | A Codex account cannot be connected again                                        | tools   | missing                       |
| `provider.chatgpt.import-profile`     | web              | A Codex account cannot be added                                                  | tools   | missing                       |
| `provider.chatgpt.handoff.subscribe`  | web              | A Codex account cannot be added                                                  | tools   | missing                       |
| `provider.consumeResetCredit`         | web, phone       | The action fails with a message in the usage panel                               | tools   | missing                       |
| `provider.uploadFeedback`             | web, phone       | The /feedback command fails                                                      | tools   | done                          |
| `server.updateProvider`               | phone            | Nothing: no screen asks for it                                                   | tools   | missing                       |

## Agents: requests, tools and hand over

| Method                                 | Needed by                        | Without it the web app shows                           | Session | State   |
| -------------------------------------- | -------------------------------- | ------------------------------------------------------ | ------- | ------- |
| `secrets.answerRequest`                | web, phone                       | A secret an agent asks for cannot be given             | extra   | missing |
| `secrets.storePasted`                  | web, phone                       | Only a value, not a name from a password manager       | extra   | done    |
| `agentFeedback.answerRequest`          | web, phone                       | The feedback card of an agent cannot be answered       | extra   | missing |
| `provider.mcpSignIn.start`             | web, phone                       | The sign-in card of a tool does not work               | extra   | missing |
| `provider.mcpSignIn.complete`          | web, phone                       | The sign-in card of a tool does not work               | extra   | missing |
| `mcpGateway.servers`                   | web, phone                       | The sign-in card of a tool does not work               | extra   | missing |
| `mcpGateway.serverIcons`               | web, phone                       | Tool calls show a plain icon                           | extra   | missing |
| `mcpGateway.signIn.start`              | phone                            | Nothing: no screen asks for it                         | extra   | missing |
| `mcpGateway.signIn.complete`           | phone                            | Nothing: no screen asks for it                         | extra   | missing |
| `mcpGateway.signOut`                   | phone                            | Nothing: no screen asks for it                         | extra   | missing |
| `mcpApps.callTool`                     | web, phone                       | A tool that brings its own small screen stays blank    | extra   | missing |
| `mcpApps.toolInfo`                     | web, phone                       | A tool that brings its own small screen stays blank    | extra   | missing |
| `mcpApps.readResource`                 | web, phone                       | A tool that brings its own small screen stays blank    | extra   | missing |
| `mcpApps.updateModelContext`           | web, phone                       | A tool that brings its own small screen stays blank    | extra   | missing |
| `tools.list`                           | nothing any more                 | The Tools page is hidden                               | nobody  | missing |
| `tools.agentMcpServers`                | phone                            | Nothing: no screen asks for it                         | nobody  | missing |
| `agentSessions.scan`                   | nothing any more                 | Nothing: no screen asks for it                         | nobody  | missing |
| `agentSessions.import`                 | nothing any more                 | Nothing: no screen asks for it                         | nobody  | missing |
| `scheduledTasks.subscribe`             | web, agents, phone               | A message from a scheduled task does not name the task | extra   | missing |
| `scheduledTasks.upsert`                | phone; agents reach it as a tool | The page is hidden, so nothing                         | extra   | missing |
| `scheduledTasks.setEnabled`            | phone; agents reach it as a tool | The page is hidden, so nothing                         | extra   | missing |
| `scheduledTasks.delete`                | phone; agents reach it as a tool | The page is hidden, so nothing                         | extra   | missing |
| `scheduledTasks.runNow`                | phone; agents reach it as a tool | The page is hidden, so nothing                         | extra   | missing |
| `scheduledTasks.rotateWebhookToken`    | phone; agents reach it as a tool | The page is hidden, so nothing                         | extra   | missing |
| `scheduledTasks.listWebhookDeliveries` | nothing any more                 | The page is hidden                                     | nobody  | missing |
| `scheduledTasks.getWebhookDelivery`    | nothing any more                 | The page is hidden                                     | nobody  | missing |
| `workflows.get`                        | web                              | A workflow thread has no step list                     | extra   | missing |
| `workflows.subscribe`                  | phone; agents reach it as a tool | The screen is hidden                                   | extra   | missing |
| `workflows.counts`                     | phone; agents reach it as a tool | The screen is hidden                                   | extra   | missing |
| `workflows.about`                      | phone; agents reach it as a tool | The screen is hidden                                   | extra   | missing |
| `workflows.answer`                     | phone; agents reach it as a tool | The screen is hidden                                   | extra   | missing |
| `workflows.resume`                     | phone; agents reach it as a tool | The screen is hidden                                   | extra   | missing |
| `workflows.cancel`                     | phone; agents reach it as a tool | The screen is hidden                                   | extra   | missing |
| `workflows.getDefinition`              | nothing any more                 | The screen is hidden                                   | nobody  | missing |
| `workflows.saveDefinition`             | nothing any more                 | The screen is hidden                                   | nobody  | missing |
| `workflows.deleteDefinition`           | nothing any more                 | The screen is hidden                                   | nobody  | missing |
| `homeWidgets.subscribe`                | phone                            | Nothing: no screen asks for it                         | nobody  | missing |
| `homeWidgets.delete`                   | phone                            | Nothing: no screen asks for it                         | nobody  | missing |
| `homeWidgets.applyEdits`               | phone                            | Nothing: no screen asks for it                         | nobody  | missing |

## Pull requests

| Method                                        | Needed by        | Without it the web app shows                              | Session | State   |
| --------------------------------------------- | ---------------- | --------------------------------------------------------- | ------- | ------- |
| `pullRequests.summary`                        | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.routing`                        | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.routingIdentity`                | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.stack`                          | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.linkedThreads`                  | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.detail`                         | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.preview`                        | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.checks`                         | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.activity`                       | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.artifacts`                      | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.threadComments`                 | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.diffFileContents`               | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.filesViewed`                    | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.changeBreakdown`                | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.reviewerCandidates`             | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.labelCandidates`                | web, phone       | The pull request panel shows an error                     | extra   | missing |
| `pullRequests.list`                           | web, phone       | The list of pull requests stays empty                     | extra   | missing |
| `pullRequests.listStats`                      | web, phone       | The list of pull requests stays empty                     | extra   | missing |
| `pullRequests.filterOptions`                  | web, phone       | The list of pull requests stays empty                     | extra   | missing |
| `pullRequests.setFilesViewed`                 | web, phone       | The action fails with a message in the pull request panel | extra   | missing |
| `pullRequests.runAction`                      | web, phone       | The action fails with a message in the pull request panel | extra   | missing |
| `pullRequests.update`                         | web, phone       | The action fails with a message in the pull request panel | extra   | missing |
| `pullRequests.comment`                        | web, phone       | The action fails with a message in the pull request panel | extra   | missing |
| `pullRequests.updateComment`                  | web, phone       | The action fails with a message in the pull request panel | extra   | missing |
| `pullRequests.submitReview`                   | web, phone       | The action fails with a message in the pull request panel | extra   | missing |
| `pullRequests.replyToThread`                  | web, phone       | The action fails with a message in the pull request panel | extra   | missing |
| `pullRequests.setThreadResolution`            | web, phone       | The action fails with a message in the pull request panel | extra   | missing |
| `pullRequests.setReaction`                    | web, phone       | The action fails with a message in the pull request panel | extra   | missing |
| `pullRequests.requestReviewers`               | web, phone       | The action fails with a message in the pull request panel | extra   | missing |
| `pullRequests.setLabels`                      | web, phone       | The action fails with a message in the pull request panel | extra   | missing |
| `pullRequests.reviewGuide`                    | nothing any more | Review guides are hidden                                  | nobody  | missing |
| `pullRequests.generateReviewGuide`            | nothing any more | Review guides are hidden                                  | nobody  | missing |
| `pullRequests.invalidate`                     | web, phone       | Refresh does nothing                                      | extra   | missing |
| `pullRequests.reportState`                    | web, phone       | Nothing visible                                           | extra   | missing |
| `pullRequests.subscribeRefreshes`             | web, phone       | The panel does not refresh by itself                      | extra   | missing |
| `pullRequests.subscribeLinkedThreadRefreshes` | web, phone       | The panel does not refresh by itself                      | extra   | missing |

## Projects from GitHub

| Method                            | Needed by        | Without it the web app shows                                   | Session | State   |
| --------------------------------- | ---------------- | -------------------------------------------------------------- | ------- | ------- |
| `subscribeProjectClones`          | web, phone       | No progress of a clone                                         | extra   | done    |
| `projectClone.start`              | web, phone       | The action fails with a message when a repository is cloned    | extra   | done    |
| `projectClone.cancel`             | web, phone       | The action fails with a message                                | extra   | done    |
| `projectClone.retry`              | web, phone       | The action fails with a message                                | extra   | done    |
| `sourceControl.publishRepository` | web, phone       | The action fails with a message on "Publish"                   | extra   | missing |
| `sourceControl.appAccess`         | web, phone       | No hint when GitHub lacks access                               | extra   | missing |
| `sourceControl.starred`           | web              | The question for a GitHub star never shows                     | nobody  | missing |
| `sourceControl.star`              | web              | The question for a GitHub star never shows                     | nobody  | missing |
| `sourceControl.lookupRepository`  | web, phone       | A typed repository is not checked before cloning               | extra   | missing |
| `server.discoverSourceControl`    | web, phone       | Cloning from GitHub is not offered                             | extra   | missing |
| `sourceControl.publishHost`       | nothing any more | Nothing: no screen asks for it                                 | extra   | missing |
| `sourceControl.signInStart`       | phone            | GitHub sign-in is on a hidden page                             | nobody  | missing |
| `sourceControl.signInWait`        | phone            | GitHub sign-in is on a hidden page                             | nobody  | missing |
| `sourceControl.signInCancel`      | phone            | GitHub sign-in is on a hidden page                             | nobody  | missing |
| `sourceControl.cloneRepository`   | nothing any more | Nothing: no screen asks for it; replaced by projectClone.start | nobody  | missing |

## Not planned

| Method                                     | Needed by                               | Without it the web app shows                                          | Session | State              |
| ------------------------------------------ | --------------------------------------- | --------------------------------------------------------------------- | ------- | ------------------ |
| `cloud.getRelayClientStatus`               | phone                                   | Hidden without T3 Connect                                             | nobody  | missing            |
| `cloud.installRelayClient`                 | phone                                   | Hidden without T3 Connect                                             | nobody  | missing            |
| `device.action`                            | phone                                   | Devices are hidden                                                    | nobody  | missing            |
| `device.close`                             | phone                                   | Devices are hidden                                                    | nobody  | missing            |
| `device.configure`                         | phone                                   | Devices are hidden                                                    | nobody  | missing            |
| `device.detail`                            | phone                                   | Devices are hidden                                                    | nobody  | missing            |
| `device.easAccount`                        | phone                                   | Devices are hidden                                                    | nobody  | missing            |
| `device.list`                              | phone                                   | Devices are hidden                                                    | nobody  | missing            |
| `device.open`                              | phone                                   | Devices are hidden                                                    | nobody  | missing            |
| `device.shutdown`                          | phone                                   | Devices are hidden                                                    | nobody  | missing            |
| `device.simlockIdentity`                   | phone                                   | Devices are hidden                                                    | nobody  | missing            |
| `device.testHost`                          | phone                                   | Devices are hidden                                                    | nobody  | missing            |
| `guestShare.create`                        | phone                                   | Hidden without T3 Connect                                             | nobody  | missing            |
| `issueTrackers.bindProject`                | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issueTrackers.connect`                    | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issueTrackers.list`                       | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issues.candidates`                        | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issues.comment`                           | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issues.comments`                          | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issues.create`                            | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issues.detail`                            | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issues.linkedThreads`                     | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issues.list`                              | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issues.react`                             | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issues.setState`                          | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issues.summaries`                         | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issues.templates`                         | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `issues.update`                            | phone                                   | Issues are hidden                                                     | nobody  | missing            |
| `peerLinks.answerRequest`                  | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |
| `peerLinks.link`                           | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |
| `peerLinks.list`                           | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |
| `peerLinks.names`                          | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |
| `peerLinks.pairClient`                     | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |
| `peerLinks.pairLink`                       | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |
| `peerLinks.subscribeThread`                | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |
| `peerLinks.threadHistoryPage`              | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |
| `peerLinks.threadItem`                     | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |
| `peerLinks.unlink`                         | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |
| `server.acceptAcpRegistryUrlAuth`          | web, only for agents from the ACP list  | Those agents cannot be added                                          | nobody  | missing            |
| `server.checkOtlpEndpoint`                 | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.commitDesktopUpdate`               | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.deleteAcpRegistrySession`          | web, only for agents from the ACP list  | Those agents cannot be added                                          | nobody  | missing            |
| `server.disableAcpRegistryProvider`        | web, only for agents from the ACP list  | Those agents cannot be added                                          | nobody  | missing            |
| `server.getDatabaseStorage`                | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.getNpmRelease`                     | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.getProcessDiagnostics`             | the list behind RAM                     | Which programs use the memory                                         | extra   | there, memory only |
| `server.getProcessResourceHistory`         | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.getResourceTelemetryHistory`       | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.getStorageCleanupReport`           | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.getTraceDiagnostics`               | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.getUsageSummary`                   | web: the page Usage                     | Only Claude and Codex                                                 | nobody  | done               |
| `server.importAcpRegistrySession`          | web, only for agents from the ACP list  | Those agents cannot be added                                          | nobody  | missing            |
| `server.listAcpRegistryProviders`          | web, only for agents from the ACP list  | Those agents cannot be added                                          | nobody  | missing            |
| `server.listAcpRegistrySessions`           | web, only for agents from the ACP list  | Those agents cannot be added                                          | nobody  | missing            |
| `server.listTextGeneratorModels`           | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.logoutAcpRegistry`                 | web, only for agents from the ACP list  | Those agents cannot be added                                          | nobody  | missing            |
| `server.prepareAcpRegistryAgent`           | web, only for agents from the ACP list  | Those agents cannot be added                                          | nobody  | missing            |
| `server.prepareTriage`                     | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.reclaimDatabaseSpace`              | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.refreshUsageRates`                 | web: the page Usage                     |                                                                       | nobody  | done               |
| `server.retryResourceTelemetry`            | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.runStorageCleanup`                 | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.searchAcpRegistry`                 | web, only for agents from the ACP list  | Those agents cannot be added                                          | nobody  | missing            |
| `server.setAcpRegistryProvider`            | web, only for agents from the ACP list  | Those agents cannot be added                                          | nobody  | missing            |
| `server.signalProcess`                     | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.uninstallAcpRegistryManagedBinary` | web, only for agents from the ACP list  | Those agents cannot be added                                          | nobody  | missing            |
| `server.updateServer`                      | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `server.updateServerWithProgress`          | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `subscribeDeviceState`                     | phone                                   | Devices are hidden                                                    | nobody  | missing            |
| `subscribeResourceTelemetry`               | nothing any more                        | The page or feature is hidden                                         | nobody  | missing            |
| `threadHandoff.adopt`                      | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |
| `threadHandoff.cancel`                     | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |
| `threadHandoff.options`                    | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |
| `threadHandoff.start`                      | web, only with a second computer linked | Hidden without a second computer. `peerLinks.names` is asked at start | nobody  | missing            |

## HTTP routes

| Route                                                                                             | Needed by                                               | Without it the web app shows                      | Session | State               |
| ------------------------------------------------------------------------------------------------- | ------------------------------------------------------- | ------------------------------------------------- | ------- | ------------------- |
| `GET /.well-known/t3/environment`                                                                 | web, phone                                              | The app does not start                            | app     | done before         |
| `GET /api/auth/session`                                                                           | web, phone                                              | The app does not start                            | app     | done before         |
| `POST /api/auth/browser-session`, `POST /oauth/token`                                             | web, phone                                              | Nobody can sign in                                | app     | missing             |
| `POST /api/auth/websocket-ticket` and `/:use`                                                     | phone                                                   | Nothing: the web app uses its cookie              | app     | missing             |
| `POST /api/auth/pairing-token`, `pairing-links/revoke`, `clients/revoke`, `clients/revoke-others` | web, phone                                              | The buttons for paired devices in Settings fail   | app     | missing             |
| `POST /api/auth/connect-devices/*`                                                                | nothing without T3 Connect                              | Hidden                                            | nobody  | missing             |
| `GET /ws`                                                                                         | web, phone                                              | The app does not start                            | app     | done before         |
| `GET /api/orchestration/shell`                                                                    | web, phone                                              | A slower first list: the socket is used           | app     | missing             |
| `GET /api/orchestration/threads/:id`, `/bounded`                                                  | web, phone                                              | A slower first view: the socket is used           | app     | missing             |
| `GET /api/orchestration/threads/:id/history`                                                      | web, phone                                              | Older messages do not load                        | app     | done before         |
| `GET /api/orchestration/threads/:id/transcript`                                                   | web                                                     | A thread put into a message as context fails      | extra   | missing             |
| `GET /api/projects`, `POST /api/projects/mutate`                                                  | command line                                            | Nothing                                           | app     | missing             |
| `POST /api/pull-requests/diff`                                                                    | web, phone                                              | The Code tab of a pull request is empty           | extra   | missing             |
| `POST /api/shell-command`                                                                         | web                                                     | The `!` command fails                             | extra   | missing             |
| `POST /api/activity`                                                                              | web                                                     | Nothing visible; the activity log stays empty     | tools   | missing             |
| `GET, HEAD /api/assets/*`, `POST` of an upload                                                    | web, phone                                              | No images, no attachments                         | tools   | missing             |
| `GET, POST /api/preview-stream/*`, `POST /api/preview/open`                                       | web, agents                                             | No in-app browser                                 | tools   | missing             |
| `GET /api/preview/tunnel`                                                                         | phone                                                   | Nothing                                           | nobody  | missing             |
| `POST /api/observability/v1/traces`                                                               | web                                                     | Nothing                                           | app     | accepts and forgets |
| `GET /ws/voice`, `/api/voice/*`, speech audio                                                     | web, phone                                              | The microphone button and reading aloud fail      | extra   | missing             |
| `/mcp`, `/.well-known/oauth-*`, `/oauth/mcp/*`                                                    | agents                                                  | Agents have none of the tools below               | extra   | missing             |
| `/mcp/up/*`                                                                                       | agents                                                  | Agents cannot reach the MCP servers from Settings | extra   | missing             |
| `POST` of a scheduled task's webhook                                                              | other programs                                          | Nothing                                           | nobody  | missing             |
| `/api/guest/*`, `/api/links/*`, `/api/device-hub/*`, `/api/connect/*`                             | nothing without a second computer, guests or T3 Connect | Hidden                                            | nobody  | missing             |
| `GET *` (the web app itself)                                                                      | web                                                     | Development uses Vite instead                     | app     | missing             |

## Tools for agents (`/mcp`)

All are for the "extra" session and all were missing at the start.

| Group                        | Tools                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| ---------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Other threads                | `orchestrator_capabilities`, `delegate_task`, `task_status`, `task_cancel`, `create_threads`, `t3_thread_list`, `t3_thread_read`, `t3_thread_update`, `t3_thread_send`, `t3_thread_wait`, `t3_thread_interrupt`, `t3_thread_force_stop`, `t3_thread_handoff`, `t3_thread_organize`, `t3_thread_group`, `t3_thread_configure`, `t3_thread_transfer`, `t3_thread_search`, `t3_thread_launch`, `t3_thread_import`, `t3_queue`, `t3_pending_request`, `t3_submit_output` |
| Projects and worktrees       | `t3_project_list`, `t3_project_read`, `t3_project_create`, `t3_project_update`, `t3_project_delete`, `t3_project_clone`, `t3_worktree_handoff`, `t3_worktree_status`, `t3_worktree_list`                                                                                                                                                                                                                                                                             |
| Waiting and schedules        | `t3_background_wait`, `schedule_task`, `list_scheduled_tasks`, `delete_scheduled_task`, `run_scheduled_task_now`, `t3_workflow`, `t3_workflow_stop`                                                                                                                                                                                                                                                                                                                  |
| Pull requests                | `link_pull_request(s)`, `unlink_pull_request(s)`, `list_thread_pull_requests`, `watch_pull_request`, `unwatch_pull_request`, `pull_request_read`, `_list`, `_create`, `_update`, `_respond`, `_review`, `_merge`, `ci_logs`, `ci_rerun`, `write_pull_request_guides`, `read_pull_request_guide`                                                                                                                                                                      |
| In-app browser               | `preview_status`, `_open`, `_navigate`, `_resize`, `_dialog`, `_set_appearance`, `_snapshot`, `_act`, `_evaluate`, `_wait_for`, `_recording_start`, `_recording_stop`, `t3_preview_list`, `t3_preview_close`, `html_preview`                                                                                                                                                                                                                                         |
| Settings and requests        | `t3_environment_read`, `t3_environment_preferences_update`, `t3_mcp_servers_read`, `t3_mcp_server_update`, `t3_theme_read`, `t3_theme_set`, `request_secret`, `t3_feedback`, `t3_attachment_prepare_upload`, `t3_attachment_discard`, `t3_thread_send_attachments`                                                                                                                                                                                                   |
| Not planned: hidden features | issues (8 tools), devices (4), phone widgets (3), linked computers (3)                                                                                                                                                                                                                                                                                                                                                                                               |
