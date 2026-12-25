**All 18 findings are fixed on 25 December 2026.** Each was compared with the source first, and all of them were right.
**State** under each says what came out.

# Rust-only app — third review

Reviewed `9f2f3dca..ceb71f66` on `origin/cloud/rust-full`. The branch advanced during the review, so the findings below refer to the latter commit.

Findings 1, 4, 5, 6 and 9 were compared with the source once more and hold. Check each finding against the source, because it can be wrong or fixed already.

## 1. Security

**1. High — Waiting for an access change can send text the user never submitted.**

- **Rust:** `rust-ui/src/composer.rs:564`, `:1295`
- **Original:** `apps/web/src/components/chat/useComposerSend.ts:1507`, `apps/web/src/components/ChatView.tsx:2504`
- Select Supervised, type a message and press Enter. While the server confirms the change, replace the message with different text. The confirmation automatically sends the replacement text.
- **Confidence:** High.
- **Fix:** Capture the complete message when Enter is pressed and dispatch that snapshot after confirming access.
- **State:** Fixed. The whole message leaves the box with Enter and waits as it was; it goes also when another thread is open by then. The output of a `!` command and `/side` did not wait at all or went with the text on the screen, and wait the same way now. A refused change brings all of it back. Seen in the window with a server that was held still: Supervised, a message, Enter, other words. Only the message arrived, the agent asked first, and the other words stayed in the box.

**2. High — Returning to an unfinished thread can silently reset its access.**

- **Rust:** `rust-ui/src/app.rs:976–983`, `rust-ui/src/composer.rs:76`, `:114`
- Leave a new-thread draft configured for Supervised. Open a thread with a pending question and press Ctrl+N. The draft check still uses the old conversation's question state, incorrectly considers the new draft empty and resets its access to the default.
- **Confidence:** High.
- **Fix:** Clear the previous conversation before checking the new draft's contents.
- **State:** Fixed. The conversation that was open is gone before the draft is looked at.

**3. Medium — The documented measurement configuration exposes the session.**

- **Rust:** `rust-ui/src/status.rs:125–133`, `rust-ui/NOTES.md` under _The status port_.
- The documented setup uses the publicly known key `measure`. Any local process can use that key to retrieve the authenticated session while measurement is enabled.
- **Confidence:** High.
- **Fix:** Generate a random key for every measurement run.
- **State:** Fixed. The program refuses keys of less than 16 letters, so `measure` works no more, and NOTES.md says how a run makes its own. The settings of `measure.mjs` on `cloud/rust-compare` give no key at all, so no run was open.

## 2. Lost or damaged data

**4. High — A crash during sending still loses the complete draft.**

- **Rust:** `rust-ui/src/drafts.rs:210–218`, `:250–266`, `rust-ui/src/composer.rs:586`
- **Original:** `apps/web/src/composerDraftStore.ts:2554–2569`
- Send a message with an attachment. If the periodic state save runs before the server confirms delivery, the saved state excludes both the message and its attachments. Terminating the program at that point loses them if the server never received the message.
- **Confidence:** High.
- **Fix:** Persist pending sends alongside ordinary drafts until delivery is confirmed.
- **State:** Fixed. The file of the window also holds what is on its way: messages, side chats, words that decline a request, a message the thread goes back to, and commands that run. The next start puts it into its box again and says so. If the answer came in the last second before the end, the message can be there twice, but never not at all. Seen in the window, ended by force while the server was held still.

**5. High — Attachment cleanup can delete unrelated files.**

- **Rust:** `rust-ui/src/attach.rs:148–154`, `rust-ui/src/windows.rs:84–88`
- On startup, every unreferenced file older than 24 hours inside `attached` is deleted. If that directory is a Windows junction pointing to another folder, unrelated documents in that folder are deleted too.
- **Confidence:** High.
- **Fix:** Validate the directory's resolved location and delete only files recorded as application-owned attachments.
- **State:** Fixed. Only files with the names this program gives, an id and an ending, are deleted, and nothing at all when the folder is a link or a junction. Tried with a link on Linux; Rust counts a junction of Windows as a link too.

**6. High — A failed recovery write permanently discards file edits.**

- **Rust:** `rust-ui/src/drafts.rs:302–306`, `:323–334`
- Change the same file in two windows. If saving fails and the recovery directory is unwritable, closing one window discards its version. The code explicitly reports that the text is lost.
- **Confidence:** High.
- **Fix:** Retain the second edit in the surviving window until its recovery copy has been successfully written.
- **State:** Fixed. The second text stays in the state of the window, also over a restart, and is tried again each second until its file is written.

**7. High — Closing a window can lose a draft belonging to an open side chat.**

- **Rust:** `rust-ui/src/drafts.rs:250–264`, `:296–319`
- **Original:** `apps/web/src/composerDraftStore.ts:214–228`
- Open the same side-chat thread in two windows and write different drafts. Closing one merges its text into the surviving window's stored state. The next periodic save overwrites that state with the live side-chat composer.
- **Confidence:** High.
- **Fix:** Merge drafts directly into an existing live side-chat state, including attachments.
- **State:** Fixed. What a closing window leaves for a thread that is open as a side chat goes into that side chat, with its files.

**8. High — File edits can be written to another path.**

- **Rust:** `rust-ui/src/edit.rs:50–51`, `:128–139`
- **Original:** `apps/web/src/components/files/fileSaveSessions.ts:208–209`
- On Linux, a project folder containing a newline makes the composite edit key ambiguous. Saving splits that key at the first newline, potentially writing into another folder containing a file with the same initial contents.
- **Confidence:** High.
- **Fix:** Store the workspace and relative path as separate fields.
- **State:** Fixed. A character that no path can have stands between folder and path. Changes that earlier versions wrote down are still found.

**9. High — Saving one idea can erase another idea.**

- **Rust:** `rust-ui/src/palette.rs:351–369`, `rust-ui/src/pages.rs:202–207`
- **Original:** `apps/web/src/components/activity/IdeaBox.tsx:44–56`, `:82`
- Submit an idea from the Ideas page, open Alt+N and type another idea before the response arrives. The first request's successful response clears the second idea because it identifies the destination using the dialog's current visibility.
- **Confidence:** High.
- **Fix:** Associate each save response with its originating field and submitted text.
- **State:** Fixed. An idea on its way knows the field it came from and its words. Only that field is emptied, and only when it still holds the same words.

**10. Medium — Temporarily unavailable state files can be overwritten.**

- **Rust:** `rust-ui/src/stored.rs:189–198`, `:203–215`
- If reading `window.json` and renaming it both fail temporarily, the application starts with empty state. When access returns, the next save can overwrite the original file, including all its drafts.
- **Confidence:** High.
- **Fix:** Require successful recovery of the old file before allowing replacement.
- **State:** Fixed. A file that another program holds is tried for a second. If it can then neither be read nor moved away, nothing is written over it, and each save first tries to move it away.

**11. Medium — A temporary attachment download failure removes the attachment permanently.**

- **Rust:** `rust-ui/src/attach.rs:383–401`, `:453–463`, `:603–616`
- Edit an earlier message containing files while the HTTP connection briefly fails. If the WebSocket remains connected, the download error removes the attachment's restoration record. The message can subsequently be submitted without that file.
- **Confidence:** High.
- **Fix:** Keep failed restoration records and provide retry and removal actions.
- **State:** Fixed. A file that did not come back stays with the draft as a line that says why, with buttons to try again and to remove it, and the message cannot go without it unnoticed. A new connection tries again by itself. Seen in the window.

**12. Medium — Closing a window discards answers selected in another window.**

- **Rust:** `rust-ui/src/drafts.rs:122–124`
- **Original:** `apps/web/src/components/chat/usePendingThreadRequests.ts:201`
- Answer the first question of a multi-question request in one window and progress further in another. Close the second window. `or_insert` retains the first window's answer state and discards the additional selections.
- **Confidence:** High.
- **Fix:** Merge answers by question ID and retain the most recent question position.
- **State:** Fixed. The answers of both windows are put together by question, and the further question counts. Where both answered the same question, the window that stays keeps its answer.

## 3. User-visible behaviour

**13. Medium — Closing an editor can leave its latest changes unwritten.**

- **Rust:** `rust-ui/src/edit.rs:131–133`, `:151–159`, `rust-ui/src/viewers.rs:259`
- **Original:** `apps/web/src/components/files/fileSaveSessions.ts:293–305`
- Save a file, type further changes while that save is pending, then close its tab. The close attempts another save, which returns immediately. When the first save succeeds, the newer changes remain in application state without being written to the file.
- **Confidence:** High.
- **Fix:** Flush the latest contents after the pending save completes when the editor has closed.
- **State:** Fixed. When a save arrives and its editor is closed by then, what was typed meanwhile is saved after it.

**14. Medium — An older image response can replace a newer preview.**

- **Rust:** `rust-ui/src/viewers.rs:293–307`, `:394–402`, `rust-ui/src/pictures.rs:109–119`
- **Original:** `apps/web/src/components/files/FilePreviewPanel.tsx:368`
- Modify an image during successive agent turns. Each refresh starts another download. If the older download finishes last, its texture overwrites the newer image.
- **Confidence:** High.
- **Fix:** Give each image refresh a generation number and discard superseded results.
- **State:** Fixed. Every load of a picture has a number, and only the last one counts. An older question for its address is ended too. PDF files had this already.

**15. Medium — Failed terminal pastes can leave the shell in paste mode.**

- **Rust:** `rust-ui/src/terminal.rs:199–215`, `:451–459`
- **Original:** `apps/web/src/components/terminal/terminalInputWriter.ts:65–82`
- If the final chunk of a long bracketed paste fails while the connection remains available, `Writes::next` has already cleared the record of the open paste. The error handler therefore sends no abort. Subsequent input may be held by the server.
- **Confidence:** High.
- **Fix:** Retain the paste state until the final chunk is acknowledged.
- **State:** Fixed. A paste counts as open until its last piece arrived, so a failure there ends it for the shell too. Ctrl+C during that last piece sends no second end.

## 4. Memory, handles and responsiveness

**16. High — Attachment restoration can start duplicate downloads until resources are exhausted.**

- **Rust:** `rust-ui/src/attach.rs:361–367`, `:394–401`, `rust-ui/src/side.rs:178`
- Close side chats repeatedly while an attachment restoration is pending. Each closure can request the same outstanding attachment again. Every response starts another thread and potentially allocates up to 256 MB. Thread creation can panic when the operating system runs out of resources.
- **Confidence:** High for duplicate downloads and unbounded workers. Program termination depends on resource exhaustion.
- **Fix:** Deduplicate active restorations, bound concurrent downloads and use the configured HTTP timeouts.
- **State:** Fixed. Each file is asked for once at a time. All windows and side chats share one thread that fetches one file after another, with the time limits of the other plain requests and five minutes for the content. Files that a closed side chat waited for are not fetched any more, and one that arrives while its side chat is open goes there.

**17. Medium — Closing the whole viewer panel retains image textures.**

- **Rust:** `rust-ui/src/viewers.rs:253–259`, `:271–275`
- Open several large images and close the panel using Ctrl+Alt+B. Individual tab closure releases image textures, but bulk closure leaves them in `self.pictures`. Repeating this with different images accumulates memory until the thread is changed.
- **Confidence:** High.
- **Fix:** Release the file-picture cache when closing all views.
- **State:** Fixed. All pictures of files go with the views, also when a thread gets another folder. Those of the conversation stay.

**18. Medium — Answer deduplication introduces quadratic work in long conversations.**

- **Rust:** `rust-ui/src/timeline.rs:190–205`
- A conversation containing many asynchronous question answers performs a complete scan of its items for each such answer, every time the timeline is drawn. This can undermine the recent long-thread performance improvements.
- **Confidence:** High for the algorithm. Runtime impact is unmeasured.
- **Fix:** Collect answered request IDs once before constructing the timeline rows.
- **State:** Fixed. The answered questions are collected once. With 4,000 questions and answers the lines took 9 ms instead of 650 ms in the slow debug build.

---

All 18 findings are based on source inspection. I established no additional deterministic text-triggered indexing panic in the reviewed changes beyond the excluded known Markdown crash.

No files were changed, and no servers or subagents were started.

## More of the same kind, found while fixing

- **Going on after a reached limit** did not wait for a change of the access that was on its way. It waits now, as a message does.
- **Words typed while a new thread starts** stayed on the page for new threads when the thread came to the screen. They go along with it, as in the web app.
- **The words of an earlier message that come back** took the keyboard to the message box, also when another thread was on the screen by then. Now only in their own thread.
- **A new project** came to the screen when the server had it, also when the person was somewhere else by then. Now it only gets its tab, as the web app checks it too.
- **Left as it is:** a new thread does not wait for a change of the branch that was asked for just before. The message box of the web app was not seen to wait for it either.
