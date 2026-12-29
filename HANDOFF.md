# Handoff: browser tab and computer use (29 December 2026)

Asked by the owner on 28 December: the browser tab should behave as close to Chrome as possible; agents' computer use
should not clash between providers and accounts; it should run in the in-app browser, open the browser so the owner can
watch, offer the owner's real browser instead, choose inside or outside the app, and also work on the whole laptop.

## Done and released

- **#15 Chrome-like tab:** passwords and autofill per profile (not incognito), DevTools (F12, Ctrl+Shift+I), print, a bar
  that asks for camera, microphone, location and clipboard (a yes kept per site in the profile), full screen for video,
  Ctrl+T, Ctrl+PageDown/PageUp in a page, menu lines New tab, Print, Developer tools, Open in your own browser.
- **#16 accounts and place:** a browser profile per agent account; Settings card "Browser" with In the app / Outside the
  app; per-thread switch from the agent's name beside the address (live dot in the project color, menu with Take control, Open in your own browser, Use my browser for this thread);
  the browser opens when an agent navigates a tab of the thread on screen.

## On this branch (`cloud/screen-control`)

Screen control for every agent on Windows. Server: `rust/src/extra/agent_tools/screen.rs` (tools, lock, asking),
`rust/screen` crate (GDI capture, `SendInput`, window list, Esc hook), tool descriptions at the end of `tools.jsonl`,
setting `agentScreenControl` (`ask`/`off`), method `slop.screen`. Window: `rust-ui/src/screen_card.rs` (ask card and
Stop bar), switch in the Browser card, `slop desktop status|stop`. Notes: "Agents, accounts and the screen" in
`rust-ui/NOTES.md`.

## Agent bar redo (#22, merged 29 December)

The full-width strip above a page is gone. While an agent drives a page, a pill beside the address shows a pulsing dot
in the project's color, the account and the thread title, cut short as the panel narrows (only the dot below about
300 px), and a menu: Take control, Open in your own browser, switch the thread's browser. Every page question from an
agent carries its account. Checked in a Linux window (Xvfb, stand-in pages) at 1440, 1200 and 1000 px. Pictures are in
the owner's project folder under `slop-factory/agent-pill`. Not seen on Windows yet. Its release was still building when
work stopped: check the run of `d20089c0` on `main`.

## Left to do

- Try everything on the laptop (no WebView2 or Windows desktop in the cloud): real pages with the new settings, a
  permission bar, full screen video, DevTools, print; `--chrome` / `--no-chrome` with real Claude accounts; screen tools
  with a real agent (DPI and several screens, `SetForegroundWindow` refusals, the Esc hook).
- Codex and Antigravity have no browser outside the app except the screen tools.
## Build and test

- Linux: `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings` in `rust` and `rust-ui`.
- Windows target check here: install `gcc-mingw-w64-x86-64`, then `cargo clippy --locked --all-targets --target
  x86_64-pc-windows-gnu -- -D warnings` in `rust`, `rust-ui` and `rust-ui/webview`.
- The workflow "Build" builds the program on each push to `cloud/...`; a merge to `main` releases it.

## Known issues

- `flate2` is pinned at 1.1.11 in `rust/Cargo.lock`, as in `rust-ui/Cargo.lock`: 1.2.0 pulled two crates that are not
  otherwise used here (`sirocco`, `adler32furious`). Check them before taking it.
- A thread's switch to outside applies from its next message; Codex only when its session starts again.
