# Job: the core of the Rust server

You are in a cloud sandbox with a checkout of github.com/salxz696969/slop-factory, a public personal fork of T3 Code. Nobody will answer questions, so make sensible choices and write them down. Work on the branch `cloud/rust-app` (check it out from origin if you are not on it) and use only this repository.

FIRST read `trial/GOAL.md`: it is the goal and the rules. Then `AGENTS.md` (its Slop Factory section wins), `rust/README.md`, `docs/internals/01_architecture.md`, `docs/internals/03_providers.md` and all of `rust/src`. `rust/` holds a working read-only server; you turn it into a server a person can use.

YOUR PART: items 1 to 8 and 13 of the list, and `trial/bench.mjs`. This is the core: the writer (events, projections, receipts, the outbox), dispatching commands, running Claude and Codex, stop, queue and steer, approvals and questions, thread actions, restart and recovery.

ANOTHER SESSION works at the same time on `cloud/rust-tools` and does items 9 to 12 and 14: attachments, terminal, files and changes, settings, activity log and idea box. So:
- In your first hour, push the parts it needs: the write connection to the database with one transaction helper, a registry where each module adds its own RPC methods and HTTP routes with the scope they need (instead of one big match), the settings reader, and an `import` command. Say in `rust/NOTES.md` how to use them. Push early, then fill in.
- Keep to your own modules and leave its modules alone. Merge `origin/cloud/rust-tools` into your branch whenever it has something that works, and at the end: `cloud/rust-app` is the branch that holds the whole Rust version. If that session has ended and left something unfinished, finish it after your own items.

HOW TO WORK
- The TypeScript server is large. Do not port it file by file. For each item, watch what the web app sends and what the TypeScript server answers and stores (run both on the same test data with the free `Replay (dev)` provider and compare the WebSocket frames and the database rows), then write the smallest Rust that gives the same result. `packages/contracts` has the exact shapes.
- Also run `Replay (dev)`-like conversations through your stand-ins for `claude` and `codex app-server`, including a tool call, an approval, a question, an error, a slow reply, and a program that dies halfway.
- Setup from earlier runs: the vite.plus installer is blocked, so install Node 26.15.1 (`npm i node@26.15.1` outside the repo) and vite-plus 1.9.0 from npm, put both on PATH, then `CI=true vp i`. Chromium is already there through PLAYWRIGHT_BROWSERS_PATH. A dev server with its own data: `vp run dev --home-dir <folder outside the repo>`. Never run a full build of the web app with `vp run build` at the top level; to serve the web app from Rust, let the Vite dev server proxy to it.
- WINDOWS is where it will really be used, and you cannot run it there. Use crates that support Windows, treat paths, line endings, process trees and `.cmd` programs with care (npm installs `claude` and `codex` as `.cmd` or `.exe`), and end child processes together with their children (a Job Object on Windows). Check that it compiles for Windows with every push: install mingw-w64 and use `cargo build --release --target x86_64-pc-windows-gnu`.
- When it works, put the release `slop-factory-server.exe` made that way, with its SHA-256 and the commit it came from, on a separate orphan branch `cloud/rust-build`, so that the owner's laptop needs no Rust tools. Nothing else goes there.

CHECKS before each push: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and the changed item tried in the real web app in a headless browser with a look at the screenshot. Commit and push at every working point, because the run can end at any time.

END with a report in plain language: the last commit and whether the push worked, the 15 items with works, partly or missing and how each was tested, the numbers, what is less safe than the original, and exactly what the laptop session must try on Windows with the real Claude and Codex. Keep going until your items are done; do not stop because the task is large.
