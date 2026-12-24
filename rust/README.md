# The server, written again in Rust

This folder holds the server of Slop Factory in Rust. The screens are the same web app as always; only the program behind them is different. The goal is to see how much memory, processor time, start-up time and disk space the other language saves. It is a trial: nothing outside this folder uses it, and deleting the folder removes it.

**Use it only on a copy of your data.** It refuses to write in a folder named `.t3`.

## How to start it

You need the program: `slop-factory-server.exe` from the branch `cloud/rust-build`, or make it yourself with `cargo build --release` in this folder.

1. Make a copy of your data. The original is only read, and may be in use:

   ```
   slop-factory-server import %USERPROFILE%\.t3\dev %USERPROFILE%\.slop-factory-rust\userdata
   ```

   The first folder is the one that holds `statev2.sqlite` and `settings.json`.

2. Start the server, and tell it where the web app comes from:

   ```
   slop-factory-server --port 14773 --web-origin http://127.0.0.1:5743
   ```

3. In a second window, start the web app from the top folder of the repo and send it to this server:

   ```
   cd apps\web
   set PORT=5743
   set T3CODE_PORT=14773
   set T3CODE_SINGLE_ORIGIN_DEV=1
   set HOST=127.0.0.1
   vp dev
   ```

4. Open the pairing link that the server printed. It works once and for five minutes; `slop-factory-server pair` prints a new one.

Stop the server with Ctrl+C. It uses your real Claude and Codex, with your accounts and in your real project folders. Threads that you make here stay in the copy.

## What works

"Tried" means: in the real web app, in a browser, with a look at the screen. Claude and Codex were **stand-ins**: small programs that speak the same language as the real ones. The real ones were never used, because nobody is signed in on the computer where this was made.

|     | What                                 | State   | How it was tested                                                                                                                                                                                                                                                |
| --- | ------------------------------------ | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | Start and sign in                    | works   | Tried. The link, the session after a restart, the list of signed-in devices, making and taking back a link                                                                                                                                                       |
| 2   | Projects and threads                 | works   | Tried: the four groups, a new project, "My laptop". Removing a project was tested without the screen                                                                                                                                                             |
| 3   | A long thread and its older messages | works   | Tried earlier with 400 turns; the answers were compared with the original                                                                                                                                                                                        |
| 4   | Claude                               | partly  | Tried, and 16 conversations were compared with what the original stores. Missing: helper agents of Claude shown apart, and tools of this app for Claude                                                                                                          |
| 5   | Codex                                | partly  | The same, with 16 conversations. Missing: tools of this app for Codex, the "shadow home" setting                                                                                                                                                                 |
| 6   | Stop, queue and steer                | works   | Tried: stop, send while it works, two messages in the queue                                                                                                                                                                                                      |
| 7   | Approvals, questions, access modes   | partly  | Tried: approve, decline with words, a question, "Supervised". A question can also be answered after a restart. Missing: files with an answer                                                                                                                     |
| 8   | Thread actions                       | partly  | Tried: rename, new title, pin, unread, archive, bring back, delete. Finished threads go to the Archive after a week. Also: fork a thread, a side chat and adding it to the chat, Ctrl+F in a thread. Missing: groups and tags, moving a thread to another folder |
| 9   | Images and files                     | works   | By the session that made it, compared with the original                                                                                                                                                                                                          |
| 10  | Terminal                             | works   | By the session that made it. **Not tried in a real Windows console**                                                                                                                                                                                             |
| 11  | Files and changes                    | partly  | By the session that made it: code, Markdown, images, PDF, uncommitted changes, commits, one turn. Missing: "Open in editor", folders that hold several repositories                                                                                              |
| 12  | Settings                             | partly  | Tried: an account on and off, its name, variables. Models and shortcuts are read and kept. Missing: signing in and out, installing an agent, adding a Codex account through ChatGPT, spreading work by "Account priority", the numbers under "Usage limits"      |
| 13  | Restart                              | works   | Tried with the window open. Also killed during a reply, with Claude and Codex: the thread goes on by itself, waiting messages stay, and no agent is left behind. The same on Windows, in Wine                                                                    |
| 14  | Activity log and idea box            | works   | Tried: Alt+N, the page Activity. The files are the same as those of the original                                                                                                                                                                                 |
| 15  | In-app browser                       | missing | Opening a page says that this server cannot do it yet                                                                                                                                                                                                            |

The program for Windows was started in Wine (a layer that runs Windows programs on Linux) with stand-ins that were installed as npm does it, as `.cmd` files in a folder with a space in its name. Import, a conversation with both agents, special characters, approve, stop, an agent that dies, and a killed server all worked. That found two mistakes that only happen on Windows; both are fixed. It is still not the same as a real Windows.

## The numbers

NUMBERS

## What is not as safe as the original

- **It is new.** The original has thousands of tests and many users. This has about 115 tests and a few days.
- **Never tried with the real Claude and Codex.** A detail of their language that the stand-ins do not know can go wrong. Start with a project that you can lose, or with Git.
- **Updates of the database.** It knows one version of the database (179) and refuses any other. It cannot bring an older or newer one to that version, so after an update of Slop Factory you need a new program and a new copy.
- **A server that an agent started,** such as `npm run dev`, ends when that agent has been idle for two minutes, unless the agent told that it is still running. The original looks for open ports first.
- **The computer can fall asleep** while an agent works. The original prevents that.
- **Two programs in one folder:** each server keeps others out of its data folder, but both can work in the same project folder. Do not let an agent of each work in the same project at the same time.
- **Secrets from a password manager** (such as 1Password) in the variables of an account are not read. Other secret values are, and they never go to the window.

As safe as the original, and tested: it listens only on this computer, it checks the session, its rights and the web page on every request, it prints no messages, typed text or secrets, and it stores a step and its result together or not at all.

## Everything that is still missing

Missing parts make a program look lighter than it is, so this list is complete as far as known. `trial/MISSING.md` has it for each single method, with what the app shows instead.

**What you may notice**

- The in-app browser, and links that open in it.
- Pull requests: the panel, the list, comments, checks, making one, starting a thread from one.
- Commit, push and pull with a button, and commit messages written by a model. Removing the folder of a worktree after its thread is deleted.
- Moving a thread to another folder or making a project from it, groups and tags. A fork or side chat works, but its agent reads what was said before as text instead of taking over the conversation, which costs some more tokens.
- Going back to an earlier point of a thread. The snapshots for it are taken.
- Tools of this app for the agents: starting other threads, looking at the browser, reading projects. Two of them work, but the agents are not told about them yet. The MCP servers in the settings of this app are not given to the agents either; those in the agents' own settings work as always.
- Helper agents shown apart, and stopping one of them.
- Suggested next messages, summarizing a long conversation by itself, "Account priority", usage limits, and waiting for a limit to end.
- Signing in and out of an account, installing or updating an agent, `/feedback`.
- Speech, also reading aloud.
- Scheduled tasks and workflows.
- Cloning a repository, publishing one, "Open in editor".

**What others may need**

- All agents except Claude and Codex, such as Cursor, OpenCode or Grok. An account of theirs says that this server cannot run it.
- The phone app was never tried. Remote access, T3 Connect, other computers and guests are not there, on purpose: this server talks only to this computer.
- Issues, devices, widgets, themes from the server.
- Bringing old databases up to date, cleaning up old data, updating itself, its own diagnostics.
- The desktop app does not know this server. It is used in a browser.

## Checks

`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and `cargo build --release --target x86_64-pc-windows-gnu`. `NOTES.md` explains the code and `standins/` holds the programs that stand in for Claude and Codex.
