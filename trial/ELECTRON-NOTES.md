# Notes: the Electron version

Read `trial/ELECTRON-JOB.md` first. This file says where the work is and how to go on.

## State

- The app runs on Linux and matches the browser version. Everything in the job was walked through.
- The Windows build is on `cloud/electron-build`, made from the commit in its `COMMIT.txt`.
- Not seen yet: the window drawn on real Windows. See "Tested" for what Wine could show.

## How it differs from the original desktop app

- **Data and port.** `--data-dir=<folder>` and `--port=<number>`, or `T3CODE_HOME` and `T3CODE_PORT`. The
  command line wins. Defaults: `~/.slop-factory-electron` and 13973. `~/.t3` and everything in it is
  refused, also through links (`apps/desktop/src/launchOptions.logic.ts`). The database and settings are in
  `<folder>/userdata`, the files of the window itself in `<folder>/window`.
- **Updater and telemetry** are off, set in `launchOptions.ts`. Sign-in to T3 services is not built in. The
  `t3` command is no longer added to the PATH on the first start.
- **Windows.** A normal title bar, because today's app has one. Ctrl+Shift+N opens more windows, and the ones
  that were open come back on the next start. Thread pop-out windows are off.
- **Browser panel.** A real web page inside the window, not a picture from a Chrome run by the server.
  One window at a time can draw a page; another window that shows the same tab offers "Show it here", and the
  page loads again there (`apps/web/src/browser/browserTabHost.ts`).
- **Keys over a web page.** `apps/desktop/src/preview/AppKeys.ts` lists the keys that go to the app. Keep it
  equal to `isAppKeyOverPage` and `ProjectBar.tsx` in `apps/web`.
- Ctrl+Q and Alt alone do nothing. F5, Alt+Left and Alt+Right work as in a browser window.

Small differences that are left on purpose: the attach button also offers a folder, Settings can turn on
network access and Tailscale itself, and Ctrl+Tab goes to the next thread.

## Tested

- Linux, virtual display, real key presses, `Replay (dev)`, stand-ins for Claude and Codex: sending, tabs,
  two windows, reopening, terminal, files, changes, browser, typing in a page, all layout keys, Alt+N,
  archive, settings, usage, activity. Menus, command list and settings were compared with the browser
  version on the same server.
- Two copies with their own data and ports run at the same time. A taken port gives a clear message.
- The Windows build under Wine: the app starts its server and the server answers, `~/.t3` is refused, all 46
  native parts are Windows x64, and they load except the passkey part, which needs a Windows file that Wine
  lacks. Wine's graphics crash the window, so nothing was seen on screen there.
- `verify-windows-desktop-artifact.ts` was not useful here: it skips its real check outside Windows.
- `join-electron.ps1` was run with PowerShell 7 on Linux, not with Windows PowerShell 5.1.
- Not tested: an agent that drives the browser panel, voice input, real agents.

Failures of `vp run check:changed` that were there before: translations, unused pull request files, and the
copy rule in two files of `apps/mobile` and `apps/web`. `DesktopCliShim.test.ts` (mounter session) and the
libsecret test fail in the sandbox only.

## Build again

1. Setup as in the job, plus `apt-get install gcc-mingw-w64-x86-64`.
2. Commit first, then `trial/build-electron.sh <folder>` (about 1.5 minutes) and
   `trial/pack-electron.sh <folder>` (about 2 minutes, pushes a new commit to `cloud/electron-build`).

To run it on Linux after a build: `cd apps/desktop && node_modules/electron/dist/electron . --no-sandbox
--data-dir=<folder>`. A login shell can find the real `claude` of the sandbox, so mount a stand-in over it
first (`unshare -m`, then `mount --bind`), and start with a clean environment and another `HOME`. A built
server has no `Replay (dev)`: add it to `settings.json` as an `acpRegistry` provider with
`source: local`, `commandPath: node` and `commandArgs: [apps/server/scripts/dev-replay-agent.ts]`.

## On the laptop

```powershell
git fetch --depth 1 origin cloud/electron-build
git worktree add D:\electron-parts FETCH_HEAD
powershell -ExecutionPolicy Bypass -File D:\electron-parts\join-electron.ps1 -Destination D:\SlopFactoryElectron
& 'D:\SlopFactoryElectron\slop-factory-electron\Slop Factory.exe' --data-dir=D:\slop-trial\electron --port=13973
```

- To use copied data, close the app it comes from, then copy the files of `~/.t3/dev` to
  `D:\slop-trial\electron\userdata`. Never start it on the original.
- Windows may warn about an unknown publisher, because the program is not signed.
- For the measurement, count every `Slop Factory.exe`: the window, its helpers and the server all have that
  name. Also count `t3-resource-monitor.exe`. Closing the last window stops the server.
- Run `node scripts/verify-windows-desktop-artifact.ts --app-dir
  D:\SlopFactoryElectron\slop-factory-electron --arch x64 --build-version 0.1.17` for the check that only
  works on Windows.
