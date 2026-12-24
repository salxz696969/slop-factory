# Differences between the Rust server and today's app

Found by doing the same steps in the real web app on both servers, side by side, on two copies of the same made-up data and with the same stand-in agents (see `trial/compare/`). Rust server: commit `5e121438` (some items `68545b1a`) of `cloud/rust-app`. The newest state of this list is on `cloud/rust-compare`.

A difference counts as a bug in the Rust server. **Serious**: something the owner uses does not work, or data is lost. **Medium**: something is missing or visibly different. **Small**: a word, a number, or a record nobody sees at once. "Where" is the likely place, found by reading and not by fixing.

## Serious

### 1. Going back to an earlier message does not work

- **Steps:** click the pencil "Edit from here" under one of your messages, then "Revert and keep changes". For "Revert files too", do it in a thread with its own worktree.
- **Today:** the message and everything after it disappear, and its text is back in the message box. With "Revert files too", a file that the agent made is gone too. The next message goes on from there.
- **Rust:** "The Rust server does not do this yet: checkpoint.rollback." The messages and the file stay. The text is not put back, so what you type next is simply added at the end.
- **Where:** `rust/src/core/commands.rs` has no `checkpoint.rollback`. The part for the files is ready (`go_back` in `extra/checkpoints/service.rs`, see `EXTRA-NOTES.md`); the agent must take back its conversation first.

### 2. Find in a thread does nothing, and the words land in the message box

- **Steps:** open a thread, press Ctrl+F, type a word.
- **Today:** a search field opens at the top right, with "1/1", next and previous, and the thread moves to the place. The thread menu also has "Find in thread".
- **Rust:** nothing opens. What you type goes into the message box, so Enter would send it to the agent. The menu has no "Find in thread".
- **Where:** `orchestration.searchThread` and `searchThreadStream` are missing. Searching all threads in the command palette does work.

### 3. Fork and side chat do not work

- **Steps:** click "Fork from this response" under a reply. Or Ctrl+Alt+B, "Side chat".
- **Today:** a new thread "… fork" opens with the conversation so far and "Forked from conversation". A side chat opens in the right panel with "Context from …".
- **Rust:** "The Rust server does not do this yet: thread.fork." The buttons are there.
- **Where:** `rust/src/core/commands.rs`, no `thread.fork`. Both buttons use the same command.

### 4. An attached file keeps loading, and the agent gets a wrong id

- **Steps:** attach `notes.txt`, type a message, send.
- **Today:** the file name in the message has a paper clip and can be clicked. The agent is told the id under which the file is kept.
- **Rust:** the name in the message shows a circle that keeps turning and cannot be clicked. The agent is told `attachmentId: pending-…`, an upload that no longer exists under that name. The card above the message, and the path the agent gets, are right.
- **Where:** `core/commands.rs` (about line 100) and `core/launch.rs` (about line 226) put the claimed files in `attachments`, but leave the old ids in `context.records[].attachmentId` of the message.

### 5. The in-app browser is off

- **Steps:** Ctrl+Alt+B.
- **Today:** "Browser" and "Open browser in a profile" can be clicked. A PDF in the file viewer has "Open file in preview browser".
- **Rust:** "Browser" is gray, and the button for the PDF is missing.
- **Where:** `apps/server/src/preview/`; the capability `serverBrowser` is not reported.

### 6. Changing the agent in a thread leaves out what the first one did

- **Steps:** let Codex answer, choose Claude in the same thread, send another message. The same happens when Claude no longer has its conversation.
- **Today:** the thread shows a line "Context handoff 6 Luna → Sonnet 5.6". The new agent gets the messages, **the commands with their output and the changed files**, and how to read more. Back at the first agent, only what it missed is sent.
- **Rust:** no line in the thread. The new agent gets only the messages, so it does not know which commands ran or which files changed. Back at the first agent, everything is sent again.
- **Where:** `prompt::earlier` in `rust/src/core/prompt.rs`; the original is `ContextHandoffService.ts`, with the tables `context_handoffs` and `context_transfers` and an entry `handoff` in the thread.

## Medium

### 7. No plan limits

- **Steps:** look at the right end of the bar at the bottom, then at the Usage page.
- **Today:** the limits of the account in use, or "Codex: No limits reported." and "Claude: This account has no subscription limits."
- **Rust:** the bar is empty, and Usage says "None of your agents reports a plan limit."
- **Where:** `rust/src/core/providers.rs`: the accounts have no `usageLimits`, and `server.refreshProviders` ignores `usageLimitsCommand`.

### 8. Settings: sign in, plan and version

- **Steps:** Settings, one account after the other, then down to the computer.
- **Today:** "Signed in as", "Sign-in method", "Change account" and "Sign out". The plan is "ChatGPT Pro 200 Subscription". The version is "0.1.17", "Up to date".
- **Rust:** the Account part is missing, the plan is "ChatGPT Pro Subscription", and the version is "0.1.0" with a button "Copy relaunch command".
- **Where:** `core/providers.rs` (`canAuthenticate: false`, the plan's name), `config.rs` (the version is that of `Cargo.toml`). The `provider.auth.*` methods are missing.

### 9. Less in the "/" menu

- **Steps:** type `/` in the message box.
- **Today:** also `/secret`, `/clear`, `/goal`, `/feedback` and `/usage-limits`.
- **Rust:** these five are missing.
- **Where:** capabilities and account details that are not reported: `freshContext` for `/clear`, the goal and feedback support of Codex, `usageLimits`.

### 10. No microphone, no secrets

- **Steps:** look at the message box.
- **Today:** a microphone, and "Attach files or a secret" behind the paper clip.
- **Rust:** no microphone, and only "Attach files".
- **Where:** capabilities `voiceTranscription` and `cloudVoiceTranscription`, and the `secrets.*` methods.

### 11. The branch of a new worktree gets no name

- **Steps:** choose "New worktree" under the message box and send a message.
- **Today:** a model makes a name for the branch, as it does for the title. When that fails, the thread says "Could not rename the worktree branch, so it stays t3/…".
- **Rust:** the branch stays `t3/…` without a word. The title is made, as it should.
- **Where:** `generateBranchName` in the original; nothing like it in `core/launch.rs`.
- **Not seen:** the stand-ins only make titles, so a made branch name was not compared.

### 12. A thread does not know its branch

- **Steps:** start a thread in a project, then open the command palette (Ctrl+Shift+P).
- **Today:** "demo-shop · Local · main".
- **Rust:** "demo-shop · Local". Threads from before do show it.
- **Where:** `core/launch.rs` keeps `null` when the app names no branch. The original then reads the branch that is checked out (`launchBranch` in `ThreadLaunchService.ts`).

### 13. Finding files is stricter

- **Steps:** type `@cart` in the message box, or press Ctrl+P and type `cart`.
- **Today:** `cart.ts` first, then names that only look a little like it (`new-name.ts`, `standin.txt`, `checkout.ts`, …).
- **Rust:** only names that match. So a name with a typing mistake finds nothing.
- **Where:** `rust/src/search.rs`; the original also allows typing mistakes (`WorkspaceSearchIndex.ts`).

### 14. Two entries are missing from menus

- **"Move to project…"** in the thread menu (capability `threadWorkspaceMoves`, method `threads.moveWorkspace`).
- **"New project"**, "Start a new Git repository from a name", in the command palette and behind the + next to the project tabs (`projects.createNew`).

### 15. Advice to update an agent is missing

- **Steps:** open the model picker.
- **Today:** "Update the Codex CLI to v0.177.3 or newer to use GPT-6.3 Astra", with a button to Settings. Models that are used less are behind "Show more".
- **Rust:** no advice, and all models in one list.
- **Where:** `core/providers.rs`: `updateRequiredModels`, `compatibilityAdvisory` and the message about old programs are missing.

## Small

16. **A new worktree has another folder name:** `t3-db630180-f030cae24ddb9993` today, `t3-885d1f49` in Rust (`core/launch.rs`, `worktree`). Two projects or threads with the same start could meet in one folder.
17. **Files up to 2 GB are accepted,** where today's app stops at 50 MB (`fileAttachments.maxUploadBytes`; `attachments::MAX_FILE` against `PROVIDER_SEND_TURN_MAX_DIRECT_FILE_BYTES`).
18. **`GET /api/orchestration/threads/…/bounded` gives 404.** The app asks it first for a thread that was just started, and then falls back to the socket, so nobody sees it.
19. **The number of changed files** counts a renamed file once (5 instead of 6), and counts the lines of new files too (5 added instead of 2).
20. **After the server was stopped during a reply,** the original also keeps the state of the files at the end of the reply that was cut off (checkpoint 1 without a run number). Rust skips it, and the next one names it as its parent although it is not there. The changes of the next turn could then be missing or too many (`core/recovery.rs`, `extra/checkpoints/service.rs`).
21. **Stored records nobody sees:** almost no `provider-session.updated` events; the column `parent_checkpoint_id` is filled where the original leaves it empty (the text beside it is the same); `provider_threads` misses `nativeMetadata.claudeAttachmentBudget`, and has `contextUsage`, `goal` and `pendingBackgroundTasks` where the original has nothing; a queued message keeps `runs.explicitQueue` after it ran; a Claude reply that ended early still names a model.
22. **At its start** the original also prints a QR code, the address, the code alone and a link for the phone app. Rust prints only `pairingUrl:`.

## Not a difference after all

These looked different at first. They came from the way of testing, so nobody needs to look for them:

- Two servers never have the same ids, times, ports and folder names.
- The stand-in of Codex always reports the same number of tokens. The original then calls the use of a second turn "unavailable", and Rust "complete". The real program counts up.
- The stand-in of Claude has no memory. The original looks for the file of the conversation and starts a new one without it. `trial/compare/claude.mjs` keeps such a file now.

## Not compared yet

The in-app browser and everything behind it, pull requests, commit and push with a button, the phone app, more than one account of an agent, helper agents, Windows.

## The same on both

Checked in the web app, with the same words and the same picture, apart from what is above:

- Pairing link, first page, project tabs, the four groups and their numbers.
- Opening finished threads, loading the older messages of a thread with 45 turns, and its first message.
- Codex and Claude: a new thread, a second message, tools, a to-do list, an error, a reached limit, an agent that ends by itself, going on after each. Text arrives at the same pace (steps of 10 words).
- Stop and go on, a message during a reply, a message in the queue.
- Approval: approve, decline, the menu for more. A question with choices. The access modes. Effort.
- Rename, pin, archive, bring back with Ctrl+Z, mark as unread, delete a thread. Add a project through the folder picker.
- Title: made by the model, renamed, and made again from the menu.
- Settings: name of an account, switching one off and on; `settings.json` is the same afterwards. The activity log and the idea box, with the same lines in their files.
- Stopping the server in the middle of a reply, in the normal way and by force: the reply goes on by itself after the start, and the thread can go on.
- Threads that were quiet for 10 and 45 days are in the Archive after the start, and can be found.
- Choosing a branch, and making a new one.
- Two windows on one thread while a reply comes in. The output of a tool call.
- Terminal: type, split, a second one, resize, close, and still there after a reload.
- File viewer: Markdown, text, JSON, TypeScript, picture, PDF. Diffs: all scopes.
- The `!` command, in a thread. A thread in a new worktree.
