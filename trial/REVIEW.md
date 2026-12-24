# Electron app review

Reviewed `origin/cloud/electron-app` at `5ebc583b`, against `origin/main` at `3d35ecc1`. All findings come from static source inspection.

Findings 1, 2, 3 and 10 were compared with the source once more and hold. "Original: same file" means that today's code has the same problem. Check each finding against the source, because it can be wrong or fixed already, and write **State** under it with what came out.

## 1. Security

### 1. High — The protected data folder can be reached through a junction

**Location** `apps/desktop/src/launchOptions.logic.ts:49–60`

**Original** `apps/server/src/config.ts:158–162`

The validation checks the supplied base directory. The server subsequently appends `userdata` without checking its resolved destination. A Windows junction from `D:\trial\electron\userdata` to `~/.t3/dev` passes validation and allows the trial to modify the everyday database.

**Confidence** High.

**Smallest fix** Resolve and validate the actual database and window-profile directories before starting either process.

### 2. Medium — Untrusted HTML can request privileged app windows

**Location** `apps/desktop/src/window/DesktopWindow.ts:901–910`

**Original** `apps/desktop/src/window/DesktopWindow.ts:896–899`

The new window handler creates a full application window whenever the destination equals `t3code://app/`. Popup requests can originate from any frame, including HTML file previews that permit scripts and popups (`apps/web/src/components/files/BrowserDocumentFrame.tsx:337`).

A generated HTML file could request application windows repeatedly, consuming memory and opening authenticated application surfaces.

**Confidence** High in the missing authorization check, medium in the precise Chromium popup behavior.

**Smallest fix** Require a validated top-frame IPC request to create another application window.

### 3. Medium — The main session grants permissions indiscriminately

**Location** `apps/desktop/src/window/DesktopWindow.ts:933–935`

**Original** Same file at `918–920`.

Every permission request delivered to this session is granted except `openExternal`. The handler does not examine the requesting origin or frame. An embedded MCP application can, for example, declare geolocation permission through `apps/web/src/components/chat/McpAppFrame.tsx:551–558`.

**Confidence** High in the permission policy, medium in which requests Chromium permits from sandboxed frames.

**Smallest fix** Validate the requesting frame and origin, and explicitly allow the permissions required by the application.

## 2. Lost or damaged data

### 4. High — Normal Windows shutdown forcibly kills the server

**Location** `apps/desktop/src/backend/DesktopBackendManager.ts:564–577`

**Original** Same file and lines.

The shutdown implementation specifies `SIGTERM` and a five-second grace period. On Windows, the underlying process spawner implements this operation using `taskkill /T /F` (`.repos/effect/packages/platform/node-shared/src/NodeChildProcessSpawner.ts:201–215`, `630–639`). The repository's dependency patch retains that behavior.

Closing the last window during a running turn can therefore terminate the server before its pending messages and shutdown operations finish.

**Confidence** High.

**Smallest fix** Send a graceful shutdown request through an existing control channel, wait for the server to exit, and force termination only after the timeout.

### 5. High — WSL can bypass the selected trial data folder

**Location** `apps/desktop/src/backend/DesktopBackendConfiguration.ts:625–638`, `710–715`, `773–790`

**Original** Same file and lines.

The WSL launch deliberately discards the Windows `T3CODE_HOME` and uses the Linux environment's home configuration. Without an explicit override, the server defaults to `~/.t3` (`apps/server/src/os-jank.ts:346–351`).

Enabling the WSL backend can consequently start against an existing Linux Slop Factory database, even when the Electron application was launched with a separate trial directory.

**Confidence** High, conditional on WSL being enabled.

**Smallest fix** Give WSL its own validated trial data directory.

## 3. User-visible behavior

### 6. Medium — Browser shortcuts interfere across windows

**Location** `apps/desktop/src/preview/Manager.ts:3979–3982`

**Original** Same file at `3946–3949`.

Each window registers its own forwarded shortcuts in `apps/web/src/components/ReopenClosedViewShortcut.tsx:292–327`. The desktop manager stores only one global list.

If window A has a closed view available to reopen and window B has none, window B can replace the shortcut configuration needed by window A.

**Confidence** High.

**Smallest fix** Store forwarded shortcuts by host window ID and remove them when that window closes.

### 7. Medium — A conflicting port can escape startup validation

**Location** `apps/desktop/src/app/DesktopApp.ts:101–124`

**Original** Same file at `97–124`.

The selected port is checked only against `127.0.0.1`. The server can subsequently bind to `0.0.0.0` when network access is enabled (`apps/desktop/src/backend/DesktopServerExposure.ts:145–151`).

A conflicting listener on another network interface can pass the initial check and prevent the backend from starting.

**Confidence** High.

**Smallest fix** Probe the actual configured bind address before starting the server.

### 8. Medium — Multiple windows lose their individual positions

**Location** `apps/desktop/src/window/DesktopWindow.ts:587–589`, `662–726`

**Original** `apps/web/src/appWindow.ts:186–203`

Every Electron window writes to the same saved bounds and maximized state. On reopening, additional windows are positioned beside the first one.

For example, two windows arranged across separate monitors will reopen using one saved window's position.

**Confidence** High.

**Smallest fix** Persist bounds and maximized state using the existing saved window identity.

### 9. Low — The packaged build can identify the wrong source commit

**Location** `trial/pack-electron.sh:6–16`

**Original** `scripts/build-desktop-artifact.ts:3988`, `4218`

The packing script records the current Git commit independently of the supplied build folder. Building commit A, checking out commit B and packing the earlier folder produces a valid ZIP labeled as commit B.

**Confidence** High.

**Smallest fix** Record the commit during the build and read that record during packing.

## 4. Processes and memory

### 10. High — A Windows desktop crash can leave the server running indefinitely

**Location** `apps/server/src/launcherWatch.ts:30`, `apps/desktop/src/backend/DesktopBackendPool.ts:46–51`

**Original** Same files and lines.

Launcher-loss detection explicitly skips Windows. Backend recovery is also disabled on Windows.

If the desktop main process crashes, the backend can continue holding its data-directory ownership lock and listening port. Starting Electron again then fails because the previous server still owns the directory.

**Confidence** High.

**Smallest fix** Monitor a Windows process handle for the launcher and initiate backend shutdown when it exits.

### 11. Low — Closed browser tabs leave growing state in every window

**Location** `apps/web/src/browser/browserTabHost.ts:19`, `52–61`, `66–88`

**Original** `apps/web/src/browser/ElectronBrowserHost.tsx:178`

The new tab ownership store retains entries after tabs close. Assigning `undefined` leaves the property in the store, and cancelling a waiting tab can retain its `"elsewhere"` entry.

Repeatedly opening and closing browser tabs grows this state for the lifetime of each application window.

**Confidence** High.

**Smallest fix** Delete the tab's ownership entry during final cleanup.
