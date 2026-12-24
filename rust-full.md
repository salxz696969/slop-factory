# Rust-only app review

Reviewed `origin/cloud/rust-full` at `a5cd1254` against `origin/main` at `3d35ecc1`. This is a source-only review. Documented missing features are excluded.

Findings 2, 3, 7, 9 and 16 were compared with the source once more and hold. This file is for the branch `cloud/rust-full`, where `trial/REVIEW.md` is the review of the Rust server. Check each finding against the source, because it can be wrong or fixed already, and write **State** under it with what came out.

## 1. Security

**1. High — Supervised access can appear enabled while full access remains active.**

- Rust: `rust-ui/src/composer.rs:76`, `:339`, `:826`
- Original: `apps/web/src/components/ChatView.tsx:2504`
- Selecting Supervised updates the Rust UI immediately. If the server rejects that change or disconnects, the local selection remains. A subsequent message can run with full access. The original waits for the mode change to succeed before proceeding.
- **Confidence:** High.
- **Fix:** Confirm the selected access mode with the server before dispatching a message.

**2. High — Terminal output can appear under the wrong thread.**

- Rust: `rust-ui/src/terminal.rs:243`, `:278`, `:292`
- Original: `packages/client-runtime/src/state/terminal.ts:250`
- Switch threads while a terminal is opening. Its delayed response creates a subscription for the previous thread. Incoming output is matched using only the terminal ID, which can be `term-1` in both threads. The user could read output from one project while executing commands in another.
- **Confidence:** High.
- **Fix:** Match subscriptions and output against both thread and terminal IDs. Cancel pending attachments when leaving a thread.

**3. High — Pasting files outside the composer can upload them unexpectedly.**

- Rust: `rust-ui/src/attach.rs:145`, `:227`, `:303`
- Original: `apps/web/src/components/chat/composerFocusRedirect.ts:113`, `:147`
- On Windows, the application checks the clipboard whenever V is released shortly after Ctrl. Pasting a file while using the terminal or another input can attach and immediately upload it to the current chat.
- **Confidence:** High.
- **Fix:** Apply the original composer's focus and paste-destination checks before reading or uploading clipboard files.

**4. Medium — Session credentials are stored in plaintext.**

- Rust: `rust-ui/src/stored.rs:12`, `:62`
- Original: `apps/server/src/auth/http.ts:223`
- `window.json` contains reusable session cookies. On Windows, the file inherits directory permissions. Anyone with access to that file can obtain the authenticated session.
- **Confidence:** High. Exposure depends on directory permissions.
- **Fix:** Store session credentials using Windows DPAPI or Credential Manager.

**5. Medium — A Windows junction bypasses the `.t3` state-folder restriction.**

- Rust: `rust-ui/src/main.rs:101`, `rust-ui/src/stored.rs:64`
- Existing server protection: `rust/src/home.rs:46`
- A junction pointing into the normal application's data directory passes the UI's component-name check. The Rust UI can then write its state inside the protected directory.
- **Confidence:** High.
- **Fix:** Reuse the server's canonical-path validation for the window state directory.

## 2. Lost or damaged data

**6. High — Failed messages disappear when a new draft exists.**

- Rust: `rust-ui/src/composer.rs:324`, `:354`, `:418`
- Original: `apps/web/src/components/chat/useComposerSend.ts:1881`
- Send a message, start typing another, then lose the connection before the first message succeeds. `or_insert(text)` discards the failed message because the newer draft already occupies its slot.
- **Confidence:** High.
- **Fix:** Retain failed messages separately with a copy or retry action.

**7. High — Editing a queued message can affect an unrelated conversation.**

- Rust: `rust-ui/src/composer.rs:40`, `:325`, `:909`
- Original: `apps/web/src/components/chat/useQueuedRunEdit.ts:651`, `:670`
- Edit a queued message in thread A, switch to thread B and send a message. The application attempts to edit A's queued run using B's thread ID, having already removed B's draft.
- **Confidence:** High.
- **Fix:** Store editing state per thread and retain the draft until the edit succeeds.

**8. Medium — Answers to agent questions can cross between threads.**

- Rust: `rust-ui/src/composer.rs:32`, `:448`, `:474`
- Original: `apps/web/src/components/chat/usePendingThreadRequests.ts:92`, `:201`
- Answer the first question of a multi-question request, then switch to another thread with pending questions. Both requests share the same selected answers and question position. If their question IDs coincide, an answer can be reused incorrectly.
- **Confidence:** High for shared state. Incorrect submission depends on the question IDs.
- **Fix:** Key answers and question position by thread and request ID.

**9. Medium — Failed state-file writes are treated as successful.**

- Rust: `rust-ui/src/stored.rs:54`
- If writing fails because the disk is full or the file is locked, `self.written` still receives the new contents. Further saves skip the same data, and closing the application can lose the draft.
- **Confidence:** High.
- **Fix:** Update `self.written` only after successful replacement.

**10. Medium — Unsent screenshots disappear after restart.**

- Rust: `rust-ui/src/attach.rs:53`, `rust-ui/src/stored.rs:25`
- Original: `apps/web/src/composerDraftStore.ts:2952`
- Paste a screenshot into a draft and close the application. The text returns on restart, but the screenshot and its attachment state existed only in memory.
- **Confidence:** High.
- **Fix:** Persist draft attachment references and restore them with the draft.

## 3. User-visible behaviour

**11. High — File and diff responses can be applied to another thread.**

- Rust: `rust-ui/src/app.rs:461`, `:555`, `rust-ui/src/viewers.rs:286`, `rust-ui/src/branches.rs:267`
- Original: `apps/web/src/components/files/projectFilesQueryState.ts:79`
- Open `README.md` in project A and switch to project B while the request is running. The response is inserted into the active viewer using only the relative path. Project B can display project A's file. Diff request counters can also coincide between threads.
- **Confidence:** High.
- **Fix:** Associate every viewer request with its originating thread and workspace.

**12. Medium — Full-access threads cannot be changed to Supervised through the composer.**

- Rust: `rust-ui/src/composer.rs:214`, `:663`
- Original: `apps/web/src/components/chat/ComposerControlsBar.tsx:233`
- The Rust composer hides its access selector when the current mode is full access. Its model picker has no replacement permission selector. The original exposes permissions in the model picker.
- **Confidence:** High.
- **Fix:** Include the permission selector in the model picker.

**13. Medium — Large terminal pastes are rejected.**

- Rust: `rust-ui/src/terminal.rs:460`, `:479`
- Original: `apps/web/src/components/terminal/terminalInputWriter.ts:100`
- The client sends the entire paste in one RPC. Pasting more than 65,536 UTF-16 units exceeds the original server's limit in `packages/contracts/src/terminal.ts:288`.
- **Confidence:** High.
- **Fix:** Split and order terminal writes using the existing protocol's paste framing.

**14. Medium — Image and PDF previews retain obsolete file contents.**

- Rust: `rust-ui/src/viewers.rs:205`, `:214`, `:227`, `:244`
- Original: `apps/web/src/components/files/FilePreviewPanel.tsx:368`
- Open a PNG or PDF, then ask an agent to modify it. The refresh code skips images and PDFs that are already cached, leaving the old version displayed.
- **Confidence:** High.
- **Fix:** Invalidate those cached previews when refreshing workspace files.

**15. Medium — Chat file links cannot open their referenced files.**

- Rust: `rust-ui/src/markdown.rs:159`, `:175`
- Original: `apps/web/src/components/ChatMarkdown.tsx:1192`
- Clicking a reply's link to `src/main.rs` does nothing. The original opens the file viewer and can navigate to the referenced line.
- **Confidence:** High.
- **Fix:** Resolve workspace file links and open the internal viewer following an explicit click.

**16. Medium — One failed history request prevents further loading.**

- Rust: `rust-ui/src/timeline.rs:458`, `:465`
- Original: `packages/client-runtime/src/state/environmentThreads.ts:1394`
- A temporary connection failure while scrolling into older messages sets `no_older` permanently for the current conversation. Scrolling again cannot retry.
- **Confidence:** High.
- **Fix:** Allow history requests to retry after reconnecting or following a user action.

## 4. Memory, handles and responsiveness

**17. High — Closed and inactive viewers retain memory and PDF worker threads.**

- Rust: `rust-ui/src/app.rs:560`, `rust-ui/src/viewers.rs:183`, `:384`, `rust-ui/src/pdf.rs:93`
- Close file tabs and their decoded contents remain cached. Switch through threads containing open PDFs and each retained viewer can keep its parsed document, textures and worker thread alive, including after its thread is deleted.
- **Confidence:** High.
- **Fix:** Release closed viewer contents and keep only lightweight tab descriptions for inactive threads.

**18. High — Incoming terminal and conversation data can accumulate without a bound.**

- Rust: `rust-ui/src/client.rs:42`, `:43`, `:203`, `rust-ui/src/app.rs:318`
- A terminal producing continuous output can enqueue data faster than the window processes it. The client acknowledges chunks immediately after putting them into an unbounded channel.
- **Confidence:** High for the unbounded queue. Actual memory growth depends on output rate.
- **Fix:** Bound the event queue and acknowledge output after consumption.

**19. Medium — Long conversations require layout work outside the visible area.**

- Rust: `rust-ui/src/timeline.rs:482`, `:487`, `:549`
- Original: `apps/web/src/components/chat/MessagesTimeline.tsx:1914`
- Every frame reconstructs all history rows and measures their heights. Opening a very long conversation also caches formatted documents for off-screen messages. Resizing the window invalidates their widths and repeats the layout work.
- **Confidence:** High for the implementation. Runtime impact is unmeasured.
- **Fix:** Virtualize measurement and document layout as well as drawing.

**20. Medium — Closing the window can block on an HTTP request.**

- Rust: `rust-ui/src/app.rs:730`, `rust-ui/src/log.rs:164`, `rust-ui/src/client.rs:277`
- Original: `apps/web/src/activity/activityRequest.ts:17`
- If the server becomes unresponsive, closing the application makes a synchronous activity request on the window thread before returning. Server shutdown must wait for that request.
- **Confidence:** High.
- **Fix:** Flush activity asynchronously with a bounded shutdown timeout.

---

No files were changed, no servers were started, and no sign-in or runtime testing was performed. The confidence assessments reflect static source inspection.
