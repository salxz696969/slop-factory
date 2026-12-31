# Notes for whoever works on this server

## Where things are

| File                | What                                                                                                            |
| ------------------- | --------------------------------------------------------------------------------------------------------------- |
| `main.rs`           | Commands, start-up, sign-in. `modules()` lists every module in one place                                        |
| `registry.rs`       | WebSocket methods, HTTP routes and shared state of the modules                                                  |
| `db.rs`             | `read` and `write`, each one transaction                                                                        |
| `home.rs`           | The data folder: which are allowed, the lock, a new one, `import`                                               |
| `settings.rs`       | Reads `settings.json`; `preferences.rs` changes it and shows it to the app                                      |
| `shortcuts.rs`      | `keybindings.json`                                                                                              |
| `clients.rs`        | Pairing links and signed-in devices                                                                             |
| `phone_page.rs`     | Serves the bundled iPhone web app from `phone/` on the desktop server                                           |
| `activity.rs`       | The activity log and the idea box                                                                               |
| `core/`             | Threads and agents, see below                                                                                   |
| `config.rs`         | What the app gets when it opens (`subscribeServerConfig`)                                                       |
| `rpc.rs`            | The WebSocket protocol, the thread list and thread streams                                                      |
| `paths.rs`          | Reading paths from a client, links, and the files that are never shown                                          |
| `assets/`           | Signed addresses for pictures, PDFs and pages; `media.rs` knows types                                           |
| `attachments.rs`    | Uploads, and copying them to a thread                                                                           |
| `files.rs`          | Folders and files of a project; `workspaces.rs` knows which folders are known                                   |
| `search.rs`         | Finding files by name and by what is in them                                                                    |
| `git_actions.rs`    | Commit, push, pull, and removing the folder of a worktree                                                       |
| `removals.rs`       | Removals of worktrees, written down so that a start can go on with them                                         |
| `reservations.rs`   | Who works in which folder, so that no agent starts while files go back                                          |
| `message_search.rs` | Search in all messages, with the index and the order of the original                                            |
| `review.rs`         | What changed; `extra/checkpoints` per turn; `branches.rs` choosing a branch                                     |
| `previews.rs`       | The tabs of the in-app browser, and what the window with their pages is asked for                               |
| `terminal/`         | Terminals: `text.rs` history, `pty.rs` the shell, `mod.rs` sessions                                             |
| `usage/`            | The page Usage: `read.rs` transcripts, `cache.rs` what is kept of them, `prices.rs`, `sum.rs`                   |
| `pressure.rs`       | Whether the computer has too much to do or its disk is full                                                     |
| `secrets.rs`        | Keys that somebody pastes: a file for a day, and never the message                                              |
| `time.rs`           | Times, random bytes and ids                                                                                     |
| `schema.sql`        | The empty database of migration 179. Made from the TypeScript server; `home.rs` puts back blanks its lines lose |

## How to add a module

Write `pub fn register(registry: &mut Registry)` (and `config: &mut ConfigParts` if it adds to the
configuration) and add one line for it to `modules()` in `main.rs`.

```rust
// A method that answers once. The scope is checked before this runs.
registry.method("projects.writeFile", "filesystem:write", |call| async move {
    let cwd = call.text("cwd");                       // a text field of the payload
    if cwd.is_empty() {
        return Ok(Err(failed(json!({ "_tag": "…", "message": "…" }))));  // an error the app knows
    }
    Ok(Ok(json!({ "relativePath": "a" }).to_string())) // JSON text
});

// The same for what changes something: it goes to its end when the window is closed meanwhile.
registry.lasting("projects.mutate", "orchestration:operate", |call| async move { … });

// A stream: send chunks, then return when it ends. `chunk` is false once the client is gone.
registry.method("terminal.attach", "terminal:operate", |call| async move {
    while call.reply.chunk(&event).await { … }
    Ok(Ok("null".into()))
});

// The scope depends on the payload.
registry.method_with_scopes("server.updateSettings", |payload| vec!["settings:write"], …);

// An HTTP route. `None` means nobody checks who asks, so only for signed addresses.
registry.route(MethodFilter::GET, "/api/assets/{*path}", None, |http| async move { … });

// State that lives as long as the server.
registry.share(Arc::new(Terminals::default()));       // at start-up
let terminals = app.shared::<Terminals>();            // later
```

A plain `?` on a fault of the server is fine: it is printed here and the app gets "could not
answer". Do not put message text, typed text or secrets in such an error.

## The database

```rust
let rows = app.db.read(move |connection| { …; Ok(value) }).await?;    // a snapshot of one moment
app.db.write(move |transaction| { …; Ok(value) }).await?;             // all or nothing
```

There is one writer, so keep programs, files and the network out of `write`. After each write the
open lists and threads look for new events by themselves. `app.db.events()` waits for them.

Events must go through the core's writer (`events.rs`), which stores the event, the projections
and the receipt together. A module that is not about threads writes only its own tables.

## Threads and agents (`src/core`)

A command only decides and stores (`commands.rs`): it reads the records, makes events and writes
them with their projections and its receipt in one transaction (`events.rs`). What has to happen
outside the database comes back as a list of `Then`, which `carry_out` does after the commit. What
must survive a crash is a row in the outbox as well (`leave_work`, `work_done`).

- One slot per thread (`Core::slot`) holds its agent. Who starts, steers, stops or ends it locks the
  slot, so these never overlap. `runs.rs` starts a run, ends it, takes the snapshot and starts the next.
- `claude.rs` keeps one program for each thread, `codex.rs` one for each account. Both turn what the
  program says into events with the helpers in `turn.rs`; `ids.rs` makes the same ids as the original.
- `streaming.rs` stores a reply by paragraph, as the setting says. `questions.rs` has the live output
  of commands, which is not stored.
- `recovery.rs`: `stop` before the agents are ended and `recover` at the start write the same records
  as the original and go on with turns that were cut off, at most three times for one message.
- `idle.rs` ends agents after two quiet minutes, `settle.rs` archives quiet threads, `titles.rs` asks
  a model for a title.
- `narration.rs` makes the lines of live talk with the same model. The window (`rust-ui/src/talk.rs`) sends notes on what
  is new and says the line. Commands are told by their description or the name of the program, because the rest can hold
  a secret. While live talk is on, Claude Code starts without the plugins of the person that speak too (`claude.rs`).
- `ending.rs` asks the same small model whether a reply that ended normally did what was asked: an agent ends its turn
  in the same way when it asks something. It costs one short question for each reply. The answer is in `ending` of the
  thread with the run it is about, so it counts for no other run, and a phone that does not know the field leaves it out.
  Without an answer it says `unknown`, never `done`.
- `fork.rs` makes forks and side chats and brings a side chat back. `handoff.rs` writes what an agent has
  to read of a thread it does not know, and the line in the thread that says so; `prompt.rs` decides when.
  Codex takes it into its own record (`thread/inject_items`), Claude reads it in front of the message.
  `find.rs` is Ctrl+F in a thread.
- `rewind.rs` goes back to an earlier point ("Edit from here"): the files first, then the records. Files go
  back only when no other thread uses the folder. Its row in the outbox says how far it is; a start waits for it.
- Before a run starts, `runs.rs` takes the snapshot of the run before if it is still open.
- A stop, a forced stop and a start hold the slot to the end, so a stop can only end the run it was meant for.
- `branch_names.rs` lets a model name the branch of a new worktree. The run starts after that, at the
  latest after 20 seconds, so that the agent sees the last name.
- `signin.rs` signs accounts in and out. Claude is asked through `claude auth`, Codex through its
  `account/login/*` questions. All accounts with the same folder share one sign-in, so their agents end first.
- `limits.rs` turns what Claude and Codex say about their plan into what the app shows; `providers.rs` asks
  them, and hears it while they work.
- `program.rs` starts programs: it looks through npm's `.cmd` files to start Node itself, because
  `cmd.exe` would change special characters, and it ends a program with all its children.

**Stand-ins.** `standins/claude.mjs` and `standins/codex.mjs` speak the protocols of the real programs
as the recorded transcripts in `apps/server/testkit` show them. A word in the message chooses what
they do: `tools`, `approve`, `question`, `todo`, `slow`, `error`, `limit`, `die`, `notitle`, or
`stream 400 20` for 400 words, one every 20 ms. Only Claude: `lump 1600` for a reply of so many letters at once after a tool
call and `drip 1600` for one in small pieces, both with all kinds of Markdown, `removal` and `rule` for calls it holds back
with full access. Only Codex: `network`, `propose` for a plan, `refuse` for a turn it does not take, `linger`
for a command that goes on after a stop, and `deaf` for a message it never reads. Put their full paths in `settings.json`, never only
the name: a login shell in the cloud finds the real `claude` first. `drive.mjs` holds the same
conversations on either server and writes down the events, so `diff` shows what is not the same.

With `STANDIN_MEMORY` the stand-in of Claude keeps conversations in files as the real one; `recall` says what
either agent remembers and `forget` loses it. With `STANDIN_PLAN` in the variables of an account, the stand-ins have a plan with limits.
With `STANDIN_LIVE` besides, each answer of Claude uses one percent more: `tells` says it as a newer Claude does (`unifiedWindows`),
`asked` only when it is asked, and `refuses` answers that question with an error while it works.
`trial/compare/usage.mjs`, `accounts.mjs` and `conversations.mjs` compare both servers without a browser.

**Settings that the app may change** are those with a default in `settings-defaults.json`, except the
list `NOT_HERE` in `preferences.rs`. That file is `DEFAULT_SERVER_SETTINGS` of `packages/contracts`
encoded as JSON; make it again after an update of the original.

**`standins/check.mjs`** starts a server on a new folder and tries what the review found, all at once in
about ten seconds: `node standins/check.mjs`, or with names of checks. Add one for every mistake that
comes back only on a running server.

## Settings and configuration

`app.settings.get()` gives `settings.json` as it is now and reads the file only when it changed.
Write files with `activity::replace`, so that a crash leaves the old or the new one. The file can hold secrets.

A module fills in its part of the configuration with
`config.add(|app, session, config| { config["keybindings"] = …; })`, and tells open windows about a
change with `app.config.send(&json!({ "version": 1, "type": "settingsUpdated", "payload": … }))`.

**`keybindings.json`** (`shortcuts.rs`): `slopFactory.changeShortcuts` is a method of this app only, with `{ changes: [{ command, rules: [{ key, when? }] }] }`. The rules take the
place of all entries of a command, and none means its usual keys. The two methods of the contract, `server.upsertKeybinding` and `server.removeKeybinding`, work as well, but the
contract refuses commands that the web app does not know. The original also writes down the usual keys that a command keeps; this server does not know them. A file that
is not plain JSON is never written.

## Terminals and threads

`app.shared::<terminal::Terminals>()` has what thread actions need. Both block, so call them in
`spawn_blocking`: `close_on_settle(thread)` when a thread is marked as done, and `is_busy(thread)` to
ask whether a command still runs in it.

## Attachments and messages

`message.dispatch` names uploads by id. Before the message is stored, in `spawn_blocking` and
outside the write transaction, call `attachments::claim(data_dir, thread_id, &attachments)`. It
copies the uploads to the thread and gives back the attachments to store; an `Err` is text for the
person. If storing then fails, call `attachments::release(&claimed.files)`. For an agent,
`attachments::path_of(data_dir, &attachment)` is the file and `is_picture` says if it can be shown.

The data folder is closed to other users of the computer. An import copies the text of terminals, holds the
lock of the new folder and names the database last, so a folder that was cut short is never opened.

## Checkpoints, for the changes of a turn

See `EXTRA-NOTES.md`. After a run or anything else that changes a project's files, call
`app.shared::<branches::Changed>().tell()` so that open windows look at once.

`workspaces::knows(app, folder)` says whether a folder is in a project or a worktree of a thread.

## Trying it

```sh
cargo run --release -- import <data folder of the TypeScript server> <new folder>
cargo run --release -- --data-dir <new folder> --port 13773 --web-origin http://127.0.0.1:5733
```

Checks before each push: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test`, and `cargo build --release --target x86_64-pc-windows-gnu` (needs `mingw-w64`).

The Windows program runs in Wine on Linux, with a Windows Node (`npm pack node-win-x64@26.15.1`) and the
stand-ins behind `.cmd` files like those of npm. Start Wine with an empty environment (`env -i`): with
that of the sandbox it crashes, and the program would also get the sandbox's sign-ins. Git and a real
console are not there. The tests run in it as well: `cargo test --no-run --target
x86_64-pc-windows-gnu`, then `wine target/x86_64-pc-windows-gnu/debug/deps/slop_factory_server-….exe`.
Wine's console knows less than the real one, so the terminal test there needs a `conpty.dll` beside
the program that leaves out the flags of `CreatePseudoConsole`, and a program in `SLOP_TEST_SHELL`
that opens `CONIN$` and `CONOUT$` for `cmd.exe`. A server that is killed in the very moment in which
it starts a program can leave that program behind, suspended and doing nothing: `process-wrap` makes it
suspended and only then puts it in the job that ends with the server.
