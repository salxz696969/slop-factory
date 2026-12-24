# Job: the Electron version

Branch `cloud/electron-app`, notes in `trial/ELECTRON-NOTES.md`.

`apps/desktop` still holds the Electron app of the original T3 Code. Bring it up to date with the Slop Factory of today and pack it for Windows x64.

1. Start it here first (Linux, virtual display) with its own data folder, and walk through the app: threads, sending with `Replay (dev)`, terminal, files, changes, in-app browser, settings, the layout keys, Alt+N, several windows, closing and opening again. The owner's web app has changed a lot since the Electron parts were last used, so look for places where the two disagree. Fix them in `apps/desktop`, and touch `apps/web` only where Electron itself needs it.
2. It must feel like today's app: same layout, same keys, same name and artwork, dark only. Leave out the updater, sign-in to online services, telemetry and first-run questions.
3. Pack it: `scripts/build-desktop-artifact.ts --platform win --arch x64`. No signing. A folder that runs without installing is better than an installer. Check that every native part inside is the Windows one (`scripts/verify-windows-desktop-artifact.ts`).
4. Put the packed app as a zip, cut into parts of at most 45 MB, on the separate orphan branch `cloud/electron-build`, with a small PowerShell script that joins the parts and checks the SHA-256, and the commit it came from. Nothing else goes there. Replace that branch's content by a new commit when you build again.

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
