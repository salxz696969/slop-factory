# Differences from today's app

The first part is about the Rust server, the second about [the Electron version](#the-electron-version), which has almost none.

## The Rust server

Found by doing the same steps in the real web app on both servers, side by side, on two copies of the same made-up data and with the same stand-in agents (see `trial/compare/`). Rust server: commit `1505713e` of `cloud/rust-app`, and `e785f503` for the conversations, the settings, the restart and the page Usage. The newest state of this list is on `cloud/rust-compare`.

A difference counts as a bug in the Rust server. **Serious**: something the owner uses does not work, or data is lost. **Medium**: something is missing or visibly different. **Small**: a word, a number, or a record nobody sees at once. "Where" is the likely place, found by reading and not by fixing. "Check" names the file in `trial/compare/steps/` that shows it: `trial/compare/sandbox.sh node trial/compare/run.mjs 19-` runs one.

### Serious

#### 1. An agent that takes over does not know what was done before

- **Steps:** let Codex use tools, choose Claude in the same thread, send another message. The same happens after a fork, after "Edit from here", and when Claude no longer has its conversation.
- **Today:** the thread shows a line "Context handoff 6 Luna → Sonnet 5.6". The new agent gets the messages, **the commands with their output and the changed files**, and is told how to read more. Back at the first agent, only what it missed is sent.
- **Rust:** no line in the thread. The new agent gets only the messages, so it does not know which commands ran or which files changed. Back at the first agent, the old messages are sent again. After "Edit from here" the original simply goes on in the same conversation of Claude up to that point, while Rust starts a new one and sends the earlier messages as text.
- **Where:** `prompt::earlier` in `rust/src/core/prompt.rs`; the original is `ContextHandoffService.ts`, with the tables `context_handoffs` and `context_transfers` and an entry `handoff` in the thread.
- **Check:** `18-switch-agent`, `13-lost`, `08-fork`, `19-edit`.

#### 2. The in-app browser is off

- **Steps:** Ctrl+Alt+B.
- **Today:** "Browser" and "Open browser in a profile" can be clicked. A PDF in the file viewer has "Open file in preview browser".
- **Rust:** "Browser" is gray, and the button for the PDF is missing. (`rust/README.md` says that today's app needs the desktop program for this. That is not so: its server runs the browser and sends pictures of the page.)
- **Where:** `apps/server/src/preview/`; the capability `serverBrowser` is not reported.
- **Check:** `30-browser`, and `11-files` for the PDF.

#### 3. The page Usage says that everything cost $0.00

- **Steps:** the button "Usage" at the bottom of the thread list, then "Cost" or "Tokens".
- **Today:** the question "Show agent usage?" for each agent, and after that what its sessions used.
- **Rust:** no question. It says "$0.00" and "0 sessions" at once, as if that were the truth, whatever the agents did. A page that says it cannot do this would be better than a wrong number.
- **Where:** the method `server.getUsageSummary` is not there, and accounts do not report whether their usage may be read (`usageAccess`). `trial/MISSING.md` calls the method unused, but the page still asks for it.
- **Check:** `29-usage`.

### Medium

#### 4. A fork is a new conversation for the agent

- **Steps:** "Fork from this response" under a reply of Codex, then send a message.
- **Today:** Codex itself is asked to copy its conversation (`thread/fork`), so the copy knows everything. Only when that fails, the thread says so and the messages are handed over. A model then also makes a title for the copy.
- **Rust:** the copy is never asked for, so it always gets only the messages (number 1). The title stays "… fork". The circle with the used context is missing until the first answer, also in a side chat.
- **Where:** nothing in `rust/src` uses `thread/fork`, nor `forkSession` of Claude.
- **Not seen:** the stand-in of Codex cannot copy a conversation, so only the way without it was compared.
- **Check:** `08-fork`.

#### 5. No plan limits

- **Steps:** look at the right end of the bar at the bottom, then at the Usage page.
- **Today:** the limits of the account in use, or "Codex: No limits reported." and "Claude: This account has no subscription limits."
- **Rust:** the bar is empty, and Usage says "None of your agents reports a plan limit."
- **Where:** `rust/src/core/providers.rs`: the accounts have no `usageLimits`, and `server.refreshProviders` ignores `usageLimitsCommand`.

#### 6. Signing in and out is missing in Settings

- **Steps:** Settings, an account.
- **Today:** "Signed in as", "Sign-in method", "Change account" and "Sign out".
- **Rust:** this part is missing.
- **Where:** `core/providers.rs` (`canAuthenticate`), and the methods `provider.auth.*`.
- **Check:** `12-settings`.

#### 7. Less in the "/" menu

- **Steps:** type `/` in the message box.
- **Today:** also `/secret`, `/goal`, `/feedback` and `/usage-limits`.
- **Rust:** these four are missing.
- **Where:** the `secrets.*` methods, what an account says it can do, and number 5.
- **Check:** `15-composer`.

#### 8. No microphone, no secrets

- **Steps:** look at the message box.
- **Today:** a microphone, and "Attach files or a secret" behind the paper clip.
- **Rust:** no microphone, and only "Attach files".
- **Where:** capabilities `voiceTranscription` and `cloudVoiceTranscription`, and the `secrets.*` methods.

#### 9. The branch of a new worktree gets no name

- **Steps:** choose "New worktree" under the message box and send a message.
- **Today:** a model makes a name for the branch, as it does for the title. When that fails, the thread says "Could not rename the worktree branch, so it stays t3/…".
- **Rust:** the branch stays `t3/…` without a word.
- **Where:** `generateBranchName` in the original; nothing like it in `core/launch.rs`.
- **Not seen:** the stand-ins only make titles, so a made branch name was not compared.
- **Check:** `16-worktree`.

#### 10. Finding files is stricter

- **Steps:** type `@cart` in the message box, or press Ctrl+P and type `cart`.
- **Today:** `cart.ts` first, then names that only look a little like it (`new-name.ts`, `standin.txt`, `checkout.ts`, …).
- **Rust:** only names that match, so a name with a typing mistake may find nothing.
- **Where:** `rust/src/search.rs`; the original also allows typing mistakes (`WorkspaceSearchIndex.ts`).
- **Check:** `11-files`, `15-composer`.

#### 11. Archived threads stand in the command palette

- **Steps:** Ctrl+Shift+P, and look below the commands, where the threads are.
- **Today:** threads that went to the Archive days ago are not there. Typing finds them.
- **Rust:** they stand in the list, for example one of 10 and one of 45 days ago.
- **Why it matters more than it seems:** the original leaves these threads out of what it sends when the app opens, and sends them when somebody opens the Archive or searches. Rust always sends all of them. With hundreds of archived threads that costs time and memory in the window, so it also counts in the measurements.
- **Where:** the capability `shellOlderSettled`, the option `omitOlderSettled` of `orchestration.subscribeShell`, and the method `orchestration.getOlderSettledThreads`.
- **Check:** `02-lists`.

#### 12. No warning when the computer has too much to do

- **Steps:** keep every core of the processor busy for a while, for example with a large build.
- **Today:** an orange triangle at the bottom of the thread list, "… is overloaded". It also warns about memory, a slow disk and a full disk, and lists the threads that use the most.
- **Rust:** nothing.
- **Where:** the capability `hostPressure`, the message `hostPressureUpdated` in `subscribeServerConfig`, and `HostResources.ts`. `server.getHostResources` also leaves out the free space of the disks.
- **Check:** any run of all steps in the cloud, because it keeps the processor busy.

#### 13. After an error the thread stops 32 pixels before its end

- **Steps:** in a thread that is longer than the window, send a message that ends in an error (with the stand-ins "give an error" for Codex, "please die" for Claude).
- **Today:** the thread is at its end.
- **Rust:** it stops 32 pixels before the end and stays there, and the arrow "Next turn" can still be clicked. The same in each of six runs.
- **Where:** not found. The app is the same, so the order or the number of the updates at the end of a failed run must differ (`core/runs.rs`, `thread.rs`).
- **Check:** `05-codex` ("pixels to the end"), `04-claude`.

#### 14. Two entries are missing from menus

- **"Move to project…"** in the thread menu (capability `threadWorkspaceMoves`, method `threads.moveWorkspace`).
- **"New project"**, "Start a new Git repository from a name", in the command palette and behind the + next to the project tabs (`projects.createNew`).
- **Check:** `02-lists`.

#### 15. Advice to update Codex is missing

- **Steps:** open the model picker with a Codex that is too old for the newest model.
- **Today:** "Update the Codex CLI to v0.177.3 or newer to use GPT-6.3 Astra.", with a button "Provider settings". GPT-6 Sol is behind "Show more".
- **Rust:** no advice, and GPT-6 Sol is in the first list.
- **Where:** `core/providers.rs` works out `updateRequiredModels` for Claude, but gives an empty list for Codex.
- **Check:** `20-modes`, `23-accounts`.

### Small

16. **The panel for changes follows the folder by itself.** A new file shows up within a second in Rust. Today's app showed nothing new for 16 seconds, until you refresh. Nicer, but it is another behaviour, and it costs Rust a look at the folder every 3 seconds, which counts in the measurements (`11-live-changes`).
17. **The number of changed files** counts a renamed file once (5 instead of 6), and counts the lines of new files too (5 added instead of 2). Seen in the data only.
18. **A picture reaches Codex as the path of a file,** where the original sends the picture itself (`localImage` instead of `image`, `09-attachments`). The real Codex should read both. Try it on the laptop.
19. **After the server was stopped during a reply,** the original also keeps the state of the files at the end of the reply that was cut off (checkpoint 1 without a run number). Rust skips it, and the next one names it as its parent although it is not there. The changes of the next turn could then be missing or too many (`core/recovery.rs`, `extra/checkpoints/service.rs`, `13-restart`).
20. **`GET /api/orchestration/threads/…/bounded` gives 404.** The app asks it first for a thread that was just started, and then falls back to the socket, so nobody sees it.
21. **Stored records nobody sees:** almost no `provider-session.updated` events; the column `parent_checkpoint_id` is filled where the original leaves it empty (the text beside it is the same); `provider_threads` misses `nativeMetadata.claudeAttachmentBudget`, and has `contextUsage`, `goal` and `pendingBackgroundTasks` where the original has nothing; a queued message keeps `runs.explicitQueue` after it ran; a Claude reply that ended early still names a model; `search_text` is filled for each message with a link, where the original fills it only when the words of the link are written in code (searching finds the same); while a reply comes in, its text so far is stored more often as `message.updated`; when another agent takes over, the first one stays "ready" where the original has it "stopped"; deleting a thread stores `thread.deleted` twice and clears its records at once, where the original still had them a second later.
22. **At its start** the original also prints a QR code, the address, the code alone and a link for the phone app. Rust prints only `pairingUrl:`.
23. **Commit, push and pull,** which no button of this app uses. The results are the same. Rust does not pass on what Git's hooks print, and when the other side has newer commits it shows Git's own long answer instead of "The remote has commits this branch doesn't have. Pull or rebase, then push again." (`26-git-calls`).
24. **The open thread is sometimes marked as unread after a restart.** The server stops during a reply, starts again and finishes the reply by itself. In 2 of 6 tries the thread then had the green dot of an unread one, although it was on the screen. Never in today's app (`13-restart`).

### Fixed since the first list

Seen again in the web app and now the same: saving and showing settings, the activity log and the idea box, going back to an earlier message with and without the files, find in a thread, forks and side chats that open, the paper clip and the id of an attached file, titles made by a model, removing a worktree together with its thread, commit, push and pull, finding words in messages (parts, accents, typing mistakes, several words, quotes), the branch of a thread, the folder name of a worktree, the plan and the version in Settings.

### Not a difference after all

These looked different at first. They came from the way of testing, so nobody needs to look for them:

- The stand-in of Codex always reports the same number of tokens. The original then calls the use of a second turn "unavailable", and Rust "complete". The real program counts up.
- The stand-in of Claude has no memory. The original looks for the file of the conversation and starts a new one without it. `trial/compare/claude.mjs` keeps such a file now.
- The activity log once missed some messages in Rust, and once in today's app. The comparer closed its browser profiles too suddenly. When a window is closed in the normal way, both keep what was done just before (`28-activity-close`).
- Under load, the list in the panel for changes sometimes came a moment later in Rust. Six tries each gave the same middle time, about 1.3 seconds.

### Not compared yet

A page in the in-app browser (today's app downloads a browser for it first, and the sandbox has no network), pull requests (they need GitHub), a real sign-in, the phone app, helper agents, a made branch name, a plan that has limits, Windows, and the real Claude and Codex. No button for commit or push is on the screens of either server.

### The same on both

Checked in the web app, with the same words and the same picture, apart from what is above. In the order of `GOAL.md`:

1. Pairing link and first page. Signed in after a restart.
2. Project tabs, the four groups and their numbers. "My laptop" with its files and terminal. Adding a project through the folder picker and removing it.
3. A thread with 45 turns: its end, its older messages, its first message, and finding a word in it.
4. Claude: a new thread, tools, a to-do list, a reached limit, a program that ends by itself, and going on after each.
5. Codex: an answer, tools, an error, a second account. Text arrives at the same pace, in steps of 10 words.
6. Stop and go on, a message during a reply, a message in the queue.
7. Approve, decline, the menu for more, a question with choices, the access modes, effort.
8. Rename, title made again, pin, archive, bring back with Ctrl+Z, mark as unread, delete. Threads that were quiet for 10 and 45 days are in the Archive.
9. A picture and a text file with a message, and opening them.
10. Terminal: type, split, a second one, a lot of text, resize, close, and still there after a reload.
11. File viewer: Markdown, text, JSON, TypeScript, picture, PDF. Changes: all choices of what to compare. Choosing a branch and making one.
12. Settings: the name of an account, switching one off and on, with the same `settings.json` afterwards. Own shortcuts from `keybindings.json`.
13. The server stopped in the middle of a reply, in the normal way and by force: the reply goes on by itself, and so can the thread.
14. The activity log and the idea box, with the same lines in their files.
15. The `!` command. A thread in a new worktree, and deleting both. Finding words in messages. Two windows on one thread while a reply comes in. The output of a tool call.

## The Electron version

Commit `5ebc583b` of `cloud/electron-app`, built and started on Linux with a virtual screen, with all the steps above except `26-git-calls`. It holds the same server and the same web app, so only the window could differ. The words and the pictures were the same everywhere, also after closing and opening it in the middle of a reply, apart from these small things:

1. **The paper clip** says "Attach" and also offers a folder.
2. **Adding a project:** the folder picker has a button "Open in Files".
3. **Settings:** "Enable network access" can be switched on, and there is a part "Tailscale HTTPS". Today's app has the switch turned off for good, because its server was started for this computer only. Leave it off: it opens the app to the network.
4. **When the program is killed,** its server notices and stops in the normal way. The thread then says "the server shut down" instead of "the server restarted", and goes on by itself as well.

The in-app browser is another one: a real page in the window. It opened a page of this computer at once, where today's app first downloads a browser of its own, so the two could not be put side by side.

Not compared: the title bar, two windows with tabs of their own, voice input, the packed program for Windows, and the real Claude and Codex. The commits after `5ebc583b` only make the first start faster.
