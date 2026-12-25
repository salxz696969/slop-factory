# What was done about the medium and small differences

The list is `trial/DIFFERENCES-rust-only.md` on `cloud/rust-compare`, with the steps for each point. Every point here was
seen in both apps side by side before and after, unless it says something else.

## Medium

- **M1. A clicked answer to a question waits for Submit. State:** done. One click or Alt with its number answers; a
  question with several answers still has Submit.
- **M2. The cross of a question gives an error. State:** done. An arrow makes the question one line and opens it again.
  The cross is only there when the agent can go on without an answer, as in today's app.
- **M3. The answered question is hidden. State:** done. The same answer also comes as a message, which is not shown twice.
- **M4. A new thread does not take the model of the open one. State:** done, unless the settings name a model for new
  threads or something is typed on the page for the new thread.
- **M5. A new thread keeps the access of the last new one. State:** done, by a test. The folder starts over too.
- **M6. A reached limit and a broken agent look like any other error. State:** done: the bar with Play or Enter to go on,
  "Resume at reset" when the time is known (that part only by a test and by reading, because the stand-in gives no time),
  and the red bar with a cross. The Rust server writes "Continue where you left off." as a message, where the TypeScript
  server notes "Resumed thread".
- **M7. Moving a thread to the Archive goes to another thread. State:** done, with "Done, Ctrl+Z to undo" for five seconds.
  Another key ends the claim on Ctrl+Z, which then undoes typing again.
- **M8. Renaming breaks the list. State:** done.
- **M9. The command palette has less. State:** done: the same actions as in today's app, the lists behind "New thread in..."
  and "Copy other", the threads used last, and Ctrl+Shift+F to search in the files. What only this window had is gone.
  "Move to project…" is missing, because the Rust server cannot do it. "Go to file" does what Ctrl+P does.
- **M10. The model picker has less. State:** done: favorites, Ultracode, which models need a newer agent, and "Default"
  beside the usual effort. The + to add an account is not there; the settings have it. The Rust server does
  not say which models of Codex are old, so "GPT-6 Sol" stands in the first list.
- **M11. A Markdown file opens as a page. State:** done: it opens as text to change, and the eye shows the page, which stays
  chosen for all of them. Pictures of the project that stand in a line of their own are shown, and a click makes one large.
  Beside words, and from the web, they stay links.
- **M12. The map of a long thread knows only what is loaded. State:** not a difference here. In "A long talk", opened for
  the first time, today's app also shows 10 marks for the newest turns, and more after scrolling up.
- **M13. The thread menus have less. State:** done, in the list and behind the title. "New thread on main" starts in the
  folder of that thread, also when it is a worktree. "Move to project…" is missing, because the Rust server cannot do it.
- **M14. The menu of what to compare has less. State:** done: "Latest turn" and "Turn", with the commits behind "Commits", also when there are none.
- **M15. The message box shows Markdown as typed. State:** done: titles, lists, tasks, quotes, bold, slanted and struck words,
  and code in its colors. The signs around words show while the cursor is there. Shift+Enter goes on with a list, and Enter
  makes a new line in code. What is sent is the text as typed. Missing: the list to choose the language of code (its name
  can be typed), a click on the box of a task, and the small gaps between lists and words.
- **M16. A command with `!` looks like a message. State:** done: a small terminal with the output, "Exit 3" or "Timed out".
- **M17. A written web address is no link. State:** done, also `www.` and mail addresses, which are blue but open nothing.
- **M18. The list does not show pinned threads and drafts. State:** done. A click on the pin takes it away, and a thread
  with a draft has a cross that throws the draft away, with Ctrl+Z to undo.
- **M19. The page Activity counts all time as Chat. State:** done, by a test and in the window: a panel counts once a key
  opens it, and the chat again once something is typed there.
- **M20. The buttons of a narrow message box lie over each other. State:** done. The access becomes its icon first, then
  the name of the model gets short, as in today's app, and at the end the circle goes.
- **M21. Adding a project only takes a folder. State:** done: "New project" from a name, "Local folder" and "Git URL" with
  the folder to clone into. The Rust server clones and makes new projects now, too. How far a clone is stands on a card at
  the upper right, with Cancel, Retry, Remove project and Open project. A repository on GitHub was not tried, because the
  cloud has no network for it. Missing: the choice to publish a new project, and trying SSH when HTTPS is refused.
- **M22. Settings has less. State:** done: "Usage access", a color for an account, which stands at its icon everywhere, the
  machine with its version, the clients that are signed in, "Revoke" and "Create link". Only the right side moves. The
  Rust server knows the "Shadow home path" now, too. Missing: the QR code, which
  today's app shows only when other machines can connect, and "Open source licenses".

Also seen in the list on the left, and done:

- "Settle" and "Unsettle" at the right of a row under the mouse are gone, because today's app has them no longer.
- After half a second the card beside a row shows its project, computer, branch and model.

## Small

- **1. What is behind a window. State:** stays darker without a blur, which would cost speed and memory.
- **2. The palette. State:** done: it is as high as its results, says "14m ago", and the project is bold.
- **3. The menus for folder and branch. State:** done: below its button with "Workspace", "Search refs..." and "current".
- **4. Ctrl+Shift+A. State:** done: four icons in the model picker, with the words of the one under the mouse.
- **5. Waiting messages. State:** done: a dashed line, "Ctrl ↵" at the first one, and arrows only under the mouse with two or more.
- **6. Files. State:** done: the search field has the keyboard, and "Expand all folders" opens all but those that Git leaves out.
- **7. Changes. State:** "Copy path" is there under the mouse. The tree of the changed files is missing.
- **8. The terminal. State:** done: a scroll bar that can be dragged, and the sixteen colors of today's app.
- **9. A stopped reply. State:** done: no button to fork.
- **10. The title. State:** done: an arrow under the mouse.
- **11. The lists after `@`, `/` and `$`. State:** they grow out of the box, with the same rows. **`/clear` is missing**, because
  the Rust server cannot start a fresh session in a thread yet: it ignores `freshContext`. It needs a new conversation
  with the agent, and that handoffs, going back and forks stop at it (`contextBoundary.ts` in today's server).
- **12. Blocks of code. State:** one-line shell commands of a finished reply run in the terminal. The button to wrap lines is
  missing: long lines always wrap.
- **13. A long message of the person. State:** done: it folds from 352 pixels on.
- **14. A fork. State:** done: the heading names the thread it came from, and a click goes there.
- **15. A side chat. State:** done: it gets a title with its first message, and "Context from ..." stands at its top.
- **16. A comment on a changed line. State:** done: "Quote", and an icon in the chip, as for files and threads.
- **17. Ideas. State:** done: the newest first, with lines between them, and a check and a cross at "Idea saved".
- **18. A picture that is opened. State:** its name is there. The button to draw on it is missing.
- **19. A new tab. State:** done.
- **20. Activity. State:** done: one time for a short entry.
- **21. A folder without Git. State:** done: no "Current checkout", and nothing opens changes.
- **22. "Worked for" at the end. State:** done: the clicked line stays under the mouse.
- **23. The menu of an archived thread. State:** done: it is as wide as its words need.
- **24. Deleting a thread. State:** done: 512 pixels wide with "Confirm".
- **Tables. State:** done: a column is at least as wide as its longest word, as long as there is room.
