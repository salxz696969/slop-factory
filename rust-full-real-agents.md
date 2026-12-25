# Rust only app: what goes wrong with the real agents and with old threads

Reviewed `origin/cloud/rust-full` at `c35c63d6`. **This file is still being written**: the parts are not in their final order and some findings stand in two parts.

# Part: Real data: databases of the TypeScript server in the Rust server

How: the tests of `apps/server` ran the recorded Codex and Claude transcripts into database files (a patched copy
of the checkout outside the repo), and both servers were started on copies of each file. Both servers used the
stand-ins of `rust/standins`, never a real agent.

## D1. Critical — a thread in which a turn was once stopped early or could not start never answers again

- **Rust:** `rust/src/core/runs.rs:93-99` and `:125` (`ordinal: turns + 1`, where `turns` is `count(*)`).
- **TypeScript:** `apps/server/src/orchestration-v2/ProviderTurnStartService.ts:193-215` (`max(ordinal) + 1`, plus one
  for each attempt that started without a stored turn, so numbers are left out on purpose).
- **Steps (seen happen, twice):** today's server, thread with two finished turns. Send a message and press Stop
  while Claude Code is still starting (tried at 1.2 s and 2.5 s with a program that needs 3 s to start), twice. Send one more, it is
  answered. The turns now have the numbers 1, 2, 5. The same comes from two starts that failed (the program ended at
  once, as when it is signed out or being updated). Open a copy in the Rust server and send messages.
- **Today's server:** goes on with 6, 7, ...
- **Rust server:** the first message gets number 4 and works, the next one wants 5, which is there, and ends with
  "UNIQUE constraint failed: orchestration_v2_projection_provider_turns.provider_thread_id, ...ordinal". The count
  never changes after that, so every later message in this thread fails in the same way. With one left out number the
  very first message fails. The owner loses the thread for the trial, and only sees a database error.
- **Smallest fix:** `SELECT coalesce(max(ordinal), 0)` for the new number; keep `count(*) > 0` for `earlier_turns`.

# Part: Claude Code

## C1. Critical — A message sent into a running turn is answered twice, and the first answer is cut off after 20 seconds

- **Rust:** `rust/src/core/claude.rs:682-685` (waits 20 seconds for the next answer), `:390-396` (ends the turn when they are over, also while Claude writes), `rust/src/core/recovery.rs:712` (the message goes into the queue again)
- **Today:** `ClaudeAdapter.ts:14942-14965`: the result is held until Claude ends the turn that answers the message. There is no time limit.
- **Steps:** while Claude writes its last words for the first message, send a second one, with an answer that takes longer than 20 seconds, such as "also change the tests". Claude ends its first turn with a result that names only the first message, and answers the second in its next turn.
- **Rust:** after 20 seconds the turn ends as "completed" in the middle of the answer. The message counts as never read, gets a run of its own and is sent to Claude **a second time**, while Claude still works on it. Claude does the work twice.
- Seen happen, with frames shaped as in the recordings (`user_message_uuids` in the result): the text stopped at word 19 of 26, and the agent got "and also this" at 0.0 s and again at 20.9 s.
- **Smallest fix:** wait for the 20 seconds only until the next sign of life. Take the time limit off `held` as soon as `command_lifecycle` with `started`, a `message_start` or an `assistant` message comes.

## C2. Critical — Work that Claude does in the background is ended after two minutes, and nobody is told

- **Rust:** `rust/src/core/claude.rs:641-658` (`background_tasks_changed`, `task_started`, `task_updated` and `task_notification` are not read), so `pendingBackgroundTasks` stays empty (`runs.rs:246`), and `rust/src/core/idle.rs:62-69` closes the agent after 120 quiet seconds. The four hours meant for background work never apply.
- **Today:** `ClaudeAdapter.ts:8420-8490` keeps the list, and `ProviderSessionManager.ts:2088-2117` keeps the agent open for it, up to four hours.
- **Steps:** ask Claude to run a long test or a helper agent in the background. It answers "started" and ends its turn. Send nothing.
- **Rust:** two minutes later the agent and everything it started are ended. The result never comes, and the thread looks finished: no row, no notice. A change of model, effort or access mode in the next message ends the work at once, also without a word (`claude.rs:233-241`); today's server refuses that with "Claude has background or scheduled work that this model or setting change would cancel".
- Seen happen, with the recording `claude_background_task_wake` and the end of the task after 165 seconds: the agent was gone before that, the session said `stopped`, and "WAKE_DONE" never came.
- **Smallest fix:** store the `tasks` of `system`/`background_tasks_changed` as `pendingBackgroundTasks` of the conversation (id, kind, description), and empty it when the process ends. `idle.rs`, `settle.rs` and `commands.rs:1185` read it already.

## C3. High — Any mistake at the start of Claude makes it lose an old conversation for good

- **Rust:** `rust/src/core/claude.rs:411-417` and `:467-499`: when the program ends before its first word, whatever the reason, it starts a new conversation and stores its id in place of the old one.
- **Today:** `ClaudeAdapter.ts:977`, `:2233-2235`, `:16739`: only "No conversation found with session ID" counts as lost. Every other end is a failed turn, and the next message opens the same conversation again.
- **Steps:** send a message in a thread that already has turns, while Claude cannot start once: `claude.exe` is being updated, its settings file cannot be read, a virus scanner stops it.
- **Rust:** the thread goes on in a new conversation that got a shortened text of the old one. The next messages stay there, also when Claude works again. The timeline says only "Recovered context".
- Seen happen: a stand-in that ended once with code 1 and "EPERM: operation not permitted" at `--resume`. The stored id changed, and the next start had a new `--session-id`.
- **Smallest fix:** call `start_over` only when `complaint()` or the result held "No conversation found" (or for a copy, as now). Otherwise fall through to the failed turn with the last line of the complaint. The same mistake in Codex is W9.

## C4. High — "Not signed in" looks like a finished answer

- **Rust:** `rust/src/core/claude_end.rs:27` (a result with `is_error` counts as good unless a limit was reached), `claude.rs:1267` (of `error` in a message only `rate_limit` is read)
- **Today:** `ClaudeAdapter.ts:14868-14875` with `authenticationFailureMessage`
- **Recorded message:** `claude_result_is_error`: `{"type":"result","subtype":"success","is_error":true,"api_error_status":401,"result":"Failed to authenticate. API Error: 401 …"}`
- **Today's server:** the run is **failed**, with "Claude could not authenticate. Sign in to Claude Code in this provider's settings, or run `claude auth login` …".
- **Rust:** the run is **completed**. The thread goes to "Recently done", a waiting message starts at once and fails the same way.
- Seen happen, with this recording.
- **Smallest fix:** remember `error == "authentication_failed"` like `limited`, and in `why_failed` treat `is_error` with an `api_error_status` as a failure.

## C5. Medium — After background work, the answer to a message stands under the wrong one

- **Rust:** `rust/src/core/claude.rs:631-640` (whatever Claude says belongs to the open turn, and any result ends it)
- **Today:** `ClaudeAdapter.ts:5737-5752` (a result with `origin.kind = task-notification`, or with the id of another message, is not the end of this turn)
- **Recorded messages:** `claude_background_wake_before_queued_prompt`: a background task ends just when a person sends the next message. Claude first reports on the task and then answers.
- **Today's server:** the report gets its own "background" run, the message gets its answer "RESUMED".
- **Rust:** the message "Use the SendMessage tool …" gets the answer "Agent B's kill is confirmed …" and is marked as finished. The work for it then runs under a row "Background activity updated". `claude_compact_after_peer_turn` goes wrong in the same way, and there the line "Context compacted" is missing.
- Seen happen, with both recordings.
- **Smallest fix:** keep the uuid that `user_message` gave the prompt. While `user_message_uuids` of a result does not name it, or `origin.kind` is `task-notification`, end a background run instead of the person's run.

## C6. Medium — The list of steps of Claude does not show

- **Rust:** `rust/src/core/claude.rs:1323` (only `TodoWrite`)
- **Today:** `ClaudeAdapter.ts:6581-6682` (`TaskCreate`, `TaskUpdate`, `TaskList`)
- **Rust:** shows a plain row for each of these calls and no list of steps. Seen happen with made messages in the shape that `ClaudeAdapter.ts` reads; no recording has them.
- **Smallest fix:** keep a map from task id to text and status, change it at the result of these three tools, and hand it to `turn.todo` as for `TodoWrite`.

## C7. Medium — "Cancel" at an approval of Claude ends in a red error

- **Rust:** `rust/src/core/claude_end.rs:36-40`, `claude.rs:704-709` (`terminal_reason` `aborted_tools` and `aborted_streaming` are not known)
- **Today:** `ClaudeAdapter.ts:5648-5654`: the run is "interrupted"
- **Steps:** Supervised; at an approval, the three dots, then Cancel.
- **Rust:** the run is "failed" with "Provider error". Seen happen, with a made result in the shape that the Agent SDK describes.
- **Smallest fix:** in `result`, these two reasons give `("interrupted", None)`.

## C8. Medium — Commands of Claude that answer without the model show nothing

- **Rust:** `rust/src/core/claude.rs:691-718` (the text of the result is only used for failures)
- **Today:** `ClaudeAdapter.ts:14770-14784`: when Claude wrote no message, the text of the result is shown
- **Steps:** a command such as `/context`, or `/compact` in a thread with too little to compact.
- **Rust:** the run ends as completed with nothing below the message. Seen happen, with made messages.
- **Smallest fix:** when `said` is empty and `result` holds text, add a reply with it before `finish`.

## C9. Medium — In Supervised, a helper agent in the background is refused without asking

- **Rust:** `rust/src/core/claude.rs:746-749`
- **Today:** `ClaudeAdapter.ts:15249-15290` (`backgroundAgentAsking`) shows the approval under the turn that started the helper
- **Rust:** after the turn ended, every question of the helper is answered with "No active turn for this tool request." The helper gives up, and the person sees nothing. Seen happen, with made messages.
- **Smallest fix:** when `request.agent_id` is there and no turn is open, start a background run with `runs::wake` and ask in it.

## C10. Medium — One line that is not UTF-8 ends the agent

- **Rust:** `rust/src/core/program.rs:167` with `claude.rs:370` and `codex.rs:136` (`next_line` gives an error, and the loop ends). For Codex this ends the listening for **all** threads of the account.
- **Today:** Node replaces such letters, and the Agent SDK leaves out lines that are not JSON.
- **Steps:** on Windows a `.cmd`, a wrapper or a hook that writes a message with letters like "é" in the code page of the console to the output.
- **Rust:** the run fails with "Claude Code process ended unexpectedly", though it goes on. Seen happen, with one line of Latin-1.
- **Smallest fix:** read with `read_until(b'\n')` and `String::from_utf8_lossy`.

# Part: Codex

Rust files are on `cloud/rust-full` at `c35c63d6`. `CodexAdapter.ts` stands for `apps/server/src/orchestration-v2/Adapters/CodexAdapter.ts`. "Seen happen" means: a program that speaks as `codex app-server` played the message to a real run of the Rust server, and I read what it answered and stored. The real Codex was never used.

## C1. High: Codex may use no MCP tool that asks first, also with full access

- **Rust:** `rust/src/core/codex.rs:852-909` (the last arm refuses), `:312-318`. **Today:** `CodexAdapter.ts:7456-7615`, `CodexMcpElicitation.ts`.
- **Message:** `mcpServer/elicitation/request`, for example with `"serverName":"github"`, `"mode":"form"`, an empty form and `_meta.codex_approval_kind: "mcp_tool_call"`.
- **Steps:** a Codex thread with Full access. Let it use a tool of an MCP server that changes something, or the in-app browser (`preview_open`, `preview_act`, `preview_evaluate`; `rust/src/extra/agent_tools/tools.jsonl` marks them as destructive and open world).
- **Today's server:** with full access it says yes by itself. In other modes it shows a card with Approve, Decline, "Always allow".
- **Rust:** answers `{"error":{"code":-32601,"message":"This server does not support it."}}` in every mode. No card, no line in the thread. Without a yes Codex does not run the tool. Rust even copied the policy with `mcp_elicitations: true`, whose only purpose is to let these questions through.
- **Smallest fix:** answer `{"action":"accept","content":{},"_meta":null}` with full access when the form has no required field (`toMcpElicitationResponse` has the exact shape), otherwise show an `mcp-elicitation` card, and answer `{"action":"cancel"}` for what cannot be shown.
- **Seen happen** (the refusal). That Codex then skips the tool follows from the protocol and was not seen.

## C2. High: any error while opening an old conversation silently starts a new one

- **Rust:** `rust/src/core/codex.rs:385-394` (`.ok()`), `:420-426`. **Today:** `CodexAdapter.ts:9139-9176`, `:10080-10100`, `ProviderTurnStartService.ts:2911-2919`.
- **Message:** the answer to `thread/resume` is `{"error":{"code":-32600,"message":"thread … already has an active writer"}}`.
- **Steps:** in today's app let Codex answer in a thread. Within two minutes (so long today's app keeps it loaded) open the copy of the same thread in the Rust app and send a message. Both use the same `~/.codex`, and Codex lets only one program write to a conversation.
- **Today's server:** says "This conversation is open in another Codex client … Quit that client, then send your message again." An archived conversation is unarchived and opened again, one that is "closing" is waited for and opened again, and after a time limit or an ended connection the turn fails instead of splitting the conversation.
- **Rust:** starts a new conversation (`thread/start`), gives it what was said as text and forgets the old one for ever: `nativeThreadRef` now names the new one. The only sign is the row "Recovered context". What Codex read, ran and thought before is gone, and long threads are cut to fit. The same happened with "is archived" and with an unreadable `config.toml` (`-32603`), so a typing mistake there costs every thread its conversation, one after another.
- **Smallest fix:** start a new one only for "no rollout found" and "thread not found"; try again after `thread/unarchive` for "is archived" and after `thread/closed` for "is closing"; fail the run with the message of Codex for all else.
- **Seen happen**, with all three messages.

## C3. High: Stop does not stop helper agents of Codex

- **Rust:** `rust/src/core/codex.rs:995-1036`, `:731-742`, `:189-200`. **Today:** `CodexAdapter.ts:10484-10518`, `:10547-10610`.
- **Message:** `subAgentActivity` (`kind: "started"`), then `turn/started` and `item/started` with the `threadId` of the helper, as in the fixture `subagent_v2_approval`. Then Stop.
- **Today's server:** sends `turn/interrupt` to the turn of every helper, also to one that wakes up later, and ends their commands.
- **Rust:** sends one `turn/interrupt`, for the main conversation, and shows "Interrupted" after 43 ms. Messages with the `threadId` of a helper are dropped in `route`, so Rust knows neither its turn nor its commands. The helper goes on and can still change files, while the snapshot after the run is already taken and the thread looks quiet.
- **Smallest fix:** remember `threadId → turnId` of conversations that `subAgentActivity.agentThreadId` or `collabAgentToolCall.receiverThreadIds` name, and send `turn/interrupt` to each of them in `stop`.
- **Seen happen** that nothing is sent to the helper. That it then goes on was not seen; today's server interrupts them itself for that reason.

## C4. High when helpers are used: questions of a helper agent are refused

- **Rust:** `rust/src/core/codex.rs:193-199`. **Today:** `CodexAdapter.ts:7238-7319` finds the turn of the helper by `turnId`.
- **Message:** fixture `subagent_v2_approval`: `item/commandExecution/requestApproval` with the `threadId` of the helper.
- **Today's server:** shows the card and goes on after the answer (the fixture answers `accept`). With full access it says yes at once.
- **Rust:** no card ever appears (waited 8 seconds for one), Codex gets the error `-32601`. With **full access** the same happens to the "dangerous" commands that Codex still asks about, such as `rm -rf build`: the main agent may run them (`:858`), its helpers may not.
- **Smallest fix:** in `route`, hand a request of a helper to the conversation of its parent and answer it there like one of the parent. That needs the same list as C3.
- **Seen happen**, both cases.

## C5. Medium: `/compact` is offered for Codex and does nothing

- **Rust:** offered at `rust/src/core/providers.rs:282`, sent as words at `rust/src/core/codex.rs:496-499`. **Today:** `CodexAdapter.ts:10107-10116`, `ProviderTurnStartService.ts:666`.
- **Steps:** in a Codex thread choose "compact" from the menu after `/`, or type `/compact`.
- **Today's server:** sends `thread/compact/start` and shows "Compacting context".
- **Rust:** sends `turn/start` with the text `/compact`. The model answers to that word, the conversation stays as full as before, and it costs a turn.
- **Smallest fix:** when the whole message is `/compact`, send `thread/compact/start` with the `threadId` instead of `turn/start`; the turn that follows comes as `turn/started` and `turn/completed` as always.
- **Seen happen.**

## C6. Medium: work in the background is shown as finished, and its end is lost

- **Rust:** `rust/src/core/codex.rs:743-745` (nothing is heard without a turn), `rust/src/core/runs.rs:385-460` (`close_rows` closes with `completed`). **Today:** `CodexAdapter.ts:6929-7030`, `:6632`.
- **Steps:** "Start the tests in the background and tell me when they are done." The turn ends while the command runs.
- **Today's server:** the command stays "running" after the turn, its output goes on, and when it ends the thread wakes with a new run that tells Codex the exit code and the last lines.
- **Rust:** the row says `completed` with the end of the turn, without an exit code and output, although the command still runs. When it fails later (`exitCode: 1`), nothing is stored and Codex is not told, so the promised message never comes. The row even carries `completionWake: "always"`. After two minutes the agent is closed and the command with it; `rust/README.md` names only this last part.
- **Smallest fix:** keep commands with a `processId` open in `close_rows`, handle `item/completed` for them without a turn, and start a run with the text of `codexBackgroundCommandDetail`. Until then: do not write `completed`, but `interrupted`.
- **Seen happen.**

## C7. Medium: a permission request (`item/permissions/requestApproval`) is refused

- **Rust:** `rust/src/core/codex.rs:906-909`. **Today:** `CodexAdapter.ts:7394-7454`.
- **Steps:** a thread with "Supervised" or "Auto-accept edits" in which Codex wants to write outside of the project folder or use the network.
- **Today's server:** a card with the folders and "network". **Rust:** no card, the error `-32601`, and Codex has to do without.
- **Smallest fix:** a card like the other two; answer `{"permissions": <as asked>, "scope": "turn" | "session"}`, or `{"permissions": {}, "scope": "turn"}` for a no.
- **Seen happen.** With full access Codex does not ask this.

## C8. Medium: nothing tells that Codex lost its connection and tries again

- **Rust:** `rust/src/core/codex.rs:800-805`. **Today:** `CodexAdapter.ts:6482-6600`.
- **Message:** `error` with `willRetry: true` and "Reconnecting... 1/5".
- **Today's server:** a row in the thread with the reason and the number of the try, which goes away when Codex speaks again. **Rust:** nothing. With a bad network or an overloaded service the thread only shows "Working", for minutes, and looks frozen.
- **Smallest fix:** store the row of the failure with status `running` and `retry: {attempt, maxAttempts}`, and close it with the next words, tool or end.
- **Seen happen.**

## C9. Medium: a reached limit has no time, and some limits do not count as one

- **Rust:** `rust/src/core/codex.rs:1105-1130`. **Today:** `CodexAdapter.ts:1446-1498`, `:1529-1541`, `:6169-6219`.
- **Message:** `account/rateLimits/updated` with `resetsAt`, then `turn/completed` with `codexErrorInfo: "usageLimitExceeded"`.
- **Today's server:** the row "Usage limit reached" carries `resetAt`, from what Codex sent before, or asked with `account/rateLimits/read`. `rateLimitExceeded` and `responseTooManyFailedAttempts` with status 429 count as a limit too. The message is `additionalDetails`, when Codex gives any.
- **Rust:** `resetAt` is `null` although the time came a moment before; the other two are plain "Provider error"; `additionalDetails` is not read, so the reason can be only "stream disconnected".
- **Smallest fix:** keep the last `rateLimits` in `Shared` and take the `resetsAt` of the window with 100 percent; add the two codes to the list; prefer `additionalDetails`.
- **Seen happen** for the time, **compared with the source** for the rest.

## C10. Medium: a made picture is stored as text and not shown

- **Rust:** `rust/src/core/codex.rs:1492-1500`. **Today:** `CodexAdapter.ts:7093-7111`, `:6769-6779`.
- **Message:** `item/completed` with `type: "imageGeneration"`, `result: "<the picture in base64>"`, `savedPath`.
- **Today's server:** a row "generating", then the picture in the thread. **Rust:** a tool row named `imageGeneration` whose input is the whole base64 text: 2 MB for a picture of 1.5 MB, in the event log and in the row, and sent again to every window that opens the thread. The picture itself is not to be seen. `imageView` shows as a tool row without the picture.
- **Smallest fix:** drop `result` in the last arm at once, so that nothing big is stored. Then read `savedPath` as an attachment of the answer.
- **Seen happen.**

## C11. Medium: opening a very long conversation asks for all of it and gives up after 60 seconds

- **Rust:** `rust/src/core/codex.rs:385-393` (no `excludeTurns`), `:219`. **Today:** `CodexAdapter.ts:10014-10015` (`excludeTurns: true`), `:607` (two minutes).
- **Today's server:** asks for the conversation without its turns, and a time limit fails the run, because Codex may have opened it all the same.
- **Rust:** gets every turn with its outputs and pictures as one line, holds it in memory twice and throws it away. When that takes longer than 60 seconds, C2 follows: a new conversation without the memory of the old one. Its own fork does pass `excludeTurns` (`:404`).
- **Smallest fix:** `"excludeTurns": true` in the parameters of `thread/resume`, 120 seconds for it, and an error instead of a new conversation when the time is over.
- **Compared with the source.**

## C12. Low: one Codex that hangs holds up all others for a minute

- **Rust:** `rust/src/core/codex.rs:63-83` (the lock over all accounts is held while a program starts), `:219`. **Today:** each account has its own session, with 30 seconds for `initialize`.
- **Steps:** two Codex accounts. The program of one says nothing after it started (the first start on Windows with a virus scan, or a wrong path to something that waits). Send a message in a thread of the other.
- **Rust:** the other thread waited 60,068 ms until the first one failed. The loop that ends unused programs waits too.
- **Smallest fix:** a lock per account, for example an `Arc<Mutex<Option<Arc<Shared>>>>` in the map.
- **Seen happen.**

## C13. Low: smaller things that only look different

- While Codex compacts by itself, nothing shows until it is over (**seen**; today "Compacting context", then the size before and after). `codex.rs:1459`.
- Thinking appears when it is finished, not while it is written, and raw thinking (`item/reasoning/textDelta`, `content`) never (**seen**). `codex.rs:1390-1401`.
- A question with buttons that does not hold up the turn (`agentMessage` with `delivery: "async"` and `questions`) shows only its text, without the buttons (**seen**). `codex.rs:1373`.
- A hook that stops the turn or warns shows nothing (**seen**). Today `CodexAdapter.ts:6322`.
- An old thread whose goal (`/goal`) is still active: Codex goes on with it by itself after `thread/resume`. Today that turn belongs to a run or is stopped. Rust shows none of it, and Codex works unseen with what the thread may do (**seen** with a played goal turn). Do not open such a thread in the trial.

# Part: Windows, accounts, files and tools

## W1. Critical — A second Codex account silently works with the first one's sign-in

- **Rust:** `rust/src/core/accounts.rs:51-89` (`read` knows only `homePath`), `:287-301`, `:305-328`; `rust/src/core/providers.rs:253-271`
- **Today:** `apps/server/src/provider/Drivers/CodexHomeLayout.ts:62-87` and `:89-106`, `CodexManagedHome.ts:6-21`, `Drivers/CodexDriver.ts:214`, `:237-275`
- **Steps:** an account in `settings.json` with `"shadowHomePath": "~/.codex-work"`, or one that the app itself made with "Add ChatGPT account" (`AddCodexAccountDialog.tsx:73` writes only `"setupMode": "managed"`). Choose it for a thread and send a message.
- **Today's server:** starts Codex with `CODEX_HOME` at the account's own folder (`auth.json` of its own, the rest linked to `~/.codex`) and `CODEX_SQLITE_HOME` at the shared one. A managed account gets its tokens from the server.
- **Rust:** ignores both fields and starts plain `codex app-server`, so with `~/.codex`. The account shows as ready, with the e-mail and the limits of the first account, and every turn uses the first account's plan. Nothing says so. `rust/README.md` lists both as "missing", but not that the wrong account is used.
- **Smallest fix:** refuse to run such an account, in `Account::program` and `look`: "This account needs its own Codex folder, which this server cannot make yet." Better: when the shadow folder already exists with an `auth.json` (today's server made its links), set `CODEX_HOME` to it and `CODEX_SQLITE_HOME` to the shared home; still refuse `managed`.
- **Trial branch:** not solved in `cloud/rust-full-trial`, see W2.

## W2. Critical, only in `cloud/rust-full-trial` — Signing the second Codex account in or out changes the first one

- **Rust:** `rust/src/core/signin.rs:97-100` (`is_own` leaves out only `managed`), `:884-891` and `:955` (start Codex with `Account::prepare`), `rust-ui/src/accounts.rs:228-229` (the window hides the "Shadow home path" field)
- **Today:** `Drivers/CodexDriver.ts:403-416` signs in with `homePath: effectiveConfig.homePath`, which is the shadow folder
- **Steps:** an account with `shadowHomePath`; Settings, Sign out (or Sign in with another login).
- **Today's server:** changes `auth.json` in the shadow folder only.
- **Rust:** runs with `~/.codex`, so it signs the main account out, or replaces its sign-in, also for the real Slop Factory and for Codex in a terminal. A copy of the threads does not protect against this: the sign-in is outside the copy.
- **Smallest fix:** `is_own` must also be false when `shadowHomePath` is not empty, until W1 is solved.

## W3. High — One large screenshot can make a Claude thread unusable

- **Rust:** `rust-ui/src/attach.rs:342-355` and `:380-394` (the file goes up as it is; only over 10 MB it becomes a plain file), `rust/src/core/prompt.rs:211-226`
- **Today:** `apps/web/src/lib/imageCompression.ts:538-575`, `:678-695` and `packages/client-runtime/src/imageAttachmentSize.ts:1-6`
- **Steps:** paste a screenshot of a 4K screen (3840 × 2160) into a Claude thread, best while a turn runs, and go on working with pictures in that thread.
- **Today's app:** makes every picture at most 2000 pixels on its longest side before it is sent, on by default. The reason stands there: "Anthropic rejects an image over 2000px on a side once a request holds more than 20 images, and Claude Code forwards images sent into a running turn unchanged, so one large paste breaks every later request in that thread."
- **Rust:** sends the full size. Nothing in the window or the server makes it smaller.
- **Smallest fix:** in `attach_picture` and before the upload of a file that is a picture, resize to at most 2000 pixels (the `image` crate is already used for this in `pictures.rs:63`).

## W4. Medium — A picture whose name ends wrong is sent with the wrong type

- **Rust:** `rust-ui/src/attach.rs:216-225` (type by the ending of the name), `rust/src/core/prompt.rs:211-219` (`media_type` is that type)
- **Today:** `ClaudeAdapter.ts:4069-4078` and `packages/shared/src/image.ts:55` look at the first bytes of the file
- **Steps:** save a picture of a web page as `x.png` that really is a JPEG or WebP (common with "Save image as") and send it to Claude.
- **Today's server:** sends the real type.
- **Rust:** sends `image/png` with JPEG bytes. The API refuses a picture whose bytes do not fit its type, and the picture stays in the conversation.
- **Smallest fix:** in `for_claude`, take the type from the first bytes (PNG, JPEG, GIF, WebP) and use the stored one only when they say nothing.

## W5. Medium — A Windows path in the launch arguments of an account loses its backslashes

- **Rust:** `rust/src/core/accounts.rs:73-75` and `:181` (`shell_words::split`, and `unwrap_or_default` for what it cannot read)
- **Today:** `packages/shared/src/cliArgs.ts:10-61` keeps a backslash unless a space or a quote follows
- **Steps:** launch arguments `--settings C:\Users\me\claude.json` or `-c sqlite_home=D:\codex\db`.
- **Today's server:** `C:\Users\me\claude.json`. **Rust:** `C:Usersmeclaude.json`, so every Claude turn of that account fails with "The --settings … cannot be read", or Codex makes a folder somewhere else.
- The same line drops **all** arguments without a word when one quote is not closed (`-c x=it's`), and everything after a word that starts with `#`. Today's server keeps them.
- Seen happen: both functions run side by side on the same texts.
- **Smallest fix:** port `tokenizeCliArgs` (50 lines) instead of using `shell_words`.

## W6. Medium — `~` in `CODEX_HOME` or `CLAUDE_CONFIG_DIR` of an account is not resolved for the agent

- **Rust:** `rust/src/core/accounts.rs:312-319` (`prepare` hands the value over as written; only `home_folder` at `:293-297` resolves it, for the usage page)
- **Today:** `packages/provider-core/src/server/instanceEnvironment.ts:68` with `pathExpansion.ts:14-18`
- **Steps:** an account that has its own folder through its variables, such as `CLAUDE_CONFIG_DIR` = `~/.claude-work`.
- **Today's server:** gives the agent `C:\Users\…\.claude-work`. **Rust:** gives it the text `~/.claude-work`. Claude takes that as a folder below the project: it is not signed in there, finds no old conversation, and writes a folder named `~` into the project. Codex refuses to start with a home that does not exist.
- **Smallest fix:** in `prepare`, use `expand(value)` for these two names.

## W7. Medium — The first message after every pause can miss the MCP tools of the person

- **Rust:** `rust/src/core/claude.rs:171-206`, `rust/src/core/accounts.rs:305-311` (the variable is never set); `rust/src/core/idle.rs` ends Claude after two quiet minutes, so almost every message opens it again with `--resume`
- **Today:** `ClaudeAdapter.ts:2737-2764`: on resume it sets `MCP_CONNECTION_NONBLOCKING=0`, because "a resumed session's first request otherwise goes out before its MCP servers connect, and Claude Code tells the agent they disconnected"
- **Steps:** Claude with an MCP server in its own settings; send a message, wait three minutes, ask for something that needs this server.
- **Rust:** the request can go out before the server is connected, so Claude says that the tool is not there.
- **Smallest fix:** `.env("MCP_CONNECTION_NONBLOCKING", "0")` when `--resume` is used and neither the account nor the server has that variable.

(W1 to W7 were seen happen with the built server of `c35c63d6` and stand-ins that write down their environment, except: W2 and W3 and W7 were compared with the source. For W1 all four Codex accounts, the shadow and the managed one too, showed `ready` with the same e-mail and `codex:home:…/.codex`, and their programs got an empty `CODEX_HOME`. For W6 the test project afterwards held a folder named `~`. For W4 the agent got `image/png` with JPEG bytes. For W5 Codex got `-c sqlite_home=D:codexdb`.)

## W8. High — `/compact` in a Codex thread is sent to the model as a message

- **Rust:** `rust/src/core/codex.rs:457-512` (every message is `turn/start`; the word `thread/compact/start` is nowhere in `rust/src`), while `rust/src/core/providers.rs:282` offers the command for Codex
- **Today:** `CodexAdapter.ts:10106-10125` (`thread/compact/start`)
- **Steps:** a Codex thread with some history; choose `/compact` in the message box and send.
- **Rust:** Codex gets `turn/start` with the text `/compact`. The app-server knows no slash commands, so the model answers these words, and the context stays as full as it was. Nothing says that it did not work.
- Seen happen. `standins/codex.mjs` answers any text, so the checks cannot see it.
- **Smallest fix:** in `Conversation::turn`, when the text is exactly `/compact` without files, ask `thread/compact/start` with `{ threadId }` instead of `turn/start`; or leave the command out for Codex until then.

## W9. High — A Codex conversation that is open elsewhere is given up without asking

- **Rust:** `rust/src/core/codex.rs:393` (`thread/resume … .await.ok()`): any mistake counts as "Codex lost it"
- **Today:** `CodexAdapter.ts:428-441`, `:10090-10105`
- **Steps:** exactly the planned trial: the copy has the same Codex conversations as the real Slop Factory, and both use `~/.codex`. Send a message in a thread that is still open in the real one (or in the Codex app, or within two minutes after its last turn there). Codex answers `thread/resume` with code -32600, "… already has an active writer".
- **Today's server:** fails the message with "This conversation is open in another Codex client … Quit that client, then send your message again."
- **Rust:** starts a new Codex conversation, gives it a shortened text of what was said, and from then on the thread belongs to that new one. The timeline only says "Recovered context". The full history of tools and thoughts is gone for this thread, also after the other program is closed. The same happens for every passing reason, such as a mistake in `config.toml` or no answer within 60 seconds.
- Seen happen, with a stand-in that gives this answer.
- **Smallest fix:** start over only when the message says that the conversation does not exist (such as "no rollout found" or "thread not found"); return every other error, and for "already has an active writer" the sentence of today's server.
- **For the trial:** close the real Slop Factory first, or use only threads that are not open in it.

## W10. Medium — When Codex dies while a thread opens, the person waits a full minute

- **Rust:** `rust/src/core/codex.rs:208-226` (`ask`), `rust/src/core/program.rs:172-174` (`send` says yes as long as the writing task lives, not the program)
- **Steps:** Codex ends during `thread/resume` (a crash, an update that replaces it, a virus scanner).
- **Rust:** the answer to `thread/resume` fails at once, then `thread/start` goes to the dead program and waits 60 seconds. The thread shows "starting" all that time and then "Codex did not answer thread/start in time."
- Seen happen: 60.1 seconds.
- **Smallest fix:** in `ask`, return "Codex is not running." when `gone` is set, checked again after the entry was put into `answers`.

## W11. Medium — The look at a Codex account leaves out its launch arguments

- **Rust:** `rust/src/core/providers.rs:664` (`app-server -c thread_unload_delay_secs=0` only)
- **Today:** `CodexProvider.ts:669-690` with `codexLaunchArgs.ts:19-28`
- **Steps:** an account with `--profile work` or `-c model_provider=…` in its launch arguments.
- **Rust:** its status, plan, limits and list of models are those of the plain `config.toml`; its turns use the arguments. It can say "not signed in" for an account that works, and offer models that this provider does not have. Seen happen: the arguments of the look and of the turn differ.
- **Smallest fix:** `.args(&account.arguments)` there, as in `Shared::start`.

## W12. Low — Smaller differences, all compared with the source

- **Thinking turned off** (Claude Haiku 4.5 and own models): `claude.rs:184` always passes `--thinking=adaptive`, also when the choice is off. Today `ClaudeAdapter.ts:2962-2967`, `:3060` leaves the flag out then. Fix: no thinking flags when `alwaysThinkingEnabled` is false.
- **`--append-system-prompt` in the launch arguments of Claude** has no effect: the text of `initialize` replaces it. Today `ClaudeAdapter.ts:2958-2961`, `:3105` puts both together. Fix: take it out of the arguments and add it to `appendSystemPrompt`.
- **Word, Excel and PowerPoint files** get no text beside them (`DocumentText.ts:49-75`), and texts that today's server made before are not found, because `prompt.rs:174` looks for `name.docx.txt` and they are named `name.docx-v37.txt` (`attachmentPaths.ts:33-36`). The agent gets only the path. PDFs go to Claude as a path and not as a document (`ClaudeAdapter.ts:4084-4136`); it can read them itself.
- **A failed new title or commit message from Claude** shows raw JSON to the person: Claude writes the error as JSON to its output, and `titles.rs:360-366` shows the first 300 letters of the last line. Today `ClaudeTextGeneration.ts:112-127` takes out the message.
- **`codex login` in a terminal** while a thread is open: today `CodexDriver.ts:500-555` watches `auth.json` and starts Codex again; Rust goes on with the old sign-in until all threads of that account rested for about two minutes.
- **The tools of this app for Claude** are added with `mcp_set_servers` right before the first message, without waiting for the answer (`claude.rs:292-299`, `:315`); today's server waits (`ClaudeAdapter.ts:2117-2148`). The first turn after each start may not have the browser tools. Not provable without the real Claude; try it on the laptop.

W1 and W3 to W12 are the same in `cloud/rust-full-trial`; nothing there solves them.

## Looked at and found fine

- Finding the programs: `claude` and `codex` from npm (`.cmd` with a program or a script for Node behind it), pnpm (`%~dp0\..\`), `.exe` from WinGet and the installers, `~` and a path without ending in the settings, the order of `PATH`. A `.cmd` with an unknown form is started as it is; Rust puts quotes and `%` in its arguments the right way, and the JSON in them holds no line breaks.
- Spaces and other letters in home, data and project folders: played through on Linux with `home é x`. `\\?\` is taken off before a path goes to an agent, and the folder of a thread is handed over exactly as today's server stored it, so `--resume` looks in the same place.
- The environment: the variables of another Claude and `ELECTRON_RUN_AS_NODE` are taken out, names count without regard to case on Windows, a secret that is missing does not fall back to an inherited one, secret files have the names of today's server.
- No console windows, and a job that ends with the server (their tests need a real Windows).
- Flags and order of the start of Claude, compared with the Agent SDK 0.3.326: the same apart from W7 and W12.
- The nine tools for agents name no tool that is missing, except `html_render` once in the description of `preview_evaluate`. The text about this app names none. What is not given to agents is listed in `rust/README.md`.
- Titles and commit messages: the same flags as today's server, other MCP servers off, a time limit, a second and third try for the first title.
- Limits of both agents: windows, resets, the model with its own limit.
- `homePath` of Claude and Codex accounts, project switches for accounts, going on in another account (as text, also between accounts that share a home, where today's server goes on in the same conversation).

