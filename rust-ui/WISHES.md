# The owner's wishes in the Rust only version

All commits of `main` from `b125c624` (23 December) to `13337f58` (25 December), compared with this window on 25 December. Later
wishes replace earlier ones, so what counts is how `main` behaves now.

- **in**: it was there already. **repaired now**: missing or different before, and done in `cloud/rust-full-wishes`.
- **seen**: tried here in the running window, for most of them beside today's app with the same made-up data. **test**: an automatic
  test shows it. **read**: only the code was compared. Real Windows, real agents and real web pages were not there.

## The window and its tabs

| Commit                 | Wish                                                                                                                                          | State                                                            | How                                                |
| ---------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------- | -------------------------------------------------- |
| `2c969fe4`             | The X of a view and of a terminal stands at the right, always visible, a little dimmer until the mouse is on it; a long name is cut before it | repaired now                                                     | seen, test                                         |
| `f63fc30b`, `043cde7c` | Projects as tabs, the bar in the color of the project, each window with its own projects                                                      | in                                                               | seen; more windows: read                           |
| `043cde7c`             | The number of threads that need you stands in the title of the window                                                                         | repaired now                                                     | seen                                               |
| `58174267`             | "My laptop" is always the first tab, and its agents know that they may work anywhere                                                          | in                                                               | seen; what agents are told: read                   |
| `98735095`             | Ctrl+T opens a new tab that asks for its project (it opened "Add project")                                                                    | repaired now                                                     | seen, test                                         |
| `f63fc30b`             | "Close other tabs" in the menu of a tab                                                                                                       | repaired now                                                     | the function by a test, the line in the menu: read |
| `d7e6c556`             | A new window asks which project it is for, now in the words of today                                                                          | repaired now                                                     | the same page as for a new tab, seen there         |
| `55fa654a`             | Ctrl+Shift+N is only for a new window                                                                                                         | in                                                               | read                                               |
| `26c4a128`             | An everyday copy and a Dev copy                                                                                                               | in: `--data-dir` and `--port`; there is no mark "Dev" in the bar | read                                               |

## Threads

| Commit                             | Wish                                                                                                                  | State        | How                |
| ---------------------------------- | --------------------------------------------------------------------------------------------------------------------- | ------------ | ------------------ |
| `a75dba15`, `eaa64d81`             | The groups Recently done, Needs my input, Working and Archive                                                         | in           | seen               |
| `ce797a4d`, `a6f98b7f`, `feddf65c` | Each group in its color, the open one brighter, hover in the same color                                               | in           | seen               |
| `13337f58`                         | Archive is gray, and closed at each start                                                                             | repaired now | seen, test         |
| `a2e139cb`                         | Ctrl+Shift+S moves the open thread to Archive, Ctrl+Z brings it back                                                  | in           | seen; Ctrl+Z: test |
| `cf975afc`                         | The same in the menu of a thread. "Take out of Archive" was called differently, and "Mark unread" was there too often | repaired now | read               |
| `4d3dfebd`                         | Ctrl+Tab shows the threads, the last visited first                                                                    | in           | test               |
| `9c8a166a`                         | A new thread starts in the project of the open tab                                                                    | in           | seen               |

## The message box and the conversation

| Commit                                                     | Wish                                                                                                             | State                                                     | How                        |
| ---------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------- | -------------------------- |
| `d5672aaf`, `cc85a868`, `72e7e669`                         | The round blue button to send                                                                                    | in                                                        | seen                       |
| `276be6fc`, `dc25fd80`                                     | The blue button to stop, and your messages in blue                                                               | in                                                        | seen                       |
| `dc25fd80`                                                 | A thought with a clock. Opened, it says "Thought", hangs on a thin line and ends with "Done" (it was a gray box) | repaired now                                              | seen                       |
| `06072454`                                                 | The cursor in the message box goes on blinking (it stopped after 10 seconds)                                     | repaired now                                              | seen                       |
| `67f66923`, `88565cfc`, `cbc8981f`, `56fea8f1`, `9bbf8bcf` | The circle for the context before the model, with a white number                                                 | in                                                        | seen                       |
| `56fea8f1`                                                 | A white microphone                                                                                               | **missing**: the Rust server cannot turn speech into text | seen                       |
| `91fc9fbb`                                                 | Commands with `!`                                                                                                | in                                                        | seen by an earlier session |

## The bar at the bottom, limits and accounts

| Commit                 | Wish                                                                                                                                                                          | State                                             | How                                                                           |
| ---------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------- | ----------------------------------------------------------------------------- |
| `67f66923`             | Memory, processor and the circles of the plan                                                                                                                                 | in; what a circle means now shows under the mouse | seen                                                                          |
| `51c1f5aa`             | A click on RAM lists what uses the memory, with icons, colors and bars. It was missing in the window and in the server                                                        | repaired now                                      | seen with programs of Linux, test. **How Windows is asked was only compiled** |
| `9bbf8bcf`             | The name of the account with its mail address                                                                                                                                 | repaired now                                      | seen                                                                          |
| `1e15a95c`             | The page Usage with the 5-hour and the weekly limit; it now also says why an account shows none                                                                               | repaired now                                      | seen                                                                          |
| `19c3135f`, `2b54bb75` | A chat goes on with the next account of the list when one has nothing left, and leaves one with 5% left after its answer; new chats skip those. The Rust server did not do it | repaired now                                      | tests, also with the server and two stand-in accounts                         |
|                        | "Resume at reset" really goes on after the reset. Found on the way; the button was there and did nothing                                                                      | repaired now                                      | test with the server and a stand-in                                           |
| `447b2b09`, `89129b00` | One page of settings                                                                                                                                                          | in                                                | seen                                                                          |

## Accounts: checked only, another session does them

| Commit     | Wish                                                                                                                                                                                     | State                                                                   | How                                         |
| ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------- | ------------------------------------------- |
| `09c4e8c1` | Each added Claude account has its own folder for the sign-in, and mail addresses are always shown                                                                                        | in, by the other session (`new_account.rs`, `signin.rs`, `accounts.rs`) | addresses seen; folders: read, and its test |
| `d58d2fda` | The same for Codex                                                                                                                                                                       | in, by the other session (`new_account.rs`, `shadow_home.rs`)           | read, and its test                          |
|            | **Left for that session:** `priority.rs` still says "The server in this program keeps this order, but does not move chats by it yet." That is not true any more, and the sentence can go | wrong words                                                             | read                                        |

## Views beside the chat

| Commit                             | Wish                                                                                                                         | State                                                                                                   | How                                 |
| ---------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- | ----------------------------------- |
| `88f5320b`                         | Files, the terminal at the bottom, changes                                                                                   | in                                                                                                      | seen                                |
| `88f5320b`                         | The browser                                                                                                                  | in                                                                                                      | by an earlier session on the laptop |
| `88f5320b`                         | Pull requests                                                                                                                | **missing**: neither the window nor the Rust server has any part of them. It is large, and needs GitHub | read                                |
| `43cbce35`                         | A click on a web link opens it in the browser panel, with Ctrl, Shift or Alt in the browser outside (it always went outside) | repaired now                                                                                            | test; a real page needs Windows     |
| `5c5dc86d`, `ee875935`             | The browser without recording and drawing on pages                                                                           | in                                                                                                      | read                                |
| `c6ecd2a8`, `7d4b882d`             | The view in the middle, the chat at the right, Alt+0 to Alt+4 and Ctrl+Alt+arrows                                            | in                                                                                                      | seen; Ctrl+Alt+arrows: read         |
| `003c1c29`, `ec54f41b`, `48520c70` | Those keys also work inside a page, and typing does not land in the chat while a page starts                                 | in                                                                                                      | test                                |

## Commands, ideas and activity

| Commit                             | Wish                                                                           | State        | How        |
| ---------------------------------- | ------------------------------------------------------------------------------ | ------------ | ---------- |
| `de2778af`                         | Ctrl+Shift+P opens the commands. Ctrl+K did too, and is gone as in today's app | repaired now | seen, test |
| `fb3c37d8`, `b67d48ae`, `3a5287cb` | Alt+N for an idea, and the page Activity (its times now read 8:09, not 08:09)  | in           | seen       |
| `520e73b4`                         | The open panel counts before a thread is sent                                  | in           | read       |

## Things that had to go

| Commit                                                                                         | Wish                                                                            | State                          | How                                        |
| ---------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- | ------------------------------ | ------------------------------------------ |
| `201dd0ff`, `9f7e0001`, `bc8ed1be`, `db86b878`                                                 | Features, pages and shortcuts that the owner does not use                       | in: they were never built here | seen in the menus and the list of commands |
| `b125c624`, `b6ac0d63`                                                                         | The dark look, and no light one. Some small motions of the web app are not here | in                             | seen                                       |
| `831af9e8`, `5c660351`, `08b3c1d0`, `e6199002`, `d9deea39`, `b7d4f1f8`, `dc83f7f6`, `3d35ecc1` | Cleaning up, notes, settings of the repo, and one change that was taken back    | nothing to do here             | read                                       |

## Small differences that stay

- Today's app writes the project and the thread in the title of the window. Here it says "Slop Factory", with the number.
- Today's app puts a thought into the group "Ran 1 command and changed 1 file". Here it stands above that group.
- "Copy file path" is missing in the menus. No wish asked for it.
