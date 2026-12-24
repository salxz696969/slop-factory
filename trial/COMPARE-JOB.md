# Job: compare and measure

Branch `cloud/rust-compare`, notes in `trial/COMPARE-NOTES.md`.

1. **Comparer,** in `trial/compare/`. One command starts the TypeScript server and the Rust server on two copies of the same made-up data, does the same steps in the real web app in a headless browser on both, and reports every difference in screenshots, visible text, WebSocket frames and database rows. Leave out only what must differ, such as ids and times, and list what you leave out. Cover each item of the list in `trial/GOAL.md`. Start with what the Rust server can do today (projects, threads, long threads, files, changes) and add items as `cloud/rust-app` and `cloud/rust-tools` push them. For agents, use the stand-ins of the core session once they are there, for both servers.
2. **List of differences,** in `trial/DIFFERENCES.md`: what a person would notice, with the steps to see it, most important first. Push it often, because the other sessions and the laptop session work from it. A difference counts as a bug in the Rust server.
3. **Resource measurements,** as `trial/GOAL.md` describes. Use `trial/bench.mjs` of the core session if it exists and extend it, otherwise write `trial/measure.mjs`. It must run on Windows too, because the real numbers come from the owner's laptop. A quick run takes a few minutes, a full run includes the long idle and leak tests. Check the measuring itself: the same server against itself must give nearly the same numbers.
4. **When the other sessions have stopped pushing,** merge their latest work into your branch and fix the differences yourself, most important first.

End with a report in plain language: the last commit, how many items are the same, which differ and how, the numbers, how far they can be trusted, and what the laptop session must run.

You are in a cloud sandbox with a checkout of github.com/salxz696969/slop-factory, a public personal fork of T3 Code. Nobody will answer questions, so make sensible choices and write them down. Use only this repository.

**First check that you can save your work.** Check out your branch, set the git name and email to those of the last commit on `origin/main`, write your notes file (named below) with one line saying the job started, commit it and push it. If the push is refused, stop the whole job at once and report the exact error. Keep the notes file up to date at every push with what works and what is next, so that another session can go on from there.

Then read `trial/GOAL.md` (the goal and the rules), `AGENTS.md` (its Slop Factory section wins), `rust/README.md`, `rust/NOTES.md` once it exists, `docs/internals/01_architecture.md` and `rust/src`.

**Other sessions work at the same time.** `cloud/rust-app` does the core: writing to the database, Claude, Codex, stopping, approvals, thread actions, recovery, and `trial/bench.mjs`. `cloud/rust-tools` does attachments, terminal, files and changes, settings, activity log, idea box and in-app browser. `cloud/rust-compare` compares and measures. `cloud/rust-extra` does the rest of the server. Leave the others' modules alone apart from tiny fixes, merge `origin/cloud/rust-app` often, and keep your own branch working so that it can be merged into `cloud/rust-app`. Never push to another session's branch.

**Setup from earlier runs:** the vite.plus installer is blocked, so install Node 26.15.1 (`npm i node@26.15.1` outside the repo) and vite-plus 1.9.0 from npm, put both on PATH, then `CI=true vp i`. Chromium is already there through PLAYWRIGHT_BROWSERS_PATH. A dev server with its own data: `vp run dev --home-dir <folder outside the repo>`. Never run a full build of the web app; let the Vite dev server proxy to the Rust server.

**Windows is where it will really be used,** and you cannot run it there. Check that Rust changes compile for it: install mingw-w64 and use `cargo build --release --target x86_64-pc-windows-gnu`.

**Checks before each push:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and the changed part tried for real. Commit and push at every working point, because the run can end at any time. Do not weaken or skip a check to make it pass.
