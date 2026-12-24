# Notes of the Rust only version

Job: `trial/RUST-FULL-JOB.md`. These notes are for the next session that goes on from here.

## The toolkit: egui 0.38 with OpenGL

Chosen on 24 December 2026 after a small test program with 100,000 lines in six scripts:

- Khmer, Devanagari and Thai are joined and stacked correctly, Arabic is joined and in order inside a
  phrase, Chinese, Japanese, Korean and emoji show. egui shapes with HarfRust since version 0.38 and
  takes missing letters from the fonts of the system. **It has no full right-to-left layout.**
- Long lists draw only what is visible. Text can be selected across several labels. Input methods work
  through winit.
- 49 MB of private memory on Linux with a software renderer, one program of 8 MB (13 MB for Windows).
- It builds for Windows from here with mingw-w64.
- Everything is drawn at places we choose, so the measured positions of the web app can be used as they are.

Looked at and not taken: iced (no selection across texts), GPUI and Slint (heavier, GPUI needs the
Microsoft shader compiler, Slint has its own license), own drawing with winit and Parley (lightest, but
selection, input fields, menus and scrolling would all have to be written first).

## Where things are

| File         | What                                                                        |
| ------------ | --------------------------------------------------------------------------- |
| `client.rs`  | The WebSocket protocol on a thread of its own, signing in, connecting again |
| `model.rs`   | Projects, threads and the open conversation; which group a thread is in     |
| `app.rs`     | State of the window, what is asked for and what happens with the answers    |
| `bar.rs`     | Project tabs, heading, bottom strip, menu lines                             |
| `sidebar.rs` | The four groups                                                             |
| `theme.rs`   | Colors, fonts, icons, text styles                                           |
| `stored.rs`  | What the window remembers: tabs, drafts, sign-in                            |

Fonts: Inter (from the package the web app uses) and the font of Lucide icons, both made into `.ttf`.

## How the look was made

Positions, sizes and colors were read out of the running web app at 1440 x 900 with
`getBoundingClientRect` and `getComputedStyle`, not guessed from the class names. Do the same for each
new screen, then put both screenshots side by side.

## Trying agents in the cloud: only through `tools/clean-room.sh`

Start every server for a test with `rust-ui/tools/clean-room.sh <work folder> <command>`. A changed
PATH is not enough, because the servers ask a login shell for it.

**This went wrong once:** on 24 December, 17:26 UTC, the TypeScript server was started with only a changed
PATH, and two test messages ("approve this") were answered by the real Claude with the access of the
sandbox. The other tries ended at the start of the program. The server was stopped and its test data
deleted. The tool above was written after that; it refuses to start when it finds a real agent.

## Done

- 24 December: the window with tabs, groups, heading and bottom strip, live from the TypeScript server.

## Next

The order of the job: conversation, message box, approvals and questions, thread actions, and so on.
