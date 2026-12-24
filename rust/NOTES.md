# Notes for whoever works on this server

## Where things are

| File             | What                                                                          |
| ---------------- | ----------------------------------------------------------------------------- |
| `main.rs`        | Commands, start-up, sign-in. `modules()` lists every module in one place      |
| `registry.rs`    | WebSocket methods, HTTP routes and shared state of the modules                |
| `db.rs`          | `read` and `write`, each one transaction                                      |
| `home.rs`        | The data folder: which are allowed, the lock, a new one, `import`             |
| `settings.rs`    | Reads `settings.json`                                                         |
| `config.rs`      | What the app gets when it opens (`subscribeServerConfig`)                     |
| `rpc.rs`         | The WebSocket protocol, the thread list and thread streams                    |
| `paths.rs`       | Reading paths from a client, links, and the files that are never shown        |
| `assets/`        | Signed addresses for pictures, PDFs and pages; `media.rs` knows types         |
| `attachments.rs` | Uploads, and copying them to a thread                                         |
| `files.rs`       | Folders and files of a project; `workspaces.rs` knows which folders are known |
| `search.rs`      | Finding files by name and by what is in them                                  |
| `review.rs`      | What changed; `checkpoints.rs` per turn; `branches.rs` choosing a branch      |
| `terminal/`      | Terminals: `text.rs` history, `pty.rs` the shell, `mod.rs` sessions           |
| `time.rs`        | Times, random bytes and ids                                                   |
| `schema.sql`     | The empty database of migration 179. Made from the TypeScript server          |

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

## Settings and configuration

`app.settings.get()` gives `settings.json` as it is now and reads the file only when it changed.
Write the file with a new file that takes its place, then call `get()`. The file can hold secrets.

A module fills in its part of the configuration with
`config.add(|app, session, config| { config["keybindings"] = …; })`, and tells open windows about a
change with `app.config.send(&json!({ "version": 1, "type": "settingsUpdated", "payload": … }))`.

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

## Checkpoints, for the changes of a turn

`checkpoints::capture(cwd, scope_id, ordinal)` stores the project folder in a hidden Git ref and
gives back `reference`, `status` and `files` for a `checkpoint.captured` event. Call it with ordinal 0
before the first run of a thread (unless `checkpoints::has` finds it), and with the run's ordinal
after each run, also a stopped one. The scope is the one of kind `root_run`, with the id
`checkpoint-scope:thread:<thread id>:name:root` as the original makes it. It runs Git, so keep it out of
`write`. After a run or anything else that changes a project's files, call
`app.shared::<branches::Changed>().tell()` so that open windows look at once.

`workspaces::knows(app, folder)` says whether a folder is in a project or a worktree of a thread.

## Trying it

```sh
cargo run --release -- import <data folder of the TypeScript server> <new folder>
cargo run --release -- --data-dir <new folder> --port 13773 --web-origin http://127.0.0.1:5733
```

Checks before each push: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test`, and `cargo build --release --target x86_64-pc-windows-gnu` (needs `mingw-w64`).

Part of the Windows build can be tried on Linux with Wine: `cargo test --no-run --target
x86_64-pc-windows-gnu`, then `wine target/x86_64-pc-windows-gnu/debug/deps/slop_factory_server-….exe`.
Wine's console knows less than the real one, so the terminal test there needs a `conpty.dll` beside
the program that leaves out the flags of `CreatePseudoConsole`, and a program in `SLOP_TEST_SHELL`
that opens `CONIN$` and `CONOUT$` for `cmd.exe`.
