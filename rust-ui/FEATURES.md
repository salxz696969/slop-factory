# Features after the visual overhaul

What `trial/FEATURES-JOB.md` on `cloud/rust-features-job` asks for, and how far it is. Five groups built parts of it on branches of their
own (`cloud/rust-feat-*`); all of them are merged here, and their notes stand below.

| Point | What                                         | State                                           |
| ----- | -------------------------------------------- | ----------------------------------------------- |
| 14    | Heads of the thread groups                   | Done                                            |
| 2     | One button for usage in the bottom bar       | Done                                            |
| 3     | The bottom bar follows the chosen model      | Done                                            |
| 10    | A gray for side chats                        | Replaced in version 3, see below                |
| 7     | Project tabs, "Home"                         | Done                                            |
| 8     | The + button                                 | Done                                            |
| 1, 16 | Saved resets, accounts dragged into order    | Done, merged (group Accounts)                   |
| 11, 6 | Alt+C to the message box, the floating chat  | Done, merged (group Chats)                      |
| 4, 12 | Size of the context window, tips             | Done, merged (group Context)                    |
| 17,18 | Replies written out, nothing in a chat snaps | Done, merged (group Motion)                     |
| 13    | T3 Code updates                              | Done, merged (group Updates)                    |
| 21    | Quieter grays                                | Done; popups changed in version 3               |
| 19    | Zoom like a website                          | Done                                            |
| 20    | Copying by selecting, a card for links       | Done                                            |
| 9     | Small windows                                | Done                                            |
| 5, 15 | The browser in two places                    | Postponed by the owner. Nothing of it was built |

## The window as an inbox

- The strip at the left edge has "All" and a button for each open project, with the number of agents that wait for an answer. Below stand the limits, the activity and the settings.
- The list beside it has all agents like mails: the title, when, the project and what it does now. A request can be answered there with "Allow" or "No".
- "Studio" under Look, Layout is the other way to stand: the projects as tabs at the top, short rows in groups, and the limits below them. "Messages" is the one above.
- A pet walks now and then on the message box or below the list of agents, or is off: "Pet" under Look. It reads while an agent works, is glad when the work is done, and can be patted and carried.
- The heading over the chat has one button for the side panel, which has a tab each for changes, files, the browser and the repo. Its edge and that of the agents list can be dragged, and close them when they are pushed together. The terminal is behind the three dots.
- A project is one folder. Several can stand beside each other: drag one from the edge over the chat, or choose "Open beside" in its menu or in the window behind "+". Each keeps its own side: an agent opens where its project is. Closing the last chat of a project, or "Take out of the split", ends it.
- With more than one project in the list each has a heading with its agents below. A click closes it, and the pencil on it starts an agent there.
- "+" opens a window with all projects over whatever is open. Typing finds one, Enter opens it, Cmd+Enter puts it beside.
- On a Mac a project and its chats go along when their folder is moved or renamed. For older moves there is "Change folder..." in the menu of a project, and "Folder moved..." on a folder of chats from outside.
- The answer to `/usage` is one line in the chat, and says when a limit is reached. A click shows all of it.
- The ring at the limits has two layers: the week outside, the five hours inside with its number.
- `/login`, `/logout`, `/new`, `/resume` and `/settings` belong to the window and are in the `/` list, as are the commands and skills in the project's own `.claude` folder (`projects.listCommands`). A sign-in opens its page in the browser by itself, once.
- A dialog over the settings always comes to the front (`pages::to_front`). A quick tap brought both to the front together, and the settings hid it.
- A picture opens with room around it, and a small one is not blown up.
- Chats of agents that this app did not start (Claude Code, Codex and Copilot in a terminal or elsewhere) are among the agents of their project, or below the list by folder, when "Show chats from outside Slop Factory" is on in the settings. They can be read while they go on. A message starts an agent here that continues from a copy.
- An agent dragged from the list over the chat splits it like the editor of VS Code: at the left, right, top or bottom, whichever is near the mouse, up to three in each direction. In the middle it opens there. The edges between them can be dragged, and a double click makes them even.
- With several agents on the screen the side panel names the one whose files, changes and repo it shows. A click there chooses another, and what was in front stays in front.
- Commands of a shell have colors wherever the chat shows them: in replies, in the lines of what an agent ran, when such a line is open, when an agent asks to run one, and in a message that begins with `!`. `src/highlight_shell.rs` reads them.
- The list of folders for a new project leaves out those whose names begin with a dot, until one types the dot.
- Buttons, the message box, menus and dialogs are glass with light on their edge. "Glass" under Look makes them and the strips solid, and the lit edge and the shine go. The switch knob stays white.
- Under Look there are 17 themes with letters of their own, 18 pictures behind the chat, 18 sounds of typing, and sounds for an agent that is done or needs you. All of it can be turned off, also with `slop look`. **Your colors** is the window from before that list, and **Reset** returns to it. **Your window** draws that window: the named Home tab, the tool icons, the one-line heading, the New thread row, the colored thread tabs, the round send button, and the bar under the chat.
- On a Mac the window has no bar for its title, and the commands are in the menus at the top of the screen.

## On every computer (January 2027)

- One app for a Mac with Apple silicon or Intel, a setup for Windows, and a program for Linux. All update themselves.
- Settings, MCP: tools that every agent gets, as a command or an address, with "Try" to see what they offer. Also `slop mcp`.
- Settings, Advanced: the computer stays awake while agents work, projects can look for new commits, worktrees of deleted chats can go. All
  chats and settings fit in one file with "Back up", and come back with "Restore...". Also `slop backup` and `slop restore`.
- "Save as a file" in the menu of a chat, or `slop export`, writes it as Markdown.
- The microphone in the message box writes what is said (Ctrl+Shift+Y), on a Mac and Windows. The sound stays on the computer.
- "Screen reader support" under Advanced gives every button, field and text a name for VoiceOver, Narrator and Orca. Off at first.
- On Windows a moved project folder is found again as on a Mac, and its voices can be chosen.

## Editing and reading

- In a Markdown file, the columns button shows a live preview beside the source, or below it in a narrow pane.
- In a file the keys of VS Code work: Ctrl+D adds the next match, Ctrl+Shift+L all of them, Alt+click and Ctrl+Alt+Up or Down more cursors, Alt+Up and Down move a line, Ctrl+/ makes a comment, F1 lists all of it. Ctrl+Tab goes to the file used before, Ctrl+Shift+[ and ] to the one beside it. On a Mac Ctrl is Command, but not for Ctrl+Tab.
- The terminal shows the picture behind the chat, or the color of the theme without one.
- On a Mac the browser beside the chat uses the web engine of the system. Agents use its pages there as on Windows: they read, click, type, drag, upload and take pictures, without the pointer of the person.
- Agents can use the whole screen of a Mac too, after your yes for each thread. macOS asks once for Screen Recording and Accessibility. Esc on the keyboard takes the screen back.
- On a Mac files are attached with the dialog of the system, and files copied in the Finder can be pasted into the message.
- The person chooses what stands at the foot of the list (Settings → Appearance → Bottom bar, a right-click on it, or `slop look stats five,week,ram`): the 5-hour and 7-day limits, context, cost and tokens of today, working agents, RAM, CPU, GPU, network and disk. What does not fit on one line takes another.
- A folder of chats from outside, and the archive, hide the open chat too when they are closed; their line is then bright.
- On a Mac the meters show the graphics card, the disk, and Wi-Fi or cable too.
- Files open in the Monaco editor, with colors for many languages and suggestions while you type. Suggestions come from the open files and the words of the language, not from the whole project.
- Videos, sounds, 3D models, Word, Excel and PowerPoint files, tables, notebooks, diagrams, archives, fonts, books and maps open as a preview. For kinds that are also text, the eye button (`slop run file.togglePreview`) switches between preview and text.
- Files that a finished reply names show as cards below it, with a first picture on a Mac. A click on a card or on a file you sent opens it beside the chat.
- Pictures that an agent looked at, also screenshots that a tool gave back, show small below the line of the call. They are the ones the agent saw, also when the file is gone. A click opens one large.
- Changes and Repo work in a folder with several repositories: a button chooses one of them, all, or what the agent of this chat edited, which needs no Git (`slop repos`, `slop edits`). A repository that Git cannot read says why.
- Messages that wait for their turn stand back until the pointer is over them.
- Hover over an assistant reply and click the speaker to read it aloud using the voice of the computer. Click again to stop.
- Live talk says aloud what the agent of the open chat does while it works, in plain words, and sums up its reply. Other chats only say when they are finished, failed or need you. Turn it on with the speaker in the heading of a chat, with Ctrl+Alt+T, in the settings, or with `slop voice live`. It is off at first. In the settings you choose how it talks, calm or conversational, and on a Mac with the voice engine one of 17 voices, which you hear as you choose. The same voice reads replies aloud. Each line is a short question to the model for small texts, and none is asked when little is left of the plan.
- Choose the destination project in the Ideas popup or full page before saving.

## New shortcuts

All of them can be changed in the settings and stand in the command menu. Newer ones are under "The command menu and the shortcuts".

| Keys                   | Command                             | What                                                                         |
| ---------------------- | ----------------------------------- | ---------------------------------------------------------------------------- |
| Ctrl+R                 | `project.existing`                  | The list of projects. In a page of the browser it still loads the page again |
| Ctrl+O                 | `project.folder`                    | Open a folder                                                                |
| Ctrl+Shift+W           | `project.close`                     | Close the project tab in front                                               |
| Alt+C                  | `chat.focus`                        | The keyboard goes to the message box of the main chat                        |
| Alt+F                  | `floatingChat.toggle`               | The floating chat: open it, go into it, put it aside                         |
| Ctrl++, Ctrl+-, Ctrl+0 | `zoom.in`, `zoom.out`, `zoom.reset` | The whole window larger, smaller, as before                                  |
| Ctrl+E                 | `threadSearch.focus`                | Search in the list of threads                                                |
| F2                     | `thread.rename`                     | Rename the open thread                                                       |
| Ctrl+,                 | `settings.open`                     | Settings                                                                     |
| Alt+Left, Alt+Right    | `preview.back`, `preview.forward`   | In a page of the browser: back, forward                                      |
| F5                     | `preview.refresh`                   | In a page of the browser: load it again, as Ctrl+R                           |
| Ctrl+F5, Ctrl+Shift+R  | `preview.hardReload`                | In a page of the browser: load it without what is kept                       |

Without keys of their own: `composer.context` (size of the context window) and `tips.toggle` (tips off and on). On an account on the usage or
Settings page, Alt+Up and Alt+Down move it.

Everything that can be clicked says on hover what it does, with the first of its keys as they are set now. A button that acts on one row,
such as the cross of a tab, only names keys while that row is the one in front, because the keys act on that one.

## Ideas

The lightbulb left of Files and Alt+Shift+N open the Ideas popup. It lists ideas by project, with the current project
first. Select ideas with their checkboxes, then click Mark as done. Completed ideas stay visible below open ideas.
Use the pencil to edit an idea and Undo to reverse the latest change. Open the full Ideas page to see dates.
An idea is saved to the current project. Older ones that were
written on a page such as Settings are under "Other". A project is known by its name, so after a new name its old ideas keep the old one.

The phone has the same list behind the lightbulb of the list and of a thread, where an idea is for the project of the thread. It has a route
of its own, `/api/ideas`, because a phone may not read the activity log that `/api/activity` gives.

## Where the groups met

- **Tips and the motion of the message box:** the room of the tip is always kept, and a strip for a reply, an edit or a limit slides over the tip while
  it fades, so the conversation moves by the difference only.
- **Tips and the floating chat:** Alt+F is in the list of things a tip can be about.
- **Point 11 with the floating chat:** Alt+C from the floating chat and over it has tests in `to_box.rs`.

## Points of the group Main

### Choices

- **14:** The heads of changed files light up as a whole too. No other head had an arrow that did something else.
- **3:** The sign for Ultracode stays beside the effort, because it changes what a message costs.
- **2:** Without known limits the button says "Usage", so that the page can always be reached.
- **7:** Closing a tab worked only on its words, or at the end of a menu behind an arrow. A middle click on that arrow, where a cross
  stands elsewhere, did nothing. The cross took its place, and the menu opens with a right click.
- **8:** "New window" and "New project" are not in the menu any more, but in the command palette. Ctrl+T opens the window behind "+".
  Without the dialog of Windows, or with a server on another computer, "Open folder" opens the list of folders in the window.

- **21:** The buttons over a single terminal have the color of the terminal behind them and the same faint line around them, so that no words run
  through. The strip of a running command above the message box, and the lines between parts of changes, keep their gray.
- **19:** All windows share one size. A size that would leave less room than the smallest window (480 x 320) is refused, and a notice says so.
  With the keys, what is at the mouse stays where it is, or the middle of the chat when the mouse is elsewhere. While a PDF is in front and
  was clicked last, the keys zoom only the PDF, as in a web page. The size is `zoom` in `window.json`.

- **20:** "The output of a command" is the one in the conversation. In a terminal selecting works as before, because what is typed there is a
  field too. A code file beside the chat copies like code in the chat. Shift with a click makes a selection longer and copies nothing.
  The address of an e-mail link is copied without `mailto:`. Escape, scrolling or a click beside the card closes it.

#### Point 9: what gives way

`src/room.rs` decides it, by the width of the window in its own points (a window of 1440 x 900 at 150% counts as 960 x 600).

| Width        | With the chat alone                          | With views beside the chat |
| ------------ | -------------------------------------------- | -------------------------- |
| 856 and more | List, chat                                   | List, views, chat          |
| 580 to 855   | List, chat (from 556 on)                     | Views, chat                |
| below 580    | List, chat (from 556 on), else only the chat | Only the views             |

- **The thread list** then lies over the chat when it is asked for, with Ctrl+B or its button at the top left. A click beside it, Escape, Alt+C or
  choosing a thread takes it away. In a larger window it is back, as it was chosen there.
- **Without room for both, the views take the place of the chat.** Alt+C, the button with the bubble, and everything that opens something in the
  chat, such as the list of models, bring the chat back. The tabs stay, and a button at the right of the heading or Ctrl+Alt+B shows them again.
- Lists, dialogs and pages get as wide and high as the window lets them, and scroll inside. In the settings an account stands below the
  list of accounts, and a field below its words.
- In a low window the message box scrolls after fewer lines, a question with its answers scrolls above the box, and the page for a
  new thread leaves out its heading.
- The effort is a part of the button for the model: a bar for each level beside the name, and the slider at the end of the list of models.
- The buttons over changes get a row of their own. The tree beside a file goes; the view "Files" has it too.

Filmed afterwards at 480x320, 640x480 and 960x600: the message box still glides when it grows and is emptied, and a reply is still written out.

Looked at with pictures before and after, with made-up threads, at 1440x900, 1000x700, 960x600, 800x600, 640x480, 533x400 and 480x320 (the
smallest one): thread list, conversation, message box with its lists, tips, question, approval, error, menus, dialogs, usage, settings, activity,
files, changes, browser tab without a page, terminal, side chat, floating chat. The other sizes with 120 and 150 percent have the room of one of these: 640x480 at
150% is less than the smallest window, so the window cannot get that small there. T3 Code updates has no review yet, so a test checks
its words at three widths. A real web page was not seen, as WebView2 is missing here.

Left as it is: at 480x320 with a terminal and a question open, only the title of the question is seen until the terminal is closed.

### To try on the laptop

1. Close, move and scroll project tabs with the mouse, also with more tabs than fit.
2. Ctrl+O: the dialog begins beside the folder of the project. Choose a folder that is a project, and a new one. This dialog was not seen here.
3. Two fingers on the touchpad over the chat: the window comes closer (see "Pinch to zoom") and does not scroll. Windows sends this as a wheel with Ctrl that nobody holds, and
   `window_procedure` in `webview2.rs` catches it. It was only tried with such messages made by a test.
4. The zoom with a web page open: Ctrl++ in the page changes only the page, and after a zoom of the window the page stands in its place.
5. Select words in a reply, in code and in a side chat, several times one after another, and paste. Rest the mouse on a link, click Copy, and paste.
6. Make the window small with a web page open: the page takes the whole width, Alt+C brings the chat back, and Ctrl+B shows the list over the page.

## Group Motion: points 17 and 18

No new shortcuts and no new settings. "Animation effects" of Windows switched off means no motion here too.

### What works now

- **A reply is always seen growing**, also one that comes as a whole after a tool call, and in a side chat too. The last words are
  pale and get full within 45 ms. Code comes line by line and a table row by row. Half signs of Markdown do not show.
- **All of it is there at once** when the person sends, looks for words, presses the mouse in the reply, copies, scrolls up or
  changes the thread. "Copy reply" always takes the whole reply. The state of the thread, Stop and the queue never wait for it.
- **Rows move together** when one comes, goes, opens or changes its height, and the page glides when it follows the end. A click
  in the middle turns back from there. A turn that ends folds in one motion.
- **Going to a place** glides when it is at most a screen away. Farther away it is there at once and fades in. The wheel stops it.
- **Another thread** fades in while the old one goes, without an empty picture between. "Loading…" comes after a quarter of a second.
- **The message box** grows and shrinks softly. The strip for a reply, the bar of a limit and a question come out from behind it. Files and
  messages that wait fade and move up. Send, stop and go on share one circle in which the sign changes.
- **Colors under the mouse** go over in 150 ms, also for all small buttons with an icon.

### How it works

See "Motion" in [NOTES.md](NOTES.md). For whoever adds something to the chat:

- Draw it inside `motion::passing` and it comes and goes by itself. Use `App::settles` for what a thread brings along.
- Use `motion::ahead` for a size or a place, and `motion::near` for a color under the mouse.
- A new kind of row needs nothing: `flow.rs` moves all rows by their names.

### Choices

- Incoming replies catch up within roughly a quarter of a second, including long replies delivered in one piece.
- The fade of 600 ms for new parts of a reply is gone, because both together looked slow.
- The buttons below a reply come when its last words are written, because the text is still growing where they stand.
- When the page for a new thread becomes that thread, the box glides down. Its words fade.
- The width of the chat still changes at once when a view opens beside it. Its text goes over into the shorter lines.

### Tried

With stand-ins, filmed at 60 pictures a second: a reply in one lump ("lump 1600"), in small pieces ("drip 900") and in paragraphs
("stream 300 20"), also in a side chat; a turn with tools that ends; folds, also clicked twice; a question that opens, folds and is
answered; a command that is approved; an error with its bar; a reached limit; a message that waits; the box with more lines; "Scroll to end"; finding words; another thread; a new one.
Not filmed: files in the box and the note about an account. They use the same parts.
The numbers are in [LOOK.md](LOOK.md).

### To try on the laptop

1. Ask for something that needs a tool: the answer after it should be written out, not appear.
2. Open and close "Worked for …" quickly, also twice in a row.
3. Scroll up, or select words, while a reply is written.
4. Change between two long threads, and open a side chat with `/btw`.
5. Type five lines and send them.
6. Switch "Animation effects" of Windows off: everything is there at once.

### Not done

- Text of a line that changes in place, such as "Ran 2 commands" into "Ran 3 commands", changes at once.

## Group Accounts: points 1 and 16

### What works

**Point 1, using a saved reset.** On the usage page (Ctrl+U) the card of an account says how many resets its plan has saved and when they
expire, with a button for each kind. It always asks first. While it runs the button says "Using…" and does nothing, and then the card says what came
of it and shows the new limits. An account without resets has no button. Claude's resets are read only with "Usage access"; without it the card has
a button that allows it.

- Server: `rust/src/core/reset_credits.rs`. Window: `rust-ui/src/resets.rs`.
- One reset at a time for each sign-in: a second click, also in another window, is refused and does not wait for its turn. After an answer
  that is not clear the next try is the same request again, so it is spent once. This memory ends with the program, as in the TypeScript version.
- The token of Claude goes only to Claude. It follows to no other address, and no error repeats what the service said.

**Point 16, the order of the accounts.** The usage page and "Account priority" on the Settings page show the same order: numbered providers
with numbered accounts in them. Each provider is a box of its own. An account is dragged inside its box, a whole box by its head, and the one on
top comes first. The mouse is an open hand over what can be dragged and a closed one while it holds it, and points on the buttons in a row.
On the usage page the accounts lie darker in their box, so that one can be told from the next. Each is called by its email there, with its name
and plan in gray after it.

- `rust-ui/src/order.rs` has the order and the dragging for both pages; `priority.rs` and `limits.rs` only draw the rows.
- `accountPriority` stays the flat list with the same fields. A mixed list is shown in groups and is written that way at the first change.
- `rust-ui/src/hands.rs` shows both hands, the ones of Chrome on Windows (`assets/hands-LICENSE.txt`), because the window library shows a cross of four arrows for them on Windows. It counts for
  everything that asks egui for `Grab` or `Grabbing`: also the project tabs, the floating chat and the accounts in the list of models.
- What is dragged is worked out anew in each picture from the present list, so lists that change meanwhile do no harm. It is saved once.

### Keys

No shortcut of the whole app. On an account or a provider that was clicked or reached with Tab: **Alt+Up and Alt+Down** move it. While something
is dragged, **Escape** puts it back.

### Choices

- Point 1 existed twice. This version stays, and took over from the other one: refusing a second click, a request for each credit, an end before
  the window gives up, and "Allow" on the card. The unused draft `ranking.rs` is deleted.
- An account below the line "Not in the order" is not in it. Dragging one over the line puts it in, and under the line takes it out, as "Add" and the
  cross do. A provider with nobody in the order stands at the end. Dragged up, it brings all its accounts into the order, because the list
  has no other way to keep its place.
- With nobody in the order nothing is dimmed, because no account is behind another one.
- The usage page also shows accounts that report no limits, when chats can move to them. Otherwise the two pages would have different orders.
- An account that is not found belongs to the provider its model names, else to that of the one before it.
- The button "Add account" with its list is gone. An account that is added gets its usual model, which can be changed in its row.

### Not seen here

- No real reset was ever used. Codex was clicked through with the stand-in; Claude's service was a stand-in in tests only, so **how Claude's
  resets look in the window was not seen.**

### To try on the laptop

1. The usage page with an account of Claude: press "Allow" and wait a moment. Compare the number and the date with claude.ai. **Using one spends it for real.**
2. Drag accounts and a whole provider on the usage page, also past the edge so that it scrolls, and look at Settings in a second window.
3. Let go outside of the window, and press Escape in the middle of a drag.
4. Click an account and move it with Alt+Up and Alt+Down.

## Group Chats: points 11 and 6

### Point 11: Alt+C goes to the message box

**Alt+C**, the command `chat.focus`, is in `src/to_box.rs`. It was free, can be changed in `keybindings.json`, and is "Write
in the main chat" in the command palette.

- It works from a page, the fields around a page, terminals, files, changes and comments, side chats, the thread list, the
  pages over the window, menus and dialogs. What lies over the box closes, as with Escape; views, terminals and pages stay.
- What is typed after the key waits in `ToBox::late` until the box has the keyboard, so no letter is lost and none goes elsewhere.
  Enter in it sends what was typed before it, and not what came after.
- In a page the key is caught by `AcceleratorKeyPressed`. WebView2 waits during that, so the window only gets a message there
  (`leave_page`) and calls `SetFocus` with it, before the next letter is read and not only with the next picture.
- After the key no page gets the keyboard by itself (`ToBox::holds`), until the person clicks or goes to the page with a key.
- What was marked in the box is marked again: egui forgets it in a field without the keyboard.
- A question with yes and no stays and hears nothing of the key.

Choices:

- It is for the window of the app, and nothing listens to the key while another program is in front.
- The window behind "+" closes, as with Escape.
- In a dialog that forgets its text when it is closed, such as "Add project", the text is gone as after Escape.

Merged: `cloud/rust-features` had a version of its own, made at the same time. This one stayed. Taken over from there: its name `chat.focus`, that
Alt alone opens no menu of the window, that every key of the app that leaves a page takes the keyboard at once, the order of keys out
of pages, and its tests.

Tried again after the work on small windows: the tests of `to_box.rs` now also run in the smallest window, where the box can be hidden by a view
or lie below the thread list, and those with real windows pass in Wine.

Tests: `to_box.rs` has one for every place, `webview2.rs` one with real windows. That one and the others there ran in Wine.

To try on the laptop, because the cloud has no WebView2:

1. Click into a field of a page, such as a search, type, press Alt+C and at once a word, fast. The whole word is in the message box.
2. The same with a page that takes the keyboard by itself, a page in full width (Alt+0), and with the search in a page (Ctrl+F).
3. A finger on a touch screen into a page after Alt+C: Windows may not say that this was a click, and then the page does not get the
   keyboard. A click with the mouse does it.

### Point 6: Alt+F and the floating chat

A side chat in a small panel over the window (`src/floating.rs`). **Alt+F**, the command `floatingChat.toggle`,
starts one from the open thread, brings it back, goes into it, and from there puts it aside. It can be changed in `keybindings.json`,
works in pages and terminals, and is in the command palette.

- It stays while the person goes to other threads, projects and the page of a new thread. Its head moves it, its edges and corners
  resize it, and it never leaves the window: in a small one it gets smaller and is as large as before afterwards.
- Put aside with Alt+F or the line in its head, it is a small button at the right edge, which can be dragged up and down. A dot there
  says that it works (light blue), needs an answer (white), has a new reply (blue) or failed (red). A click brings it back.
- Its reply goes on meanwhile, and its draft, place and size are there after a restart, also after the program was ended by force.
- A side chat beside the thread has a button that lets it float, and the panel has one that puts it beside the chat.
- Its layers move like menus (`loose` in `motion.rs`), and pages of the browser get holes for them.

Choices:

- One for each window. When another side chat is made to float, the one before goes back to the side chats of its thread.
- It begins with what the open thread knows, as side chats do, so without an open thread it says that one is needed.
- The cross closes it. Ctrl+Shift+T opens it again, and one in which nothing was written is deleted.
- Alt+C puts it aside only when it lies over the message box of the main chat. At first it lies above it.
- Escape in a side chat, floating or not, stopped the reply of the main chat. Now it stops only the reply of that side chat.
- After a restart the keyboard is in the main chat. A window that closes leaves its floating chat to the first one, put aside, unless
  there is one already.
- When the program ends right after it came to the screen, it is put aside at the next start, as threads stay closed then.

Tried in the window on Linux with stand-ins: a long reply while put aside, a restart by force with a draft, moving and resizing over a page
and a terminal, its model list, and windows of 640x480 and 480x320. In Wine the program was started, and Alt+C pressed out of the command
palette and the idea box with letters right after it; Alt alone opened nothing.

To try on the laptop:

1. Alt+F over a real page, moving the panel over it quickly, and typing in it while the page is in front.
2. Alt+F in a page and in a terminal, and back. The Alt key must not switch the keyboard layout or open a menu.
3. With the text size of Windows, and on a second screen with another scaling.

## Group Context: points 4 and 12

### Point 4: the size of the context window

The ring in the message box says how much is used and of what, as in "4% of 272k", where the size is small and gray like the effort. With less room it says only the percentage, then it is
only the ring; it never goes away. It is there before the first message too. A click opens the sizes: the recommended one, the largest (or
the other one that the model comes in), and a field for an own number ("300k", "0.5M", "300,000"; a small number alone means thousands, as in
Claude Code). A number that the model cannot do is refused with the range that it takes. The palette has "Change the context window".

- **Where the numbers come from.** Claude: `model-manifest.json` for the sizes, and for the recommended one the documentation of Claude Code:
  since 2.1.334 its models with a million tokens summarize near 400k by themselves ("auto"); before that, at the full million. Codex: the list
  that Codex keeps in its own folder (`models_cache*.json`), and without it the list in the source of Codex (`models-manager/models.json`).
- **How it reaches the agent.** The choice is an option of the model selection, `contextLimit`, so it is stored with the thread and each run
  without a change of the contracts, the protocol or the database. Claude gets `autoCompactWindow` and the variable that ranks above it. For a
  model that comes in two sizes the server takes the one that has room. Codex gets `model_context_window`, which it reads only when it opens
  a conversation: the server lets Codex close it, waits for that, and opens the same conversation again.

#### Choices

- At least 100k tokens. Claude Code takes no less; Codex names no limit, but would summarize again and again.
- "Recommended" sends nothing, so a later version of the agent decides anew. An account with a size of its own shows that as "Set for this account".
- The percentage is of the chosen size. What Codex reports is 95% of it, because it keeps a rest for itself.
- An own size stays with its thread: a new thread does not take it over. Another model of the same maker keeps it if it can do it.
- "Compact" below the sizes has the agent summarize the chat now, or after its turn. `slop run composer.compact` does the same.
- Another size counts from the next message on. A command that Codex left running in the background ends when it opens the conversation again.
- A model that is in none of the lists shows what its agent says and offers no sizes.

#### On the laptop

1. The recommended size of the models in use, against `/autocompact` in Claude Code.
2. A size of 100k in a chat that holds more: the next message summarizes first.
3. The same with Codex, and that it still knows what was said before the change.

### Point 12: tips above the message box

A card above the message box of the main chat, also on the page for a new thread, as in "Show or hide the terminal, Ctrl J, 14 times
with the mouse lately". It looks like the menus, with a blue bulb and the keys as caps (LOOK.md). `rust/src/tips.rs` has the list of the
commands and counts them, `src/tips.rs` chooses and draws.

- **From counts, without AI.** A command that was done at least 5 times in the last two weeks without its keys, and at most a third as often
  with them. The keys are those that the person has now. After these come the tips of the model, and then useful things that were never used.
- **From the AI.** At most once in 24 hours, with at least 40 new commands in the log, when no reply runs, and when the account for titles is
  signed in and below 95% of its limits. It gets the list of commands with names, keys, counts, and which one often follows which.
  `only_counts_of_known_commands_reach_the_model` watches that nothing else gets in. An answer with an unknown command is thrown away as a
  whole, and a reason that names keys is left out.
- **Behavior.** A click does what is harmless and explains the rest. The cross puts a tip away for good; so does using the keys three times.
  Another tip comes 6 hours after the last one at the earliest, never with words in the box, during a reply or in the 2 minutes after one.
  Its room is always there, so nothing jumps. It is hidden beside attached files, waiting messages and questions of the agent, and gives its
  room to limits, replies, edits and small windows. Tab never stops at it.
- "Turn tips off" and "Turn tips on" in the command palette. While they are off, nothing is counted for them or sent.
- What was put away is in `tips.json` beside `window.json`, the last answer of the model in `suggested-tips.json` beside the log.

**The log.** Before this only shortcuts were logged, and few clicks. Now buttons, menus and the command palette log the command without
keys, and the keys of the views with them. **A new button for something that has a shortcut must call `log_command(name, None)`**, and a new command
that is worth a tip belongs in `COMMANDS`. The activity page and the header of `log.rs` say what goes to the account of the owner.

#### Choices

- Old logs hold hardly any clicks, so the first tips are about things that were never used, until there are enough new clicks.
- A side chat has no tips.
- Opening a view by its button or letter counts as the command that shows or hides it.

#### On the laptop

1. Open the terminal or the changes with the mouse a few times, and start the window again: a tip with the keys comes.
2. The cross, then a restart: that tip stays away.
3. After a day of work: a tip in the words of the model. It was tried here with a stand-in only.

## Group Updates: point 13

How it works and the formats of the files: "T3 Code updates" in
[NOTES.md](NOTES.md).

### What is there

- A page "T3 Code updates", from the command palette (Ctrl+Shift+P) and from a line at the end of the settings. Releases with the newest
  first, their items by advice, the size of each job and links to the changes. "Not needed" is closed at first.
- "Rewrite in Rust" and "Not for me", both with "Take back". The choice is kept at once and sent to GitHub about two seconds later.
- Each item says whether it is in the queue, being rewritten, ready to try, did not work, or is in this app.
- A small blue dot at the gear of the settings when a release was reviewed that was not seen yet.

### Choices

- No new shortcut. Alt+C closes the page like the others.
- **Only the first window chooses**, as the job says. Others show the page and point to the first one. Taking out the two checks of
  `is_guest` in `src/upstream.rs` changes that.
- What was chosen from "Not needed" moves up to "Maybe", so that it stays in sight.
- An item on which work has begun can no longer be changed, also after it did not work.
- A damaged queue on GitHub is made again from the copy on the laptop, but only with the next click. One of a newer format is left alone.

### Tested

Choosing, taking back, no internet, a refused push, a push that was overtaken, two clicks at once, damaged and newer files, an unknown id,
work that began before the click, small windows. The whole program was tried on Linux with a bare repo in place of GitHub.

### Missing

- The review file does not exist before 28 December 2026. Until then the page says that nothing was reviewed yet.
- The task that rewrites the items is not set up. Without it a choice stays "In the queue".
- Not tried on Windows, and never against the real GitHub.

### To try on the laptop

1. Open the page before the review exists, and again after 28 December.
2. The first "Rewrite in Rust": "Sending your choices…" goes away, and `cloud/upstream-queue` has one commit with the usual no-reply email.
   No window of Git may come up. If it says that Git may not write, sign in with any push first.
3. A choice without internet, then a new start with internet.

## The last changes

Written on the laptop without Rust, and built, tested and repaired in the cloud on 25 December 2026.

- **The round button** has an arrow and a triangle with soft ends.
- **Pictures in replies** are shown when they are files on this computer, also while the reply is written. Pictures from the web stay links. Repaired: a picture among
  words, in a list or in a table stayed a link; `C:\Users\me\.t3\a.png` was not found, because Markdown takes the backslash before a dot away; a file that is gone
  now says "(picture not available)"; and a picture that came together with new words no longer writes the whole reply again.
- **The list of models** has the providers at the left, the model at the top and the accounts with their limits below. Dragging changes only
  the order there (`account_order` in `window.json`), never who takes over from whom. With several accounts a model of another provider counts once its account is chosen.
  Repaired: a hint covered the next account with the keyboard, and each provider keeps its own place in the list.
- **The mouse is a hand on links** and on pictures that a click makes large, and **code stands on the line of its words**, in the chat and in the message box.
- **The bottom bar** drew the limits over RAM and CPU in small windows. Now the times go first, then the rings.
- **The lights** on the heads of the thread groups and on the two buttons of the bottom bar have the same room on every side, measured at 100, 120 and 150 percent.

Looked at with stand-ins at 1200x800, 640x480, 480x320 and zoomed: three accounts of two providers, one account, one that is not signed in, a long email, favorites.

To try on the laptop: ask an agent for a screenshot and to show it in its reply; Ctrl+Shift+M, choose a model and an account, and drag an account.

### After version 2

- **Buttons at the top right** open the files, the browser, the changes, the terminal and a side chat, and put them away again. The tabs stay.
  One that is not available stays dim and says why.
- **Files** opens the folder of the project with the tree at the left. It goes back to the last file when one was open.
- **The tab of the open project** has a lighter shade of the color of its bar. Gray is only for Home.
- **The logo of the agent** is back beside the model in the message box, and stands in the bottom bar in place of its name.
  Beside it is the email, or the name of the account without one. The words of the mouse have both.
- **The limits in the bottom bar follow the work.** The server dropped what a newer Claude says about them, so only its look every five minutes
  changed the numbers. Now it reads that, and asks the Claude that works at most every five seconds and at the end of each turn. This costs nothing of the plan.
- **A message sent while Claude works** no longer looks stuck. It stood there as not read until the whole turn was over, although Claude reads it at its next step
  and says so (`command_lifecycle`). Now the label goes when Claude has it. The wait for an answer also ends then; before, it cut off work that took longer than 20 seconds.
- **"Send now"** above such a message, or Ctrl+Shift+Enter, lets Claude read it at once. A command that runs goes on in the background. Codex cannot do this, so
  it has no button there.
- **Work in color**, in the manner of Claude Code in a terminal (`spark.rs`): a star that opens and closes beside a changing word with a light over it, and the time.
  Each kind of work has one soft color for its whole line, sign and words, which stays the same while it runs: commands violet, edits green, reading blue, searches teal,
  the web pink, subagents lime, other tools sand, mixed work gray blue. What failed is red, and what was stopped amber. The star and its word are always in the orange of Claude, and no tool is.
  It stands below the work, where the news is.
  Code among the words of a reply is lavender. Nothing moves when Windows has its animations switched off or nobody sees the window.

## Pinch to zoom

Written on the laptop without Rust on 26 December 2026. Two fingers on the touchpad, or Ctrl with the wheel, magnify the window as in Chrome: smoothly, up to
five times, and what is at the mouse stays there. Nothing gets another place. Before this both took a step of the zoom of the keys.

- Two fingers or the wheel scroll what is under the mouse, and at its end, or where nothing scrolls, they move the window. Shift with the wheel moves it sideways.
- Two fingers together, Ctrl with the wheel down, or Ctrl+0 go back. It is never smaller than the window; Ctrl+- still makes everything smaller.
- The caret comes into view when one types. A PDF and a web page under the mouse zoom by themselves. Each window has its own, and a new start has none.
- A web page beside the chat is a picture while the size changes, and gets its new size once at the end. Before version 4.0 it was made larger in each step: it lagged
  behind, left traces, and sites hid their side bars.
- The whole window is stretched like one picture while the size changes, as in Chrome. Before version 4.0 each line and box was rounded to whole pixels by itself, which trembled.

To try on the laptop: two fingers over the chat, and how fast that is (`STEP` in `lens.rs`); a web page beside the chat while the chat is magnified, which only
WebView2 can show; a menu and a dialog over that page; a side chat; a window on a screen with another scaling.

## Popups in black, gray and blue, and the place of a side chat

**Popups.** Everything that floats has the same dark panel with a thin light line, and the chosen row is blue. NOTES.md says which color is for what. Choices:

- Threads in the command palette say in white that they wait for the person, in blue that they work and in red that they failed. Amber
  and green there were the colors of the thread groups.
- Limits are blue, amber from 80 percent on, and red when they are used up. The ring in the bottom bar is no popup and stays as it was.
- The list behind "RAM" shows its programs in shades of blue and gray. The lines of the cost page keep the colors of the agents.
- The find bars and "Scroll to end" count as floating.

**Side chats** (`/btw`, `/side`, the launcher) have the ground of the main chat. What the person wrote there has a blue line around it instead of a blue ground.

- With nothing else open a side chat is a column right of the main chat, at first 42 percent of the room. Its edge can be dragged, and Ctrl+Alt+Left and Right move it.
- While a browser page, a file, the changes or another view is open, it floats left of the main chat over that view. It changes by itself when the first view opens
  and when the last one closes or all are hidden. Moved, it stays there until it goes back into the column. The size it is given there counts from then on, also
  after a restart and for the next side chat.
- With Alt+F or its button while no view is open it floats as before and stays floating.
- The button at the top right brings a side chat and puts it away without closing it: then it is the small button at the right edge, as with Alt+F.
- **More than one:** the newest shows. The others stay in a list that opens with a click on the name in its head, which has an arrow then; the chosen one comes to the front.
  Closing the one in front shows the one before it.
- When a view opens while another side chat floats that the person put there, that one keeps the panel, and the one of the column is a tab among the views until they
  close. One that is only a button gives the panel up and goes to the list.
- "Show beside the chat" on the panel makes it a tab when a view is open, and else the column. A side chat that is the only tab left goes to the column.
- Without room for both, below 580 points, it has the place of the chat. Alt+C or the button in its head brings the main chat back, and the button at the right of
  the heading the side chat.
- Ctrl+W closes the column when no view is open, and Ctrl+Shift+T opens it again. That did not work for tabs with a side chat before.
- In a very narrow side chat the options of a question show no keys, because their names were cut off. Alt with the number still works.

Looked at with stand-ins at 1600x1000, 1000x700, 640x480 and 480x320, and at 150 percent.

To try on the laptop: a side chat over a real web page, also while it is moved; opening and closing a page while typing in the side chat; 120 percent text size.

**How it comes and goes:** the column slides in from the right edge and out again in a fifth of a second, and the main chat moves along. Over a web page the
floating panel comes up from its lower edge, because nothing half transparent can lie over a page. With another thread or view it is there or gone at once.

## Up in an empty message box

Up brings back the last message of this chat, as in the terminal of Claude, also in a side chat. Up again goes to older ones and Down to newer ones, until the box is
empty again. `recall.rs` has it. Choices:

- Changed words are never replaced: then the keys only move the cursor. In a message of several lines they move it to the first or last line before they go on.
- A message that still waits for its turn is changed where it stands, as with Alt+Up.
- A steer the agent has not read comes back first. Clearing the box removes it. The cross on the strip leaves it.
- A command that was sent with `!` comes back as it was typed. Attached files do not come back.
- Only messages that are loaded count, and a new thread has none yet.

## Version 3: where the changes met

Version 3 is `cloud/rust-v3`: the branches above, and those for notifications, dialogs of Windows, links, thread groups and the Update button. NOTES.md has a part for
each of these. What came out when they were put together:

- **Side chat and the button at the top right:** the button puts a side chat of the column away as Alt+F does with a floating one, and brings it back.
- **Notifications and thread groups:** a reply is only called finished once the server knows that it is. One that asks or is not finished says so.
- **Popups:** the boxes of the providers, the Update dialog and its card in the settings have the new colors. What asks, stopped or is not finished is white in the
  command palette, as all that waits for the person.
- **The bottom bar shows five parts:** RAM, CPU with its speed, GPU, Wi-Fi (or LAN) and disk, each with a small upright bar that goes from green over yellow and
  orange to red. A thin line around each bar shows how high it can be. With little room the small words go first, then the names, then disk, Wi-Fi and GPU. The mouse on a part says more.
- **Small windows:** the tab of the open project stays in view when the names of the tabs come after it.
- **"Send now"** has a check with the stand-in of Claude, which reads such a message at once now (`sentNowIsReadAtOnce`).
- **A button for Archive (version 3.1):** a row under the mouse has it at its right end, in every group but Archive. It does the same as "Move to Archive" in the menu
  of the thread, so Ctrl+Z brings the thread back, and one that still works has to be stopped first.

## The command menu and the shortcuts

Built on 26 December 2026 on `cloud/rust-v3-menu`.

- **The command menu (Ctrl+Shift+P)** begins with short groups instead of 35 lines: Start, Here, App, and the four threads used last. Entries with an arrow open a
  list, and Backspace or Escape goes back: "This thread...", "Copy other...", "Open project...", "Show...", "All shortcuts...". Typing looks through all of them.
- **"All shortcuts..."** has every action of the app with its keys. One that cannot be done now is gray and says why.
- **Settings, "Shortcuts":** click the field and press a combination. Enter saves, Backspace clears and Escape cancels. What cannot be saved says why in red, and keys that two actions have say so in amber.
  "Put back" gives the usual keys again. All open windows know a change at once.

New usual keys:

| Keys                       | What                                                                             |
| -------------------------- | -------------------------------------------------------------------------------- |
| Alt+1, Alt+2, Alt+3, Alt+4 | The first thread of Recently done, Needs my input, Working, Archive              |
| Alt+Shift+1, 2, 3, 4       | The chat, browser, files, changes (Alt+1 to 4 before)                            |
| Ctrl+Shift+O               | New thread. Ctrl+N is only for a new terminal now, while a terminal has the keys |
| Ctrl+Shift+N, Ctrl+Alt+N   | New thread in Home, new window (the other way round before)                      |
| Ctrl++                     | Larger, with Shift or without. Ctrl+= does nothing any more                      |

### Choices

- **What the web app wrote into `keybindings.json` is no choice of the person.** It puts all its usual keys there. For the seven commands whose usual keys are others here, such
  entries do not count, or the new keys would never work with that file. They stay in the file. What the settings save is written with "ctrl" instead of "mod", and always counts.
- While an agent asks a question, Alt with any number is for its answers.
- Keys such as Enter, Tab, Delete and the arrows need Ctrl or Alt too, and Ctrl+Enter and Shift+Enter stay with the message box, as they would stop writing and sending.
- Ctrl+Enter in an empty message box still sends the message that waits. That came from the file of the web app before, and is fixed now.
- Ctrl+S in the file view is an action too. It works while the changed file is in front, not only while its text has the keyboard.
- Ctrl+Left and Right change the project tab only while no other field with text has the keyboard.
- A `keybindings.json` with comments counts, but is not written, because the comments would be lost.

### To try on the laptop

- In a real web page: Ctrl and + or -, Ctrl+0 and Ctrl+R, which the app does itself now, Ctrl+=, which does nothing, Alt+1 to 4, and a key that was changed in the settings.
- Alt+Shift+1 to 4 with two keyboard languages, because Windows can change the language with Alt+Shift.

## Keys like VS Code and Chrome (29 December)

The usual keys follow VS Code and Chrome where the app has the same thing. Alt+Tab stays with Windows.

| Keys                       | What                                                                     | Before                |
| -------------------------- | ------------------------------------------------------------------------ | --------------------- |
| Ctrl+N                     | New thread (Ctrl+N in a terminal is still a new terminal)                | Ctrl+Shift+O          |
| Ctrl+Alt+N                 | New thread in Home                                                       | Ctrl+Shift+N          |
| Ctrl+Shift+N               | New window, as in VS Code                                                | Ctrl+Alt+N            |
| Alt+Left, Alt+Right        | Back and forward through visited threads, as in Chrome and VS Code       | Ctrl+[ and Ctrl+]     |
| Ctrl+PageUp, Ctrl+PageDown | The project tab before or after, as in Chrome (in a page: browser tabs)  | Ctrl+Left, Ctrl+Right |
| F6                         | Into the browser page and back out to the message box, as in Chrome      | none                  |
| Ctrl+Shift+E               | Files, as the Explorer of VS Code (Alt+Shift+3 still works)              | Choose the effort     |
| Ctrl+`                     | The terminal, besides Ctrl+J                                             | none                  |
| Ctrl+U                     | Attach files, as in chat apps                                            | Usage                 |
| Ctrl+Shift+U               | Usage                                                                    | none                  |
| Ctrl+Alt+I                 | Side chat, as the chat of VS Code                                        | none                  |
| Ctrl+Alt+U                 | Mark unread                                                              | none                  |
| Alt+Shift+C                | Copy the path, as in VS Code                                             | none                  |
| Ctrl+Alt+M                 | Move the thread to another project                                       | none                  |
| Ctrl+Shift+F5              | Restart the agent, as restarting in VS Code                              | none                  |
| Ctrl+Alt+Backspace         | Delete the thread (it still asks)                                        | none                  |
| Ctrl+Alt+A                 | Activity and ideas                                                       | none                  |

- While a page has the keyboard it gets its own keys, as in Chrome. F6, or a click anywhere outside the page, gives the keyboard back to the app; F6 or a click
  into the page gives it to the page again.
- Shortcuts no longer stand on the screen all the time: the search field, a running reply ("Ctrl+. to stop"), "Send now" of a waiting message and an unsaved file
  show their keys while Ctrl is held, and in their tips.
- Choose the effort lost Ctrl+Shift+E to the files; Ctrl+Shift+comma and Ctrl+Shift+period still give less or more effort.

## Bars in the color of the project, a wide tip, and the title bar of Windows

- **The second bar has the color of the project**, darker than the strip with the project tabs. It goes over the whole window, also above the thread list. The bottom
  bar had it too, and is black again since version 3.1. The open file, page or view has the same color as the open project. Home and a new tab are gray. LOOK.md has the shades.
- A side chat in its column has its head in that bar. Floating side chats, popups, settings and the usage page keep their own look.
- The terminals have no row of tabs but a list at the right, once there are two. Its head and the open terminal in it have the same colors.
- **The tip is as wide as the message box.** All of it can be clicked, and the cross is at the right end.
- **The window has the title bar of Windows**, as in version 2. An earlier try for version 3 drew its own, which the owner did not want.

To try on the laptop: a real web page below the bar while the window is made larger and smaller, and the colors on the real screen.

## Programs

A program says in its properties in Explorer which version it is (`build.rs`). The first release had no number of its own there. "Version" in the
settings is the one of the server, which the phone app compares, so it stays.

Since version 4.0 GitHub releases each push to `main` by itself, and each release names its commit and SHA-256.

The last one made by hand is version 3.1, the release `rust-v3.1`: the one below with the black bottom bar, the right processor percentage and the button for Archive, made from
`376499691aaec219850e256b467dce58c35ffc5d` of `main`, SHA-256 `a029b01ab7d0bea3d4b836207235aa7a8860442a49fad2bdcd1b46548b89e6cf`. It is on `cloud/rust-v3.1-build`.
It was opened on the laptop with a copy of the threads: the processor said what Windows says, and the button stood on the row under the mouse. Version 3 itself was never released.

The one before is version 3: all of the below, the five parts of the bottom bar, and the clean-up of `main`, made from
`27269b15ff18b92b68357cc86aeec56b956a6baa` of `cloud/rust-v3-release`, SHA-256
`51d526503caf41bf6b70c28969e952d232ec0a11ae47ac4508efe9fa3165ec7e`. It is on `cloud/rust-v3-release-build`. In Wine text was typed, the window was made smaller,
had the same size after two more starts and was closed each time with the button of the system. There a `pdh.dll` said that no counter exists: GPU and disk were left out, and nothing crashed.

The one before has the bars in the color of the project, the wide tip and the title bar of Windows, made from `346771fc` of
`cloud/rust-v3-bars`, SHA-256 `f26e7101335044399c4ce45297f49ae676ce97d033784f3703d5c6d07b8db670`. Its branch `cloud/rust-v3-final-build` was not on GitHub when the release was put together. In Wine a message was typed, the window was
dragged larger, maximized and restored with the buttons of the system, and had the same size after three starts; a second window opened.

Before that came version 3 with the short command menu and the shortcuts in the settings, made from `127207d8` of `cloud/rust-v3-menu`, SHA-256
`96add30fa5727018a32352deed76e6f8174c5d1077b8b056bf8ed611ca1ac1f3`. It is on `cloud/rust-v3-menu-build`. In Wine a message was typed, and keys were typed in the
settings with the file of the web app: its 75 entries stayed, and the new keys worked at once.

The first build of version 3 is made from `087a17b2` of `cloud/rust-v3`, SHA-256 `d32fb30ad2130ac498c3ee8f8e607a09ff9be46db2322d5a01ceb9f9b85f79eb`. It is on
`cloud/rust-v3-build`. In Wine a message was typed, the window was made large and small with its own buttons, and the Update button changed the program to a made-up version 4.
With `--status-port` an update goes back to the old version, because the old program still has that port; nobody uses that option but measuring programs.

Version 2 is made from `b56ec911`, SHA-256 `9d559b5618a91d233f746415b6177cead36436dab1a4b469daa881b5447594f5`. It is on `cloud/rust-v2-build`,
and the ones before that on `cloud/rust-features-build`. `VERSION.txt` there says from which commit. Each was started in Wine, where a message was typed.
