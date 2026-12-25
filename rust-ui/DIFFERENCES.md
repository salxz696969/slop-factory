# Differences of the Rust only version from today's app

A copy of `trial/DIFFERENCES-rust-only.md` on `cloud/rust-compare`, with a line **State** for what is done here.

**What a person would miss first**

1. **The program ends by itself** as soon as a list entry starts with bold words, `- **Tests:** …`, as agents write in most answers (S0).
2. Files: Ctrl+P and Enter do not open a file, the tree goes away when a file is open, and Ctrl+Alt+B opens nothing and forgets the open tabs.
3. Messages that are not where they belong: one sent during a reply is hidden after it, one typed in the search field of the model picker goes to the agent, and Ctrl+Z brings back words of another thread.
4. After a stop, waiting messages cannot be started with Enter or a button Play, and Escape in the message box ends the typing until the box is clicked again.
5. Find in a long thread counts the match and then shows another place.

Found by doing the same steps in both, side by side, with the same window size (1440 x 900), on two copies of the same made-up data and with the same stand-in agents: today's app with the TypeScript server in a browser, and the Rust window with its server inside. Rust: commit `9f2f3dca` of `cloud/rust-full`, compared on 25 December, on Linux with a virtual screen. S0 to S8 and S10 were tried again with `d18f9ccb`, and all are still there. The line numbers are those of `9f2f3dca`. `trial/compare/rust-window.mjs` keeps both open and runs small scripts in them.

**Serious**: something used every day does not work or does something else than asked. **Medium**: missing or visibly different. **Small**: a word, a place or a color. "Where" is the likely place in `rust-ui/src`, found by reading and not by fixing.

Left out: what `trial/REVIEW-rust-only.md` says, what `rust-ui/NOTES.md` names under "Known differences", and what comes from the Rust server, which is in `trial/DIFFERENCES.md`.

## Serious

### S0. The whole program ends when a list entry starts with bold words

- **Steps:** send `- **bold** and text`, or get such an answer. The stand-in repeats it.
- **Today:** a list with a bold beginning.
- **Rust:** the window closes at once, with the server inside and so with every agent that is working. The same with `1. **bold**`, `- *slanted*` and a link at the beginning. `- one **bold** end` works.
- **Sometimes it does not start any more:** when the thread was already noted as the open one in `window/window.json`, the next start ends at once too, until that file is moved away. Seen once, in `9f2f3dca`. In `d18f9ccb` the program ended 6 of 6 times when the thread was opened, and started again each time. The words that were just sent can be back in the message box then, although they were sent.
- **Where:** `markdown.rs:427`: in a list without empty lines, `Some(Event::Start(_)) => self.flow(…)` also takes the beginning of bold, slanted and linked words, which are no blocks. `words` then gets their end without their beginning, and `looks[looks.len() - 1]` in line 451 fails: "index out of bounds: the len is 0". Besides the repair, no text of an agent should be able to end the program.
- **State:** repaired. Bold, slanted and linked words at the beginning are drawn as such. What fails while a message is laid out or
  drawn is shown as plain text (`safe.rs`), also in a live reply, and a window that cannot be drawn closes its thread and goes
  on with the server and the agents. A thread that ends the program within 2 seconds stays closed at the next start. Tests make up
  3,000 texts and cut an answer off at every place.

### S1. The model picker does not take the keys, and Enter sends them to the agent

- **Steps:** Ctrl+Shift+M, type `luna`, Enter.
- **Today:** the cursor is in "Search models…". The list gets shorter, and Enter takes the model.
- **Rust:** the cursor stays in the message box behind the picker. The word lands there, and Enter sends it as a message.
- **Where:** `composer.rs`, the picker opened by `show_models`: its search field never asks for the focus.
- **State:** repaired, by tests. The search field has the keyboard from the first picture on, Enter takes the marked model and goes on
  with how much it thinks, the arrows move the mark, and Ctrl+Shift+M closes the list too.

### S2. A message sent during a reply is hidden after it, together with the first part of the reply

- **Steps:** send a message with a long answer, type another one while the answer comes, Enter. Wait for the end.
- **Today:** everything stays open: the first answer, then the second message with "Steer" above it, then the answer to it. Before the agent has read it, it says "Steer · waiting to be read".
- **Rust:** only the last answer stays. The message of the person and the whole first answer are behind "Worked for 5s". The same happens to what is typed to decline an approval.
- **Where:** `timeline.rs:211-217`: `stays` lacks the messages of the person, and all text before the last answer counts as work.
- **State:** repaired, by a test and in the window. The message stays, with "Steer" or "Steer · waiting to be read" above it, and so does a real
  answer before it (`folds.rs` has the rules of the web app). Work after it folds below it as "Continued for …".

### S3. Escape in the message box ends the typing

- **Steps:** type something in the message box, Escape, then go on typing or press Backspace.
- **Today:** the cursor stays in the box.
- **Rust:** the box loses the focus. Backspace and arrows do nothing until the box is clicked.
- **Where:** `composer.rs:275`, the text field: egui gives up the focus at Escape, unless the event filter of the field keeps it.
- **State:** repaired, by a test. Escape in the search field of a thread also stopped the reply at once; it only closes the field now.

### S4. Ctrl+Z puts words of another thread into the message box

- **Steps:** type `hello there` in one thread and delete it. Open another thread, move it to the Archive with Ctrl+Shift+S, and press Ctrl+Z as today's app offers.
- **Today:** the thread comes back out of the Archive.
- **Rust:** the thread stays in the Archive, and `hello there` stands in the message box of the thread that is open now, ready to be sent.
- **Where:** `composer.rs:277`: all threads share one text field and so its list of steps to undo. It must be emptied, or have an own id, for each thread. `thread.undo` is missing in `shortcuts.rs`.
- **State:** was repaired by another session: the steps to undo are forgotten with each change of the text from outside, and
  Ctrl+Z brings the thread back. A test keeps both.

### S5. Waiting messages do not go on after a stop

- **Steps:** send a long message, add two with Ctrl+Enter, press Escape to stop, then Enter in the empty box.
- **Today:** the round button becomes Play. Enter or a click goes on with the queue ("Resumed thread"), and both messages are answered.
- **Rust:** the button is a gray arrow, and Enter does nothing. The messages wait until "Send now" is clicked at each one.
- **Where:** `composer.rs`, the round button and Enter with an empty box, when the queue is held.
- **State:** repaired, by a test and in the window. The round button is Play as soon as something can go on: a stopped reply too, also when
  nothing waits, as in today's app. Enter goes on with that reply and then with all that waits.

### S6. Ctrl+P does not open a file

- **Steps:** Ctrl+P, type `cart`, Enter.
- **Today:** a box over the window, like the command palette, with files, the found letters in bold and arrow keys. Enter opens `cart.ts`.
- **Rust:** the panel opens at its tab Files with the word in the search field. Enter and the arrows do nothing, and the file must be clicked. The tab stays afterwards.
- **Where:** `shortcuts.rs:243` (`filePicker.toggle`) and the search field in `viewers.rs`.
- **State:** repaired, by a test and in the window. Ctrl+P opens a box of its own with the files, the found letters in bold, arrows and Enter
  (`file_picker.rs`). Enter before the answer of the server opens the first file as soon as it is there.

### S7. Ctrl+Alt+B opens nothing, and forgets the tabs when it closes

- **Steps:** Ctrl+Alt+B in a thread without a panel. Then open some files, press Ctrl+Alt+B twice.
- **Today:** the first time the panel opens with "Open a surface": Browser, Files, Diff, Pull request, Side chat, each with a letter as its key. Later the panel closes and comes back with all its tabs.
- **Rust:** the first time nothing happens. Later the panel closes, and the second press does not bring it back.
- **Where:** `shortcuts.rs:233`: it empties `viewers.tabs`, and it does nothing when no panel is shown.
- **State:** repaired, by a test and in the window. Closing keeps the tabs (from another session), and without tabs the panel opens with "Open a
  surface": Browser, Files, Diff and Side chat, with letters, arrows and Enter (`launcher.rs`). As in today's app the letters count
  after a click on the panel, and go to the message box before that. "Pull request" is not there, because this version has none.

### S8. Find in a long thread shows the wrong place

- **Steps:** open "A long talk" (45 turns), Ctrl+F, type `Step 9`.
- **Today:** it says 1/1, goes to "Step 9" and marks the words.
- **Rust:** it says 1/1 but stands at the first message, "Step 1". "Step 9" is below the window, and the words are not marked. It is still so after 2.5 seconds; pressing Enter goes there.
- **Where:** `timeline.rs:589`: the scrolling is asked for once, probably while older messages are still being loaded above.
- **State:** repaired, by tests and in the window. After each letter it went on to the next match of the words before that letter. It counts
  each place now and not each message, marks them as today's app does with the one in front brighter, opens folded parts while
  something is looked for, and brings a place far down in a long answer to the middle (`find.rs`).

### S9. The tree goes away when a file is open

- **Steps:** open Files, click `README.md`.
- **Today:** the file is on the left and the tree with its search stays on the right, so that the next file is one click away. Above the file are its path (`demo-shop > README.md`) and buttons to open it in an editor, wrap lines, show it as a page, copy, download, and hide the tree.
- **Rust:** a new tab with the file only. For the next one, go back to the tab Files. There is one button, for text or page.
- **Where:** `viewers.rs`, the view of a file.
- **State:** repaired, by a test and in the window (`file_tree.rs`). The tree with its search stays at the right of the file, can be made wider
  and hidden, and a click there shows the next file in the same tab, unless the file was changed. Above the file are its path and
  buttons to wrap lines, show a page, copy and hide the tree. Not there: opening it in an editor, because the Rust server
  knows no editors, and downloading, because the file is on this computer already. The parts of the path open no menus yet.

### S10. Ctrl+Tab does not go back to the last thread

- **Steps:** open three threads one after another, then hold Ctrl and press Tab.
- **Today:** a list of the threads of the group, the last visited first. Each Tab goes one further, and letting go of Ctrl opens the marked one. So one Ctrl+Tab goes to the thread that was open before.
- **Rust:** it opens the next row below in the list at once, whatever was open before. Each Tab opens another thread, which also counts it as read.
- **Where:** `shortcuts.rs`, `thread.next` and `neighbour`. The original is `components/recentThreads/`.
- **State:** repaired, by tests and in the window. Ctrl+Tab shows the threads of the group, the last visited first, each Tab goes one further
  and letting go of Ctrl opens the marked one (`switcher.rs`). Escape, a click beside it or another window leave all as it was.
- **Since then:** the owner wanted no window for it. The row in the thread list is lit instead: first the thread that was open before,
  then Recently done, Needs my input and Working from the top.

### S11. A click on Archive leaves the open thread

- **Steps:** with a thread open, click "Archive" in the list.
- **Today:** the click opens the group so that one can look into it, and the open thread stays (`Sidebar.tsx`: "Looking in Archive must not leave the open thread").
- **Rust:** its first thread opens instead, and the group stays closed around it. Only the arrow and a double click open the group.
- **Where:** `sidebar.rs`, `group`: the click on the head.
- **State:** repaired, by a test. A click opens and closes Archive and the open thread stays. A click on another closed group opens it too, as in
  today's app.

### S12. Menus do not take the keys, and Enter sends the message behind them

- **Steps:** type something for a new thread, Ctrl+Shift+X, arrow down, Enter.
- **Today:** "New worktree" is chosen.
- **Rust:** the menu does not move, and Enter sends the message, so the thread starts in the wrong folder. With an empty box nothing happens and the menu stays open. The other menus opened by a key look the same in the source.
- **Where:** `composer.rs` (`take_enter` while a menu is open) and the lines of the menus in `branches.rs` and `bar.rs`.
- **State:** repaired, by tests. Whatever lies over the window takes the keyboard from the message box and gives it back at
  the end (`cover_keyboard`). The arrows and Enter work in all menus, and a menu that a key opened begins at the chosen line.
  The same mistake was in the questions: Enter at "Delete this thread?" also sent what stood in the message box. Enter there
  presses Cancel now, as in today's app, and Tab goes to the other button. Escape at an open menu stopped the reply behind it.
  Typing a letter goes to the next line that begins with it.

## Medium

### M1. A clicked answer to a question waits for Submit

- **Steps:** send `ask a question`, click "Blue".
- **Today:** the only question is answered at once.
- **Rust:** "Blue" is chosen, and a click on Submit is needed as well.
- **Where:** `composer.rs`, where `picked` is set.

### M2. The cross of a question gives an error

- **Steps:** click the mark at the top right of the question.
- **Today:** it is an arrow that makes the question one line, "Color · Which color do you want?", so that the text above can be read. Another click opens it.
- **Rust:** it is a cross, and it says "The question was not dismissed. This question needs an answer. Answer it or stop the turn." It cannot be made small.
- **Where:** `composer.rs:611`.

### M3. The answered question is hidden

- **Steps:** open the thread "ask a question".
- **Today:** "Which color do you want? **Blue**" stands above the answer.
- **Rust:** it is behind "Worked for 447ms".
- **Where:** `timeline.rs`, `stays`, as in S2.

### M4. A new thread does not take the model of the open one

- **Steps:** open a thread of Claude, Ctrl+N. Then the same with one of Codex.
- **Today:** the new thread has the model of the thread that was open.
- **Rust:** always the model chosen last on the page for new threads.
- **Where:** `composer.rs:809` and `sidebar.rs:29`.

### M5. A new thread keeps the access of the last new one

- **Steps:** choose Supervised for a new thread, send it, Ctrl+N.
- **Today:** the next one has Full access again, as set.
- **Rust:** Supervised stays for all new threads of the project.
- **Where:** `composer.rs:978`: the choice under `new:<project>` is not taken away after sending.

### M6. A reached limit and a broken agent look like any other error

- **Steps:** send `hit the limit`, then `please die`.
- **Today:** a yellow line "Usage limit reached." and a bar above the message box with "Reset time unavailable; retry manually" and Play. When the agent breaks, a red bar at the top of the thread says so, with a cross.
- **Rust:** both times only a red line "Provider error". No bar and no way to try again.
- **Where:** `timeline.rs:890` and `composer.rs`.

### M7. Moving a thread to the Archive goes to another thread

- **Steps:** Ctrl+Shift+S in an open thread.
- **Today:** the thread stays open. Below the list it says "Done, **Ctrl+Z to undo**".
- **Rust:** the next thread opens and counts as read. Nothing says what happened.
- **Where:** `actions.rs:192` (`settle_open`).

### M8. Renaming breaks the list

- **Steps:** title of a thread, "Rename thread".
- **Rust:** the field shows, but the groups below move up and are drawn over the row, until the field closes.
- **Where:** `actions.rs`, `rename_field`: `ui.put` moves the place for the next group.

### M9. The command palette has less

- **Steps:** Ctrl+Shift+P.
- **Today:** the newest threads are below the actions, with state, project, branch and time. Also: New thread in…, Restart agent session, New thread on main, Mark unread, Copy other, Delete, Go to file, Search project contents, Open usage. Only from the server: Move to project…, New project.
- **Rust:** all of these are missing. It has some that today's app lacks: Copy folder path, Files, Changes, Terminal, Show or hide the thread list.
- **Where:** `palette.rs`, `commands` and `found`.

### M10. The model picker has less

- **Today:** a star for favorites at each model and a list of them, "Ultracode", and "Update Claude Code to v2.1.321 or newer to use Claude Fable 5.2." with "Provider settings".
- **Rust:** none of these.
- **Where:** `composer.rs`, the picker.

### M11. A Markdown file opens as a page

- **Steps:** Files, `README.md`.
- **Today:** the text with line numbers, ready to be changed.
- **Rust:** the finished page. Its picture is only a link "Logo".
- **Where:** `viewers.rs`, `pictures.rs`.

### M12. The map of a long thread knows only what is loaded

- **Steps:** open "A long talk".
- **Today:** the marks at the left edge show all 45 turns at once.
- **Rust:** 10 marks for the newest turns; more come while scrolling up.
- **Where:** `minimap.rs`.

### M13. The thread menus have less

- **Today:** "Copy other" with a list behind it; "New thread on main", which uses the branch of the thread; "Mark unread" also when the thread is unread.
- **Rust:** "Copy thread ID" and more directly in the menu, "New thread" without the branch, and no "Mark unread" at an unread thread.
- **Where:** `actions.rs`, `title_menu.rs`.

### M14. The menu of what to compare has less

- **Steps:** Ctrl+D, "Changes".
- **Today:** also "Latest turn" and "Turn", to see what one answer changed.
- **Rust:** only "Changes", "Uncommitted" and the commits, when there are any.
- **Where:** `branches.rs:232`.

### M15. The message box shows Markdown as typed

- **Steps:** type `# Title`, a list with `**bold**` and `code`, or paste a block of code.
- **Today:** the title is large, the list has dots, bold is bold, and code stands in a dark box with colors.
- **Rust:** the signs and words as they were typed.
- **Where:** `chips.rs`, `lay_out`.

### M16. A command with `!` looks like a message

- **Steps:** send `!echo from-shell; ls`.
- **Today:** a small terminal over the whole width: `$ echo from-shell; ls` with its output.
- **Rust:** a blue message "I ran this command: … It finished. Output:", cut off with "Show full message", so that the output is not seen.
- **Where:** `timeline.rs`, the messages of the person.

### M17. A written web address is no link

- **Steps:** an answer with `https://example.com/a` in its text.
- **Today:** a blue link with a globe.
- **Rust:** plain text. Only `[words](address)` is a link.
- **Where:** `markdown.rs`.

### M18. The list does not show pinned threads and drafts

- **Steps:** Ctrl+Alt+P in a thread. Leave words unsent in another one.
- **Today:** a small pin before the title, and a yellow pencil before the title of the thread with the draft.
- **Rust:** the pinned thread moves up, but neither sign is there.
- **Where:** `sidebar.rs`, `row`.

### M19. The page Activity counts all time as Chat

- **Steps:** Ctrl+J, type for a while in the terminal, or open files and changes with Alt+3 and Alt+4. Then open Activity.
- **Today:** "Panels" has Chat, Terminal, Files and Changes with their times.
- **Rust:** only Chat. The records in `activity/` have no other panel.
- **Where:** `app.rs:1024`: `area` changes only with a click of the mouse, not when a panel is opened or typed in.

### M20. The buttons of a narrow message box lie over each other

- **Steps:** open a thread with Supervised, then Ctrl+D.
- **Today:** all buttons fit. The access goes behind a button "…".
- **Rust:** the circle and "4%" are drawn over the paper clip and partly outside the box.
- **Where:** `composer.rs`, the row of buttons.

### M21. Adding a project only takes a folder

- **Steps:** + beside the tabs, "New project…".
- **Today:** a list: "New project" (from the server), "Local folder", "Git URL, Clone from a remote URL".
- **Rust:** the field for a folder at once. Nothing to clone from an address.
- **Where:** `dialogs.rs`.

### M22. Settings has less

- **Today:** also "Usage access", "Shadow home path" of Codex, a color for an account, and the machine: its version, the devices that are signed in, and "Create link" to connect the phone.
- **Rust:** these are missing, and the page says "More settings are in the web app". The accounts scroll away with the rest, where today only the right side moves. (What `rust-ui/NOTES.md` names is left out here.)
- **Where:** `accounts.rs`.

## Small

1. **What is behind a window** (palette, settings, usage, activity) is blurred in today's app and only darker in Rust.
2. **The palette** keeps its height with few results, and says "14m" instead of "14m ago". "demo-shop" in "New thread in **demo-shop**" is not bold.
3. **The menu for the folder** of a new thread opens above its button instead of below, without the heading "Workspace". The one for the branch says "Search branches" instead of "Search refs…", and a check instead of "current".
4. **Ctrl+Shift+A** opens a list of four access modes at the bottom right. Today's app opens the model picker with four icons beside each other and the words of the chosen one.
5. **Waiting messages** have a solid line around them instead of a dashed one, no "Ctrl ↵" beside the first "Send now", and arrows also at the first one.
6. **Files:** the search field has no focus when the tab opens, and "Expand all folders" is missing. A file replaces the tab Files in today's app.
7. **Changes:** the button for the tree of files is missing at the right end, and so is "Copy path" at each file.
8. **The terminal** has no scroll bar, and folders are lighter blue.
9. **A stopped reply** has a button to fork in Rust, but not in today's app.
10. **The title** of the open thread shows no arrow for its menu when the mouse is over it.
11. **The lists after `@`, `/` and `$`** stand apart from the message box, darker and with higher rows. In today's app they grow out of it. `/clear` is missing.
12. **Blocks of code** have no button to wrap lines, and shell commands none to run them in the terminal.
13. **A long message of the person** is cut at about 230 pixels with "Show full message" also when today's app shows all of it (a quote, code and a small table).
14. **A fork** does not show the thread it came from in its heading (`demo-shop / ask a question / ask a question fork`), and says "Thread forked" instead of "Forked from conversation".
15. **A side chat** is called "Side chat" in its tab and heading. Today it gets a title, and "Context from ask a question fork" stands at its top.
16. **A comment on a changed line** has no button "Quote", and its chip in the message box has no icon.
17. **Ideas:** the oldest is at the top instead of the newest, without lines between them. "Idea saved" has no check and no cross.
18. **A picture that is opened** shows no name and no button to comment on it.
19. **A new window** asks "Which project is this window for?" instead of "Which project is this tab for?", without a tab "New tab".
20. **Activity:** a short entry says "03:20 – 03:20 AM" instead of "03:20 AM".
21. **A folder without Git** still shows "Current checkout" under a new thread, and Alt+4 opens an empty page with changes. Today neither is there.
22. **Opening "Worked for" at the end of a thread** scrolls to the end again, so the clicked line jumps up. Today it stays under the mouse.
23. **The menu of an archived thread:** "Move out of Archive" runs into its keys "Ctrl+Shift+S".
24. **Deleting a thread:** the question is narrower, and its red button says "Delete" instead of "Confirm".

## The same in both

Looked at side by side, with only the differences above: the four groups, their colors, numbers and rows, with a thread open; My laptop; tabs and the color of a project; hiding the list; a live answer and "Worked for" with its steps; approving and its menu; the menu of a project tab and of +; choosing folder and branch; effort; searching in the list and in all messages; "Edit from here" with its question; answering one reply; tables, quotes and colored code; a pasted picture; the terminal with split, stacked and several ones; changes, comments on lines and the full width; the page Ideas and the idea box; a second window; a draft that is still there after starting again.

## Not compared

Choosing a file with the button and dropping one, because the file window needs Windows; the in-app browser; pull requests; voice; costs and tokens, which need the server; the folder of a new worktree and its removal; a connection that breaks, because the server is inside; the own keys of a person; the text size; Khmer and input methods; two screens; Windows itself; the real Claude and Codex.
