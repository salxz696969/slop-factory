# Notes: the Tauri trial

Slop Factory in one Tauri 2 window, with the Rust server beside it and real WebView2 pages in the browser
panel. The question it should answer: is that panel sharper and faster than the pictures of today's app,
and is it better than the Electron version (`cloud/electron-app`)?

## State

Seen on the owner's laptop, a real Windows 11 with WebView2 and text at 120 %, with the program from `254fa251`:

| What                      | Seen                                                                                   |
| ------------------------- | -------------------------------------------------------------------------------------- |
| Start                     | At the first try, looks like today's app, 1.7 s until the thread list                  |
| Browser panel             | Works, sharp text, 60 pictures a second while scrolling, a click shows after 6 ms      |
| Memory at rest            | 445 MB                                                                                 |
| Closing                   | 0.1 s, and no process is left                                                          |
| Menu over a page, picture | Behind the page for about 0.36 s                                                       |
| Menu over a page, holes   | On top at once and right, but without round corners and without the shadow at its edge |

**Not yet seen there:** everything after `254fa251`. That is round holes, dialogs with holes, the app's own bar
for finding, popups that talk to their page, all shortcuts of the app over a page, the newer server, and what
came of the review (`REVIEW.md`): downloads, emptying a profile, previews of a device, threads in a window.
The parts of it in `src/pages.rs` compile for Windows and nothing more: WebView2 cannot be downloaded in the
sandbox. Popups and finding use parts of WebView2 that were not used before, so look at them first.

**25 December, for the comparison:** it has the newest `main` (gray Archive that is closed at each start, close
buttons on the right, visible account emails, a sign-in folder for each added account) and the server of
`cloud/rust-app`, so signing in, Usage, warnings and branch names work as there. An added Codex account keeps its
sign-in apart (`rust/src/core/codex_home.rs`). Tried with stand-ins on Linux. The server of the Windows build
also started in Wine, served its web app and ended with its input; the window needs a real Windows.

The Windows build is on `cloud/tauri-build`. `START.txt` in it says how to start.

## How it works

| File                                      | What                                                               |
| ----------------------------------------- | ------------------------------------------------------------------ |
| `src/options.rs`                          | The command line, and the refusal of `.t3`                         |
| `src/server.rs`                           | Starts `slop-factory-server` beside it, and stops it               |
| `src/main.rs`                             | Windows, signing in, the commands and who may call them            |
| `src/pages.rs`                            | The web pages, with WebView2 itself. `pages_elsewhere.rs` on Linux |
| `src/rules.rs`                            | What a page may open, and which keys go to the app                 |
| `src/downloads.rs`                        | Where files of pages grow, and how they get to the downloads       |
| `src/wire.rs`                             | The messages between the app and the shell                         |
| `apps/web/src/browser/tauriPages.ts`      | The other side: looks like the bridge of Electron to the app       |
| `apps/web/src/browser/TauriPage.tsx`      | The element that a page covers                                     |
| `apps/web/src/browser/pagePlacer.ts`      | Place, picture and holes. `pageCovers.ts` finds menus and dialogs  |
| `apps/web/src/browser/tauriFocus.ts`      | Who has the keyboard. `tauriKeys.ts` says which keys go to the app |
| `apps/web/src/tauriWindow.ts`             | Threads in a window of their own, which the shell makes            |
| `shell.mjs`, `check.mjs`                  | A stand-in for the window, and the checks that use it              |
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

- `--overlay holes` (default): the page stays and gets a hole where the menu is (`SetWindowRgn`), with the
  round corners of the menu. While a menu moves, the hole follows in every frame. Shadows are cut off.
- A dialog, the command palette and the idea box also darken everything behind them, and a hole cannot do that.
  They get a hole at once, and as soon as there is a picture of the page (WebView2 needs about 0.36 s) it takes
  the place of the page and is darkened. A video stands still for as long as the dialog is open.
- `--overlay picture`: the picture takes the place of the page for menus as well. Until it is there the menu is
  behind the page. After 400 ms without a picture, the page is hidden anyway.
- Hints and messages always get a hole.
- What the app draws over the panel inside its own root is found only with `ref={overPage}` (`pageCovers.ts`).
  The bar for finding, the short "110%" and the size while a page is resized have it.

## The keyboard

A page with the keyboard is another browser, so the app would not know who has the focus. An invisible field in
the panel stands for the page: while it is the active element, the shortcuts know that the browser has the focus.

- The app sends the shell its shortcuts from `keybindings.json`, as today's app uses them over a page. Alt+0 to
  Alt+4, Alt+N, Ctrl+J, Ctrl+T, Ctrl+Shift+N and Ctrl+Alt+arrows are fixed in `src/rules.rs`.
- Ctrl+R, Ctrl+0, Ctrl+plus and Ctrl+minus are left to WebView2, which does the same and keeps the focus.
- After a shortcut the app has the keyboard. If nothing took the focus within 0.4 s, the page gets it back.

## Popups

A window that a page opens with a size or without an address is one it goes on talking to, as signing in with
another site does. It keeps that connection (`SetNewWindow`): its page is made at once, and the tab that the app
makes for it takes that page. When it closes itself, the tab goes. All other links get a tab of their own.

## Profiles, files and threads in a window

- WebView2 gets a profile as `p-<name>` when the name has only small letters, digits and `-`, and as a hash
  otherwise (`src/rules.rs`). Changing that signs everybody out. A profile without an open tab is emptied through
  a hidden page that is made for it.
- A file grows in `<folder>/browser-downloads`, which is emptied at every start, and is then moved to the
  downloads. Only whole files get there. The Explorer shows them, as in today's app.
- A thread in a window of its own is an empty page that the app draws into. The app announces it, and the shell
  lets that one empty window through. It is named `thread/...`, so it has none of the commands. It goes with the
  window of the app, and when that loads again.
- A device preview is drawn at a scale of its own (`RasterizationScale`), not with the zoom.

## Security

- Pages are made without Tauri: no script, no message channel, no commands in them. The commands are allowed
  only for `http://127.0.0.1:<port>` in windows named `app-*`. `cargo test` asks for every command from other
  addresses and windows, with the real permissions, and is refused.
- `check.mjs` opens a strange website beside the running app. It cannot read anything from the server, open its
  socket or find a way to the shell, and the app itself is not signed in there. The same socket is refused to
  another site in the browser that is signed in.
- Titles and addresses of pages are cut before they are sent to the app.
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

- `node tauri/check.mjs [folder for pictures]`, about 25 seconds: the real server and web app in Chromium at
  125 % with a stand-in for the shell. Signing in, address, back, reload, zoom, tabs, menus, dialogs, hints,
  finding, shortcuts, links, popups, a page that is lost, hiding and showing the panel, switching threads,
  loading the app again, a second window, a strange website, and `--stop-with-input`. Also a thread in a window of
  its own, the width of a device preview, messages of downloads, profiles, and deleting a thread.
- Linux, the same program with WebKit in place of WebView2: start, signing in, the commands arriving from the
  app, the server ending with the window, and a thread in a window of its own.
- `cargo test` and `clippy` for both programs, `rust/standins/check.mjs`, `vp run check` for the changed files.
- `vp test run` in `apps/web`. What fails there fails on `main` too: `useRemoveProject.ts` in
  `reactCompilerCoverage.test.ts`, `data-thread-details-card` in `themeCssHooks.test.ts`, and 18 browser tests:
  eight of `Sidebar`, eight of `FilePreviewPanel`, one of `StyledDiffCodeView` and one of `ThreadTerminalDrawer`.
  The sandbox has an older Chromium than the tests ask for, which may explain some of the 18.

## Compared with today's app

Different, and meant to stay:

- Two windows that show the same tab load it twice, because a page can only be in one window.
- Alerts, questions and signing in with a password are the windows of WebView2.
- WebView2 blocks windows that a page opens without a click.

Missing:

- Tools for agents, see above. Icons that pages bring along, a floating small browser, recording, picking an
  element, colors light or dark (pages follow Windows).
- Windows that were open do not come back, and size and place of the window are not remembered.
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

1. The menu with three dots over the page: on top at once, with round corners. Then Alt+N and Ctrl+Shift+P: on
   top at once, and the page behind gets dark a moment later. After Escape the page is back without a flash.
2. Click into the page and press Ctrl+F: the bar of the app opens, counts and steps with Enter. After Escape the
   keyboard is in the page.
3. Signing in to a site with a second window (for example "Sign in with Google"): it opens as a tab, and the
   first page knows about it afterwards. The tab closes by itself.
4. With the keyboard in the page: Alt+1 to Alt+4, Ctrl+J, Ctrl+B, Ctrl+Shift+S, Ctrl+L, Ctrl+W. After Ctrl+B
   typing goes on in the page. Ctrl+Left still moves by a word in a text field.
5. Go to another program with Alt+Tab and back: typing goes on in the page.
6. A second screen with another scaling, and changing the size of the panel.
7. A wrong address, a link that opens a new tab, closing a tab.
8. A download: a message of the app, and the Explorer with the file. The address of a file in a new tab: the tab
   names the file. No bar of WebView2.
9. Sign in to a site, close its tab, Clear cookies in the menu of another tab, open the site again: signed out.
10. Right click on a thread, "Pop out into window": the chat is there and goes on while the first window is
    covered or minimized. Closing it with the X, and "Bring back here".
11. Memory and pictures a second as last time. App: port 9333, panel: 9334.
12. After closing the window no process of it is left.
