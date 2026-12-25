# Job: the Rust window looks and moves like the Electron app

Branch `cloud/rust-look`, made from `cloud/rust-gray`. The owner uses the Rust app now, misses the motion of the app
before it and finds its text different, and wants an exact copy of the Electron app in Rust. The Electron app holds the screens of
`apps/web`, so `apps/web` is the reference: how it looks, how it moves, and how its text is drawn.

The rules are the "Ground rules" of `trial/RUST-FULL-JOB.md` on `cloud/rust-full`, the Slop Factory section of `AGENTS.md`, and
`rust-ui/NOTES.md`. Read those and no more than you need.

## What stays different on purpose

- **The grays of `cloud/rust-gray`.** The owner asked for them on the same day: no black things with a thin border. Copy shapes,
  sizes, places, words and motion from the web app, but keep these colors.
- Voice and pull requests stay out. So do things the owner had removed (see `AGENTS.md`).
- Nothing moves without end while nothing happens. Light over running work goes in steps, as in `light.rs`.

## 1. Motion

Today `light.rs` is almost all there is. Write one small module for motion (`motion.rs`): a value that goes from where it is now to
a new goal in a given time with a given curve, can turn around halfway, asks for pictures only until it is there, and then costs
nothing. A window that is hidden or minimized asks for none. When Windows has "Animation effects" switched off, everything jumps to
its end, as `prefers-reduced-motion` does in the web app.

Take times and curves out of the web app, not from memory. Where they are:

| What                                              | Where in `apps/web/src`                                         |
| ------------------------------------------------- | --------------------------------------------------------------- |
| Menus, lists, popovers, dialogs, palette: opening | `vscodeMotion.css`: 250 ms, from 97%, `(0.22, 1, 0.36, 1)`      |
| The same: closing                                 | `vscodeMotion.css`: 150 ms, to 99%                              |
| Tooltips                                          | `vscodeMotion.css`: 100 ms, only see-through                    |
| Parts that fold                                   | `vscodeMotion.css` 150 ms `ease-out`, `AnimatedHeight.tsx`      |
| Colors under the mouse, icons that appear         | `transition-colors` and `transition-opacity` of each component  |
| Rows of the thread list                           | `components/Sidebar.motion.ts`: 150 ms, at most 40 pixels       |
| The sidebar and the panel at the right            | `components/ui/sidebar.tsx`, `components/RightPanelSheet.tsx`   |
| Switches, notices, arrows that turn               | `components/ui/switch.tsx`, `components/ui/toast.tsx`           |
| The message box of a new thread                   | `components/chat/draftHeroTransition.ts`                        |
| Loading, status, a step that is done              | `index.css`, from `--animate-skeleton` on                       |

Closing needs the thing to be drawn for a moment after it is gone. In that moment it must not take a click, a key or the focus, and
the click must reach what is below. What a person does counts at once: motion never delays typing, sending or opening.
An open thread must not jump or lose its place while something above it folds.

## 2. Text

Measured on the owner's laptop (Windows 11, 96 dpi, text size 120%), the same sentence at the same size in both:

|                              | Chrome | Rust window |
| ---------------------------- | ------ | ----------- |
| Width                        | 602 px | 603 px      |
| Light of all pixels together | 2,532  | 2,149       |
| Pixels with a colored edge   | 2,858  | 0           |

So font, size and weight are right. Chrome draws with ClearType (each third of a pixel for itself), and egui with gray edges.

`trial/look/specimen.png` is how Chrome draws there: 840 x 768 pixels, made from `trial/look/specimen.html` at 1.2 times the size.
You cannot make it in the cloud, because Linux draws text in another way. Write a test program that draws the same lines with our
fonts, and compare each line: the light of all pixels together, and the mean difference per pixel.

1. **First what egui has:** `color_transfer_function`, `font_hinting`, `hinting_target`, `subpixel_binning`. Take what comes closest.
   This goes into the first program you publish.
2. **Then ClearType,** because the owner wants an exact copy. egui 0.38 has nothing for it that we found, so check its source first.
   A likely way: draw glyphs three times as wide, filter them, keep the three parts in the red, green and blue of the
   atlas, and blend each color for itself (`GL_SRC1_COLOR`, OpenGL 3.3) in changed copies of `epaint` and `egui_glow`, taken in with
   `[patch.crates-io]`. Keep the changes small and write down how to carry them to a newer egui. Emoji, pictures and icons must stay
   as they are. Without OpenGL 3.3, or when `FontSmoothing` or `FontSmoothingType` in `HKCU\Control Panel\Desktop` says that
   ClearType is off, the gray way of point 1 is used. Keep it only if it is closer to the specimen than point 1, scrolling is
   as fast as before and memory at rest grows by less than 10 MB. Otherwise leave it out and write the numbers down.

## 3. What still looks different

Start the web app and the window with the same made-up data, at 1440 x 900 and at 1000 x 700, and put pictures of each screen side
by side: list, thread, live reply, tool calls, message box with its lists, model picker, palette, menus, dialogs, new thread, files,
changes, terminal, settings, Usage, Activity, idea box, notices. Fix what a person would notice, most visible first.

Known and open, from `rust-ui/DIFFERENCES-MEDIUM.md`: the tree of changed files (7), `/clear` (11), the button to wrap lines of code
(12), drawing on a picture (18). The blur behind windows (1): try it on a picture taken once when the window opens, not in
each frame, and keep it only if it costs less than 10 MB and no delay.

## Order, checks and programs

- Do 1, then 2.1, publish a program, then 2.2, then 3, and publish again. Commit and push at every working point.
- Before each push: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`. Tests for `motion.rs`: it arrives,
  it turns around halfway, and after it no more pictures are asked for.
- Look at motion in pictures: take several during one opening and one closing, and compare them with the web app at the same times.
- Measure before and after with the same data: size of the program, private memory at rest, processor at rest over 60 seconds, and
  the time of a picture while a long thread scrolls. **At rest nothing may be drawn more often than before.**
- Programs go to the new orphan branch `cloud/rust-look-build`: `slop-factory.exe` and `VERSION.txt` with SHA-256 and commit, as on
  `cloud/rust-full-build`. Leave that other branch alone: it holds the gray program the owner may be trying.
- Only `cloud/rust-look` and `cloud/rust-look-build` are yours. No push to `main`, no release, no tag, no pull request.
- Keep `rust-ui/LOOK.md` up to date: what is the same now, what is not and why, the numbers, and what the laptop must check.

End with a report in plain language: what is the same now, what still differs, the numbers before and after, and what to try on
the laptop.
