# Notes: the Tauri trial

Slop Factory in one Tauri 2 window, with the Rust server beside it and real WebView2 pages in the browser
panel. The question it should answer: is that panel sharper and faster than the pictures of today's app,
and is it better than the Electron version (`cloud/electron-app`)?

## State

- **Never seen with a real WebView2.** Wine has none and its download is blocked in the sandbox.
  `src/pages.rs`, the part that makes the web pages, only compiles so far. Expect to fix something there.
- Everything around it was run: see "Tested".
- The Windows build is on `cloud/tauri-build`. `START.txt` in it says how to start.

## How it works

| File                                      | What                                                               |
| ----------------------------------------- | ------------------------------------------------------------------ |
| `src/options.rs`                          | The command line, and the refusal of `.t3`                         |
| `src/server.rs`                           | Starts `slop-factory-server` beside it, and stops it               |
| `src/main.rs`                             | Windows, signing in, the three commands and who may call them      |
| `src/pages.rs`                            | The web pages, with WebView2 itself. `pages_elsewhere.rs` on Linux |
| `src/rules.rs`                            | What a page may open, and which keys go to the app                 |
| `src/wire.rs`                             | The messages between the app and the shell                         |
| `apps/web/src/browser/tauriPages.ts`      | The other side: looks like the bridge of Electron to the app       |
| `apps/web/src/browser/TauriPage.tsx`      | The element that a page covers                                     |
| `apps/web/src/browser/pagePlacer.ts`      | Place, picture and holes. `pageCovers.ts` finds menus and dialogs  |
| `rust/src/previews.rs`, `rust/src/web.rs` | New in the server: tabs of the browser, and serving the web app    |

- The app counts as the browser version (`isElectron` is false), signed in with the cookie. Only the browser
  panel uses the shell. So a change for Electron does not change this version.
- The server is a program of its own. It stops when its input closes (`--stop-with-input yes`), so also when
  the window crashes. Data: `<folder>/userdata`, the window's own files `<folder>/window`, the browser panel
  `<folder>/browser`.
- A page is made when its tab is first shown. Hidden tabs and minimized windows stop drawing.

## Menus over a web page

A WebView2 page is a window above the app, so menus would open behind it. The app looks for what is drawn
over the panel and tells the shell:

- `--overlay picture` (default): it asks the page for a PNG, shows that in its place and hides the page.
  **Until the picture is there the menu is behind the page**, so expect a short delay, and a video stands
  still while a menu is open. After 400 ms without a picture, the page is hidden anyway.
- `--overlay holes`: the page stays and gets a hole where the menu is (`SetWindowRgn`). No delay and nothing
  stands still, but shadows are cut off. Whether WebView2 follows such a hole is not known yet.
- Hints and messages always get a hole, so that they do not stop the page. If holes do not work, they are
  partly behind the page.
- Not found: things the app draws over the panel inside its own root, such as the short "110%" after a zoom.

## Security

- Pages are made without Tauri: no script, no message channel, no commands in them. The commands are allowed
  only for `http://127.0.0.1:<port>` in windows named `app-*`.
- Their profile is in another folder and in other processes than the app's, so they have no cookie of the server.
- Only http, https, blob, data and about:blank open, also in frames. Other programs are never started.
  Camera, microphone, location, notifications and reading the clipboard are refused without asking.
- No DevTools, updater or telemetry of our own. WebView2 itself: crash reports of the panel stay local, and
  SmartScreen is on in the panel, which asks Microsoft about addresses.
- As in every version, the app asks Google for the icon of a site in the tabs (`packages/shared/src/favicon.ts`).
- `--debug-port` lets every program on the computer control both browsers while it is on. Only for measuring.

## Agents

They cannot drive this browser. The Rust server has the `preview_*` tools in its list but none of them works.
In Electron the server steers the page through Chrome's debugging protocol (`DesktopBrowserChannel.ts`,
`CdpRelay.ts`). Needed here:

1. A private channel between server and shell, for example over the server's input and output.
2. In `pages.rs`: pass on `CallDevToolsProtocolMethod` and the events of `GetDevToolsProtocolEventReceiver`.
   Both work with DevTools turned off, so no open port is needed.
3. In the Rust server: the tools themselves. The original uses Playwright, which is a Node program, so this is
   the big part. A small set (open, picture, click, type, read the text) is possible with the protocol alone.

## Tested

- Linux, the same program with WebKit in place of WebView2: start, signing in, a second start without a new
  sign-in, closing, the server ending with the window, and the commands arriving from the app.
- Chromium with a stand-in for the shell, at 125 %: open, address, back, reload, zoom, two tabs, closing a
  tab, menu, idea box, message, full width, narrower chat, a smaller window, a browser that stopped.
- Wine, the final build in a folder with a space: `.t3` is refused, the server starts, serves the app and
  ends with the program. Then it says that WebView2 is missing.
- `cargo test` and `clippy` for both programs, `vp run check` for the changed files of the web app.

## Missing

- Find on the page from the app's menu. Ctrl+F in the page should open WebView2's own.
- Icons that pages bring along, a floating small browser, recording, picking an element, colors light or dark.
- Two windows that show the same tab load it twice. Windows that were open do not come back, and size and
  place of the window are not remembered.
- What `rust/README.md` lists as missing in the server.

## Build again

Node, `vp` and mingw-w64 as in `rust/NOTES.md`, then commit, `tauri/build.sh <new folder>` (about a minute)
and `tauri/pack.sh <that folder>`, which pushes a new commit to `cloud/tauri-build`. The WebView2 loader is a
DLL beside the program with this compiler. Never build on the laptop.

## On the laptop

```powershell
git fetch --depth 1 origin cloud/tauri-build
git worktree add D:\tauri-parts FETCH_HEAD
powershell -ExecutionPolicy Bypass -File D:\tauri-parts\join-tauri.ps1 -Destination D:\SlopFactoryTauri
& 'D:\SlopFactoryTauri\slop-factory-tauri\Slop Factory.exe' --data-dir=D:\slop-trial\tauri --port=14173 --debug-port=9333
```

Check, in this order:

1. The window opens signed in, with a dark title bar. Alt+2, an address: a page appears, sharp, in the panel.
2. The page follows when the panel or the window changes size, on a second screen with another scaling too.
3. The menu with three dots over the page, a dialog, Alt+N. How long is a menu behind the page? Then the same
   with `--overlay holes`. Choose the better one.
4. Alt+1 to Alt+4, Alt+0, Ctrl+J and Alt+N while the page has the keyboard. Typing in the page afterwards.
5. Back, forward, zoom, a link that opens a new tab, Ctrl+F in the page, a wrong address, closing a tab.
6. Pictures a second and processor time, against Electron. Count `Slop Factory.exe`, `slop-factory-server.exe`
   and every `msedgewebview2.exe` that has the data folder in its command line. App: port 9333, panel: 9334.
7. In a page: `window.__TAURI_INTERNALS__`, `window.ipc` and `chrome.webview` give no way to the app, and
   `http://127.0.0.1:14173/` in the panel asks for a pairing link.
8. After closing the window no process of it is left.
