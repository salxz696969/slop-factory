# Handoff: keyboard shortcuts (29 December, stopped for credit)

## Done
- PR #23 (branch `cloud/shortcuts-tidy`), all checks green, NOT merged: usual keys like VS Code and Chrome (table in
  `rust-ui/FEATURES.md`, "Keys like VS Code and Chrome"), F6 moves the keyboard into the browser page and back to the message box
  (`FOCUS_PAGE` in `commands.rs`, `move_into_or_out_of_page` in `browser.rs`, in `OVER_PAGE`), 12 more actions have keys,
  resting key labels removed (search field, "Ctrl+. to stop", "Send now" caps, unsaved file). Test `f6_moves_the_keyboard_into_the_page_and_back_out`.
  Clicking into the page already gives it the keyboard; a click anywhere outside takes it back (`webview2.rs`, `window_procedure`).
- This branch (`cloud/shortcuts-peek`, on top of #23): `webview::held_elsewhere(chord)` in `webview/src/desktop.rs` tries
  `RegisterHotKey` to see whether Windows or another program holds a key combination system-wide. Not called anywhere yet, and not
  compiled for Windows here (no Windows target in the cloud box; CI "Browser on Windows" will check it).
- `shots.rs`: `SHOTS=/tmp/shots cargo test ctrl_shots -- --ignored` takes pictures of the window as it is and while Ctrl is held.

## Left (Rith asked for all of it)
1. One hold-Ctrl overlay: today each place draws its own tag (`bar::key_tag`, `bar::key_strip` in bar.rs, composer.rs, sidebar.rs,
   branches.rs, launcher.rs, viewers.rs); many buttons show nothing (sidebar toggle, attach, settings, activity, repo, side chat,
   browser buttons). Plan: a `peek.rs` with a trait `Keyed` (`response.keys(app, words, command)` replaces
   `.on_hover_text(self.with_keys(..))`) that records (rect, command) each picture; at the end of `whole_window` draw one tag under each
   recorded control, moving a tag down when it overlaps another, and after about 0.6 s of holding a sheet with the keys of every
   action that has no control on the screen (filter by `shortcuts.place`, skip `why_not`). Replace the strips and tags with it.
2. Edit in place: tags drawn as interactive `egui::Area`s on `Order::Tooltip` so a click hits them and not the button below (egui
   hit-tests with the rects of the last picture; the press itself ends the Ctrl peek, see `watch_keyboard`). On a press inside a tag of
   the last picture, open a small editor: press keys, Enter saves through `save_shortcut` (shortcut_page.rs), Escape cancels,
   Backspace clears. While it is open `writes_shortcut()` must be true so no key runs a command.
3. Clash warnings in that editor and in Settings > Shortcuts: red for `Chord::problem` (extend with Ctrl+Shift+Esc, Ctrl+Alt+Tab),
   amber for another action with the same keys (`Shortcuts::clashes` after saving, or compare `chords` before), amber for
   `webview::held_elsewhere` (convert with `browser.rs` `chords(key, modifiers)`, make it `pub(crate)`), plus a note for keys
   some laptops use (Ctrl+Space for input language, Ctrl+Alt+arrows for screen rotation on Intel graphics).
   Can detect: keys registered system-wide with RegisterHotKey by Windows or any program. Cannot detect: keys a program only watches
   with a keyboard hook (AutoHotkey scripts, some PowerToys tools), keys with the Windows key, and keys that only work in another
   program's own window.

## Known issues
- While a page has the keyboard the app does not see Ctrl, so the overlay cannot show there; F6 first.
- `composer.effort` lost Ctrl+Shift+E to Files; Ctrl+Shift+comma and period still change effort.
- Nothing was tried on the laptop.

## Build and test
`cd rust-ui && cargo test -q` (about 530 tests, ~3 min first build), `cargo clippy -q --all-targets`, `cargo fmt`. Push a `cloud/...` branch
for the Windows build; merging to main releases.

---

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

## Model list on the phone (branch cloud/model-star, PR 29), 30 December 2026

- The star on the phone's All models tab was replaced every 0.12 s by the moving star of work, because its button had `data-star`. It is `data-fav` with a `.fav` class now.
- Starring or ranking on the phone failed with "missing required scope: settings:write": phones are paired with `orchestration:read`, `orchestration:operate` and `filesystem:read` only (rust-ui/src/phone_link.rs). `of_settings` in rust/src/extra/permissions.rs now asks only `orchestration:operate` for a patch that holds nothing but `favorites` or `setModelFavorites`, so paired phones work without pairing again. Test: `the_phone_may_star_and_rank_models`.
- Not seen in a browser yet: the cloud box has none. Merge once Build passes, then check All models on the phone.
