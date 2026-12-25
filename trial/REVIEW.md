# Electron app review

**Worked through on 25 December:** ten findings were right and are fixed, number 10 was wrong. "Tried" means in the running app on Linux, or with the Windows programs under Wine where it says so. Nothing was tried on real Windows yet.

Reviewed `origin/cloud/electron-app` at `5ebc583b`, against `origin/main` at `3d35ecc1`. All findings come from static source inspection.

Findings 1, 2, 3 and 10 were compared with the source once more and hold. "Original: same file" means that today's code has the same problem. Check each finding against the source, because it can be wrong or fixed already, and write **State** under it with what came out.

## 1. Security

### 1. High — The protected data folder can be reached through a junction

**Location** `apps/desktop/src/launchOptions.logic.ts:49–60`

**Original** `apps/server/src/config.ts:158–162`

The validation checks the supplied base directory. The server subsequently appends `userdata` without checking its resolved destination. A Windows junction from `D:\trial\electron\userdata` to `~/.t3/dev` passes validation and allows the trial to modify the everyday database.

**Confidence** High.

**Smallest fix** Resolve and validate the actual database and window-profile directories before starting either process.

**State** Fixed. `launchOptions.logic.ts` now also follows links at `userdata`, `userdata/statev2.sqlite` and `window`. Tried with a link from `userdata` to a made-up `~/.t3/dev`: the app refuses, and nothing was written there.

### 2. Medium — Untrusted HTML can request privileged app windows

**Location** `apps/desktop/src/window/DesktopWindow.ts:901–910`

**Original** `apps/desktop/src/window/DesktopWindow.ts:896–899`

The new window handler creates a full application window whenever the destination equals `t3code://app/`. Popup requests can originate from any frame, including HTML file previews that permit scripts and popups (`apps/web/src/components/files/BrowserDocumentFrame.tsx:337`).

A generated HTML file could request application windows repeatedly, consuming memory and opening authenticated application surfaces.

**Confidence** High in the missing authorization check, medium in the precise Chromium popup behavior.

**Smallest fix** Require a validated top-frame IPC request to create another application window.

**State** Fixed. A pop-up can no longer open an app window. The app's own page asks for one over IPC, which only answers the top frame of an app window. Tried: a sandboxed frame that asks gets nothing, Ctrl+Shift+N still works.

### 3. Medium — The main session grants permissions indiscriminately

**Location** `apps/desktop/src/window/DesktopWindow.ts:933–935`

**Original** Same file at `918–920`.

Every permission request delivered to this session is granted except `openExternal`. The handler does not examine the requesting origin or frame. An embedded MCP application can, for example, declare geolocation permission through `apps/web/src/components/chat/McpAppFrame.tsx:551–558`.

**Confidence** High in the permission policy, medium in which requests Chromium permits from sandboxed frames.

**Smallest fix** Validate the requesting frame and origin, and explicitly allow the permissions required by the application.

**State** Fixed. Frames get only full screen and copying, which their `allow` attribute limits already. The rest needs the top frame of the app's own page. Tried: a frame that is allowed to ask for the location is refused, and the app may still show notifications. Today's app in Chrome would ask the owner instead, so an MCP app that wants the microphone or the location does not get it here.

## 2. Lost or damaged data

### 4. High — Normal Windows shutdown forcibly kills the server

**Location** `apps/desktop/src/backend/DesktopBackendManager.ts:564–577`

**Original** Same file and lines.

The shutdown implementation specifies `SIGTERM` and a five-second grace period. On Windows, the underlying process spawner implements this operation using `taskkill /T /F` (`.repos/effect/packages/platform/node-shared/src/NodeChildProcessSpawner.ts:201–215`, `630–639`). The repository's dependency patch retains that behavior.

Closing the last window during a running turn can therefore terminate the server before its pending messages and shutdown operations finish.

**Confidence** High.

**Smallest fix** Send a graceful shutdown request through an existing control channel, wait for the server to exit, and force termination only after the timeout.

**State** Fixed. When the app stops the server on Windows, it first ends the pipe it already has to it. The server takes that as the request to stop, and is only killed after five seconds. Tried under Wine with the packed programs: the server closes its sessions and ends 0.3 seconds later. The build from before ignored the end of the pipe and had to be killed.

### 5. High — WSL can bypass the selected trial data folder

**Location** `apps/desktop/src/backend/DesktopBackendConfiguration.ts:625–638`, `710–715`, `773–790`

**Original** Same file and lines.

The WSL launch deliberately discards the Windows `T3CODE_HOME` and uses the Linux environment's home configuration. Without an explicit override, the server defaults to `~/.t3` (`apps/server/src/os-jank.ts:346–351`).

Enabling the WSL backend can consequently start against an existing Linux Slop Factory database, even when the Electron application was launched with a separate trial directory.

**Confidence** High, conditional on WSL being enabled.

**Smallest fix** Give WSL its own validated trial data directory.

**State** Fixed in the source: the server in WSL always uses `~/.slop-factory-electron` of the Linux account, whatever `T3CODE_HOME` says there. Not tried, because there is no WSL here. Two copies of the app with different data folders share that one folder, and the second one is refused while the first runs.

## 3. User-visible behavior

### 6. Medium — Browser shortcuts interfere across windows

**Location** `apps/desktop/src/preview/Manager.ts:3979–3982`

**Original** Same file at `3946–3949`.

Each window registers its own forwarded shortcuts in `apps/web/src/components/ReopenClosedViewShortcut.tsx:292–327`. The desktop manager stores only one global list.

If window A has a closed view available to reopen and window B has none, window B can replace the shortcut configuration needed by window A.

**Confidence** High.

**Smallest fix** Store forwarded shortcuts by host window ID and remove them when that window closes.

**State** Fixed. The keys are kept for each window and go when it closes. Covered by a test.

### 7. Medium — A conflicting port can escape startup validation

**Location** `apps/desktop/src/app/DesktopApp.ts:101–124`

**Original** Same file at `97–124`.

The selected port is checked only against `127.0.0.1`. The server can subsequently bind to `0.0.0.0` when network access is enabled (`apps/desktop/src/backend/DesktopServerExposure.ts:145–151`).

A conflicting listener on another network interface can pass the initial check and prevent the backend from starting.

**Confidence** High.

**Smallest fix** Probe the actual configured bind address before starting the server.

**State** Fixed. The port is also checked on the address the server will use. Tried with network access on and the port taken on another address: the message about the taken port comes.

### 8. Medium — Multiple windows lose their individual positions

**Location** `apps/desktop/src/window/DesktopWindow.ts:587–589`, `662–726`

**Original** `apps/web/src/appWindow.ts:186–203`

Every Electron window writes to the same saved bounds and maximized state. On reopening, additional windows are positioned beside the first one.

For example, two windows arranged across separate monitors will reopen using one saved window's position.

**Confidence** High.

**Smallest fix** Persist bounds and maximized state using the existing saved window identity.

**State** Fixed. Each window goes back to its own place, and also remembers whether it was maximized (the last 20 windows). The places were tried with three windows and a restart. A window can first show for a moment where the last one was.

### 9. Low — The packaged build can identify the wrong source commit

**Location** `trial/pack-electron.sh:6–16`

**Original** `scripts/build-desktop-artifact.ts:3988`, `4218`

The packing script records the current Git commit independently of the supplied build folder. Building commit A, checking out commit B and packing the earlier folder produces a valid ZIP labeled as commit B.

**Confidence** High.

**Smallest fix** Record the commit during the build and read that record during packing.

**State** Fixed. The build writes its commit into `COMMIT.txt` in its folder and refuses to start with changes that are not committed. Packing reads that file.

## 4. Processes and memory

### 10. High — A Windows desktop crash can leave the server running indefinitely

**Location** `apps/server/src/launcherWatch.ts:30`, `apps/desktop/src/backend/DesktopBackendPool.ts:46–51`

**Original** Same files and lines.

Launcher-loss detection explicitly skips Windows. Backend recovery is also disabled on Windows.

If the desktop main process crashes, the backend can continue holding its data-directory ownership lock and listening port. Starting Electron again then fails because the previous server still owns the directory.

**Confidence** High.

**Smallest fix** Monitor a Windows process handle for the launcher and initiate backend shutdown when it exits.

**State** Wrong. The server does end with the app: Node starts it in a Windows job that closes with its parent (`uv__job_create` in libuv). Tried under Wine with the build from before: the parent was killed, and the server was gone at once. That is why `launcherWatch.ts` can leave Windows out, and its comment now says so.

### 11. Low — Closed browser tabs leave growing state in every window

**Location** `apps/web/src/browser/browserTabHost.ts:19`, `52–61`, `66–88`

**Original** `apps/web/src/browser/ElectronBrowserHost.tsx:178`

The new tab ownership store retains entries after tabs close. Assigning `undefined` leaves the property in the store, and cancelling a waiting tab can retain its `"elsewhere"` entry.

Repeatedly opening and closing browser tabs grows this state for the lifetime of each application window.

**Confidence** High.

**Smallest fix** Delete the tab's ownership entry during final cleanup.

**State** Fixed. A closed tab leaves nothing behind. Not tried apart from the existing tests.

## Second review, of the changes from 5ebc583b to 1e2ed0cd

Findings 12 and 13 were compared with the source once more and hold. Check each finding against the source, because it can be wrong or fixed already, and write **State** under it with what came out.

Reviewed `origin/cloud/electron-app` at `1e2ed0cd`, covering changes since `5ebc583b` and comparing them with `origin/main`.

### New findings

### 12. Medium — A telemetry socket error can interrupt an active session

**Location** `apps/server/src/resourceTelemetry/DesktopTelemetryReceiver.ts:573–576`, `apps/server/src/launcherWatch.ts:35–38`

**Original** `apps/server/src/resourceTelemetry/DesktopTelemetryReceiver.ts:572`

A socket read error now triggers backend shutdown. Previously, telemetry failures degraded diagnostics. A connection reset while the desktop remains running can interrupt an active agent and cause a backend restart.

**Confidence** High in the changed behavior, medium in its likelihood.

**Smallest fix** Use an explicit shutdown message and preserve telemetry error handling.

**State** Fixed. Only the end of the pipe stops the server now, an error on it does not. A separate message is not needed: the pipe ends when the desktop closes it, and in no other case that leaves the desktop running.

### 13. Medium — Closing the last window can lose its latest position

**Location** `apps/desktop/src/window/DesktopWindow.ts:1139–1141`, `1371`, `1575–1579`

**Original** Same file at `713–721`, `1525–1527`.

The close handler starts an asynchronous settings write, then the closed handler removes the window from `openWindows`. The shutdown procedure consequently has no remaining window whose write it can await.

Moving a window and immediately closing it can restore its previous position on the next launch.

**Confidence** High in the missing wait, medium in reproducibility.

**Smallest fix** Retain pending settings writes until they finish and await them during shutdown.

**State** Fixed. A closed window stays in the list until its place is stored, and quitting waits for it. A new test fails without the change. On Linux the real app kept the last place in 26 of 26 tries where the window was moved and closed 20 ms later.

### 14. Medium — WSL-only startup can reject an available port

**Location** `apps/desktop/src/app/DesktopApp.ts:304–316`

**Original** Same file at `277–278`.

The added port check probes the Windows network interfaces. A WSL-only backend actually binds inside Linux (`apps/desktop/src/backend/DesktopBackendConfiguration.ts:623–630`, `867–878`).

With WSL2 NAT networking, a Windows listener on a separate interface can prevent startup even though the Linux listener could bind successfully.

**Confidence** High in the address mismatch, medium in reproducibility across WSL configurations.

**Smallest fix** Check the port in the selected backend's network environment.

**State** Fixed by leaving the added check out when only WSL runs the server, as in the everyday app. A port that is taken inside Linux is still reported by the server there. Not tried, there is no WSL here.

### 15. Low — The packaging check accepts unsuccessful server shutdowns

**Location** `trial/start-server-once.cjs:58–67`

**Original** No equivalent.

The script accepts any server exit once readiness has been reported. The launcher shutdown watchdog explicitly calls `process.exit(1)` when cleanup exceeds its deadline (`apps/server/src/launcherWatch.ts:67–70`).

A build can therefore pass its shutdown check despite the server forcibly terminating itself during cleanup.

**Confidence** High.

**Smallest fix** Require a successful exit code within the desktop's actual shutdown deadline.

**State** Fixed. The build needs exit code 130, which a server gives that closed everything, within the five seconds the app waits.

### Earlier review findings still open

| Finding                        | Remaining issue                                                                                                                                                                                       |
| ------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **1 — Data-folder protection** | Partial. `launchOptions.logic.ts:8,58–60` misses nested junctions such as `userdata/logs` and NTFS hard links to the protected database. Validate these before startup.                               |
| **3 — Permissions**            | Partial. `DesktopWindow.ts:956–968` still grants virtually every main-frame request and installs no permission-check handler. Use an explicit allowlist for both handlers.                            |
| **4 — Forced shutdown**        | Partial. `DesktopBackendManager.ts:778–790` excludes WSL launches and registers graceful shutdown after process startup has begun. Install shutdown handling immediately upon spawning and cover WSL. |
| **5 — WSL data isolation**     | Partial. `DesktopWslEnvironment.ts:468` selects a dedicated folder without resolving links. That folder could itself point to `~/.t3`. Validate its resolved destination within Linux.                |
| **8 — Window placement**       | Partial. Individual placements are implemented, but the shutdown race in finding 13 remains.                                                                                                          |
| **9 — Build identification**   | Partial. `trial/build-electron.sh:25–28` can replace a build and fail before replacing its existing `COMMIT.txt`. Packing then uses the previous commit. Remove the old marker before rebuilding.     |

**State of these**

- **1** Fixed. Everything directly in the data folder and in `userdata` is checked after following links, and a database that has a second name somewhere (a hard link) is refused. Links deeper than that are not looked for: they would have to be made by hand inside the folders of the server.
- **3** Partly. A permission-check handler with the same rule is there now, so frames are refused in both. The app's own page still gets every permission except opening other programs. A list would add little, because that page can already do more through the desktop bridge, and a forgotten entry would break the microphone, fonts or a later feature without a message. In the running app the local server, images, fonts, clipboard and notifications still work.
- **4** Not changed. Before the stop is registered there are only a few steps without waiting, and the server has not opened its data by then. Registering it earlier would end the readers of the server's output first, which can block a server that is still writing. In WSL the server runs on Linux and stops by itself when its parent is gone, as in the everyday app. That was not tried here.
- **5** Fixed. The links are followed inside Linux, and a folder that leads to `~/.t3` is refused. The check also showed something worse: when the folder could not be read at all, the server in WSL would have used `~/.t3`. Now it does not start. The shell part was tried with six kinds of folders on Linux, not in WSL.
- **8** Fixed with 13.
- **9** Fixed. `COMMIT.txt` is removed before the build starts.

Findings **2, 6, 7 and 11** have source-level fixes for their original reported problems. Finding **10** was withdrawn in the previous review, and I found no new source evidence supporting it.

Static inspection only. No files changed, servers started, tests executed or sign-ins performed.
