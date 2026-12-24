# Differences between the Rust server and today's app

Found by doing the same steps in the real web app on both servers, side by side, on two copies of the same made-up data and with the same stand-in agents (see `trial/compare/`). Rust server: commit `2be7dd42` of `cloud/rust-app`. The newest state of this list is on `cloud/rust-compare`.

A difference counts as a bug in the Rust server. **Serious**: something the owner uses does not work, or data is lost. **Medium**: something is missing or visibly different. **Small**: a word, a number, or a record nobody sees at once. "Where" is the likely place, found by reading and not by fixing.

## Serious

### 1. No setting can be saved

- **Steps:** Settings, change the display name of Codex, press Tab. Or switch Claude off.
- **Today:** the name changes at once, in every window, and stays after a reload.
- **Rust:** "Could not update provider instance. The Rust server does not do this yet." The old value stays.
- **Where:** `server.updateSettings` is missing. `rust/src/settings.rs` can only read, and `rust/src/config.rs` has the unused `send` for `settingsUpdated`.
- **Trap when you build it:** the app gets no settings from Rust (`settings: null`), so what it sends back leaves out what it never saw. Changing the name sent `{"displayName":"My Codex","driver":"codex"}` in Rust, and `{"config":{"binaryPath":"…"},"displayName":"My Codex",…}` in today's app. If only the saving is built, the first change **deletes the program path and every other saved value** of that account. Send the real settings first (number 2).

### 2. The app does not get the owner's settings

- **Steps:** open Settings with a program path saved in `settings.json`.
- **Today:** "Binary path" shows the saved path, and there is a button to reset the account to its defaults.
- **Rust:** the field is empty, as if nothing was saved. The same goes for every other saved setting: the app uses its own defaults.
- **Where:** `config.rs`, `server_config`, "`null` settings mean the app's defaults". The original removes secrets before it sends them (`apps/server/src/settingsSecrets.ts`).

### 3. The activity log and the idea box do not work

- **Steps:** press Alt+N, type an idea, press Enter. Then click "Activity and ideas" at the bottom left.
- **Today:** "Idea saved". The page shows times for projects, threads and panels, with Today and This week, and "Delete the log".
- **Rust:** "It could not be saved. Your text is still here, so try again." The page says "Your activity could not be read. Close this page and open it again." Each window also gets a 404 for `POST /api/activity` when it opens.
- **Where:** `apps/server/src/activity/` (`http.ts`, `ActivityLog.ts`, `IdeaBox.ts`, `ThreadActivity.ts`) has no Rust module.

### 4. Find in a thread does nothing, and the words land in the message box

- **Steps:** open a thread, press Ctrl+F, type a word.
- **Today:** a search field opens at the top right, with "1/1", next and previous, and the thread moves to the place. The thread menu also has "Find in thread".
- **Rust:** nothing opens. What you type goes into the message box, so Enter would send it to the agent. The menu has no "Find in thread".
- **Where:** `orchestration.searchThread` and `searchThreadStream` are missing. Searching all threads in the command palette does work.

### 5. Fork and side chat do not work

- **Steps:** click "Fork from this response" under a reply. Or Ctrl+Alt+B, "Side chat".
- **Today:** a new thread "… fork" opens with the conversation so far and "Forked from conversation". A side chat opens in the right panel with "Context from …".
- **Rust:** "The Rust server does not do this yet: thread.fork." The buttons are there.
- **Where:** `rust/src/core/commands.rs`, no `thread.fork`. Both buttons use the same command.

### 6. An attached file keeps loading, and the agent gets a wrong id

- **Steps:** attach `notes.txt`, type a message, send.
- **Today:** the file name in the message has a paper clip and can be clicked. The agent is told the id under which the file is kept.
- **Rust:** the name in the message shows a circle that keeps turning and cannot be clicked. The agent is told `attachmentId: pending-…`, an upload that no longer exists under that name. The card above the message, and the path the agent gets, are right.
- **Where:** `core/commands.rs` (about line 100) and `core/launch.rs` (about line 226) put the claimed files in `attachments`, but leave the old ids in `context.records[].attachmentId` of the message.

### 7. The in-app browser is off

- **Steps:** Ctrl+Alt+B.
- **Today:** "Browser" and "Open browser in a profile" can be clicked. A PDF in the file viewer has "Open file in preview browser".
- **Rust:** "Browser" is gray, and the button for the PDF is missing.
- **Where:** `apps/server/src/preview/`; the capability `serverBrowser` is not reported.

## Medium

### 8. No plan limits

- **Steps:** look at the right end of the bar at the bottom, then at the Usage page.
- **Today:** the limits of the account in use, or "Codex: No limits reported." and "Claude: This account has no subscription limits."
- **Rust:** the bar is empty, and Usage says "None of your agents reports a plan limit."
- **Where:** `rust/src/core/providers.rs`: the accounts have no `usageLimits`, and `server.refreshProviders` ignores `usageLimitsCommand`.

### 9. Settings: accounts, version and devices

- **Steps:** Settings, one account after the other, then down to the computer.
- **Today:** "Signed in as", "Sign-in method", "Change account" and "Sign out". The plan is "ChatGPT Pro 200 Subscription". The version is "0.1.17", "Up to date". "Authorized clients" shows the number of devices.
- **Rust:** the Account part is missing, the plan is "ChatGPT Pro Subscription", the version is "0.1.0" with a button "Copy relaunch command", and "Authorized clients" stays on "Loading…" for ever. The `provider.auth.*` methods are missing.
- **Where:** `core/providers.rs` (`canAuthenticate: false`, the plan's name), `config.rs` (the version is that of `Cargo.toml`, and `subscribeAuthAccess` never answers).

### 10. Less in the "/" menu

- **Steps:** type `/` in the message box.
- **Today:** also `/secret`, `/clear`, `/goal`, `/feedback` and `/usage-limits`.
- **Rust:** these five are missing.
- **Where:** capabilities and account details that are not reported: `freshContext` for `/clear`, the goal and feedback support of Codex, `usageLimits`.

### 11. No microphone, no secrets

- **Steps:** look at the message box.
- **Today:** a microphone, and "Attach files or a secret" behind the paper clip.
- **Rust:** no microphone, and only "Attach files".
- **Where:** capabilities `voiceTranscription` and `cloudVoiceTranscription`, and the `secrets.*` methods.

### 12. Titles stay the first words

- **Steps:** send a first message in a new thread.
- **Today:** the title shows a small sign while a model makes a short one. In a new worktree the branch gets a name in the same way.
- **Rust:** the title stays the first words, and the branch stays `t3/…`.
- **Where:** nothing makes titles; `thread.titleRegeneration` and `titleRenamed` are never written.
- **Not seen:** the stand-ins do not answer the question for a title, so the made title itself was not compared.

### 13. A thread does not know its branch

- **Steps:** start a thread in a project, then open the command palette (Ctrl+Shift+P).
- **Today:** "demo-shop · Local · main".
- **Rust:** "demo-shop · Local". Threads from before do show it.
- **Where:** `core/launch.rs` keeps `null` when the app names no branch. The original then reads the branch that is checked out (`launchBranch` in `ThreadLaunchService.ts`).

### 14. Finding files is stricter

- **Steps:** type `@cart` in the message box, or press Ctrl+P and type `cart`.
- **Today:** `cart.ts` first, then names that only look a little like it (`new-name.ts`, `standin.txt`, `checkout.ts`, …).
- **Rust:** only names that match. So a name with a typing mistake finds nothing.
- **Where:** `rust/src/search.rs`; the original also allows typing mistakes (`WorkspaceSearchIndex.ts`).

### 15. Two entries are missing from menus

- **"Move to project…"** in the thread menu (capability `threadWorkspaceMoves`, method `threads.moveWorkspace`).
- **"New project"**, "Start a new Git repository from a name", in the command palette and behind the + next to the project tabs (`projects.createNew`).

### 16. Advice to update an agent is missing

- **Steps:** open the model picker.
- **Today:** "Update the Codex CLI to v0.177.3 or newer to use GPT-6.3 Astra", with a button to Settings. Models that are used less are behind "Show more".
- **Rust:** no advice, and all models in one list.
- **Where:** `core/providers.rs`: `updateRequiredModels`, `compatibilityAdvisory` and the message about old programs are missing.

## Small

17. **A new worktree has another folder name:** `t3-db630180-f030cae24ddb9993` today, `t3-885d1f49` in Rust (`core/launch.rs`, `worktree`). Two projects or threads with the same start could meet in one folder.
18. **Files up to 2 GB are accepted,** where today's app stops at 50 MB (`fileAttachments.maxUploadBytes`; `attachments::MAX_FILE` against `PROVIDER_SEND_TURN_MAX_DIRECT_FILE_BYTES`).
19. **`GET /api/orchestration/threads/…/bounded` gives 404.** The app asks it first for a thread that was just started, and then falls back to the socket, so nobody sees it.
20. **The number of changed files** counts a renamed file once (5 instead of 6), and counts the lines of new files too (5 added instead of 2).
21. **Stored records** (nobody sees them at once): `provider-session.updated` events are missing; `checkpoint 0` has itself as its parent, where the original has none; `provider_threads` misses `nativeMetadata.claudeAttachmentBudget`; `runs.explicitQueue` is kept on a queued message, where the original leaves it out after it ran; a Claude reply that ended early still names a model.

## The same on both

Checked in the web app, with the same words and the same picture, apart from what is above:

- Pairing link, first page, project tabs, the four groups and their numbers.
- Opening finished threads, loading the older messages of a thread with 45 turns, and its first message.
- Codex and Claude: a new thread, a second message, tools, a to-do list, an error, a reached limit, an agent that ends by itself, going on after each. Text arrives at the same pace (steps of 10 words).
- Stop and go on, a message during a reply, a message in the queue.
- Approval: approve, decline, the menu for more. A question with choices. The access modes. Effort.
- Rename, pin, archive, delete a thread. Add a project through the folder picker.
- Terminal: type, split, a second one, resize, close, and still there after a reload.
- File viewer: Markdown, text, JSON, TypeScript, picture, PDF. Diffs: all scopes.
- The `!` command, in a thread. A thread in a new worktree.
