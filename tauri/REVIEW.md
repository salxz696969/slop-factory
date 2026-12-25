# Tauri review

Branch `origin/cloud/tauri-app`, commit `c155a2b87dabb3f309e0eeac096c20d58e5cd245`.

14 findings from source inspection. Windows-specific behavior has not been tested at runtime. No files were changed.

Findings 1, 2, 3, 4 and 8 were compared with the source once more and hold. Check each finding against the source, because it can be wrong or fixed already.

## 1. Security and privacy

### 1. Clearing browser profiles can silently leave credentials behind — High

- **Tauri:** `apps/web/src/browser/tauriPages.ts:308–312`, `tauri/src/pages.rs:191–198`
- **Original:** `apps/desktop/src/ipc/methods/preview.ts:344–355`

Close every tab of a profile, then clear its data in Settings. The operation succeeds without clearing anything. Reopening that profile can restore its previous signed-in sessions. With an open tab, success is reported before WebView2 finishes clearing the data.

**Confidence:** High.

**Fix:** Clear the requested profile independently of open tabs and wait for WebView2's completion result.

**State:** Fixed. It holds. The shell empties a profile through an open page of it, or through a hidden one that it makes for that, and answers when WebView2 says it is done or why not. Service workers go too, as in the original. Not seen with a real WebView2.

### 2. Different browser profiles can share credentials — Medium

- **Tauri:** `tauri/src/pages.rs:403–416`
- **Original:** `apps/desktop/src/ipc/methods/preview.ts:325–341`

Profile identifiers are truncated and certain characters are replaced with underscores. Two valid identifiers such as `work.a` and `work_a` become the same WebView2 profile. They can consequently share cookies and browsing data.

**Confidence:** High. Requires colliding profile identifiers.

**Fix:** Hash the complete profile identifier and environment identifier into a stable, unique profile name.

**State:** Fixed. It holds, and capitals were a third way: Windows takes `Work` for `work`. Names of small letters, digits and `-` stay as they are, so the sign-ins that exist are kept; every other name becomes a hash. The environment is left out, because the panel only shows tabs of the one server beside it.

### 3. Untrusted HTML can request the opening of a mail program — Medium

- **Tauri:** `tauri/src/main.rs:99–119`, `tauri/src/system.rs:24–35`
- **Original:** `apps/desktop/src/window/DesktopWindow.ts:888–899`

An HTML file displayed inside the app can contain a popup link using `mailto:`. The shell accepts that address and passes it to Windows. The original restricts popup requests to HTTP and HTTPS.

**Confidence:** High for the difference in permitted protocols. Automatic launch without a click depends on WebView2.

**Fix:** Restrict popup handling to HTTP and HTTPS.

**State:** Fixed. It holds. Only http and https leave the app, from a window, a link or a frame. Today's app does not open `mailto:` either.

### 4. Browser downloads bypass the app's download management — Medium

- **Tauri:** `tauri/src/pages.rs:548–832`
- **Original:** `apps/server/src/preview/ServerBrowser.ts:1580`, `1678–1734`

There is no download event handler. A site serving a large attachment bypasses the original app's private download storage, size limit, download count limit and cleanup. It also bypasses the app's download result interface.

**Confidence:** High for the missing controls. The default download location and prompts require Windows verification.

**Fix:** Handle `DownloadStarting`, enforce the existing limits, save to managed storage and report the completed download.

**State:** Fixed. It holds. Files grow in `<data>/browser-downloads`, at most 1 GB each and 20 at a time for a tab, and only whole ones go to the downloads of the person, shown in the Explorer. The app says what was saved and what was not, and a tab that got a file says so. Today's app also keeps a copy for agents until the tab closes; this browser has no agents, so the file is moved. Not seen with a real WebView2.

### 5. Static file serving can follow links outside the web folder — Medium

- **Tauri:** `rust/src/web.rs:12–34`
- **Original:** `apps/server/src/http.ts:1108–1125` has a similar lexical containment check.

If a directory junction or symbolic link inside the distributed web folder points at another directory, an unauthenticated HTTP request can retrieve files through it. The path check validates components without checking their resolved destination.

**Confidence:** High, conditional on such a link being present.

**Fix:** Require the resolved file to remain inside the resolved web directory.

**State:** Fixed. It holds only when somebody puts such a link into the program's own folder. A file has to be inside the folder once all links are followed.

## 2. Lost or damaged data

### 6. Deleted threads can retain browser sessions — High

- **Tauri:** `rust/src/previews.rs:81–89`, `162–175`, `251–254`
- **Original:** `apps/server/src/orchestration-v2/ResourceCleanupService.ts:82–92`

Deleting a thread does not remove its server-side preview sessions. The initiating window clears its local panel state, but another window can retain the deleted thread's browser pages because the server never publishes their closure.

**Confidence:** High.

**Fix:** Close the thread's preview sessions as part of thread deletion.

**State:** Fixed. It holds, tried with two windows: the page stayed in the second one. Deleting a thread now closes its tabs on the server, which tells every window.

### 7. Invalid preview reports can corrupt the tab list — Medium

- **Tauri:** `rust/src/previews.rs:116–134`, `237–246`
- **Original:** `packages/contracts/src/preview.ts:211–218`

The server copies incoming navigation status and history flags directly into its session records. An authorized client sending `navStatus: null`, for example, can leave a snapshot that other clients cannot decode.

**Confidence:** High.

**Fix:** Validate preview RPC inputs against their existing contract before changing session state.

**State:** Fixed. It holds. Reports, sizes, zoom, colors and profiles are checked against the limits of the contract before anything changes.

## 3. User-visible behavior

### 8. Popup sign-in flows break — High

- **Tauri:** `tauri/src/pages.rs:681–702`
- **Original:** `apps/server/src/preview/ServerBrowser.ts:1582–1583`, `1925–1958`

A website can open a sign-in popup and expect it to report completion through `window.opener`. Tauri cancels the popup and opens its URL in an independent tab, losing that relationship.

**Confidence:** High.

**Fix:** Adopt the requested WebView2 popup into a managed tab while preserving its opener.

**State:** Fixed, for the most part on `cloud/tauri-app` in `9b7200a7`: a popup keeps its opener and becomes a tab. Added here: windows without a toolbar count too, and a popup that cannot be made is refused instead of opening as a bare window. A link that opens a plain new tab has no opener, as in today's app. Not seen with a real WebView2.

### 9. Native browser pages can extend beyond their panel — High

- **Tauri:** `apps/web/src/browser/pagePlacer.ts:82–93`, `tauri/src/pages.rs:835–883`
- **Original:** `apps/web/src/browser/HostedBrowserWebview.tsx:401–409`

The native window receives the page element's complete rectangle. Its containing panel's overflow clipping is ignored. A large viewport scrolled partly outside the panel can therefore cover surrounding app controls.

**Confidence:** High for the missing clipping.

**Fix:** Clip the native window to the visible intersection of the page and its containing panel.

**State:** Fixed. The missing clipping holds. The layout makes a page fit its panel, so it could only show while a panel or a preview changes its size. The page is now cut off at the edge of the panel.

### 10. Device viewport previews render at the wrong size — High

- **Tauri:** `apps/web/src/browser/HostedBrowserWebview.tsx:435–451`, `apps/web/src/browser/pagePlacer.ts:82–89`
- **Original:** `apps/web/src/browser/HostedBrowserWebview.tsx:465–496`

A 1280-pixel desktop preview fitted into a 640-pixel panel should render a 1280-pixel viewport at half scale. Tauri instead sizes the native controller to the already-scaled rectangle. The website can consequently switch to its tablet layout.

**Confidence:** High.

**Fix:** Preserve the requested logical viewport dimensions independently of its displayed size.

**State:** Fixed. It holds. The page is drawn at the scale that gives it the width it was asked for (`RasterizationScale`), so its zoom stays what the app shows. Pages in it see a lower `devicePixelRatio` than in today's app. Not seen with a real WebView2.

### 11. Thread pop-out windows cannot open — Medium

- **Tauri:** `tauri/src/main.rs:106–119`
- **Original:** `apps/web/src/threadPopoutStore.ts:287–292`, `apps/desktop/src/window/DesktopWindow.ts:896–915`

The existing pop-out feature opens `about:blank` and expects a child window it can populate. Tauri denies that request and returns no window.

**Confidence:** High.

**Fix:** Support the existing named thread pop-out requests with a restricted child-window handler.

**State:** Fixed, but the finding is not quite right: the menu did not offer it at all, because it was only for Electron. It does now. The shell makes the empty window when the app announced it, brings it to the front and closes it. Tried on Linux with WebKit; not seen with a real WebView2.

### 12. Preview event subscriptions can permanently miss changes — Medium

- **Tauri:** `rust/src/previews.rs:211–220`, `228`
- **Original:** `apps/server/src/preview/Manager.ts:128–129`

The broadcast queue holds 256 events. If a slow subscriber falls behind, the receive operation returns an error and the stream ends. The client receives no explicit instruction to reload the tab list. A closed tab can remain displayed with stale state.

**Confidence:** High for stream termination. Medium for persistent UI staleness.

**Fix:** Signal overflow and trigger a fresh session-list reconciliation.

**State:** Fixed. It holds, after 256 changes that a window did not read. As in the original, nothing is left out for a slow window any more.

## 4. Memory, handles and processes

### 13. Closing a tab while its page starts can affect a replacement page — Medium

- **Tauri:** `tauri/src/pages.rs:418–446`, `466–475`, `968–978`
- **Original:** `apps/web/src/browser/HostedBrowserWebview.tsx:179–180`, `226–229`

Asynchronous controller creation identifies a page by its window and tab identifiers. If that page closes and is recreated before the callback arrives, the old callback can install its controller into the replacement page or close the replacement after an error.

**Confidence:** Medium-high. The race is present in the source, with timing dependent on WebView2.

**Fix:** Give each page creation a unique generation and close controllers belonging to expired generations.

**State:** Fixed. It holds, and there was a second way to it: a page that waits for WebView2 to start. Every page has an identity of its own, and a late one is closed. After a crash the browser starts again once, not once for each tab.

### 14. Browser overlay pictures leak memory when tabs close — Medium

- **Tauri:** `apps/web/src/browser/pagePlacer.ts:51–69`, `apps/web/src/browser/TauriPage.tsx:28–34`

Open a menu over a browser page, then close the tab while its screenshot is displayed or being captured. The component discards its placer without revoking the screenshot's object URL. A pending capture can also create another object URL after unmounting.

**Confidence:** High.

**Fix:** Dispose of the placer on unmount, revoke its object URL and discard late capture results.

**State:** Fixed. It holds when a tab goes while its picture shows, as with a deleted thread. Tried: the picture stayed before and goes now.

## 5. Found while working on these

### 15. Pages open in the wrong profile — High

A new tab whose address is typed in opened its page in the Default profile, whatever profile the tab and its
menu named, also when that was the default for new tabs. The tab heard its profile before it was made and
forgot it. An incognito tab would have written into the Default profile.

**State:** Fixed. No page opens before its profile is known (`everyTabUsesTheProfileItNames` in `check.mjs`).

### 16. A page does not follow to a screen with another scaling — Low

The window keeps its size in its own units there, so nothing told the page.

**State:** Fixed. The app hears of the new scaling and sends the place again. Not seen on two screens.
