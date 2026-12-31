# Slop Factory, written only in Rust

One program with a real window for Mac, Windows and Linux. There is no Electron or Node inside, and the Rust server of `../rust` runs in
the same program. The browser tab uses the WebView2 of Windows or the WebKit of macOS, which starts with the first page. How to
install it: [install.md](../docs/user/install.md). What it can do: [the help](../docs/user/README.md).

## Trying it beside your own

It keeps its data in `~/.slop-factory-rust-full`. To try something, give it another place and port:

```sh
cargo run --release -- --data-dir /tmp/slop/userdata --state-dir /tmp/slop/window --port 14093
```

`slop-factory import <from> <to>` copies a data folder; the original is only read, and may be in use. The app refuses every folder
named `.t3`, and one that another program has open. It uses the real agents of the computer, with their accounts.

`--status-port <number>`, with `--status-key <text>` for the session, tells a measuring program on the same computer what the window shows; see NOTES.md.

`--server http://127.0.0.1:13773` shows the threads of a server that runs already; the window then asks for
its pairing link. `--state-dir` and `--size <width>x<height>` are for tests.

## Making the programs

| System  | Command                                                      | Where it puts it                   |
| ------- | ------------------------------------------------------------ | ---------------------------------- |
| Mac     | `mac/package.sh --install`, or `--pack` for both processors  | `~/Applications`, or `target/mac`  |
| Linux   | `linux/package.sh`, then `linux/try.sh <file.tar.gz>`        | `target/linux`                     |
| Windows | the job "Program" in `.github/workflows/build.yml`           | the files of the run               |

The app has no certificate of Apple or Microsoft. Linux needs `pkg-config libfontconfig1-dev libxkbcommon-dev libwayland-dev` to build.

On a Mac, Command does what Ctrl does on Windows. Live talk and "read aloud" use [Pocket TTS](https://github.com/kyutai-labs/pocket-tts)
when `~/.local/bin/pocket-tts` is there, and otherwise the voice of the system. Linux has no browser tab, no voice typing, and no agents
that use the screen.

## What to look at there, because it could not be tried in the cloud

- The text size of 120 percent next to the web app, also after changing it while the window is open.
- Emoji in color, the logo in the taskbar and in Explorer, and Khmer text.
- Several windows: closing the first one while another is open, and on two screens with different scaling.
- That nothing typed gets lost: a draft with a pasted picture, then end the program in the Task Manager and start it again;
  a changed file, then another thread; two windows with different drafts, then close one.
- After an update the window should still be signed in, and `window.json` must show `windows:` instead of the session.
- A click on RAM in the bottom bar: it lists the programs of Windows, which was never tried on Windows.
- A click on a web link in a reply: the page opens beside the chat.
- The real Claude and Codex. In the cloud only stand-ins answered.
- Signing in and out in the settings. It changes the real sign-in of that account, also for today's app and the terminal.
- A terminal (Ctrl+J). Wine has no PowerShell, so on Windows only the opening of the panel was seen.
- Memory and speed next to the web version, with the same threads: Task Manager, column "Memory (private working set)".
- Text on the real screen, at its scaling, next to the web version.
- Dragging a file from Explorer onto the window. Choosing and pasting files worked in Wine.

## What works, and how it was tried

By keyboard and mouse with a look at the pictures, against the TypeScript server and against the Rust server:
tabs and the four groups; conversations with live replies, tool calls, Markdown, code, pictures and older
messages; sending, stopping, queueing, model, effort and access; approvals and questions, also after a
restart; new thread, also in a worktree; rename, archive, delete, fork; files and pictures with a message;
lists after `@` and `/`; commands with `!`; terminal; files, PDF and changes with branches and commits; find;
Ctrl+Shift+P; Alt+Shift+N; activity and ideas; accounts in the settings; limits; adding and removing projects; a server
that goes away and comes back; import of a copy.

Under Wine the published program was started, typed in, copied and pasted in, and opened its file picker.

New on 25 December: the text size of Windows; the turn map; answering one reply; search in the list and in all
messages (Ctrl+Shift+P); several windows (Ctrl+Shift+N); side chats (`/side`); changes side by side with comments on
their lines; changing and saving text files; the color of a project. "Edit from here" was tried with both
servers, with pictures, over several turns, and with "Revert files too" in a worktree.

Later that night: icons of projects and files, emoji in color, the logo, terminals side by side, the branch of a new
thread, wrapped lines in changes, keys from `keybindings.json`, links to threads, and Ctrl+Enter as in the web app.
All of it was tried on Linux. The program from `20f8dc9e` was only started, typed in and given an import under Wine.

## What is missing

See "Known differences" in [NOTES.md](NOTES.md). [WISHES.md](WISHES.md) lists the wishes of the owner one by one. The Rust server has its own list of missing parts in [its README](../rust/README.md).

## Numbers

Linux in the cloud, release build, own memory of the program with its server, without the graphics driver's
code and the database file, which the system can take back:

| Moment                              | Own memory |
| ----------------------------------- | ---------- |
| After start, 35 threads             | 46 MB      |
| With a thread of 60 long turns open | 58 MB      |

Doing nothing for 15 seconds took 0.17 seconds of one processor core. Not compared with the web version:
that is only fair on the laptop.
