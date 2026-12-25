> The review of the Rust only app (`rust-ui`) is in `trial/REVIEW-rust-only.md`. On this branch, start with that one.

# Reviews of the Rust server

Four reviews, numbered on. The first looked at commit b6bad8ff, the second at `rust/src/core` in 04e7c4f2, the third at everything the web app needs in 2be7dd42. Check each finding against the source, because it can be wrong or fixed already.

Every finding was checked against both sources in the night of 24 December, and **State** under it says what came out: of the first 62 findings 59 are fixed or were fixed already, 9 and 34 mostly, and 45 is open. The fourth review came at the end of that night, and all of it (63 to 73) is fixed. `rust/standins/check.mjs` tries 29 cases on a running server; the program from before this night passes 2 of the first 22.

## Fix first

#### 62. Critical — On Windows the thread list stays empty

**Rust:** `rust/src/home.rs:27` and `:122`, `rust/src/config.rs:31`, `rust/src/core/launch.rs:211`, `rust/src/core/projects.rs:344`  
**Original:** `apps/server/src/project/ManagedProjectFolders.ts:368`

Seen in the Windows program built from `a084ba42`, and the cause is still there in `80419328`. `home::real` keeps the `\\?\` mark that Windows puts before a real path, so the server reports `scratchWorkspaceRoot` as `\\?\C:\...\scratch`. The database of the original holds the project as `C:\...\scratch`. The app compares the two, does not recognise the project of the "My laptop" tab, and shows "No threads in My laptop yet", although the server sends every thread. The same comparison fails in `launch.rs` and `projects.rs`, so a second project can be made beside the first.

**State:** Fixed in the source of `e4b2fafa`, both in `home::real` and in `import`. Seen working in Wine with the Windows program built from `079932d2`: the app gets the same folder for "My laptop" as the thread list, also after an import. Not yet seen on real Windows.

**Confidence:** Confirmed by running it.  
**Smallest fix:** Pass the path that `home::real` finds through `crate::paths::plain`, and do the same with `from` in `import`: its check that one folder is not inside the other needs both paths in the same spelling. Add a test that runs on Windows paths, and check every other path that is sent to the app or compared with one from the database.

## Rust server review — `b6bad8ff`

**23 findings.** All are based on inspection of the Rust and TypeScript sources at the specified commit. Confidence ratings reflect static analysis. No runtime tests were performed.

### Security

#### 1. High — Other local users can obtain a full-access pairing code

- **Rust:** `rust/src/main.rs:349–353`, `rust/src/home.rs:89–114`, `rust/src/auth.rs:115–139`
- **TypeScript:** `apps/server/src/config.ts:195–223`
- **Failure:** Rust restricts the secrets directory but leaves the data directory and SQLite database subject to the process umask. On Linux, with a traversable parent directory and the usual `022` umask, another OS user can read threads and unused administrative pairing codes from SQLite. Redeeming a code grants terminal access.
- **Confidence:** High, conditional on filesystem permissions.
- **Fix:** Create and restrict the data directory to mode `0700` before creating the database or importing data.

**State:** Fixed in `3942c7f9`. The data folder gets mode 0700 before anything is made in it, also on import.

#### 2. High — Asset requests can bypass `filesystem:read`

- **Rust:** `rust/src/assets/mod.rs:260–273`, `321–330`, `465–478`, `521–535`
- **TypeScript:** `apps/server/src/auth/RpcAuthorization.ts:348–357`
- **Failure:** Authorization examines the raw resource tag, while the handler trims it. A session holding only `orchestration:read` can request `"media-file "` with an absolute file path and attachment disposition. Authorization accepts the weaker scope, and the handler creates a signed download URL.
- **Confidence:** High.
- **Fix:** Validate and decode the resource once, then use that decoded value for authorization and execution.

**State:** Fixed in `8e2b02c4`. The permission check and the handler decide on the same tag, exactly as it was sent.

#### 3. High — Relocated secrets directories bypass protected-file checks

- **Rust:** `rust/src/paths.rs:110–118`, `rust/src/assets/mod.rs:513–529`
- **TypeScript:** `apps/server/src/auth/serverInternalPaths.ts:15–26`
- **Failure:** Rust canonicalizes the data directory but checks its `secrets` child lexically. If that child is a symbolic link or Windows junction to another directory, the canonical signing-key path falls outside the exclusion. A filesystem-read session can obtain a signed download URL for it.
- **Confidence:** High, conditional on a relocated secrets directory.
- **Fix:** Canonicalize the secrets directory independently and compare canonical paths using Windows-aware containment.

**State:** Fixed in `8e2b02c4`. The real place of `secrets` is checked as well as its name.

#### 4. High — Windows UNC paths can trigger unintended network authentication

- **Rust:** `rust/src/paths.rs:13–20`, `rust/src/files.rs:449–466`, `rust/src/assets/mod.rs:840–856`, `rust/src/assets/pages.rs:47–49`, `90–101`
- **TypeScript:** `apps/server/src/workspace/WorkspaceFileSystem.ts:319–337`, `apps/server/src/assets/AssetAccess.ts:1176–1198`, `apps/server/src/assets/WorkspacePreviewRevisions.ts:118–121`
- **Failure:** Rust checks the original path for a network prefix. Home expansion can subsequently turn a path such as `~/\\server\share\file.txt` into a UNC path. A second route exists through an encoded UNC dependency in a signed HTML preview URL. Revision tracking resolves and opens the dependency before containment is checked. Both can cause Windows to authenticate to an unintended network host.
- **Confidence:** Medium-high from Windows path semantics.
- **Fix:** Check expanded paths for network prefixes and validate preview dependency containment before revision tracking touches the filesystem.

**State:** Fixed in `8e2b02c4`. The path is checked again after `~` is replaced, and a file outside the project is never looked at. Not tried on a real Windows.

#### 5. Medium — Revoked WebSocket sessions retain their permissions

- **Rust:** `rust/src/auth.rs:298–303`, `330–333`, `rust/src/rpc.rs:22`, `174–184`, `221–223`
- **TypeScript:** `apps/server/src/auth/SessionStore.ts:1288–1338`, `apps/server/src/ws.ts:5259–5272`
- **Failure:** Rust checks session validity every 15 seconds while processing requests using cached permissions. After re-pairing revokes the previous session, an older socket can continue issuing authorized operations until the next check. The original races the connection against session invalidation.
- **Confidence:** High.
- **Fix:** Publish revocation notifications and cancel affected sockets independently of their request-processing loops.

**State:** Mostly fixed before: the server already listened for revoked sessions. Since `c0702d29` that runs beside the requests, so a slow window cannot delay it.

#### 6. Medium — Invalid requests can put sensitive text into server logs

- **Rust:** `rust/src/terminal/mod.rs:182–183`, `1063`, `rust/src/registry.rs:163–168`
- **TypeScript:** `apps/server/src/ws.ts:5236–5243`, `.repos/effect/packages/effect/src/rpc/RpcServer.ts:955–980`, `1060–1079`
- **Failure:** A malformed terminal request containing a string in a numeric field produces a Serde deserialization error containing that string. Rust prints the complete error. The original RPC decoder returns the validation failure to the requesting client.
- **Confidence:** High.
- **Fix:** Return a sanitized validation error without logging the offending value.

**State:** Fixed in `3942c7f9`. A wrong request gets a plain answer, and the log never repeats a value.

### Data integrity and recovery

#### 7. High — Git operations can affect the wrong repository

- **Rust:** `rust/src/files.rs:94–114`, `rust/src/branches.rs:115–130`
- **TypeScript:** `apps/server/src/vcs/VcsProcess.ts:223–248`, `335–346`
- **Failure:** If the server inherits an absolute `GIT_DIR`, `GIT_WORK_TREE` or `GIT_INDEX_FILE`, switching branches in project B can operate on project A despite passing B's workspace check. The original removes inherited repository selectors for each Git invocation.
- **Confidence:** High.
- **Fix:** Remove inherited repository selectors centrally in `files::git`, preserving explicit selectors supplied by the checkpoint implementation.

**State:** Fixed in `da7c2b3a`, in both places that start Git.

#### 8. High — Failed checkpoint restores can destroy submodule staging

- **Rust:** `rust/src/extra/checkpoints/restore.rs:122–133`, `142–169`, `203–235`
- **TypeScript:** `apps/server/src/vcs/GitVcsDriver.ts:3090–3134`
- **Failure:** Rust backs up only the parent repository's index. If a rewind fails and recovery restores the saved checkpoint recursively, a submodule containing staged changes and additional unstaged edits can lose its original staging state. TypeScript recursively saves and restores submodule indexes.
- **Confidence:** High.
- **Fix:** Save and restore the indexes of populated submodules alongside the parent index.

**State:** Fixed in `bb28169d`. What is staged in submodules is saved and put back.

#### 9. High — Branch switching can disrupt a shared task-folder checkout

- **Rust:** `rust/src/branches.rs:135–171`
- **TypeScript:** `apps/server/src/git/sharedCheckoutGuard.ts:84–105`, `140–170`
- **Failure:** A thread can work in a task folder containing several repositories. Rust checks only the thread's project root or worktree against the Git root being switched. When the recorded folder contains several child repositories, that comparison misses an active thread using one of them.
- **Confidence:** High.
- **Fix:** Include the task folder's repositories and tracked project folders in the checkout-idle check.

**State:** Mostly fixed in `ecb04186`: task folders, tracked folders and repositories inside a project count too. Still open: folders that only a `.code-workspace` file lists, and repositories whose `.git` is a file.

#### 10. Medium — Large uploads can exhaust disk space

- **Rust:** `rust/src/attachments.rs:191–203`, `299–338`
- **TypeScript:** `apps/server/src/assets/AttachmentUpload.ts:164–198`, `240–253`
- **Failure:** With 1.5 GB of free space, Rust accepts an upload declaring a 2 GB file and starts writing it. Concurrent uploads can exhaust the disk used by SQLite and terminal histories. The original reserves space for large uploads and preserves a 1 GB reserve.
- **Confidence:** High.
- **Fix:** Check available disk space and atomically reserve the required capacity before accepting each large upload.

**State:** Fixed in `f2e9badd`. A large upload reserves its room and leaves 1 GB free. This needs one more package, `fs4`.

#### 11. Medium — Import discards existing terminal histories

- **Rust:** `rust/src/home.rs:12–19`, `159–165`, `rust/src/terminal/mod.rs:470–471`
- **TypeScript:** `apps/server/src/config.ts:183`, `apps/server/src/terminal/Manager.ts:3131–3153`
- **Failure:** Import excludes the entire `logs` directory. The original stores persistent terminal histories under `logs/terminals`. Starting Rust from an imported data directory therefore loses the previous terminal output from the trial copy.
- **Confidence:** High.
- **Fix:** Include the persistent terminal-history directory in the import.

**State:** Fixed in `a06d69ba`.

#### 12. Medium — Import does not acquire the destination ownership lock

- **Rust:** `rust/src/home.rs:121–165`, `rust/src/main.rs:349–353`
- **TypeScript:** `apps/server/src/serverOwnership.ts:224–258`, `287–294`
- **Failure:** Starting the server against the destination while import is in progress can open the database before the copied data, settings and signing keys are complete. Both operations can then modify the destination concurrently.
- **Confidence:** High for the race, with concurrent startup as a precondition.
- **Fix:** Acquire the destination ownership lock before checking and populating the destination. Publish the imported data only after copying succeeds.

**State:** Fixed in `a06d69ba`. Import holds the lock of the new folder and names the database last, and the server refuses a folder whose import was cut short.

#### 13. Medium — Closing a thread leaves some terminal history files behind

- **Rust:** `rust/src/terminal/mod.rs:561–576`, `881–904`
- **TypeScript:** `apps/server/src/terminal/Manager.ts:3227–3250`
- **Failure:** A short thread ID can have a normal filename for its first terminal and hashed filenames for terminals with long IDs. Rust's thread-wide deletion searches only the prefix derived from the first terminal. The hashed histories remain on disk.
- **Confidence:** High.
- **Fix:** Match both encoded and hashed thread prefixes, including supported legacy filenames.

**State:** Fixed in `a06d69ba`.

### Behaviour differences

#### 14. Medium — Deleted threads remain readable

- **Rust:** `rust/src/thread.rs:579–587`, `650–685`
- **TypeScript:** `apps/server/src/orchestration-v2/ProjectionStore.ts:10320–10327`, `11543–11550`
- **Failure:** The original retains deleted threads' underlying records for surviving forks but refuses to open the deleted thread itself. Rust reads those records directly. Opening an old link can expose the deleted conversation again.
- **Confidence:** High.
- **Fix:** Check `deleted_at IS NULL` for the requested thread before loading its snapshot or history.

**State:** Fixed in `1f7df746`.

#### 15. Medium — History requests ignore the target entry and selected view

- **Rust:** `rust/src/main.rs:280–284`, `rust/src/thread.rs:650–675`
- **TypeScript:** `apps/server/src/orchestration-v2/http.ts:353–383`
- **Failure:** The original history endpoint accepts a target entry, conversation-only view, deferred work and detached work options. Rust reads only the cursor. Jumping to an older search result can return an ordinary page that does not contain the requested entry.
- **Confidence:** High.
- **Fix:** Pass the history query options through to page selection and honour the requested target and view.

**State:** Fixed in `1f7df746`. The view that shows only folded work is refused, because this server never folds work away.

#### 16. Medium — Thread updates are coalesced across important state transitions

- **Rust:** `rust/src/thread.rs:733–749`
- **TypeScript:** `apps/server/src/orchestration-v2/ThreadLiveEventCoalescer.ts:24–76`
- **Failure:** Rust drops earlier updates sharing an event type and ID across the entire batch. The original only combines eligible streaming updates and preserves intervening changes. During replay, a completed tool update or run-state transition can disappear.
- **Confidence:** High.
- **Fix:** Use the original eligibility rules and clear coalescing state at the same event boundaries.

**State:** Fixed in `1f7df746`, with the rules of the original.

#### 17. Medium — Initial file and directory search excludes valid symbolic links

- **Rust:** `rust/src/search.rs:68–96`
- **TypeScript:** `apps/server/src/workspace/WorkspaceSearchIndex.ts:942–961`, `2650–2705`
- **Failure:** An in-project link such as `shared → src/shared` can appear in TypeScript's file-name search. Rust filters out symbolic links altogether. Searching for the linked file or directory by its visible name fails.
- **Confidence:** High.
- **Fix:** Include links whose resolved targets remain within the search root and satisfy the original visibility rules.

**State:** Fixed in `5770fb75`.

#### 18. Medium — Content search silently hides results beyond the per-file cap

- **Rust:** `rust/src/search.rs:286–303`, `334–340`
- **TypeScript:** `apps/server/src/workspace/WorkspaceSearchIndex.ts:2941–2967`
- **Failure:** Search a file containing 200 matching lines with a result limit above 200. Rust returns 100 matches and can report `truncated: false`. The original detects the extra matches and reports truncation.
- **Confidence:** High.
- **Fix:** Detect one additional match per file and propagate the resulting truncation flag.

**State:** Fixed in `5770fb75`.

#### 19. Medium — One MCP agent can invalidate every other agent's session

- **Rust:** `rust/src/extra/agent_tools/transport.rs:177–185`
- **TypeScript:** `apps/server/src/mcp/McpHttpServer.ts:1750–1758`, `.repos/effect/packages/effect/src/ai/internal/mcpStatefulRuntime.ts:125–136`
- **Failure:** At 1,000 initialized sessions, Rust clears the entire session map. One agent repeatedly initializing connections can make every other agent's next tool request fail with HTTP 404. The original evicts individual idle sessions.
- **Confidence:** High for the endpoint implementation.
- **Fix:** Evict only the oldest idle session as needed and retain sessions with active requests.

**State:** Fixed in `a6c2f678`. Only the session that rests longest is ended.

### Resource lifetime

#### 20. Medium — Duplicate WebSocket request IDs leak subscription tasks

- **Rust:** `rust/src/rpc.rs:173–174`, `203–223`, `245–249`, `332–335`
- **TypeScript:** `.repos/effect/packages/effect/src/rpc/RpcServer.ts:183–192`, `261–269`
- **Failure:** Repeatedly subscribing to `subscribeServerLifecycle` with the same request ID replaces the stored abort handle without cancelling the previous task. Those subscriptions can remain pending indefinitely, including after disconnecting. Repeated IDs also circumvent the 256-request limit.
- **Confidence:** High.
- **Fix:** Reject an already-active request ID before starting another task.

**State:** Fixed in `c0702d29`.

#### 21. Medium — Terminal eviction can remove a newly restarted session

- **Rust:** `rust/src/terminal/mod.rs:690–709`, `831–853`, `rust/src/terminal/pty.rs:339–361`, `393–402`
- **TypeScript:** `apps/server/src/terminal/Manager.ts:3301–3330`
- **Failure:** Rust collects inactive sessions, releases their locks and later removes them without rechecking their status. Another request can restart a selected terminal in between. Eviction then removes the live process from the manager without calling its cleanup operation, potentially leaving its shell and worker threads alive.
- **Confidence:** High for the race, medium-high for the resulting process lifetime across platforms.
- **Fix:** Recheck the session's generation and inactive status under its lock before eviction.

**State:** Fixed in `a06d69ba`.

#### 22. Medium — Review Git processes have no execution timeout

- **Rust:** `rust/src/review.rs:166–209`, `rust/src/files.rs:95–114`
- **TypeScript:** `apps/server/src/vcs/VcsProcess.ts:325–353`, `apps/server/src/processRunner.ts:158–162`, `240–290`
- **Failure:** A Git process waiting indefinitely on a disconnected Windows network drive can occupy a review request and its process handles until the request is cancelled. The original applies a process timeout and bounded cleanup.
- **Confidence:** High.
- **Fix:** Apply the existing Rust process runner's time limits and process-tree cleanup to review Git operations.

**State:** Fixed in `da7c2b3a` with a limit of 30 seconds. Checking out a branch has no limit, as in the original.

#### 23. Low — Search caches remain allocated indefinitely while idle

- **Rust:** `rust/src/search.rs:18–21`, `38–65`
- **TypeScript:** `apps/server/src/workspace/WorkspaceSearchIndex.ts:69`, `2997–3003`
- **Failure:** Opening searches in several large repositories can populate multiple 25,000-entry caches. Expired Rust caches are removed only when another search occurs. Leaving the app idle retains the allocations indefinitely. The TypeScript index has automatic idle expiry.
- **Confidence:** High.
- **Fix:** Expire inactive cache entries independently of subsequent searches.

A second reader compared findings 2, 7, 8, 11, 12, 14, 15, 16, 19 and 20 with the code and agreed. Of 9 only the Rust side was checked. The others were not checked a second time.

**State:** Fixed in `5770fb75`.

## Rust server review

Commit `04e7c4f2`, changes since `b6bad8ff`. Source inspection only. All findings below are new to the reviewed code and have not been verified at runtime.

A second reader compared findings 24, 25, 28, 29, 30, 33, 34, 39 and 40 with the code and agreed. For 24 both sides were read; for the others only the Rust side. The remaining findings were not checked a second time.

The pinned commit contains no `trial/REVIEW.md`, so earlier findings could not be cross-checked. Findings explicitly listed in `rust/CORE-NOTES.md` are excluded.

Original server references below are relative to `apps/server/src/orchestration-v2/`.

### Security

#### 24. Critical — Claude's removal safety checks can be bypassed

**Rust:** `rust/src/core/claude.rs:795`  
**Original:** `Adapters/ClaudeAdapter.ts:5418`, `:15518`

Claude can request approval even in full-access mode when a command triggers a safety check or an explicitly configured permission rule. Rust automatically approves every such tool request.

A dangerous recursive deletion that the original refuses could execute without asking the user.

**Confidence:** High.  
**Smallest fix:** Preserve tool requests that reach the permission callback, including Claude's removal safety restrictions.

**State:** Fixed in `26e20a27`. Only partly right: the original asks the person about such a call, and refuses by itself only when Claude warns about a dangerous removal. Now it is the same here.

#### 25. High — Codex resumes conversations before applying their access restrictions

**Rust:** `rust/src/core/codex.rs:300`, `:321`, `:384`  
**Original:** `Adapters/CodexAdapter.ts:910`, `:10037`

The original explicitly supplies restricted permissions when resuming a conversation because Codex can resume existing work before receiving `turn/start`. Rust supplies permissions only with `turn/start`.

A conversation previously using full access could resume an active goal with those permissions after the user changes its mode to approval required.

**Confidence:** High.  
**Smallest fix:** Supply the appropriate approval policy and sandbox mode to the thread loading request.

**State:** Fixed in `26e20a27`. The original does this only when it goes on after a restart; here it happens each time, which is never less strict.

#### 26. High — Codex network permission checks are incomplete

**Rust:** `rust/src/core/codex.rs:667`, `:671`  
**Original:** `Adapters/CodexAdapter.ts:303`, `:7249`

Rust automatically approves full-access commands if `networkApprovalContext` is null, ignoring `proposedNetworkPolicyAmendments`. When a network request is presented for approval, its host and protocol are omitted from the prompt.

The user could approve a command without knowing which external host it requests access to.

**Confidence:** High.  
**Smallest fix:** Include both network restriction checks and display the requested destination.

**State:** Fixed in `26e20a27`.

#### 27. High — Codex retains standing approvals after access mode changes

**Rust:** `rust/src/core/codex.rs:212`, `:425`, `:708`, `:753`  
**Original:** `Adapters/CodexAdapter.ts:2868`

Rust keeps previously approved request kinds for the conversation's lifetime. The original associates them with the runtime mode under which approval was granted.

After allowing commands for a session in auto-accept-edits mode, switching to approval required can still automatically approve command requests.

**Confidence:** High.  
**Smallest fix:** Associate standing approvals with their granting runtime mode and invalidate them when that mode changes.

**State:** Fixed in `26e20a27`.

#### 28. High — Invalid access modes grant full access

**Rust:** `rust/src/core/commands.rs:821`, `rust/src/core/launch.rs:305`, `rust/src/core/claude.rs:184`, `rust/src/core/codex.rs:249`  
**Original:** `packages/contracts/src/orchestrationV2.ts:3936`, `:4623`

Rust accepts arbitrary runtime-mode values. Both adapters fall through to unrestricted permissions for unrecognized values.

A malformed client request containing an empty or misspelled access mode can start an agent with full filesystem access.

**Confidence:** High.  
**Smallest fix:** Validate access and interaction modes before storing commands, and refuse unknown modes inside both adapters.

**State:** Fixed in `26e20a27`. Unknown modes are refused in the commands, at the launch and in both agents.

### Lost or damaged data

#### 29. High — Stop can interrupt the wrong run

**Rust:** `rust/src/core/commands.rs:207`, `:273`, `:55`  
**Original:** `ThreadManagementService.ts:1945`, `:1980`

Stop is dispatched asynchronously. Its handler receives a run ID but invokes Stop on whichever conversation currently occupies the thread's slot. Force Stop also ignores its supplied run ID.

If run A finishes and run B begins before the Stop handler executes, clicking Stop for A can interrupt B.

**Confidence:** High.  
**Smallest fix:** Serialize these operations per thread and verify the active run identity immediately before interruption.

**State:** Fixed in `26e20a27`. The run is checked while the thread is held, so no newer one can start in between.

#### 30. High — Failed provider starts leave threads permanently working

**Rust:** `rust/src/core/codex.rs:419`, `:448`, `rust/src/core/claude.rs:409`, `rust/src/core/runs.rs:69`, `:658`  
**Original:** `EffectWorker.ts:134`

Both adapters store the run as running before confirming message delivery. If delivery fails, `fail_start` calls `plan`, which only accepts runs in the starting state.

A rejected Codex `turn/start` request therefore leaves the database reporting a running turn that has no active provider work. Queued messages cannot advance.

**Confidence:** High.  
**Smallest fix:** Finalize the specific failed attempt even if it has already entered the running state.

**State:** Fixed in `26e20a27`. A program that was started for it is ended as well.

#### 31. High — Following runs can corrupt checkpoint boundaries

**Rust:** `rust/src/core/runs.rs:438`, `:454`, `:476`, `:576`; `rust/src/core/commands.rs:991`  
**Original:** `Orchestrator.ts:4252`, `:4289`

The completed run is committed before its checkpoint is captured. Although checkpoint capture acquires the thread slot, a subsequent run can acquire it first.

If the user sends another message immediately after completion, the first run's checkpoint can include changes made by the second run. Turn-level diffs consequently show incorrect changes.

**Confidence:** High for the race.  
**Smallest fix:** Prevent a new run from starting until the previous run's pending checkpoint capture has settled.

**State:** Fixed in `26e20a27`. The next run takes an open snapshot first. The check for it passed on the old program too, because the race is rare, so this rests on the source.

#### 32. High — Unread steering messages can disappear from the agent's context

**Rust:** `rust/src/core/claude.rs:852`, `rust/src/core/codex.rs:760`, `rust/src/core/runs.rs:291`  
**Original:** `Orchestrator.ts:4250`, `:4345`, `:20468`

Successful delivery to the provider's input queue is treated as successful steering. At turn completion, remaining pending user-message items are marked completed.

A steer sent just as the agent finishes can appear as delivered in the timeline even though the agent never read it.

**Confidence:** High.  
**Smallest fix:** Track provider acknowledgement and move unread steers into the next run according to the original's queue rules.

**State:** Fixed in `26e20a27`. An unread message gets a run of its own. After a stop it is dropped and the thread says so, as in the original.

#### 33. High — Approval responses can move records between threads

**Rust:** `rust/src/core/commands.rs:1335`, `:1424`, `rust/src/core/events.rs:440`  
**Original:** `Orchestrator.ts:13759`, `ProjectionStore.ts:9137`

The response handler loads a runtime request by its global ID without checking thread ownership. Its projection update uses the thread ID supplied by the caller.

A response containing thread A's ID and thread B's pending request ID can resolve and relocate B's request in the database while B's provider remains waiting.

**Confidence:** High.  
**Smallest fix:** Require the request and its associated node to belong to the supplied thread before recording the answer.

**State:** Fixed in `26e20a27`.

#### 34. High — Accepted commands can lose their intended effects

**Rust:** `rust/src/core/commands.rs:132`, `:199–219`, `:1178`, `:1445`  
**Original:** `EventSink.ts:1268`, `Orchestrator.ts:14212`, `:14228`

Stop, steer and approval responses are recorded before delivery, but their delivery is scheduled through temporary asynchronous tasks. Replaying an accepted command returns its receipt without scheduling delivery again. Failed approval delivery is also ignored.

For example, an accepted approval can disappear from the interface while the provider continues waiting indefinitely. A crash between commit and delivery has the same weakness.

**Confidence:** High.  
**Smallest fix:** Store these pending effects in the same transaction as their receipts and record delivery failures.

**State:** Mostly fixed in `26e20a27`: an answer that did not arrive is shown in the thread. The rest is not stored in the outbox. After a crash the agents are gone, and the recovery already closes a stopped run and puts an unread message back in the queue.

#### 35. Medium — Retried thread launches can return nonexistent threads

**Rust:** `rust/src/core/launch.rs:162`, `:191`, `:273`  
**Original:** `ThreadLaunchService.ts:1626`

When the caller omits `threadId`, Rust generates a new ID before checking for an accepted receipt. The receipt stores a sequence but does not return the original thread identity.

If a successful launch response is lost, retrying the same command can return a newly generated ID with a null projection.

**Confidence:** High.  
**Smallest fix:** Recover the original thread ID from the accepted launch receipt before allocating another one.

**State:** Fixed in `26e20a27`.

### User-visible behaviour

#### 36. High — Codex Stop can report success while commands remain running

**Rust:** `rust/src/core/codex.rs:776`, `:808`, `:1051`, `rust/src/core/commands.rs:280`  
**Original:** `Adapters/CodexAdapter.ts:10689–10739`

Rust sends `turn/interrupt`, waits at most five seconds and then permits the run to be recorded as interrupted. It does not track or terminate the turn's unified exec processes.

A long-running shell command can continue changing files after the interface reports that the run stopped. Force Stop uses the same interruption mechanism.

**Confidence:** High.  
**Smallest fix:** Track command process IDs, terminate outstanding commands and require confirmed interruption or display the failure. This applies on Windows too.

**State:** Fixed in `26e20a27`. Commands that Codex left running are ended. When Codex does not confirm a stop, the run stays open and can be ended with Force stop, as in the original. Never tried with the real Codex.

#### 37. Medium — Archiving preserves unwanted queued work

**Rust:** `rust/src/core/commands.rs:672–688`  
**Original:** `Orchestrator.ts:20103`

Archiving closes the current agent but leaves queued runs untouched. Unarchiving explicitly starts the next queued run.

A user who archives a busy thread and subsequently opens it again can unexpectedly restart previously abandoned work.

**Confidence:** High.  
**Smallest fix:** Cancel queued work during archive using the same rules as the original.

**State:** Fixed in `26e20a27`.

#### 38. Medium — A disabled provider can still receive new work

**Rust:** `rust/src/core/providers.rs:96`, `rust/src/core/launch.rs:201`, `rust/src/core/commands.rs:1136`  
**Original:** `ThreadLaunchService.ts:1621`, `ThreadManagementService.ts:731`

Provider discovery recognizes disabled accounts, but launching and dispatching do not enforce that state.

Sending a message in an existing conversation after disabling its provider can still start the provider executable.

**Confidence:** High.  
**Smallest fix:** Check the selected provider's enabled state for the project before accepting new work.

**State:** Fixed in `26e20a27`, also for a choice that a project has of its own.

### Memory, handles and processes

#### 39. High — Replaced Codex processes can survive indefinitely

**Rust:** `rust/src/core/codex.rs:76–84`, `:113–126`  
**Original:** `Adapters/CodexAdapter.ts:2673`

When an idle Codex process needs replacement because its launch configuration changed, Rust replaces the entry in its process map. The old output-listening task still owns an `Arc` containing the process and its stdin.

The old process can remain waiting for input indefinitely. Its Windows Job Object remains held, and server shutdown only enumerates the current process map.

**Confidence:** High for the retained process and task.  
**Smallest fix:** Terminate and await the replaced process before removing its entry from the process map.

**State:** Fixed in `26e20a27`.

#### 40. Medium — Failed Codex RPCs leave pending request entries in memory

**Rust:** `rust/src/core/codex.rs:180–195`

Request entries are inserted before sending, but removed only when a response arrives or the output stream closes.

Repeated requests that time out, including interrupt requests cancelled by the outer five-second timeout, accumulate entries while the shared provider process stays alive.

**Confidence:** High.  
**Smallest fix:** Remove each pending request entry on timeout, cancellation and send failure.

**State:** Fixed in `26e20a27`.

## What the web app needs and the Rust server lacks

Commit `2be7dd42`. Made by reading the source; nothing was run. The findings are the places where a method exists on both sides but does something else, and the methods the app's screens miss.

Four findings that repeat 15, 24, 27 and 33 were left out: all four are still open in this commit. A second reader compared 41, 43, 44, 46, 47, 48, 54, 55, 56, 57 and 58 with the Rust code and agreed. The rest were not checked a second time.

### Methods and addresses

The following inventory updates the everyday web application methods identified in `trial/MISSING.md` against the Rust registrations.

| Area                        | Registered in Rust                                                                                                                                                          | Absent or incomplete                                                                                                                 |
| --------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| Thread list                 | `orchestration.subscribeShell`, `getArchivedShellSnapshot`, `getOlderSettledThreads`, `getThreadFamily`, `getThreadTitles`, `getThreadLinkMetadata`, `getWorktreeThreadIds` | Shell replay and filtering                                                                                                           |
| Thread details              | `orchestration.subscribeThread`, `getThreadProjection`, `getTurnItem`, `subscribeCommandOutput`                                                                             | History window options, resume completion                                                                                            |
| Thread actions and messages | `orchestration.launchThread`, `dispatchCommand`, `forceStopThread`                                                                                                          | Several command semantics described below                                                                                            |
| Projects                    | `projects.mutate`, `ensureScratch`                                                                                                                                          | `createNew`, `createFromThread`, `threads.moveWorkspace`                                                                             |
| Attachments                 | `attachments.createUploadUrl`, `delete`, `assets.createUrl`                                                                                                                 | Question attachment processing                                                                                                       |
| Terminal                    | `terminal.open`, `attach`, `observe`, `write`, `resize`, `clear`, `close`, `subscribeTerminalMetadata`                                                                      | Thread-deletion cleanup                                                                                                              |
| Files                       | `projects.listEntries`, `readFile`, `writeFile`, `searchEntries`, `filesystem.browse`, `getMetadata`                                                                        | `shell.openInEditor`, `workspace.listFolders`, `workspace.taskFolder`, `workspace.layoutCommands`, `workspace.approveLayoutCommands` |
| Changes                     | `review.getBranchCommits`, `getDiffPreview`, `getDiffFileContents`, `orchestration.getTurnDiff`, `getFullThreadDiff`                                                        | Repository selection for projects containing multiple repositories                                                                   |
| Git                         | `vcs.listRefs`, `createRef`, `switchRef`, `init`, `refreshStatus`, `refreshBranch`, `subscribeVcsStatus`, `subscribeVcsBranch`                                              | `vcs.pull`, `removeWorktree`, `git.runStackedAction`                                                                                 |
| Worktree setup              | `subscribeWorktreeSetup`, `worktreeSetup.cancel`                                                                                                                            | Both return placeholder answers                                                                                                      |
| Search                      | `orchestration.searchThreads`                                                                                                                                               | `searchThread`, `searchThreadStream`                                                                                                 |
| Server state                | `subscribeServerConfig`, `subscribeServerLifecycle`, `server.probe`, `server.refreshProviders`                                                                              | `server.getConfig`, `server.getProviderRuntimeModeLimits` returns an empty list                                                      |
| Accounts                    | Provider discovery through `server.refreshProviders`                                                                                                                        | Account authentication, installation and management RPCs                                                                             |

For HTTP:

| Route                                           | Rust implementation                             |
| ----------------------------------------------- | ----------------------------------------------- |
| `GET /.well-known/t3/environment`               | Registered                                      |
| `GET /api/auth/session`                         | Registered                                      |
| `POST /api/auth/browser-session`                | Registered                                      |
| `POST /oauth/token`                             | Absent                                          |
| `GET /ws`                                       | Registered                                      |
| `GET /api/orchestration/shell`                  | Absent                                          |
| `GET /api/orchestration/threads/:id`            | Absent                                          |
| `GET /api/orchestration/threads/:id/bounded`    | Absent                                          |
| `GET /api/orchestration/threads/:id/history`    | Registered, additional query parameters ignored |
| `GET /api/orchestration/threads/:id/transcript` | Absent                                          |
| `GET /api/assets/*`                             | Registered                                      |
| `POST /api/attachments/upload/*`                | Registered                                      |
| `POST /api/shell-command`                       | Registered                                      |
| `POST /api/auth/pairing-token`                  | Absent                                          |
| `POST /api/auth/pairing-links/revoke`           | Absent                                          |
| `POST /api/auth/clients/revoke`                 | Absent                                          |
| `POST /api/auth/clients/revoke-others`          | Absent                                          |

Registration alone does not establish full input, response or event parity. I traced the discrepancies below to client consumers. An exhaustive field-by-field verification of every conditional web feature remains incomplete.

### Behaviour

#### 41. High — Answers to recovered questions can be silently lost

Recovery converts pending questions to `responseCapability.type = "message"`. The response handler still attempts to answer the old provider request through the in-memory conversation.

The original dispatches a new message containing the answer when the previous provider request cannot be resumed.

**User impact** — After a server restart, answering a question can dismiss the question and show the answer in the chat without delivering it to the model.

- Rust: `rust/src/core/recovery.rs:399`, `rust/src/core/commands.rs:222`, `:1454`
- Original: `apps/server/src/orchestration-v2/Orchestrator.ts:14174`
- Web: `apps/web/src/components/chat/usePendingThreadRequests.ts:411`

**Confidence:** High.

**Smallest fix:** Handle message-based responses by dispatching a new run or steering the current run, as appropriate.

**State:** Was fixed already in the version this list was checked against.

#### 42. High — Question attachments never reach the provider

Rust advertises question attachment support, but its command intake claims only top-level `attachments`. It copies `attachmentsByQuestionId` into the question record and omits those files from the actual provider answer.

**User impact** — An attached screenshot or document appears to have been submitted, while the model receives only the textual answer.

- Rust: `rust/src/config.rs:59`, `rust/src/core/commands.rs:90`, `:1406`, `:1454`
- Original: `apps/server/src/orchestration-v2/ThreadMessageIntake.ts:154`
- Web: `apps/web/src/components/chat/usePendingThreadRequests.ts:476`, `:503`

**Confidence:** High.

**Smallest fix:** Claim question attachments, resolve their stored paths and include them in the delivered response.

**State:** Fixed in `26e20a27` for both agents.

#### 43. High — Force stop can kill a newer reply

`orchestration.forceStopThread` accepts a `runId`, but Rust reads only `threadId`. The original compares the requested run with the latest eligible run under the thread lock and rejects superseded requests.

**User impact** — Pressing Force stop while one reply finishes and another starts can kill the new reply.

- Rust: `rust/src/core/commands.rs:57`
- Original: `apps/server/src/orchestration-v2/ThreadManagementService.ts:1947`, `:1980`
- Web: `apps/web/src/components/chat/useThreadLifecycle.tsx:657`

**Confidence:** High.

**Smallest fix:** Validate the target run while holding the same lock used to start runs, and return `OrchestrationV2ForceStopThreadError` when superseded.

**State:** Fixed in `26e20a27`.

#### 44. High — Deleting a thread leaves running terminal processes behind

Thread deletion calls `close_on_settle`, whose purpose is to preserve busy terminals. The original closes every terminal belonging to the deleted thread and deletes its history.

**User impact** — A deleted thread can leave a command running in the background after its terminal disappears from the interface.

- Rust: `rust/src/core/commands.rs:205`, `:712`, `rust/src/terminal/mod.rs:933`
- Original: `apps/server/src/orchestration-v2/ResourceCleanupService.ts:71`
- Web: `apps/web/src/hooks/useThreadActions.ts:807`, `:838`

**Confidence:** High.

**Smallest fix:** Give thread deletion a dedicated cleanup operation that closes all terminals with history deletion.

**State:** Fixed in `26e20a27`.

#### 45. High — Worktree creation ignores selected repositories

The web client sends `repositories` and `plainProjectBaseRef` in the worktree strategy. Rust constructs one Git worktree from the project root.

**User impact** — A worktree thread in a project containing several repositories can fail to start or receive an incomplete workspace.

- Rust: `rust/src/core/launch.rs:89`, `:192`
- Original: `apps/server/src/orchestration-v2/ThreadLaunchService.ts:836`
- Web: `apps/web/src/components/chat/useComposerSend.ts:1653`

**Confidence:** High.

**Smallest fix:** Implement the repository selection and task-folder preparation represented by the existing workspace strategy.

**State:** Still open. Such a launch is now refused with a clear message instead of making an incomplete folder. The original does this with its task folders, a large part of their own.

#### 46. High — Marking a thread done ignores queued messages

The original refuses settlement when a user message remains queued, a blocking question awaits an answer or relevant work is still running. Rust checks only active runs. Its queue starter also omits a settled-state check.

**User impact** — A thread marked done can retain queued work and potentially start that work again.

- Rust: `rust/src/core/commands.rs:714`, `rust/src/core/runs.rs:611`
- Original: `apps/server/src/orchestration-v2/Orchestrator.ts:5759`
- Web: `apps/web/src/hooks/useThreadActions.ts:1039`

**Confidence:** High.

**Smallest fix:** Enforce the original settlement conditions and prevent queued runs from starting while their thread is settled.

**State:** Fixed in `26e20a27`.

#### 47. Medium — Editing a queued message cannot switch accounts

The original permits updating both the queued run's model selection and provider instance. Rust explicitly rejects a different instance ID.

**User impact** — Changing the account or provider while editing a queued message fails.

- Rust: `rust/src/core/commands.rs:1256`
- Original: `apps/server/src/orchestration-v2/Orchestrator.ts:14942`
- Web: `apps/web/src/components/chat/useQueuedRunEdit.ts:656`

**Confidence:** High.

**Smallest fix:** Update the queued run's provider selection and choose its corresponding provider conversation when the run starts.

**State:** Fixed in `26e20a27`.

#### 48. Medium — Queued messages lose their model-following behavior

The original stores `followsThreadSelection` and resolves the selected model again when the queued run starts. Rust captures the model at enqueue time.

**User impact** — A queued message can use the previous model even after the person changes the thread's model. The queued-message editor also loses the distinction between inherited and explicitly chosen models.

- Rust: `rust/src/core/commands.rs:951`, `rust/src/core/runs.rs:640`
- Original: `apps/server/src/orchestration-v2/Orchestrator.ts:3103`, `:9689`, `:10007`
- Web: `apps/web/src/components/chat/useQueuedRunEdit.ts:352`

**Confidence:** High.

**Smallest fix:** Persist `followsThreadSelection` and resolve inherited selections immediately before starting queued runs.

**State:** Fixed in `26e20a27`.

#### 49. Medium — Steering during startup becomes an ordinary queued message

The original records `steerWhenReadyRunId` when a steer arrives before the provider turn is ready. Rust steers only when the run already has status `running`.

**User impact** — A correction sent immediately after starting a reply may wait until that entire reply finishes.

- Rust: `rust/src/core/commands.rs:960`, `:979`, `:1002`
- Original: `apps/server/src/orchestration-v2/Orchestrator.ts:9566`
- Web: `apps/web/src/components/chat/useComposerSend.ts:1519`, `:1701`

**Confidence:** High.

**Smallest fix:** Preserve the intended steer target and deliver the parked message once that provider turn starts.

**State:** Fixed in `26e20a27`.

#### 50. Medium — Attachment references retain their temporary upload IDs

The original remaps inline composer context records after claiming pending attachments. Rust replaces the attachment IDs in the attachment array but leaves the context records untouched.

**User impact** — Inline attachment references can become unavailable after submission, particularly after reloading or temporary-upload cleanup.

- Rust: `rust/src/core/commands.rs:105`, `:976`, `rust/src/core/launch.rs:229`
- Original: `apps/server/src/orchestration-v2/ThreadMessageIntake.ts:279`
- Web client: `packages/client-runtime/src/operations/commands.ts:894`

**Confidence:** High for the inconsistent IDs, medium for the rendering impact.

**Smallest fix:** Remap context attachment IDs during the same operation that claims the uploaded files.

**State:** Was fixed already in `79897aeb`.

#### 51. Medium — Retrying an accepted message unnecessarily claims attachments again

Rust claims uploads before checking the command receipt. An accepted retry then returns success without releasing the newly created copies. A retry can also fail if the temporary uploads have expired.

**User impact** — Reconnection after sending an attachment can produce a misleading send error or leave duplicate attachment files on disk.

- Rust: `rust/src/core/commands.rs:90`, `:119`, `:142`
- Original: `apps/server/src/orchestration-v2/ThreadMessageIntake.ts:263`, `:293`
- Web client: `packages/client-runtime/src/operations/commands.ts:899`, `:960`

**Confidence:** High.

**Smallest fix:** Check the receipt before claiming uploads and release unused claims after replaying an accepted command.

**State:** Fixed in `26e20a27`.

#### 52. Medium — Settling a thread retains its pin and snooze state

The original clears `pinnedAt`, `pinOrderKey`, `snoozedUntil` and `snoozedAt` when settling. Rust leaves those fields intact.

**User impact** — A thread can retain an old pin or snooze when marked done and later reopened, changing its placement in the thread groups.

- Rust: `rust/src/core/commands.rs:724`
- Original: `apps/server/src/orchestration-v2/Orchestrator.ts:6206`
- Web: `apps/web/src/components/Sidebar.logic.ts:779`

**Confidence:** High.

**Smallest fix:** Apply the same field changes as the original settlement event.

**State:** Fixed in `26e20a27`.

#### 53. Medium — Reconnected threads can report synchronization prematurely

Rust reads up to 129 stored events, collapses repeated updates and then tests the remaining item count against its replay limit. Consequently, it can send `synchronized` while additional events remain unread.

The original determines the replay range using the persisted event count and high-water sequence.

**User impact** — A thread can appear ready for interaction immediately after reconnect while its reply, queue or approval state is still catching up.

- Rust: `rust/src/rpc.rs:390`, `:406`, `rust/src/thread.rs:760`
- Original: `apps/server/src/ws.ts:1707`, `:1734`
- Web: `apps/web/src/components/ChatView.tsx:721`
- Web client: `packages/client-runtime/src/state/environmentThreads.ts:1205`

**Confidence:** High.

**Smallest fix:** Check the raw replay range before coalescing and send the completion marker only after reaching its high-water sequence.

**State:** Fixed in `1f7df746`.

#### 54. Medium — The thread list is downloaded in full after reconnect

`subscribeShell` ignores `afterSequence`, always reads a new snapshot and includes every archived thread. The original can replay missed changes and honor the client's shell filtering options.

**User impact** — Reconnecting becomes increasingly expensive as the number of threads and archived conversations grows.

- Rust: `rust/src/rpc.rs:357`, `rust/src/shell.rs:268`
- Original: `apps/server/src/ws.ts:1879`, `:2099`
- Web client: `packages/client-runtime/src/state/environmentShells.ts:1197`, `:1231`

**Confidence:** High.

**Smallest fix:** Implement cursor-based shell replay and the requested snapshot filters.

**State:** Fixed in `1f7df746`. The list goes on from where the window was, and archived threads are left out as in the original.

#### 55. Medium — Find within a conversation has no server implementation

Neither `orchestration.searchThread` nor `orchestration.searchThreadStream` is registered.

**User impact** — Ctrl+F cannot perform the original server-side search over conversation history.

- Rust: `rust/src/core/questions.rs:16`, `rust/src/registry.rs:150`
- Original: `apps/server/src/ws.ts:3771`
- Web: `apps/web/src/components/chat/useThreadFind.ts:424`

**Confidence:** High.

**Smallest fix:** Implement the unary and progressive search methods with the original match positions and entry IDs.

**State:** Was fixed already in `79897aeb`. Tried in the web app.

#### 56. Medium — Global conversation search misses older messages

Rust searches only the newest 20,000 messages before applying its query. The original applies search filtering before limiting candidates and ranks matches using thread activity and previous selections.

**User impact** — An older conversation containing the requested phrase may be absent from command-palette or sidebar search results.

- Rust: `rust/src/core/questions.rs:58`, `:135`, `:177`
- Original: `apps/server/src/orchestration-v2/ThreadSearch.ts:474`, `:521`, `:1029`
- Web: `apps/web/src/components/Sidebar.tsx:1316`, `apps/web/src/components/CommandPaletteThreadItems.tsx:231`

**Confidence:** High.

**Smallest fix:** Filter using indexed message search before limiting results, then apply the original ranking.

**State:** Fixed in `cc9358ad`, with the index and the order of the original. Unusual Markdown in a result is cleaned up less.

#### 57. Medium — Git commit, push, pull and worktree removal are unavailable

The rewrite registers branch selection and status methods, but the RPCs for `git.runStackedAction`, `vcs.pull` and `vcs.removeWorktree` have no handlers.

**User impact** — Git actions fail, and deleting a thread with its worktree can leave its directory behind.

- Rust: `rust/src/branches.rs:31`, `rust/src/registry.rs:150`
- Original: `apps/server/src/ws.ts:4926`, `:4945`, `:5012`
- Web: `apps/web/src/state/sourceControlActions.ts:212`, `apps/web/src/hooks/useThreadActions.ts:878`

**Confidence:** High.

**Smallest fix:** Register these operations with their original source-control permissions and return the expected action results and status refreshes.

**State:** Fixed in `7f1fe1d6`, except pull requests, which say that they are missing. This version of the web app has no button for commit, push and pull; it only removes worktrees.

#### 58. Medium — Full provider refresh requires excessive permissions

The Rust implementation requires `providers:manage`. The original requires `orchestration:read`, which is also the permission the web client checks.

**User impact** — A connection permitted to open conversations and inspect models can display a Refresh button that the server refuses to execute.

- Rust: `rust/src/core/providers.rs:45`
- Original: `apps/server/src/auth/RpcAuthorization.ts:75`
- Web: `apps/web/src/components/chat/ProviderStatusBanner.tsx:169`

**Confidence:** High.

**Smallest fix:** Use the original `orchestration:read` scope for `server.refreshProviders`.

**State:** Fixed in `26e20a27`.

#### 59. Medium — Model speed choices are missing from the catalog

The Rust Codex model catalog generates only reasoning-effort descriptors. The original also translates available service tiers into selectable model options.

**User impact** — A model supporting Fast mode may appear without its speed selector.

- Rust: `rust/src/core/providers.rs:290`
- Original: `apps/server/src/provider/CodexProvider.ts:300`, `:325`
- Web: `apps/web/src/components/chat/ComposerModelEffort.tsx:47`

**Confidence:** High.

**Smallest fix:** Populate the `serviceTier` option descriptor using the provider's advertised tiers.

**State:** Fixed in `26e20a27`. Not tried with a Codex that has more than one speed.

#### 60. Low — Proposed plans do not stream as they are written

The original handles `item/plan/delta` notifications and projects the accumulating plan. Rust creates proposed-plan records from the completed plan item.

**User impact** — A lengthy proposed plan can remain invisible until the provider finishes generating it.

- Rust: `rust/src/core/codex.rs:642`, `:1146`
- Original: `apps/server/src/orchestration-v2/Adapters/CodexAdapter.ts:6111`
- Web: `apps/web/src/components/chat/TimelineAssistantRows.tsx:411`

**Confidence:** High.

**Smallest fix:** Accumulate plan deltas and emit incremental plan and turn-item updates.

**State:** Fixed in `26e20a27`.

#### 61. Low — Launch collision errors omit the client's recovery flag

The original launch error includes `threadIdTaken: true` when a requested ID belongs to an existing thread. Rust returns a generic launch refusal in that situation.

**User impact** — The composer cannot recognize the collision and follow its existing recovery path.

- Rust: `rust/src/core/launch.rs:35`, `:303`
- Original: `apps/server/src/ws.ts:3949`
- Web: `apps/web/src/components/chat/useComposerSend.ts:1812`

**Confidence:** High.

**Smallest fix:** Include `threadIdTaken: true` for confirmed thread-ID collisions.

**State:** Fixed in `26e20a27`.

## Fourth review, of the changes up to dc980a75

Findings 63, 65, 66, 68, 71 and 72 were compared with the source once more and hold; 63 is still open in `e785f503` and comes first. Check each finding against the source, because it can be wrong or fixed already, and write **State** under it with what came out.

The review of the Rust only app is `rust-full.md` on the branch `cloud/reviews`.

Reviewed `origin/cloud/rust-app` at `dc980a75`, limited to changes since `04e7c4f2`, against `origin/main`. All findings are from source inspection.

### Security

#### 63. Critical — Settings permission grants local code execution

- **Rust:** `rust/src/preferences.rs:58,249–254,499–575`, `rust/src/core/providers.rs:73–77`
- **Original:** `apps/server/src/auth/RpcAuthorization.ts:294–309,359`
- **Failure:** A client holding `settings:write` can change a provider's executable without `providers:manage`. Changing the provider configuration triggers a refresh that launches the chosen executable on the host.
- **Confidence:** High.
- **Smallest fix:** Apply the original payload-dependent authorization before processing settings mutations.

**State:** Fixed. It was right, and the worst of all: every settings change asked only for `settings:write`. The rights now follow from what is in the change, as `requiredScopesForServerSettingsPatch` decides it: an account needs `providers:manage`, a project's scripts need `orchestration:operate`. Tested.

#### 64. High — Automatic titles and commit messages can use the wrong provider endpoint

- **Rust:** `rust/src/core/titles.rs:313–331,413–482`, `rust/src/git_actions.rs:373–390`
- **Original:** `apps/server/src/textGeneration/CodexTextGeneration.ts:337–395`, `apps/server/src/provider/codexLaunchArgs.ts:87–92`
- **Failure:** Text generation ignores the account's configured launch arguments. If those arguments select a private model endpoint or a separate profile, conversation text and repository patches can instead be sent through the default endpoint.
- **Confidence:** High.
- **Smallest fix:** Preserve the original filtering and application of account launch arguments for text generation.

**State:** Fixed for both agents. Codex gets the arguments that the original lets through (`-c`, `--profile`, `--oss` and so on), also when its servers are listed. Claude gets the `--settings` of the account. The same was wrong in conversations: a second `--settings` replaced the ones of this server, and now they are joined. Tested.

### Lost or damaged data

#### 65. High — Deleting a thread can erase history needed by a surviving fork

- **Rust:** `rust/src/core/fork.rs:327–347`, `rust/src/core/commands.rs:560–601`
- **Original:** `apps/server/src/orchestration-v2/ProjectionStore.ts:10028–10060`
- **Failure:** Fork A into B, then B into C. Delete B, followed by A. The deletion check examines only immediate, undeleted forks, so A's messages and runs are purged even though C still inherits them.
- **Confidence:** High.
- **Smallest fix:** Recursively check surviving descendant forks before purging ancestor records.

**State:** Fixed. All forks below a thread count, also through a deleted one. `standins/check.mjs` tries it, and the version before fails there.

#### 66. High — A commit can land on an unintended branch

- **Rust:** `rust/src/git_actions.rs:514–543`
- **Original:** `apps/server/src/vcs/GitVcsDriverCore.ts:6373–6374`
- **Failure:** Rust verifies the expected branch before preparing the index and staging files. Another window or terminal can switch branches during those operations. The subsequent commit then lands on the newly checked-out branch.
- **Confidence:** High for the race.
- **Smallest fix:** Repeat the expected-branch check immediately before committing.

**State:** Fixed. The branch is checked again after staging, right before the commit. A moment of milliseconds stays, as in the original.

#### 67. High — Failed commits can overwrite concurrent staging changes

- **Rust:** `rust/src/git_actions.rs:51–54,471–505,530–555`
- **Original:** `apps/server/src/vcs/GitVcsDriverCore.ts:6146–6155`
- **Failure:** The index comparison uses output limited to 1 MB and runs from the requested working directory. In a large repository, or when committing from a subdirectory, another process can stage a file outside the compared entries. A failed commit then restores the entire old index, erasing that newer staging change.
- **Confidence:** High.
- **Smallest fix:** Compare complete index entries from the repository root and preserve independently changed entries.

**State:** Fixed. The whole index is compared, from the top folder, up to 512 MB. If something else was staged meanwhile, all of it stays, also what this commit had staged. Tested.

#### 68. Medium — Failed settings updates can overwrite existing credentials

- **Rust:** `rust/src/preferences.rs:258–273`
- **Original:** `apps/server/src/serverSettings.ts:1489–1522,1656–1666`
- **Failure:** Secret values are overwritten before `settings.json` is saved. If the settings write fails, the interface reports failure while the account's previous credential has already been replaced.
- **Confidence:** High.
- **Smallest fix:** Save previous secret values and restore them if any part of the update fails.

**State:** Fixed. When the file cannot be saved, or one of several values cannot, the earlier values come back. Tested.

#### 69. Medium — A second crash can discard a prepared restart continuation

- **Rust:** `rust/src/core/recovery.rs:300–317,579–589,731–786`
- **Original:** `apps/server/src/orchestration-v2/RestartContinuation.ts:153–158,230–234`
- **Failure:** A restart creates a continuation run. If the server crashes again before delivering its message, recovery cancels that unstarted run. Its message is system-generated, so it is neither requeued nor eligible for another continuation.
- **Confidence:** High.
- **Smallest fix:** Recognize prepared continuations during recovery and retain their pending start effects.

**State:** Fixed. Such a run stays and is started at the next start, up to three times. `standins/check.mjs` ends the server twice, the second time just before the message is sent. The version before fails there.

#### 70. Medium — Interrupted worktree removal can strand its files

- **Rust:** `rust/src/git_actions.rs:901–921`, `rust/src/rpc.rs:276–282`
- **Original:** `apps/server/src/vcs/worktreeRemoval.ts:300–322`
- **Failure:** Rust renames the worktree before awaiting Git's removal command. If the request is cancelled or the server crashes during that interval, the restoration code is never reached. The worktree's files remain under an unexpected temporary name.
- **Confidence:** High.
- **Smallest fix:** Make the removal recoverable across cancellation and restart, including restoration of the renamed directory.

**State:** Fixed. A removal that began goes on when the window is closed. After a crash the folder keeps its other name until someone removes the worktree again: that first gives it its old name back, or deletes what is left of it when Git had forgotten it. Tested.

### User-visible behaviour

#### 71. High — Restart continuation ignores project-specific settings

- **Rust:** `rust/src/core/recovery.rs:179–181,241–255,724–726`
- **Original:** `apps/server/src/orchestration-v2/ProviderRuntimeRecoveryService.ts:1306–1332`, `apps/server/src/orchestration-v2/RestartContinuation.ts:221–225`
- **Failure:** Disable automatic continuation for a particular project while keeping it enabled globally. After restarting the server, interrupted work in that project can resume and execute further commands.
- **Confidence:** High.
- **Smallest fix:** Resolve the effective project setting both when preparing and when starting a continuation.

**State:** Fixed for both moments. Tried in the same check as 69: the project that does not want it stays stopped.

#### 72. Medium — Push can report success when the remote branch is gone

- **Rust:** `rust/src/git_actions.rs:143–148,197–208`
- **Original:** `apps/server/src/vcs/GitVcsDriverCore.ts:6730–6768`
- **Failure:** Delete a published branch remotely without refreshing the local tracking reference. Rust sees that the cached reference contains the local commits and skips the push. The remote branch remains deleted. A separate push URL creates a similar discrepancy.
- **Confidence:** High.
- **Smallest fix:** Verify the actual publication destination before skipping a push.

**State:** Fixed. Git now always asks the remote, and the answer decides whether there was something to push. That also covers another push address. Without a network a push says that it failed, also when there was nothing to push. Tested.

### Memory, handles and processes

#### 73. Medium — Automatic text generation can leave child processes running

- **Rust:** `rust/src/core/titles.rs:82–93,313–339,432–487`
- **Original:** `apps/server/src/textGeneration/CodexTextGeneration.ts:397–405,442–478`, `apps/server/src/process/SpawnWorker.ts:398`
- **Failure:** The automatic title generator uses `kill_on_drop` on the immediate child without the Windows Job Object used by regular conversations. A timeout can leave descendant processes running. Cancellation during Codex generation also skips removal of the temporary schema and answer files.
- **Confidence:** High for the missing cleanup, conditional on the executable spawning descendants.
- **Smallest fix:** Reuse the process-tree runner and make temporary-file cleanup cancellation-safe.

**State:** Fixed. Titles and commit messages use the same runner as other commands, which ends the whole tree when the time is over or nobody waits any more, and the two files go away in every case. When the server itself is killed on Windows, such a program ends by itself, because its input is closed.

### Earlier findings that are still open

The following findings above remain wholly or partially open in the inspected source.

| Finding | State                                            | Current location                                 |
| ------- | ------------------------------------------------ | ------------------------------------------------ |
| 1       | Conditional, depending on filesystem permissions | `rust/src/home.rs:94–105`                        |
| 14      | Partially open                                   | `rust/src/thread.rs:982–993`, `1137–1169`        |
| 15      | Partially open                                   | `rust/src/thread.rs:890–978`                     |
| 34      | Still open                                       | `rust/src/core/commands.rs:332–395`              |
| 36      | Partially open                                   | `rust/src/core/codex.rs:678–688,753–770,942–982` |
| 38      | Partially open for queued work                   | `rust/src/core/runs.rs:663–786`                  |

**State:** Looked at again.

- **1:** The folder is closed with mode 0700 before anything is in it. On a disk that knows no such rights this server warns and goes on, because the original does not do more.
- **14 and 15:** Nothing open was found. A deleted thread gives no snapshot and no history, and what a window missed starts at the deletion. History takes the entry, the start, the gap and the view.
- **34:** Still open in part, for the reason under it.
- **36:** Nothing open was found in the source: commands are remembered while they run, ended on a stop, and an end that is not confirmed keeps the run open. It was never tried with the real Codex.
- **38:** Right. A message that waited while its account was turned off was still sent. Fixed: the run ends and says why. `standins/check.mjs` tries it.

The source fix for finding 62 is present. Real Windows behaviour remains unverified.

No files changed, servers started, or runtime tests performed.

## Fifth review, of the changes from dc980a75 to cecc092f

Findings 74 and 77 were compared with the source once more and hold. 74 comes first: it can delete a folder that is not ours. Check each finding against the source, because it can be wrong or fixed already, and write **State** under it with what came out.

Reviewed `origin/cloud/rust-app` at `cecc092f`, limited to changes since `dc980a75`, against `origin/main` at `3d35ecc1`.

All findings are based on source inspection. No files changed, servers started or runtime tests performed.

### Security

#### 74. High — Worktree removal can delete unrelated folders

- **Rust:** `rust/src/git_actions.rs:850–886`
- **Original:** `apps/server/src/vcs/worktreeRemoval.ts:220–238,303–309`
- **Failure:** A worktree removal request for a folder named `archive` can recursively delete an unrelated folder named `archive.removing-12345678`. The recovery code trusts the naming pattern and runs before validating worktree ownership, usage or the force flag. The target can be outside the project.
- **Confidence:** High.
- **Smallest fix:** Persist a removal record containing the verified worktree identity and temporary path. Recover only recorded removals.

**State:** Fixed. It was right. A removal is now written down in the data folder (`removals`) after all checks and before the folder gets its other name. Only a folder that is written down there, and whose file `.git` still says the same, gets its name back or is deleted. `standins/check.mjs` puts a folder `….removing-12345678` beside a worktree and removes the worktree: the version before deletes it. Removals by the version before, if they were cut short, are left alone.

### Lost or damaged data

#### 75. High — Another thread can start working during a file rewind

- **Rust:** `rust/src/core/rewind.rs:202–231,256–292`, `rust/src/core/runs.rs:134–181`
- **Original:** `apps/server/src/workspace/workspaceLease.ts:206–225`, `apps/server/src/orchestration-v2/ProviderTurnStartService.ts:3824`
- **Failure:** After the isolation check passes, another window can launch a thread in an overlapping folder. Its agent can modify files while the rewind restores or deletes them.
- **Confidence:** High for the race.
- **Smallest fix:** Reserve overlapping workspaces exclusively during restoration and make provider startup respect that reservation.

**State:** Fixed. Going back with files, and removing a worktree, now need the folder for themselves, with everything above and inside it; the start of an agent, a commit and a change of branch wait for that (`reservations.rs`, as in the original). Who else works there is looked at after the folder is taken. `standins/check.mjs` tries it with a Git filter that takes seven seconds: the version before loses the file of the other thread.

#### 76. High — A refused commit can corrupt the newly checked-out branch's index

- **Rust:** `rust/src/git_actions.rs:488–515,542–576`
- **Original:** `apps/server/src/vcs/GitVcsDriverCore.ts:6160–6162`
- **Failure:** Start a commit on branch A and switch to branch B during staging. The new branch check refuses the commit, but the subsequent recovery can install branch A's saved index into branch B.
- **Confidence:** High.
- **Smallest fix:** Save the original HEAD identity and verify it under the index lock before restoring the index.

**State:** Fixed. The commit that is checked out is remembered, and compared under Git's own lock before the index comes back. A change of branch is also noticed before anything is staged, because staging now holds that lock. Tested with a branch that changes between staging and the commit.

#### 77. High — Restart can repeat a completed file rewind

- **Rust:** `rust/src/core/rewind.rs:290–302,380–391,410–424`
- **Failure:** Kill the server after the rewind's database transaction commits but before its outbox entry is completed. Edit a file while the server is stopped. On restart, the pending rewind restores the old snapshot again, discarding the new edit. Interrupted checkpoint-reference cleanup can also be skipped because the affected records are already marked stale.
- **Confidence:** High.
- **Smallest fix:** Record the completed restoration and remaining reference cleanup durably in the same transaction as the rollback events.

**State:** Fixed, and it goes a little further than the original. The record of the work says how far it is: files going back, files back, and, together with the events, which snapshots still have to go. A start only does the rest. When the server stops in the middle of putting files back, the next start does that part again and first keeps the files as they are then in `refs/t3/…/after-stop/…`, so nothing written since is lost. `standins/check.mjs` tries the case of the finding: the version before undoes the edit.

#### 78. High — Rewinding across provider changes leaves discarded conversation history accessible

- **Rust:** `rust/src/core/rewind.rs:76–83,317–325,344–365`
- **Original:** `apps/server/src/orchestration-v2/Orchestrator.ts:17575–17596`
- **Failure:** Complete two turns with Claude, switch to Codex and rewind to the first Claude turn. Rust accepts the checkpoint and marks later runs rolled back, but resets only Codex's native conversation. Switching back to Claude can resume the supposedly discarded second turn.
- **Confidence:** High.
- **Smallest fix:** Verify that the target provider turn belongs to the active provider conversation, following the original admission rule.

**State:** Fixed. The original's rule holds when it is asked and again when it is done, with its words. To the very start of a thread is still allowed, as in the original; there, the conversations of all accounts that did a part of what is taken back begin anew, which the original does only for the one in use. `standins/check.mjs` tries both.

#### 79. Medium — Rewinding a parent removes context from an existing fork

- **Rust:** `rust/src/core/prompt.rs:463–489,502–508`, `rust/src/core/rewind.rs:355–366`
- **Original:** `apps/server/src/orchestration-v2/ContextHandoffService.ts:171–185`
- **Failure:** Fork a conversation containing an important instruction, then rewind its parent before that instruction. The fork still displays the inherited message, but its next agent session omits the message from its context.
- **Confidence:** High.
- **Smallest fix:** Construct inherited context using the fork's recorded run IDs.

**State:** Fixed, with the runs that the fork wrote down when it was made. `standins/check.mjs` tries it.

### User-visible behaviour

#### 80. Medium — Provider changes can race with a pending rewind

- **Rust:** `rust/src/core/commands.rs:1136–1139,1258–1269`, `rust/src/core/rewind.rs:213–219`
- **Original:** `apps/server/src/orchestration-v2/Orchestrator.ts:5398–5409,3333–3359`
- **Failure:** Request a rewind in one window and change providers in another. Rust accepts both commands without coordinating them. The pending rewind can fail or complete against the previous provider after the selection changes.
- **Confidence:** High.
- **Smallest fix:** Consult the pending rollback effect before accepting provider changes or starting queued work.

**State:** Fixed. While a thread goes back, another account is refused with the words of the original, waiting messages stay where they are, and a new message with the same account starts right after. Before, such a message could also make going back fail. `standins/check.mjs` tries these.

#### 81. Medium — Automatic Codex titles can inherit incompatible Daybreak settings

- **Rust:** `rust/src/core/titles.rs:451–496`
- **Original:** `apps/server/src/textGeneration/CodexTextGeneration.ts:346–357,386`
- **Failure:** An account configured with `daybreak=true` can fail to generate a title when its text-generation model does not support Daybreak. The original overrides this setting where supported by the installed CLI.
- **Confidence:** High for the configuration difference.
- **Smallest fix:** Apply the original version-aware `daybreak=false` override.

**State:** Fixed as in the original, also for commit messages: `daybreak=false` comes after the account's own arguments. With `--strict-config` Codex is asked for its version first, and an unknown one leaves the word out. `standins/check.mjs` tries it.

### Earlier findings still wholly or partially open

Numbers refer to `trial/REVIEW.md`.

| Finding | Remaining issue                                                                                                                                                                                                            |
| ------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1       | Conditional. `home.rs:101–110` continues when filesystem permission restrictions fail.                                                                                                                                     |
| 9       | Partial. `branches.rs:187–255` still misses certain workspace-file repositories and repositories using a `.git` file.                                                                                                      |
| 34      | Partial. Stop, steer and approval delivery still use transient tasks (`core/commands.rs:374–398`).                                                                                                                         |
| 45      | Open. Multiple-repository worktree creation is explicitly refused (`core/launch.rs:226–231`).                                                                                                                              |
| 64      | Partial. Codex text generation still omits the original's `T3CODE_CODEX_LAUNCH_ARGS` environment override (`core/accounts.rs:72–74`).                                                                                      |
| 66      | Partial. The second branch check precedes an index listing of up to 512 MB (`git_actions.rs:549–563`), leaving a potentially substantial race window.                                                                      |
| 67      | Partial. Staging changes made before the post-staging index comparison can still be overwritten (`git_actions.rs:546–576`).                                                                                                |
| 69      | Partial. Prepared continuations survive a second crash, but their retry counter increments only upon completion, so repeated pre-delivery crashes bypass the limit (`core/recovery.rs:286–292`, `core/events.rs:749–754`). |
| 70      | Partial. Crash recovery still requires another removal request (`git_actions.rs:850–886`).                                                                                                                                 |
| 73      | Partial. The new text-generation runner uses asynchronous `taskkill` without a Windows Job Object or confirmed termination (`extra/process.rs:66–75,167–175`). Descendants can survive.                                    |

**State of these.**

- **70:** Fixed together with 74. The next start gives a worktree its name back when Git still knows it, before anyone can connect, and deletes what is left of one that Git forgot. `standins/check.mjs` tries both.
- **66:** Fixed. Nothing is listed any more between the second look at the branch and the commit. Between staging and that look nobody can change the branch. A moment of milliseconds stays, as in the original.
- **67:** Fixed. Staging happens on a copy while Git's lock is held, so what others stage cannot be mistaken for the work of this commit. When a commit is refused, only its own staging is undone, file by file, as in the original. If the server is killed in just the moment of staging, `index.lock` stays, as after a killed Git; the next commit names the file.
- **64:** Fixed. `T3CODE_CODEX_LAUNCH_ARGS`, of the account or of the server, takes the place of the arguments in the settings, for titles, commit messages and conversations. Tested.
- **73:** Fixed. On Windows, titles and commit messages run in a job, which ends with everything in it when the answer is there, when the time is over, when nobody waits any more, and when the server is killed. Tested in Wine with a program that starts another one.
- **69:** Fixed. Each start that finds such a run unsent counts now, so a message that takes the server down with it is given up after three times. `standins/check.mjs` looks at the count.
- **34:** The outbox would not help: the original throws the stop, the steer and the answer in it away at a restart as well, and what this server does then is the same as before (a stopped run is closed, an unread message waits again). But there was a real loss behind it: when a window was closed right after it sent a command, the command was stored and never carried out, so a new thread stayed "starting". Fixed: what changes something goes to its end, whoever asked. `standins/check.mjs` closes 12 windows in the middle, and the version before loses some of them.
- **9:** Fixed. The folders of the first `.code-workspace` file that can be read count, and a repository whose `.git` is a file that leads to a history of its own. Worktrees and submodules still belong to another repository. Tested.
- **1:** Not changed, for the reason given above: on a disk that knows no such rights the original goes on as well.
- **45:** Still open. It needs the task folders of the original, which are a feature of their own. The app says so and makes nothing incomplete.
