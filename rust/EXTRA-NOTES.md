# Notes of the "rest of the server" session

Branch `cloud/rust-extra`, job text in `trial/EXTRA-JOB.md`. Another session can go on from here.

## How it is built

- `rust/src/extra/` holds this session's modules. Each module registers its methods with `offer`, which takes the permission from `permissions.rs` (the original's whole table) and stops the server at its start when a method has none. `main.rs` calls only `extra::register`.
- `rust/bench/ask.mjs` asks the TypeScript and the Rust server the same thing on the same data and prints the differences. The Rust server runs on a copy made with its `import` command. Each `check-*.mjs` uses it for one module.
- Test server: `vp run dev --home-dir <folder>`, then **switch Claude and Codex off in it** before any message is sent. The sandbox is signed in to Claude, and the job forbids using that. Only `Replay (dev)` may stay on, also as the model for titles and commit messages.

## Done

| Part                                                                                          | Module                 | Compared with the TypeScript server                                                                                                  |
| --------------------------------------------------------------------------------------------- | ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| The list of everything that is missing                                                        | `trial/MISSING.md`     |                                                                                                                                      |
| Permissions of all 283 methods                                                                | `permissions.rs`       | The table is generated from the original                                                                                             |
| The `!` command                                                                               | `shell_command.rs`     | 15 of 16 cases the same, and it stops when the request is dropped. The other case is a word in the 401 answer, which `auth.rs` gives |
| Titles, link cards, thread family, archive list, older settled threads, threads of a worktree | `thread_lookups.rs`    | 22 of 22 cases the same                                                                                                              |
| Changes of a turn, of several turns and of a whole thread                                     | `checkpoints/query.rs` | 70 of 70 cases the same, with branch switches, links and binary files                                                                |
| Taking snapshots and going back to them                                                       | `checkpoints/`         | 150 random histories, about 1100 steps: the same trees, file lists, staged files and folders (`check-checkpoints.mjs`)               |

## For the core: checkpoints

`extra::checkpoints::service::Checkpoints` has all of the Git side and no events. Share one with the registry and call:

- `before_turn(thread, cwd, ordinal - 1)` before the message goes to the agent. It never fails the turn and gives up after 5 seconds.
- `baseline(..)` and `after_turn(..)` once the turn has ended, as an outbox effect. Each returns the finished `checkpoint.captured` payload. `CheckpointCaptureService.ts` says which other events go into the same transaction.
- `go_back(..)` **only** after the agent took its conversation back, and only when no other thread uses the folder (`CheckpointRestoreSafety.ts`). Then `forget(..)` for the numbers of the turns that were taken back.

Not as in the original: a sparse checkout gets no snapshot and cannot go back, a project made of several repositories gets a snapshot of its main folder only (do not offer going back there yet), and the original keeps index files between snapshots to be faster.

## Next

Thread search and git actions (in work), titles and commit messages from a model, the tools for agents, pull requests. Side chats, handing over and background notices need the event writer (`events.rs`) of `cloud/rust-app`, which is not pushed yet.
