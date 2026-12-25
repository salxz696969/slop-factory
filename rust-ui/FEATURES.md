# Features after the visual overhaul

What `trial/FEATURES-JOB.md` on `cloud/rust-features-job` asks for, and how far it is. Several sessions build it; see "Who builds
what" there. This branch has the points of the group Main, and puts everything together.

| Point | What                                     | State                                                                  |
| ----- | ---------------------------------------- | ---------------------------------------------------------------------- |
| 14    | Heads of the thread groups               | Done                                                                   |
| 2     | One button for usage in the bottom bar   | Done                                                                   |
| 3     | The bottom bar follows the chosen model  | Done                                                                   |
| 10    | A gray for side chats                    | Done                                                                   |
| 7     | Project tabs, "Home"                     | Done                                                                   |
| 8     | The + button                             | Done                                                                   |
| 11    | Alt+C goes back to the main chat         | Pushed here, goes on in the group Chats (test it again with point 6)   |
| 1     | Using a saved reset                      | Pushed here, goes on in the group Accounts                             |
| 16    | Dragging the accounts into order         | **A draft only**, goes on in the group Accounts. See below             |
| 9     | Small windows                            | Not begun. Comes when all groups are merged                            |
| 21    | Quieter grays                            | Next, after the merge of the five groups                               |
| 19    | Zoom like a website                      | After 21                                                               |
| 20    | Copying by selecting, cards for links    | After 19                                                               |
| 5, 15 | The browser in two places                | Postponed by the owner. Nothing of it was built                        |

Points 4, 6, 12, 13, 17 and 18 belong to other groups, and nothing of them was begun here.

## New shortcuts

All of them can be changed in `keybindings.json` and stand in the command palette.

| Keys         | Command            | What                                                                       |
| ------------ | ------------------ | -------------------------------------------------------------------------- |
| Ctrl+R       | `project.existing` | The list of projects. In a page of the browser it still loads the page again |
| Ctrl+O       | `project.folder`   | Open a folder                                                              |
| Ctrl+Shift+W | `project.close`    | Close the project tab in front                                             |
| Alt+C        | `chat.focus`       | The keyboard goes to the message box of the main chat                      |

## Two versions of points 1 and 11

The groups Accounts (`afd8f72a`) and Chats (`ee58af70`) pushed versions of their own minutes before this branch had these points, so both
exist twice. **Only one of each may stay:** the version of the group, with what only this one has (below) taken over where it
is missing. Two answers to `provider.consumeResetCredit`, or two rules for Alt+C, must not get into one program.

## For the group Chats: point 11

- `App::chat_key` and `App::go_to_chat` in `shortcuts.rs`, before anything else in the window hears a key. What was typed before the
  key in the same picture stays where it was typed; the key and what follows wait for the next picture (`Keyboard::waiting`).
- In a page, `want_keys` now says for each key whether the page loses the keyboard with it. Those take it at once, in the handler of
  WebView2, so letters typed before the next picture are not lost. `Keyboard::stays_in_box` keeps a page from taking it back.
- Alt alone opens no menu of the window (`window_procedure` in `webview2.rs`), as long as the window had a page.
- `one_key_goes_back_to_the_main_chat_from_everywhere` in `browser.rs` has 27 places; the floating chat belongs in that list. A comment
  that is being written on a changed line, a program in a terminal that takes all keys and an open answer in words have no test
  of their own yet. The tests with real windows ran in Wine, where a plain window stands for WebView2.

## For the group Accounts: points 1 and 16

- `rust/src/core/reset_credits.rs` reads the resets of Claude and spends one of Claude or Codex; `rust-ui/src/resets.rs` shows them on the
  usage page. An unclear answer is asked again with the same request, kept for each credit. A second click while one runs is
  refused, also from another window or an account with the same sign-in. No real request was ever sent: Claude's service was a stand-in
  in the tests, and with the stand-in of Codex it was clicked through in the window. How Claude's resets look in the window was not seen.
- `rust-ui/src/ranking.rs` is **a draft of point 16 that nothing uses: it is not in `main.rs`, was never compiled, and its tests never
  ran.** It has the groups, the flat list, dragging and Alt with the arrows. Missing: `held`, `placed` and `grips` in `Pages`,
  `has_asked_any` in the test wire, both pages, the order in `shown_accounts`, and taking away the warning in `priority.rs`. Take it or delete it.

## Choices

- **14:** The heads of changed files light up as a whole too. No other head had an arrow that did something else.
- **3:** The sign for Ultracode stays beside the effort, because it changes what a message costs.
- **2:** Without known limits the button says "Usage", so that the page can always be reached.
- **7:** Closing a tab worked only on its words, or at the end of a menu behind an arrow. A middle click on that arrow, where a cross
  stands elsewhere, did nothing. The cross took its place, and the menu opens with a right click.
- **8:** "New window" and "New project" are not in the menu any more, but in the command palette. Ctrl+T and its page stay as they were.
  Without the dialog of Windows, or with a server on another computer, "Open folder" opens the list of folders in the window.
- **1:** The usage page offers "Allow" for the usage access of a Claude account, which is the same as the switch in the settings.

## To try on the laptop

1. Close, move and scroll project tabs with the mouse, also with more tabs than fit.
2. Ctrl+O: the dialog begins beside the folder of the project. Choose a folder that is a project, and a new one. This dialog was not seen here.
3. In a web page, also while typing in a field of it: Alt+C and letters right after it. All must be in the message box. Then Alt alone.
4. The usage page with an account that has saved resets: the number and the date. Using one spends it for real.

## Programs

On `cloud/rust-features-build`. `VERSION.txt` there says from which commit. Each was started in Wine, where a message was typed.
