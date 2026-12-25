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

|     | What                                 | State   | How it was tested                                                                                                                                                                                                                                                                                       |
| --- | ------------------------------------ | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | Start and sign in                    | works   | Tried. The link, the session after a restart, the list of signed-in devices, making and taking back a link. A session that is taken away ends at once                                                                                                                                                   |
| 2   | Projects and threads                 | works   | Tried: the four groups, a new project from a folder, "My laptop". Removing a project was tested without the screen                                                                                                                                                                                      |
| 3   | A long thread and its older messages | works   | Tried with a thread of 400 turns: opened through the search, scrolled back, and a new message sent in it                                                                                                                                                                                                |
| 4   | Claude                               | partly  | Tried, and 16 conversations were compared with what the original stores. Missing: helper agents of Claude shown apart                                                                                                                                                                                   |
| 5   | Codex                                | partly  | The same, with 16 conversations, and accounts with only a sign-in of their own ("shadow home")                                                                                                                                                                                                          |
| 6   | Stop, queue and steer                | works   | Tried: stop, send while it works, two messages in the queue. A message that the agent did not read comes next, or the thread says after a stop that it was dropped. Commands that Codex left running end with a stop                                                                                    |
| 7   | Approvals, questions, access modes   | works   | Tried: approve, decline with words, a question, "Supervised". Files with an answer, a question after a restart, and calls that Claude holds back with full access were tested without the screen                                                                                                        |
| 8   | Thread actions                       | partly  | Tried: rename, new title, pin, unread, archive, bring back, delete, Ctrl+F in a thread, and "Edit from here" with and without the files. Finished threads go to the Archive after a week. Fork and side chat by the session that made them. Missing: groups and tags, moving a thread to another folder |
| 9   | Images and files                     | works   | Tried: a picture and a text file with a message                                                                                                                                                                                                                                                         |
| 10  | Terminal                             | works   | Tried: open, type, output. **Not tried in a real Windows console**                                                                                                                                                                                                                                      |
| 11  | Files and changes                    | partly  | Tried: code, Markdown, a picture, finding a file, searching in files, a PDF, uncommitted changes, the last turn, one commit, and a new thread in a worktree of its own. Missing: "Open in editor", worktrees of several repositories (the app says so)                                                  |
| 12  | Settings                             | partly  | Tried: an account on and off, its name, variables, and that they stay after a restart. Models and shortcuts are read and kept. Signing in and out was tested without the screen. Missing: installing an agent, adding a Codex account through ChatGPT, spreading work by "Account priority"             |
| 13  | Restart                              | works   | Tried with the window open and the server killed during a reply: the thread goes on by itself, waiting messages stay, and no agent is left behind                                                                                                                                                       |
| 14  | Activity log and idea box            | works   | Tried: Alt+N, the page Activity. The files are the same as those of the original                                                                                                                                                                                                                        |
| 15  | In-app browser                       | missing | In a browser the app itself says that this needs the desktop app, with every server. The desktop app does not know this server                                                                                                                                                                          |

The program for Windows was started in Wine (a layer that runs Windows programs on Linux) with stand-ins that were installed as npm does it, as `.cmd` files in a folder with a space in its name. Import, a conversation with both agents, special characters and stop worked in the newest version, and "My laptop" is recognised, also after an import. Approve, an agent that dies and a killed server worked in an earlier one. It is still not the same as a real Windows.

Another agent reviewed this server and found 81 mistakes. `trial/REVIEW.md` says for each what came of it: all but one, worktrees of several repositories, are fixed. `standins/check.mjs` tries the important ones on a running server.

## The numbers

Both servers did the same steps on the same data (303 threads, one of 400 turns), with the same stand-in agents, on one Linux computer (4 cores, 16 GB). Five runs each; this is the middle result. "Original, less" has everything turned off that a setting can turn off and that Rust does not have.

|                                                      | Original         | Original, less | Rust   |
| ---------------------------------------------------- | ---------------- | -------------- | ------ |
| Start until the list of threads is there             | 1,408 ms         | 1,495 ms       | 35 ms  |
| Memory, doing nothing                                | 276 MB           | 275 MB         | 7 MB   |
| Memory, 1 reply coming in                            | 408 MB           | 402 MB         | 86 MB  |
| Memory, 10 replies coming in                         | 354 MB           | 354 MB         | 96 MB  |
| Memory, a terminal that prints 25,000 lines a second | 380 MB           | 383 MB         | 98 MB  |
| Processor, doing nothing                             | 0.3% of a core   | 0.3%           | 0.0%   |
| Processor, 1 reply                                   | 10%              | 10%            | 1%     |
| Processor, 10 replies                                | 25%              | 27%            | 8%     |
| Processor, that terminal                             | 16%              | 19%            | 3%     |
| Opening the long thread                              | 23 ms            | 21 ms          | 6 ms   |
| All of the long thread                               | 268 ms           | 265 ms         | 83 ms  |
| First message, until the answer                      | 331 ms           | 312 ms         | 98 ms  |
| Next message, until the last word                    | 141 ms           | 133 ms         | 72 ms  |
| Written to disk for one message                      | 2.4 MB           | 2.4 MB         | 2.7 MB |
| Size on disk                                         | 221 MB with Node | the same       | 13 MB  |

How to read them:

- **It is not a fair fight.** The original does more, see "Everything that is still missing". The settings turn off only a part of that, and it stays in memory. How much of the difference comes from the language and how much from missing parts was not measured.
- **Agents and shells are not in the numbers.** They are the same programs with both servers. The real Claude and Codex need far more memory than a server, so the whole computer gains less than this table says.
- **The memory is without files that the system can drop** at any time. With them, doing nothing takes 320 MB and 54 MB.
- The memory of Rust grows after the first message and stays under about 110 MB in these runs. A long use of an hour was not measured.
- It is a Linux computer. The numbers of Windows are still to be measured, with the same command:

```
node trial/bench.mjs --data <folder made by rust/bench/make-data.mjs> --runs 5 --rust <path of slop-factory-server.exe>
```

## What is not as safe as the original

- **It is new.** The original has thousands of tests and many users. This has about 170 tests, 40 checks on a running server, and a few days.
- **Never tried with the real Claude and Codex.** A detail of their language that the stand-ins do not know can go wrong. Start with a project that you can lose, or with Git.
- **Updates of the database.** It knows one version of the database (179) and refuses any other. It cannot bring an older or newer one to that version, so after an update of Slop Factory you need a new program and a new copy.
- **A server that an agent started,** such as `npm run dev`, ends when that agent has been idle for two minutes, unless the agent told that it is still running. The original looks for open ports first.
- **The computer can fall asleep** while an agent works. The original prevents that.
- **Two programs in one folder:** each server keeps others out of its data folder, but both can work in the same project folder. Do not let an agent of each work in the same project at the same time.
- **Secrets from a password manager** (such as 1Password) in the variables of an account are not read. Other secret values are, and they never go to the window.

As safe as the original, and tested: it listens only on this computer, it checks the session, its rights and the web page on every request, it prints no messages, typed text or secrets, and it stores a step and its result together or not at all. The original also starts on a folder that this server made and worked in, and answers there, so a copy is not lost if you go back.

## Everything that is still missing

Missing parts make a program look lighter than it is, so this list is complete as far as known. `trial/MISSING.md` has it for each single method, with what the app shows instead.

**What you may notice**

- The pages of the in-app browser: this server knows its tabs, and a window of `rust-ui` shows them.
- Pull requests: the panel, the list, comments, checks, making one, starting a thread from one.
- Moving a thread to another folder or making a project from it, groups and tags.
- "Edit from here" works, but the agent then reads what was said before as text, which costs some more tokens. Files go back only in a thread with a worktree of its own, as in the original.
- Tools of this app for the agents: starting other threads, and with the browser uploading, answering dialogs, resizing and recording. The two that read projects work, and the browser itself while a window of `rust-ui` is open. The MCP servers in the settings of this app are not given to the agents either; those in the agents' own settings work as always.
- Helper agents shown apart, and stopping one of them.
- Suggested next messages, summarizing a long conversation by itself, and the settings that let every limited thread wait or go on by itself. The resets that a Claude plan has saved up are not shown, and a saved reset cannot be used.
- Installing or updating an agent, and adding a Codex account through ChatGPT.
- Speech, also reading aloud.
- Scheduled tasks and workflows.
- Publishing a repository, "Open in editor".
- A worktree of several repositories at once. The app says so.
- Commit, push and pull work, but this version of the app has no button for them. Hooks run, but their progress is not shown.

**What others may need**

- All agents except Claude and Codex, such as Cursor, OpenCode or Grok. An account of theirs says that this server cannot run it.
- The phone app was never tried. Remote access, T3 Connect, other computers and guests are not there, on purpose: this server talks only to this computer.
- Issues, devices, widgets, themes from the server.
- Bringing old databases up to date, cleaning up old data, updating itself, its own diagnostics.
- The desktop app does not know this server. It is used in a browser.

## Checks

`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and `cargo build --release --target x86_64-pc-windows-gnu`. `NOTES.md` explains the code and `standins/` holds the programs that stand in for Claude and Codex.
