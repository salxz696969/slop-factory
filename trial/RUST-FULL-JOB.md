# Job: the Rust only version

Branch `cloud/rust-full`, notes in `rust-ui/NOTES.md`. It starts from `cloud/rust-app`; merge that branch when it has something new, and do not change `rust/` beyond what is needed to use it as a library.

Write the screens of Slop Factory in Rust as well, in `rust-ui/`: one Windows program with a real window and no web page, browser or Node inside. `apps/web` (about 394,000 lines) shows how everything looks and behaves, but do not port it file by file.

1. **Choose the toolkit by a small experiment, within your first half hour.** It must build for Windows from here (mingw-w64, `x86_64-pc-windows-gnu`), use little memory, and handle: long lists that only draw what is visible, text that can be selected and copied across a whole message, typing with an input method, scripts whose letters must be joined and stacked, Markdown and colored code. Write down why you chose it.
2. **Talk the protocol of the existing server** in a client of its own, so that the window works with the TypeScript server from the first day and with the Rust server when that is ready. In the end the Rust server runs inside the same program, and `--server <address>` connects to another one.
3. **Build in this order,** each finished and looking right before the next: the window with tabs and the four thread groups in their colors; a thread with its messages, tool calls and live replies; the message box with model and effort choice, sending, stopping, queueing; approvals and questions; new thread, rename, done, archive, delete; the terminal; the file viewer; changes; settings; the layout keys, the command palette, Alt+N and the activity page; images; PDF.
4. **Same look.** Take a screenshot of the web app and of your window with the same data and size, put them side by side, and fix what a person would notice: colors, spacing, font, icons, order, words. The in-app browser is the one part that needs a web view: leave a clear message there.
5. Text from agents and files is untrusted: no links, images or programs open by themselves.
6. Checks before each push: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, the Windows build, and a look at a screenshot.
7. When a person can work with it, put `slop-factory.exe` with its SHA-256 and the commit it came from on the separate orphan branch `cloud/rust-full-build`. Nothing else goes there.

This will not be complete after one night. A smaller part that truly looks and works the same is worth more than many rough screens, and the list of what is missing must be honest, because missing parts make an app look lighter than it is.

## The four versions

The owner wants to compare four complete versions of the same app on their Windows laptop:

1. **Today's app:** TypeScript server, web app in a Chrome app window.
2. **Rust server:** the same web app in a Chrome app window (`cloud/rust-app`).
3. **Electron:** the same TypeScript server and web app, packed as a Windows program (`cloud/electron-app`).
4. **Rust only:** the Rust server and screens written in Rust, in one program (`cloud/rust-full`).

All four must look and behave the same. The laptop session measures them with the same copied data and the same steps: memory of everything that belongs to the app (window, server and helpers; agents and shells apart), CPU, start until the thread list shows, opening a long thread, disk use. So every version needs a way to choose its data folder and ports from the command line or the environment, must refuse `~/.t3`, and must run next to the other three.

## Ground rules

- Cloud sandbox, checkout of github.com/salxz696969/slop-factory, a public repo. Nobody will answer questions: make sensible choices and write them down. Follow `AGENTS.md`; its Slop Factory section wins.
- **First check that you can save your work:** set the git name and email to those of the last commit on `origin/main`, commit your notes file, push it. If the push is refused, stop and report the exact error.
- **Usage limits can end the run at any moment.** Commit and push at every working point, and keep your notes file good enough for another session to go on from. Do not spend the limit on reading what you do not need.
- If someone else pushes to your branch while you work, another session is on this job: fetch, and if it is active, stop and leave it to them.
- No secrets, personal details, databases, logs or screenshots in the repo. Short plain commit messages with no agent names, attribution or co-author lines. No push to `main`, no pull request, no force-push, GitHub Actions stay off. Do not sign in anywhere and do not use the credentials of the sandbox: try agents only with stand-ins or `Replay (dev)`.
- Setup: the vite.plus installer is blocked, so install Node 26.15.1 (`npm i node@26.15.1` outside the repo) and vite-plus 1.9.0 from npm, put both on PATH, then `CI=true vp i`. Chromium is there through PLAYWRIGHT_BROWSERS_PATH. Building is allowed here; it is forbidden only on the laptop.
- End with a report in plain language: last commit, what works and how it was tested, what is missing, and exactly what the laptop session must do.
