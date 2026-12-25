# Notes: the Electron version

Read `trial/ELECTRON-JOB.md` first. This file says where the work is and how to go on.

## State

- The app runs on Linux and matches the browser version. Everything in the job was walked through.
- The Windows build is on `cloud/electron-build`, made from the commit in its `COMMIT.txt`.
- The build from 7048af46 was tried on real Windows with made-up data and stand-ins: the list, a long thread,
  sending and a live reply work. It needed 9.7 seconds until the thread list, 8.7 of them for the server.
  **5 of these seconds were a mistake of the test:** the stand-in for Codex did not answer `app-server --help`, which
  the server asks at each start, so it waited until its limit. The real Codex answers. That is fixed on
  `cloud/rust-compare`, so measure again.
- The builds after that one start faster the first time, see "Start time". They were not tried on real Windows yet.
- `trial/REVIEW.md` was worked through on 25 December, both rounds. What is fixed, wrong or left as it is stands under
  each finding. Builds since `1c986af3` have all of it.
- Last round, 25 December: the 34 comparison steps of `cloud/rust-compare` ran against `1c986af3` on Linux, and nothing
  new differs from today's app. One thing was fixed after that (`3b8a9cf8`): after the splash the list said "No projects yet" or "No threads in My laptop yet" for up to
  1.5 seconds, before the threads came. It now stays empty until the server has answered. The build has this.
- For the comparison, 25 December: it has the newest `main` (gray Archive that is closed at each start, close buttons on
  the right, visible account emails, a sign-in folder for each added account). Nothing newer than that is in it.

## How it differs from the original desktop app

- **Data and port.** `--data-dir=<folder>` and `--port=<number>`, or `T3CODE_HOME` and `T3CODE_PORT`. The
  command line wins. Defaults: `~/.slop-factory-electron` and 13973. `~/.t3` and everything in it is
  refused, also through links inside the folder and hard links to the database (`apps/desktop/src/launchOptions.logic.ts`). The database and settings are in
  `<folder>/userdata`, the files of the window itself in `<folder>/window`.
- **Updater and telemetry** are off, set in `launchOptions.ts`. Sign-in to T3 services is not built in. The
  `t3` command is no longer added to the PATH on the first start.
- **Windows.** A normal title bar, because today's app has one. Ctrl+Shift+N opens more windows, and the ones
  that were open come back on the next start, each in its own place. Only the app's own page can open one
  (`slopFactoryWindows` in `preload.ts`, apart from `desktopBridge` because that type is in `packages/contracts`).
  Thread pop-out windows are off.
- **Closing on Windows.** The app ends the pipe `desktopTelemetryFd`, and the server then stops by itself
  (`launcherWatch.ts`). Without that, Windows would only kill it.
- **Permissions.** Pages in a frame, such as MCP apps, get no microphone, camera or location. Chrome asks instead.
- **WSL**, if somebody turns it on, keeps its data in `~/.slop-factory-electron` of the Linux account. When that folder
  cannot be used or leads to `~/.t3`, the server there does not start. Never tried in a real WSL.
- **Browser panel.** A real web page inside the window, not a picture from a Chrome run by the server.
  One window at a time can draw a page; another window that shows the same tab offers "Show it here", and the
  page loads again there (`apps/web/src/browser/browserTabHost.ts`).
- **Keys over a web page.** `apps/desktop/src/preview/AppKeys.ts` lists the keys that go to the app. Keep it
  equal to `isAppKeyOverPage` and `ProjectBar.tsx` in `apps/web`.
- Ctrl+Q and Alt alone do nothing. F5, Alt+Left and Alt+Right work as in a browser window.

Small differences that are left on purpose: the attach button also offers a folder, Settings can turn on
network access and Tailscale itself, and Ctrl+Tab goes to the next thread.

## Start time

The Windows build now has `resources/compile-cache`: the compiled code of a first start, made under Wine by
`trial/make-compile-cache.sh`, which starts only the server. The window and the server read it, and add what is missing
(`enableShippedCache` in `apps/desktop/src/compileCache.ts`). It has to be inside the app folder: the cache of
the original app is linked into the temp folder, and Windows cannot make those links from D: to C:. The names in
it do not depend on where the app folder is.

Server only, under Wine, from its start until it accepts work. These are for comparing, not for the laptop:

| Start                                   | Before       | Now          |
| --------------------------------------- | ------------ | ------------ |
| First start of a new build, data exists | 3.6-4.1 s    | 3.1-3.5 s    |
| Later starts                            | 3.0-3.1 s    | 2.7-3.1 s    |
| First start with an empty data folder   | not measured | 5.4 s (once) |

- So the cache only helps the first start after a new build. Later starts already had a cache in the temp folder.
- An empty data folder costs about 2.5 seconds more, once, because 179 database steps run.
- What is left is work of the server itself, on one processor core, spread over many small parts. About a quarter
  is the Effect library. V8 settings (more memory for new objects, no optimizing, compiling early) did not help.
  PowerShell is not in the way: the server starts without waiting for it. Going much lower means building fewer
  parts of the server at the start, which today's app would need too.

## Tested

- Linux, virtual display, real key presses, `Replay (dev)`, stand-ins for Claude and Codex: sending, tabs,
  two windows, reopening, terminal, files, changes, browser, typing in a page, all layout keys, Alt+N,
  archive, settings, usage, activity. Menus, command list and settings were compared with the browser
  version on the same server.
- Two copies with their own data and ports run at the same time. A taken port gives a clear message.
- 25 December, on Linux: three windows that come back in their places, frames that ask for a window or the
  location, a taken port with network access on, a linked `userdata`, a hard link to a database, and a window that is
  moved and closed at once (its place was kept 26 of 26 times). Under Wine: the server of the packed
  program stops by itself, which each build checks again.
- The Windows build under Wine: the app starts its server and the server answers, `~/.t3` is refused, all 46
  native parts are Windows x64, and they load except the passkey part, which needs a Windows file that Wine
  lacks. Wine's graphics crash the window, so nothing was seen on screen there. In the sandbox of 25 December
  the whole app ended after 4 seconds under Wine, also the build from before, so only its server was tried again.
- Later that day it became clear that this is Wine and not the app: with the app's files taken out and a page with one
  word in their place, the same program ends in the same way. Before that, the app itself opens its data, creates its
  window and finds its server ready (`--disable-gpu --in-process-gpu --disable-direct-composition`). So **nobody has
  seen the window of a Windows build since 7048af46**. Do not spend more time on Wine for this.
- An agent that uses the browser panel, on Linux with the tools a stand-in was given: open, type, click, wait, read,
  screenshot, size, light mode and going to another page work, and the page shows in the small preview. Recording asks for a
  download of a browser, as in today's app.
- Voice input, on Linux with a made-up microphone: the microphone opens, and the button offers the download of the speech
  model. The download and speaking were not tried.
- Starting it twice with the same data shows the window that is there. Closing takes about 0.3 seconds, also with Alt+F4.
- `verify-windows-desktop-artifact.ts` was not useful here: it skips its real check outside Windows.
- `join-electron.ps1` was run with PowerShell 7 on Linux, not with Windows PowerShell 5.1.
- Not tested: speaking into the voice input, real agents, and Windows notifications. They are off until you choose them in
  Settings, and because this program is not installed, Windows may not show them.

- The uploaded parts were downloaded again, joined and checked, and that copy started its server under Wine.

Failures of `vp run check:changed` that were there before: translations, unused pull request files,
`AgentContextBudget.test.ts`, eight tests of `Sidebar.browser.test.tsx`, and the copy rule in two files of `apps/mobile` and `apps/web`. `DesktopCliShim.test.ts` (mounter session) and the
libsecret test fail in the sandbox only.

## Build again

1. Setup as in the job, plus `apt-get install gcc-mingw-w64-x86-64 wine`. Start Wine with an empty
   environment (`env -i`), or it crashes in the sandbox.
2. Use the `vp` of the repo (`node_modules/.bin`) for tests. Another one brings a second vitest, and all tests fail.
3. Commit first, then `trial/build-electron.sh <folder>` (about 2 minutes) and
   `trial/pack-electron.sh <folder>` (about 2 minutes, pushes a new commit to `cloud/electron-build`).

To run it on Linux after a build: `cd apps/desktop && node_modules/electron/dist/electron . --no-sandbox
--data-dir=<folder>`. A login shell can find the real `claude` of the sandbox, so mount a stand-in over it
first (`unshare -m -n`, then `mount --bind`; `-n` also takes the network away), and start with a clean environment and another `HOME`. A built
server has no `Replay (dev)`: add it to `settings.json` as an `acpRegistry` provider with
`source: local`, `commandPath: node` and `commandArgs: [apps/server/scripts/dev-replay-agent.ts]`.

## On the laptop

```powershell
git fetch --depth 1 origin cloud/electron-build
git worktree add D:\electron-parts FETCH_HEAD
powershell -ExecutionPolicy Bypass -File D:\electron-parts\join-electron.ps1 -Destination D:\SlopFactoryElectron
& 'D:\SlopFactoryElectron\slop-factory-electron\Slop Factory.exe' --data-dir=D:\slop-trial\electron --port=13973
```

- `join-electron.ps1` wants an empty folder. Remove the older `D:\SlopFactoryElectron` and `D:\electron-parts`
  first (`git worktree remove D:\electron-parts`), and keep the data folder.
- To measure, use `trial/measure.mjs` of `cloud/rust-compare`: `node trial/get-programs.mjs` there fetches this build,
  and the report has the first and the second start apart.
- To use copied data, close the app it comes from, then copy the files of `~/.t3/dev` to
  `D:\slop-trial\electron\userdata`. Never start it on the original.
- Windows may warn about an unknown publisher, because the program is not signed.
- For the measurement, count every `Slop Factory.exe`: the window, its helpers and the server all have that
  name. Also count `t3-resource-monitor.exe`. Closing the last window stops the server.
- Run `node scripts/verify-windows-desktop-artifact.ts --app-dir
  D:\SlopFactoryElectron\slop-factory-electron --arch x64 --build-version 0.1.17` for the check that only
  works on Windows.
