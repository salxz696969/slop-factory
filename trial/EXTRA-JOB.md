# Job: the rest of the server

Branch `cloud/rust-extra`, notes in `rust/EXTRA-NOTES.md`.

The core session needs up to an hour to push the write connection, the registry for RPC methods and HTTP routes, and `rust/NOTES.md`. Until then, make the complete list: go through every RPC method and HTTP route that the TypeScript server offers and write down in `trial/MISSING.md` who needs it (the web app as it is today, agents, the phone app, or nothing any more), what the web app shows when it is missing, and which session does it. The owner has removed many features from the screens, so check what `apps/web` really calls.

Then build what no other session does, in the order the owner would miss it, each in its own module, and compare each with the TypeScript server on the same data:

1. Everything else the web app calls in normal use: search in threads, thread titles, git actions such as branches, commit and push, side chats, handing a thread to another agent, the `!` command, and background notices.
2. Checkpoints: capture after a turn, show the changes, go back to an earlier point, with the safety rules in `docs/internals/01_architecture.md`.
3. The MCP tools that the agents get from the server.
4. Pull requests, scheduled tasks and workflows.
5. Speech, the other providers, and what the phone app needs. Change nothing in `packages/contracts`, sign-in or the protocol version.
6. Remote access last, and only if it can be as safe as the original. The Rust server listens on 127.0.0.1 only until then.

Keep every permission check of the original, with tests that try to get around them.

End with a report in plain language: the last commit, what works and how it was tested, what is still missing, what is less safe than the original, and what the laptop session must try on Windows.

You are in a cloud sandbox with a checkout of github.com/salxz696969/slop-factory, a public personal fork of T3 Code. Nobody will answer questions, so make sensible choices and write them down. Use only this repository.

**First check that you can save your work.** Check out your branch, set the git name and email to those of the last commit on `origin/main`, write your notes file (named below) with one line saying the job started, commit it and push it. If the push is refused, stop the whole job at once and report the exact error. Keep the notes file up to date at every push with what works and what is next, so that another session can go on from there.

Then read `trial/GOAL.md` (the goal and the rules), `AGENTS.md` (its Slop Factory section wins), `rust/README.md`, `rust/NOTES.md` once it exists, `docs/internals/01_architecture.md` and `rust/src`.

**Other sessions work at the same time.** `cloud/rust-app` does the core: writing to the database, Claude, Codex, stopping, approvals, thread actions, recovery, and `trial/bench.mjs`. `cloud/rust-tools` does attachments, terminal, files and changes, settings, activity log, idea box and in-app browser. `cloud/rust-compare` compares and measures. `cloud/rust-extra` does the rest of the server. Leave the others' modules alone apart from tiny fixes, merge `origin/cloud/rust-app` often, and keep your own branch working so that it can be merged into `cloud/rust-app`. Never push to another session's branch.

**Setup from earlier runs:** the vite.plus installer is blocked, so install Node 26.15.1 (`npm i node@26.15.1` outside the repo) and vite-plus 1.9.0 from npm, put both on PATH, then `CI=true vp i`. Chromium is already there through PLAYWRIGHT_BROWSERS_PATH. A dev server with its own data: `vp run dev --home-dir <folder outside the repo>`. Never run a full build of the web app; let the Vite dev server proxy to the Rust server.

**Windows is where it will really be used,** and you cannot run it there. Check that Rust changes compile for it: install mingw-w64 and use `cargo build --release --target x86_64-pc-windows-gnu`.

**Checks before each push:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and the changed part tried for real. Commit and push at every working point, because the run can end at any time. Do not weaken or skip a check to make it pass.
