# The server, tried in Rust

This folder is a trial. It holds a small server in Rust that speaks to the same web app as the normal TypeScript server (`apps/server`) and reads the same data. Nothing outside this folder uses it, and deleting the folder removes the trial.

It only reads. It opens the database read-only, so it cannot start a thread, send a message or change a setting.

## Is it worth going on?

**For speed alone, not yet.** What Rust can do, it does faster and with less memory. But the TypeScript server already opens a long thread in about 50 ms and lists 305 threads in about 100 ms. You would hardly feel the difference while you work.

What you could notice is a quicker start (about 2 seconds less) and less memory. Those two numbers are also the least fair ones, because the TypeScript server starts many things this one does not have. Part of the gap will close as Rust gains them.

The hard part has not been started: running the providers, saving every step, approvals, worktrees, checkpoints, and moving old databases forward. That is most of the server. Upstream also changes it often, and each upstream update would have to be done again in Rust by hand.

My advice: keep this as a trial and do not plan to replace the whole server. Go on only if memory or start-up really bothers you. In that case, first measure Slop Factory on your laptop while it does real work. The coding agents it runs may use far more memory than the server itself, and Rust would not change that.

## Numbers

Both servers were release builds, on the same machine (4 cores at 2.1 GHz, 16 GB, Linux), with the same generated data: 305 threads, one of them with 400 turns and 4000 rows, in a 97 MB database. Each server ran 5 times, in turn. The table shows the middle result, with the lowest and highest in brackets.

|                                            | TypeScript             | Rust                   |
| ------------------------------------------ | ---------------------- | ---------------------- |
| List 305 threads                           | 96 ms (86 to 106)      | 16.5 ms (14.5 to 17.8) |
| Open a long thread at its last turns       | 46 ms (40 to 50)       | 12.8 ms (11.2 to 14.3) |
| Load all of a long thread                  | 556 ms (542 to 575)    | 213 ms (192 to 240)    |
| Answers per second for 8 windows at once   | 21 (19 to 22)          | 230 (212 to 240)       |
| CPU time per answer, 8 windows at once     | 80 ms (77 to 85)       | 12.7 ms (11.9 to 13.3) |
| Highest memory, 8 windows at once          | 750 MB (726 to 765)    | 218 MB (202 to 233)    |
| CPU while idle, per second                 | 2.5 ms (0 to 5)        | 2.5 ms (0 to 2.5)      |
| Not like for like: start to the first list | 2070 ms (1992 to 2270) | 42 ms (37 to 45)       |
| Not like for like: memory while idle       | 336 MB (335 to 338)    | 74 MB (74 to 74)       |

The answers are the same in both servers, apart from the small differences listed below.

**Where Rust is not clearly better**

- **Changes in a project (diffs):** the list of changes took 15 ms against 84 ms, and one commit 13 ms against 50 ms (middle of 10 tries, a small project with 6 changed files). Git does the work in both. Rust is quicker mostly because it asks Git for less: it leaves out the check that lets the app skip files it already loaded. It also looks for changes every 3 seconds while a project is open, where the TypeScript server waits for a signal. In a large project, or on Windows, where starting Git is slow, Rust could be the worse one.
- **CPU while idle:** no difference that can be measured.
- **CPU while a reply streams:** not proven. With 10 windows watching one reply, Rust used 120 ms of CPU time. The TypeScript server used 1820 ms with the 10 windows and 2040 ms with none, but that is almost all the work of running the reply, which Rust does not do. The cost of the 10 windows alone is too small to see in the TypeScript numbers.
- **Delay of live text:** Rust was about 15 ms later, because it checks the database for new events every 50 ms. The TypeScript server knows at once, because it writes them.

My first Rust version was slower than TypeScript with 8 windows at once (248 ms of CPU time per answer against 96). Better database queries fixed that. Some of those would help the TypeScript server too, for much less work than a new server.

## How to repeat the numbers

You need Rust, and the packages of this repo installed. Use test data that has one finished `Replay (dev)` thread, never your own data folder. From the top folder of the repo:

```sh
cd apps/server && vp pack && cd ../../rust
cargo build --release
node bench/make-data.mjs <test data folder> <new folder>
node bench/compare.mjs <new folder> 5
```

It takes about 8 minutes. Memory and CPU are measured only on Linux; the times work everywhere.

## How to run it

```sh
cargo run --release -- --data-dir <folder with statev2.sqlite> --port 13773 --web-origin http://localhost:5733
```

Start it instead of the TypeScript server, on the port that the dev web server expects, and open the web app as usual. It listens only on this computer. You must already be signed in, because pairing is not here yet.

## What works

- Signing in with a session from the normal server: the same signed cookie or token, checked against the same database, with the same permissions. A page from another site is refused.
- The same WebSocket messages as the web app uses now.
- The list of projects and threads, and changes to it.
- Opening a thread, loading older messages, and following a reply live while the TypeScript server writes it.
- The files of a project, and opening code, text and Markdown.
- The review panel: uncommitted changes, changes against another branch, and single commits. New changes appear by themselves.

## What is missing

- All writing: sending messages, changing threads, projects or settings.
- Running any provider, `Replay (dev)` too. The message box therefore says "Enable a provider".
- Pairing, so also adding the phone app. The phone app was not tried.
- The terminal and the in-app browser. A terminal can run any command, and it works in a different way on Windows, so it should be built where it can be tested.
- PDFs, pictures in the file viewer and images in messages. They show "This file is unavailable."
- The changes of one single turn in the review panel, and choosing another branch from a list.
- Your own settings and shortcuts. The app shows its defaults.
- Older settled threads and pending background tasks.
- Small differences in the answers: a project has no repository link, the end states of extensions are empty, a long thread opens with two turns' worth fewer hidden records, and a renamed file is one line in the project's state instead of two.

## Checks

`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`.

**Windows was not tested.** The code uses no Linux-only parts and only packages that support Windows, but it was built and run only on Linux. Building there needs the Visual Studio C++ build tools, because SQLite is compiled in.
