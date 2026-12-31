# The look and motion of the Rust window

Work on `trial/LOOK-JOB.md`: the window should look and move like the web app in Electron. This file says what is the same now,
what is not and why, the numbers, and what the laptop must check.

## State

Done on 25 December 2026, except for what stands under "Still different". Program: `cloud/rust-look-build`, made from `8b28ad20`. The one before it on that
branch (`f23f6661`) has the motion and brighter text without ClearType. How it works and how to carry it to a newer egui: "Motion" and "ClearType" in
[NOTES.md](NOTES.md).

## Motion

Times and curves were read from `apps/web`, and the running web app was asked with `document.getAnimations()` what it plays for each action.
The window was filmed at 60 pictures a second for the menu, the command palette and a thread that goes to Archive.

| What                                             | How                                                                      |
| ------------------------------------------------ | ------------------------------------------------------------------------ |
| Menus, lists, dialogs, palette, card of a thread | 250 ms from 97% and invisible, 150 ms to 99%; the dark behind in 200 ms  |
| Hints                                            | 100 ms, only see-through                                                 |
| Notices, cards of a clone                        | 500 ms from the right, and back                                          |
| Rows of the thread list                          | 150 ms: slide, or fade when they come, go, or pass "Working"             |
| A reply                                          | Word by word: 1.5 s for a usual one, at most 3 s; a word fades in 120 ms |
| Rows of a conversation, folds, details           | 150 ms; the page glides when it follows the end                          |
| A place that is near, and one that is far        | 180 ms, or there at once and a fade of 100 ms                            |
| Another thread, a view beside the chat           | 100 ms from one to the other                                             |
| The message box                                  | 130 ms, more than half of it in the first picture                        |
| What stands on the box, files, waiting messages  | 150 ms, up from behind the box or by 4 points                            |
| Send, stop and go on                             | The circle stays, its sign goes over in 150 ms                           |
| Words and icons under the mouse                  | 150 or 200 ms, as the component says                                     |
| Switches, arrows that turn, turn map, buttons    | 100 to 200 ms; a button that is held is 3% smaller                       |
| A question that folds                            | 150 ms                                                                   |

- **The thread list, the width of a view beside the chat and the terminal jump.** They do so in the web app too: its
  setting `panelAnimationDurationMs` is 0 unless somebody changes it, and no motion was seen when they opened. What is in a view fades in.
- The conversation and the message box move more than in the web app, because the owner asked for it (group Motion, [FEATURES.md](FEATURES.md)).
- What closed is drawn from its last picture. It takes no click and no key.
- Over a web page of the browser nothing moves, because a hole in the page would show no page behind a half transparent menu.
- "Animation effects" of Windows switched off means no motion.

## Text

`src/specimen.rs` draws the lines of `trial/look/specimen.html` with our fonts and compares each with Chrome's picture. Without the lines in Consolas,
a font that the cloud does not have.

|                             | Mean difference of a pixel | Light, Chrome is 1 |
| --------------------------- | -------------------------- | ------------------ |
| Before (`Gamma(0.8)`)       | 8.19                       | 0.88               |
| The best that egui has      | 7.35                       | 0.99               |
| ClearType, as in `patched/` | 2.46                       | 1.00               |

Icons are thinner than before, like the drawings of the web app, and have no colored edges.

## Also the same now

- What is behind a dialog is blurred. The graphics card does it once when the dialog opens, from a picture a quarter as wide and high (about 0.3 MB).
- Scroll bars: 6 wide and always there. The conversation goes on below the message box and fades below the heading.
- A thought stands with the tool calls around it, and shows its whole text in one line.
- The lists after `@` and `/`: no icons at commands, and the next row looks out below. The list of files is as high as the command palette.
- The mark of OpenAI beside a model is gray, the arrow of the empty box too, and the box has no light line around it.
- The tree of the changed files (7) and the button that wraps long lines of code (12) of [DIFFERENCES-MEDIUM.md](DIFFERENCES-MEDIUM.md).

Compared side by side at 1440 x 900: list, thread, tool calls, question, live reply, message box with its lists, model picker, palette, menus, idea box,
new thread, files, changes, terminal, settings, Usage, Activity. A live reply also at 1000 x 700. The window also at 120%.

## Still different

- The colors, the keys and Sloppy, voice and pull requests: on purpose.
- `/clear` (11): the Rust server cannot start a fresh session in a thread yet. `/secret` and `/usage-limits` are missing too.
- Drawing on a picture (18).
- A long word with a hyphen in it goes to the next line as a whole, and Chrome breaks it after the hyphen.
- The blurred picture behind a dialog stands still while a reply grows behind it.
- Chrome draws text with gray edges on some surfaces that are see-through. Here all text has ClearType.
- Not compared side by side in this round: approvals, notices, the find bar, the window to add a project.

## The bars have the color of the project

Since the themes ("Themes" in [NOTES.md](NOTES.md)) this is the choice "Project color" under Look, off at first, with paler shares that stay readable in
every theme (`Shades` in `bar.rs`). Before them it was always so, with these shares of the color of the project on the black of the window:

| Part                                     | Share | Home and a new tab |
| ---------------------------------------- | ----- | ------------------ |
| Strip with the project tabs              | 24%   | black, as before   |
| Second bar, 52 high                      | 16%   | `#222226`          |
| Its line                                 | 35%   | `#38383d`          |
| Bottom bar, as in version 2 again        | none  | black, as before   |
| Open tab of a view, as that of a project | 45%   | `#45454b`          |
| Button that is on                        | 32%   | `#3a3a3f`          |

The tip above the message box is exactly as wide as the box, with its cross at the right end. Since version 4.0 it looks like a menu: `#141417`, a thin light line,
corners of 12, a blue bulb and the keys as caps. Before that it was the navy pill of Duke AI, which the owner found strange here.

## Numbers

Linux in the cloud, optimized, with a renderer that runs on the processor, the same data and the same steps. **Windows has other numbers.**

|                                              | Before     | Now        |
| -------------------------------------------- | ---------- | ---------- |
| `slop-factory.exe`                           | 41,073,152 | 41,214,464 |
| Private memory at rest, two threads open     | 86.1 MB    | 90.6 MB    |
| The same after scrolling a long thread       | 88.5 MB    | 93.2 MB    |
| Processor at rest, 60 seconds                | 10.6%      | 12.5%      |
| Requests to the screen in 25 seconds at rest | 1,051      | 1,052      |
| Processor time for 400 steps of the wheel    | 17.8 s     | 18.7 s     |

The processor at rest differs from run to run (8.1% before and 7.8% with ClearType in an earlier, quieter run of 30 seconds), and the requests to the screen
show that nothing is drawn more often. The time of a single picture was not measured, only the processor time while scrolling.

### The motion of the conversation

A thread of 2,000 rows with the message box, 1000 x 800, optimized, without the graphics card: `cargo test --release -- --ignored --nocapture pictures_take`.
Before means `98dafe1d`, where each of these was one picture.

| What moves               | Pictures now | Each now | Slowest now | Before |
| ------------------------ | ------------ | -------- | ----------- | ------ |
| A fold of 100 rows opens | 16           | 1.0 ms   | 2.1 ms      | 1.3 ms |
| It closes                | 12           | 0.8 ms   | 1.1 ms      | 0.6 ms |
| A reply of 1,600         | 100          | 0.8 ms   | 3.5 ms      | 3.0 ms |
| A reply of 20,000        | 188          | 0.8 ms   | 3.0 ms      | 1.7 ms |
| The box grows by 4 lines | 12           | 0.8 ms   | 1.1 ms      | 0.6 ms |
| Nothing                  | 1            | 0.7 ms   |             | 0.5 ms |

The program at rest with a thread open for 25 seconds took 0.37 s of the processor (before: 0.43 s) and 49 MB (before: 49 MB).
In the window a reply of 1,600 letters after a tool call changed the screen twice before, and now in about 80 pictures in a row.

## What the laptop must check

1. Text beside Chrome: the same sentence in both. Also code in Consolas, and text in menus and on the blue messages.
2. ClearType off in Windows (`cttune`), then a new start: gray edges, and nothing else changes.
3. Menus, palette, settings, idea box: smooth at the speed of the screen, and typing right after the key loses no letter.
4. "Animation effects" off in the settings of Windows: everything jumps within five seconds.
5. A dialog over a page of the browser, and a menu over it: no flash, no wrong place.
6. A second window on a screen with another scaling: text, blur and motion.
7. Memory and processor at rest, minimized too, against the program from `cloud/rust-full-build`.

8. The chat at the speed of the screen: send a message that uses tools, open and close "Worked for …" quickly, scroll up while a reply is
   written, change between two long threads, type five lines and send them.

Seen in Wine only: the program starts, asks Windows for ClearType and draws it, and blurs behind the palette.
