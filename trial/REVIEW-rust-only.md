**All 34 findings are fixed or were fixed already on 25 December 2026.** Two sessions did it side by side, on
`cloud/rust-full` and `cloud/rust-full-rest`, and all of it is on `cloud/rust-full`. Every finding was compared with the
source first, and all of them were right. **State** under each says what came out, and what was seen beyond a test.

# Rust-only app review

Reviewed `origin/cloud/rust-full` at `a5cd1254` against `origin/main` at `3d35ecc1`. This is a source-only review. Documented missing features are excluded.

Findings 2, 3, 7, 9 and 16 were compared with the source once more and hold. `trial/REVIEW.md` beside this file is the review of the Rust server. Check each finding against the source, because it can be wrong or fixed already, and write **State** under it with what came out.

## 1. Security

**1. High — Supervised access can appear enabled while full access remains active.**

- Rust: `rust-ui/src/composer.rs:76`, `:339`, `:826`
- Original: `apps/web/src/components/ChatView.tsx:2504`
- Selecting Supervised updates the Rust UI immediately. If the server rejects that change or disconnects, the local selection remains. A subsequent message can run with full access. The original waits for the mode change to succeed before proceeding.
- **Confidence:** High.
- **Fix:** Confirm the selected access mode with the server before dispatching a message.
- **State:** Fixed in `f7a2907f`. A message waits until the server has the other access. If that is refused, the old access is on the screen again and the message stays in the box. Seen in the window: Supervised, then a message at once, and the agent asked.

**2. High — Terminal output can appear under the wrong thread.**

- Rust: `rust-ui/src/terminal.rs:243`, `:278`, `:292`
- Original: `packages/client-runtime/src/state/terminal.ts:250`
- Switch threads while a terminal is opening. Its delayed response creates a subscription for the previous thread. Incoming output is matched using only the terminal ID, which can be `term-1` in both threads. The user could read output from one project while executing commands in another.
- **Confidence:** High.
- **Fix:** Match subscriptions and output against both thread and terminal IDs. Cancel pending attachments when leaving a thread.
- **State:** Fixed in `cb959637`. Terminals know their thread, an answer or output for another one is dropped, and one shell is never followed twice.

**3. High — Pasting files outside the composer can upload them unexpectedly.**

- Rust: `rust-ui/src/attach.rs:145`, `:227`, `:303`
- Original: `apps/web/src/components/chat/composerFocusRedirect.ts:113`, `:147`
- On Windows, the application checks the clipboard whenever V is released shortly after Ctrl. Pasting a file while using the terminal or another input can attach and immediately upload it to the current chat.
- **Confidence:** High.
- **Fix:** Apply the original composer's focus and paste-destination checks before reading or uploading clipboard files.
- **State:** Fixed in `f7a2907f`. Files and pictures are pasted only when the message box has the keyboard, or nothing has it and nothing lies over the box. Files copied in Explorer were not tried on a real Windows.

**4. Medium — Session credentials are stored in plaintext.**

- Rust: `rust-ui/src/stored.rs:12`, `:62`
- Original: `apps/server/src/auth/http.ts:223`
- `window.json` contains reusable session cookies. On Windows, the file inherits directory permissions. Anyone with access to that file can obtain the authenticated session.
- **Confidence:** High. Exposure depends on directory permissions.
- **Fix:** Store session credentials using Windows DPAPI or Credential Manager.
- **State:** Fixed in `cb959637` with DPAPI, for the user of the computer. A file from before is sealed when it is written the next time. Tried in Wine, not on a real Windows. On Linux the file is only readable for its user, as before.

**5. Medium — A Windows junction bypasses the `.t3` state-folder restriction.**

- Rust: `rust-ui/src/main.rs:101`, `rust-ui/src/stored.rs:64`
- Existing server protection: `rust/src/home.rs:46`
- A junction pointing into the normal application's data directory passes the UI's component-name check. The Rust UI can then write its state inside the protected directory.
- **Confidence:** High.
- **Fix:** Reuse the server's canonical-path validation for the window state directory.
- **State:** Fixed in `cb959637`: the window asks the server's own check, which knows the real folder behind a link.

## 2. Lost or damaged data

**6. High — Failed messages disappear when a new draft exists.**

- Rust: `rust-ui/src/composer.rs:324`, `:354`, `:418`
- Original: `apps/web/src/components/chat/useComposerSend.ts:1881`
- Send a message, start typing another, then lose the connection before the first message succeeds. `or_insert(text)` discards the failed message because the newer draft already occupies its slot.
- **Confidence:** High.
- **Fix:** Retain failed messages separately with a copy or retry action.
- **State:** Fixed in `f7a2907f`. The web app keeps the failed message in a notice with a button to copy it; here it comes back into the box, below the newer words, which is what the web app does for side chats.

**7. High — Editing a queued message can affect an unrelated conversation.**

- Rust: `rust-ui/src/composer.rs:40`, `:325`, `:909`
- Original: `apps/web/src/components/chat/useQueuedRunEdit.ts:651`, `:670`
- Edit a queued message in thread A, switch to thread B and send a message. The application attempts to edit A's queued run using B's thread ID, having already removed B's draft.
- **Confidence:** High.
- **Fix:** Store editing state per thread and retain the draft until the edit succeeds.
- **State:** Fixed in `f7a2907f`. Each thread has its own change of a waiting message, with a strip that says so and a cross to leave it. What was in the box before was lost too, and comes back now.

**8. Medium — Answers to agent questions can cross between threads.**

- Rust: `rust-ui/src/composer.rs:32`, `:448`, `:474`
- Original: `apps/web/src/components/chat/usePendingThreadRequests.ts:92`, `:201`
- Answer the first question of a multi-question request, then switch to another thread with pending questions. Both requests share the same selected answers and question position. If their question IDs coincide, an answer can be reused incorrectly.
- **Confidence:** High for shared state. Incorrect submission depends on the question IDs.
- **Fix:** Key answers and question position by thread and request ID.
- **State:** Fixed in `f7a2907f`. What was picked belongs to a thread and a request, and stays until the agent has it.

**9. Medium — Failed state-file writes are treated as successful.**

- Rust: `rust-ui/src/stored.rs:54`
- If writing fails because the disk is full or the file is locked, `self.written` still receives the new contents. Further saves skip the same data, and closing the application can lose the draft.
- **Confidence:** High.
- **Fix:** Update `self.written` only after successful replacement.
- **State:** Fixed in `f7a2907f`. It is tried again each second and the person is told once. A file that cannot be read is put aside instead of written over.

**10. Medium — Unsent screenshots disappear after restart.**

- Rust: `rust-ui/src/attach.rs:53`, `rust-ui/src/stored.rs:25`
- Original: `apps/web/src/composerDraftStore.ts:2952`
- Paste a screenshot into a draft and close the application. The text returns on restart, but the screenshot and its attachment state existed only in memory.
- **Confidence:** High.
- **Fix:** Persist draft attachment references and restore them with the draft.
- **State:** Fixed in `f7a2907f`. Pasted pictures lie in the folder `attached` beside the state of the window until their message is sent, other files are remembered by their path. Seen after the program was ended by force.

## 3. User-visible behaviour

**11. High — File and diff responses can be applied to another thread.**

- Rust: `rust-ui/src/app.rs:461`, `:555`, `rust-ui/src/viewers.rs:286`, `rust-ui/src/branches.rs:267`
- Original: `apps/web/src/components/files/projectFilesQueryState.ts:79`
- Open `README.md` in project A and switch to project B while the request is running. The response is inserted into the active viewer using only the relative path. Project B can display project A's file. Diff request counters can also coincide between threads.
- **Confidence:** High.
- **Fix:** Associate every viewer request with its originating thread and workspace.
- **State:** Fixed in `f7a2907f`. Every request knows the thread, project and folder it was asked in, and an answer about files or changes counts only while that place is on the screen.

**12. Medium — Full-access threads cannot be changed to Supervised through the composer.**

- Rust: `rust-ui/src/composer.rs:214`, `:663`
- Original: `apps/web/src/components/chat/ComposerControlsBar.tsx:233`
- The Rust composer hides its access selector when the current mode is full access. Its model picker has no replacement permission selector. The original exposes permissions in the model picker.
- **Confidence:** High.
- **Fix:** Include the permission selector in the model picker.
- **State:** The review calls it addressed, but it did not work: a click on the access closed the list of models, because only one popup can be open. Fixed in `cb959637`: the choice is a part of that list now, and Ctrl+Shift+A opens it.

**13. Medium — Large terminal pastes are rejected.**

- Rust: `rust-ui/src/terminal.rs:460`, `:479`
- Original: `apps/web/src/components/terminal/terminalInputWriter.ts:100`
- The client sends the entire paste in one RPC. Pasting more than 65,536 UTF-16 units exceeds the original server's limit in `packages/contracts/src/terminal.ts:288`.
- **Confidence:** High.
- **Fix:** Split and order terminal writes using the existing protocol's paste framing.
- **State:** Fixed as the web app does it: parts of 65,536 units with the marks of the protocol, one after another, later typing behind them, and Ctrl+C or Ctrl+D ends the paste.

**14. Medium — Image and PDF previews retain obsolete file contents.**

- Rust: `rust-ui/src/viewers.rs:205`, `:214`, `:227`, `:244`
- Original: `apps/web/src/components/files/FilePreviewPanel.tsx:368`
- Open a PNG or PDF, then ask an agent to modify it. The refresh code skips images and PDFs that are already cached, leaving the old version displayed.
- **Confidence:** High.
- **Fix:** Invalidate those cached previews when refreshing workspace files.
- **State:** Fixed since `f7a2907f`: pictures and PDF files are read again after each turn, and the old one stays until the new one is there.

**15. Medium — Chat file links cannot open their referenced files.**

- Rust: `rust-ui/src/markdown.rs:159`, `:175`
- Original: `apps/web/src/components/ChatMarkdown.tsx:1192`
- Clicking a reply's link to `src/main.rs` does nothing. The original opens the file viewer and can navigate to the referenced line.
- **Confidence:** High.
- **Fix:** Resolve workspace file links and open the internal viewer following an explicit click.
- **State:** Fixed in `rust-ui/src/links.rs`: links to files and clear paths in code, such as `src/main.rs:12`, open beside the chat at their line after a click. A path without its first folders is looked for in the project. Still different: the web app shows them as chips with an icon, and looks in other projects too.

**16. Medium — One failed history request prevents further loading.**

- Rust: `rust-ui/src/timeline.rs:458`, `:465`
- Original: `packages/client-runtime/src/state/environmentThreads.ts:1394`
- A temporary connection failure while scrolling into older messages sets `no_older` permanently for the current conversation. Scrolling again cannot retry.
- **Confidence:** High.
- **Fix:** Allow history requests to retry after reconnecting or following a user action.
- **State:** Fixed. Scrolling up again, going to a message or a new connection asks for the older messages again. It does not repeat by itself.

## 4. Memory, handles and responsiveness

**17. High — Closed and inactive viewers retain memory and PDF worker threads.**

- Rust: `rust-ui/src/app.rs:560`, `rust-ui/src/viewers.rs:183`, `:384`, `rust-ui/src/pdf.rs:93`
- Close file tabs and their decoded contents remain cached. Switch through threads containing open PDFs and each retained viewer can keep its parsed document, textures and worker thread alive, including after its thread is deleted.
- **Confidence:** High.
- **Fix:** Release closed viewer contents and keep only lightweight tab descriptions for inactive threads.
- **State:** Fixed. Threads that are not on the screen keep only their tabs since `f7a2907f`, and a file whose tab was closed while it loaded is not kept any more.

**18. High — Incoming terminal and conversation data can accumulate without a bound.**

- Rust: `rust-ui/src/client.rs:42`, `:43`, `:203`, `rust-ui/src/app.rs:318`
- A terminal producing continuous output can enqueue data faster than the window processes it. The client acknowledges chunks immediately after putting them into an unbounded channel.
- **Confidence:** High for the unbounded queue. Actual memory growth depends on output rate.
- **Fix:** Bound the event queue and acknowledge output after consumption.
- **State:** Fixed, and worse than written: a minimized window is not drawn, so nothing at all was taken from the queue until it came back. Hidden windows listen now, a chunk is confirmed after it was used, and a flood of output is taken in parts of 12 ms so that the window still draws.

**19. Medium — Long conversations require layout work outside the visible area.**

- Rust: `rust-ui/src/timeline.rs:482`, `:487`, `:549`
- Original: `apps/web/src/components/chat/MessagesTimeline.tsx:1914`
- Every frame reconstructs all history rows and measures their heights. Opening a very long conversation also caches formatted documents for off-screen messages. Resizing the window invalidates their widths and repeats the layout work.
- **Confidence:** High for the implementation. Runtime impact is unmeasured.
- **Fix:** Virtualize measurement and document layout as well as drawing.
- **State:** Fixed. Only rows within one screen of the visible part are laid out, the others have the height they had or a guess, and what the person reads stays in its place when a guess was wrong. Numbers are in `rust-ui/NOTES.md`.

**20. Medium — Closing the window can block on an HTTP request.**

- Rust: `rust-ui/src/app.rs:730`, `rust-ui/src/log.rs:164`, `rust-ui/src/client.rs:277`
- Original: `apps/web/src/activity/activityRequest.ts:17`
- If the server becomes unresponsive, closing the application makes a synchronous activity request on the window thread before returning. Server shutdown must wait for that request.
- **Confidence:** High.
- **Fix:** Flush activity asynchronously with a bounded shutdown timeout.
- **State:** Fixed. The last events go out on the thread of the log; closing one of several windows does not wait at all, and the end of the program waits at most one second. Plain requests give up after a minute without an answer, so no thread hangs for ever.

---

No files were changed, no servers were started, and no sign-in or runtime testing was performed. The confidence assessments reflect static source inspection.

## Second review, of the changes from a5cd1254 to f4ecf09e

Findings 21, 23, 24, 26, 27 and 29 were compared with the source once more and hold. What loses typed text or edits comes first: 23 to 28, and 6, 7, 9 and 10 above. Check each finding against the source, because it can be wrong or fixed already, and write **State** under it with what came out.

Reviewed `origin/cloud/rust-full` at `f4ecf09e`, covering changes since `a5cd1254`. Findings are based on source inspection. The TypeScript comparison is at `3d35ecc1`.

### Security

### 21. High — The measurement port exposes authenticated sessions

- **Rust** — `rust-ui/src/status.rs:97`, `:121`, `rust-ui/src/app.rs:824`
- **Original** — `apps/server/src/auth/http.ts:222`
- With `--status-port` enabled, any local process can request `/session` and receive the reusable session cookie. Checking the HTTP Host header provides no authentication.
- **Confidence:** High.
- **Fix:** Authenticate the measurement client with a private per-run credential.
- **State:** Fixed in `cb959637`. The port gives the session only when `--status-key <text>` was given and the question ends in `?key=<text>`. Without a key it answers `null`, so `trial/measure.mjs` goes on without a session. NOTES.md says what to change in its settings.

### 22. Medium — Provider secrets are visible while being entered

- **Rust** — `rust-ui/src/accounts.rs:243`, `:280`, `:299`
- **Original** — `apps/web/src/components/settings/SecretInput.tsx:22`
- Entering or replacing an API key displays its characters openly, including during screen sharing.
- **Confidence:** High.
- **Fix:** Mask sensitive environment-variable inputs.
- **State:** Fixed in `cb959637`: dots, for new variables and for those that were kept secret.

### Lost or damaged data

### 23. High — Saving a file can falsely confirm another project's edits

- **Rust** — `rust-ui/src/edit.rs:105–114`, `rust-ui/src/app.rs:625`
- **Original** — `apps/web/src/components/files/fileSaveSessions.ts:208`
- Save `README.md` in project A, switch to project B and save its `README.md`. A's delayed confirmation can mark B's pending edit as saved, even if B's write subsequently fails.
- **Confidence:** High.
- **Fix:** Associate save responses with the originating workspace, file and save operation.
- **State:** Fixed in `f7a2907f`. Changed files are known by their folder and path, and an answer names both.

### 24. High — Closing an edited file can silently discard its changes

- **Rust** — `rust-ui/src/edit.rs:176–179`, `rust-ui/src/viewers.rs:200–220`, `rust-ui/src/app.rs:731`
- **Original** — `apps/web/src/components/files/fileSaveSessions.ts:293–305`
- Edit a file, close its last viewer tab and switch threads. The unsaved editor state is discarded. The original flushes pending changes when its editor closes.
- **Confidence:** High.
- **Fix:** Save pending edits on close or retain them until successfully written.
- **State:** Fixed in `f7a2907f`. A changed file is saved when its tab closes, another thread comes or the program ends, as in the web app. If that fails the text is kept, also over a restart, and it never replaces what another program wrote without a question.

### 25. High — Failed sends lose review comments and thread references

- **Rust** — `rust-ui/src/stored.rs:109–110`, `rust-ui/src/composer.rs:450–458`, `:526`
- **Original** — `apps/web/src/components/chat/chatViewSend.ts:419–425`
- Send a message containing a review comment. If saving window state occurs before a delayed send failure, the comment record is removed. Retrying restores the text but loses the comment's actual content.
- **Confidence:** High.
- **Fix:** Retain context records with the pending send and restore them on failure.
- **State:** Fixed in `f7a2907f`. Text, files, comments, the answered reply and the choices for a new thread travel as one piece and come back as one.

### 26. High — Closing secondary windows loses drafts and their context

- **Rust** — `rust-ui/src/windows.rs:97`, `:143–147`, `rust-ui/src/stored.rs:88–92`
- **Original** — `apps/web/src/composerDraftStore.ts:3548`
- Write different drafts for the same thread in two windows. Closing one silently discards its text when the surviving window already has a draft. Review-comment records and reply references are also excluded from the merge.
- **Confidence:** High.
- **Fix:** Share draft state across windows or merge complete drafts without overwriting either version.
- **State:** Fixed in `f7a2907f`. The window that stays takes over all that was not sent, saved or uploaded, and two texts for the same box stand below each other. Seen with two windows.

### 27. High — Side-chat drafts disappear when their pane closes

- **Rust** — `rust-ui/src/side.rs:80–85`, `:127–131`, `rust-ui/src/stored.rs:106`
- **Original** — `apps/web/src/composerDraftStore.ts:3548`
- Write an unsent follow-up in an existing side chat and close its pane. Its independent `App` is dropped together with the draft.
- **Confidence:** High.
- **Fix:** Store side-chat drafts in the parent application's persistent draft store.
- **State:** Fixed in `f7a2907f`. What is not sent in a side chat is kept in its window and in the file.

### 28. High — Starting a side chat can discard newer input

- **Rust** — `rust-ui/src/side.rs:54–71`, `rust-ui/src/composer.rs:400–403`
- **Original** — `apps/web/src/components/chat/useComposerSend.ts:721–787`
- Send `/side explain this`, then continue typing before the fork completes. The delayed response removes the newer draft. Attachments are omitted, and the model is selected again from whichever thread is currently open.
- **Confidence:** High.
- **Fix:** Capture the text, model, attachments and context together when starting the side chat.
- **State:** Fixed in `f7a2907f`. Text, files and model go along at once and the box is free for the next message. In a side chat or before the first message `/side` also threw its words away; they stay now.

### 29. Medium — Side-chat deletion bypasses confirmation

- **Rust** — `rust-ui/src/side.rs:95–96`, `:123–125`
- **Original** — `apps/web/src/components/chat/SideThreadPane.tsx:224`
- An accidental click on the side-chat trash icon immediately requests permanent deletion, even when the confirmation setting is enabled.
- **Confidence:** High.
- **Fix:** Respect `confirmThreadDelete` before dispatching the deletion.
- **State:** Fixed since `f7a2907f`: the bin asks as everywhere else. This version has no switch for that question, so it always asks.

### User-visible behaviour

### 30. Medium — Project search can show another project's results

- **Rust** — `rust-ui/src/search.rs:114–138`, `:141–149`, `:237–241`
- **Original** — `packages/client-runtime/src/state/threadSearch.ts:298–315`
- Search for the same word in projects A and B. A delayed response from A can populate B's search results because responses are matched only by query text.
- **Confidence:** High.
- **Fix:** Match search responses against both the query and project ID.
- **State:** Fixed in `f7a2907f`: an answer counts only for the same words in the same project.

### 31. Medium — Thread links can open a conversation on the wrong environment

- **Rust** — `rust-ui/src/shortcuts.rs:325`, `:362–366`
- **Original** — `packages/shared/src/threadLinks.ts:283`
- When two environments contain copies of the same thread ID, a link targeting the other environment opens the local conversation. The environment ID is discarded during parsing.
- **Confidence:** High.
- **Fix:** Preserve and validate the environment ID before opening the thread.
- **State:** Fixed in `cb959637`. A link to a thread of another computer says so instead of opening a copy.

### 32. Medium — Reply references can navigate to the wrong message

- **Rust** — `rust-ui/src/replies.rs:280–288`
- **Original** — `apps/web/src/components/chat/MessagesTimeline.tsx:699–701`
- If several replies begin with the same words, clicking a quotation opens the nearest matching reply, even when the quotation referred to an earlier one.
- **Confidence:** High.
- **Fix:** Navigate using the message ID already stored in the reply's citation.
- **State:** Fixed. The id in the message decides, not the first words, and pages further up are loaded until the reply is there.

### Memory, handles and responsiveness

### 33. High — Hidden side chats retain connections and accumulate events

- **Rust** — `rust-ui/src/side.rs:80–85`, `:128`, `:135–136`, `rust-ui/src/viewers.rs:430`
- **Original** — `apps/web/src/components/chat/SideThreadPane.tsx:149–162`
- Open a streaming side chat, then switch to another thread or close the entire panel. Its independent connection stays alive, while incoming events accumulate because its drawing function no longer drains them.
- **Confidence:** High. The amount of growth depends on incoming traffic.
- **Fix:** Disconnect hidden side-chat clients or share the parent's connection and release inactive subscriptions.
- **State:** Fixed since `f7a2907f`: a side chat that is not on the screen has no window state and no connection. Checked in the source, and its events are taken in a minimized window too.

### 34. Medium — Project icons accumulate in memory

- **Rust** — `rust-ui/src/project_icons.rs:128–129`, `:166–192`, `rust-ui/src/pictures.rs:96–108`
- **Original** — `apps/web/src/components/ProjectFavicon.tsx:120–163`
- Icons are requested for every eligible project. Removing projects or changing their favicon paths leaves old textures cached until reconnection. Initial loading also starts a worker thread per icon.
- **Confidence:** High for retention. Peak memory usage is unmeasured.
- **Fix:** Evict unused icon textures and limit concurrent decoding to visible projects.
- **State:** Fixed. The icon of a project that is gone, or that has another one now, is not kept; at most four are read at the same time, those with a tab first.

### Previous review status

Numbers 1 to 20 are the findings above.

| Finding                                      | Current state                                                                               |
| -------------------------------------------- | ------------------------------------------------------------------------------------------- |
| 1. Access-mode confirmation                  | Open — `composer.rs:978`                                                                    |
| 2. Cross-thread terminal output              | Open — `terminal.rs:328`                                                                    |
| 3. Unintended clipboard uploads              | Open — `attach.rs:327–350`                                                                  |
| 4. Plaintext session credentials             | Open — `stored.rs:12–13`                                                                    |
| 5. Junction bypass of `.t3` protection       | Open — `main.rs:131`                                                                        |
| 6. Failed message overwritten by newer draft | Open — `composer.rs:526`                                                                    |
| 7. Cross-thread queued-message editing       | Open — `composer.rs:419–421`                                                                |
| 8. Shared question answers                   | Open — `composer.rs:31–33`, `:557–583`                                                      |
| 9. Failed state writes treated as successful | Open — `stored.rs:115–119`                                                                  |
| 10. Screenshots lost on restart              | Open — attachment state remains in memory only.                                             |
| 11. Cross-thread viewer responses            | Open — `app.rs:596–602`                                                                     |
| 12. Missing full-access mode selector        | Addressed — `composer.rs:945` adds it to the model picker.                                  |
| 13. Oversized terminal pastes                | Open — `terminal.rs:545–546`                                                                |
| 14. Stale image and PDF previews             | Open — `viewers.rs:232–257`                                                                 |
| 15. File links in chat                       | Open — `markdown.rs:169`                                                                    |
| 16. History loading cannot retry             | Open — `timeline.rs:510`                                                                    |
| 17. Retained viewers and PDF workers         | Partly fixed — individual PDF tabs release their documents. Inactive viewers remain cached. |
| 18. Unbounded incoming event queue           | Open — `client.rs:42–43`, `:203–209`                                                        |
| 19. Off-screen conversation layout           | Open — `timeline.rs:535–543`                                                                |
| 20. Blocking shutdown request                | Open — `log.rs:171`                                                                         |

Source-only review completed. No files were changed, servers started, accounts accessed or runtime tests performed.

## Third look, on 25 December, at the fixes themselves

A reader who had not written them went through the fixes for lost text. All eight findings were right and are fixed in the
commit that adds this section; some are older than the review.

- **35.** Ctrl+Z could bring the text of a file into the file of the same name in another project, where it was saved, and
  the draft of one thread into the box of another. What can be undone belongs to one file and one draft now.
- **36.** A draft in the box became the answer when an agent asked a question. The answer has a box of its own now, and
  the draft comes back after it. With the strip of a waiting message on the box, Enter saves that one and declines nothing.
- **37.** Answers that were typed before the last question, and running `!` commands, were lost with a side chat or window.
- **38.** Of two ideas or two versions of a file in two windows one was lost. The second version of a file is written into
  the folder `unsaved` beside the state of the window, and the window says where.
- **39.** A comment being written was lost by a click on another line, and moved to a wrong line when the changes were read
  again. It follows its line now, and if that is gone its words go to the message box.
- **40.** A comment added to a waiting message did not reach the agent, and the pencil of another waiting message threw
  the change away.
- **41.** The files of a message that was gone back to were lost when the connection ended before they were fetched.
- **42.** A hidden terminal showed old output after a new connection, while keys still went to its shell.
