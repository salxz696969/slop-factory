# Notes of the "rest of the server" session

Branch `cloud/rust-extra`, job text in `trial/EXTRA-JOB.md`. Another session can go on from here.

## How it is built

- `rust/src/extra/` holds this session's modules. Each module registers its methods with `offer`, which takes the permission from `permissions.rs` (the original's whole table) and stops the server at its start when a method has none. `main.rs` calls only `extra::register`.
- `rust/bench/ask.mjs` asks the TypeScript and the Rust server the same thing on the same data and prints the differences. The Rust server runs on a copy made with its `import` command. Each `check-*.mjs` uses it for one module.
- Test server: `vp run dev --home-dir <folder>`, then **switch Claude and Codex off in it** before any message is sent. The sandbox is signed in to Claude, and the job forbids using that. Only `Replay (dev)` may stay on, also as the model for titles and commit messages.

## Done

| Part                                                                                          | Module              | Compared with the TypeScript server                                                                                                  |
| --------------------------------------------------------------------------------------------- | ------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| The list of everything that is missing                                                        | `trial/MISSING.md`  |                                                                                                                                      |
| Permissions of all 283 methods                                                                | `permissions.rs`    | The table is generated from the original                                                                                             |
| The `!` command                                                                               | `shell_command.rs`  | 15 of 16 cases the same, and it stops when the request is dropped. The other case is a word in the 401 answer, which `auth.rs` gives |
| Titles, link cards, thread family, archive list, older settled threads, threads of a worktree | `thread_lookups.rs` | 22 of 22 cases the same                                                                                                              |

## Next

Thread search and find in a thread, git actions, checkpoints and their changes, then what needs the event writer (`events.rs`) of `cloud/rust-app`, which is not pushed yet.
